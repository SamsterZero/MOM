use std::fs;
use std::path::Path;

use mom::audio::capture::CaptureArtifacts;
use mom::services::finalize::TranscribeJobConfig;
use mom::services::history::{
    build_record, complete_and_apply_retention_with, reconcile_store_records,
};
use mom::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use mom::storage::settings::{ExportFormats, InferenceBackend, RetentionPolicy};

fn dummy_cfg(dir: &Path, policy: RetentionPolicy) -> TranscribeJobConfig {
    TranscribeJobConfig {
        model_dir: dir.to_path_buf(),
        model_name: "base".into(),
        whisper_cli_path: None,
        language: "en".into(),
        backend: InferenceBackend::Auto,
        export_formats: ExportFormats::default(),
        mic_enabled: true,
        system_audio_enabled: false,
        live_transcription: false,
        retention_policy: policy,
    }
}

#[test]
fn db_failure_before_cleanup_preserves_all_audio() {
    let dir = std::env::temp_dir().join("mom_integrity_fail_before");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mix = dir.join("mixed.wav");
    let json = dir.join("transcript.json");
    fs::write(&mix, b"mix").unwrap();
    fs::write(&json, b"{}").unwrap();

    let cfg = dummy_cfg(&dir, RetentionPolicy::KeepTranscriptOnly);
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

    let err = complete_and_apply_retention_with(&mut rec, vec![json], |_| {
        Err("simulated disk full".to_string())
    })
    .unwrap_err();
    assert!(err.contains("simulated disk full"));
    assert!(mix.exists(), "audio must not be deleted if pre-save fails");
    assert!(!rec.retention_applied);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn db_failure_after_cleanup_is_reconciled_on_startup() {
    let dir = std::env::temp_dir().join("mom_integrity_fail_after");
    let _ = fs::remove_dir_all(&dir);
    let sess = dir.join("session_a");
    fs::create_dir_all(&sess).unwrap();
    let mix = sess.join("mixed.wav");
    let json = sess.join("transcript.json");
    fs::write(&mix, b"mix").unwrap();
    fs::write(&json, b"{}").unwrap();

    let store = RecordingStore::open(&dir.join("mom.db")).unwrap();
    let cfg = dummy_cfg(&sess, RetentionPolicy::KeepTranscriptOnly);
    let artifacts = CaptureArtifacts {
        mic_path: None,
        system_path: None,
        mixed_path: mix.clone(),
    };
    let mut rec = build_record(
        &sess,
        "2026-12-23T12:00:00Z",
        &artifacts,
        &cfg,
        RecordingStatus::Transcribing,
    );

    let mut save_calls = 0usize;
    let warn = complete_and_apply_retention_with(&mut rec, vec![json], |r| {
        save_calls += 1;
        if save_calls == 1 {
            store.upsert(r)
        } else {
            Err("simulated second save failure".to_string())
        }
    })
    .unwrap()
    .expect("second save failure must return a warning");
    assert!(warn.contains("simulated second save failure"));
    assert!(!mix.exists(), "KeepTranscriptOnly deleted mixed.wav");

    // In SQLite, the first save persisted Completed with retention_applied = false.
    let stale = store.get(&rec.id).unwrap().unwrap();
    assert_eq!(stale.status, RecordingStatus::Completed);
    assert!(!stale.retention_applied);
    assert!(stale.mixed_path.is_some());

    // Simulate next startup reconciliation.
    let reconciled = reconcile_store_records(&store).unwrap();
    assert_eq!(reconciled, 1);

    let fixed = store.get(&rec.id).unwrap().unwrap();
    assert_eq!(fixed.status, RecordingStatus::Completed);
    assert!(fixed.retention_applied);
    assert!(fixed.mixed_path.is_none());

    // Reconciliation must be idempotent.
    assert_eq!(reconcile_store_records(&store).unwrap(), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recovers_interrupted_records_older_than_latest_100_and_handles_missing_audio() {
    let dir = std::env::temp_dir().join("mom_integrity_over_100");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let store = RecordingStore::open(&dir.join("mom.db")).unwrap();

    // Create two old interrupted records (oldest timestamps).
    let rec_dir_1 = dir.join("old_transcribing_with_audio");
    fs::create_dir_all(&rec_dir_1).unwrap();
    let mix_1 = rec_dir_1.join("mixed.wav");
    fs::write(&mix_1, b"mix").unwrap();

    let old_transcribing = RecordingRecord {
        id: "old-transcribing".into(),
        title: "Old Transcribing".into(),
        started_at: "2026-01-01T00:00:00Z".into(),
        duration_seconds: 10.0,
        status: RecordingStatus::Transcribing,
        error_message: None,
        session_dir: rec_dir_1,
        mic_path: None,
        system_path: None,
        mixed_path: Some(mix_1),
        export_paths: vec![],
        retention_policy: RetentionPolicy::KeepAll,
        retention_applied: false,
        retention_summary: None,
        settings_snapshot_json: "{}".into(),
    };
    store.upsert(&old_transcribing).unwrap();

    let old_recording_missing_audio = RecordingRecord {
        id: "old-recording-missing".into(),
        title: "Old Recording Missing Audio".into(),
        started_at: "2026-01-01T00:01:00Z".into(),
        duration_seconds: 0.0,
        status: RecordingStatus::Recording,
        error_message: None,
        session_dir: dir.join("nonexistent_dir"),
        mic_path: None,
        system_path: None,
        mixed_path: Some(dir.join("nonexistent_dir/mixed.wav")),
        export_paths: vec![],
        retention_policy: RetentionPolicy::KeepAll,
        retention_applied: false,
        retention_summary: None,
        settings_snapshot_json: "{}".into(),
    };
    store.upsert(&old_recording_missing_audio).unwrap();

    // Insert 110 newer Completed records so the two interrupted records are beyond top 100.
    for i in 0..110u32 {
        let r = RecordingRecord {
            id: format!("newer-{i:03}"),
            title: format!("Newer {i}"),
            started_at: format!("2026-12-23T10:{:02}:{:02}Z", i / 60, i % 60),
            duration_seconds: 5.0,
            status: RecordingStatus::Completed,
            error_message: None,
            session_dir: dir.join(format!("newer_{i:03}")),
            mic_path: None,
            system_path: None,
            mixed_path: None,
            export_paths: vec![],
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: true,
            retention_summary: Some("kept all".into()),
            settings_snapshot_json: "{}".into(),
        };
        store.upsert(&r).unwrap();
    }

    let reconciled = reconcile_store_records(&store).unwrap();
    assert_eq!(reconciled, 2);

    let r1 = store.get("old-transcribing").unwrap().unwrap();
    assert_eq!(r1.status, RecordingStatus::Interrupted);
    assert!(r1.mixed_path.is_some());
    assert!(r1.error_message.unwrap().contains("ready to retry"));

    let r2 = store.get("old-recording-missing").unwrap().unwrap();
    assert_eq!(r2.status, RecordingStatus::Interrupted);
    assert!(r2.mixed_path.is_none());
    assert!(r2.error_message.unwrap().contains("mixed audio missing"));

    // Idempotent on repeated startup.
    assert_eq!(reconcile_store_records(&store).unwrap(), 0);

    let _ = fs::remove_dir_all(&dir);
}
