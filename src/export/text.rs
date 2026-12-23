use crate::transcription::TranscriptDocument;

pub fn render_text(doc: &TranscriptDocument) -> String {
    doc.transcript
        .segments
        .iter()
        .map(|s| s.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::{
        AudioSource, RecordingMetadata, TranscriptSegment, TranscriptStatus,
    };

    #[test]
    fn renders_plain_text_lines() {
        let doc = TranscriptDocument::new(
            RecordingMetadata {
                id: "rec-1".into(),
                title: "T".into(),
                started_at: "2026-12-23T10:00:00Z".into(),
                duration_seconds: 5.0,
                language: "en".into(),
                audio_sources: vec![AudioSource::Mixed],
                transcription_engine: "whisper.cpp".into(),
                model: "base".into(),
            },
            TranscriptStatus::Final,
            vec![
                TranscriptSegment {
                    id: "s1".into(),
                    start_seconds: 0.0,
                    end_seconds: 2.0,
                    text: "First line.".into(),
                    language: "en".into(),
                    confidence: None,
                    source: AudioSource::Mixed,
                    provisional: false,
                    speaker_id: None,
                },
                TranscriptSegment {
                    id: "s2".into(),
                    start_seconds: 2.0,
                    end_seconds: 4.0,
                    text: "Second line.".into(),
                    language: "en".into(),
                    confidence: None,
                    source: AudioSource::Mixed,
                    provisional: false,
                    speaker_id: None,
                },
            ],
        );
        assert_eq!(render_text(&doc), "First line.\nSecond line.\n");
    }
}
