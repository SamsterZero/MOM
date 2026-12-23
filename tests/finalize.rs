use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use mom::audio::capture::{CaptureArtifacts, verify_artifacts};
use mom::services::finalize::{finalize_segments, finalize_segments_with};

fn write_wav(path: &Path, data_bytes: u32) {
    let mut f = File::create(path).unwrap();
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

fn make_segments(dir: &Path) -> Vec<CaptureArtifacts> {
    fs::create_dir_all(dir).unwrap();
    let s0_mic = dir.join("seg_000_mic.wav");
    let s0_mix = dir.join("seg_000_mixed.wav");
    let s1_mic = dir.join("seg_001_mic.wav");
    let s1_mix = dir.join("seg_001_mixed.wav");
    write_wav(&s0_mic, 16_000);
    write_wav(&s0_mix, 16_000);
    write_wav(&s1_mic, 16_000);
    write_wav(&s1_mix, 16_000);
    vec![
        CaptureArtifacts {
            mic_path: Some(s0_mic),
            system_path: None,
            mixed_path: s0_mix,
        },
        CaptureArtifacts {
            mic_path: Some(s1_mic),
            system_path: None,
            mixed_path: s1_mix,
        },
    ]
}

#[test]
fn successful_merge_verifies_and_cleans_segments() {
    let dir = std::env::temp_dir().join("mom_finalize_ok_test");
    let _ = fs::remove_dir_all(&dir);
    let segs = make_segments(&dir);

    let (artifacts, warning) = finalize_segments(None, segs.clone(), &dir).unwrap();
    assert!(warning.is_none());
    assert!(artifacts.mixed_path.exists());
    assert!(artifacts.mic_path.unwrap().exists());
    for seg in segs {
        assert!(!seg.mixed_path.exists());
        assert!(!seg.mic_path.unwrap().exists());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn verification_failure_preserves_source_segments() {
    let dir = std::env::temp_dir().join("mom_finalize_verify_fail_test");
    let _ = fs::remove_dir_all(&dir);
    let segs = make_segments(&dir);

    let err = finalize_segments_with(
        None,
        segs.clone(),
        &dir,
        |_| Err("simulated verification failure".to_string()),
        |p| fs::remove_file(p).map_err(|e| e.to_string()),
    )
    .unwrap_err();
    assert!(err.contains("simulated verification failure"));
    for seg in segs {
        assert!(seg.mixed_path.exists(), "segment must be preserved");
        assert!(
            seg.mic_path.unwrap().exists(),
            "mic segment must be preserved"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn merge_failure_preserves_source_segments() {
    let dir = std::env::temp_dir().join("mom_finalize_merge_fail_test");
    let _ = fs::remove_dir_all(&dir);
    let segs = make_segments(&dir);

    // Corrupt one segment so concatenation fails.
    fs::write(&segs[1].mixed_path, b"not-a-wav").unwrap();

    let err = finalize_segments(None, segs.clone(), &dir).unwrap_err();
    assert!(!err.is_empty());
    for seg in segs {
        assert!(
            seg.mixed_path.exists(),
            "segment must be preserved on merge error"
        );
        assert!(seg.mic_path.unwrap().exists());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn partial_cleanup_failure_does_not_invalidate_recording() {
    let dir = std::env::temp_dir().join("mom_finalize_cleanup_warn_test");
    let _ = fs::remove_dir_all(&dir);
    let segs = make_segments(&dir);

    let (artifacts, warning) = finalize_segments_with(
        None,
        segs,
        &dir,
        |a| verify_artifacts(a).map_err(|e| e.to_string()),
        |p| {
            if p.ends_with("seg_000_mixed.wav") {
                Err("permission denied".to_string())
            } else {
                fs::remove_file(p).map_err(|e| e.to_string())
            }
        },
    )
    .unwrap();

    assert!(artifacts.mixed_path.exists());
    let warn = warning.expect("partial cleanup failure should produce warning");
    assert!(warn.contains("1 temporary segment file(s) could not be removed"));

    let _ = fs::remove_dir_all(&dir);
}
