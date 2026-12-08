use std::time::{Duration, Instant};

pub struct Reading {
    pub fps: f32,
    pub at: Instant,
}

impl Reading {
    fn new(fps: f32) -> Self {
        Self {
            fps,
            at: Instant::now(),
        }
    }

    pub fn fresh(&self, timeout: Duration) -> Option<f32> {
        (self.at.elapsed() < timeout).then_some(self.fps)
    }
}

#[cfg(windows)]
pub use windows::Capture;

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::telemetry::background_command;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread;

    const SESSION: &str = "PersAfterburner";

    pub struct Capture {
        pub target: (u32, u64),
        executable: PathBuf,
        child: Child,
        latest: Arc<Mutex<Option<Reading>>>,
        diagnostic: Arc<Mutex<String>>,
    }

    impl Capture {
        pub fn start(target: (u32, u64)) -> Result<Self, String> {
            let executable = std::env::var_os("PERS_PRESENTMON").map(PathBuf::from)
                .or_else(|| {
                    let app = std::env::current_exe().ok()?;
                    Some(app.parent()?.join("PresentMon.exe"))
                })
                .filter(|path| path.is_absolute() && path.is_file())
                .ok_or("PresentMon.exe is missing. Use the Windows release ZIP or set PERS_PRESENTMON.")?;
            let mut child = background_command(&executable)
                .args([
                    "--process_id",
                    &target.0.to_string(),
                    "--session_name",
                    SESSION,
                    "--stop_existing_session",
                    "--terminate_on_proc_exit",
                    "--v1_metrics",
                    "--no_track_input",
                    "--no_track_gpu",
                    "--output_stdout",
                    "--no_console_stats",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("Could not start PresentMon: {error}"))?;
            let stdout = child.stdout.take().expect("piped PresentMon stdout");
            let stderr = child.stderr.take().expect("piped PresentMon stderr");
            let latest = Arc::new(Mutex::new(None));
            let out = Arc::clone(&latest);
            thread::spawn(move || consume(BufReader::new(stdout), out));
            let diagnostic = Arc::new(Mutex::new(String::new()));
            let message = Arc::clone(&diagnostic);
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let line = line.trim();
                    if !line.is_empty()
                        && let Ok(mut text) = message.lock()
                    {
                        *text = line.chars().take(240).collect();
                    }
                }
            });
            Ok(Self {
                target,
                executable,
                child,
                latest,
                diagnostic,
            })
        }

        pub fn poll(&mut self) -> Result<Option<f32>, String> {
            if let Some(status) = self.child.try_wait().map_err(|error| error.to_string())? {
                let message = self
                    .diagnostic
                    .lock()
                    .map(|message| message.clone())
                    .unwrap_or_default();
                if message.to_ascii_lowercase().contains("denied") {
                    return Err("PresentMon access denied. Windows requires Performance Log Users membership.".into());
                }
                return Err(if message.is_empty() {
                    format!("PresentMon stopped ({status}).")
                } else {
                    format!("PresentMon stopped: {message}")
                });
            }
            Ok(self
                .latest
                .lock()
                .ok()
                .and_then(|sample| sample.as_ref()?.fresh(Duration::from_secs(3))))
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let _ = background_command(&self.executable)
                    .args(["--session_name", SESSION, "--terminate_existing_session"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    fn consume(reader: impl BufRead, output: Arc<Mutex<Option<Reading>>>) {
        let mut columns = None;
        let mut chains: HashMap<String, (u32, f64)> = HashMap::new();
        let mut since = Instant::now();
        for row in reader.split(b'\n').map_while(Result::ok) {
            let row = String::from_utf8_lossy(&row);
            let values: Vec<_> = row.split(',').map(str::trim).collect();
            if let (Some(chain), Some(frame)) = (
                values
                    .iter()
                    .position(|key| key.eq_ignore_ascii_case("SwapChainAddress")),
                values
                    .iter()
                    .position(|key| key.eq_ignore_ascii_case("MsBetweenPresents")),
            ) {
                columns = Some((chain, frame));
                continue;
            }
            let Some((chain, frame)) = columns else {
                continue;
            };
            let (Some(address), Some(ms)) = (
                values.get(chain),
                values
                    .get(frame)
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|ms| ms.is_finite() && *ms > 0.0),
            ) else {
                continue;
            };
            let (count, time) = chains.entry((*address).to_owned()).or_default();
            *count += 1;
            *time += ms;
            if since.elapsed() >= Duration::from_millis(750) {
                if let Some((count, time)) = chains.values().max_by_key(|(count, _)| *count)
                    && let Ok(mut latest) = output.lock()
                {
                    *latest = Some(Reading::new((1000.0 * f64::from(*count) / time) as f32));
                }
                since = Instant::now();
                chains.clear();
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::Capture;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::ffi::CString;
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::OpenOptionsExt;

    pub struct Capture {
        pipe: File,
        directory: tempfile::TempDir,
        pending: Vec<u8>,
        latest: Option<Reading>,
    }

    impl Capture {
        pub fn start() -> io::Result<Self> {
            let directory = tempfile::Builder::new().prefix("pers-fps-").tempdir()?;
            let path = directory.path().join("stats");
            let name = CString::new(path.as_os_str().as_bytes())?;
            // mkfifo reads a valid NUL-terminated path in our temporary directory.
            if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
                return Err(io::Error::last_os_error());
            }
            // Keep both ends open so Gamescope can disconnect and reconnect to the same FIFO.
            let pipe = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)?;
            Ok(Self {
                pipe,
                directory,
                pending: Vec::new(),
                latest: None,
            })
        }

        pub fn launch_prefix(&self) -> String {
            let path = self.directory.path().join("stats");
            let escaped = path.to_string_lossy().replace('\'', "'\\''");
            format!("gamescope --stats-path '{escaped}' --")
        }

        pub fn poll(&mut self) -> io::Result<Option<f32>> {
            let mut buffer = [0; 4096];
            for _ in 0..4 {
                match self.pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        self.pending.extend_from_slice(&buffer[..count]);
                        if let Some(end) = self.pending.iter().rposition(|byte| *byte == b'\n') {
                            for line in self
                                .pending
                                .drain(..=end)
                                .collect::<Vec<_>>()
                                .split(|byte| *byte == b'\n')
                            {
                                if let Some(fps) = line
                                    .strip_prefix(b"fps=")
                                    .and_then(|value| std::str::from_utf8(value).ok())
                                    .and_then(|value| value.trim().parse::<f32>().ok())
                                    .filter(|fps| fps.is_finite() && *fps > 0.0)
                                {
                                    self.latest = Some(Reading::new(fps));
                                }
                            }
                        }
                        if self.pending.len() > buffer.len() {
                            self.pending.clear();
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => return Err(error),
                }
            }
            // Gamescope typically emits one statistic per 300 frames.
            Ok(self.latest.as_ref().and_then(|sample| {
                let seconds = (900.0 / sample.fps).clamp(12.0, 60.0);
                sample.fresh(Duration::from_secs_f32(seconds))
            }))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Write;

        #[test]
        fn reads_gamescope_records_across_writes() {
            let mut capture = Capture::start().unwrap();
            let mut writer = OpenOptions::new()
                .write(true)
                .open(capture.directory.path().join("stats"))
                .unwrap();
            writer.write_all(b"focus=42\nfps=12").unwrap();
            assert_eq!(capture.poll().unwrap(), None);
            writer.write_all(b"0.25\nfps=nan\n").unwrap();
            assert_eq!(capture.poll().unwrap(), Some(120.25));
        }
    }
}
