# Troubleshooting

## Audio Devices Not Listed

- **Symptom:** Settings shows *"Audio device discovery unavailable"* or *"No dedicated microphone sources detected"*.
- **Fix:** Ensure `pulseaudio-utils` (`pactl`) and `pipewire-pulseaudio` / `wireplumber` are installed and running:
  ```bash
  pactl list short sources
  cargo run -- devices
  ```

## `whisper-cli` Not Found

- **Symptom:** Settings warns that `whisper-cli` is not found, or transcription fails with `EngineUnavailable`.
- **Fix:** Install `whisper-cli` to `/usr/local/bin/whisper-cli` (see [Fedora Packaging](../packaging/fedora.md)) or set the full binary path in **Settings → whisper-cli path**.

## CUDA / GPU Inference Fails

- **Symptom:** Logs show `whisper.cpp GPU/CUDA inference failed (...); falling back to CPU (-ng)`.
- **Behavior:** Mom automatically retries on CPU so your recording is not lost. To avoid the initial GPU attempt, switch **Settings → Inference backend** to `CPU`.

## History Shows Wrong Timezone

- **Behavior:** SQLite stores `started_at` in UTC, and the History UI converts timestamps to your OS local timezone (`TZ` / `/etc/localtime`). Verify `date` in your terminal reports the expected timezone.

## Logs & Diagnostics

Mom writes timestamped logs to its application data/log directory and prints warnings to stderr when launched from a terminal (`cargo run`).
