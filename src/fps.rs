use std::time::{Duration, Instant};

pub struct Reading {
    pub fps: f32,
    pub at: Instant,
}

impl Reading {
    pub(crate) fn new(fps: f32) -> Self {
        Self {
            fps,
            at: Instant::now(),
        }
    }

    pub fn fresh(&self, timeout: Duration) -> Option<f32> {
        (self.at.elapsed() < timeout).then_some(self.fps)
    }
}

#[cfg(any(windows, test))]
fn permission_denied(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("access denied") || message.contains("performance log users")
}

#[cfg(any(windows, test))]
struct PresentCsv {
    target: u32,
    columns: Option<(usize, usize, usize, usize)>,
}

#[cfg(any(windows, test))]
impl PresentCsv {
    fn new(target: u32) -> Self {
        Self {
            target,
            columns: None,
        }
    }

    fn frame<'a>(&mut self, row: &'a str) -> Option<(&'a str, f64)> {
        let values: Vec<_> = row
            .trim_start_matches('\u{feff}')
            .split(',')
            .map(str::trim)
            .collect();
        let column = |name: &str| {
            values
                .iter()
                .position(|value| value.eq_ignore_ascii_case(name))
        };
        if let (Some(pid), Some(chain)) = (column("ProcessID"), column("SwapChainAddress")) {
            let frame = ["MsBetweenPresents", "MsBetweenDisplayChange", "FrameTime"]
                .iter()
                .find_map(|name| column(name));
            self.columns = frame.map(|frame| (values.len(), pid, chain, frame));
            return None;
        }
        let (width, pid, chain, frame) = self.columns?;
        // PresentMon writes the executable name first, even when it contains a comma.
        let offset = values.len().checked_sub(width)?;
        if values.get(pid + offset)?.parse::<u32>().ok()? != self.target {
            return None;
        }
        let address = values.get(chain + offset)?;
        let ms: f64 = values.get(frame + offset)?.parse().ok()?;
        (ms.is_finite() && ms > 0.0).then_some((address, ms))
    }
}

#[cfg(windows)]
pub use windows::{Capture, CaptureError};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::telemetry::background_command;
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    static SESSIONS: AtomicU32 = AtomicU32::new(0);

    fn session_name() -> String {
        format!(
            "PersAfterburner-{}-{}",
            std::process::id(),
            SESSIONS.fetch_add(1, Ordering::Relaxed)
        )
    }

    pub enum CaptureError {
        PermissionDenied,
        Other(String),
    }

    pub struct Capture {
        pub target: (u32, u64),
        session: String,
        executable: PathBuf,
        child: Child,
        latest: Arc<Mutex<Option<Reading>>>,
        diagnostic: Option<thread::JoinHandle<(bool, String)>>,
        started: Instant,
    }

    impl Capture {
        pub fn start(target: (u32, u64), image: &OsStr) -> Result<Self, String> {
            let custom = (!crate::windows::elevated())
                .then(|| std::env::var_os("PERS_PRESENTMON").map(PathBuf::from))
                .flatten();
            let executable = custom
                .or_else(|| {
                    let app = std::env::current_exe().ok()?;
                    Some(app.parent()?.join("PresentMon.exe"))
                })
                .filter(|path| path.is_absolute() && path.is_file())
                .ok_or("PresentMon.exe is missing. Extract the Windows release ZIP.")?;
            let session = session_name();
            let mut command = capture_command(&executable, &session, image);
            let mut child = command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("Could not start PresentMon: {error}"))?;
            let stdout = child.stdout.take().expect("piped PresentMon stdout");
            let stderr = child.stderr.take().expect("piped PresentMon stderr");
            let latest = Arc::new(Mutex::new(None));
            let out = Arc::clone(&latest);
            thread::spawn(move || consume(BufReader::new(stdout), target.0, out));
            let diagnostic = thread::spawn(move || {
                let mut denied = false;
                let mut last = String::new();
                for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line);
                    let line = line.trim();
                    denied |= permission_denied(line);
                    if !line.is_empty() {
                        last = line.chars().take(240).collect();
                    }
                }
                (denied, last)
            });
            Ok(Self {
                target,
                session,
                executable,
                child,
                latest,
                diagnostic: Some(diagnostic),
                started: Instant::now(),
            })
        }

        pub fn ready_for_window_fallback(&self) -> bool {
            self.started.elapsed() >= Duration::from_secs(2)
        }

        pub fn waiting_too_long(&self) -> bool {
            self.started.elapsed() >= Duration::from_secs(8)
        }

        pub fn poll(&mut self) -> Result<Option<f32>, CaptureError> {
            if let Some(status) = self
                .child
                .try_wait()
                .map_err(|error| CaptureError::Other(error.to_string()))?
            {
                let (denied, message) = self
                    .diagnostic
                    .take()
                    .and_then(|worker| worker.join().ok())
                    .unwrap_or_default();
                if denied {
                    return Err(CaptureError::PermissionDenied);
                }
                return Err(CaptureError::Other(if message.is_empty() {
                    format!("PresentMon stopped ({status}).")
                } else {
                    format!("PresentMon stopped: {message}")
                }));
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
                    .args([
                        "--session_name",
                        self.session.as_str(),
                        "--terminate_existing_session",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    fn capture_command(
        executable: &std::path::Path,
        session: &str,
        image: &OsStr,
    ) -> std::process::Command {
        let mut command = background_command(executable);
        // PresentMon's PID option filters the lower-level ETW collector. Filtering its
        // CSV by PID keeps related compositor and driver events available for correlation.
        command.arg("--process_name").arg(image);
        command.args([
            "--session_name",
            session,
            "--stop_existing_session",
            "--v1_metrics",
            "--no_track_input",
            "--no_track_gpu",
            "--output_stdout",
            "--no_console_stats",
        ]);
        command
    }

    fn consume(reader: impl BufRead, pid: u32, output: Arc<Mutex<Option<Reading>>>) {
        let mut parser = super::PresentCsv::new(pid);
        let mut chains: HashMap<String, (u32, f64)> = HashMap::new();
        let mut last = None::<Instant>;
        for row in reader.split(b'\n').map_while(Result::ok) {
            let row = String::from_utf8_lossy(&row);
            let Some((address, ms)) = parser.frame(&row) else {
                continue;
            };
            let (count, time) = chains.entry(address.to_owned()).or_default();
            *count += 1;
            *time += ms;
            if last.is_none_or(|last| last.elapsed() >= Duration::from_millis(500)) {
                if let Some((count, time)) = chains.values().max_by_key(|(count, _)| *count)
                    && let Ok(mut latest) = output.lock()
                {
                    *latest = Some(Reading::new((1000.0 * f64::from(*count) / time) as f32));
                }
                last = Some(Instant::now());
                chains.clear();
            }
        }
    }

    #[cfg(test)]
    #[test]
    #[ignore = "requires the bundled Windows CLI and the upstream ETL fixture"]
    fn reads_fps_from_presentmon_process() {
        let executable = PathBuf::from(std::env::var_os("PERS_SMOKE_PRESENTMON").unwrap());
        let fixture = std::env::var_os("PERS_SMOKE_ETL").unwrap();
        let image = std::env::var_os("PERS_SMOKE_IMAGE").unwrap();
        let pid = std::env::var("PERS_SMOKE_PID").unwrap().parse().unwrap();
        let output = capture_command(&executable, &session_name(), &image)
            .arg("--etl_file")
            .arg(fixture)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let latest = Arc::new(Mutex::new(None));
        consume(
            BufReader::new(output.stdout.as_slice()),
            pid,
            Arc::clone(&latest),
        );
        let sample = latest.lock().unwrap();
        assert!(
            sample
                .as_ref()
                .is_some_and(|value| value.fps.is_finite() && value.fps > 0.0),
            "No FPS for PID {pid}: {}",
            String::from_utf8_lossy(&output.stdout[..output.stdout.len().min(800)])
        );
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

#[cfg(test)]
mod permission_tests {
    use super::permission_denied;

    #[test]
    fn recognizes_both_presentmon_permission_messages() {
        assert!(permission_denied(
            "error: failed to start trace session: access denied."
        ));
        assert!(permission_denied(
            r#""Performance Log Users" user group. View the readme for more details."#
        ));
        assert!(!permission_denied("error: invalid --session_name."));
    }
}

#[cfg(test)]
#[test]
fn present_csv_reads_frame_times_for_only_the_selected_pid() {
    let mut csv = PresentCsv::new(314);
    assert!(
        csv.frame("Application,ProcessID,SwapChainAddress,msBetweenPresents")
            .is_none()
    );
    assert!(csv.frame("javaw.exe,42,0x1,12").is_none());
    assert!(csv.frame("javaw.exe,314,0x2,NA").is_none());
    assert_eq!(csv.frame("my,game.exe,314,0x3,8.0"), Some(("0x3", 8.0)));
    assert!(
        csv.frame("Application,ProcessID,SwapChainAddress,FrameTime")
            .is_none()
    );
    assert_eq!(csv.frame("game.exe,314,0x4,16.0"), Some(("0x4", 16.0)));
}
