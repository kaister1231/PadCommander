use crate::ftp::FtpServer;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const MIN_UI_SCALE: f32 = 0.75;
pub const MAX_UI_SCALE: f32 = 2.0;
pub const UI_SCALE_STEP: f32 = 0.1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControllerOverride {
    #[default]
    Auto,
    Xbox,
    PlayStation4,
    PlayStation5,
    NintendoSwitch,
}

impl ControllerOverride {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Xbox => "Xbox",
            Self::PlayStation4 => "PS4",
            Self::PlayStation5 => "PS5",
            Self::NintendoSwitch => "Nintendo",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Xbox,
            Self::Xbox => Self::PlayStation4,
            Self::PlayStation4 => Self::PlayStation5,
            Self::PlayStation5 => Self::NintendoSwitch,
            Self::NintendoSwitch => Self::Auto,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Auto => Self::NintendoSwitch,
            Self::Xbox => Self::Auto,
            Self::PlayStation4 => Self::Xbox,
            Self::PlayStation5 => Self::PlayStation4,
            Self::NintendoSwitch => Self::PlayStation5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "深色",
            Self::Light => "浅色",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn prev(self) -> Self {
        self.next()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_diagnostics_enabled")]
    pub diagnostics_enabled: bool,
    #[serde(default = "default_font_size")]
    pub font_size: u8,
    #[serde(default)]
    pub bold_text: bool,
    #[serde(default)]
    pub programs: Vec<crate::external::Program>,
    pub ui_scale: f32,
    #[serde(default = "default_use_recycle_bin")]
    pub use_recycle_bin: bool,
    #[serde(default)]
    pub show_hidden_files: bool,
    #[serde(default)]
    pub controller_override: ControllerOverride,
    #[serde(default)]
    pub favourites: Vec<String>,
    #[serde(default)]
    pub last_left_pane_location: Option<String>,
    #[serde(default)]
    pub last_right_pane_location: Option<String>,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub ftp_servers: Vec<FtpServer>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            diagnostics_enabled: true,
            programs: vec![],
            font_size: default_font_size(),
            bold_text: false,
            ui_scale: 1.0,
            use_recycle_bin: true,
            show_hidden_files: false,
            controller_override: ControllerOverride::Auto,
            favourites: Vec::new(),
            last_left_pane_location: None,
            last_right_pane_location: None,
            theme: Theme::Dark,
            ftp_servers: Vec::new(),
        }
    }
}

impl Settings {
    pub fn sanitize(mut self) -> Self {
        self.font_size = self.font_size.clamp(14, 20);
        self.ui_scale = clamp_ui_scale(self.ui_scale);
        self.favourites.sort();
        self.favourites.dedup();
        self
    }
}

fn default_diagnostics_enabled() -> bool {
    true
}
fn default_font_size() -> u8 {
    16
}
fn default_use_recycle_bin() -> bool {
    true
}

pub fn clamp_ui_scale(ui_scale: f32) -> f32 {
    if ui_scale.is_finite() {
        ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
    } else {
        Settings::default().ui_scale
    }
}

pub fn config_file_path() -> PathBuf {
    crate::platform::config_dir().join("settings.json")
}

pub fn load() -> io::Result<Settings> {
    load_from_path(&config_file_path())
}

pub fn load_from_path(path: &Path) -> io::Result<Settings> {
    match fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str::<Settings>(&contents)
            .map(Settings::sanitize)
            .map_err(|source| io::Error::new(io::ErrorKind::InvalidData, source)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error),
    }
}

pub fn save_to_path(settings: &Settings, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let contents =
        serde_json::to_string_pretty(&settings.clone().sanitize()).map_err(io::Error::other)?;
    fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_serializes_all_persistent_fields() {
        let settings = Settings {
            diagnostics_enabled: true,
            programs: vec![],
            font_size: default_font_size(),
            bold_text: false,
            ui_scale: 1.4,
            use_recycle_bin: false,
            show_hidden_files: true,
            controller_override: ControllerOverride::PlayStation5,
            favourites: vec!["C:\\Games".to_owned(), "D:\\Downloads".to_owned()],
            last_left_pane_location: Some("C:\\Users".to_owned()),
            last_right_pane_location: Some("D:\\".to_owned()),
            theme: Theme::Light,
            ftp_servers: vec![FtpServer {
                host: "nas.local".to_owned(),
                port: 21,
                username: "deck".to_owned(),
                path: "/games".to_owned(),
                secure: true,
                saved_password: Some("sealed".to_owned()),
            }],
        };

        let json = serde_json::to_string(&settings).expect("serialize settings");
        let restored: Settings = serde_json::from_str(&json).expect("deserialize settings");

        assert_eq!(restored, settings);
    }

    #[test]
    fn missing_new_fields_deserialize_to_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"ui_scale":1.25}"#).expect("deserialize old settings");

        assert!(settings.diagnostics_enabled);
        assert_eq!(settings.ui_scale, 1.25);
        assert!(settings.use_recycle_bin);
        assert!(!settings.show_hidden_files);
        assert!(settings.favourites.is_empty());
        assert_eq!(settings.last_left_pane_location, None);
        assert_eq!(settings.last_right_pane_location, None);
        assert!(settings.ftp_servers.is_empty());
    }

    #[test]
    fn sanitize_clamps_scale_and_deduplicates_favourites() {
        let settings = Settings {
            diagnostics_enabled: true,
            programs: vec![],
            font_size: default_font_size(),
            bold_text: false,
            ui_scale: 99.0,
            use_recycle_bin: true,
            show_hidden_files: false,
            controller_override: ControllerOverride::Auto,
            favourites: vec!["B".to_owned(), "A".to_owned(), "A".to_owned()],
            last_left_pane_location: None,
            last_right_pane_location: None,
            theme: Theme::Dark,
            ftp_servers: Vec::new(),
        }
        .sanitize();

        assert_eq!(settings.ui_scale, MAX_UI_SCALE);
        assert_eq!(settings.favourites, ["A", "B"]);
    }
}
