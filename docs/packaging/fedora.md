# Fedora Packaging, Installation & End-to-End Testing

This guide covers building, installing, accelerating (optional CUDA), and testing **Mom (WhisperBar)** on Fedora Linux (tested on Fedora 45 with KDE Wayland and PipeWire).

---

## 1. System Dependencies (Fedora)

Install the Rust toolchain, GTK4 development headers, GStreamer plugins, PipeWire/PulseAudio utilities, and build tools:

```bash
sudo dnf install -y \
  rust cargo gcc gcc-c++ cmake git pkg-config \
  gtk4-devel glib2-devel sqlite-devel \
  pipewire pipewire-pulseaudio wireplumber pulseaudio-utils \
  gstreamer1-devel gstreamer1-plugins-base gstreamer1-plugins-good
```

Verify PipeWire / PulseAudio device discovery:

```bash
pactl list short sources
```

---

## 2. Installing `whisper.cpp` (`whisper-cli`)

Mom invokes `whisper-cli` locally for offline speech-to-text.

### CPU Build (default)

```bash
git clone https://github.com/ggml-org/whisper.cpp.git
cd whisper.cpp
cmake -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j"$(nproc)"
sudo install -m 755 build/bin/whisper-cli /usr/local/bin/whisper-cli
```

### Optional CUDA Build (NVIDIA GPUs)

If you have the CUDA toolkit installed (`nvcc` in `PATH`):

```bash
cmake -B build -DCMAKE_BUILD_TYPE=Release -DGGML_CUDA=ON
cmake --build build -j"$(nproc)"
sudo install -m 755 build/bin/whisper-cli /usr/local/bin/whisper-cli
```

> **Automatic Fallback:** In Mom's Settings, setting **Inference backend** to `Auto` or `CUDA` runs `whisper-cli` with GPU acceleration when available and automatically falls back to CPU (`-ng`) if GPU/CUDA initialization fails.

### Multilingual Models (English, Hindi, Marathi)

Use a multilingual GGML model (for example `ggml-base.bin`, `ggml-small.bin`, or `ggml-medium.bin` — **not** `.en` models, which only support English):

```bash
./models/download-ggml-model.sh small
mkdir -p ~/.local/share/mom/models
cp models/ggml-small.bin ~/.local/share/mom/models/
```

---

## 3. Building & Installing Mom

```bash
cargo build --release --offline
sudo install -m 755 target/release/mom /usr/local/bin/mom
```

Optional desktop entry (`~/.local/share/applications/mom.desktop`):

```ini
[Desktop Entry]
Name=Mom (WhisperBar)
Comment=Local-first meeting audio capture and transcription
Exec=/usr/local/bin/mom
Type=Application
Categories=AudioVideo;Recorder;Utility;
Terminal=false
```

---

## 4. Automated Test Suite

Run formatting, lints, unit tests, and integration tests offline:

```bash
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
```

This verifies:
- Recording lifecycle transitions and pause/resume timelines
- Synthetic dual-track WAV capture and segment concatenation
- Whisper JSON parsing (English, Hindi, Marathi) and CUDA-to-CPU fallback logic
- Versioned JSON (`1.0`), Markdown, TXT, and SRT exports (including UTF-8 Devanagari)
- SQLite history store, startup recovery reconciliation, and retention policies
- GResource icon and stylesheet bundling

---

## 5. End-to-End Manual Test Checklist

1. **Device discovery:**
   ```bash
   cargo run --offline -- devices
   ```
   Confirm your microphone and system monitor source (`*.monitor`) appear.
2. **Model discovery:**
   ```bash
   cargo run --offline -- models
   ```
   Confirm at least one multilingual model (`ggml-base.bin` or `ggml-small.bin`) is detected as valid.
3. **Hardware audio capture smoke test:**
   ```bash
   cargo run --offline -- capture --out ./mom_e2e_capture --duration 5
   ```
   Confirm `mic.wav`, `system.wav`, and `mixed.wav` (`16 kHz` mono) are produced.
4. **Offline multilingual CLI transcription:**
   ```bash
   cargo run --offline -- transcribe ./mom_e2e_capture/mixed.wav --out ./mom_e2e_capture --lang auto
   ```
   Repeat with `--lang en`, `--lang hi`, and `--lang mr` using representative speech recordings and inspect the generated `transcript.json`, `transcript.md`, `transcript.txt`, and `transcript.srt`.
5. **GUI workflow:**
   - Launch `mom` (`cargo run --offline`).
   - Open **Settings**, verify microphone selection, output folder, export formats, `Inference backend` (`Auto` / `CPU` / `CUDA`), and retention policy.
   - Start a recording, pause/resume, stop, and verify transcription progress and completion.
   - Open **History** to verify local date/time formatting, duration, retry actions, and delete behavior.
