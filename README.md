# Mom (WhisperBar)

Local-first Linux meeting audio capture and transcription utility built with **Rust**, **GTK4**, **PipeWire**, and **GStreamer**.

## Current Status

- **Phase 0 (Environment & Feasibility):** Complete — see [environment-report.md](docs/development/environment-report.md).
- **Phase 1 (Toolbar & Settings):** Complete — movable GTK4 toolbar, Light/Dark/System themes, KDE Wayland always-on-top toggle, minimize-to-tray (`StatusNotifierItem`), bundled Lucide GResource SVG icons, and TOML settings.
- **Phase 2 (Audio Capture):** Complete — simultaneous microphone + system audio capture, synchronized `16 kHz` mono `mixed.wav`, gapless pause/resume via segment concatenation, live RMS level meters, and `RecordingService` wired into the toolbar.
- **Phase 3+ (Offline Transcription, Exports, Live Transcription, History):** Planned — see [whisperbar-coding-agent-spec.md](docs/specifications/whisperbar-coding-agent-spec.md).

## Running

Launch the floating toolbar UI:

```bash
cargo run
```

CLI prototype commands:

```bash
cargo run -- devices
cargo run -- test-capture --out ./mom_test_capture --buffers 100
cargo run -- capture --out ./mom_capture --duration 10
```

## Testing & Checks

```bash
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
```
