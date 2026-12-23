pub mod json;
pub mod markdown;
pub mod srt;
pub mod text;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::storage::settings::ExportFormats;
use crate::transcription::TranscriptDocument;

/// Atomically writes `contents` to `target` via a sibling `.tmp` file.
pub fn atomic_write(target: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = target.with_extension("tmp");
    fs::write(&tmp, contents)?;
    fs::rename(&tmp, target)?;
    Ok(())
}

/// Exports all enabled transcript formats into `dir` using `stem` (e.g. `transcript`).
pub fn export_all(
    doc: &TranscriptDocument,
    dir: &Path,
    stem: &str,
    formats: &ExportFormats,
) -> io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();

    if formats.json {
        let p = dir.join(format!("{stem}.json"));
        let body = json::render_json(doc).map_err(io::Error::other)?;
        atomic_write(&p, &body)?;
        written.push(p);
    }
    if formats.markdown {
        let p = dir.join(format!("{stem}.md"));
        atomic_write(&p, &markdown::render_markdown(doc))?;
        written.push(p);
    }
    if formats.txt {
        let p = dir.join(format!("{stem}.txt"));
        atomic_write(&p, &text::render_text(doc))?;
        written.push(p);
    }
    if formats.srt {
        let p = dir.join(format!("{stem}.srt"));
        atomic_write(&p, &srt::render_srt(doc))?;
        written.push(p);
    }

    Ok(written)
}
