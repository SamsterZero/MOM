use std::fs;
use std::path::{Path, PathBuf};

use crate::audio::capture::CaptureArtifacts;
use crate::services::finalize::finalize_segments;

/// Scans `output_root` for recording directories that contain unmerged `seg_*` files
/// without a finalized `mixed.wav`, and merges them safely into playable WAV files.
pub fn recover_orphaned_sessions(output_root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(output_root) else {
        return Vec::new();
    };

    let mut recovered = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || dir.join("mixed.wav").exists() {
            continue;
        }
        let segments = collect_segments(&dir);
        if segments.is_empty() {
            continue;
        }
        if finalize_segments(None, segments, &dir).is_ok() {
            recovered.push(dir);
        }
    }
    recovered
}

pub fn collect_segments(dir: &Path) -> Vec<CaptureArtifacts> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut prefixes: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix("mixed.wav")
                .filter(|p| p.starts_with("seg_"))
                .map(|p| p.to_string())
        })
        .collect();
    prefixes.sort();

    prefixes
        .into_iter()
        .filter_map(|prefix| {
            let mixed_path = dir.join(format!("{prefix}mixed.wav"));
            if !mixed_path.exists() {
                return None;
            }
            let mic = dir.join(format!("{prefix}mic.wav"));
            let sys = dir.join(format!("{prefix}system.wav"));
            Some(CaptureArtifacts {
                mic_path: mic.exists().then_some(mic),
                system_path: sys.exists().then_some(sys),
                mixed_path,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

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

    #[test]
    fn recovers_orphaned_segment_directory() {
        let root = std::env::temp_dir().join("mom_recovery_unit_test");
        let _ = fs::remove_dir_all(&root);
        let sess = root.join("2026-12-23_crashed");
        fs::create_dir_all(&sess).unwrap();

        write_test_wav(&sess.join("seg_000_mic.wav"));
        write_test_wav(&sess.join("seg_000_mixed.wav"));
        write_test_wav(&sess.join("seg_001_mic.wav"));
        write_test_wav(&sess.join("seg_001_mixed.wav"));

        let recovered = recover_orphaned_sessions(&root);
        assert_eq!(recovered, vec![sess.clone()]);
        assert!(sess.join("mic.wav").exists());
        assert!(sess.join("mixed.wav").exists());
        assert!(!sess.join("seg_000_mic.wav").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
