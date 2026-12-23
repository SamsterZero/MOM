use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use mom::audio::capture::{CaptureConfig, CaptureVerification, run_capture};
use mom::audio::devices::list_sources;
use mom::core::time::format_iso8601_utc;
use mom::services::finalize::{TranscribeJobConfig, transcribe_and_export};
use mom::storage::settings::{AppSettings, default_config_path};
use mom::transcription::models::discover_models;
use mom::transcription::whisper::WhisperCliEngine;

fn print_usage() {
    eprintln!(
        "Mom — Local Meeting Transcription Agent\n\n\
         Usage:\n  \
           mom [gui]                   Launch the floating toolbar UI (default)\n  \
           mom devices                 List PipeWire/Pulse audio sources\n  \
           mom models                  List local Whisper models\n  \
           mom transcribe <wav> [--out <dir>] [--model <name>] [--lang <lang>]\n  \
           mom test-capture [--out <dir>] [--buffers <count>]\n  \
           mom capture [--out <dir>] [--mic <target>] [--system <target>] [--duration <secs>]"
    );
}

fn print_verification(report: &CaptureVerification) {
    if let Some(mic) = &report.mic {
        println!(
            "  mic.wav:    {} Hz, {} ch, {}-bit, {:.3}s ({} bytes)",
            mic.sample_rate,
            mic.channels,
            mic.bits_per_sample,
            mic.duration_seconds,
            mic.data_bytes
        );
    }
    if let Some(sys) = &report.system {
        println!(
            "  system.wav: {} Hz, {} ch, {}-bit, {:.3}s ({} bytes)",
            sys.sample_rate,
            sys.channels,
            sys.bits_per_sample,
            sys.duration_seconds,
            sys.data_bytes
        );
    }
    println!(
        "  mixed.wav:  {} Hz, {} ch, {}-bit, {:.3}s ({} bytes)",
        report.mixed.sample_rate,
        report.mixed.channels,
        report.mixed.bits_per_sample,
        report.mixed.duration_seconds,
        report.mixed.data_bytes
    );
    println!(
        "  drift:      source_diff={}, mixed_diff={:.4}s",
        report
            .source_drift_seconds
            .map(|d| format!("{d:.4}s"))
            .unwrap_or_else(|| "n/a".to_string()),
        report.mixed_drift_seconds
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args[1] == "gui" {
        let code = mom::ui::run_app();
        return if code == gtk4::glib::ExitCode::SUCCESS {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "devices" => match list_sources() {
            Ok(devices) => {
                if devices.is_empty() {
                    println!("No audio sources found.");
                } else {
                    for d in devices {
                        let kind = if d.is_monitor { "monitor" } else { "input" };
                        println!("[{}] ({}) {}", d.id, kind, d.name);
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        "models" => {
            let settings = AppSettings::load_or_default(&default_config_path()).settings;
            println!("Model directory: {}", settings.model_dir.display());
            for m in discover_models(&settings.model_dir) {
                let status = if m.installed { "installed" } else { "missing" };
                println!("  {:<10} [{}] {}", m.name, status, m.path.display());
            }
            ExitCode::SUCCESS
        }
        "transcribe" => {
            if args.len() < 3 {
                print_usage();
                return ExitCode::FAILURE;
            }
            let wav_path = PathBuf::from(&args[2]);
            let mut settings = AppSettings::load_or_default(&default_config_path()).settings;
            let mut out_dir = wav_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" if i + 1 < args.len() => {
                        out_dir = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--model" if i + 1 < args.len() => {
                        settings.whisper_model = args[i + 1].clone();
                        i += 2;
                    }
                    "--lang" if i + 1 < args.len() => {
                        settings.language = args[i + 1].clone();
                        i += 2;
                    }
                    _ => {
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }
            let cfg = TranscribeJobConfig {
                model_dir: settings.model_dir,
                model_name: settings.whisper_model,
                whisper_cli_path: settings.whisper_cli_path,
                language: settings.language,
                backend: settings.inference_backend,
                export_formats: settings.export_formats,
                mic_enabled: settings.mic_enabled,
                system_audio_enabled: settings.system_audio_enabled,
                live_transcription: settings.live_transcription,
                retention_policy: settings.retention_policy,
            };
            let started_at = format_iso8601_utc(SystemTime::now());
            match transcribe_and_export(
                &WhisperCliEngine,
                &wav_path,
                &out_dir,
                "cli",
                &started_at,
                &cfg,
            ) {
                Ok(files) => {
                    println!("Transcription exported:");
                    for f in files {
                        println!("  {}", f.display());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Transcription failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "test-capture" => {
            let mut out_dir = PathBuf::from("./mom_test_capture");
            let mut buffers: u32 = 100;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" if i + 1 < args.len() => {
                        out_dir = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--buffers" if i + 1 < args.len() => {
                        buffers = args[i + 1].parse().unwrap_or(100);
                        i += 2;
                    }
                    _ => {
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }

            let cfg = CaptureConfig::synthetic_test(out_dir.clone(), buffers);
            match run_capture(&cfg, None) {
                Ok((artifacts, report)) => {
                    println!("Synthetic capture succeeded in {}:", out_dir.display());
                    println!(
                        "  files: {}, {}, {}",
                        artifacts
                            .mic_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "none".to_string()),
                        artifacts
                            .system_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "none".to_string()),
                        artifacts.mixed_path.display()
                    );
                    print_verification(&report);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Capture failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "capture" => {
            let mut out_dir = PathBuf::from("./mom_capture");
            let mut mic_target = None;
            let mut system_target = None;
            let mut duration_secs: Option<u64> = Some(10);
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" if i + 1 < args.len() => {
                        out_dir = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--mic" if i + 1 < args.len() => {
                        mic_target = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--system" if i + 1 < args.len() => {
                        system_target = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--duration" if i + 1 < args.len() => {
                        duration_secs = args[i + 1].parse().ok();
                        i += 2;
                    }
                    _ => {
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }

            let cfg = if system_target.is_some() || mic_target.is_some() {
                CaptureConfig::live_pulse(
                    out_dir.clone(),
                    mic_target,
                    system_target.or_else(mom::audio::devices::default_monitor_source),
                )
            } else {
                CaptureConfig::live_pulse(
                    out_dir.clone(),
                    None,
                    mom::audio::devices::default_monitor_source(),
                )
            };
            match run_capture(&cfg, duration_secs.map(Duration::from_secs)) {
                Ok((_artifacts, report)) => {
                    println!("Live capture succeeded in {}:", out_dir.display());
                    print_verification(&report);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Live capture failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}
