use std::path::Path;

use crate::audio::capture::CaptureArtifacts;
use crate::audio::wav::inspect_wav;
use crate::core::logging;
use crate::services::finalize::TranscribeJobConfig;
use crate::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use crate::storage::retention::apply_retention_policy;

pub fn build_record(
    dir: &Path,
    started_at: &str,
    artifacts: &CaptureArtifacts,
    cfg: &TranscribeJobConfig,
    status: RecordingStatus,
) -> RecordingRecord {
    let id = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| started_at.to_string());
    let duration_seconds = inspect_wav(&artifacts.mixed_path)
        .map(|w| w.duration_seconds)
        .unwrap_or(0.0);
    let settings_snapshot_json = serde_json::json!({
        "whisper_model": cfg.model_name,
        "language": cfg.language,
        "mic_enabled": cfg.mic_enabled,
        "system_audio_enabled": cfg.system_audio_enabled,
        "live_transcription": cfg.live_transcription,
    })
    .to_string();

    RecordingRecord {
        id: id.clone(),
        title: format!("Recording {id}"),
        started_at: started_at.to_string(),
        duration_seconds,
        status,
        error_message: None,
        session_dir: dir.to_path_buf(),
        mic_path: artifacts.mic_path.clone(),
        system_path: artifacts.system_path.clone(),
        mixed_path: Some(artifacts.mixed_path.clone()),
        export_paths: Vec::new(),
        retention_policy: cfg.retention_policy,
        retention_applied: false,
        retention_summary: None,
        settings_snapshot_json,
    }
}

pub fn save_record(store: Option<&RecordingStore>, record: &RecordingRecord) {
    if let Some(db) = store
        && let Err(err) = db.upsert(record)
    {
        logging::warn(&format!("failed to persist recording {}: {err}", record.id));
    }
}

pub fn complete_and_apply_retention(
    store: Option<&RecordingStore>,
    record: &mut RecordingRecord,
    exports: Vec<std::path::PathBuf>,
) {
    record.status = RecordingStatus::Completed;
    record.error_message = None;
    record.export_paths = exports;
    if let Err(err) = apply_retention_policy(record) {
        logging::warn(&format!(
            "retention policy skipped for {}: {err}",
            record.id
        ));
    }
    save_record(store, record);
}
