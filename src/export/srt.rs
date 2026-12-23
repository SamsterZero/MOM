use crate::transcription::TranscriptDocument;

fn format_srt_time(secs: f64) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let mins = (total_ms % 3_600_000) / 60_000;
    let s = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{hours:02}:{mins:02}:{s:02},{ms:03}")
}

pub fn render_srt(doc: &TranscriptDocument) -> String {
    let mut out = String::new();
    for (idx, seg) in doc.transcript.segments.iter().enumerate() {
        let start = format_srt_time(seg.start_seconds);
        let end = format_srt_time(seg.end_seconds);
        out.push_str(&format!(
            "{}\n{start} --> {end}\n{}\n\n",
            idx + 1,
            seg.text.trim()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::{
        AudioSource, RecordingMetadata, TranscriptSegment, TranscriptStatus,
    };

    #[test]
    fn renders_srt_subtitles() {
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
            vec![TranscriptSegment {
                id: "s1".into(),
                start_seconds: 1.25,
                end_seconds: 3.5,
                text: "Subtitle line.".into(),
                language: "en".into(),
                confidence: None,
                source: AudioSource::Mixed,
                provisional: false,
                speaker_id: None,
            }],
        );
        assert_eq!(
            render_srt(&doc),
            "1\n00:00:01,250 --> 00:00:03,500\nSubtitle line.\n\n"
        );
    }
}
