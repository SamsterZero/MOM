use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::core::time::format_iso8601_utc;

static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn default_log_path() -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mom").join("mom.log")
}

pub fn log_to_path(path: &Path, level: &str, message: &str) {
    let ts = format_iso8601_utc(SystemTime::now());
    let line = format!("[{ts}] [{level}] {message}\n");
    if level == "ERROR" || level == "WARN" {
        eprint!("{line}");
    }

    let Ok(_guard) = LOG_LOCK.lock() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn info(message: &str) {
    log_to_path(&default_log_path(), "INFO", message);
}

pub fn warn(message: &str) {
    log_to_path(&default_log_path(), "WARN", message);
}

pub fn error(message: &str) {
    log_to_path(&default_log_path(), "ERROR", message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_timestamped_log_lines() {
        let dir = env::temp_dir().join("mom_logging_unit_test");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("mom.log");

        log_to_path(&path, "ERROR", "model missing at /tmp/ggml.bin");
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains("[ERROR] model missing at /tmp/ggml.bin"));

        let _ = fs::remove_dir_all(&dir);
    }
}
