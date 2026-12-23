use std::fs;
use std::path::{Path, PathBuf};

use crate::audio::capture::{
    ActiveCapture, CaptureArtifacts, CaptureVerification, verify_artifacts,
};
use crate::audio::devices::default_monitor_source;
use crate::audio::wav::{concatenate_wavs, inspect_wav};
use crate::core::lifecycle::RecordingState;
use crate::core::logging;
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
use crate::storage::settings::{AppSettings, ExportFormats, InferenceBackend, RetentionPolicy};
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
    pub retention_policy: RetentionPolicy,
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
            retention_policy: settings.retention_policy,
        }
    }
}

pub fn discover_default_monitor() -> Option<String> {
    default_monitor_source()
}

pub const MAX_DRIFT_WARN_SECONDS: f64 = 0.25;

pub fn finalize_segments(
    active: Option<ActiveCapture>,
    segments: Vec<CaptureArtifacts>,
    dir: &Path,
) -> Result<(CaptureArtifacts, Option<String>), String> {
    finalize_segments_with(
        active,
        segments,
        dir,
        |artifacts| verify_artifacts(artifacts).map_err(|e| e.to_string()),
        |path| fs::remove_file(path).map_err(|e| e.to_string()),
    )
}

/// Finalizes segments into `mic.wav`, `system.wav`, and `mixed.wav`, verifying the
/// merged outputs *before* deleting any source segments.
pub fn finalize_segments_with<V, R>(
    active: Option<ActiveCapture>,
    mut segments: Vec<CaptureArtifacts>,
    dir: &Path,
    verifier: V,
    mut remover: R,
) -> Result<(CaptureArtifacts, Option<String>), String>
where
    V: FnOnce(&CaptureArtifacts) -> Result<CaptureVerification, String>,
    R: FnMut(&Path) -> Result<(), String>,
{
    if let Some(cap) = active {
        let last = cap.stop_cleanly().map_err(|e| e.to_string())?;
        segments.push(last);
    }
    if segments.is_empty() {
        return Err("no audio segments were captured".to_string());
    }
    if dir.join("mixed.wav").exists() {
        return Err(format!(
            "finalized recording already exists in {}; preserving existing files and segments",
            dir.display()
        ));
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

    // Verify merged artifacts before deleting any source segments.
    let report = verifier(&final_artifacts)?;

    let mut warnings = Vec::new();
    if let Some(src_drift) = report.source_drift_seconds
        && src_drift > MAX_DRIFT_WARN_SECONDS
    {
        warnings.push(format!("source sync drift {src_drift:.2}s"));
    } else if report.mixed_drift_seconds > MAX_DRIFT_WARN_SECONDS {
        warnings.push(format!(
            "mixed sync drift {:.2}s",
            report.mixed_drift_seconds
        ));
    }

    // Only delete source segments after verification succeeds; report partial cleanup as warnings.
    let mut cleanup_failures = 0usize;
    for seg in &segments {
        for path in seg
            .mic_path
            .iter()
            .chain(seg.system_path.iter())
            .chain(std::iter::once(&seg.mixed_path))
        {
            if let Err(err) = remover(path) {
                cleanup_failures += 1;
                logging::warn(&format!(
                    "failed to remove temporary segment {}: {err}",
                    path.display()
                ));
            }
        }
    }
    if cleanup_failures > 0 {
        warnings.push(format!(
            "{cleanup_failures} temporary segment file(s) could not be removed"
        ));
    }

    let warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    Ok((final_artifacts, warning))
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

pub const EXPORT_ERR_PREFIX: &str = "__MOM_EXPORT_ERROR__:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineFailure {
    Transcription(String),
    Export(String),
}

impl std::fmt::Display for PipelineFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transcription(e) | Self::Export(e) => f.write_str(e),
        }
    }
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
    transcribe_and_export_detailed(
        engine,
        mixed_wav,
        out_dir,
        recording_id,
        started_at,
        cfg,
        on_progress,
    )
    .map_err(|e| e.to_string())
}

pub fn transcribe_and_export_detailed(
    engine: &dyn TranscriptionEngine,
    mixed_wav: &Path,
    out_dir: &Path,
    recording_id: &str,
    started_at: &str,
    cfg: &TranscribeJobConfig,
    on_progress: &(dyn Fn(u8) + Send + Sync),
) -> Result<Vec<PathBuf>, PipelineFailure> {
    let wav_info =
        inspect_wav(mixed_wav).map_err(|e| PipelineFailure::Transcription(e.to_string()))?;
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
        .map_err(|e| PipelineFailure::Transcription(e.to_string()))?;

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

    match export_all(&doc, out_dir, "transcript", &cfg.export_formats) {
        Ok(paths) => Ok(paths),
        Err(err) => {
            // Preserve a recovery transcript.json if possible so export can be retried
            // without re-running Whisper transcription.
            let recovery_json = out_dir.join("transcript.json");
            if !recovery_json.exists()
                && let Ok(body) = crate::export::json::render_json(&doc)
            {
                let _ = crate::export::atomic_write(&recovery_json, &body);
            }
            Err(PipelineFailure::Export(err.to_string()))
        }
    }
}

pub fn retry_export_from_transcript(
    transcript_json: &Path,
    out_dir: &Path,
    formats: &ExportFormats,
) -> Result<Vec<PathBuf>, String> {
    let raw = fs::read_to_string(transcript_json).map_err(|e| e.to_string())?;
    let doc: TranscriptDocument = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    export_all(&doc, out_dir, "transcript", formats).map_err(|e| e.to_string())
}
