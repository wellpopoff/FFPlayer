//! Настройки плеера: %APPDATA%\FFPlayer\config.json.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::player::RepeatSettings;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub repeat_mode: String,
    pub repeat_limit: Option<u32>,
    pub volume: f32,
    pub start_fullscreen: bool,
    /// Индекс монитора для полного экрана (None — основной/текущий).
    pub monitor: Option<u32>,
    pub close_to_tray: bool,
    pub exit_on_end: bool,
    pub scale_filter: String,
    pub show_tray: bool,
    pub last_dir: Option<String>,
    pub last_playlist: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            repeat_mode: "one".into(),
            repeat_limit: None,
            volume: 1.0,
            start_fullscreen: true,
            monitor: None,
            close_to_tray: true,
            exit_on_end: false,
            scale_filter: "bilinear".into(),
            show_tray: true,
            last_dir: None,
            last_playlist: Vec::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("FFPlayer").join("config.json")
    }

    pub fn load() -> Config {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                crate::log::warn(&format!(
                    "конфиг не разобран ({e}), используются значения по умолчанию"
                ));
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(&path, text) {
                    crate::log::warn(&format!("не удалось сохранить конфиг: {e}"));
                }
            }
            Err(e) => crate::log::warn(&format!("сериализация конфига: {e}")),
        }
    }

    pub fn sync_repeat(&mut self, settings: RepeatSettings) {
        self.repeat_mode = settings.mode.as_str().to_string();
        self.repeat_limit = settings.limit;
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn defaults_match_documented_behaviour() {
        let cfg = Config::default();
        assert_eq!(cfg.repeat_mode, "one");
        assert!(cfg.start_fullscreen);
        assert_eq!(cfg.monitor, None);
        assert!(cfg.close_to_tray);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"volume": 0.5}"#).unwrap();
        assert_eq!(cfg.volume, 0.5);
        assert_eq!(cfg.repeat_mode, "one");
        assert_eq!(cfg.monitor, None);
    }
}
