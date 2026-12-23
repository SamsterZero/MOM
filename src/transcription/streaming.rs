use crate::transcription::TranscriptSegment;

/// Reconciles newly transcribed overlapping chunk segments into the existing
/// provisional transcript without duplicating boundary words/phrases.
pub fn reconcile_provisional_segments(
    existing: &mut Vec<TranscriptSegment>,
    incoming: Vec<TranscriptSegment>,
    chunk_offset_secs: f64,
) {
    for mut seg in incoming {
        let trimmed = seg.text.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        seg.start_seconds += chunk_offset_secs;
        seg.end_seconds += chunk_offset_secs;
        seg.provisional = true;
        seg.text = trimmed;

        // Drop existing provisional segments that fall inside the new segment's overlap window.
        let overlap_cutoff = (seg.start_seconds - 0.35).max(0.0);
        if let Some(last) = existing.last()
            && last.end_seconds >= overlap_cutoff
        {
            let deduped = trim_overlapping_prefix(&last.text, &seg.text);
            if deduped.is_empty() {
                continue;
            }
            seg.text = deduped;
        }

        seg.id = format!("prov-{:06}", existing.len() + 1);
        existing.push(seg);
    }
}

/// Removes leading words in `next` that repeat trailing words of `prev` (case-insensitive).
fn trim_overlapping_prefix(prev: &str, next: &str) -> String {
    let prev_words: Vec<&str> = prev.split_whitespace().collect();
    let next_words: Vec<&str> = next.split_whitespace().collect();
    if prev_words.is_empty() || next_words.is_empty() {
        return next.to_string();
    }

    let max_overlap = prev_words.len().min(next_words.len()).min(8);
    let mut best_k = 0;

    for k in (1..=max_overlap).rev() {
        let prev_tail = &prev_words[prev_words.len() - k..];
        let next_head = &next_words[..k];
        let matches = prev_tail
            .iter()
            .zip(next_head.iter())
            .all(|(a, b)| normalize_word(a) == normalize_word(b));
        if matches {
            best_k = k;
            break;
        }
    }

    next_words[best_k..].join(" ")
}

fn normalize_word(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::AudioSource;

    fn make_seg(start: f64, end: f64, text: &str) -> TranscriptSegment {
        TranscriptSegment {
            id: String::new(),
            start_seconds: start,
            end_seconds: end,
            text: text.into(),
            language: "en".into(),
            confidence: None,
            source: AudioSource::Mixed,
            provisional: true,
            speaker_id: None,
        }
    }

    #[test]
    fn deduplicates_overlapping_boundary_words() {
        let mut existing = vec![make_seg(0.0, 5.0, "We need the service to support")];
        let next_chunk = vec![make_seg(0.0, 3.0, "service to support single sign-on.")];

        reconcile_provisional_segments(&mut existing, next_chunk, 4.0);
        assert_eq!(existing.len(), 2);
        assert_eq!(existing[0].text, "We need the service to support");
        assert_eq!(existing[1].text, "single sign-on.");
        assert!((existing[1].start_seconds - 4.0).abs() < 1e-6);
        assert!(existing[1].provisional);
    }

    #[test]
    fn drops_fully_redundant_overlap_segment() {
        let mut existing = vec![make_seg(0.0, 5.0, "Hello world")];
        let next_chunk = vec![make_seg(0.0, 1.5, "hello world")];

        reconcile_provisional_segments(&mut existing, next_chunk, 4.0);
        assert_eq!(existing.len(), 1);
    }
}
