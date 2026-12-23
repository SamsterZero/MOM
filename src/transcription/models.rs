use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const KNOWN_MODELS: &[&str] = &["tiny", "base", "small", "medium", "large-v3"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelValidation {
    Valid,
    Missing,
    InvalidFormat(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: String,
    pub path: PathBuf,
    pub installed: bool,
    pub validation: ModelValidation,
    pub size_bytes: Option<u64>,
    pub download_url: String,
}

pub fn expected_model_filename(model_name: &str) -> String {
    if model_name.ends_with(".bin") {
        model_name.to_string()
    } else {
        format!("ggml-{model_name}.bin")
    }
}

pub fn resolve_model_path(model_dir: &Path, model_name: &str) -> PathBuf {
    let direct = model_dir.join(expected_model_filename(model_name));
    if direct.exists() {
        return direct;
    }
    let en_variant = model_dir.join(format!("ggml-{model_name}.en.bin"));
    if en_variant.exists() {
        return en_variant;
    }
    direct
}

pub fn model_download_url(model_name: &str) -> String {
    let filename = expected_model_filename(model_name);
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{filename}")
}

/// Validates that `path` exists, is non-empty, and starts with a GGML magic header.
pub fn validate_ggml_model(path: &Path) -> ModelValidation {
    let Ok(mut file) = File::open(path) else {
        return ModelValidation::Missing;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return ModelValidation::InvalidFormat("file smaller than 4-byte GGML header".into());
    }
    // GGML files use magic "ggml" or little-endian 0x67676d6c ("lmgg").
    if &magic == b"ggml" || &magic == b"lmgg" {
        ModelValidation::Valid
    } else {
        ModelValidation::InvalidFormat("unrecognized GGML magic header".into())
    }
}

/// Discovers known Whisper models in `model_dir` without making network calls.
pub fn discover_models(model_dir: &Path) -> Vec<ModelInfo> {
    KNOWN_MODELS
        .iter()
        .map(|&name| {
            let path = resolve_model_path(model_dir, name);
            let meta = fs::metadata(&path).ok();
            let validation = if meta.is_some() {
                validate_ggml_model(&path)
            } else {
                ModelValidation::Missing
            };
            ModelInfo {
                name: name.to_string(),
                path,
                installed: validation == ModelValidation::Valid,
                validation,
                size_bytes: meta.map(|m| m.len()),
                download_url: model_download_url(name),
            }
        })
        .collect()
}

/// Imports a local `.bin` model file into `model_dir` after validating its GGML header.
pub fn import_model_file(
    src: &Path,
    model_dir: &Path,
    model_name: &str,
) -> Result<PathBuf, String> {
    match validate_ggml_model(src) {
        ModelValidation::Valid => {}
        ModelValidation::Missing => {
            return Err(format!("source model not found: {}", src.display()));
        }
        ModelValidation::InvalidFormat(reason) => {
            return Err(format!("invalid GGML model ({reason})"));
        }
    }
    fs::create_dir_all(model_dir).map_err(|e| e.to_string())?;
    let dest = model_dir.join(expected_model_filename(model_name));
    let tmp = dest.with_extension("bin.part");
    fs::copy(src, &tmp).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Downloads a Whisper GGML model atomically using `curl` (optional user setup action).
pub fn download_model(model_dir: &Path, model_name: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(model_dir).map_err(|e| e.to_string())?;
    let url = model_download_url(model_name);
    let dest = model_dir.join(expected_model_filename(model_name));
    let tmp = dest.with_extension("bin.part");

    let output = Command::new("curl")
        .args(["-fL", "-o"])
        .arg(&tmp)
        .arg(&url)
        .output()
        .map_err(|e| format!("failed to run curl: {e}"))?;

    if !output.status.success() {
        let _ = fs::remove_file(&tmp);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("model download failed: {}", stderr.trim()));
    }

    if let ModelValidation::InvalidFormat(reason) = validate_ggml_model(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "downloaded file is not a valid GGML model ({reason})"
        ));
    }

    fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_valid_and_invalid_models() {
        let dir = std::env::temp_dir().join("mom_model_discovery_v2_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("ggml-base.bin"), b"lmgg-dummy-ggml").unwrap();
        fs::write(dir.join("ggml-tiny.bin"), b"bad-header").unwrap();

        let models = discover_models(&dir);
        let base = models.iter().find(|m| m.name == "base").unwrap();
        let tiny = models.iter().find(|m| m.name == "tiny").unwrap();
        let small = models.iter().find(|m| m.name == "small").unwrap();

        assert!(base.installed);
        assert_eq!(base.validation, ModelValidation::Valid);
        assert!(!tiny.installed);
        assert!(matches!(tiny.validation, ModelValidation::InvalidFormat(_)));
        assert_eq!(small.validation, ModelValidation::Missing);

        let _ = fs::remove_dir_all(&dir);
    }
}
