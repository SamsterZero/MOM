# Mom (WhisperBar) Wiki

Welcome to the **Mom (WhisperBar)** documentation wiki. Mom is a local-first Linux meeting audio capture and offline transcription utility built with Rust, GTK4, PipeWire, GStreamer, `whisper.cpp`, and SQLite.

## Pages

- **[Getting Started](Getting-Started.md)** — Installation, first launch, settings overview, and CLI subcommands.
- **[Transcription & Models](Transcription-and-Models.md)** — `whisper-cli` setup, CPU/CUDA backends with automatic CPU fallback, GGML models, and multilingual support (English, Hindi, Marathi).
- **[History & Retention](History-and-Retention.md)** — Recording History window, local timezone display, crash recovery, retry workflows, and retention policies.
- **[Troubleshooting](Troubleshooting.md)** — Diagnosing PipeWire device discovery, `whisper-cli` errors, CUDA fallback, and Wayland UI behavior.

## Reference Docs

- [Architecture Overview](../architecture/overview.md)
- [Fedora Packaging & E2E Testing](../packaging/fedora.md)
- [Coding Agent Specification](../specifications/whisperbar-coding-agent-spec.md)
- [Transcript JSON Schema](../specifications/transcript-schema.json)
