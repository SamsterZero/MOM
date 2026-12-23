use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::audio::capture::{ActiveCapture, CaptureConfig, CaptureSource};
use crate::core::time::format_filename_template;
use crate::services::finalize::discover_default_monitor;
use crate::storage::settings::AppSettings;

pub enum CaptureMode {
    LivePipeWire {
        output_root: PathBuf,
        filename_template: String,
        mic_enabled: bool,
        mic_device: Option<String>,
        system_audio_enabled: bool,
    },
    Synthetic {
        output_root: PathBuf,
    },
}

impl CaptureMode {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self::LivePipeWire {
            output_root: settings.output_dir.clone(),
            filename_template: settings.filename_template.clone(),
            mic_enabled: settings.mic_enabled,
            mic_device: settings.mic_device.clone(),
            system_audio_enabled: settings.system_audio_enabled,
        }
    }

    pub fn update_from_settings(&mut self, settings: &AppSettings) {
        if let Self::LivePipeWire {
            output_root,
            filename_template,
            mic_enabled,
            mic_device,
            system_audio_enabled,
        } = self
        {
            *output_root = settings.output_dir.clone();
            *filename_template = settings.filename_template.clone();
            *mic_enabled = settings.mic_enabled;
            *mic_device = settings.mic_device.clone();
            *system_audio_enabled = settings.system_audio_enabled;
        }
    }

    pub fn allocate_session_dir(&self) -> PathBuf {
        let now = SystemTime::now();
        let ts = now
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let short_id = format!("{:04x}", ts & 0xffff);
        let base_dir = match self {
            Self::LivePipeWire {
                output_root,
                filename_template,
                ..
            } => output_root.join(format_filename_template(filename_template, now, &short_id)),
            Self::Synthetic { output_root } => output_root.join(format!("synth_{ts}")),
        };

        // Ensure a unique directory even if a previous recording's mixed.wav was removed by retention.
        if !base_dir.exists() {
            return base_dir;
        }
        let parent = base_dir.parent().unwrap_or_else(|| Path::new("."));
        let stem = base_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("recording_{ts}"));
        for suffix in 1..10_000u32 {
            let candidate = parent.join(format!("{stem}-{suffix}"));
            if !candidate.exists() {
                return candidate;
            }
        }
        base_dir
    }

    pub fn spawn_segment(&self, dir: &Path, segment_index: usize) -> Result<ActiveCapture, String> {
        let prefix = format!("seg_{segment_index:03}_");
        let cfg = match self {
            Self::LivePipeWire {
                mic_enabled,
                mic_device,
                system_audio_enabled,
                ..
            } => match (*mic_enabled, *system_audio_enabled) {
                (true, true) => CaptureConfig::live_pulse(
                    dir.to_path_buf(),
                    mic_device.clone(),
                    discover_default_monitor(),
                ),
                (true, false) | (false, false) => {
                    CaptureConfig::live_mic_only(dir.to_path_buf(), mic_device.clone())
                }
                (false, true) => {
                    CaptureConfig::live_system_only(dir.to_path_buf(), discover_default_monitor())
                }
            },
            Self::Synthetic { .. } => {
                let mut cfg = CaptureConfig::synthetic_test(dir.to_path_buf(), 1);
                if let Some(CaptureSource::Synthetic { num_buffers, .. }) = &mut cfg.mic_source {
                    *num_buffers = None;
                }
                if let Some(CaptureSource::Synthetic { num_buffers, .. }) = &mut cfg.system_source {
                    *num_buffers = None;
                }
                cfg
            }
        };

        ActiveCapture::start_segment(&cfg, &prefix).map_err(|e| e.to_string())
    }
}
