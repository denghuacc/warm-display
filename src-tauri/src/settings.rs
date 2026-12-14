//! Settings persistence at `%APPDATA%\WarmDisplay\settings.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::gamma::{clamp_temperature, TEMP_DEFAULT};
use crate::logging;

pub const SETTINGS_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplaySetting {
    pub temperature: u16,
    pub enabled: bool,
}

impl Default for DisplaySetting {
    fn default() -> Self {
        Self {
            temperature: TEMP_DEFAULT,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    pub global_temperature: u16,
    pub paused: bool,
    /// Set by "restore defaults": ramps are linear, not the 6500 K formula.
    pub linear_override: bool,
    pub preserve_on_exit: bool,
    pub autostart: bool,
    pub displays: BTreeMap<String, DisplaySetting>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            global_temperature: TEMP_DEFAULT,
            paused: false,
            linear_override: false,
            preserve_on_exit: false,
            autostart: false,
            displays: BTreeMap::new(),
        }
    }
}

impl Settings {
    fn normalize(&mut self) {
        self.version = SETTINGS_VERSION;
        self.global_temperature = clamp_temperature(self.global_temperature);
        for setting in self.displays.values_mut() {
            setting.temperature = clamp_temperature(setting.temperature);
        }
    }
}

/// `%APPDATA%\WarmDisplay`, with a local fallback if APPDATA is absent.
pub fn data_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("WarmDisplay");
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(home)
            .join("AppData")
            .join("Roaming")
            .join("WarmDisplay");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("WarmDisplay")
}

pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

pub fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("warmdisplay.log")
}

pub fn load(data_dir: &Path) -> Settings {
    let path = settings_path(data_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                logging::warn(&format!("cannot read {}: {error}", path.display()));
            }
            return Settings::default();
        }
    };

    match serde_json::from_str::<Settings>(&text) {
        Ok(mut settings) => {
            settings.normalize();
            settings
        }
        Err(error) => {
            logging::warn(&format!(
                "invalid settings at {}: {error}; using defaults",
                path.display()
            ));
            let backup = path.with_extension("json.bak");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&path, &backup);
            Settings::default()
        }
    }
}

pub fn save(data_dir: &Path, settings: &Settings) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("cannot create {}: {error}", data_dir.display()))?;

    let path = settings_path(data_dir);
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(settings)
        .map_err(|error| format!("cannot serialize settings: {error}"))?;

    fs::write(&temp, text).map_err(|error| format!("cannot write {}: {error}", temp.display()))?;

    // std::fs::rename replaces an existing destination on Windows, but the
    // extra fallback keeps this working on non-Windows dev machines too.
    if fs::rename(&temp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&temp, &path)
            .map_err(|error| format!("cannot replace {}: {error}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"globalTemperature": 4000}"#).unwrap();
        assert_eq!(settings.global_temperature, 4000);
        assert_eq!(settings.version, SETTINGS_VERSION);
        assert!(settings.displays.is_empty());
        assert!(!settings.preserve_on_exit);
    }

    #[test]
    fn normalize_clamps_temperatures() {
        let mut settings = Settings {
            global_temperature: 9000,
            ..Settings::default()
        };
        settings.displays.insert(
            "a".to_string(),
            DisplaySetting {
                temperature: 100,
                enabled: true,
            },
        );
        settings.normalize();
        assert_eq!(settings.global_temperature, 8000);
        assert_eq!(settings.displays["a"].temperature, 2000);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("warm-display-settings-test-{}", std::process::id()));
        let mut settings = Settings {
            global_temperature: 2700,
            ..Settings::default()
        };
        settings.displays.insert(
            "key|1920x1080".to_string(),
            DisplaySetting {
                temperature: 2700,
                enabled: false,
            },
        );
        save(&dir, &settings).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded.global_temperature, 2700);
        assert_eq!(loaded.displays["key|1920x1080"].temperature, 2700);
        assert!(!loaded.displays["key|1920x1080"].enabled);
        let _ = fs::remove_dir_all(&dir);
    }
}
