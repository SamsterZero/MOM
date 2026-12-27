# Mom (WhisperBar)

Local-first Linux meeting audio capture and transcription utility built with **Rust**, **GTK4**, **PipeWire**, and **GStreamer**.

## Current Status

- **Phase 0 (Environment & Feasibility):** Complete — see [environment-report.md](docs/development/environment-report.md).
- **Phase 1 (Toolbar & Settings):** Complete — movable GTK4 toolbar, `ThemeManager` (`Adwaita` + Light/Dark/System via XDG Settings portal), KDE Wayland always-on-top toggle, minimize-to-tray (`StatusNotifierItem`), bundled Lucide GResource SVG icons, and TOML settings.
- **Phase 2 (Audio Capture):** Complete — simultaneous microphone + system audio capture (plus mic-only and system-only modes), synchronized `16 kHz` mono `mixed.wav`, gapless pause/resume via segment concatenation, live RMS level meters, and `RecordingService` wired into the toolbar.
- **Phase 3 (Offline Transcription & Exports):** Complete — local `whisper.cpp` (`whisper-cli`) transcription, versioned JSON (`1.0`), Markdown, TXT, and SRT exporters, crash-recovered segment merging, transcription retry, and safe shutdown.
- **Phase 3.2 (Real-Hardware Validation):** Complete — all 8 hardware checks verified on Fedora 45, KDE Wayland, and PipeWire ([phase-3.2-validation.md](docs/development/phase-3.2-validation.md)).
- **Phase 4 (Model Management & Live Transcription):** Complete — configurable `whisper-cli` path, GGML model validation/download/import in Settings, bounded live-transcription worker with overlapping chunk reconciliation, and live transcription progress reporting.
- **Phase 5 (History & Retention):** Complete — SQLite recording library, retention policy enforcement, startup crash reconciliation, transcription/export retry, and searchable History window.
- **Phase 6 (Acceleration & Polish):** Complete — CUDA-to-CPU automatic fallback, multilingual (`en`/`hi`/`mr`) verification, improved device/backend status feedback, and Fedora packaging & E2E testing docs ([fedora.md](docs/packaging/fedora.md)).

## Running

Launch the floating toolbar UI:

```bash
cargo run
```

CLI commands:

```bash
cargo run -- devices
cargo run -- models
cargo run -- transcribe <wav> [--out <dir>] [--model <name>] [--lang <lang>]
cargo run -- test-capture --out ./mom_test_capture --buffers 100
cargo run -- capture --out ./mom_capture --duration 10
```

## Testing & Checks

```bash
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --offline
```

## Documentation & Wiki

- **[Wiki Home](docs/wiki/Home.md)** — Getting Started, Transcription & Models, History & Retention, and Troubleshooting.
- **[Architecture Overview](docs/architecture/overview.md)** — Module breakdown, audio/transcription pipeline, and data flow.
- **[Fedora Packaging & E2E Testing](docs/packaging/fedora.md)** — System dependencies, CPU/CUDA `whisper.cpp` setup, and manual verification checklist.
- **[Coding Agent Specification](docs/specifications/whisperbar-coding-agent-spec.md)** — Full design and quality requirements.
