use std::fs;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use mom::core::lifecycle::RecordingState;
use mom::services::finalize::TranscribeJobConfig;
use mom::services::history::register_recovered_session;
use mom::services::recording_service::RecordingService;
use mom::storage::database::{RecordingRecord, RecordingStatus, RecordingStore};
use mom::storage::settings::{AppSettings, ExportFormats, RetentionPolicy};
use mom::transcription::engine::{
    TranscriptionEngine, TranscriptionError, TranscriptionOptions, TranscriptionOutput,
};
use mom::transcription::whisper::MockTranscriptionEngine;
use mom::transcription::{AudioSource, TranscriptSegment};

fn write_test_wav(path: &Path) {
    let mut f = File::create(path).unwrap();
    let data_bytes: u32 = 16_000;
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&16_000u32.to_le_bytes()).unwrap();
    f.write_all(&32_000u32.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();
    f.write_all(&vec![0u8; data_bytes as usize]).unwrap();
}

struct ToggleFailEngine {
    should_fail: Arc<AtomicBool>,
    delay_ms: u64,
}

impl TranscriptionEngine for ToggleFailEngine {
    fn name(&self) -> &'static str {
        "toggle-mock"
    }

    fn transcribe_file(
        &self,
        _audio_path: &Path,
        _options: &TranscriptionOptions,
    ) -> Result<TranscriptionOutput, TranscriptionError> {
        if self.delay_ms > 0 {
            thread::sleep(Duration::from_millis(self.delay_ms));
        }
        if self.should_fail.load(Ordering::Relaxed) {
            return Err(TranscriptionError::InferenceFailed(
                "simulated transcription failure".into(),
            ));
        }
        Ok(TranscriptionOutput {
            engine_name: "toggle-mock".into(),
            detected_language: "en".into(),
            segments: vec![TranscriptSegment {
                id: "seg-1".into(),
                start_seconds: 0.0,
                end_seconds: 0.5,
                text: "Recovered transcript text.".into(),
                language: "en".into(),
                confidence: Some(0.95),
                source: AudioSource::Mixed,
                provisional: false,
                speaker_id: None,
            }],
        })
    }
}

#[test]
fn startup_recovery_with_unavailable_db_preserves_and_merges_audio() {
    let root = std::env::temp_dir().join("mom_p5_db_unavailable_recovery");
    let _ = fs::remove_dir_all(&root);
    let sess = root.join("2026-12-23_crash_no_db");
    fs::create_dir_all(&sess).unwrap();
    write_test_wav(&sess.join("seg_000_mixed.wav"));

    let settings = AppSettings {
        output_dir: root.clone(),
        ..Default::default()
    };
    let svc = RecordingService::from_settings_with_store(&settings, None);
    assert!(svc.store().is_none());
    assert!(sess.join("mixed.wav").exists());
    assert!(
        svc.snapshot(Instant::now())
            .warning
            .as_deref()
            .is_some_and(|w| w.contains("Recovered 1"))
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn repeated_startup_recovery_is_idempotent_and_preserves_timestamps() {
    let root = std::env::temp_dir().join("mom_p5_idempotent_recovery");
    let _ = fs::remove_dir_all(&root);
    let sess = root.join("2026-12-23_interrupted");
    fs::create_dir_all(&sess).unwrap();
    write_test_wav(&sess.join("seg_000_mixed.wav"));

    let store = RecordingStore::open(&root.join("mom.db")).unwrap();
    let cfg = TranscribeJobConfig::from_settings(&AppSettings::default());
    let original_ts = "2026-12-20T09:15:00Z";
    store
        .upsert(&RecordingRecord {
            id: mom::services::history::unique_recording_id(&sess),
            title: "Original Meeting".into(),
            started_at: original_ts.into(),
            duration_seconds: 0.0,
            status: RecordingStatus::Recording,
            error_message: None,
            output_dir: sess.clone(),
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: false,
            settings_snapshot_json: r#"{"whisper_model":"small"}"#.into(),
        })
        .unwrap();

    let settings = AppSettings {
        output_dir: root.clone(),
        ..Default::default()
    };
    let _svc1 = RecordingService::from_settings_with_store(&settings, Some(store));
    let store2 = RecordingStore::open(&root.join("mom.db")).unwrap();
    let all = store2.list_recent(10).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].status, RecordingStatus::Recovered);
    assert_eq!(all[0].started_at, original_ts);
    assert_eq!(all[0].title, "Original Meeting");
    assert_eq!(
        all[0].settings_snapshot_json,
        r#"{"whisper_model":"small"}"#
    );

    // Second startup recovery must not duplicate or overwrite.
    let _svc2 = RecordingService::from_settings_with_store(&settings, Some(store2));
    let store3 = RecordingStore::open(&root.join("mom.db")).unwrap();
    let _ = register_recovered_session(Some(&store3), &sess, "2026-12-23T23:59:59Z", &cfg);
    let after = store3.list_recent(10).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].started_at, original_ts);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn transcription_failure_and_export_retry_and_concurrent_guard() {
    let root = std::env::temp_dir().join("mom_p5_retry_lifecycle");
    let _ = fs::remove_dir_all(&root);
    let sess = root.join("sess-retry");
    fs::create_dir_all(&sess).unwrap();
    let mix = sess.join("mixed.wav");
    write_test_wav(&mix);

    let store = RecordingStore::open(&root.join("mom.db")).unwrap();
    let settings = AppSettings {
        output_dir: root.clone(),
        export_formats: ExportFormats {
            json: true,
            markdown: true,
            txt: false,
            srt: false,
        },
        ..Default::default()
    };
    let cfg = TranscribeJobConfig::from_settings(&settings);
    let mut rec = mom::services::history::build_record(
        &sess,
        "2026-12-23T10:00:00Z",
        &mom::audio::capture::CaptureArtifacts {
            mic_path: None,
            system_path: None,
            mixed_path: mix.clone(),
        },
        &cfg,
        RecordingStatus::TranscriptionFailed,
    );
    store.upsert(&rec).unwrap();

    let should_fail = Arc::new(AtomicBool::new(true));
    let mut svc = RecordingService::from_settings_with_store(&settings, Some(store));
    svc.set_engine(Arc::new(ToggleFailEngine {
        should_fail: Arc::clone(&should_fail),
        delay_ms: 80,
    }));

    // 1) Retry transcription while failing -> TranscriptionFailed
    svc.retry_history_record(rec.clone()).unwrap();
    // Concurrent retry must be rejected while job is active.
    assert!(svc.retry_history_record(rec.clone()).is_err());

    for _ in 0..40 {
        svc.tick(Instant::now());
        if matches!(svc.snapshot(Instant::now()).state, RecordingState::Error(_)) {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let db_after_fail = svc.store().unwrap().get(&rec.id).unwrap().unwrap();
    assert_eq!(db_after_fail.status, RecordingStatus::TranscriptionFailed);

    // 2) Retry transcription after fixing failure -> Completed
    should_fail.store(false, Ordering::Relaxed);
    svc.retry_history_record(db_after_fail.clone()).unwrap();
    for _ in 0..40 {
        svc.tick(Instant::now());
        if svc.snapshot(Instant::now()).state == RecordingState::Completed {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let db_completed = svc.store().unwrap().get(&rec.id).unwrap().unwrap();
    assert_eq!(db_completed.status, RecordingStatus::Completed);
    assert!(sess.join("transcript.json").exists());
    assert!(sess.join("transcript.md").exists());

    // 3) Simulate ExportFailed with usable transcript.json -> retry_export_history_record -> Completed
    let _ = fs::remove_file(sess.join("transcript.md"));
    rec = db_completed;
    rec.status = RecordingStatus::ExportFailed;
    rec.retention_applied = false;
    rec.error_message = Some("simulated export error".into());
    svc.store().unwrap().upsert(&rec).unwrap();

    svc.set_engine(Arc::new(MockTranscriptionEngine {
        language: "en".into(),
        segments: vec![],
    }));
    svc.retry_export_history_record(rec.clone()).unwrap();
    for _ in 0..40 {
        svc.tick(Instant::now());
        if svc.snapshot(Instant::now()).state == RecordingState::Completed {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let db_reexported = svc.store().unwrap().get(&rec.id).unwrap().unwrap();
    assert_eq!(db_reexported.status, RecordingStatus::Completed);
    assert!(sess.join("transcript.md").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn pagination_lists_more_than_100_records() {
    let root = std::env::temp_dir().join("mom_p5_pagination_105");
    let _ = fs::remove_dir_all(&root);
    let store = RecordingStore::open(&root.join("mom.db")).unwrap();

    for i in 0..105 {
        store
            .upsert(&RecordingRecord {
                id: format!("rec-{i:03}"),
                title: format!("Recording {i}"),
                started_at: format!("2026-12-23T00:{:02}:{:02}Z", i / 60, i % 60),
                duration_seconds: 1.0,
                status: RecordingStatus::Completed,
                error_message: None,
                output_dir: root.join(format!("rec-{i:03}")),
                retention_policy: RetentionPolicy::KeepAll,
                retention_applied: true,
                settings_snapshot_json: "{}".into(),
            })
            .unwrap();
    }

    assert_eq!(store.count_all().unwrap(), 105);
    let p1 = store.list_page(50, 0).unwrap();
    let p2 = store.list_page(50, 50).unwrap();
    let p3 = store.list_page(50, 100).unwrap();
    assert_eq!(p1.len(), 50);
    assert_eq!(p2.len(), 50);
    assert_eq!(p3.len(), 5);
    assert_eq!(p1[0].id, "rec-104");
    assert_eq!(p3[4].id, "rec-000");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn recording_creation_and_completion_persists_to_store() {
    let root = std::env::temp_dir().join("mom_p5_create_complete_store");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let store = RecordingStore::open(&root.join("mom.db")).unwrap();
    let mut settings = AppSettings {
        output_dir: root.clone(),
        mic_enabled: true,
        system_audio_enabled: true,
        live_transcription: false,
        retention_policy: RetentionPolicy::KeepMixedAndTranscript,
        ..Default::default()
    };
    let mut svc = RecordingService::new_synthetic(root.clone()).with_store(store);
    settings.retention_policy = RetentionPolicy::KeepMixedAndTranscript;
    svc.update_settings(&settings);
    svc.set_engine(Arc::new(MockTranscriptionEngine {
        language: "en".into(),
        segments: vec![TranscriptSegment {
            id: "seg-1".into(),
            start_seconds: 0.0,
            end_seconds: 0.5,
            text: "Hello from store lifecycle".into(),
            language: "en".into(),
            confidence: Some(0.99),
            source: AudioSource::Mixed,
            provisional: false,
            speaker_id: None,
        }],
    }));

    let t0 = Instant::now();
    svc.start(t0).unwrap();
    thread::sleep(Duration::from_millis(250));
    svc.stop(t0 + Duration::from_millis(250)).unwrap();

    for _ in 0..80 {
        svc.tick(Instant::now());
        if svc.snapshot(Instant::now()).state == RecordingState::Completed {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    assert_eq!(
        svc.snapshot(Instant::now()).state,
        RecordingState::Completed
    );
    let records = svc.store().unwrap().list_recent(10).unwrap();
    assert_eq!(records.len(), 1);
    let rec = &records[0];
    assert_eq!(rec.status, RecordingStatus::Completed);
    assert!(rec.retention_applied);
    assert_eq!(
        rec.retention_policy,
        RetentionPolicy::KeepMixedAndTranscript
    );
    assert!(rec.existing_mixed_path().is_some());
    assert!(rec.existing_mic_path().is_none());
    assert!(rec.existing_system_path().is_none());
    assert!(rec.transcript_json_path().exists());

    let _ = fs::remove_dir_all(&root);
}
