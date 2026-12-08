use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug)]
pub struct AppProcess {
    pub pid: u32,
    #[cfg(target_os = "linux")]
    pub parent: Option<u32>,
    pub start: u64,
    pub image: String,
    pub executable: Option<PathBuf>,
    pub game: Option<&'static str>,
    pub cpu: f32,
    pub memory: u64,
}

impl AppProcess {
    pub fn label(&self) -> &str {
        self.game.unwrap_or(&self.image)
    }

    pub fn identity(&self) -> (u32, u64) {
        (self.pid, self.start)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub tracked: Vec<TrackedApp>,
    pub metrics: HiddenMetrics,
    pub overlay: crate::overlay::OverlaySettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TrackedApp {
    pub name: String,
    pub image: String,
    pub executable: Option<PathBuf>,
    pub detected_game: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct HiddenMetrics {
    pub fps: bool,
    pub gpu: bool,
    pub cpu: bool,
    pub ram: bool,
}

impl Settings {
    fn path() -> Option<PathBuf> {
        directories::ProjectDirs::from("io", "PersOS", "Pers Afterburner")
            .map(|dirs| dirs.config_dir().join("settings.json"))
    }

    pub fn load() -> (Self, String) {
        let Some(path) = Self::path() else {
            return (Self::default(), "Settings directory unavailable.".into());
        };
        match fs::read(path) {
            Ok(data) => serde_json::from_slice::<Self>(&data)
                .map(|settings| (settings, String::new()))
                .unwrap_or_else(|error| {
                    (Self::default(), format!("Could not read settings: {error}"))
                }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (Self::default(), String::new())
            }
            Err(error) => (Self::default(), format!("Could not read settings: {error}")),
        }
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let path = Self::path().ok_or("Settings directory unavailable")?;
        let directory = path.parent().ok_or("Settings directory unavailable")?;
        fs::create_dir_all(directory)?;
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)?;
        Ok(())
    }
}

impl TrackedApp {
    pub fn matches(&self, app: &AppProcess) -> bool {
        if let Some(game) = &self.detected_game {
            return app.game == Some(game.as_str());
        }
        match (&self.executable, &app.executable) {
            (Some(expected), Some(actual)) => {
                if cfg!(windows) {
                    expected
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&actual.to_string_lossy())
                } else {
                    expected == actual
                }
            }
            (Some(_), None) => false,
            (None, _) => image_key(&self.image) == image_key(&app.image),
        }
    }
}

fn image_key(image: &str) -> String {
    let name = image.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

fn detect_game(image: &str, arguments: &[std::ffi::OsString]) -> Option<&'static str> {
    let name = image_key(image);
    // Launchers and dedicated servers don't provide the game's present events.
    if name == "java" || name == "javaw" {
        return arguments
            .iter()
            .any(|arg| {
                matches!(
                    arg.to_str(),
                    Some(
                        "net.minecraft.client.main.Main"
                            | "net.fabricmc.loader.impl.launch.knot.KnotClient"
                            | "net.fabricmc.loader.launch.knot.KnotClient"
                            | "org.quiltmc.loader.impl.launch.knot.KnotClient"
                            | "forgeclient"
                            | "fmlclient"
                            | "neoforgeclient"
                            | "fabricclient"
                    )
                )
            })
            .then_some("Minecraft Java");
    }

    match name.as_str() {
        "minecraft.windows" | "mcpelauncher-client" => Some("Minecraft Bedrock"),
        "cs2" => Some("Counter-Strike 2"),
        "gta5" | "gta5_enhanced" | "fivem_gtaprocess" => Some("Grand Theft Auto V"),
        "fortniteclient-win64-shipping" => Some("Fortnite"),
        "valorant-win64-shipping" => Some("Valorant"),
        "robloxplayerbeta" => Some("Roblox"),
        "rocketleague" => Some("Rocket League"),
        "terraria" | "terrariabin" => Some("Terraria"),
        "eldenring" => Some("Elden Ring"),
        "cyberpunk2077" => Some("Cyberpunk 2077"),
        "overwatch" => Some("Overwatch"),
        _ => None,
    }
}

pub fn collect(system: &mut System) -> Vec<AppProcess> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut processes: Vec<_> = system
        .processes()
        .values()
        .filter_map(|process| {
            let pid = process.pid().as_u32();
            if pid == 0
                || pid == std::process::id()
                || process.exe().is_none() && process.cmd().is_empty()
            {
                return None;
            }
            let image = process.name().to_string_lossy().into_owned();
            // Wine often reports the Linux loader as the executable but retains the game image name.
            let game = detect_game(&image, process.cmd()).or_else(|| {
                process
                    .exe()?
                    .file_name()?
                    .to_str()
                    .and_then(|name| detect_game(name, process.cmd()))
            });
            Some(AppProcess {
                pid,
                #[cfg(target_os = "linux")]
                parent: process.parent().map(|pid| pid.as_u32()),
                start: process.start_time(),
                image,
                executable: process.exe().map(PathBuf::from),
                game,
                cpu: process.cpu_usage() / system.cpus().len().max(1) as f32,
                memory: process.memory(),
            })
        })
        .collect();
    processes.sort_by_cached_key(|app| {
        (
            app.game.is_none(),
            app.label().to_ascii_lowercase(),
            app.pid,
        )
    });
    processes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn distinguishes_minecraft_clients_from_servers_and_launchers() {
        let args = |arg: &str| [OsString::from(arg)];
        assert_eq!(
            detect_game("javaw.exe", &args("net.minecraft.client.main.Main")),
            Some("Minecraft Java")
        );
        assert_eq!(
            detect_game(
                "java",
                &args("net.fabricmc.loader.impl.launch.knot.KnotClient")
            ),
            Some("Minecraft Java")
        );
        assert_eq!(
            detect_game("java", &args("net.minecraft.server.Main")),
            None
        );
        assert_eq!(detect_game("MinecraftLauncher.exe", &[]), None);
        assert_eq!(
            detect_game("Minecraft.Windows.exe", &[]),
            Some("Minecraft Bedrock")
        );
    }
}
