#[cfg(test)]
mod tests;

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InferenceBackend {
    #[default]
    Auto,
    Cpu,
    Cuda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RetentionPolicy {
    #[default]
    KeepAll,
    KeepMixedAndTranscript,
    KeepTranscriptOnly,
    KeepAudioOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportFormats {
    pub json: bool,
    pub markdown: bool,
    pub txt: bool,
    pub srt: bool,
}

impl Default for ExportFormats {
    fn default() -> Self {
        Self {
            json: true,
            markdown: true,
            txt: true,
            srt: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub mic_enabled: bool,
    pub mic_device: Option<String>,
    pub system_audio_enabled: bool,
    pub output_dir: PathBuf,
    pub filename_template: String,
    pub export_formats: ExportFormats,
    pub whisper_model: String,
    pub model_dir: PathBuf,
    pub whisper_cli_path: Option<PathBuf>,
    pub language: String,
    pub inference_backend: InferenceBackend,
    pub live_transcription: bool,
    pub retention_policy: RetentionPolicy,
    pub theme: ThemePreference,
    pub toolbar_compact: bool,
    pub show_audio_meters: bool,
    pub always_on_top: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mic_enabled: true,
            mic_device: None,
            system_audio_enabled: true,
            output_dir: default_output_dir(),
            filename_template: "{date}_{time}_{id}".to_string(),
            export_formats: ExportFormats::default(),
            whisper_model: "base".to_string(),
            model_dir: default_model_dir(),
            whisper_cli_path: None,
            language: "auto".to_string(),
            inference_backend: InferenceBackend::Auto,
            live_transcription: true,
            retention_policy: RetentionPolicy::KeepAll,
            theme: ThemePreference::System,
            toolbar_compact: true,
            show_audio_meters: true,
            always_on_top: true,
        }
    }
}

#[derive(Debug)]
pub enum SettingsError {
    Io(std::io::Error),
    Serialize(toml::ser::Error),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "settings I/O error: {e}"),
            Self::Serialize(e) => write!(f, "settings serialization error: {e}"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<std::io::Error> for SettingsError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<toml::ser::Error> for SettingsError {
    fn from(value: toml::ser::Error) -> Self {
        Self::Serialize(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadReport {
    pub settings: AppSettings,
    pub warnings: Vec<String>,
}

impl AppSettings {
    /// Validates fields and recovers invalid values back to safe defaults.
    pub fn validate_and_recover(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        let defaults = Self::default();

        if self.filename_template.trim().is_empty() {
            warnings.push("empty filename_template; restored default".to_string());
            self.filename_template = defaults.filename_template;
        }
        if self.whisper_model.trim().is_empty() {
            warnings.push("empty whisper_model; restored default".to_string());
            self.whisper_model = defaults.whisper_model;
        }
        if self.language.trim().is_empty() {
            warnings.push("empty language; restored 'auto'".to_string());
            self.language = defaults.language;
        }
        if self.output_dir.as_os_str().is_empty() {
            warnings.push("empty output_dir; restored default".to_string());
            self.output_dir = defaults.output_dir;
        }
        if self.model_dir.as_os_str().is_empty() {
            warnings.push("empty model_dir; restored default".to_string());
            self.model_dir = defaults.model_dir;
        }
        if !self.mic_enabled && !self.system_audio_enabled {
            warnings.push("no audio source enabled; enabled microphone".to_string());
            self.mic_enabled = true;
        }
        if !self.export_formats.json
            && !self.export_formats.markdown
            && !self.export_formats.txt
            && !self.export_formats.srt
        {
            warnings.push("no export format enabled; enabled JSON export".to_string());
            self.export_formats.json = true;
        }

        warnings
    }

    /// Loads TOML settings from `path`, gracefully recovering to defaults on missing or invalid files.
    pub fn load_or_default(path: &Path) -> LoadReport {
        match fs::read_to_string(path) {
            Ok(raw) => match toml::from_str::<AppSettings>(&raw) {
                Ok(mut settings) => {
                    let warnings = settings.validate_and_recover();
                    LoadReport { settings, warnings }
                }
                Err(err) => LoadReport {
                    settings: Self::default(),
                    warnings: vec![format!(
                        "invalid TOML in {}; using defaults ({err})",
                        path.display()
                    )],
                },
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => LoadReport {
                settings: Self::default(),
                warnings: Vec::new(),
            },
            Err(err) => LoadReport {
                settings: Self::default(),
                warnings: vec![format!(
                    "could not read {}; using defaults ({err})",
                    path.display()
                )],
            },
        }
    }

    /// Atomically writes TOML settings to `path` via a temporary sibling file.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)?;
        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, body)?;
        fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

pub fn default_config_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mom").join("settings.toml")
}

fn default_output_dir() -> PathBuf {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mom").join("recordings")
}

fn default_model_dir() -> PathBuf {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mom").join("models")
}
