# Architecture Overview

**Mom (WhisperBar)** is a local-first Linux meeting audio capture and offline transcription application written in Rust with GTK4, PipeWire/PulseAudio, GStreamer, `whisper.cpp`, and SQLite.

## Module Layout (`src/`)

- **`core/`**:
  - `lifecycle.rs`: Recording state machine (`Idle`, `Initializing`, `Recording`, `Paused`, `Finalizing`, `Transcribing`, `Completed`, `Error`) with separate wall-clock and audio-relative timelines.
  - `time.rs`: UTC ISO-8601 timestamp formatting (`format_iso8601_utc`) and filename template rendering (`format_filename_template`).
  - `logging.rs`: Timestamped application logging.
- **`audio/`**:
  - `devices.rs`: PipeWire/PulseAudio source discovery via `pactl list short sources` (`list_sources`), distinguishing microphones from monitor sources.
  - `pipeline.rs`: GStreamer pipeline construction for microphone, system monitor, and mixed `16 kHz` mono PCM WAV capture.
  - `capture.rs`: Managed capture session lifecycle (`CaptureSession`), live RMS level parsing, and segment handling.
  - `wav.rs`: WAV header inspection (`inspect_wav`) and gapless segment concatenation (`concatenate_wavs`).
- **`transcription/`**:
  - `mod.rs`: Versioned `TranscriptDocument` (`schema_version = "1.0"`), `RecordingMetadata`, `TranscriptSegment`, and `AudioSource` types.
  - `engine.rs`: `TranscriptionEngine` trait, `TranscriptionOptions` (`InferenceBackend`: `Auto`, `Cpu`, `Cuda`), and `TranscriptionOutput`.
  - `whisper.rs`: `WhisperCliEngine` invoking `whisper-cli` with `-pp` progress parsing, `-oj` JSON output parsing, and automatic CPU (`-ng`) fallback when `Auto`/`Cuda` GPU inference fails (`should_fallback_to_cpu`). Also provides `MockTranscriptionEngine` for offline tests.
  - `models.rs`: GGML model discovery, validation, and resolution (`discover_models`, `resolve_model_path`).
  - `streaming.rs`: Overlapping chunk reconciliation and boundary word deduplication for live transcription.
  - `worker.rs`: Bounded background live-transcription worker so inference never blocks audio capture or the GTK main loop.
- **`export/`**:
  - `json.rs`, `markdown.rs`, `text.rs`, `srt.rs`, and `mod.rs` (`export_all`): Renders transcripts to versioned JSON, Markdown, plain text, and SRT subtitles with full UTF-8 support (tested with English, Hindi, and Marathi).
- **`storage/`**:
  - `database.rs`: SQLite `RecordingStore` (`rusqlite` bundled) persisting recording metadata, UTC `started_at`, duration, status, export paths, retention state, and settings snapshot.
  - `retention.rs`: Safe retention policy enforcement (`KeepAll`, `KeepMixedAndTranscript`, `KeepTranscriptOnly`, `KeepAudioOnly`) guarded to run only after successful `Completed` status.
  - `settings/`: TOML settings persistence (`AppSettings`) with automatic recovery for invalid or corrupt configs.
- **`services/`**:
  - `recording_service.rs`: Coordinates capture, pause/resume segments, finalization, transcription, exports, retention, and SQLite history.
  - `finalize.rs`: Segment merging, verification, and `transcribe_and_export_detailed` / `retry_export_from_transcript`.
  - `history.rs`: History record construction, startup recovery reconciliation, and file/DB deletion.
  - `jobs.rs`: Background job handle management and clean shutdown joining.
- **`ui/`**:
  - `toolbar.rs`: Floating compact GTK4 toolbar with transport controls, live timer, dual audio meters, transcription wave indicator, status readout, and History/Settings buttons.
  - `history.rs`: Searchable, filterable Recording History window with local-timezone `dd MMM YYYY` date headers, 12-hour (`hh:mm AM/PM`) left time column, total duration column, transcription/export retry, and delete actions.
  - `settings/`: Settings dialog for audio devices, output directory, filename template, export formats, `whisper-cli` path, model management, language, `Inference backend`, live transcription, retention policy, and theme.
  - `theme/` & `tray.rs`: Adwaita light/dark/system theme management via XDG Settings portal and `StatusNotifierItem` tray integration.

## Data Flow

1. **Record**: `RecordingService` starts `CaptureSession`, writing `seg_NNN_mic.wav`, `seg_NNN_system.wav`, and `seg_NNN_mixed.wav` per active segment (pause/resume creates clean segments without timeline gaps).
2. **Finalize**: On stop, segments are concatenated into `mic.wav`, `system.wav`, and `mixed.wav`.
3. **Transcribe & Export**: `WhisperCliEngine` transcribes `mixed.wav` (with automatic CPU fallback if CUDA/GPU fails), then `export_all` writes enabled formats (`transcript.json`, `.md`, `.txt`, `.srt`).
4. **Persist & Retain**: SQLite `RecordingStore` records the session in UTC (`started_at`), and `retention.rs` applies the configured cleanup policy only after `Completed`.
