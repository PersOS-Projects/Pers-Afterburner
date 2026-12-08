# Pers Afterburner

Pers Afterburner is a Rust desktop monitor for Windows and Linux. It shows the OS and architecture, CPU load and clock, memory usage, available GPU sensors, and measured game FPS. All readings appear inside the app window.

## Download

Get the Windows x64 ZIP or Linux x64 TAR.GZ from [GitHub Releases](https://github.com/PersOS-Projects/Pers-Afterburner/releases/latest). Extract the archive first. On Windows, keep `PresentMon.exe` beside `pers-afterburner.exe`. On Linux, run `./pers-afterburner` from the extracted directory in a graphical session.

## Dashboard

- **Applications → Games** discovers running supported games, including Minecraft Java and Bedrock, CS2, and GTA V.
- **Applications → All running** lists inspectable processes. Select one to see its CPU, memory, and PID. Choose **Track** to save an executable or enter a process name manually under **Tracked**. Your list and dashboard metric choices are saved locally.
- **Metrics** controls which cards are visible. Missing metrics show a dash when a driver or sensor cannot supply data.
- NVIDIA readings come from the driver’s `nvidia-smi` tool. Linux also reads DRM and hwmon sensors. Windows exposes GPU engine utilization through WDDM performance counters, with detailed temperature and VRAM readings for NVIDIA cards that expose them.

## FPS

### Windows

Select a running game or application to start a per-process PresentMon capture, or leave game selection on automatic to follow the first detected game. The Windows ZIP includes the official PresentMon CLI. For a source build, put the [PresentMon 2.3.1 executable](https://github.com/GameTechDev/PresentMon/releases/tag/v2.3.1) beside the app as `PresentMon.exe`, or set `PERS_PRESENTMON` to its absolute path.

Windows ETW capture requires permission to record performance counters. If capture is denied, use a Windows account in the **Performance Log Users** group and sign out and back in after any group change. Graphics API, driver, and presentation mode affect capture coverage. Some OpenGL games, including Minecraft Java on some configurations, may be detected without yielding frame events.

### Linux

Install [Gamescope](https://github.com/ValveSoftware/gamescope) through your distribution and open the FPS card. Copy the generated Steam launch options or the terminal command prefix. For terminal launches, append your game's normal command after the prefix. Keep Pers Afterburner open while the game runs. The command points at the current app session and needs to be copied again after restarting Pers Afterburner.

The FPS reading is for the nested Gamescope session. Select a process separately in the app to inspect CPU and RAM. Gamescope generally needs a few hundred frames to report its first sample.

## Build and release

```sh
cargo test --locked
cargo build --release --locked
```

GitHub Actions builds and tests on Windows and Linux. A successful build from `main` publishes both archives and their SHA-256 checksums when the version in `Cargo.toml` is new. Update the version and lockfile together for a new release. Each successful build also keeps downloadable Actions artifacts.
