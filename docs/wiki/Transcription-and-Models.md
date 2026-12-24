# Transcription & Models

Mom performs all speech-to-text offline using `whisper.cpp` (`whisper-cli`).

## Inference Backends & CUDA Fallback

In **Settings → Inference backend**, you can choose:

- **`Auto` (Recommended):** Runs `whisper-cli` with GPU/CUDA acceleration if compiled into your binary, and automatically falls back to CPU (`-ng`) if GPU initialization fails.
- **`CUDA`:** Prefers GPU/CUDA execution and automatically falls back to CPU (`-ng`) on inference failure, logging a warning.
- **`CPU`:** Always passes `-ng` to `whisper-cli` for CPU-only inference.

Settings also checks whether `whisper-cli` is available on `PATH` (or at your configured custom path) and displays a hint if it cannot be found.

## Supported Languages (English, Hindi, Marathi)

- Set **Language** to `auto` for automatic language detection, or explicitly select `en`, `hi`, or `mr`.
- For Hindi (`hi`) and Marathi (`mr`), use a **multilingual** GGML model (`ggml-base.bin`, `ggml-small.bin`, `ggml-medium.bin`, `ggml-large-v3.bin`). Models ending in `.en.bin` are English-only.
- All exports (`transcript.json`, `transcript.md`, `transcript.txt`, `transcript.srt`) preserve UTF-8 Devanagari script.

## Live Transcription

When **Live transcription** is enabled, a bounded background worker processes overlapping audio chunks during recording to show live snippets without blocking audio capture or the GTK main loop. After you press **Stop**, a full final transcription pass runs on `mixed.wav` to produce the authoritative exports.
