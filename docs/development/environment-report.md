# Mom (formerly WhisperBar) — Environment Report

Updated on: 2026-12-23

## 1. Host & Session Environment

- **OS:** Fedora Linux 45 (KDE Plasma Desktop Edition)
- **Kernel:** `7.3.10-300.fc45.x86_64`
- **Session:** `XDG_SESSION_TYPE=wayland`, `XDG_CURRENT_DESKTOP=KDE`, `WAYLAND_DISPLAY=wayland-1`
- **Hardware Acceleration (CUDA):** Not detected (`nvcc` and `nvidia-smi` not present on `PATH`). CPU inference will be used for MVP.

## 2. Toolchain & Native Libraries

| Component | Status | Version / Details |
| --- | --- | --- |
| Rust (`rustc` / `cargo`) | Installed | `1.100.1` (supports Rust edition 2024) |
| C compiler (`gcc`) | Installed | `16.2.1` |
| C++ compiler (`g++`) | **Missing** | Needed in **Phase 3** to build `whisper.cpp` |
| `cmake` | **Missing** | Needed in **Phase 3** to build `whisper.cpp` |
| `pkg-config` | Installed | `2.5.1` |
| GTK4 (`gtk4`, `gtk4-devel`) | Installed | `4.24.2` (`gtk4.pc`, `gtk4-wayland.pc` present; used by `gtk4-rs` `0.11`) |
| `glib-compile-resources` | Installed | Used by `build.rs` (`glib-build-tools` `0.22`) to bundle SVG icons |
| GStreamer runtime & plugins | Installed | `1.28.10` (`pipewire-gstreamer 1.6.12` present) |
| GStreamer `-devel` (`gstreamer1-devel`, `gstreamer1-plugins-base-devel`) | **Missing** | Optional; only needed if migrating from `gst-launch-1.0` to in-process `gstreamer-rs` |
| PipeWire runtime & utils | Installed | `1.6.12` (`pw-cli`, `wpctl`, `pactl` present) |
| KDE/Wayland utilities | Installed | `kreadconfig6`, `kwriteconfig6`, `gdbus` (used for KWin always-on-top rule & tray `StatusNotifierItem`) |
| SQLite runtime (`sqlite`, `sqlite-libs`) | Installed | `3.54.1` (`sqlite-devel` missing; `rusqlite` `bundled` or `sqlite-devel` needed in Phase 5) |

## 3. GStreamer Plugin Verification

All required GStreamer elements for Phase 2 audio capture, mixing, and live level metering are installed and detected by `gst-inspect-1.0`:

- Sources: `pipewiresrc`, `pulsesrc`, `audiotestsrc`
- Mixing, metering & conversion: `audiomixer`, `audioconvert`, `audioresample`, `audiorate`, `level`, `tee`, `queue`
- Encoding & sinks: `wavenc`, `filesink`, `fakesink`

## 4. Required Packages for Upcoming Phases

Before starting **Phase 3 (`whisper.cpp` integration)**, install the missing C++ build tools:

```bash
sudo dnf install gcc-c++ cmake
```

Optional packages for later phases:

```bash
# Only if migrating audio capture to in-process gstreamer-rs:
sudo dnf install gstreamer1-devel gstreamer1-plugins-base-devel

# Phase 5 SQLite persistence (unless using rusqlite's bundled feature):
sudo dnf install sqlite-devel
```

## 5. Sandbox Note

In the restricted agent sandbox, `/run/user/1000` and D-Bus session sockets are not mounted, so `wpctl status`, live `pipewiresrc`, and the GTK4 Wayland UI cannot connect to the host PipeWire/Wayland session from inside the sandbox. Live PipeWire capture and the GTK4 toolbar must be tested in the user's KDE Wayland session; synthetic GStreamer pipelines (`audiotestsrc`) and unit/integration tests run and pass inside the sandbox.
