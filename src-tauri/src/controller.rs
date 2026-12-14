//! Application state, display merging, ramp application, and Tauri commands.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::autostart;
use crate::displays::{self, DisplayInfo};
use crate::gamma::{self, LINEAR_REFERENCE_TEMP, READBACK_TOLERANCE};
use crate::logging;
use crate::settings::{self, DisplaySetting, Settings};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureDto {
    pub key: String,
    pub label: String,
    pub stage: String,
    pub code: u32,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayDto {
    pub key: String,
    pub label: String,
    pub device_name: String,
    pub width: i32,
    pub height: i32,
    pub enabled: bool,
    pub temperature: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RgbDto {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateDto {
    pub temperature: u16,
    pub paused: bool,
    pub linear: bool,
    pub preserve_on_exit: bool,
    pub autostart: bool,
    pub autostart_error: Option<String>,
    pub displays: Vec<DisplayDto>,
    pub active_count: usize,
    pub applied_count: usize,
    pub failures: Vec<FailureDto>,
    pub rgb: RgbDto,
    pub last_apply_ms: u64,
}

#[derive(Debug, Clone)]
struct Failure {
    key: String,
    label: String,
    stage: String,
    code: u32,
    detail: String,
}

pub struct AppCore {
    pub settings: Settings,
    pub displays: Vec<DisplayInfo>,
    failures: Vec<Failure>,
    data_dir: PathBuf,
    autostart_error: Option<String>,
    last_apply_ms: u64,
}

pub struct SharedState(pub Mutex<AppCore>);

enum RampChoice {
    Linear,
    Temperature(u16),
}

impl AppCore {
    pub fn new(data_dir: PathBuf) -> Self {
        let mut settings = settings::load(&data_dir);
        let mut autostart_error = None;

        match autostart::is_enabled() {
            Ok(actual) => settings.autostart = actual,
            Err(error) => {
                logging::warn(&error);
                autostart_error = Some(error);
            }
        }

        let mut core = Self {
            settings,
            displays: Vec::new(),
            failures: Vec::new(),
            data_dir,
            autostart_error,
            last_apply_ms: 0,
        };
        core.merge_displays();
        core.apply_all();
        core
    }

    fn merge_displays(&mut self) {
        let active = displays::enumerate_active();
        let active_keys: HashSet<&str> =
            active.iter().map(|display| display.key.as_str()).collect();

        // Disconnected monitors are removed as required by the spec. A monitor
        // that returns with the same key keeps its entry.
        self.settings
            .displays
            .retain(|key, _| active_keys.contains(key.as_str()));

        let global = self.settings.global_temperature;
        for display in &active {
            self.settings
                .displays
                .entry(display.key.clone())
                .or_insert(DisplaySetting {
                    temperature: global,
                    enabled: true,
                });
        }

        logging::info(&format!(
            "displays: {} active ({})",
            active.len(),
            active
                .iter()
                .map(|display| display.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        self.displays = active;
    }

    fn ramp_choice(&self, key: &str) -> RampChoice {
        if self.settings.paused || self.settings.linear_override {
            return RampChoice::Linear;
        }
        match self.settings.displays.get(key) {
            Some(setting) if setting.enabled => RampChoice::Temperature(setting.temperature),
            _ => RampChoice::Linear,
        }
    }

    fn apply_all(&mut self) {
        let started = Instant::now();
        let mut failures = Vec::new();

        let plan: Vec<(String, String, String, RampChoice)> = self
            .displays
            .iter()
            .map(|display| {
                (
                    display.key.clone(),
                    display.label.clone(),
                    display.device_name.clone(),
                    self.ramp_choice(&display.key),
                )
            })
            .collect();

        for (key, label, device_name, choice) in plan {
            let ramp = match choice {
                RampChoice::Linear => gamma::linear_ramp(),
                RampChoice::Temperature(kelvin) => gamma::build_ramp(kelvin),
            };

            match gamma::apply_ramp(&device_name, &ramp) {
                Ok(readback) => {
                    if readback.max_delta > READBACK_TOLERANCE {
                        let detail = format!(
                            "readback max delta {} exceeds tolerance {} (per channel: {:?})",
                            readback.max_delta, READBACK_TOLERANCE, readback.channel_max_deltas
                        );
                        logging::warn(&format!("{label} ({device_name}): {detail}"));
                        failures.push(Failure {
                            key,
                            label,
                            stage: "Readback".to_string(),
                            code: 0,
                            detail,
                        });
                    }
                }
                Err(error) => {
                    logging::error(&format!("{label} ({device_name}): {error}"));
                    failures.push(Failure {
                        key,
                        label,
                        stage: error.stage.to_string(),
                        code: error.code,
                        detail: error.message,
                    });
                }
            }
        }

        self.failures = failures;
        self.last_apply_ms = started.elapsed().as_millis() as u64;
        let failed = self.failures.len();
        logging::info(&format!(
            "apply finished in {} ms, {} display(s), {} failure(s)",
            self.last_apply_ms,
            self.displays.len(),
            failed
        ));
    }

    pub fn set_temperature(&mut self, kelvin: u16) {
        let kelvin = gamma::clamp_temperature(kelvin);
        self.settings.global_temperature = kelvin;
        self.settings.linear_override = false;

        let keys: Vec<String> = self
            .displays
            .iter()
            .map(|display| display.key.clone())
            .collect();
        for key in keys {
            if let Some(setting) = self.settings.displays.get_mut(&key) {
                if setting.enabled {
                    setting.temperature = kelvin;
                }
            }
        }
        self.apply_all();
    }

    pub fn set_display_enabled(&mut self, key: &str, enabled: bool) {
        if let Some(setting) = self.settings.displays.get_mut(key) {
            setting.enabled = enabled;
        }
        self.apply_all();
    }

    pub fn apply_to_all(&mut self) {
        let global = self.settings.global_temperature;
        self.settings.paused = false;
        self.settings.linear_override = false;

        let keys: Vec<String> = self
            .displays
            .iter()
            .map(|display| display.key.clone())
            .collect();
        for key in keys {
            let setting = self.settings.displays.entry(key).or_default();
            setting.enabled = true;
            setting.temperature = global;
        }
        self.apply_all();
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.settings.paused = paused;
        if !paused {
            self.settings.linear_override = false;
        }
        self.apply_all();
    }

    pub fn restore_defaults(&mut self) {
        self.settings.linear_override = true;
        self.settings.paused = false;
        self.settings.global_temperature = LINEAR_REFERENCE_TEMP;

        let keys: Vec<String> = self
            .displays
            .iter()
            .map(|display| display.key.clone())
            .collect();
        for key in keys {
            if let Some(setting) = self.settings.displays.get_mut(&key) {
                setting.temperature = LINEAR_REFERENCE_TEMP;
            }
        }
        self.apply_all();
    }

    pub fn set_preserve_on_exit(&mut self, preserve: bool) {
        self.settings.preserve_on_exit = preserve;
    }

    pub fn set_autostart(&mut self, enabled: bool) {
        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.settings.autostart = enabled;
                self.autostart_error = None;
                logging::info(&format!("autostart set to {enabled}"));
            }
            Err(error) => {
                logging::error(&format!("autostart change failed: {error}"));
                self.autostart_error = Some(error);
                self.settings.autostart = autostart::is_enabled().unwrap_or(false);
            }
        }
    }

    pub fn rescan_and_reapply(&mut self) {
        self.merge_displays();
        self.apply_all();
    }

    pub fn save_now(&self) {
        if let Err(error) = settings::save(&self.data_dir, &self.settings) {
            logging::error(&format!("cannot save settings: {error}"));
        }
    }

    /// Restore the identity ramp on exit unless the user asked to keep it.
    pub fn shutdown(&self) {
        if !self.settings.preserve_on_exit {
            for display in &self.displays {
                match gamma::apply_ramp(&display.device_name, &gamma::linear_ramp()) {
                    Ok(readback) if readback.max_delta == 0 => {
                        logging::info(&format!("restored linear ramp on {}", display.label));
                    }
                    Ok(readback) => {
                        logging::warn(&format!(
                            "restored {} but readback delta is {}",
                            display.label, readback.max_delta
                        ));
                    }
                    Err(error) => {
                        logging::error(&format!(
                            "cannot restore linear ramp on {}: {error}",
                            display.label
                        ));
                    }
                }
            }
        } else {
            logging::info("preserve-on-exit is enabled; leaving ramps unchanged");
        }
        self.save_now();
    }

    pub fn state_dto(&self) -> AppStateDto {
        let failure_by_key: BTreeMap<&str, &Failure> = self
            .failures
            .iter()
            .map(|failure| (failure.key.as_str(), failure))
            .collect();

        let displays: Vec<DisplayDto> = self
            .displays
            .iter()
            .map(|display| {
                let setting = self.settings.displays.get(&display.key);
                DisplayDto {
                    key: display.key.clone(),
                    label: display.label.clone(),
                    device_name: display.device_name.clone(),
                    width: display.width,
                    height: display.height,
                    enabled: setting.map(|value| value.enabled).unwrap_or(true),
                    temperature: setting
                        .map(|value| value.temperature)
                        .unwrap_or(self.settings.global_temperature),
                }
            })
            .collect();

        let applied_count = displays
            .iter()
            .filter(|display| display.enabled && !failure_by_key.contains_key(display.key.as_str()))
            .count();

        let multipliers = gamma::temperature_to_multipliers(self.settings.global_temperature);
        AppStateDto {
            temperature: self.settings.global_temperature,
            paused: self.settings.paused,
            linear: self.settings.linear_override,
            preserve_on_exit: self.settings.preserve_on_exit,
            autostart: self.settings.autostart,
            autostart_error: self.autostart_error.clone(),
            active_count: displays.len(),
            applied_count,
            displays,
            failures: self
                .failures
                .iter()
                .map(|failure| FailureDto {
                    key: failure.key.clone(),
                    label: failure.label.clone(),
                    stage: failure.stage.clone(),
                    code: failure.code,
                    detail: failure.detail.clone(),
                })
                .collect(),
            rgb: RgbDto {
                r: multipliers[0],
                g: multipliers[1],
                b: multipliers[2],
            },
            last_apply_ms: self.last_apply_ms,
        }
    }
}

static SAVE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Coalesce slider-driven saves. Every call bumps a generation; only the last
/// timer that still matches the generation writes the file.
pub fn schedule_save(app: &AppHandle) {
    let generation = SAVE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        if SAVE_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let state = app.state::<SharedState>();
        let core = state.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Err(error) = settings::save(&core.data_dir, &core.settings) {
            logging::error(&format!("cannot save settings: {error}"));
        }
    });
}

pub fn current_dto(app: &AppHandle) -> AppStateDto {
    let state = app.state::<SharedState>();
    let core = state.0.lock().unwrap_or_else(|error| error.into_inner());
    core.state_dto()
}

pub fn mutate_state(app: &AppHandle, update: impl FnOnce(&mut AppCore)) -> AppStateDto {
    let state = app.state::<SharedState>();
    let dto = {
        let mut core = state.0.lock().unwrap_or_else(|error| error.into_inner());
        update(&mut core);
        core.state_dto()
    };
    let _ = app.emit("state-changed", dto.clone());
    schedule_save(app);
    dto
}

#[tauri::command]
pub fn get_state(app: AppHandle) -> AppStateDto {
    current_dto(&app)
}

#[tauri::command]
pub fn set_temperature(app: AppHandle, temperature: u16) -> AppStateDto {
    mutate_state(&app, |core| core.set_temperature(temperature))
}

#[tauri::command]
pub fn set_display_enabled(app: AppHandle, key: String, enabled: bool) -> AppStateDto {
    mutate_state(&app, |core| core.set_display_enabled(&key, enabled))
}

#[tauri::command]
pub fn apply_to_all(app: AppHandle) -> AppStateDto {
    mutate_state(&app, |core| core.apply_to_all())
}

#[tauri::command]
pub fn set_paused(app: AppHandle, paused: bool) -> AppStateDto {
    mutate_state(&app, |core| core.set_paused(paused))
}

#[tauri::command]
pub fn restore_defaults(app: AppHandle) -> AppStateDto {
    mutate_state(&app, |core| core.restore_defaults())
}

#[tauri::command]
pub fn set_preserve_on_exit(app: AppHandle, preserve: bool) -> AppStateDto {
    mutate_state(&app, |core| core.set_preserve_on_exit(preserve))
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> AppStateDto {
    mutate_state(&app, |core| core.set_autostart(enabled))
}
