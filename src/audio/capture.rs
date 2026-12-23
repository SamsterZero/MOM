use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use crate::audio::pipeline::{
    CaptureArtifacts, CaptureConfig, CaptureSource, build_gst_launch_args,
};
use crate::audio::pipeline::{build_gst_launch_args_with_levels, parse_level_message};
use crate::audio::wav::{WavInfo, inspect_wav};

#[derive(Debug, Clone)]
pub struct CaptureVerification {
    pub mic: Option<WavInfo>,
    pub system: Option<WavInfo>,
    pub mixed: WavInfo,
    /// Absolute duration difference between mic and system tracks in seconds.
    pub source_drift_seconds: Option<f64>,
    /// Absolute duration difference between mixed and primary source track in seconds.
    pub mixed_drift_seconds: f64,
}

#[derive(Debug)]
pub enum CaptureError {
    Io(std::io::Error),
    PipelineFailed(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::PipelineFailed(msg) => write!(f, "capture pipeline failed: {msg}"),
        }
    }
}

impl std::error::Error for CaptureError {}

impl From<std::io::Error> for CaptureError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Runs a capture session, optionally stopping cleanly after `max_duration` via SIGINT.
pub fn run_capture(
    cfg: &CaptureConfig,
    max_duration: Option<Duration>,
) -> Result<(CaptureArtifacts, CaptureVerification), CaptureError> {
    fs::create_dir_all(&cfg.output_dir)?;

    let artifacts = CaptureArtifacts {
        mic_path: cfg
            .mic_source
            .as_ref()
            .map(|_| cfg.output_dir.join("mic.wav")),
        system_path: cfg
            .system_source
            .as_ref()
            .map(|_| cfg.output_dir.join("system.wav")),
        mixed_path: cfg.output_dir.join("mixed.wav"),
    };

    let args = build_gst_launch_args(cfg, &artifacts);
    let mut child: Child = Command::new("gst-launch-1.0")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(limit) = max_duration {
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    let out = child.wait_with_output()?;
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    return Err(CaptureError::PipelineFailed(stderr.trim().to_string()));
                }
                break;
            }
            if start.elapsed() >= limit {
                // Send SIGINT so `gst-launch-1.0 -e` finalizes WAV headers cleanly via EOS.
                let pid = child.id().to_string();
                let _ = Command::new("kill").args(["-INT", &pid]).status();
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    let output = child.wait_with_output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(CaptureError::PipelineFailed(stderr.trim().to_string()));
    }

    let verification = verify_artifacts(&artifacts)?;
    Ok((artifacts, verification))
}

#[derive(Debug, Default, Clone)]
pub struct LiveCaptureMetrics {
    pub mic_level: f64,
    pub system_level: f64,
    pub warning: Option<String>,
    pub unexpected_error: Option<String>,
}

/// Non-blocking handle to an active `gst-launch-1.0` capture segment.
pub struct ActiveCapture {
    artifacts: CaptureArtifacts,
    child: Child,
    metrics: Arc<Mutex<LiveCaptureMetrics>>,
    stdout_thread: Option<JoinHandle<()>>,
}

impl ActiveCapture {
    pub fn start_segment(cfg: &CaptureConfig, prefix: &str) -> Result<Self, CaptureError> {
        fs::create_dir_all(&cfg.output_dir)?;
        let artifacts = CaptureArtifacts {
            mic_path: cfg
                .mic_source
                .as_ref()
                .map(|_| cfg.output_dir.join(format!("{prefix}mic.wav"))),
            system_path: cfg
                .system_source
                .as_ref()
                .map(|_| cfg.output_dir.join(format!("{prefix}system.wav"))),
            mixed_path: cfg.output_dir.join(format!("{prefix}mixed.wav")),
        };

        let args = build_gst_launch_args_with_levels(cfg, &artifacts, true);
        let mut child = Command::new("gst-launch-1.0")
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let metrics = Arc::new(Mutex::new(LiveCaptureMetrics::default()));
        let stdout_thread = child.stdout.take().map(|stdout| {
            let metrics = Arc::clone(&metrics);
            thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some((src, lvl)) = parse_level_message(&line)
                        && let Ok(mut guard) = metrics.lock()
                    {
                        if src == "mic" {
                            guard.mic_level = lvl;
                        } else {
                            guard.system_level = lvl;
                        }
                    } else if line.contains("WARNING")
                        && let Ok(mut guard) = metrics.lock()
                    {
                        guard.warning = Some(line);
                    }
                }
            })
        });

        Ok(Self {
            artifacts,
            child,
            metrics,
            stdout_thread,
        })
    }

    pub fn metrics(&self) -> LiveCaptureMetrics {
        self.metrics.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Checks whether the child process has exited unexpectedly (e.g. device loss).
    pub fn poll_unexpected_exit(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) if !status.success() => {
                let msg = format!("capture pipeline exited unexpectedly ({status})");
                if let Ok(mut guard) = self.metrics.lock() {
                    guard.unexpected_error = Some(msg.clone());
                }
                Some(msg)
            }
            Ok(Some(_)) => Some("capture pipeline ended unexpectedly".to_string()),
            Ok(None) => None,
            Err(e) => Some(format!("failed to poll capture process: {e}")),
        }
    }

    /// Sends SIGINT so `gst-launch-1.0 -e` finalizes WAV headers cleanly and returns artifacts.
    pub fn stop_cleanly(mut self) -> Result<CaptureArtifacts, CaptureError> {
        let pid = self.child.id().to_string();
        let _ = Command::new("kill").args(["-INT", &pid]).status();
        let output = self.child.wait_with_output()?;
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CaptureError::PipelineFailed(stderr.trim().to_string()));
        }
        Ok(self.artifacts)
    }
}

pub fn verify_artifacts(artifacts: &CaptureArtifacts) -> Result<CaptureVerification, CaptureError> {
    let mic = artifacts.mic_path.as_deref().map(inspect_wav).transpose()?;
    let system = artifacts
        .system_path
        .as_deref()
        .map(inspect_wav)
        .transpose()?;
    let mixed = inspect_wav(&artifacts.mixed_path)?;

    let source_drift_seconds = match (&mic, &system) {
        (Some(m), Some(s)) => Some((m.duration_seconds - s.duration_seconds).abs()),
        _ => None,
    };
    let ref_duration = mic
        .as_ref()
        .or(system.as_ref())
        .map(|w| w.duration_seconds)
        .unwrap_or(mixed.duration_seconds);
    let mixed_drift_seconds = (mixed.duration_seconds - ref_duration).abs();

    Ok(CaptureVerification {
        mic,
        system,
        mixed,
        source_drift_seconds,
        mixed_drift_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_dual_capture_produces_three_aligned_wavs() {
        let out_dir = std::env::temp_dir().join("mom_phase2_unit_capture");
        let _ = fs::remove_dir_all(&out_dir);

        let cfg = CaptureConfig::synthetic_test(out_dir.clone(), 50);
        let (artifacts, report) =
            run_capture(&cfg, None).expect("synthetic capture should succeed");

        assert!(artifacts.mic_path.as_ref().is_some_and(|p| p.exists()));
        assert!(
            artifacts
                .system_path
                .as_ref()
                .is_some_and(|p| p.exists())
        );
        assert!(artifacts.mixed_path.exists());

        let mic = report.mic.expect("mic track should exist");
        assert_eq!(mic.sample_rate, 48_000);
        assert_eq!(mic.channels, 1);
        let sys = report.system.expect("system track should exist");
        assert_eq!(sys.sample_rate, 44_100);
        assert_eq!(sys.channels, 2);
        assert_eq!(report.mixed.sample_rate, 16_000);
        assert_eq!(report.mixed.channels, 1);
        assert_eq!(report.mixed.bits_per_sample, 16);
        assert!(report.mixed.duration_seconds > 0.9);

        let _ = fs::remove_dir_all(&out_dir);
    }
}
