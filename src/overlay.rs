use crate::processes::HiddenMetrics;
use crate::telemetry::{GraphicsStats, SystemStats};
use crate::{BLUE, LILAC, MINT, MUTED, TEXT, gib};
use eframe::egui::{self, Color32, FontId, Pos2, RichText, Vec2, ViewportBuilder, ViewportClass};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopRight => "Top right",
            Self::BottomLeft => "Bottom left",
            Self::BottomRight => "Bottom right",
        }
    }

    fn position(self, target: Foreground, size: Vec2, scale: f32) -> Pos2 {
        let inset = 12.0;
        let width = target.width as f32 / scale;
        let height = target.height as f32 / scale;
        let x = match self {
            Self::TopLeft | Self::BottomLeft => inset,
            Self::TopRight | Self::BottomRight => (width - size.x - inset).max(inset),
        };
        let y = match self {
            Self::TopLeft | Self::TopRight => inset,
            Self::BottomLeft | Self::BottomRight => (height - size.y - inset).max(inset),
        };
        egui::pos2(target.x as f32 / scale + x, target.y as f32 / scale + y)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct OverlaySettings {
    pub enabled: bool,
    pub corner: Corner,
    pub readings: Option<OverlayReadings>,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            corner: Corner::TopLeft,
            readings: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct OverlayReadings {
    pub fps: bool,
    pub frame_time: bool,
    pub fps_graph: bool,
    pub gpu_load: bool,
    pub gpu_temperature: bool,
    pub vram: bool,
    pub cpu_load: bool,
    pub cpu_clock: bool,
    pub cpu_temperature: bool,
    pub ram: bool,
    pub os: bool,
}

impl Default for OverlayReadings {
    fn default() -> Self {
        Self::from_dashboard(&HiddenMetrics::default())
    }
}

impl OverlayReadings {
    pub fn from_dashboard(hidden: &HiddenMetrics) -> Self {
        Self {
            fps: !hidden.fps,
            frame_time: !hidden.fps,
            fps_graph: !hidden.fps,
            gpu_load: !hidden.gpu,
            gpu_temperature: !hidden.gpu,
            vram: !hidden.gpu,
            cpu_load: !hidden.cpu,
            cpu_clock: !hidden.cpu,
            cpu_temperature: !hidden.cpu,
            ram: !hidden.ram,
            os: true,
        }
    }

    pub fn controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        for (reading, label) in [
            (&mut self.fps, "FPS"),
            (&mut self.frame_time, "Frame time"),
            (&mut self.fps_graph, "FPS graph"),
            (&mut self.gpu_load, "GPU usage"),
            (&mut self.gpu_temperature, "GPU temperature"),
            (&mut self.vram, "VRAM usage"),
            (&mut self.cpu_load, "CPU usage"),
            (&mut self.cpu_clock, "CPU clock"),
            (&mut self.cpu_temperature, "CPU temperature"),
            (&mut self.ram, "RAM usage"),
            (&mut self.os, "Operating system"),
        ] {
            changed |= ui.checkbox(reading, label).changed();
        }
        changed
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Foreground {
    pub pid: u32,
    #[cfg(windows)]
    pub handle: isize,
    #[cfg(windows)]
    pub minecraft_title: bool,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

pub use platform::WindowTracker;

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetClientRect, GetForegroundWindow, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    #[derive(Default)]
    pub struct WindowTracker;

    impl WindowTracker {
        pub fn available(&self) -> bool {
            true
        }

        pub fn foreground(&self) -> Option<Foreground> {
            // These calls only query the currently active window and its client area.
            unsafe {
                let hwnd = GetForegroundWindow();
                if hwnd.is_null() || IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
                    return None;
                }
                let mut pid = 0;
                let mut rect = RECT::default();
                let mut origin = POINT::default();
                if GetWindowThreadProcessId(hwnd, &mut pid) == 0
                    || pid == std::process::id()
                    || GetClientRect(hwnd, &mut rect) == 0
                    || ClientToScreen(hwnd, &mut origin) == 0
                {
                    return None;
                }
                // Windows can host a packaged game's client inside an ApplicationFrameHost window.
                let client = FindWindowExW(
                    hwnd,
                    std::ptr::null_mut(),
                    windows_sys::w!("Windows.UI.Core.CoreWindow"),
                    std::ptr::null(),
                );
                if !client.is_null() && IsWindowVisible(client) != 0 {
                    let mut client_pid = 0;
                    if GetWindowThreadProcessId(client, &mut client_pid) != 0 && client_pid != 0 {
                        pid = client_pid;
                    }
                }
                let mut title = [0_u16; 128];
                let length = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
                let minecraft_title = length > 0
                    && String::from_utf16_lossy(&title[..length as usize])
                        .to_ascii_lowercase()
                        .starts_with("minecraft");
                Some(Foreground {
                    pid,
                    handle: hwnd as isize,
                    minecraft_title,
                    x: origin.x,
                    y: origin.y,
                    width: u32::try_from(rect.right - rect.left).ok()?,
                    height: u32::try_from(rect.bottom - rect.top).ok()?,
                })
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window};
    use x11rb::rust_connection::RustConnection;

    #[derive(Default)]
    pub struct WindowTracker(Option<X11>);

    impl WindowTracker {
        pub fn connect() -> Self {
            // Native Wayland windows don't expose foreground positions to regular clients.
            if std::env::var("XDG_SESSION_TYPE").is_ok_and(|session| session == "wayland")
                || std::env::var_os("WAYLAND_DISPLAY").is_some()
            {
                return Self::default();
            }
            Self(X11::connect())
        }

        pub fn available(&self) -> bool {
            self.0.is_some()
        }

        pub fn foreground(&self) -> Option<Foreground> {
            self.0.as_ref()?.foreground()
        }
    }

    struct X11 {
        connection: RustConnection,
        root: Window,
        active: Atom,
        pid: Atom,
    }

    impl X11 {
        fn connect() -> Option<Self> {
            let (connection, screen) = x11rb::connect(None).ok()?;
            let active = connection
                .intern_atom(false, b"_NET_ACTIVE_WINDOW")
                .ok()?
                .reply()
                .ok()?
                .atom;
            let pid = connection
                .intern_atom(false, b"_NET_WM_PID")
                .ok()?
                .reply()
                .ok()?
                .atom;
            let root = connection.setup().roots.get(screen)?.root;
            Some(Self {
                connection,
                root,
                active,
                pid,
            })
        }

        fn property(&self, window: Window, atom: Atom, kind: AtomEnum) -> Option<u32> {
            self.connection
                .get_property(false, window, atom, kind, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        }

        fn foreground(&self) -> Option<Foreground> {
            let mut window = self
                .property(self.root, self.active, AtomEnum::WINDOW)
                .or_else(|| {
                    // With no EWMH window manager, use the X keyboard focus instead.
                    Some(self.connection.get_input_focus().ok()?.reply().ok()?.focus)
                })?;
            let mut pid = None;
            for _ in 0..12 {
                if window == self.root || window <= 1 {
                    return None;
                }
                pid = self.property(window, self.pid, AtomEnum::CARDINAL);
                if pid.is_some() {
                    break;
                }
                window = self
                    .connection
                    .query_tree(window)
                    .ok()?
                    .reply()
                    .ok()?
                    .parent;
            }
            let pid = pid.filter(|pid| *pid != 0 && *pid != std::process::id())?;
            let geometry = self.connection.get_geometry(window).ok()?.reply().ok()?;
            let origin = self
                .connection
                .translate_coordinates(window, self.root, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            Some(Foreground {
                pid,
                x: i32::from(origin.dst_x),
                y: i32::from(origin.dst_y),
                width: u32::from(geometry.width),
                height: u32::from(geometry.height),
            })
        }
    }
}

pub struct Display<'a> {
    pub fps: Option<f32>,
    pub history: &'a VecDeque<Option<f32>>,
    pub system: &'a SystemStats,
    pub graphics: &'a GraphicsStats,
    pub metrics: OverlayReadings,
    pub fps_unavailable: &'static str,
    pub fps_label: &'static str,
}

impl Display<'_> {
    pub fn show(&self, ctx: &egui::Context, target: Foreground, corner: Corner) {
        let rows = self.rows();
        if rows.is_empty() && !self.metrics.fps_graph {
            return;
        }
        let size = egui::vec2(
            270.0,
            18.0 * rows.len() as f32 + 22.0 + if self.metrics.fps_graph { 23.0 } else { 0.0 },
        );
        if target.width < 100 || target.height < 80 {
            return;
        }

        let id = egui::ViewportId::from_hash_of("pers-game-overlay");
        let zoom = ctx.zoom_factor();
        let scale = ctx.input(|i| {
            i.raw
                .viewports
                .get(&id)
                .and_then(|v| v.native_pixels_per_point)
                .or(i.viewport().native_pixels_per_point)
                .unwrap_or(1.0)
        }) * zoom;
        // Stay inside the game's window: a window too small for the overlay
        // gets none rather than one hanging over the desktop beside it.
        if target.width as f32 / scale < size.x + 24.0
            || target.height as f32 / scale < size.y + 24.0
        {
            return;
        }
        let position = corner.position(target, size, scale);
        let builder = ViewportBuilder::default()
            .with_title("Pers Afterburner Overlay")
            .with_inner_size(size)
            .with_position(position)
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_active(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(true);
        #[cfg(target_os = "linux")]
        let builder = builder.with_window_type(egui::X11WindowType::Notification);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == ViewportClass::Embedded {
                return;
            }
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(13, 19, 27, 204))
                        .inner_margin(egui::Margin::symmetric(10, 7)),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (label, text, color) in &rows {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*label).strong().color(*color).size(12.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .color(TEXT)
                                        .font(FontId::monospace(11.5)),
                                )
                                .truncate(),
                            );
                        });
                    }
                    if self.metrics.fps_graph {
                        self.chart(ui);
                    }
                });
        });
    }

    fn rows(&self) -> Vec<(&'static str, String, Color32)> {
        let mut rows = Vec::new();
        let unavailable = self.fps_unavailable;
        let fps = self.fps.filter(|value| value.is_finite() && *value > 0.0);
        if self.metrics.fps || self.metrics.frame_time {
            let frame_label = if self.fps_label == "Window FPS" {
                "Window frame time"
            } else {
                "Frame time"
            };
            let (label, text) = match (self.metrics.fps, self.metrics.frame_time, fps) {
                (true, true, Some(value)) => (
                    self.fps_label,
                    format!("{value:.0}  /  {:.1} ms", 1000.0 / value),
                ),
                (true, _, Some(value)) => (self.fps_label, format!("{value:.0}")),
                (false, _, Some(value)) => (frame_label, format!("{:.1} ms", 1000.0 / value)),
                (true, _, None) => (self.fps_label, unavailable.into()),
                (false, _, None) => (frame_label, unavailable.into()),
            };
            rows.push((label, text, MINT));
        }
        if self.metrics.gpu_load || self.metrics.gpu_temperature || self.metrics.vram {
            let gpu = self
                .graphics
                .adapters
                .iter()
                .max_by(|a, b| a.load.unwrap_or(-1.0).total_cmp(&b.load.unwrap_or(-1.0)));
            let load = gpu
                .and_then(|gpu| gpu.load)
                .or(self.graphics.busiest_engine);
            let mut parts = Vec::new();
            if self.metrics.gpu_load {
                parts.push(load.map_or("— %".into(), |load| format!("{load:.0}%")));
            }
            if self.metrics.gpu_temperature {
                parts.push(
                    gpu.and_then(|gpu| gpu.temp)
                        .map_or("— °C".into(), |temp| format!("{temp:.0} °C")),
                );
            }
            if self.metrics.vram {
                parts.push(
                    gpu.and_then(|gpu| gpu.vram_used)
                        .map_or("— VRAM".into(), |vram| format!("{} VRAM", gib(vram))),
                );
            }
            rows.push(("GPU", parts.join("  "), LILAC));
        }
        if self.metrics.cpu_load || self.metrics.cpu_clock || self.metrics.cpu_temperature {
            let mut parts = Vec::new();
            if self.metrics.cpu_load {
                let text = if self.system.cpu_name.is_empty() {
                    "— %".into()
                } else {
                    format!("{:.0}%", self.system.cpu)
                };
                parts.push(text);
            }
            if self.metrics.cpu_clock {
                let text = if self.system.cpu_mhz == 0 {
                    "— MHz".into()
                } else {
                    format!("{} MHz", self.system.cpu_mhz)
                };
                parts.push(text);
            }
            if self.metrics.cpu_temperature {
                parts.push(
                    self.system
                        .cpu_temp
                        .map_or("— °C".into(), |temp| format!("{temp:.0} °C")),
                );
            }
            rows.push(("CPU", parts.join("  "), BLUE));
        }
        if self.metrics.ram {
            let detail = if self.system.ram_total == 0 {
                "—".into()
            } else {
                format!(
                    "{} / {}",
                    gib(self.system.ram_used),
                    gib(self.system.ram_total)
                )
            };
            rows.push(("RAM", detail, MINT));
        }
        if self.metrics.os && !self.system.os.is_empty() {
            rows.push((
                "OS",
                self.system
                    .os
                    .split("  ·  ")
                    .next()
                    .unwrap_or(&self.system.os)
                    .into(),
                MUTED,
            ));
        }
        rows
    }

    fn chart(&self, ui: &mut egui::Ui) {
        let (response, painter) =
            ui.allocate_painter(Vec2::new(ui.available_width(), 22.0), egui::Sense::hover());
        let area = response.rect.shrink(1.0);
        let range = self
            .history
            .iter()
            .flatten()
            .copied()
            .fold(60.0_f32, f32::max);
        painter.hline(
            area.x_range(),
            area.bottom(),
            egui::Stroke::new(1.0_f32, MUTED.gamma_multiply(0.35)),
        );
        let mut last = None;
        for (index, fps) in self.history.iter().enumerate() {
            let point = fps.map(|fps| {
                egui::pos2(
                    area.right() - (self.history.len() - index - 1) as f32 * area.width() / 59.0,
                    area.bottom() - fps / range * area.height(),
                )
            });
            if let (Some(a), Some(b)) = (last, point) {
                painter.line_segment([a, b], egui::Stroke::new(1.5_f32, MINT));
            }
            last = point;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_can_show_frame_time_without_fps_or_hardware_rows() {
        let options: OverlayReadings = serde_json::from_str(
            r#"{
            "fps": false, "frame_time": true, "fps_graph": false,
            "gpu_load": false, "gpu_temperature": false, "vram": false,
            "cpu_load": false, "cpu_clock": false, "cpu_temperature": false,
            "ram": false, "os": false
        }"#,
        )
        .unwrap();
        let hidden = HiddenMetrics {
            fps: true,
            gpu: true,
            cpu: true,
            ram: true,
        };
        let old = OverlayReadings::from_dashboard(&hidden);
        assert!(!old.fps && !old.frame_time && !old.fps_graph);
        let display = Display {
            fps: Some(125.0),
            history: &VecDeque::new(),
            system: &SystemStats::default(),
            graphics: &GraphicsStats::default(),
            metrics: options,
            fps_unavailable: "Permission needed",
            fps_label: "FPS",
        };
        assert_eq!(display.rows(), vec![("Frame time", "8.0 ms".into(), MINT)]);
        let blocked = Display {
            fps: None,
            ..display
        };
        assert_eq!(
            blocked.rows(),
            vec![("Frame time", "Permission needed".into(), MINT)]
        );
    }
}
