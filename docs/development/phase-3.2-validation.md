# Phase 3.2 — Real-Hardware Validation Checklist

- **Validation environment:** Fedora 45, KDE Wayland, PipeWire
- **Validation date:** 2026-12-23

Run these 8 checks on your **Fedora 45 KDE Wayland + PipeWire** session. (Automated tests in the sandbox do not cover real PipeWire device routing, hardware unplugs, or Wayland compositor behavior.)

## Prerequisites

- Verify PipeWire sources are visible: `cargo run -- devices`
- For transcription checks (6–7), ensure `whisper-cli` is on `PATH` and a model (e.g., `ggml-base.bin`) is in `~/.local/share/mom/models/`, or check with `cargo run -- models`.

---

## Validation Checks

### 1. Simultaneous Microphone + System Audio
- [x] Launch `cargo run`, ensure **Capture system audio** is ON in Settings, click **Record**, speak into the mic while playing audio (e.g., a video/call), then click **Stop**.
- **Verify:** Recording directory under `~/.local/share/mom/recordings/` contains `mic.wav`, `system.wav`, `mixed.wav` (16 kHz mono), and enabled `transcript.*` exports. Both tracks are audible and aligned in `mixed.wav`.

### 2. Mic-Only Capture
- [x] In Settings, turn **Capture system audio** OFF and Save. Record for ~5 seconds and click **Stop**.
- **Verify:** `mic.wav` and `mixed.wav` are created; **no `system.wav`** is created.

### 3. Multiple Pause / Resume Cycles
- [x] Re-enable system audio, click **Record** (~5s) → **Pause** (~5s) → **Resume** (~5s) → **Pause** (~3s) → **Resume** (~5s) → **Stop**.
- **Verify:** Elapsed timer pauses during `Paused` intervals; final `mic.wav`, `system.wav`, and `mixed.wav` are ~15s long with no silence gaps from paused time and no leftover `seg_*` files.

### 4. Unplug / Reconnect Microphone Mid-Recording
- [x] Start a recording with a USB/removable mic, unplug it mid-recording, then reconnect it.
- **Verify:** App does not panic or freeze; either reports a recoverable `Error(...)` state while preserving already-recorded segments, or continues cleanly.

### 5. Switch Active System Audio Output Mid-Recording
- [x] Start a recording while playing audio on speakers/headphones, then switch the default output sink in KDE Plasma Audio settings.
- **Verify:** Recording continues without crashing; note whether `system.wav` follows the new output or stays on the initial monitor.

### 6. Forced Transcription Failure & Retry
- [x] Temporarily select a missing Whisper model in Settings (e.g. `large-v3` if not downloaded), record ~5s, and click **Stop**.
- **Verify:**
  - Status transitions to `Error(...)` and the **Retry** (`rotate-cw`) button appears on the toolbar.
  - `mic.wav`, `system.wav`, and `mixed.wav` are **preserved** on disk.
- [x] Restore a valid model / `whisper-cli`, click **Retry**.
- **Verify:** Status transitions to `Transcribing…` → `Saved` and `transcript.*` files are written.

### 7. Quit During Transcription
- [x] Record ~10–15s so transcription takes a couple seconds, click **Stop**, and while status shows `Transcribing…`, open Settings and click **Quit Mom**.
- **Verify:** App waits for the in-flight transcription/export to finish before exiting, and all `transcript.*` files on disk are complete and valid JSON/MD/TXT/SRT.

### 8. Interrupted Recording Startup Recovery
- [x] Start a recording, pause once (or kill the process with `pkill -9 mom` mid-recording) so `seg_000_*` files remain in `~/.local/share/mom/recordings/<session>/` without `mixed.wav`.
- [x] Relaunch `cargo run`.
- **Verify:** Startup recovers the orphaned `seg_*` files into `mic.wav` / `system.wav` / `mixed.wav` and surfaces `"Recovered 1 interrupted recording(s)"` as a status tooltip warning.
