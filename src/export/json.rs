use crate::transcription::{TRANSCRIPT_SCHEMA_VERSION, TranscriptDocument};

pub fn render_json(doc: &TranscriptDocument) -> Result<String, String> {
    validate_contract(doc)?;
    serde_json::to_string_pretty(doc).map_err(|e| format!("JSON serialization failed: {e}"))
}

/// Validates that `doc` satisfies the versioned `1.0` transcript contract before export.
pub fn validate_contract(doc: &TranscriptDocument) -> Result<(), String> {
    if doc.schema_version != TRANSCRIPT_SCHEMA_VERSION {
        return Err(format!(
            "unsupported schema_version: {}",
            doc.schema_version
        ));
    }
    if doc.recording.id.trim().is_empty() {
        return Err("recording.id must not be empty".to_string());
    }
    if doc.recording.duration_seconds < 0.0 {
        return Err("recording.duration_seconds must be >= 0".to_string());
    }
    for seg in &doc.transcript.segments {
        if seg.id.trim().is_empty() {
            return Err("segment.id must not be empty".to_string());
        }
        if seg.start_seconds < 0.0 || seg.end_seconds < seg.start_seconds {
            return Err(format!(
                "invalid segment timing for {}: [{}, {}]",
                seg.id, seg.start_seconds, seg.end_seconds
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::{
        AudioSource, RecordingMetadata, TranscriptSegment, TranscriptStatus,
    };

    #[test]
    fn renders_valid_versioned_json() {
        let doc = TranscriptDocument::new(
            RecordingMetadata {
                id: "rec-001".into(),
                title: "Standup".into(),
                started_at: "2026-12-23T10:00:00Z".into(),
                duration_seconds: 12.5,
                language: "en".into(),
                audio_sources: vec![AudioSource::Microphone, AudioSource::System],
                transcription_engine: "whisper.cpp".into(),
                model: "base".into(),
            },
            TranscriptStatus::Final,
            vec![TranscriptSegment {
                id: "segment-000001".into(),
                start_seconds: 1.0,
                end_seconds: 4.5,
                text: "We need single sign-on support.".into(),
                language: "en".into(),
                confidence: Some(0.94),
                source: AudioSource::Mixed,
                provisional: false,
                speaker_id: None,
            }],
        );

        let raw = render_json(&doc).expect("valid doc should serialize");
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["schema_version"], "1.0");
        assert_eq!(parsed["transcript"]["status"], "final");
        assert_eq!(parsed["transcript"]["segments"][0]["id"], "segment-000001");
    }
}
