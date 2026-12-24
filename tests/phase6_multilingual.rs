use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use mom::export::json::render_json;
use mom::export::markdown::render_markdown;
use mom::export::srt::render_srt;
use mom::export::text::render_text;
use mom::services::finalize::{TranscribeJobConfig, transcribe_and_export_detailed};
use mom::storage::settings::{ExportFormats, InferenceBackend, RetentionPolicy};
use mom::transcription::whisper::MockTranscriptionEngine;
use mom::transcription::{
    AudioSource, RecordingMetadata, TranscriptDocument, TranscriptSegment, TranscriptStatus,
};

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

fn sample_segment(language: &str, text: &str) -> TranscriptSegment {
    TranscriptSegment {
        id: "segment-000001".into(),
        start_seconds: 0.0,
        end_seconds: 4.2,
        text: text.into(),
        language: language.into(),
        confidence: None,
        source: AudioSource::Mixed,
        provisional: false,
        speaker_id: None,
    }
}

fn sample_doc(language: &str, text: &str) -> TranscriptDocument {
    TranscriptDocument::new(
        RecordingMetadata {
            id: format!("rec-{language}"),
            title: format!("Meeting ({language})"),
            started_at: "2026-12-24T00:30:00Z".into(),
            duration_seconds: 12.5,
            language: language.into(),
            audio_sources: vec![AudioSource::Microphone, AudioSource::Mixed],
            transcription_engine: "whisper.cpp".into(),
            model: "ggml-base".into(),
        },
        TranscriptStatus::Final,
        vec![sample_segment(language, text)],
    )
}

#[test]
fn exports_english_hindi_and_marathi_utf8_cleanly() {
    let cases = [
        ("en", "Let's review the quarterly roadmap."),
        ("hi", "नमस्ते, आज की बैठक शुरू करते हैं।"),
        ("mr", "नमस्कार, आपण प्रकल्पाचा आढावा घेऊया."),
    ];

    for (lang, text) in cases {
        let doc = sample_doc(lang, text);

        let json_str = render_json(&doc).expect("json export");
        let parsed: serde_json::Value = serde_json::from_str(&json_str).expect("valid json");
        assert_eq!(parsed["schema_version"], "1.0");
        assert_eq!(parsed["recording"]["language"], lang);
        assert_eq!(parsed["transcript"]["segments"][0]["text"], text);

        let md = render_markdown(&doc);
        assert!(md.contains(text), "markdown missing {lang} text");
        assert!(md.contains(lang));

        let txt = render_text(&doc);
        assert!(txt.contains(text), "txt missing {lang} text");

        let srt = render_srt(&doc);
        assert!(srt.contains("00:00:00,000 --> 00:00:04,200"));
        assert!(srt.contains(text), "srt missing {lang} text");
    }
}

#[test]
fn finalize_pipeline_writes_multilingual_exports_with_cuda_or_cpu_config() {
    let cases = [
        ("en", InferenceBackend::Cpu, "English test segment."),
        ("hi", InferenceBackend::Auto, "यह हिंदी परीक्षण वाक्य है।"),
        ("mr", InferenceBackend::Cuda, "हा मराठी चाचणी मजकूर आहे."),
    ];

    for (lang, backend, text) in cases {
        let dir = std::env::temp_dir().join(format!("mom_phase6_multilingual_{lang}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let wav = dir.join("mixed.wav");
        write_wav(&wav, 32_000);

        let engine = MockTranscriptionEngine {
            segments: vec![sample_segment(lang, text)],
            language: lang.into(),
        };

        let cfg = TranscribeJobConfig {
            model_dir: PathBuf::from("models"),
            model_name: "ggml-base".into(),
            whisper_cli_path: None,
            language: lang.into(),
            backend,
            export_formats: ExportFormats {
                json: true,
                markdown: true,
                txt: true,
                srt: true,
            },
            mic_enabled: true,
            system_audio_enabled: false,
            live_transcription: false,
            retention_policy: RetentionPolicy::KeepAll,
        };

        let exports = transcribe_and_export_detailed(
            &engine,
            &wav,
            &dir,
            &format!("rec-{lang}"),
            "2026-12-24T00:30:00Z",
            &cfg,
            &|_| {},
        )
        .expect("transcribe_and_export_detailed");

        assert_eq!(exports.len(), 4);
        for path in &exports {
            assert!(path.exists(), "missing export {path:?}");
            let content = fs::read_to_string(path).unwrap();
            assert!(
                content.contains(text),
                "export {path:?} missing {lang} text"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
