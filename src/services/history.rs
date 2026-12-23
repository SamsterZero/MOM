use std::path::Path;

use crate::audio::capture::CaptureArtifacts;
use crate::audio::wav::inspect_wav;
use crate::services::finalize::TranscribeJobConfig;
use crate::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use crate::storage::retention::apply_retention_policy;

pub fn unique_recording_id(dir: &Path) -> String {
    dir.canonicalize()
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub fn build_record(
    dir: &Path,
    started_at: &str,
    artifacts: &CaptureArtifacts,
    cfg: &TranscribeJobConfig,
    status: RecordingStatus,
) -> RecordingRecord {
    let id = unique_recording_id(dir);
    let short_name = dir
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
        id,
        title: format!("Recording {short_name}"),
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

pub fn save_record(store: Option<&RecordingStore>, record: &RecordingRecord) -> Result<(), String> {
    let db = store.ok_or_else(|| "SQLite history store is unavailable".to_string())?;
    db.upsert(record)
}

/// Persists the `Completed` record *before* running destructive retention, then
/// persists the post-cleanup paths and `retention_applied` status.
pub fn complete_and_apply_retention(
    store: Option<&RecordingStore>,
    record: &mut RecordingRecord,
    exports: Vec<std::path::PathBuf>,
) -> Result<Option<String>, String> {
    complete_and_apply_retention_with(record, exports, |rec| save_record(store, rec))
}

/// Testable implementation of two-phase retention persistence.
pub fn complete_and_apply_retention_with<F>(
    record: &mut RecordingRecord,
    exports: Vec<std::path::PathBuf>,
    mut save_fn: F,
) -> Result<Option<String>, String>
where
    F: FnMut(&RecordingRecord) -> Result<(), String>,
{
    record.status = RecordingStatus::Completed;
    record.error_message = None;
    record.export_paths = exports;

    // Require durable persistence of Completed state before deleting any files.
    save_fn(record)?;

    let mut warnings = Vec::new();
    if let Err(err) = apply_retention_policy(record) {
        warnings.push(err);
    }

    if let Err(err) = save_fn(record) {
        warnings.push(format!("failed to update record after retention: {err}"));
    }

    Ok((!warnings.is_empty()).then(|| warnings.join("; ")))
}

fn reconcile_paths_with_fs(rec: &mut RecordingRecord) {
    if rec.mic_path.as_ref().is_some_and(|p| !p.exists()) {
        rec.mic_path = None;
    }
    if rec.system_path.as_ref().is_some_and(|p| !p.exists()) {
        rec.system_path = None;
    }
    if rec.mixed_path.as_ref().is_some_and(|p| !p.exists()) {
        rec.mixed_path = None;
    }
    rec.export_paths.retain(|p| p.exists());
}

/// Reconciles all interrupted (`recording`/`transcribing`) and pending-retention
/// (`completed` with `retention_applied = false`) records in `store`.
pub fn reconcile_store_records(store: &RecordingStore) -> Result<usize, String> {
    let pending = store.list_requiring_recovery()?;
    let mut reconciled = 0usize;

    for mut rec in pending {
        match rec.status {
            RecordingStatus::Recording | RecordingStatus::Transcribing => {
                let phase = rec.status.as_str();
                reconcile_paths_with_fs(&mut rec);
                rec.status = RecordingStatus::Failed;
                rec.error_message = Some(if rec.mixed_path.is_some() {
                    format!("Interrupted during {phase}; ready to retry")
                } else {
                    format!("Interrupted during {phase}; mixed audio missing — cannot retry")
                });
                store.upsert(&rec)?;
                reconciled += 1;
            }
            RecordingStatus::Completed if !rec.retention_applied => {
                reconcile_paths_with_fs(&mut rec);
                let _ = apply_retention_policy(&mut rec);
                store.upsert(&rec)?;
                reconciled += 1;
            }
            _ => {}
        }
    }

    Ok(reconciled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::settings::{ExportFormats, InferenceBackend, RetentionPolicy};
    use std::fs;

    #[test]
    fn distinct_output_dirs_produce_distinct_ids() {
        let a = Path::new("/tmp/out_a/meeting");
        let b = Path::new("/tmp/out_b/meeting");
        assert_ne!(unique_recording_id(a), unique_recording_id(b));
    }

    #[test]
    fn skips_destructive_retention_if_initial_save_fails() {
        let dir = std::env::temp_dir().join("mom_history_save_guard_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mix = dir.join("mixed.wav");
        fs::write(&mix, b"mix").unwrap();

        let cfg = TranscribeJobConfig {
            model_dir: dir.clone(),
            model_name: "base".into(),
            whisper_cli_path: None,
            language: "en".into(),
            backend: InferenceBackend::Auto,
            export_formats: ExportFormats::default(),
            mic_enabled: false,
            system_audio_enabled: false,
            live_transcription: false,
            retention_policy: RetentionPolicy::KeepTranscriptOnly,
        };
        let artifacts = CaptureArtifacts {
            mic_path: None,
            system_path: None,
            mixed_path: mix.clone(),
        };
        let mut rec = build_record(
            &dir,
            "2026-12-23T12:00:00Z",
            &artifacts,
            &cfg,
            RecordingStatus::Transcribing,
        );

        let err = complete_and_apply_retention(None, &mut rec, vec![]).unwrap_err();
        assert!(err.contains("unavailable"));
        assert!(mix.exists(), "audio must not be deleted when save fails");
        assert!(!rec.retention_applied);

        let _ = fs::remove_dir_all(&dir);
    }
}
