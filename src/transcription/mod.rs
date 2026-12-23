pub mod engine;
pub mod models;
pub mod streaming;
pub mod whisper;
pub mod worker;

use serde::{Deserialize, Serialize};

pub const TRANSCRIPT_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioSource {
    Mixed,
    Microphone,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptStatus {
    Provisional,
    Final,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub id: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub text: String,
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    pub source: AudioSource,
    pub provisional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingMetadata {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub duration_seconds: f64,
    pub language: String,
    pub audio_sources: Vec<AudioSource>,
    pub transcription_engine: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptBody {
    pub status: TranscriptStatus,
    pub segments: Vec<TranscriptSegment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptDocument {
    pub schema_version: String,
    pub recording: RecordingMetadata,
    pub transcript: TranscriptBody,
}

impl TranscriptDocument {
    pub fn new(
        recording: RecordingMetadata,
        status: TranscriptStatus,
        segments: Vec<TranscriptSegment>,
    ) -> Self {
        Self {
            schema_version: TRANSCRIPT_SCHEMA_VERSION.to_string(),
            recording,
            transcript: TranscriptBody { status, segments },
        }
    }
}
