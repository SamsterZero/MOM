use crate::transcription::{TranscriptDocument, TranscriptStatus};

fn format_timestamp(secs: f64) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let rem_secs = (total_ms % 60_000) / 1000;
    let tenths = (total_ms % 1000) / 100;
    format!("{mins:02}:{rem_secs:02}.{tenths}")
}

pub fn render_markdown(doc: &TranscriptDocument) -> String {
    let mut out = String::new();
    let status = match doc.transcript.status {
        TranscriptStatus::Provisional => "Provisional",
        TranscriptStatus::Final => "Final",
    };

    out.push_str(&format!("# {}\n\n", doc.recording.title));
    out.push_str(&format!("- **Recording ID:** `{}`\n", doc.recording.id));
    out.push_str(&format!("- **Started:** {}\n", doc.recording.started_at));
    out.push_str(&format!(
        "- **Duration:** {:.1}s\n",
        doc.recording.duration_seconds
    ));
    out.push_str(&format!("- **Language:** {}\n", doc.recording.language));
    out.push_str(&format!("- **Status:** {status}\n"));
    out.push_str(&format!(
        "- **Engine / Model:** {} (`{}`)\n\n",
        doc.recording.transcription_engine, doc.recording.model
    ));
    out.push_str("## Transcript\n\n");

    for seg in &doc.transcript.segments {
        let start = format_timestamp(seg.start_seconds);
        let end = format_timestamp(seg.end_seconds);
        out.push_str(&format!("- **[{start} – {end}]** {}\n", seg.text.trim()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::{AudioSource, RecordingMetadata, TranscriptSegment};

    #[test]
    fn renders_markdown_with_timestamps() {
        let doc = TranscriptDocument::new(
            RecordingMetadata {
                id: "rec-1".into(),
                title: "Design Sync".into(),
                started_at: "2026-12-23T10:00:00Z".into(),
                duration_seconds: 10.0,
                language: "en".into(),
                audio_sources: vec![AudioSource::Mixed],
                transcription_engine: "whisper.cpp".into(),
                model: "base".into(),
            },
            TranscriptStatus::Final,
            vec![TranscriptSegment {
                id: "seg-1".into(),
                start_seconds: 0.5,
                end_seconds: 3.2,
                text: "Hello team.".into(),
                language: "en".into(),
                confidence: None,
                source: AudioSource::Mixed,
                provisional: false,
                speaker_id: None,
            }],
        );
        let md = render_markdown(&doc);
        assert!(md.contains("# Design Sync"));
        assert!(md.contains("**[00:00.5 – 00:03.2]** Hello team."));
    }
}
