use crate::processes::{self, AppProcess};
use std::io;
use std::process::{Command, Output};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;
use sysinfo::{Components, CpuRefreshKind, System};

#[derive(Clone, Debug, Default)]
pub struct SystemStats {
    pub os: String,
    pub cpu_name: String,
    pub cpu: f32,
    pub cpu_mhz: u64,
    pub cpu_temp: Option<f32>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub apps: Vec<AppProcess>,
}

#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub load: Option<f32>,
    pub temp: Option<f32>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub clock: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct GraphicsStats {
    pub adapters: Vec<Gpu>,
    pub busiest_engine: Option<f32>,
}

pub struct Monitor {
    pub system: Arc<RwLock<SystemStats>>,
    pub graphics: Arc<RwLock<GraphicsStats>>,
}

impl Monitor {
    pub fn start() -> Self {
        let system = Arc::new(RwLock::new(SystemStats::default()));
        let graphics = Arc::new(RwLock::new(GraphicsStats::default()));
        let system_state = Arc::clone(&system);
        thread::spawn(move || {
            let os = operating_system();
            let mut sys = System::new();
            let mut sensors = Components::new_with_refreshed_list();
            loop {
                sys.refresh_cpu_specifics(CpuRefreshKind::everything());
                sys.refresh_memory();
                sensors.refresh(true);
                let cpu_temp = sensors
                    .list()
                    .iter()
                    .filter_map(|sensor| {
                        let name = sensor.label().to_ascii_lowercase();
                        let is_cpu = [
                            "coretemp",
                            "k10temp",
                            "tctl",
                            "tdie",
                            "package",
                            "cpu_thermal",
                            "cpu-thermal",
                        ]
                        .iter()
                        .any(|key| name.contains(key));
                        is_cpu.then(|| sensor.temperature()).flatten()
                    })
                    .filter(|temp| temp.is_finite())
                    .reduce(f32::max);
                let apps = processes::collect(&mut sys);
                let cpus = sys.cpus();
                let snapshot = SystemStats {
                    os: os.clone(),
                    cpu_name: cpus
                        .first()
                        .map_or_else(String::new, |cpu| cpu.brand().trim().to_owned()),
                    cpu: sys.global_cpu_usage(),
                    cpu_mhz: cpus
                        .iter()
                        .map(|cpu| cpu.frequency())
                        .max()
                        .unwrap_or_default(),
                    cpu_temp,
                    ram_used: sys.used_memory(),
                    ram_total: sys.total_memory(),
                    apps,
                };
                if let Ok(mut state) = system_state.write() {
                    *state = snapshot;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        let graphics_state = Arc::clone(&graphics);
        thread::spawn(move || {
            #[cfg(target_os = "linux")]
            let adapters = linux_adapters();
            #[cfg(windows)]
            let adapter_names = windows_adapters();
            loop {
                let mut adapters_with_metrics = nvidia_metrics();
                #[cfg(target_os = "linux")]
                {
                    let has_nvidia_metrics = !adapters_with_metrics.is_empty();
                    for (path, vendor, name) in &adapters {
                        if *vendor != "0x10de" || !has_nvidia_metrics {
                            adapters_with_metrics.push(linux_metrics(path, name));
                        }
                    }
                }
                #[cfg(windows)]
                for name in &adapter_names {
                    if !adapters_with_metrics.iter().any(|gpu| {
                        gpu.name.eq_ignore_ascii_case(name)
                            || (gpu.name.to_ascii_lowercase().contains("nvidia")
                                && name
                                    .to_ascii_lowercase()
                                    .contains(&gpu.name.to_ascii_lowercase()))
                    }) {
                        adapters_with_metrics.push(Gpu {
                            name: name.clone(),
                            ..Gpu::default()
                        });
                    }
                }
                let snapshot = GraphicsStats {
                    adapters: adapters_with_metrics,
                    #[cfg(windows)]
                    busiest_engine: windows_gpu_load(),
                    #[cfg(not(windows))]
                    busiest_engine: None,
                };
                if let Ok(mut state) = graphics_state.write() {
                    *state = snapshot;
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
        Self { system, graphics }
    }
}

fn operating_system() -> String {
    let arch = match System::cpu_arch().as_str() {
        "x86_64" | "amd64" => "x64".to_owned(),
        platform => platform.to_owned(),
    };
    #[cfg(windows)]
    {
        let name = powershell("(Get-CimInstance Win32_OperatingSystem).Caption")
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches("Microsoft ").to_owned())
            .unwrap_or_else(|| System::long_os_version().unwrap_or_else(|| "Windows".into()));
        format!("{name} {arch}")
    }
    #[cfg(not(windows))]
    {
        let kernel = System::kernel_version().unwrap_or_else(|| "unknown".into());
        let distro = System::name().unwrap_or_else(|| "Linux".into());
        if distro == "Linux" {
            format!("Linux kernel {kernel} ({arch})")
        } else {
            format!("Linux kernel {kernel}  ·  {distro} ({arch})")
        }
    }
}

pub fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = &mut command;
    command
}

fn stdout(result: io::Result<Output>) -> Option<String> {
    let output = result.ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn nvidia_metrics() -> Vec<Gpu> {
    #[cfg(windows)]
    let mut command = {
        let trusted =
            crate::windows::system_directory().map(|directory| directory.join("nvidia-smi.exe"));
        if let Some(executable) = trusted.filter(|path| path.is_file()) {
            background_command(executable)
        } else if crate::windows::elevated() {
            return Vec::new();
        } else {
            background_command("nvidia-smi")
        }
    };
    #[cfg(not(windows))]
    let mut command = background_command("nvidia-smi");
    command.args([
        "--query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total,clocks.gr",
        "--format=csv,noheader,nounits",
    ]);
    stdout(command.output())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(',').map(str::trim);
            Some(Gpu {
                name: fields.next()?.to_owned(),
                load: fields.next()?.parse().ok(),
                temp: fields.next()?.parse().ok(),
                vram_used: fields
                    .next()?
                    .parse::<u64>()
                    .ok()
                    .map(|mb| mb * 1024 * 1024),
                vram_total: fields
                    .next()?
                    .parse::<u64>()
                    .ok()
                    .map(|mb| mb * 1024 * 1024),
                clock: fields.next()?.parse().ok(),
            })
        })
        .collect()
}

#[cfg(windows)]
fn powershell(script: &str) -> Option<String> {
    let system = crate::windows::system_directory()?;
    let powershell = system.join(r"WindowsPowerShell\v1.0");
    stdout(
        background_command(powershell.join("powershell.exe"))
            .env("PSModulePath", powershell.join("Modules"))
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ])
            .output(),
    )
}

#[cfg(windows)]
fn windows_adapters() -> Vec<String> {
    powershell("Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }")
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(windows)]
fn windows_gpu_load() -> Option<f32> {
    powershell(r"
        $load = @{}
        Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
            ForEach-Object {
                if ($_.Name -match '^[^_]+_[^_]+_(luid_.+)$') {
                    $load[$Matches[1]] += [int]$_.UtilizationPercentage
                }
            }
        if ($load.Count) { ($load.Values | Measure-Object -Maximum).Maximum }
    ")?.parse::<f32>().ok().map(|load| load.clamp(0.0, 100.0))
}

#[cfg(target_os = "linux")]
fn linux_adapters() -> Vec<(std::path::PathBuf, &'static str, String)> {
    use std::fs;
    let pci = stdout(background_command("lspci").arg("-D").output()).unwrap_or_default();
    let mut cards: Vec<_> = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("card"))
                .is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
                })
        })
        .collect();
    cards.sort_by_key(|card| card.file_name());
    cards
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path().join("device");
            let chip = fs::read_to_string(path.join("vendor")).ok()?;
            let (vendor, vendor_name) = match chip.trim() {
                "0x10de" => ("0x10de", "NVIDIA"),
                "0x1002" => ("0x1002", "AMD"),
                "0x8086" => ("0x8086", "Intel"),
                _ => ("other", "Graphics adapter"),
            };
            let device = fs::canonicalize(&path).ok()?;
            let address = device.file_name()?.to_str()?;
            let name = pci
                .lines()
                .find_map(|line| line.strip_prefix(address))
                .and_then(|line| line.split_once(": ").map(|(_, name)| name.to_owned()))
                .unwrap_or_else(|| {
                    format!("{vendor_name} · {}", entry.file_name().to_string_lossy())
                });
            Some((path, vendor, name))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_metrics(path: &std::path::Path, name: &str) -> Gpu {
    use std::fs;
    let read = |file: &str| fs::read_to_string(path.join(file)).ok();
    let temp = fs::read_dir(path.join("hwmon"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| fs::read_to_string(entry.path().join("temp1_input")).ok())
        .find_map(|value| value.trim().parse::<f32>().ok().map(|v| v / 1000.0));
    let clock = read("pp_dpm_sclk")
        .and_then(|text| {
            text.lines()
                .find(|line| line.contains('*'))
                .and_then(|line| {
                    line.split_whitespace()
                        .nth(1)?
                        .to_ascii_lowercase()
                        .trim_end_matches("mhz")
                        .parse()
                        .ok()
                })
        })
        .or_else(|| {
            let card = path.parent()?;
            fs::read_to_string(card.join("gt_cur_freq_mhz"))
                .ok()?
                .trim()
                .parse()
                .ok()
        });
    Gpu {
        name: name.to_owned(),
        load: read("gpu_busy_percent").and_then(|s| s.trim().parse().ok()),
        temp,
        vram_used: read("mem_info_vram_used").and_then(|s| s.trim().parse().ok()),
        vram_total: read("mem_info_vram_total").and_then(|s| s.trim().parse().ok()),
        clock,
    }
}
