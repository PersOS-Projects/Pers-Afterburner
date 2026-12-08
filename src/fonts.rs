use eframe::egui;
use std::path::{Path, PathBuf};

const FAMILY: &str = "overlay-font";

/// Font files the overlay can be drawn with.
pub fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

/// Where Windows and Linux keep system and per-user fonts.
fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(root) = std::env::var("WINDIR") {
            dirs.push(PathBuf::from(root).join("Fonts"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft\\Windows\\Fonts"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = directories::BaseDirs::new() {
            dirs.push(home.home_dir().join(".fonts"));
            dirs.push(home.data_dir().join("fonts"));
        }
    }
    dirs
}

fn collect(directory: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    if depth == 0 || found.len() >= 400 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, depth - 1, found);
        } else if is_font_file(&path) {
            found.push(path);
        }
        if found.len() >= 400 {
            return;
        }
    }
}

/// Every font file found in the usual font folders, sorted, for the picker.
pub fn installed() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in font_dirs() {
        collect(&dir, 3, &mut found);
    }
    found.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
    });
    found.dedup();
    found
}

/// egui fonts built from the chosen file, or the built-in set when there is none.
pub fn definitions(path: Option<&Path>) -> (egui::FontDefinitions, Option<String>) {
    let mut fonts = egui::FontDefinitions::default();
    let Some(path) = path else {
        return (fonts, None);
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return (
                fonts,
                Some(format!("Could not read {}: {error}", path.display())),
            );
        }
    };
    fonts.font_data.insert(
        FAMILY.to_owned(),
        std::sync::Arc::new(eframe::egui::FontData::from_owned(bytes)),
    );
    for family in [
        eframe::egui::FontFamily::Proportional,
        eframe::egui::FontFamily::Monospace,
    ] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, FAMILY.to_owned());
    }
    (fonts, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_font_files_are_offered() {
        assert!(is_font_file(Path::new("C:/Windows/Fonts/arial.ttf")));
        assert!(is_font_file(Path::new("/usr/share/fonts/x/Inter.OTF")));
        assert!(!is_font_file(Path::new("/tmp/notes.txt")));
        assert!(!is_font_file(Path::new("/tmp/noextension")));
    }

    #[test]
    fn a_missing_font_falls_back_to_the_built_in_fonts() {
        let (fonts, error) = definitions(Some(Path::new("/definitely/not/a/font.ttf")));
        assert!(error.is_some());
        assert!(!fonts.families.is_empty());
    }
}
