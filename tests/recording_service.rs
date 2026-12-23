use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use mom::audio::wav::inspect_wav;
use mom::core::lifecycle::RecordingState;
use mom::services::recording_service::RecordingService;
use mom::storage::settings::{AppSettings, ExportFormats};
use mom::transcription::whisper::MockTranscriptionEngine;
use mom::transcription::{AudioSource, TranscriptSegment};

#[test]
fn recording_service_pause_resume_and_finalize_produces_three_wavs() {
    let out_root = std::env::temp_dir().join("mom_phase2_service_test");
    let _ = fs::remove_dir_all(&out_root);

    let mut svc = RecordingService::new_synthetic(out_root.clone());
    let t0 = Instant::now();
    svc.start(t0).unwrap();
    assert_eq!(svc.snapshot(t0).state, RecordingState::Recording);

    thread::sleep(Duration::from_millis(300));
    svc.tick(Instant::now());

    let t_pause = Instant::now();
    svc.pause(t_pause).unwrap();
    assert_eq!(svc.snapshot(t_pause).state, RecordingState::Paused);

    thread::sleep(Duration::from_millis(200));
    let t_resume = Instant::now();
    svc.resume(t_resume).unwrap();
    assert_eq!(svc.snapshot(t_resume).state, RecordingState::Recording);

    thread::sleep(Duration::from_millis(300));
    svc.finalize_blocking(Instant::now());

    let snap = svc.snapshot(Instant::now());
    assert_eq!(snap.state, RecordingState::Completed);

    let artifacts = svc.last_artifacts().expect("artifacts should be present");
    assert!(artifacts.mic_path.as_ref().is_some_and(|p| p.exists()));
    assert!(
        artifacts
            .system_path
            .as_ref()
            .is_some_and(|p| p.exists())
    );
    assert!(artifacts.mixed_path.exists());

    let mixed = inspect_wav(&artifacts.mixed_path).unwrap();
    assert_eq!(mixed.sample_rate, 16_000);
    assert_eq!(mixed.channels, 1);
    assert!(mixed.duration_seconds > 0.2);

    let _ = fs::remove_dir_all(&out_root);
}

#[test]
fn recording_service_stop_transcribes_and_exports_all_formats() {
    let out_root = std::env::temp_dir().join("mom_phase3_service_test");
    let _ = fs::remove_dir_all(&out_root);

    let mut svc = RecordingService::new_synthetic(out_root.clone());
    let settings = AppSettings {
        export_formats: ExportFormats {
            json: true,
            markdown: true,
            txt: true,
            srt: true,
        },
        ..Default::default()
    };
    svc.update_settings(&settings);
    svc.set_engine(Arc::new(MockTranscriptionEngine {
        language: "en".into(),
        segments: vec![TranscriptSegment {
            id: "segment-000001".into(),
            start_seconds: 0.0,
            end_seconds: 0.5,
            text: "Testing offline transcription.".into(),
            language: "en".into(),
            confidence: Some(0.95),
            source: AudioSource::Mixed,
            provisional: false,
            speaker_id: None,
        }],
    }));

    svc.start(Instant::now()).unwrap();
    thread::sleep(Duration::from_millis(250));
    svc.stop(Instant::now()).unwrap();

    for _ in 0..50 {
        svc.tick(Instant::now());
        if svc.snapshot(Instant::now()).state == RecordingState::Completed {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }

    assert_eq!(svc.snapshot(Instant::now()).state, RecordingState::Completed);
    let artifacts = svc.last_artifacts().expect("audio must be preserved");
    assert!(artifacts.mixed_path.exists());
    assert_eq!(svc.last_exports().len(), 4);
    for path in svc.last_exports() {
        assert!(path.exists(), "missing export {}", path.display());
    }

    let _ = fs::remove_dir_all(&out_root);
}
