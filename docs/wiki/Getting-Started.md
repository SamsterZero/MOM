# Getting Started

## Prerequisites

See [Fedora Packaging & Installation](../packaging/fedora.md) for the full dependency list (`gtk4-devel`, `pipewire`, `gstreamer1-plugins-good`, `pulseaudio-utils`, `sqlite-devel`, and `whisper-cli`).

## Running the App

Launch the floating toolbar:

```bash
cargo run
```

Or run the installed release binary:

```bash
mom
```

## CLI Subcommands

Mom also exposes diagnostic and headless CLI commands:

| Command | Description |
| :--- | :--- |
| `mom devices` | Lists discovered PipeWire/PulseAudio sources and marks monitor devices. |
| `mom models` | Lists GGML models in the configured model directory and checks validity. |
| `mom test-capture --out <dir> --buffers <n>` | Runs a bounded GStreamer capture test. |
| `mom capture --out <dir> --duration <secs>` | Records microphone, system, and mixed WAV files for a fixed duration. |
| `mom transcribe <wav> [--out <dir>] [--model <name>] [--lang <lang>]` | Transcribes an existing WAV file offline and writes exports. |

## First-Time Configuration

1. Click the **Settings** (gear) button on the toolbar.
2. Choose your **Microphone device** (or leave on `System Default`) and toggle **Capture system audio**.
3. Set your **Output directory** and desired **Export formats** (`JSON`, `Markdown`, `TXT`, `SRT`).
4. Verify or download a multilingual GGML model (e.g. `ggml-small.bin`).
5. Choose **Inference backend** (`Auto`, `CPU`, or `CUDA`) and **Retention policy**.
