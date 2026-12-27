use std::fs;
use std::path::{Path, PathBuf};

use crate::core::logging;
use crate::storage::database::{RecordingRecord, RecordingStatus, TRANSCRIPT_FILENAMES};
use crate::storage::settings::RetentionPolicy;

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
        RetentionPolicy::KeepAll => {}
        RetentionPolicy::KeepMixedAndTranscript => {
            remove_if_exists(&record.mic_wav_path(), &mut deleted, &mut failures);
            remove_if_exists(&record.system_wav_path(), &mut deleted, &mut failures);
        }
        RetentionPolicy::KeepTranscriptOnly => {
            remove_if_exists(&record.mic_wav_path(), &mut deleted, &mut failures);
            remove_if_exists(&record.system_wav_path(), &mut deleted, &mut failures);
            remove_if_exists(&record.mixed_wav_path(), &mut deleted, &mut failures);
        }
        RetentionPolicy::KeepAudioOnly => {
            for name in TRANSCRIPT_FILENAMES {
                let p = record.output_dir.join(name);
                remove_if_exists(&p, &mut deleted, &mut failures);
            }
        }
    }

    if !failures.is_empty() {
        record.retention_applied = false;
        return Err(format!(
            "retention cleanup failed for: {}",
            failures.join("; ")
        ));
    }

    record.retention_applied = true;
    Ok(deleted)
}

fn remove_if_exists(path: &Path, deleted: &mut Vec<PathBuf>, failures: &mut Vec<String>) {
    if path.exists() {
        match fs::remove_file(path) {
            Ok(()) => deleted.push(path.to_path_buf()),
            Err(err) => {
                logging::warn(&format!(
                    "retention cleanup failed for {}: {err}",
                    path.display()
                ));
                failures.push(format!("{}: {err}", path.display()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn make_record(
        dir: &Path,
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
            output_dir: dir.to_path_buf(),
            retention_policy: policy,
            retention_applied: false,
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
        assert!(rec.mixed_wav_path().exists());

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
        let mic = rec.mic_wav_path();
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
