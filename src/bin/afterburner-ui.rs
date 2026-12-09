//! Dioxus desktop dashboard for Pers Afterburner.
//!
//! Built for Windows, alongside the egui application (`pers-afterburner`), so a
//! front-end that has not been launched on the target machine can never take
//! the working app away. Reading and settings formats are shared.

#![allow(dead_code, unused_imports)]

#[cfg(windows)]
#[path = "../fonts.rs"]
mod fonts;
#[cfg(windows)]
#[path = "../fps.rs"]
mod fps;
#[cfg(windows)]
#[path = "../overlay.rs"]
mod overlay;
#[cfg(windows)]
#[path = "../processes.rs"]
mod processes;
#[cfg(windows)]
#[path = "../telemetry.rs"]
mod telemetry;
#[cfg(windows)]
#[path = "../windows.rs"]
mod windows;

#[cfg(windows)]
const BACKGROUND: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(15, 20, 29);
#[cfg(windows)]
const TEXT: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(233, 241, 252);
#[cfg(windows)]
const MUTED: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(159, 178, 202);
#[cfg(windows)]
const MINT: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(105, 235, 186);
#[cfg(windows)]
const BLUE: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(112, 175, 253);
#[cfg(windows)]
const LILAC: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(192, 167, 255);
#[cfg(windows)]
#[allow(dead_code)]
const EDGE: eframe::egui::Color32 = eframe::egui::Color32::from_rgb(45, 59, 77);

#[cfg(windows)]
#[allow(dead_code)]
fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / 1_073_741_824.0)
}

#[cfg(windows)]
mod ui {
    use super::{BLUE, LILAC, MINT, fonts, overlay, processes, telemetry};
    use dioxus::prelude::*;
    use std::sync::Arc;

    const CARD: &str =
        "background:#18202d;border:1px solid #2d3b4d;border-radius:10px;padding:14px 16px;";
    const LABEL: &str =
        "color:#9fb2ca;font-size:12px;letter-spacing:.08em;text-transform:uppercase;";
    const VALUE: &str = "color:#e9f1fc;font-size:26px;font-weight:600;";
    const TAB: &str = "padding:7px 16px;border-radius:8px;border:1px solid #2d3b4d;background:transparent;color:#9fb2ca;cursor:pointer;";
    const TAB_ON: &str = "padding:7px 16px;border-radius:8px;border:1px solid #69ebba;background:#16261f;color:#69ebba;cursor:pointer;";

    #[derive(Clone, Copy, PartialEq)]
    enum Page {
        Overview,
        Apps,
        Style,
    }

    fn hex(color: eframe::egui::Color32) -> String {
        format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
    }

    pub fn launch() {
        dioxus::launch(App);
    }

    #[component]
    fn App() -> Element {
        let monitor = use_hook(|| Arc::new(telemetry::Monitor::start()));
        let mut page = use_signal(|| Page::Overview);
        let mut settings = use_signal(|| {
            let (settings, _message) = processes::Settings::load();
            settings
        });
        let mut search = use_signal(String::new);
        let mut tick = use_signal(|| 0u64);

        // Repaint a few times a second so the meters move.
        use_future(move || async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                tick += 1;
            }
        });

        let _ = tick();
        let system = monitor.system.read().unwrap().clone();
        let graphics = monitor.graphics.read().unwrap().clone();
        let style = settings().overlay.style.clone();
        let fill = style.background_fill();

        rsx! {
            div { style:"min-height:100vh;padding:22px 26px;color:#e9f1fc;background:#0f141d;font-family:'Segoe UI',system-ui,sans-serif;",
                div { style:"display:flex;align-items:center;justify-content:space-between;margin-bottom:18px;",
                    div {
                        div { style:"font-size:20px;font-weight:700;", "Pers Afterburner" }
                        div { style:"color:#9fb2ca;font-size:13px;margin-top:2px;",
                            {format!("{} · {}", system.cpu_name, system.os)}
                        }
                    }
                    div { style:"display:flex;gap:8px;",
                        button { style: if page() == Page::Overview { TAB_ON } else { TAB },
                            onclick: move |_| page.set(Page::Overview), "Overview" }
                        button { style: if page() == Page::Apps { TAB_ON } else { TAB },
                            onclick: move |_| page.set(Page::Apps), "Applications" }
                        button { style: if page() == Page::Style { TAB_ON } else { TAB },
                            onclick: move |_| page.set(Page::Style), "Overlay style" }
                    }
                }

                match page() {
                    Page::Overview => rsx! {
                        div { style:"display:grid;grid-template-columns:repeat(4,1fr);gap:12px;",
                            MetricCard { label: "CPU", value: format!("{:.0}%", system.cpu), color: hex(BLUE), detail: format!("{} MHz", system.cpu_mhz) }
                            MetricCard { label: "RAM", value: format!("{:.1} / {:.1} GiB", system.ram_used as f64 / 1.073_741_824e9, system.ram_total as f64 / 1.073_741_824e9), color: hex(MINT), detail: String::new() }
                            MetricCard { label: "GPU", value: format!("{:.0}%", graphics.adapters.first().and_then(|adapter| adapter.load).unwrap_or(0.0)), color: hex(LILAC), detail: graphics.adapters.first().map(|adapter| adapter.name.clone()).unwrap_or_default() }
                            MetricCard { label: "VRAM", value: format!("{:.1} GiB", graphics.adapters.first().and_then(|adapter| adapter.vram_used).map(|bytes| bytes as f64 / 1.073_741_824e9).unwrap_or(0.0)), color: hex(LILAC), detail: String::new() }
                        }
                        div { style: "margin-top:14px;{CARD}",
                            div { style: LABEL, "Graphics" }
                            for adapter in graphics.adapters.iter() {
                                div { style:"color:#e9f1fc;margin-top:6px;font-size:14px;",
                                    {format!("{} · {:.0}% · {} MHz · {:.1} °C",
                                        adapter.name,
                                        adapter.load.unwrap_or(0.0),
                                        adapter.clock.unwrap_or(0),
                                        adapter.temp.unwrap_or(0.0))}
                                }
                            }
                        }
                    },
                    Page::Apps => rsx! {
                        input {
                            style:"width:100%;padding:9px 12px;border-radius:8px;border:1px solid #2d3b4d;background:#121a26;color:#e9f1fc;margin-bottom:12px;",
                            placeholder: "Filter processes…",
                            value: "{search}",
                            oninput: move |event| search.set(event.value()),
                        }
                        div { style:"color:#9fb2ca;font-size:12px;margin-bottom:8px;",
                            {if settings().tracked.is_empty() {
                                "No applications tracked yet.".to_string()
                            } else {
                                format!(
                                    "Tracked: {}",
                                    settings().tracked.iter().map(|app| app.name.clone()).collect::<Vec<_>>().join(", ")
                                )
                            }}
                        }
                        div { style: CARD,
                            for app in system.apps.iter().filter(|app| {
                                let needle = search().to_lowercase();
                                needle.is_empty() || app.label().to_lowercase().contains(&needle)
                            }) {
                                div { style:"display:flex;align-items:center;justify-content:space-between;padding:6px 0;border-bottom:1px solid #223042;",
                                    div {
                                        div { style:"color:#e9f1fc;", "{app.label()}" }
                                        div { style:"color:#9fb2ca;font-size:12px;",
                                            {format!("PID {} · {:.0}% CPU · {:.0} MB", app.pid, app.cpu, app.memory as f64 / 1_048_576.0)}
                                        }
                                    }
                                    button {
                                        style: if settings().tracked.iter().any(|other| other.image.eq_ignore_ascii_case(&app.image)) {
                                            "padding:5px 12px;border-radius:7px;border:1px solid #2d3b4d;background:#16261f;color:#69ebba;cursor:default;"
                                        } else {
                                            "padding:5px 12px;border-radius:7px;border:1px solid #2d3b4d;background:#18202d;color:#69ebba;cursor:pointer;"
                                        },
                                        onclick: {
                                            let app = app.clone();
                                            move |_| {
                                                let mut state = settings.write();
                                                if !state.tracked.iter().any(|other| other.image.eq_ignore_ascii_case(&app.image)) {
                                                    state.tracked.push(processes::TrackedApp {
                                                        name: app.label().to_string(),
                                                        image: app.image.clone(),
                                                        executable: app.executable.clone(),
                                                        detected_game: app.game.map(str::to_string),
                                                    });
                                                    let _ = state.save();
                                                }
                                            }
                                        },
                                        if settings().tracked.iter().any(|other| other.image.eq_ignore_ascii_case(&app.image)) {
                                            "Tracked"
                                        } else {
                                            "Track"
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Page::Style => rsx! {
                        div { style: "display:grid;grid-template-columns:1fr 1fr;gap:14px;",
                            div { style: CARD,
                                div { style: LABEL, "Background" }
                                div { style:"display:flex;gap:8px;margin-top:10px;",
                                    for choice in overlay::Background::ALL {
                                        button {
                                            style: if style.background == choice { TAB_ON } else { TAB },
                                            onclick: move |_| {
                                                settings.write().overlay.style.background = choice;
                                                let _ = settings().save();
                                            },
                                            "{choice.label()}"
                                        }
                                    }
                                }
                                div { style:"margin-top:12px;color:#9fb2ca;",
                                    "Colour"
                                    input {
                                        r#type: "color",
                                        value: format!("#{:02x}{:02x}{:02x}", style.background_color[0], style.background_color[1], style.background_color[2]),
                                        oninput: move |event| {
                                            let color = event.value();
                                            if let Some(rgb) = parse_hex(&color) {
                                                settings.write().overlay.style.background_color = rgb;
                                                let _ = settings().save();
                                            }
                                        },
                                    }
                                    div { style:"margin-top:10px;color:#9fb2ca;", "Opacity {style.background_opacity}" }
                                    input {
                                        r#type: "range", min: "0", max: "255", value: "{style.background_opacity}",
                                        oninput: move |event| {
                                            if let Ok(value) = event.value().parse::<u8>() {
                                                settings.write().overlay.style.background_opacity = value;
                                                let _ = settings().save();
                                            }
                                        },
                                    }
                                }
                            }
                            div { style: CARD,
                                div { style: LABEL, "Text" }
                                div { style:"margin-top:10px;color:#9fb2ca;",
                                    "Font size {style.font_size:.1} pt"
                                    input {
                                        r#type: "range", min: "8", max: "32", step: "0.5", value: "{style.font_size}",
                                        oninput: move |event| {
                                            if let Ok(value) = event.value().parse::<f32>() {
                                                settings.write().overlay.style.font_size = value;
                                                let _ = settings().save();
                                            }
                                        },
                                    }
                                    div { style:"margin-top:10px;color:#9fb2ca;", "Colour" }
                                    input {
                                        r#type: "color",
                                        value: format!("#{:02x}{:02x}{:02x}", style.text_color[0], style.text_color[1], style.text_color[2]),
                                        oninput: move |event| {
                                            if let Some(rgb) = parse_hex(&event.value()) {
                                                settings.write().overlay.style.text_color = rgb;
                                                let _ = settings().save();
                                            }
                                        },
                                    }
                                    div { style:"margin-top:10px;color:#9fb2ca;", "Font" }
                                    select {
                                        style:"width:100%;padding:7px;border-radius:7px;background:#121a26;color:#e9f1fc;border:1px solid #2d3b4d;",
                                        onchange: move |event| {
                                            let value = event.value();
                                            settings.write().overlay.style.font_path =
                                                (!value.is_empty()).then(|| std::path::PathBuf::from(value));
                                            let _ = settings().save();
                                        },
                                        option { value: "", "Default" }
                                        for font in fonts::installed() {
                                            option {
                                                value: "{font.display()}",
                                                selected: style.font_path.as_deref() == Some(font.as_path()),
                                                {font.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { style: "margin-top:14px;{CARD}",
                            div { style: LABEL, "Preview" }
                            div {
                                style: format!(
                                    "margin-top:10px;padding:26px;border-radius:10px;min-height:120px;background-image:linear-gradient(45deg,#22394c 25%,transparent 25%,transparent 75%,#22394c 75%),linear-gradient(45deg,#22394c 25%,#0f141d 25%,#0f141d 75%,#22394c 75%);background-size:22px 22px;background-position:0 0,11px 11px;",
                                ),
                                div {
                                    style: match fill {
                                        Some(color) => format!(
                                            "display:inline-block;padding:10px 14px;border-radius:6px;background:rgba({},{},{},{:.2});color:{};font-size:{}pt;font-family:'Segoe UI',sans-serif;",
                                            color.r(), color.g(), color.b(), color.a() as f32 / 255.0,
                                            hex(overlay::OverlayStyle::rgb(style.text_color)), style.font_size,
                                        ),
                                        None => format!(
                                            "display:inline-block;padding:10px 14px;color:{};font-size:{}pt;font-family:'Segoe UI',sans-serif;",
                                            hex(overlay::OverlayStyle::rgb(style.text_color)), style.font_size,
                                        ),
                                    },
                                    div { style:"color:#69ebba;", "FPS  —" }
                                    div { style:"color:#c0a7ff;", "GPU  68% — °C — VRAM" }
                                    div { style:"color:#70affd;", "CPU  86% 2801 MHz — °C" }
                                    div { style:"color:#69ebba;", "RAM  6.2 GiB / 7.3 GiB" }
                                }
                            }
                        }
                    },
                }
            }
        }
    }

    #[component]
    fn MetricCard(label: String, value: String, detail: String, color: String) -> Element {
        rsx! {
            div { style: CARD,
                div { style: LABEL, "{label}" }
                div { style:"{VALUE}color:{color};", "{value}" }
                if !detail.is_empty() {
                    div { style:"color:#9fb2ca;font-size:12px;margin-top:2px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;", "{detail}" }
                }
            }
        }
    }

    fn parse_hex(value: &str) -> Option<[u8; 3]> {
        let hex = value.trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        Some([
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
        ])
    }
}

#[cfg(windows)]
fn main() {
    ui::launch();
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "The Dioxus dashboard is built for Windows; run `pers-afterburner` on this platform."
    );
}
