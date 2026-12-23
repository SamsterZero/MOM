# WhisperBar --- Local Meeting Transcription Agent

> **Agent 1 in a larger meeting-intelligence pipeline**
>
> WhisperBar captures meeting audio and produces a reliable, timestamped
> transcript. A separate downstream agent will consume that transcript
> and convert it into structured technical requirements. WhisperBar must
> therefore prioritize transcription fidelity, speaker/source
> traceability, timestamps, and machine-readable exports---not summaries
> or requirement generation.

## 1. Product goal

Build a lightweight, local-first Linux utility that records microphone
and system audio simultaneously, transcribes the mixed meeting audio
using a local speech-to-text model, and exports the transcript in human-
and machine-readable formats.

The primary UI is a small floating toolbar, not a full desktop
application.

### Explicitly out of scope

-   Generating technical requirements, user stories, acceptance
    criteria, or implementation plans.
-   Summarizing meetings or extracting action items.
-   Cloud transcription APIs, accounts, telemetry, or mandatory network
    access.
-   Speaker diarization in the initial MVP.
-   A large meeting-management interface.

Those responsibilities belong to later agents or optional future
components.

## 2. Position in the larger system

The intended pipeline is:

``` text
Meeting audio
    |
    v
[Agent 1: WhisperBar]
    |-- microphone audio (original track)
    |-- system audio (original track)
    |-- synchronized mixed audio
    |-- transcript with timestamps and provenance
    v
[Agent 2: Requirements Agent — separate project]
    |-- interprets transcript
    |-- identifies requirements and constraints
    |-- records ambiguities and open questions
    |-- produces structured technical requirements
    v
Human review / engineering workflow
```

WhisperBar must not make assumptions about the downstream requirements
format. It should provide a stable transcript export contract that Agent
2 can consume.

## 3. Core requirements

### 3.1 Recording toolbar

Provide a compact toolbar with:

-   Start recording.
-   Pause and resume.
-   Stop and finalize.
-   Elapsed recording time.
-   Recording and transcription status.
-   Microphone and system-audio activity indicators.
-   Access to settings.
-   User-controlled dragging/movement.
-   Always-on-top behavior where the desktop environment supports it.

The toolbar should remain usable without opening a full application
window.

### 3.2 Audio capture

Capture these sources concurrently:

1.  **Microphone track** --- the user's microphone input.
2.  **System track** --- meeting/application audio from the system
    output.
3.  **Mixed track** --- a synchronized combination used for
    transcription.

Requirements:

-   Save microphone and system tracks separately.
-   Produce a synchronized mixed stream for Whisper.
-   Preserve timestamps and duration information.
-   Handle different source sample rates and channel layouts.
-   Convert/resample the mixed stream to the format expected by the
    transcription engine.
-   Detect device loss and report recoverable errors.
-   Do not let transcription failures stop audio recording.
-   Do not concatenate the two sources; mix them on a shared timeline.
-   Avoid blocking the GTK main thread with capture, encoding, or
    inference work.

Use a bounded buffering strategy and define behavior for buffer
overruns. Log overruns and surface them as recording-quality warnings.

### 3.3 Recording lifecycle

Implement an explicit state machine:

``` text
Idle
  -> Initializing
  -> Recording <-> Paused
  -> Finalizing
  -> Transcribing
  -> Completed

Any active state -> Error (with recovery where possible)
```

Expected behavior:

-   **Start:** initialize selected devices and pipelines; only show
    Recording after capture is actually running.
-   **Pause:** pause capture and the transcription timeline
    consistently.
-   **Resume:** continue without introducing artificial elapsed-time
    gaps.
-   **Stop:** stop and flush capture, close audio files, finish final
    transcription, export files, and update recording metadata.
-   **Failure:** preserve captured audio and allow transcription to be
    retried.
-   **Application shutdown:** finalize safely where possible; never
    silently discard an active recording.

Track wall-clock timestamps and audio-relative timestamps separately.
Paused time must not be represented as recorded audio.

## 4. Transcription engine

Use **whisper.cpp** through its native C API, wrapped behind a small
Rust interface.

Requirements:

-   Run inference locally; no cloud calls.
-   Support CPU inference first.
-   Add CUDA acceleration as an optional backend after CPU transcription
    works.
-   Support automatic language detection and explicit language
    selection.
-   Start with practical multilingual model support, including English,
    Hindi, and Marathi where supported by the selected model.
-   Keep model files outside the application installation directory, in
    a user data/cache location.
-   Do not bundle large model files in the repository or executable.
-   Provide clear model download/import status. Model downloads are
    optional setup operations; the application must work offline once a
    model is available.

Keep the transcription engine behind an interface so it can be replaced
without rewriting capture or UI code.

## 5. Live and final transcription

Support both:

### Live transcription

-   Consume chunks from the mixed audio stream in a background worker.
-   Use overlapping windows to avoid losing words at chunk boundaries.
-   Treat live text as provisional.
-   Reconcile overlapping results and avoid duplicate words/phrases.
-   Update the UI without blocking recording.
-   If the transcription queue falls behind, prioritize preserving audio
    over keeping the live transcript perfectly current.

### Final transcription

-   After recording stops, process the complete mixed recording.
-   The final pass is authoritative and may correct live output.
-   Replace/reconcile provisional text with final segments.
-   Preserve the original audio if final transcription fails.
-   Allow a user to retry final transcription later.

Do not promise word-perfect live streaming. Make the distinction between
provisional live output and finalized transcript clear in the UI and
export metadata.

## 6. Transcript data contract

This is especially important because a separate requirements agent will
consume WhisperBar's output.

Use a canonical internal transcript representation. Each segment should
include, where available:

-   Stable segment ID.
-   Start and end time relative to the recording.
-   Recognized text.
-   Language.
-   Confidence or probability if the engine exposes a meaningful value.
-   Whether the segment is provisional or finalized.
-   Source designation: `mixed`, `microphone`, or `system` when known.
-   Speaker ID only if a future diarization component can provide it
    reliably.

Do not invent speaker identities. Whisper transcription alone does not
provide reliable speaker diarization.

### Required machine-readable export

In addition to Markdown, TXT, and SRT, provide a versioned JSON export
for downstream agents.

Suggested shape:

``` json
{
  "schema_version": "1.0",
  "recording": {
    "id": "stable-recording-id",
    "title": "Meeting title",
    "started_at": "2026-01-01T10:00:00Z",
    "duration_seconds": 3600.0,
    "language": "en",
    "audio_sources": ["microphone", "system"],
    "transcription_engine": "whisper.cpp",
    "model": "model-name"
  },
  "transcript": {
    "status": "final",
    "segments": [
      {
        "id": "segment-000001",
        "start_seconds": 12.4,
        "end_seconds": 16.8,
        "text": "We need the service to support single sign-on.",
        "language": "en",
        "source": "mixed",
        "provisional": false
      }
    ]
  }
}
```

This is an illustrative contract, not a requirement to hardcode these
sample values. Validate exports against a documented schema and
increment `schema_version` when making breaking changes.

### Export formats

-   **JSON:** canonical downstream integration format.
-   **Markdown:** readable transcript with timestamps and optional
    meeting metadata.
-   **TXT:** plain transcript.
-   **SRT:** subtitle/caption format.

Do not put AI-generated summaries or inferred requirements into
transcript exports.

## 7. Storage and retention

Use SQLite for recording metadata and application history. Store audio
as ordinary files; do not store large audio blobs in SQLite.

For each recording, support a configurable retention choice:

-   Keep separate tracks, mixed audio, and transcript.
-   Keep mixed audio and transcript.
-   Keep transcript only.
-   Keep audio only.

Safe default: keep all audio and transcript files.

Rules:

-   Never delete audio before successful final transcription and export.
-   A failed transcription must leave the audio available for retry.
-   Make the selected retention policy visible before or after
    recording.
-   Apply cleanup only after successful completion and make the result
    auditable in recording metadata.
-   Use atomic writes or temporary files followed by rename for
    finalized exports where practical.

## 8. Settings

Provide a separate, simple settings window with:

-   Microphone device selection.
-   System audio capture toggle (enabled by default).
-   Output directory.
-   Filename template.
-   Export format selection: JSON, Markdown, TXT, SRT.
-   Whisper model selection and model location.
-   Language: Auto or explicit language.
-   Inference backend: Auto, CPU, or CUDA where available.
-   Live transcription toggle.
-   Per-recording retention policy.
-   Theme preference.
-   Toolbar position/behavior preferences where supported.

Persist settings in TOML. Validate settings on load and recover
gracefully from invalid or missing configuration.

## 9. Technology choices

Use the following baseline unless a concrete compatibility issue
requires a documented alternative:

  Area                 Technology
  -------------------- -------------------------------------
  Language             Rust, edition 2024
  UI                   GTK4 using gtk4-rs
  Linux audio          PipeWire
  Audio pipelines      GStreamer
  Speech recognition   whisper.cpp C API via thin Rust FFI
  Acceleration         CPU first; optional CUDA
  Settings             TOML
  Recording metadata   SQLite
  Export               JSON, Markdown, TXT, SRT

Keep UI, capture, transcription, export, and persistence separate. Do
not allow GTK widgets or UI state to leak into audio/transcription core
modules.

## 10. Wayland and KDE constraints

The primary target is Fedora KDE on Wayland.

Important constraints:

-   Wayland does not guarantee arbitrary global window positioning or
    unrestricted always-on-top behavior.
-   Do not claim that the toolbar can be positioned or pinned in ways
    the compositor does not support.
-   Implement movement using supported GTK/window-manager behavior.
-   Investigate KDE-specific options only when they are supported and
    maintainable.
-   Test the toolbar early on the actual Wayland session; do not
    postpone this risk until the end.
-   Keep the application usable if always-on-top or precise positioning
    is unavailable.

## 11. Suggested project structure

``` text
whisperbar/
├── Cargo.toml
├── build.rs
├── README.md
├── docs/
│   ├── architecture.md
│   ├── transcript-schema.json
│   └── development-roadmap.md
├── src/
│   ├── main.rs
│   ├── app.rs
│   ├── ui/
│   │   ├── toolbar.rs
│   │   ├── settings.rs
│   │   └── status.rs
│   ├── audio/
│   │   ├── capture.rs
│   │   ├── devices.rs
│   │   ├── pipeline.rs
│   │   └── mixer.rs
│   ├── transcription/
│   │   ├── engine.rs
│   │   ├── whisper.rs
│   │   ├── worker.rs
│   │   ├── streaming.rs
│   │   └── language.rs
│   ├── export/
│   │   ├── json.rs
│   │   ├── markdown.rs
│   │   ├── text.rs
│   │   └── srt.rs
│   └── storage/
│       ├── database.rs
│       ├── settings.rs
│       └── recordings.rs
└── tests/
```

This is a suggested separation, not a mandate to create empty modules in
advance. Add modules when their responsibilities are implemented.

## 12. Development phases

Work in small, testable phases. Do not attempt the entire application in
one pass.

### Phase 0 --- Environment and feasibility checks

-   Inspect installed GTK4, GStreamer, PipeWire, compiler, and CUDA
    versions.
-   Confirm required GStreamer plugins and PipeWire capture permissions.
-   Verify whisper.cpp can be built and invoked on the target system.
-   Test CUDA compatibility separately; do not make CUDA a blocker for
    CPU MVP.
-   Document exact build and runtime dependencies.

**Deliverable:** a short environment report and a minimal proof that the
required native components can be built and run.

### Phase 1 --- Minimal toolbar and settings

-   Create the GTK application and compact movable toolbar.
-   Implement start/pause/resume/stop UI states with a mock recording
    service.
-   Add TOML settings and settings window.
-   Validate behavior on Fedora KDE Wayland early.

**Deliverable:** working UI shell; no real audio capture required yet.

### Phase 2 --- Audio capture prototype (highest priority)

Before polishing the UI, prove that simultaneous audio capture works.

-   Capture microphone and system audio independently.
-   Save both tracks separately.
-   Produce a synchronized mixed track.
-   Implement pause/resume/stop and clean finalization.
-   Test different sample rates and device interruption.
-   Measure synchronization drift and document acceptable tolerance.

**Deliverable:** a repeatable recording test that produces three
playable files with aligned timelines.

### Phase 3 --- Offline transcription and exports

-   Integrate whisper.cpp through a thin FFI boundary.
-   Implement CPU transcription.
-   Add model discovery/download/import.
-   Produce finalized transcript segments.
-   Export JSON, Markdown, TXT, and SRT.
-   Validate JSON against the versioned schema.

**Deliverable:** record audio, stop, transcribe locally, and produce all
configured exports.

### Phase 4 --- Live transcription

-   Add chunk queue and background worker.
-   Implement overlapping chunk inference.
-   Reconcile/deduplicate provisional segments.
-   Keep recording independent of transcription worker health.
-   Run final full-recording transcription after stop.

**Deliverable:** live provisional transcript followed by authoritative
final transcript.

### Phase 5 --- History, recovery, and retention

-   Add SQLite recording history.
-   Store metadata, file locations, settings snapshot, and processing
    status.
-   Add retry for failed transcription/export.
-   Implement retention policy safely.
-   Handle interrupted application shutdown and incomplete recordings.

**Deliverable:** resilient local recording library.

### Phase 6 --- Acceleration and polish

-   Add optional CUDA backend and fallback to CPU.
-   Test English, Hindi, and Marathi with representative recordings.
-   Improve device/status feedback and error handling.
-   Add packaging and installation documentation for Fedora.
-   Add automated tests and end-to-end test instructions.

**Deliverable:** installable, documented MVP.

## 13. Quality and reliability requirements

-   Audio capture must not depend on transcription success.
-   Audio capture and inference must never block the GTK main loop.
-   Use bounded queues and explicit backpressure behavior.
-   Preserve original source tracks.
-   Track and report dropped buffers or capture interruptions.
-   Use structured errors; do not silently swallow failures.
-   Avoid panics for normal device/model/file errors.
-   Keep secrets out of logs (the app should not need credentials).
-   No telemetry or background network calls.
-   Core recording and transcription must work offline.
-   Include unit tests for state transitions, timestamp handling,
    transcript serialization, chunk reconciliation, and retention
    decisions.
-   Include integration tests for capture/mixing and a documented manual
    test for real PipeWire devices.

## 14. MVP acceptance criteria

The MVP is acceptable when all of the following are demonstrated:

1.  The compact toolbar launches and is movable within
    desktop-environment constraints.
2.  Microphone and system audio can be captured simultaneously.
3.  Original microphone and system tracks are saved separately.
4.  A synchronized mixed track is produced for transcription.
5.  Pause and resume work without corrupting the timeline.
6.  A local Whisper model can transcribe a completed recording.
7.  Live transcription can run without interrupting audio capture.
8.  A final transcription pass runs after stop.
9.  JSON, Markdown, TXT, and SRT exports are generated correctly.
10. Automatic and explicit language selection work.
11. The user can choose a retention policy.
12. A failed transcription never destroys the source audio.
13. Recording and transcription work without internet access once
    dependencies and a model are installed.

## 15. Instructions to the coding agent

1.  **Inspect before implementing.** Check the target OS, installed
    native libraries, available devices, and repository state.
2.  Produce a short implementation plan before making broad changes.
3.  Implement one phase at a time. Do not scaffold the entire
    architecture with placeholder code.
4.  Prioritize the audio-capture proof of concept over visual polish.
5.  Keep dependencies and native build requirements documented.
6.  Do not silently substitute cloud APIs or Python services.
7.  Do not claim a feature is complete until it has been built and
    tested.
8.  Run formatting, compiler checks, unit tests, and relevant
    integration tests after each phase.
9.  Explain non-obvious Rust, FFI, GStreamer, and PipeWire code in
    comments or concise implementation notes.
10. Keep the transcript JSON schema versioned and stable for downstream
    Agent 2.
11. Do not implement Agent 2 inside WhisperBar. This project ends at a
    reliable transcript handoff.
12. At the end of each phase, report: files changed, dependencies added,
    commands run, test results, known limitations, and the next
    recommended phase.

**First task:** complete Phase 0, then build the smallest Phase 2
audio-capture prototype that records microphone and system audio into
separate files and produces a synchronized mixed file. Validate this
before investing in live transcription or UI polish.
