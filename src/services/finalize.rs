use std::fs;
use std::path::{Path, PathBuf};

use crate::audio::capture::{ActiveCapture, CaptureArtifacts, verify_artifacts};
use crate::audio::devices::default_monitor_source;
use crate::audio::wav::{concatenate_wavs, inspect_wav};
use crate::core::lifecycle::RecordingState;
use crate::export::export_all;

pub fn state_status_label(state: &RecordingState, progress_pct: u8) -> String {
    match state {
        RecordingState::Idle => "Ready".to_string(),
        RecordingState::Initializing => "Starting…".to_string(),
        RecordingState::Recording => "Recording".to_string(),
        RecordingState::Paused => "Paused".to_string(),
        RecordingState::Finalizing => "Finalizing…".to_string(),
        RecordingState::Transcribing => {
            if progress_pct > 0 {
                format!("Transcribing {progress_pct}%")
            } else {
                "Transcribing…".to_string()
            }
        }
        RecordingState::Completed => "Saved".to_string(),
        RecordingState::Error(msg) => {
            if msg.contains("model file not found") {
                "Model missing".to_string()
            } else if msg.contains("unavailable") || msg.contains("not found") {
                "Engine missing".to_string()
            } else {
                "Error".to_string()
            }
        }
    }
}
use crate::storage::settings::{AppSettings, ExportFormats, InferenceBackend};
use crate::transcription::engine::{TranscriptionEngine, TranscriptionOptions};
use crate::transcription::models::resolve_model_path;
use crate::transcription::{AudioSource, RecordingMetadata, TranscriptDocument, TranscriptStatus};

#[derive(Clone)]
pub struct TranscribeJobConfig {
    pub model_dir: PathBuf,
    pub model_name: String,
    pub whisper_cli_path: Option<PathBuf>,
    pub language: String,
    pub backend: InferenceBackend,
    pub export_formats: ExportFormats,
    pub mic_enabled: bool,
    pub system_audio_enabled: bool,
    pub live_transcription: bool,
}

impl TranscribeJobConfig {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            model_dir: settings.model_dir.clone(),
            model_name: settings.whisper_model.clone(),
            whisper_cli_path: settings.whisper_cli_path.clone(),
            language: settings.language.clone(),
            backend: settings.inference_backend,
            export_formats: settings.export_formats.clone(),
            mic_enabled: settings.mic_enabled,
            system_audio_enabled: settings.system_audio_enabled,
            live_transcription: settings.live_transcription,
        }
    }
}

pub fn discover_default_monitor() -> Option<String> {
    default_monitor_source()
}

pub const MAX_DRIFT_WARN_SECONDS: f64 = 0.25;

pub fn finalize_segments(
    active: Option<ActiveCapture>,
    mut segments: Vec<CaptureArtifacts>,
    dir: &Path,
) -> Result<(CaptureArtifacts, Option<String>), String> {
    if let Some(cap) = active {
        let last = cap.stop_cleanly().map_err(|e| e.to_string())?;
        segments.push(last);
    }
    if segments.is_empty() {
        return Err("no audio segments were captured".to_string());
    }

    let has_mic = segments.iter().all(|s| s.mic_path.is_some());
    let has_system = segments.iter().all(|s| s.system_path.is_some());
    let final_artifacts = CaptureArtifacts {
        mic_path: has_mic.then(|| dir.join("mic.wav")),
        system_path: has_system.then(|| dir.join("system.wav")),
        mixed_path: dir.join("mixed.wav"),
    };

    if let Some(mic_out) = &final_artifacts.mic_path {
        let mic_refs: Vec<&Path> = segments
            .iter()
            .filter_map(|s| s.mic_path.as_deref())
            .collect();
        concatenate_wavs(&mic_refs, mic_out).map_err(|e| e.to_string())?;
    }
    if let Some(sys_out) = &final_artifacts.system_path {
        let sys_refs: Vec<&Path> = segments
            .iter()
            .filter_map(|s| s.system_path.as_deref())
            .collect();
        concatenate_wavs(&sys_refs, sys_out).map_err(|e| e.to_string())?;
    }
    let mix_refs: Vec<&Path> = segments.iter().map(|s| s.mixed_path.as_path()).collect();
    concatenate_wavs(&mix_refs, &final_artifacts.mixed_path).map_err(|e| e.to_string())?;

    for seg in &segments {
        if let Some(mic) = &seg.mic_path {
            let _ = fs::remove_file(mic);
        }
        if let Some(sys) = &seg.system_path {
            let _ = fs::remove_file(sys);
        }
        let _ = fs::remove_file(&seg.mixed_path);
    }

    let report = verify_artifacts(&final_artifacts).map_err(|e| e.to_string())?;
    let mut drift_warning = None;
    if let Some(src_drift) = report.source_drift_seconds
        && src_drift > MAX_DRIFT_WARN_SECONDS
    {
        drift_warning = Some(format!("source sync drift {src_drift:.2}s"));
    } else if report.mixed_drift_seconds > MAX_DRIFT_WARN_SECONDS {
        drift_warning = Some(format!(
            "mixed sync drift {:.2}s",
            report.mixed_drift_seconds
        ));
    }

    Ok((final_artifacts, drift_warning))
}

pub fn transcribe_and_export(
    engine: &dyn TranscriptionEngine,
    mixed_wav: &Path,
    out_dir: &Path,
    recording_id: &str,
    started_at: &str,
    cfg: &TranscribeJobConfig,
) -> Result<Vec<PathBuf>, String> {
    transcribe_and_export_with_progress(
        engine,
        mixed_wav,
        out_dir,
        recording_id,
        started_at,
        cfg,
        &|_| {},
    )
}

pub fn transcribe_and_export_with_progress(
    engine: &dyn TranscriptionEngine,
    mixed_wav: &Path,
    out_dir: &Path,
    recording_id: &str,
    started_at: &str,
    cfg: &TranscribeJobConfig,
    on_progress: &(dyn Fn(u8) + Send + Sync),
) -> Result<Vec<PathBuf>, String> {
    let wav_info = inspect_wav(mixed_wav).map_err(|e| e.to_string())?;
    let model_path = resolve_model_path(&cfg.model_dir, &cfg.model_name);
    let opts = TranscriptionOptions {
        model_path,
        model_name: cfg.model_name.clone(),
        language: cfg.language.clone(),
        backend: cfg.backend,
        whisper_cli_path: cfg.whisper_cli_path.clone(),
    };

    let output = engine
        .transcribe_file_with_progress(mixed_wav, &opts, on_progress)
        .map_err(|e| e.to_string())?;

    let mut audio_sources = Vec::new();
    if cfg.mic_enabled {
        audio_sources.push(AudioSource::Microphone);
    }
    if cfg.system_audio_enabled {
        audio_sources.push(AudioSource::System);
    }
    audio_sources.push(AudioSource::Mixed);

    let doc = TranscriptDocument::new(
        RecordingMetadata {
            id: recording_id.to_string(),
            title: format!("Recording {recording_id}"),
            started_at: started_at.to_string(),
            duration_seconds: wav_info.duration_seconds,
            language: output.detected_language,
            audio_sources,
            transcription_engine: output.engine_name,
            model: cfg.model_name.clone(),
        },
        TranscriptStatus::Final,
        output.segments,
    );

    export_all(&doc, out_dir, "transcript", &cfg.export_formats).map_err(|e| e.to_string())
}
