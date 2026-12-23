use std::path::PathBuf;

/// Source definition for one capture branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureSource {
    /// PipeWire source via GStreamer `pipewiresrc`.
    PipeWire { target_object: Option<String> },
    /// PulseAudio/PipeWire-Pulse source via GStreamer `pulsesrc`.
    Pulse { device: Option<String> },
    /// Deterministic synthetic source for automated testing (`audiotestsrc`).
    Synthetic {
        freq_hz: u32,
        sample_rate: u32,
        channels: u16,
        num_buffers: Option<u32>,
    },
}

#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub output_dir: PathBuf,
    pub mic_source: Option<CaptureSource>,
    pub system_source: Option<CaptureSource>,
    /// Target sample rate for the mixed Whisper-ready track (default: 16000 Hz).
    pub mixed_sample_rate: u32,
    /// Target channels for the mixed Whisper-ready track (default: 1).
    pub mixed_channels: u16,
    /// Bounded buffer size (in buffers) for each GStreamer `queue` element.
    pub queue_max_buffers: u32,
}

impl CaptureConfig {
    pub fn synthetic_test(output_dir: PathBuf, num_buffers: u32) -> Self {
        Self {
            output_dir,
            mic_source: Some(CaptureSource::Synthetic {
                freq_hz: 440,
                sample_rate: 48_000,
                channels: 1,
                num_buffers: Some(num_buffers),
            }),
            system_source: Some(CaptureSource::Synthetic {
                freq_hz: 880,
                sample_rate: 44_100,
                channels: 2,
                num_buffers: Some(num_buffers),
            }),
            mixed_sample_rate: 16_000,
            mixed_channels: 1,
            queue_max_buffers: 200,
        }
    }

    pub fn live_pipewire(
        output_dir: PathBuf,
        mic_target: Option<String>,
        system_target: Option<String>,
    ) -> Self {
        Self {
            output_dir,
            mic_source: Some(CaptureSource::PipeWire {
                target_object: mic_target,
            }),
            system_source: Some(CaptureSource::PipeWire {
                target_object: system_target,
            }),
            mixed_sample_rate: 16_000,
            mixed_channels: 1,
            queue_max_buffers: 200,
        }
    }

    pub fn live_mic_only(output_dir: PathBuf, mic_target: Option<String>) -> Self {
        Self {
            output_dir,
            mic_source: Some(CaptureSource::Pulse { device: mic_target }),
            system_source: None,
            mixed_sample_rate: 16_000,
            mixed_channels: 1,
            queue_max_buffers: 200,
        }
    }

    pub fn live_system_only(output_dir: PathBuf, system_monitor: Option<String>) -> Self {
        Self {
            output_dir,
            mic_source: None,
            system_source: Some(CaptureSource::Pulse {
                device: system_monitor,
            }),
            mixed_sample_rate: 16_000,
            mixed_channels: 1,
            queue_max_buffers: 200,
        }
    }

    pub fn live_pulse(
        output_dir: PathBuf,
        mic_device: Option<String>,
        system_monitor: Option<String>,
    ) -> Self {
        Self {
            output_dir,
            mic_source: Some(CaptureSource::Pulse { device: mic_device }),
            system_source: Some(CaptureSource::Pulse {
                device: system_monitor,
            }),
            mixed_sample_rate: 16_000,
            mixed_channels: 1,
            queue_max_buffers: 200,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureArtifacts {
    pub mic_path: Option<PathBuf>,
    pub system_path: Option<PathBuf>,
    pub mixed_path: PathBuf,
}

fn source_args(src: &CaptureSource) -> Vec<String> {
    match src {
        CaptureSource::PipeWire { target_object } => {
            let mut args = vec!["pipewiresrc".to_string(), "do-timestamp=true".to_string()];
            if let Some(target) = target_object {
                args.push(format!("target-object={target}"));
            }
            args
        }
        CaptureSource::Pulse { device } => {
            let mut args = vec!["pulsesrc".to_string(), "do-timestamp=true".to_string()];
            if let Some(dev) = device {
                args.push(format!("device={dev}"));
            }
            args
        }
        CaptureSource::Synthetic {
            freq_hz,
            sample_rate,
            channels,
            num_buffers,
        } => {
            let is_live = if num_buffers.is_some() {
                "false"
            } else {
                "true"
            };
            let mut args = vec![
                "audiotestsrc".to_string(),
                format!("is-live={is_live}"),
                "wave=sine".to_string(),
                format!("freq={freq_hz}"),
            ];
            if let Some(n) = num_buffers {
                args.push(format!("num-buffers={n}"));
            }
            args.push("!".to_string());
            args.push(format!(
                "audio/x-raw,rate={sample_rate},channels={channels},format=S16LE"
            ));
            args
        }
    }
}

fn append_branch(
    args: &mut Vec<String>,
    source: &CaptureSource,
    tee_name: &str,
    level_name: Option<&str>,
    track_path: &std::path::Path,
    cfg: &CaptureConfig,
) {
    let q = cfg.queue_max_buffers;
    let tee_pad = format!("{tee_name}.");
    let mixed_caps = format!(
        "audio/x-raw,rate={},channels={},format=S16LE",
        cfg.mixed_sample_rate, cfg.mixed_channels
    );

    args.extend(source_args(source));
    args.extend([
        "!".into(),
        "tee".into(),
        format!("name={tee_name}"),
        tee_pad.clone(),
        "!".into(),
        "queue".into(),
        format!("max-size-buffers={q}"),
        "!".into(),
        "audioconvert".into(),
        "!".into(),
        "audiorate".into(),
        "!".into(),
        "wavenc".into(),
        "!".into(),
        "filesink".into(),
        format!("location={}", track_path.display()),
        tee_pad,
        "!".into(),
        "queue".into(),
        format!("max-size-buffers={q}"),
        "!".into(),
        "audioconvert".into(),
        "!".into(),
        "audioresample".into(),
        "!".into(),
        "audiorate".into(),
        "!".into(),
        mixed_caps,
    ]);

    if let Some(lvl) = level_name {
        args.extend([
            "!".into(),
            "level".into(),
            "interval=100000000".into(),
            "post-messages=true".into(),
            format!("name={lvl}"),
        ]);
    }

    args.extend(["!".into(), "mixer.".into()]);
}

/// Builds `gst-launch-1.0` arguments for simultaneous dual-track capture + synchronized mixing.
///
/// Passing `-e` ensures `gst-launch-1.0` sends EOS on SIGINT so all three WAV headers
/// are cleanly finalized.
pub fn build_gst_launch_args(cfg: &CaptureConfig, artifacts: &CaptureArtifacts) -> Vec<String> {
    build_gst_launch_args_with_levels(cfg, artifacts, false)
}

/// Same as `build_gst_launch_args`, optionally enabling `-m` and `level` elements for live RMS meters.
pub fn build_gst_launch_args_with_levels(
    cfg: &CaptureConfig,
    artifacts: &CaptureArtifacts,
    emit_levels: bool,
) -> Vec<String> {
    let mut args = vec!["-e".to_string()];
    if emit_levels {
        args.push("-m".to_string());
    }

    if let (Some(mic_src), Some(mic_path)) = (&cfg.mic_source, &artifacts.mic_path) {
        append_branch(
            &mut args,
            mic_src,
            "mic_tee",
            emit_levels.then_some("mic_lvl"),
            mic_path,
            cfg,
        );
    }
    if let (Some(sys_src), Some(sys_path)) = (&cfg.system_source, &artifacts.system_path) {
        append_branch(
            &mut args,
            sys_src,
            "sys_tee",
            emit_levels.then_some("sys_lvl"),
            sys_path,
            cfg,
        );
    }

    args.extend([
        "audiomixer".into(),
        "name=mixer".into(),
        "latency=200000000".into(),
        "!".into(),
        "audioconvert".into(),
        "!".into(),
        "audioresample".into(),
        "!".into(),
        format!(
            "audio/x-raw,rate={},channels={},format=S16LE",
            cfg.mixed_sample_rate, cfg.mixed_channels
        ),
        "!".into(),
        "wavenc".into(),
        "!".into(),
        "filesink".into(),
        format!("location={}", artifacts.mixed_path.display()),
    ]);

    args
}

/// Parses a `gst-launch-1.0 -m` `level` message line and returns `(source_name, normalized_0_to_1)`.
pub fn parse_level_message(line: &str) -> Option<(&'static str, f64)> {
    let source = if line.contains("\"mic_lvl\"") {
        "mic"
    } else if line.contains("\"sys_lvl\"") {
        "sys"
    } else {
        return None;
    };

    let rms_idx = line.find("rms=(GValueArray)<")?;
    let rest = &line[rms_idx + "rms=(GValueArray)<".len()..];
    let end_idx = rest.find('>')?;
    let first_val = rest[..end_idx].split(',').next()?.trim();
    let db: f64 = first_val.parse().ok()?;
    let normalized = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    Some((source, normalized))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gst_level_rms_message() {
        let line = r#"Got message #38 from element "mic_lvl" (element): level, endtime=(guint64)50000000, rms=(GValueArray)< -15.0 >, peak=(GValueArray)< -1.9 >;"#;
        let (src, lvl) = parse_level_message(line).unwrap();
        assert_eq!(src, "mic");
        assert!((lvl - 0.75).abs() < 1e-6);
    }
}
