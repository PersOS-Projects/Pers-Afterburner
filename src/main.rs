#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod fonts;
mod fps;
mod overlay;
mod processes;
mod telemetry;
#[cfg(any(windows, test))]
mod window_fps;
#[cfg(windows)]
mod windows;

use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Layout, RichText, Stroke, Vec2};
use processes::{AppProcess, Settings, TrackedApp};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use telemetry::{GraphicsStats, Monitor, SystemStats};

const BACKGROUND: Color32 = Color32::from_rgb(15, 20, 29);
const SURFACE: Color32 = Color32::from_rgb(24, 32, 45);
const EDGE: Color32 = Color32::from_rgb(45, 59, 77);
const TEXT: Color32 = Color32::from_rgb(233, 241, 252);
const MUTED: Color32 = Color32::from_rgb(159, 178, 202);
const MINT: Color32 = Color32::from_rgb(105, 235, 186);
const BLUE: Color32 = Color32::from_rgb(112, 175, 253);
const LILAC: Color32 = Color32::from_rgb(192, 167, 255);
#[cfg(windows)]
const CAPTURE_RETRY: Duration = Duration::from_secs(3);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1040.0, 780.0])
            .with_min_inner_size([620.0, 510.0])
            // Child viewports share the root GL configuration and need an alpha channel.
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native(
        "Pers Afterburner",
        options,
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.panel_fill = BACKGROUND;
            style.visuals.window_fill = SURFACE;
            style.visuals.override_text_color = Some(TEXT);
            style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, EDGE);
            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(35, 46, 63);
            style.visuals.selection.bg_fill = Color32::from_rgb(35, 75, 76);
            style.visuals.selection.stroke = Stroke::new(1.0_f32, MINT);
            style.spacing.item_spacing = Vec2::new(11.0, 9.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
            cc.egui_ctx.set_style(style);
            Ok(Box::new(Dashboard::new()))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Applications,
    Overlay,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Games,
    Tracked,
    Running,
}

struct Dashboard {
    monitor: Monitor,
    settings: Settings,
    settings_message: String,
    page: Page,
    applied_font: Option<Option<PathBuf>>,
    font_path_input: String,
    font_choices: Option<Vec<PathBuf>>,
    font_message: String,
    filter: Filter,
    search: String,
    manual: String,
    selection: Option<(u32, u64)>,
    last_target: Option<(u32, u64)>,
    window_tracker: overlay::WindowTracker,
    foreground: Option<overlay::Foreground>,
    foreground_checked: Option<Instant>,
    capture: Option<fps::Capture>,
    capture_status: String,
    #[cfg(windows)]
    failed_capture: Option<(u32, u64)>,
    #[cfg(windows)]
    retry_at: Option<Instant>,
    #[cfg(windows)]
    capture_permission_denied: bool,
    #[cfg(windows)]
    capture_dialog_message: Option<String>,
    #[cfg(windows)]
    window_fps: Option<window_fps::WindowFps>,
    #[cfg(windows)]
    using_window_fps: bool,
    fps: Option<f32>,
    history: VecDeque<Option<f32>>,
    last_sample: Option<Instant>,
}

fn pick_target<'a>(
    apps: &'a [AppProcess],
    selection: Option<(u32, u64)>,
    last_target: Option<(u32, u64)>,
    foreground_pid: Option<u32>,
) -> Option<&'a AppProcess> {
    match selection {
        Some(identity) => apps.iter().find(|app| app.identity() == identity),
        None => foreground_pid
            .and_then(|pid| apps.iter().find(|app| app.pid == pid))
            .or_else(|| apps.iter().find(|app| last_target == Some(app.identity())))
            .or_else(|| apps.iter().find(|app| app.game.is_some())),
    }
}

impl Dashboard {
    fn new() -> Self {
        let (mut settings, settings_message) = Settings::load();
        settings
            .overlay
            .readings
            .get_or_insert_with(|| overlay::OverlayReadings::from_dashboard(&settings.metrics));
        #[cfg(target_os = "linux")]
        let (capture, capture_status) = match fps::Capture::start() {
            Ok(capture) => (Some(capture), "Waiting for a Gamescope session.".into()),
            Err(error) => (
                None,
                format!("Could not open the Gamescope reader: {error}"),
            ),
        };
        #[cfg(windows)]
        let (capture, capture_status) = (None, String::new());
        Self {
            monitor: Monitor::start(),
            settings,
            settings_message,
            page: Page::Overview,
            applied_font: None,
            font_path_input: String::new(),
            font_choices: None,
            font_message: String::new(),
            filter: Filter::Games,
            search: String::new(),
            manual: String::new(),
            #[cfg(windows)]
            selection: windows::resumed_target(),
            #[cfg(not(windows))]
            selection: None,
            last_target: None,
            #[cfg(windows)]
            window_tracker: overlay::WindowTracker,
            #[cfg(target_os = "linux")]
            window_tracker: overlay::WindowTracker::connect(),
            foreground: None,
            foreground_checked: None,
            capture,
            capture_status,
            #[cfg(windows)]
            failed_capture: None,
            #[cfg(windows)]
            retry_at: None,
            #[cfg(windows)]
            capture_permission_denied: false,
            #[cfg(windows)]
            capture_dialog_message: None,
            #[cfg(windows)]
            window_fps: None,
            #[cfg(windows)]
            using_window_fps: false,
            fps: None,
            history: VecDeque::new(),
            last_sample: None,
        }
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        let path = self.settings.overlay.style.font_path.clone();
        if self.applied_font.as_ref() == Some(&path) {
            return;
        }
        let (fonts, error) = fonts::definitions(path.as_deref());
        ctx.set_fonts(fonts);
        self.font_message = error.unwrap_or_default();
        self.applied_font = Some(path);
    }

    fn preview_display<'a>(
        &'a self,
        system: &'a SystemStats,
        graphics: &'a GraphicsStats,
    ) -> overlay::Display<'a> {
        overlay::Display {
            fps: self.fps,
            history: &self.history,
            system,
            graphics,
            metrics: self.settings.overlay.readings.unwrap_or_default(),
            fps_label: self.fps_label(),
            fps_unavailable: "—",
        }
    }

    fn overlay_page(&mut self, ui: &mut egui::Ui, system: &SystemStats, graphics: &GraphicsStats) {
        let mut changed = false;
        let style_snapshot = self.settings.overlay.style.clone();
        let display = self.preview_display(system, graphics);
        card(ui, |ui| {
            title(ui, "Preview", MINT);
            ui.label(
                RichText::new("The in-game card, drawn over a mock game background.").color(MUTED),
            );
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(7, 11, 17))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    // A mock game scene behind the card: with the background off
                    // the card is see-through and this pattern shows through it.
                    let rect = ui.max_rect();
                    let painter = ui.painter();
                    let tile = 22.0;
                    let mut row = 0;
                    let mut y = rect.top() - tile;
                    while y < rect.bottom() + tile {
                        let mut x = rect.left() - tile;
                        if row % 2 == 0 {
                            x -= tile;
                        }
                        while x < rect.right() + tile {
                            painter.rect_filled(
                                egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(tile, tile))
                                    .intersect(rect),
                                0.0,
                                Color32::from_rgb(34, 58, 84),
                            );
                            x += 2.0 * tile;
                        }
                        y += tile;
                        row += 1;
                    }
                    ui.set_min_height(96.0);
                    display.preview(ui, &style_snapshot);
                });
        });

        let font_choices = self.font_choices.get_or_insert_with(fonts::installed);
        let style = &mut self.settings.overlay.style;
        card(ui, |ui| {
            title(ui, "Font", MINT);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Installed").color(MUTED));
                let current = style
                    .font_path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map_or_else(
                        || "Built-in".to_owned(),
                        |name| name.to_string_lossy().into(),
                    );
                let mut picked = style.font_path.clone();
                egui::ComboBox::from_id_salt("overlay-font")
                    .selected_text(current)
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(280.0)
                            .show(ui, |ui| {
                                ui.selectable_value(&mut picked, None, "Built-in");
                                for path in font_choices.iter() {
                                    let name = path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    ui.selectable_value(&mut picked, Some(path.clone()), name);
                                }
                            });
                    });
                if picked != style.font_path {
                    style.font_path = picked;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Font file").color(MUTED));
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.font_path_input)
                        .hint_text("C:\\Windows\\Fonts\\segoeui.ttf")
                        .desired_width(280.0),
                );
                let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Use").clicked() || enter {
                    let typed = self.font_path_input.trim().to_owned();
                    style.font_path = (!typed.is_empty()).then(|| PathBuf::from(typed));
                    changed = true;
                }
            });
            let mut size = style.font_size;
            if ui
                .add(
                    egui::Slider::new(&mut size, 8.0..=26.0)
                        .fixed_decimals(1)
                        .suffix(" pt")
                        .text("Font size"),
                )
                .changed()
            {
                style.font_size = size;
                changed = true;
            }
            if !self.font_message.is_empty() {
                ui.label(RichText::new(&self.font_message).color(LILAC));
            }
        });

        card(ui, |ui| {
            title(ui, "Text colour", MINT);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Value text").color(MUTED));
                if egui::color_picker::color_edit_button_srgb(ui, &mut style.text_color).changed() {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut style.accent_colors,
                        "Accent colour on each metric name",
                    )
                    .changed()
                {
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                for (name, color) in [
                    ("Default", [TEXT.r(), TEXT.g(), TEXT.b()]),
                    ("Black", [0, 0, 0]),
                    ("Mint", [MINT.r(), MINT.g(), MINT.b()]),
                    ("Amber", [255, 196, 92]),
                    ("White", [255, 255, 255]),
                ] {
                    if ui.small_button(name).clicked() {
                        style.text_color = color;
                        changed = true;
                    }
                }
            });
        });

        card(ui, |ui| {
            title(ui, "Background", MINT);
            ui.horizontal(|ui| {
                for mode in overlay::Background::ALL {
                    if ui
                        .radio_value(&mut style.background, mode, mode.label())
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
            ui.add_enabled_ui(style.background == overlay::Background::Solid, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Colour").color(MUTED));
                    if egui::color_picker::color_edit_button_srgb(ui, &mut style.background_color)
                        .changed()
                    {
                        changed = true;
                    }
                });
                let mut opacity = u32::from(style.background_opacity) * 100 / 255;
                if ui
                    .add(
                        egui::Slider::new(&mut opacity, 0..=100)
                            .suffix(" %")
                            .text("Opacity"),
                    )
                    .changed()
                {
                    style.background_opacity = (opacity * 255 / 100) as u8;
                    changed = true;
                }
            });
        });

        card(ui, |ui| {
            title(ui, "Placement and readings", MINT);
            let available = self.window_tracker.available();
            ui.add_enabled_ui(available, |ui| {
                if ui
                    .checkbox(&mut self.settings.overlay.enabled, "Show in games")
                    .changed()
                {
                    changed = true;
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Position").color(MUTED));
                    egui::ComboBox::from_id_salt("overlay-corner-page")
                        .selected_text(self.settings.overlay.corner.label())
                        .show_ui(ui, |ui| {
                            for corner in overlay::Corner::ALL {
                                if ui
                                    .selectable_value(
                                        &mut self.settings.overlay.corner,
                                        corner,
                                        corner.label(),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });
                let fields = self
                    .settings
                    .overlay
                    .readings
                    .get_or_insert_with(Default::default);
                changed |= fields.controls(ui);
            });
            if !available {
                ui.label(RichText::new("The overlay needs an X11 desktop session.").color(MUTED));
            }
            ui.add_space(4.0);
            if ui.button("Reset style to defaults").clicked() {
                self.settings.overlay.style = overlay::OverlayStyle::default();
                self.font_path_input.clear();
                changed = true;
            }
        });

        if changed {
            self.save_settings();
        }
    }

    fn selected<'a>(&self, system: &'a SystemStats) -> Option<&'a AppProcess> {
        pick_target(
            &system.apps,
            self.selection,
            self.last_target,
            self.focused_app(system).map(|app| app.pid),
        )
    }

    fn check_foreground(&mut self, system: &SystemStats) {
        if self
            .foreground_checked
            .is_some_and(|stamp| stamp.elapsed() < Duration::from_millis(100))
        {
            return;
        }
        self.foreground_checked = Some(Instant::now());
        self.foreground = self.window_tracker.foreground();
        if let Some(app) = self.focused_app(system) {
            self.last_target = Some(app.identity());
        }
    }

    fn focused_app<'a>(&self, system: &'a SystemStats) -> Option<&'a AppProcess> {
        let pid = self.foreground?.pid;
        #[cfg(target_os = "linux")]
        if is_gamescope(pid, system)
            && let Some(game) = system
                .apps
                .iter()
                .find(|app| app.game.is_some() && window_matches(pid, app, system))
        {
            return Some(game);
        }
        system.apps.iter().find(|app| {
            app.pid == pid
                && !matches!(
                    app.image.to_ascii_lowercase().as_str(),
                    "explorer.exe"
                        | "shellexperiencehost.exe"
                        | "searchhost.exe"
                        | "startmenuexperiencehost.exe"
                )
        })
    }

    fn show_overlay(&self, ctx: &egui::Context, system: &SystemStats, graphics: &GraphicsStats) {
        if self.settings.overlay.enabled
            && let (Some(window), Some(app)) = (self.foreground, self.selected(system))
            && window_matches(window.pid, app, system)
        {
            // Only measure and show frames for the window the overlay sits on:
            // a capture aimed at another process must not put its FPS here.
            #[cfg(windows)]
            let has_frame_source = self.using_window_fps
                || self
                    .capture
                    .as_ref()
                    .is_some_and(|capture| capture.target == app.identity());
            #[cfg(target_os = "linux")]
            let has_frame_source = is_gamescope(window.pid, system);
            let empty_history = VecDeque::new();
            let display = overlay::Display {
                fps: self.fps.filter(|_| has_frame_source),
                history: if has_frame_source {
                    &self.history
                } else {
                    &empty_history
                },
                system,
                graphics,
                metrics: self.settings.overlay.readings.unwrap_or_default(),
                fps_label: self.fps_label(),
                #[cfg(windows)]
                fps_unavailable: if self.capture_permission_denied {
                    "Permission needed"
                } else {
                    "—"
                },
                #[cfg(not(windows))]
                fps_unavailable: "—",
            };
            display.show(ctx, window, &self.settings.overlay);
        }
    }

    fn fps_label(&self) -> &'static str {
        #[cfg(windows)]
        if self.using_window_fps {
            return "Window FPS";
        }
        "FPS"
    }

    #[cfg(windows)]
    fn sample_window_fps(&mut self, selected: Option<&AppProcess>) {
        let readings = self.settings.overlay.readings.unwrap_or_default();
        let overlay_needs_frames = self.settings.overlay.enabled
            && (readings.fps || readings.frame_time || readings.fps_graph);
        let window = self.foreground.filter(|window| {
            selected.is_some_and(|app| {
                let java_game = window.minecraft_title
                    && matches!(
                        app.image.to_ascii_lowercase().as_str(),
                        "javaw.exe" | "java.exe" | "javaw" | "java"
                    );
                window.pid == app.pid
                    && (app.game.is_some() || self.selection.is_some() || java_game)
            })
        });
        let handle = window.map(|window| window.handle);
        if self.fps.is_some()
            || self.settings.metrics.fps && !overlay_needs_frames
            || handle.is_none()
        {
            self.window_fps = None;
        } else if let Some(handle) = handle {
            if self
                .window_fps
                .as_ref()
                .is_some_and(|capture| capture.handle() != handle)
            {
                self.window_fps = None;
            }
            if self.window_fps.is_none()
                && self
                    .capture
                    .as_ref()
                    .is_none_or(fps::Capture::ready_for_window_fallback)
            {
                self.window_fps = Some(window_fps::WindowFps::start(handle));
            }
        }

        let window_fps = self
            .window_fps
            .as_ref()
            .and_then(window_fps::WindowFps::latest);
        if self.using_window_fps != window_fps.is_some() {
            self.history.clear();
        }
        self.using_window_fps = window_fps.is_some();
        if let Some(fps) = window_fps {
            self.fps = Some(fps);
        }
    }

    fn sample_fps(&mut self, system: &SystemStats) {
        #[cfg(windows)]
        {
            if self.using_window_fps {
                self.fps = None;
            }
            let selected = self.selected(system);
            let target = selected.map(AppProcess::identity);
            let running = self.capture.as_ref().map(|capture| capture.target);
            let retry_due = self.retry_at.is_some_and(|at| Instant::now() >= at);
            if running != target
                && (running.is_some() || self.failed_capture != target || retry_due)
            {
                let target_changed = self.capture.is_some() || self.failed_capture != target;
                self.capture = None;
                if target_changed {
                    self.history.clear();
                    self.fps = None;
                }
                self.capture_status = String::new();
                self.failed_capture = None;
                self.retry_at = None;
                self.capture_permission_denied = false;
                self.capture_dialog_message = None;
                if let Some(selected) = selected {
                    let target = selected.identity();
                    let image = selected
                        .executable
                        .as_ref()
                        .and_then(|path| path.file_name())
                        .unwrap_or_else(|| std::ffi::OsStr::new(&selected.image));
                    match fps::Capture::start(target, image) {
                        Ok(capture) => self.capture = Some(capture),
                        Err(error) => {
                            self.capture_status = error;
                            self.failed_capture = Some(target);
                            self.retry_at = Some(Instant::now() + CAPTURE_RETRY);
                        }
                    }
                }
            }
            if target.is_none() {
                self.failed_capture = None;
                self.retry_at = None;
                self.capture_permission_denied = false;
                self.capture_dialog_message = None;
                self.capture_status = if self.selection.is_some() {
                    "Selected process has exited.".into()
                } else {
                    "No FPS target — focus your game or pick it in the application list.".into()
                };
            } else if let Some(capture) = self.capture.as_mut() {
                match capture.poll() {
                    Ok(value) => {
                        self.fps = value;
                        self.capture_status = if value.is_some() {
                            "PresentMon · presented FPS".into()
                        } else if capture.waiting_too_long() {
                            format!(
                                "No frame events from {} (PID {}).",
                                selected.map_or("the selected app", AppProcess::label),
                                capture.target.0
                            )
                        } else {
                            "Waiting for frame events from the selected process.".into()
                        };
                    }
                    Err(error) => {
                        self.failed_capture = Some(capture.target);
                        self.capture = None;
                        self.fps = None;
                        match error {
                            fps::CaptureError::PermissionDenied => {
                                self.capture_permission_denied = true;
                                self.capture_status =
                                    "FPS capture needs Windows permission.".into();
                            }
                            fps::CaptureError::Other(message) => {
                                self.capture_status = message;
                                self.retry_at = Some(Instant::now() + CAPTURE_RETRY);
                            }
                        }
                    }
                }
            }
            self.sample_window_fps(selected);
        }
        #[cfg(target_os = "linux")]
        {
            let _ = system;
            if let Some(capture) = self.capture.as_mut() {
                match capture.poll() {
                    Ok(fps) => {
                        self.fps = fps;
                        self.capture_status = if fps.is_some() {
                            "Gamescope session · compositor FPS".into()
                        } else {
                            "Waiting for a Gamescope session or its first sample.".into()
                        };
                    }
                    Err(error) => {
                        self.fps = None;
                        self.capture_status = format!("Gamescope reader: {error}");
                    }
                }
            }
        }

        if self
            .last_sample
            .is_none_or(|stamp| stamp.elapsed() >= Duration::from_secs(1))
        {
            self.last_sample = Some(Instant::now());
            self.history.push_back(self.fps);
            if self.history.len() > 60 {
                self.history.pop_front();
            }
        }
    }

    fn save_settings(&mut self) {
        self.settings_message = self
            .settings
            .save()
            .err()
            .map(|error| format!("Could not save settings: {error}"))
            .unwrap_or_default();
    }

    fn add_manual(&mut self) {
        let input = self.manual.trim().trim_matches('"');
        if input.is_empty() {
            return;
        }
        let path = PathBuf::from(input);
        let Some(image) = path.file_name().and_then(|name| name.to_str()) else {
            self.settings_message = "Enter an executable name or absolute path.".into();
            return;
        };
        if !path.is_absolute() && path.components().count() > 1 {
            self.settings_message = "Enter an absolute path or a process name.".into();
            return;
        }
        let entry = TrackedApp {
            name: image.into(),
            image: image.into(),
            executable: path.is_absolute().then_some(path),
            detected_game: None,
        };
        self.track(entry);
        self.manual.clear();
    }

    fn track(&mut self, entry: TrackedApp) {
        if self.settings.tracked.iter().any(|other| {
            other.detected_game == entry.detected_game
                && other.executable == entry.executable
                && other.image.eq_ignore_ascii_case(&entry.image)
        }) {
            return;
        }
        self.settings.tracked.push(entry);
        self.save_settings();
    }

    #[cfg(windows)]
    fn capture_permission_notice(&mut self, ui: &mut egui::Ui) {
        if !self.capture_permission_denied {
            return;
        }
        let elevated = windows::elevated();
        let restart = ui
            .horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if elevated {
                        "Windows denied FPS capture even with administrator access."
                    } else {
                        "Windows blocked FPS capture."
                    })
                    .color(LILAC),
                );
                !elevated && ui.button("Restart as administrator").clicked()
            })
            .inner;
        ui.label(RichText::new(if elevated {
            "Ask your Windows administrator to check performance logging permissions."
        } else {
            "Approve the Windows prompt, then return to the game. Performance Log Users membership also grants capture access."
        }).color(MUTED));
        if restart {
            match windows::restart_elevated(self.selection) {
                Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Err(message) => self.capture_dialog_message = Some(message),
            }
        }
        if let Some(message) = &self.capture_dialog_message {
            ui.label(RichText::new(message).color(LILAC));
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, system: &SystemStats) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("◈").size(31.0).color(MINT));
            ui.vertical(|ui| {
                ui.label(RichText::new("Pers Afterburner").size(27.0).strong());
                let os = if system.os.is_empty() {
                    "Reading system information…"
                } else {
                    &system.os
                };
                ui.label(RichText::new(format!("OS: {os}")).color(MUTED));
            });
        });
        ui.add_space(11.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.page, Page::Overview, "Overview");
            ui.selectable_value(&mut self.page, Page::Applications, "Applications");
            ui.selectable_value(&mut self.page, Page::Overlay, "Overlay style");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut changed = false;
                ui.menu_button("Game overlay", |ui| {
                    let available = self.window_tracker.available();
                    ui.add_enabled_ui(available, |ui| {
                        changed |= ui
                            .checkbox(&mut self.settings.overlay.enabled, "Show in games")
                            .changed();
                        egui::ComboBox::from_label("Position")
                            .selected_text(self.settings.overlay.corner.label())
                            .show_ui(ui, |ui| {
                                for corner in overlay::Corner::ALL {
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.settings.overlay.corner,
                                            corner,
                                            corner.label(),
                                        )
                                        .changed();
                                }
                            });
                    });
                    if available {
                        ui.menu_button("Overlay readings", |ui| {
                            let fields = self
                                .settings
                                .overlay
                                .readings
                                .get_or_insert_with(Default::default);
                            changed |= fields.controls(ui);
                        });
                        ui.label("Use windowed or borderless mode.");
                        ui.label("For other apps, select their process under Applications.");
                    } else {
                        ui.label("The Linux overlay requires an X11 desktop session.");
                    }
                });
                ui.menu_button("Metrics", |ui| {
                    let hidden = &mut self.settings.metrics;
                    for (field, title) in [
                        (&mut hidden.fps, "FPS"),
                        (&mut hidden.gpu, "Graphics"),
                        (&mut hidden.cpu, "Processor"),
                        (&mut hidden.ram, "Memory"),
                    ] {
                        let mut visible = !*field;
                        if ui.checkbox(&mut visible, title).changed() {
                            *field = !visible;
                            changed = true;
                        }
                    }
                });
                if changed {
                    self.save_settings();
                }
            });
        });
    }

    fn overview(&mut self, ui: &mut egui::Ui, system: &SystemStats, graphics: &GraphicsStats) {
        #[cfg(windows)]
        let mut retry = false;
        if !self.settings.metrics.fps {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    title(ui, "Framerate", MINT);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        #[cfg(windows)]
                        if let Some(target) = self.selected(system) {
                            ui.label(RichText::new(target.label()).color(MUTED));
                        }
                        #[cfg(target_os = "linux")]
                        ui.label(RichText::new("Gamescope session").color(MUTED));
                    });
                });
                ui.horizontal(|ui| {
                    let value = self
                        .fps
                        .map_or_else(|| "—".into(), |fps| format!("{fps:.0}"));
                    ui.label(
                        RichText::new(value)
                            .font(FontId::monospace(46.0))
                            .color(MINT),
                    );
                    ui.vertical(|ui| {
                        ui.label(RichText::new(self.fps_label()).strong());
                        let timing = self.fps.map_or_else(
                            || "— ms / frame".into(),
                            |fps| format!("{:.1} ms / frame", 1000.0 / fps),
                        );
                        ui.label(RichText::new(timing).color(MUTED));
                    });
                });
                draw_history(ui, &self.history);
                ui.horizontal_wrapped(|ui| {
                    #[cfg(windows)]
                    let status = if self.using_window_fps {
                        std::borrow::Cow::Borrowed("Window FPS · frames delivered by Windows")
                    } else if let Some(error) = self.window_fps.as_ref().and_then(window_fps::WindowFps::error) {
                        std::borrow::Cow::Owned(format!("Window FPS unavailable. {error}"))
                    } else {
                        std::borrow::Cow::Borrowed(self.capture_status.as_str())
                    };
                    #[cfg(not(windows))]
                    let status = self.capture_status.as_str();
                    ui.label(RichText::new(status).color(MUTED));
                    #[cfg(windows)]
                    if !self.capture_permission_denied
                        && (self.failed_capture.is_some() || self.capture.as_ref().is_some_and(|capture| self.fps.is_none() && capture.waiting_too_long()))
                        && ui.button("Retry capture").clicked()
                    {
                        retry = true;
                    }
                    #[cfg(target_os = "linux")]
                    if let Some(capture) = self.capture.as_ref() {
                        ui.menu_button("Gamescope setup", |ui| {
                            let prefix = capture.launch_prefix();
                            let steam = format!("{prefix} %command%");
                            ui.label("Use these Steam launch options, or append your game command to the terminal prefix.");
                            if ui.button("Copy Steam launch options").clicked() {
                                ui.ctx().copy_text(steam);
                            }
                            if ui.button("Copy terminal prefix").clicked() {
                                ui.ctx().copy_text(format!("{prefix} "));
                            }
                        });
                    }
                });
            });
        }
        #[cfg(windows)]
        if retry {
            self.window_fps = None;
            self.capture = None;
            self.failed_capture = None;
            self.retry_at = None;
        }
        let show_cpu = !self.settings.metrics.cpu;
        let show_ram = !self.settings.metrics.ram;
        if show_cpu && show_ram {
            ui.columns(2, |columns| {
                cpu_card(&mut columns[0], system);
                ram_card(&mut columns[1], system);
            });
        } else if show_cpu {
            cpu_card(ui, system);
        } else if show_ram {
            ram_card(ui, system);
        }
        if !self.settings.metrics.gpu {
            card(ui, |ui| {
                title(ui, "Graphics", LILAC);
                if graphics.adapters.is_empty() {
                    ui.label(
                        RichText::new("Waiting for a supported graphics adapter.").color(MUTED),
                    );
                }
                if let Some(load) = graphics.busiest_engine {
                    meter(ui, "Busiest GPU engine", load, LILAC);
                }
                for (index, gpu) in graphics.adapters.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.label(RichText::new(&gpu.name).strong());
                    if let Some(load) = gpu.load {
                        meter(ui, "GPU load", load, LILAC);
                    }
                    ui.horizontal_wrapped(|ui| {
                        detail(
                            ui,
                            "Temperature",
                            optional(gpu.temp, |v| format!("{v:.0} °C")),
                        );
                        let vram = match (gpu.vram_used, gpu.vram_total) {
                            (Some(used), Some(total)) => format!("{} / {}", gib(used), gib(total)),
                            (Some(used), None) => gib(used),
                            (None, Some(total)) => format!("{} total", gib(total)),
                            _ => "—".into(),
                        };
                        detail(ui, "VRAM", vram);
                        detail(ui, "Clock", optional(gpu.clock, |v| format!("{v} MHz")));
                    });
                }
            });
        }
        if self.settings.metrics.fps
            && self.settings.metrics.cpu
            && self.settings.metrics.ram
            && self.settings.metrics.gpu
        {
            ui.label("Enable a reading from the Metrics menu.");
        }
    }

    fn applications(&mut self, ui: &mut egui::Ui, system: &SystemStats) {
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                title(
                    ui,
                    if cfg!(windows) {
                        "Capture target"
                    } else {
                        "Process details"
                    },
                    MINT,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.selection.is_some() && ui.button("Follow detected game").clicked() {
                        self.selection = None;
                    }
                });
            });
            if let Some(app) = self.selected(system) {
                ui.label(RichText::new(app.label()).size(20.0).strong());
                ui.horizontal_wrapped(|ui| {
                    detail(ui, "Process", app.image.clone());
                    detail(ui, "PID", app.pid.to_string());
                    detail(ui, "CPU", format!("{:.1}%", app.cpu));
                    detail(
                        ui,
                        "Memory",
                        format!("{:.0} MiB", app.memory as f64 / 1048576.0),
                    );
                });
            } else if self.selection.is_some() {
                ui.label("The selected process has exited.");
            } else {
                ui.label("No game detected. Select a running process below.");
            }
        });

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.filter, Filter::Games, "Games");
                ui.selectable_value(&mut self.filter, Filter::Tracked, "Tracked");
                ui.selectable_value(&mut self.filter, Filter::Running, "All running");
            });
            if self.filter == Filter::Tracked {
                ui.horizontal(|ui| {
                    let input = ui.add_sized(
                        [ui.available_width() - 69.0, 27.0],
                        egui::TextEdit::singleline(&mut self.manual)
                            .hint_text("Process name or absolute executable path"),
                    );
                    if ui.button("Add").clicked()
                        || input.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        self.add_manual();
                    }
                });
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .id_salt("tracked")
                    .max_height(155.0)
                    .show(ui, |ui| {
                        for (index, entry) in self.settings.tracked.iter().enumerate() {
                            let count = system.apps.iter().filter(|app| entry.matches(app)).count();
                            ui.push_id(index, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&entry.name).strong()).on_hover_text(
                                        entry.executable.as_ref().map_or_else(
                                            || entry.image.clone(),
                                            |path| path.display().to_string(),
                                        ),
                                    );
                                    let status = if count == 0 {
                                        "Stopped".into()
                                    } else {
                                        format!("{count} running")
                                    };
                                    ui.label(RichText::new(status).color(MUTED));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Remove").clicked() {
                                            remove = Some(index);
                                        }
                                    });
                                });
                            });
                        }
                    });
                if let Some(index) = remove {
                    self.settings.tracked.remove(index);
                    self.save_settings();
                }
            }
            ui.add_sized(
                [ui.available_width(), 27.0],
                egui::TextEdit::singleline(&mut self.search).hint_text("Search by name or PID"),
            );
            let query = self.search.trim().to_ascii_lowercase();
            let matches: Vec<_> = system
                .apps
                .iter()
                .filter(|app| {
                    let in_view = match self.filter {
                        Filter::Games => app.game.is_some(),
                        Filter::Tracked => {
                            self.settings.tracked.iter().any(|entry| entry.matches(app))
                        }
                        Filter::Running => true,
                    };
                    in_view
                        && (query.is_empty()
                            || app.label().to_ascii_lowercase().contains(&query)
                            || app.image.to_ascii_lowercase().contains(&query)
                            || app.pid.to_string().contains(&query))
                })
                .collect();
            if matches.is_empty() {
                let message = if self.filter == Filter::Games && query.is_empty() {
                    "No known games are running."
                } else if self.filter == Filter::Tracked && query.is_empty() {
                    "No tracked processes are running."
                } else {
                    "No matching processes."
                };
                ui.label(RichText::new(message).color(MUTED));
            }
            let selected = self.selected(system).map(AppProcess::identity);
            let mut add = None;
            egui::ScrollArea::vertical()
                .id_salt("processes")
                .max_height(320.0)
                .show_rows(ui, 32.0, matches.len(), |ui, range| {
                    for &app in &matches[range] {
                        ui.push_id(app.identity(), |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), 32.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    let label = format!("{}  ·  {}", app.label(), app.pid);
                                    if ui
                                        .selectable_label(selected == Some(app.identity()), label)
                                        .clicked()
                                    {
                                        self.selection = Some(app.identity());
                                        #[cfg(windows)]
                                        {
                                            self.failed_capture = None;
                                        }
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let tracked = self
                                            .settings
                                            .tracked
                                            .iter()
                                            .any(|entry| entry.matches(app));
                                        if ui
                                            .add_enabled(
                                                !tracked,
                                                egui::Button::new(if tracked {
                                                    "Tracked"
                                                } else {
                                                    "Track"
                                                }),
                                            )
                                            .clicked()
                                        {
                                            add = Some(TrackedApp {
                                                name: app.label().into(),
                                                image: app.image.clone(),
                                                executable: app.executable.clone(),
                                                detected_game: app.game.map(str::to_owned),
                                            });
                                        }
                                    });
                                },
                            );
                        });
                    }
                });
            if let Some(entry) = add {
                self.track(entry);
            }
        });
    }
}

impl eframe::App for Dashboard {
    // eframe's default clear color is an opaque dark grey painted over every
    // viewport, which shows behind the overlay even when its card background
    // is off; clearing fully transparent lets the game show through. The main
    // window is fully covered by its own panels, so it looks unchanged.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let system = self
            .monitor
            .system
            .read()
            .map(|state| state.clone())
            .unwrap_or_default();
        let graphics = self
            .monitor
            .graphics
            .read()
            .map(|state| state.clone())
            .unwrap_or_default();
        self.apply_style(ctx);
        self.check_foreground(&system);
        self.sample_fps(&system);
        self.show_overlay(ctx, &system, &graphics);
        let repaint = if self.settings.overlay.enabled && self.window_tracker.available() {
            Duration::from_millis(120)
        } else {
            Duration::from_millis(330)
        };
        ctx.request_repaint_after(repaint);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ctx, |ui| {
                self.header(ui, &system);
                #[cfg(windows)]
                self.capture_permission_notice(ui);
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("dashboard")
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match self.page {
                            Page::Overview => self.overview(ui, &system, &graphics),
                            Page::Applications => self.applications(ui, &system),
                            Page::Overlay => self.overlay_page(ui, &system, &graphics),
                        }
                        if !self.settings_message.is_empty() {
                            ui.label(RichText::new(&self.settings_message).color(LILAC));
                        }
                    });
            });
    }
}

fn window_matches(pid: u32, app: &AppProcess, _system: &SystemStats) -> bool {
    if app.pid == pid {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if is_gamescope(pid, _system) {
            let mut parent = app.parent;
            for _ in 0..24 {
                let Some(next) = parent else { break };
                if next == pid {
                    return true;
                }
                parent = _system
                    .apps
                    .iter()
                    .find(|process| process.pid == next)
                    .and_then(|process| process.parent);
            }
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn is_gamescope(pid: u32, system: &SystemStats) -> bool {
    system
        .apps
        .iter()
        .any(|owner| owner.pid == pid && owner.image == "gamescope")
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(egui::Margin::same(15))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
    ui.add_space(3.0);
}

fn title(ui: &mut egui::Ui, name: &str, color: Color32) {
    ui.label(RichText::new(name).color(color).size(16.0).strong());
}

fn detail(ui: &mut egui::Ui, name: &str, value: String) {
    ui.label(RichText::new(name).color(MUTED));
    ui.label(RichText::new(value).strong());
    ui.add_space(7.0);
}

fn optional<T>(value: Option<T>, format: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| "—".into(), format)
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / 1_073_741_824.0)
}

fn meter(ui: &mut egui::Ui, name: &str, load: f32, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{load:.0}%")).strong());
        });
    });
    ui.add(
        egui::ProgressBar::new((load / 100.0).clamp(0.0, 1.0))
            .fill(color)
            .desired_height(5.0),
    );
}

fn cpu_card(ui: &mut egui::Ui, system: &SystemStats) {
    card(ui, |ui| {
        title(ui, "Processor", BLUE);
        ui.label(
            RichText::new(if system.cpu_name.is_empty() {
                "—"
            } else {
                &system.cpu_name
            })
            .strong(),
        );
        if !system.cpu_name.is_empty() {
            meter(ui, "Total CPU load", system.cpu, BLUE);
        }
        ui.horizontal_wrapped(|ui| {
            detail(
                ui,
                "Clock",
                optional((system.cpu_mhz > 0).then_some(system.cpu_mhz), |v| {
                    format!("{v} MHz")
                }),
            );
            detail(
                ui,
                "Temperature",
                optional(system.cpu_temp, |v| format!("{v:.0} °C")),
            );
        });
    });
}

fn ram_card(ui: &mut egui::Ui, system: &SystemStats) {
    card(ui, |ui| {
        title(ui, "Memory", MINT);
        if system.ram_total > 0 {
            ui.label(
                RichText::new(format!(
                    "{} / {}",
                    gib(system.ram_used),
                    gib(system.ram_total)
                ))
                .strong(),
            );
            meter(
                ui,
                "System RAM",
                100.0 * system.ram_used as f32 / system.ram_total as f32,
                MINT,
            );
        } else {
            ui.label("—");
        }
    });
}

fn draw_history(ui: &mut egui::Ui, history: &VecDeque<Option<f32>>) {
    let (area, painter) =
        ui.allocate_painter(Vec2::new(ui.available_width(), 128.0), egui::Sense::hover());
    let rect = area.rect;
    painter.rect_filled(rect, 7.0, BACKGROUND);
    let scale = (history.iter().flatten().copied().fold(60.0_f32, f32::max) / 30.0).ceil() * 30.0;
    let plot = rect
        .shrink2(Vec2::new(12.0, 13.0))
        .with_min_x(rect.left() + 46.0);
    for step in [0.0, 0.5, 1.0] {
        let y = plot.bottom() - step * plot.height();
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            Stroke::new(1.0_f32, EDGE),
        );
        painter.text(
            egui::pos2(rect.left() + 10.0, y),
            egui::Align2::LEFT_CENTER,
            format!("{:.0}", step * scale),
            FontId::monospace(10.0),
            MUTED,
        );
    }
    let mut previous = None;
    for (index, sample) in history.iter().enumerate() {
        let point = sample.map(|fps| {
            let x = plot.right() - (history.len() - index - 1) as f32 * plot.width() / 59.0;
            egui::pos2(x, plot.bottom() - fps / scale * plot.height())
        });
        if let (Some(from), Some(to)) = (previous, point) {
            painter.line_segment([from, to], Stroke::new(2.0_f32, MINT));
        }
        if let Some(point) = point {
            painter.circle_filled(point, 1.6, MINT);
        }
        previous = point;
    }
    area.on_hover_text("Framerate history · last 60 seconds");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(pid: u32, start: u64, game: Option<&'static str>) -> AppProcess {
        AppProcess {
            pid,
            #[cfg(target_os = "linux")]
            parent: None,
            start,
            image: format!("app{pid}.exe"),
            executable: None,
            game,
            cpu: 0.0,
            memory: 0,
        }
    }

    #[test]
    fn explicit_selection_wins_over_automatic_targets() {
        let apps = vec![app(10, 1, Some("Known Game")), app(20, 2, None)];
        let picked = pick_target(&apps, Some((20, 2)), None, Some(10)).unwrap();
        assert_eq!(picked.pid, 20);
    }

    #[test]
    fn focused_window_wins_over_a_known_game_in_the_background() {
        let apps = vec![app(10, 1, Some("Known Game")), app(20, 2, None)];
        let picked = pick_target(&apps, None, Some((10, 1)), Some(20)).unwrap();
        assert_eq!(picked.pid, 20);
    }

    #[test]
    fn the_focused_game_wins_over_other_running_games() {
        let apps = vec![
            app(10, 1, Some("Alpha Game")),
            app(20, 2, Some("Beta Game")),
        ];
        assert_eq!(
            pick_target(&apps, None, None, Some(20)).map(|app| app.pid),
            Some(20)
        );
        assert_eq!(
            pick_target(&apps, None, Some((10, 1)), Some(20)).map(|app| app.pid),
            Some(20)
        );
    }

    #[test]
    fn game_outside_the_known_list_is_captured_when_focused() {
        let apps = vec![app(20, 2, None), app(30, 3, None)];
        let picked = pick_target(&apps, None, None, Some(30)).unwrap();
        assert_eq!(picked.pid, 30);
    }

    #[test]
    fn opening_the_dashboard_keeps_the_previous_target() {
        let apps = vec![app(10, 1, Some("Known Game")), app(20, 2, None)];
        assert_eq!(
            pick_target(&apps, None, Some((20, 2)), None).unwrap().pid,
            20
        );
    }

    #[test]
    fn nothing_is_captured_without_a_foreground_window() {
        let apps = vec![app(20, 2, None)];
        assert!(pick_target(&apps, None, None, None).is_none());
    }
}
