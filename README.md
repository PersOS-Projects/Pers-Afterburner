# Pers Afterburner

Pers Afterburner is a Rust desktop monitor for Windows and Linux. It shows the OS and architecture, CPU load and clock, memory usage, available GPU sensors, and measured game FPS. The app also shows these readings in a click-through game overlay.

## Download

Get the Windows x64 ZIP or Linux x64 TAR.GZ from [GitHub Releases](https://github.com/PersOS-Projects/Pers-Afterburner/releases/latest). Extract the archive first. On Windows, keep `PresentMon.exe` beside `pers-afterburner.exe`. On Linux, run `./pers-afterburner` from the extracted directory in a graphical session.

The Windows ZIP also contains `afterburner-ui.exe`, a Dioxus-based dashboard that reads the same settings and sensors as `pers-afterburner.exe`. It is an alternative front-end; the game overlay remains part of `pers-afterburner.exe`. Run either one, not both, so the overlay is not drawn twice.

## Dashboard

- **Applications → Games** discovers running supported games, including Minecraft Java and Bedrock, CS2, and GTA V.
- **Applications → All running** lists inspectable processes. Select one to see its CPU, memory, and PID. Choose **Track** to save an executable or enter a process name manually under **Tracked**. Your list and dashboard metric choices are saved locally.
- **Metrics** controls which cards are visible. Missing metrics show a dash when a driver or sensor cannot supply data.
- NVIDIA readings come from the driver’s `nvidia-smi` tool. Linux also reads DRM and hwmon sensors. Windows exposes GPU engine utilization through WDDM performance counters, with detailed temperature and VRAM readings for NVIDIA cards that expose them.

## Game overlay

Open **Game overlay** in the dashboard and turn on **Show in games**. Focus a supported game and the overlay will appear in the chosen corner. To use it with another game or program, select its running process under **Applications → All running**. Use **Game overlay → Overlay readings** to pick FPS, frame time, FPS graph, GPU usage and temperature, VRAM, CPU readings, RAM, or OS individually. **Metrics** controls the desktop dashboard cards. The overlay follows the selected game window and hides when you switch away.

**Overlay style** changes how the card looks. Its preview shows the real card over a mock game background, and every change is saved as you make it.

- **Font**: pick any installed `.ttf`, `.otf` or `.ttc` (Windows and Linux font folders are listed), or type the full path to a font file. **Font size** scales the card with the text.
- **Text colour**: one colour for the numbers, with an optional accent colour on each metric name, or turn the accents off for a single colour.
- **Background**: a solid colour with its own opacity, or **None (transparent)** so only the text sits on the game — useful when the game's own HUD is behind the card.
- **Placement and readings**: corner, show-in-games and which readings appear.

- Use windowed or borderless mode. The overlay is a separate desktop window and requires the desktop compositor to draw above the game.
- On Linux, log in to an X11 desktop session for the overlay. Start the game with the Gamescope launch option below to show the session's FPS in the overlay. Hardware readings work in ordinary X11 game windows too.
- On Windows, the included PresentMon CLI provides FPS for supported games. If PresentMon supplies no frame events, recognized games and manually selected apps can show **Window FPS** using Windows Graphics Capture. This measures frames delivered by Windows and can be limited by the display refresh rate. The app reads frame timestamps and discards frames without reading pixel data. Windows may show its capture border while this fallback runs.

## FPS

### Windows

Select a running game or application to start a per-process PresentMon capture, or leave game selection on automatic to follow the focused window. Switching to the dashboard keeps the last target. The Windows ZIP includes the official PresentMon CLI. For a source build, put the [PresentMon 2.3.1 executable](https://github.com/GameTechDev/PresentMon/releases/tag/v2.3.1) beside the app as `PresentMon.exe`, or set `PERS_PRESENTMON` to its absolute path for a standard-user session. Administrator sessions use the copy beside the app.

Windows ETW capture requires permission to record performance counters. If capture is denied, choose **Restart as administrator** in Pers Afterburner and approve the Windows prompt, then return to the game. To capture as a standard user, ask the PC administrator to add your Windows account to **Performance Log Users**, then sign out and back in. Graphics API, driver, and presentation mode affect capture coverage. Some OpenGL games, including Minecraft Java on some configurations, may require **Window FPS** in windowed or borderless mode.

### Linux

Install [Gamescope](https://github.com/ValveSoftware/gamescope) through your distribution and open the FPS card. Copy the generated Steam launch options or the terminal command prefix. For terminal launches, append your game's normal command after the prefix. Keep Pers Afterburner open while the game runs. The command points at the current app session and needs to be copied again after restarting Pers Afterburner.

The FPS reading is for the nested Gamescope session. Select a process separately in the app to inspect CPU and RAM. Gamescope generally needs a few hundred frames to report its first sample.

## Build and release

```sh
cargo test --locked
cargo build --release --locked
```

GitHub Actions builds and tests on Windows and Linux. A successful build from `main` publishes both archives and their SHA-256 checksums when the version in `Cargo.toml` is new. Update the version and lockfile together for a new release. Each successful build also keeps downloadable Actions artifacts.
