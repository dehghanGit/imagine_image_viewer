use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct AppSettings {
    pub open_in_new_window: bool,
    pub dark_theme: bool,
    pub auto_orient: bool,
    pub show_filmstrip: bool,
    pub show_pixel_grid: bool,
    pub show_minimap: bool,
    pub dock_auto_hide: bool,
    pub dock_item_size: f32,
    pub gallery_item_size: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            open_in_new_window: true,
            dark_theme: true,
            auto_orient: true,
            show_filmstrip: true,
            show_pixel_grid: true,
            show_minimap: true,
            dock_auto_hide: true,
            dock_item_size: 56.0,
            gallery_item_size: 160.0,
        }
    }
}

pub fn settings_file_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Imagine")
                .join("settings.cfg"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("Imagine").join("settings.cfg"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(xdg).join("imagine").join("settings.cfg"));
        }
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("imagine")
                .join("settings.cfg"),
        )
    }
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

impl AppSettings {
    pub fn parse(content: &str) -> Self {
        let mut s = Self::default();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                match key {
                    "open_in_new_window" => {
                        if let Some(b) = parse_bool(val) {
                            s.open_in_new_window = b;
                        }
                    }
                    "dark_theme" => {
                        if let Some(b) = parse_bool(val) {
                            s.dark_theme = b;
                        }
                    }
                    "auto_orient" => {
                        if let Some(b) = parse_bool(val) {
                            s.auto_orient = b;
                        }
                    }
                    "show_filmstrip" => {
                        if let Some(b) = parse_bool(val) {
                            s.show_filmstrip = b;
                        }
                    }
                    "show_pixel_grid" => {
                        if let Some(b) = parse_bool(val) {
                            s.show_pixel_grid = b;
                        }
                    }
                    "show_minimap" => {
                        if let Some(b) = parse_bool(val) {
                            s.show_minimap = b;
                        }
                    }
                    "dock_auto_hide" => {
                        if let Some(b) = parse_bool(val) {
                            s.dock_auto_hide = b;
                        }
                    }
                    "dock_item_size" => {
                        if let Ok(f) = val.parse::<f32>() {
                            s.dock_item_size = f.clamp(32.0, 112.0);
                        }
                    }
                    "gallery_item_size" => {
                        if let Ok(f) = val.parse::<f32>() {
                            s.gallery_item_size = f.clamp(80.0, 320.0);
                        }
                    }
                    _ => {}
                }
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        format!(
            "open_in_new_window={}\ndark_theme={}\nauto_orient={}\nshow_filmstrip={}\nshow_pixel_grid={}\nshow_minimap={}\ndock_auto_hide={}\ndock_item_size={:.1}\ngallery_item_size={:.1}\n",
            self.open_in_new_window,
            self.dark_theme,
            self.auto_orient,
            self.show_filmstrip,
            self.show_pixel_grid,
            self.show_minimap,
            self.dock_auto_hide,
            self.dock_item_size,
            self.gallery_item_size,
        )
    }

    pub fn load() -> Self {
        let Some(path) = settings_file_path() else {
            return Self::default();
        };
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&content)
    }

    pub fn save(&self) {
        let Some(path) = settings_file_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.serialize());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_roundtrip() {
        let s = AppSettings {
            open_in_new_window: false,
            dark_theme: false,
            auto_orient: true,
            show_filmstrip: false,
            show_pixel_grid: false,
            show_minimap: true,
            dock_auto_hide: false,
            dock_item_size: 72.0,
            gallery_item_size: 210.0,
        };
        let txt = s.serialize();
        let parsed = AppSettings::parse(&txt);
        assert_eq!(s, parsed);
    }
}
