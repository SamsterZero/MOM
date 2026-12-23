use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use crate::core::logging;
use crate::storage::database::{RecordingRecord, RecordingStatus};
use crate::storage::settings::RetentionPolicy;

const TRANSCRIPT_FILENAMES: &[&str] = &[
    "transcript.json",
    "transcript.md",
    "transcript.txt",
    "transcript.srt",
];

/// Applies `record.retention_policy` ONLY after successful final transcription & export.
///
/// Failed or incomplete recordings are never pruned so audio remains available for retry.
/// `retention_applied` is set to `true` only when all required deletions succeed.
pub fn apply_retention_policy(record: &mut RecordingRecord) -> Result<Vec<PathBuf>, String> {
    if record.status != RecordingStatus::Completed {
        return Err("cannot apply retention before recording is completed".to_string());
    }
    if record.retention_applied {
        return Ok(Vec::new());
    }

    let mut deleted = Vec::new();
    let mut failures = Vec::new();

    match record.retention_policy {
        RetentionPolicy::KeepAll => {
            record.retention_summary = Some("kept all audio tracks and transcript".into());
        }
        RetentionPolicy::KeepMixedAndTranscript => {
            remove_opt_path(&mut record.mic_path, &mut deleted, &mut failures);
            remove_opt_path(&mut record.system_path, &mut deleted, &mut failures);
            record.retention_summary = Some(format!(
                "kept mixed audio and transcript; removed {} source track(s)",
                deleted.len()
            ));
        }
        RetentionPolicy::KeepTranscriptOnly => {
            remove_opt_path(&mut record.mic_path, &mut deleted, &mut failures);
            remove_opt_path(&mut record.system_path, &mut deleted, &mut failures);
            remove_opt_path(&mut record.mixed_path, &mut deleted, &mut failures);
            record.retention_summary = Some(format!(
                "kept transcript only; removed {} audio file(s)",
                deleted.len()
            ));
        }
        RetentionPolicy::KeepAudioOnly => {
            let mut candidates: BTreeSet<PathBuf> = record.export_paths.iter().cloned().collect();
            for name in TRANSCRIPT_FILENAMES {
                let p = record.session_dir.join(name);
                if p.exists() {
                    candidates.insert(p);
                }
            }

            let mut remaining = Vec::new();
            for p in candidates {
                if p.exists() {
                    match fs::remove_file(&p) {
                        Ok(()) => {
                            deleted.push(p);
                        }
                        Err(err) => {
                            logging::warn(&format!(
                                "retention cleanup failed for {}: {err}",
                                p.display()
                            ));
                            failures.push(format!("{}: {err}", p.display()));
                            remaining.push(p);
                        }
                    }
                }
            }
            record.export_paths = remaining;
            record.retention_summary = Some(format!(
                "kept audio only; removed {} transcript file(s)",
                deleted.len()
            ));
        }
    }

    if !failures.is_empty() {
        record.retention_applied = false;
        record.retention_summary = Some(format!(
            "retention cleanup incomplete ({} failure(s)); removed {} file(s)",
            failures.len(),
            deleted.len()
        ));
        return Err(format!(
            "retention cleanup failed for: {}",
            failures.join("; ")
        ));
    }

    record.retention_applied = true;
    Ok(deleted)
}

fn remove_opt_path(
    slot: &mut Option<PathBuf>,
    deleted: &mut Vec<PathBuf>,
    failures: &mut Vec<String>,
) {
    if let Some(path) = slot.as_ref() {
        if path.exists() {
            match fs::remove_file(path) {
                Ok(()) => {
                    deleted.push(path.clone());
                    *slot = None;
                }
                Err(err) => {
                    logging::warn(&format!(
                        "retention cleanup failed for {}: {err}",
                        path.display()
                    ));
                    failures.push(format!("{}: {err}", path.display()));
                }
            }
        } else {
            *slot = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn make_record(
        dir: &std::path::Path,
        status: RecordingStatus,
        policy: RetentionPolicy,
    ) -> RecordingRecord {
        fs::create_dir_all(dir).unwrap();
        let mic = dir.join("mic.wav");
        let sys = dir.join("system.wav");
        let mix = dir.join("mixed.wav");
        let json = dir.join("transcript.json");
        fs::write(&mic, b"mic").unwrap();
        fs::write(&sys, b"sys").unwrap();
        fs::write(&mix, b"mix").unwrap();
        fs::write(&json, b"{}").unwrap();

        RecordingRecord {
            id: "rec-ret".into(),
            title: "Test".into(),
            started_at: "2026-12-23T12:00:00Z".into(),
            duration_seconds: 5.0,
            status,
            error_message: None,
            session_dir: dir.to_path_buf(),
            mic_path: Some(mic),
            system_path: Some(sys),
            mixed_path: Some(mix),
            export_paths: vec![json],
            retention_policy: policy,
            retention_applied: false,
            retention_summary: None,
            settings_snapshot_json: "{}".into(),
        }
    }

    #[test]
    fn refuses_retention_on_failed_recording() {
        let dir = env::temp_dir().join("mom_retention_failed_test");
        let _ = fs::remove_dir_all(&dir);
        let mut rec = make_record(
            &dir,
            RecordingStatus::Failed,
            RetentionPolicy::KeepTranscriptOnly,
        );

        let err = apply_retention_policy(&mut rec).unwrap_err();
        assert!(err.contains("completed"));
        assert!(rec.mixed_path.as_ref().unwrap().exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keep_mixed_and_transcript_deletes_only_source_tracks() {
        let dir = env::temp_dir().join("mom_retention_mixed_test");
        let _ = fs::remove_dir_all(&dir);
        let mut rec = make_record(
            &dir,
            RecordingStatus::Completed,
            RetentionPolicy::KeepMixedAndTranscript,
        );

        let deleted = apply_retention_policy(&mut rec).unwrap();
        assert_eq!(deleted.len(), 2);
        assert!(!dir.join("mic.wav").exists());
        assert!(!dir.join("system.wav").exists());
        assert!(dir.join("mixed.wav").exists());
        assert!(dir.join("transcript.json").exists());
        assert!(rec.retention_applied);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keep_transcript_only_deletes_all_audio() {
        let dir = env::temp_dir().join("mom_retention_transcript_test");
        let _ = fs::remove_dir_all(&dir);
        let mut rec = make_record(
            &dir,
            RecordingStatus::Completed,
            RetentionPolicy::KeepTranscriptOnly,
        );

        let deleted = apply_retention_policy(&mut rec).unwrap();
        assert_eq!(deleted.len(), 3);
        assert!(!dir.join("mixed.wav").exists());
        assert!(dir.join("transcript.json").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keep_audio_only_removes_leftover_transcript_files() {
        let dir = env::temp_dir().join("mom_retention_audio_only_leftover_test");
        let _ = fs::remove_dir_all(&dir);
        let mut rec = make_record(
            &dir,
            RecordingStatus::Completed,
            RetentionPolicy::KeepAudioOnly,
        );
        // Simulate an earlier failed attempt leaving a transcript.md not listed in export_paths.
        let leftover_md = dir.join("transcript.md");
        fs::write(&leftover_md, b"# leftover").unwrap();

        let deleted = apply_retention_policy(&mut rec).unwrap();
        assert_eq!(deleted.len(), 2);
        assert!(!dir.join("transcript.json").exists());
        assert!(!leftover_md.exists());
        assert!(dir.join("mixed.wav").exists());
        assert!(rec.retention_applied);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_deletion_does_not_mark_retention_applied() {
        let dir = env::temp_dir().join("mom_retention_unwritable_test");
        let _ = fs::remove_dir_all(&dir);
        let mut rec = make_record(
            &dir,
            RecordingStatus::Completed,
            RetentionPolicy::KeepTranscriptOnly,
        );
        // Replace mic.wav with a non-empty directory so fs::remove_file fails reliably.
        let mic = rec.mic_path.clone().unwrap();
        fs::remove_file(&mic).unwrap();
        fs::create_dir_all(&mic).unwrap();
        fs::write(mic.join("nested"), b"1").unwrap();

        let err = apply_retention_policy(&mut rec).unwrap_err();
        assert!(err.contains("retention cleanup failed"));
        assert!(!rec.retention_applied);
        assert!(mic.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
