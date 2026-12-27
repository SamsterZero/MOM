use std::fs;
use std::path::Path;

use crate::audio::capture::CaptureArtifacts;
use crate::audio::wav::inspect_wav;
use crate::core::time::format_iso8601_utc;
use crate::services::finalize::{TranscribeJobConfig, finalize_segments};
use crate::services::recovery::collect_segments;
use crate::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use crate::storage::retention::apply_retention_policy;

pub fn unique_recording_id(dir: &Path) -> String {
    let normalized = dir
        .canonicalize()
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned();
    // Deterministic 128-bit FNV-1a (two independent 64-bit passes) so IDs are
    // opaque, collision-resistant, and never store filesystem paths.
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in normalized.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 = h2.wrapping_mul(0x100000001b3);
        h2 ^= u64::from(b);
    }
    format!("rec_{h1:016x}{h2:016x}")
}

fn snapshot_json(cfg: &TranscribeJobConfig) -> String {
    serde_json::json!({
        "whisper_model": cfg.model_name,
        "language": cfg.language,
        "mic_enabled": cfg.mic_enabled,
        "system_audio_enabled": cfg.system_audio_enabled,
        "live_transcription": cfg.live_transcription,
    })
    .to_string()
}

pub fn build_active_record(
    dir: &Path,
    started_at: &str,
    cfg: &TranscribeJobConfig,
    status: RecordingStatus,
) -> RecordingRecord {
    let short_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| started_at.to_string());
    RecordingRecord {
        id: unique_recording_id(dir),
        title: format!("Recording {short_name}"),
        started_at: started_at.to_string(),
        duration_seconds: 0.0,
        status,
        error_message: None,
        output_dir: dir.to_path_buf(),
        retention_policy: cfg.retention_policy,
        retention_applied: false,
        settings_snapshot_json: snapshot_json(cfg),
    }
}

pub fn build_record(
    dir: &Path,
    started_at: &str,
    artifacts: &CaptureArtifacts,
    cfg: &TranscribeJobConfig,
    status: RecordingStatus,
) -> RecordingRecord {
    let mut rec = build_active_record(dir, started_at, cfg, status);
    rec.duration_seconds = inspect_wav(&artifacts.mixed_path)
        .map(|w| w.duration_seconds)
        .unwrap_or(0.0);
    rec
}

/// Persists a recording or finalization failure while preserving original timestamps,
/// metadata, and any partial audio/segment duration present on disk.
pub fn persist_failed_session(
    store: Option<&RecordingStore>,
    dir: &Path,
    started_at: &str,
    existing: Option<&RecordingRecord>,
    cfg: &TranscribeJobConfig,
    error: &str,
) -> Result<RecordingRecord, String> {
    let mut rec = existing
        .cloned()
        .or_else(|| {
            store.and_then(|db| {
                db.get(&unique_recording_id(dir))
                    .ok()
                    .flatten()
                    .or_else(|| db.get_by_output_dir(dir).ok().flatten())
            })
        })
        .unwrap_or_else(|| build_active_record(dir, started_at, cfg, RecordingStatus::Failed));

    // Preserve original started_at, title, and settings_snapshot_json.
    refresh_duration_from_disk(&mut rec);
    rec.status = RecordingStatus::Failed;
    rec.error_message = Some(error.to_string());
    save_record(store, &rec)?;
    Ok(rec)
}

fn refresh_duration_from_disk(rec: &mut RecordingRecord) {
    let mix = rec.mixed_wav_path();
    if mix.exists()
        && rec.duration_seconds <= 0.0
        && let Ok(info) = inspect_wav(&mix)
    {
        rec.duration_seconds = info.duration_seconds;
    }
}

/// Registers a directory recovered from orphaned segments without overwriting
/// existing metadata or timestamps if a record already exists in SQLite.
pub fn register_recovered_session(
    store: Option<&RecordingStore>,
    dir: &Path,
    fallback_started_at: &str,
    cfg: &TranscribeJobConfig,
) -> Result<RecordingRecord, String> {
    let id = unique_recording_id(dir);
    let existing = store.and_then(|db| {
        db.get(&id)
            .ok()
            .flatten()
            .or_else(|| db.get_by_output_dir(dir).ok().flatten())
    });
    let artifacts = CaptureArtifacts {
        mic_path: dir.join("mic.wav").exists().then(|| dir.join("mic.wav")),
        system_path: dir
            .join("system.wav")
            .exists()
            .then(|| dir.join("system.wav")),
        mixed_path: dir.join("mixed.wav"),
    };

    let rec = if let Some(mut old) = existing {
        refresh_duration_from_disk(&mut old);
        if matches!(
            old.status,
            RecordingStatus::Recording
                | RecordingStatus::Transcribing
                | RecordingStatus::Interrupted
                | RecordingStatus::Failed
        ) {
            old.status = RecordingStatus::Recovered;
            old.error_message = Some("Interrupted recording recovered; ready to transcribe".into());
        }
        old
    } else {
        let inferred_started = fs::metadata(dir)
            .and_then(|m| m.modified())
            .map(format_iso8601_utc)
            .unwrap_or_else(|_| fallback_started_at.to_string());
        let mut fresh = build_record(
            dir,
            &inferred_started,
            &artifacts,
            cfg,
            RecordingStatus::Recovered,
        );
        fresh.error_message = Some("Interrupted recording recovered; ready to transcribe".into());
        fresh
    };

    save_record(store, &rec)?;
    Ok(rec)
}

pub fn save_record(store: Option<&RecordingStore>, record: &RecordingRecord) -> Result<(), String> {
    let db = store.ok_or_else(|| "SQLite history store is unavailable".to_string())?;
    db.upsert(record)
}

/// Deletes a recording's SQLite entry as well as its output directory and contained files.
pub fn delete_recording_and_files(
    store: Option<&RecordingStore>,
    record: &RecordingRecord,
) -> Result<(), String> {
    if record.output_dir.exists() {
        fs::remove_dir_all(&record.output_dir).map_err(|e| {
            format!(
                "failed to remove recording folder {}: {e}",
                record.output_dir.display()
            )
        })?;
    }
    if let Some(db) = store {
        db.delete(&record.id)?;
    }
    Ok(())
}

/// Persists the `Completed` record *before* running destructive retention, then
/// persists the post-cleanup `retention_applied` status.
pub fn complete_and_apply_retention(
    store: Option<&RecordingStore>,
    record: &mut RecordingRecord,
) -> Result<Option<String>, String> {
    complete_and_apply_retention_with(record, |rec| save_record(store, rec))
}

/// Testable implementation of two-phase retention persistence.
pub fn complete_and_apply_retention_with<F>(
    record: &mut RecordingRecord,
    mut save_fn: F,
) -> Result<Option<String>, String>
where
    F: FnMut(&RecordingRecord) -> Result<(), String>,
{
    record.status = RecordingStatus::Completed;
    record.error_message = None;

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

/// Reconciles all interrupted (`recording`/`transcribing`) and pending-retention
/// (`completed` with `retention_applied = false`) records in `store`.
pub fn reconcile_store_records(store: &RecordingStore) -> Result<usize, String> {
    let pending = store.list_requiring_recovery()?;
    let mut reconciled = 0usize;

    for mut rec in pending {
        match rec.status {
            RecordingStatus::Recording | RecordingStatus::Transcribing => {
                let phase = rec.status.as_str();
                if !rec.mixed_wav_path().exists() {
                    let segments = collect_segments(&rec.output_dir);
                    if !segments.is_empty()
                        && finalize_segments(None, segments, &rec.output_dir).is_ok()
                    {
                        refresh_duration_from_disk(&mut rec);
                        rec.status = RecordingStatus::Recovered;
                        rec.error_message =
                            Some("Interrupted recording recovered; ready to transcribe".into());
                        store.upsert(&rec)?;
                        reconciled += 1;
                        continue;
                    }
                }
                rec.status = RecordingStatus::Interrupted;
                rec.error_message = Some(if rec.mixed_wav_path().exists() {
                    format!("Interrupted during {phase}; ready to retry")
                } else {
                    format!("Interrupted during {phase}; mixed audio missing — cannot retry")
                });
                store.upsert(&rec)?;
                reconciled += 1;
            }
            RecordingStatus::Completed if !rec.retention_applied => {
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
    fn distinct_output_dirs_produce_distinct_ids_without_paths() {
        let a = Path::new("/tmp/out_a/meeting");
        let b = Path::new("/tmp/out_b/meeting");
        let id_a = unique_recording_id(a);
        let id_b = unique_recording_id(b);
        assert_ne!(id_a, id_b);
        assert!(id_a.starts_with("rec_"));
        assert!(!id_a.contains('/'));
        assert!(!id_a.contains('\\'));
        assert!(!id_a.contains("meeting"));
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

        let err = complete_and_apply_retention(None, &mut rec).unwrap_err();
        assert!(err.contains("unavailable"));
        assert!(mix.exists(), "audio must not be deleted when save fails");
        assert!(!rec.retention_applied);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_recording_and_files_removes_folder_and_db_row() {
        let root = std::env::temp_dir().join("mom_history_delete_test");
        let _ = fs::remove_dir_all(&root);
        let sess = root.join("sess-del");
        fs::create_dir_all(&sess).unwrap();
        let mix = sess.join("mixed.wav");
        let txt = sess.join("transcript.txt");
        fs::write(&mix, b"mix").unwrap();
        fs::write(&txt, b"hello").unwrap();

        let store = RecordingStore::open(&root.join("mom.db")).unwrap();
        let cfg = TranscribeJobConfig {
            model_dir: root.clone(),
            model_name: "base".into(),
            whisper_cli_path: None,
            language: "en".into(),
            backend: InferenceBackend::Auto,
            export_formats: ExportFormats::default(),
            mic_enabled: false,
            system_audio_enabled: false,
            live_transcription: false,
            retention_policy: RetentionPolicy::KeepAll,
        };
        let artifacts = CaptureArtifacts {
            mic_path: None,
            system_path: None,
            mixed_path: mix,
        };
        let rec = build_record(
            &sess,
            "2026-12-24T00:00:00Z",
            &artifacts,
            &cfg,
            RecordingStatus::Completed,
        );
        store.upsert(&rec).unwrap();

        delete_recording_and_files(Some(&store), &rec).unwrap();
        assert!(!sess.exists());
        assert!(store.get(&rec.id).unwrap().is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
