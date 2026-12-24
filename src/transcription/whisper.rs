use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static ATTEMPT_COUNTER: AtomicU64 = AtomicU64::new(0);

use serde::Deserialize;

use crate::storage::settings::InferenceBackend;
use crate::transcription::engine::{
    TranscriptionEngine, TranscriptionError, TranscriptionOptions, TranscriptionOutput,
};
use crate::transcription::models::{ModelValidation, validate_ggml_model};
use crate::transcription::{AudioSource, TranscriptSegment};

/// `whisper.cpp` adapter using the local `whisper-cli` (or `whisper-cpp`) binary.
#[derive(Debug, Default, Clone)]
pub struct WhisperCliEngine;

impl WhisperCliEngine {
    pub fn find_binary(override_path: Option<&Path>) -> Option<PathBuf> {
        if let Some(p) = override_path
            && !p.as_os_str().is_empty()
        {
            return p.exists().then(|| p.to_path_buf());
        }
        ["whisper-cli", "whisper-cpp", "whisper"]
            .into_iter()
            .find_map(|bin| {
                Command::new("which")
                    .arg(bin)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            })
    }
}

#[derive(Debug, Deserialize)]
struct WhisperJsonOutput {
    #[serde(default)]
    result: WhisperJsonResult,
    #[serde(default)]
    transcription: Vec<WhisperJsonSegment>,
}

#[derive(Debug, Default, Deserialize)]
struct WhisperJsonResult {
    #[serde(default)]
    language: String,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonSegment {
    offsets: WhisperJsonOffsets,
    text: String,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonOffsets {
    from: u64,
    to: u64,
}

pub fn parse_whisper_json(
    raw: &str,
    fallback_lang: &str,
) -> Result<(String, Vec<TranscriptSegment>), TranscriptionError> {
    let parsed: WhisperJsonOutput = serde_json::from_str(raw)
        .map_err(|e| TranscriptionError::InferenceFailed(format!("invalid whisper JSON: {e}")))?;

    let lang = if parsed.result.language.trim().is_empty() {
        fallback_lang.to_string()
    } else {
        parsed.result.language
    };

    let segments = parsed
        .transcription
        .into_iter()
        .enumerate()
        .filter_map(|(idx, seg)| {
            let text = seg.text.trim().to_string();
            if text.is_empty() {
                return None;
            }
            Some(TranscriptSegment {
                id: format!("segment-{:06}", idx + 1),
                start_seconds: (seg.offsets.from as f64) / 1000.0,
                end_seconds: (seg.offsets.to as f64) / 1000.0,
                text,
                language: lang.clone(),
                confidence: None,
                source: AudioSource::Mixed,
                provisional: false,
                speaker_id: None,
            })
        })
        .collect();

    Ok((lang, segments))
}

pub fn parse_progress_line(line: &str) -> Option<u8> {
    let idx = line.find("progress =")?;
    let rest = line[idx + "progress =".len()..].trim();
    let pct_str = rest.split('%').next()?.trim();
    pct_str.parse::<u8>().ok().map(|p| p.min(100))
}

impl TranscriptionEngine for WhisperCliEngine {
    fn name(&self) -> &str {
        "whisper.cpp"
    }

    fn transcribe_file(
        &self,
        wav_path: &Path,
        options: &TranscriptionOptions,
    ) -> Result<TranscriptionOutput, TranscriptionError> {
        self.transcribe_file_with_progress(wav_path, options, &|_| {})
    }

    fn transcribe_file_with_progress(
        &self,
        wav_path: &Path,
        options: &TranscriptionOptions,
        on_progress: &(dyn Fn(u8) + Send + Sync),
    ) -> Result<TranscriptionOutput, TranscriptionError> {
        match validate_ggml_model(&options.model_path) {
            ModelValidation::Valid => {}
            ModelValidation::Missing => {
                return Err(TranscriptionError::ModelMissing(options.model_path.clone()));
            }
            ModelValidation::InvalidFormat(reason) => {
                return Err(TranscriptionError::InferenceFailed(format!(
                    "invalid model {}: {reason}",
                    options.model_path.display()
                )));
            }
        }
        let bin = Self::find_binary(options.whisper_cli_path.as_deref()).ok_or_else(|| {
            TranscriptionError::EngineUnavailable(
                "whisper-cli not found (configure path in Settings or install whisper.cpp)"
                    .to_string(),
            )
        })?;

        let use_cpu_first = matches!(options.backend, InferenceBackend::Cpu);

        match run_whisper_attempt(&bin, wav_path, options, use_cpu_first, on_progress) {
            Ok((detected_language, segments)) => Ok(TranscriptionOutput {
                engine_name: if use_cpu_first {
                    "whisper.cpp (cpu)".to_string()
                } else {
                    self.name().to_string()
                },
                detected_language,
                segments,
            }),
            Err(err) if should_fallback_to_cpu(options.backend, &err) => {
                crate::core::logging::warn(
                    "whisper.cpp GPU/CUDA inference failed; falling back to CPU (-ng)",
                );
                let (detected_language, segments) =
                    run_whisper_attempt(&bin, wav_path, options, true, on_progress)?;
                Ok(TranscriptionOutput {
                    engine_name: "whisper.cpp (cpu-fallback)".to_string(),
                    detected_language,
                    segments,
                })
            }
            Err(err) => Err(err),
        }
    }
}

pub fn should_fallback_to_cpu(backend: InferenceBackend, err: &TranscriptionError) -> bool {
    matches!(backend, InferenceBackend::Auto | InferenceBackend::Cuda)
        && matches!(err, TranscriptionError::InferenceFailed(_))
}

fn run_whisper_attempt(
    bin: &Path,
    wav_path: &Path,
    options: &TranscriptionOptions,
    use_cpu: bool,
    on_progress: &(dyn Fn(u8) + Send + Sync),
) -> Result<(String, Vec<TranscriptSegment>), TranscriptionError> {
    let (out_prefix, json_path) = unique_whisper_output_paths(wav_path);
    let mut cmd = Command::new(bin);
    cmd.args([
        "-m",
        &options.model_path.to_string_lossy(),
        "-f",
        &wav_path.to_string_lossy(),
        "-l",
        &options.language,
        "-pp",
        "-oj",
        "-of",
        &out_prefix.to_string_lossy(),
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    if use_cpu {
        cmd.arg("-ng");
    }

    let mut child = cmd.spawn()?;
    let mut stderr_lines = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(pct) = parse_progress_line(&line) {
                on_progress(pct);
            }
            stderr_lines.push(line);
        }
    }

    let status = child.wait()?;
    if !status.success() {
        let _ = fs::remove_file(&json_path);
        return Err(TranscriptionError::InferenceFailed(
            stderr_lines.join("\n").trim().to_string(),
        ));
    }

    let raw = fs::read_to_string(&json_path)?;
    let _ = fs::remove_file(&json_path);
    parse_whisper_json(&raw, &options.language)
}

/// Deterministic mock engine for automated tests without a local Whisper model.
#[derive(Debug, Clone)]
pub struct MockTranscriptionEngine {
    pub segments: Vec<TranscriptSegment>,
    pub language: String,
}

impl TranscriptionEngine for MockTranscriptionEngine {
    fn name(&self) -> &str {
        "whisper.cpp-mock"
    }

    fn transcribe_file(
        &self,
        _wav_path: &Path,
        _options: &TranscriptionOptions,
    ) -> Result<TranscriptionOutput, TranscriptionError> {
        Ok(TranscriptionOutput {
            engine_name: self.name().to_string(),
            detected_language: self.language.clone(),
            segments: self.segments.clone(),
        })
    }
}

fn whisper_output_paths(wav_path: &Path) -> (PathBuf, PathBuf) {
    let prefix = wav_path.with_extension("whisper_out");
    let json_path = PathBuf::from(format!("{}.json", prefix.to_string_lossy()));
    (prefix, json_path)
}

fn unique_whisper_output_paths(wav_path: &Path) -> (PathBuf, PathBuf) {
    let seq = ATTEMPT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let (base_prefix, _) = whisper_output_paths(wav_path);
    let prefix = PathBuf::from(format!("{}.{pid}.{seq}", base_prefix.to_string_lossy()));
    let json_path = PathBuf::from(format!("{}.json", prefix.to_string_lossy()));
    (prefix, json_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whisper_cpp_json_output() {
        let sample = r#"{
            "result": { "language": "en" },
            "transcription": [
                { "offsets": { "from": 500, "to": 3200 }, "text": " Hello world. " },
                { "offsets": { "from": 3200, "to": 4000 }, "text": "   " }
            ]
        }"#;
        let (lang, segs) = parse_whisper_json(sample, "auto").unwrap();
        assert_eq!(lang, "en");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].id, "segment-000001");
        assert!((segs[0].start_seconds - 0.5).abs() < 1e-6);
        assert!((segs[0].end_seconds - 3.2).abs() < 1e-6);
        assert_eq!(segs[0].text, "Hello world.");
        assert!(!segs[0].provisional);
    }

    #[test]
    fn builds_matching_whisper_output_paths() {
        let (prefix, json) = whisper_output_paths(Path::new("./mom_capture/mixed.wav"));
        assert_eq!(prefix, PathBuf::from("./mom_capture/mixed.whisper_out"));
        assert_eq!(json, PathBuf::from("./mom_capture/mixed.whisper_out.json"));
    }

    #[test]
    fn parses_whisper_progress_line() {
        let line = "whisper_print_progress_callback: progress =  45%";
        assert_eq!(parse_progress_line(line), Some(45));
    }

    #[test]
    fn parses_hindi_and_marathi_whisper_json_output() {
        let hindi = r#"{
            "result": { "language": "hi" },
            "transcription": [
                { "offsets": { "from": 0, "to": 2400 }, "text": " नमस्ते, आज की बैठक शुरू करते हैं। " }
            ]
        }"#;
        let (hi_lang, hi_segs) = parse_whisper_json(hindi, "auto").unwrap();
        assert_eq!(hi_lang, "hi");
        assert_eq!(hi_segs[0].text, "नमस्ते, आज की बैठक शुरू करते हैं।");

        let marathi = r#"{
            "result": { "language": "mr" },
            "transcription": [
                { "offsets": { "from": 100, "to": 2800 }, "text": " नमस्कार, आपण प्रकल्पाचा आढावा घेऊया. " }
            ]
        }"#;
        let (mr_lang, mr_segs) = parse_whisper_json(marathi, "mr").unwrap();
        assert_eq!(mr_lang, "mr");
        assert_eq!(mr_segs[0].text, "नमस्कार, आपण प्रकल्पाचा आढावा घेऊया.");
    }

    #[test]
    fn determines_cpu_fallback_by_backend_and_error() {
        let inf_err = TranscriptionError::InferenceFailed("CUDA error".into());
        let io_err = TranscriptionError::EngineUnavailable("missing".into());
        assert!(should_fallback_to_cpu(InferenceBackend::Auto, &inf_err));
        assert!(should_fallback_to_cpu(InferenceBackend::Cuda, &inf_err));
        assert!(!should_fallback_to_cpu(InferenceBackend::Cpu, &inf_err));
        assert!(!should_fallback_to_cpu(InferenceBackend::Auto, &io_err));
    }
}
