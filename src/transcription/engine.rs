use std::fmt;
use std::path::{Path, PathBuf};

use crate::storage::settings::InferenceBackend;
use crate::transcription::TranscriptSegment;

#[derive(Debug, Clone)]
pub struct TranscriptionOptions {
    pub model_path: PathBuf,
    pub model_name: String,
    pub language: String,
    pub backend: InferenceBackend,
    pub whisper_cli_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct TranscriptionOutput {
    pub engine_name: String,
    pub detected_language: String,
    pub segments: Vec<TranscriptSegment>,
}

#[derive(Debug)]
pub enum TranscriptionError {
    EngineUnavailable(String),
    ModelMissing(PathBuf),
    Io(std::io::Error),
    InferenceFailed(String),
}

impl fmt::Display for TranscriptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EngineUnavailable(msg) => write!(f, "transcription engine unavailable: {msg}"),
            Self::ModelMissing(p) => write!(f, "whisper model file not found: {}", p.display()),
            Self::Io(e) => write!(f, "transcription I/O error: {e}"),
            Self::InferenceFailed(msg) => write!(f, "transcription failed: {msg}"),
        }
    }
}

impl std::error::Error for TranscriptionError {}

impl From<std::io::Error> for TranscriptionError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Engine abstraction separating capture/UI from `whisper.cpp` or test doubles.
pub trait TranscriptionEngine: Send + Sync {
    fn name(&self) -> &str;

    fn transcribe_file(
        &self,
        wav_path: &Path,
        options: &TranscriptionOptions,
    ) -> Result<TranscriptionOutput, TranscriptionError>;

    fn transcribe_file_with_progress(
        &self,
        wav_path: &Path,
        options: &TranscriptionOptions,
        _on_progress: &(dyn Fn(u8) + Send + Sync),
    ) -> Result<TranscriptionOutput, TranscriptionError> {
        self.transcribe_file(wav_path, options)
    }
}
