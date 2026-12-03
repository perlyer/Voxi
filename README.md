<p align="center">
  <a href="https://github.com/perlyer/Voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Voxi logo" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">The privacy-first local call recorder &amp; speech-to-text app.</p>

<p align="center">
  <a href="https://github.com/perlyer/Voxi/releases"><strong>Download</strong></a> ·
  <a href="#macos">macOS</a> ·
  <a href="#windows">Windows</a> ·
  <a href="#linux">Linux</a> ·
  <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/perlyer/Voxi/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/perlyer/Voxi/ci.yml?branch=main&style=flat-square&label=CI&color=2ea44f"></a>
  <a href="https://github.com/perlyer/Voxi/releases"><img alt="Release" src="https://img.shields.io/github/v/release/perlyer/Voxi?style=flat-square&label=Release&color=3b82f6"></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/github/license/perlyer/Voxi?style=flat-square&label=License&color=64748b"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-ff6b00?style=flat-square">
</p>

<p align="center">
  <img src="./.github/readme/hero.png" width="100%" alt="Voxi desktop app showing dual-track call transcript transcribed locally on Apple Metal" />
</p>

Voxi records your microphone and system audio as two separate lossless FLAC tracks and transcribes speech **100% locally** via `whisper.cpp`. No cloud APIs, no Python runtime, no accounts, and zero telemetry.

## What you get

- **Cross-platform native capture.** ScreenCaptureKit on macOS, native WASAPI loopback on Windows (no virtual audio cables), and PipeWire / PulseAudio monitor on Linux.
- **Instant speaker attribution (`You` / `Other`).** Dual-track recording separates your voice from the other side automatically — no heavy diarization models required.
- **Live or Post-Call transcription.** Switch in Settings between background **Live Whisper** (transcript ready ~1–2s after Stop) or **Post-Call** processing.
- **Fast local `whisper.cpp` + VAD.** Energy VAD skips silence before inference, cutting transcription time 2–3× and eliminating silence hallucinations.
- **Pinned SHA-256 downloads.** Download `Base`, `Small`, or `Large v3 Turbo` models (and `whisper.cpp` CPU/CUDA on Windows) directly in the app with verified checksums.
- **Clean output.** Non-speech tag stripping (`[music]`, `(applause)`), hallucination filtering, custom vocabulary correction, instant search, and Markdown/JSON export.
- **Crash-safe spool.** Append-only durable FLAC recording prevents audio loss even if the app closes mid-call.

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/recording.png" width="100%" alt="Live dual-track waveforms and real-time Whisper transcription during a call" />
      <p align="center"><sub><strong>Live Recording &amp; Streaming Whisper</strong> — dual-track VU meters + real-time utterance feed</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Local Whisper settings modal with SHA-256 verified models, backend selector, and custom vocabulary" />
      <p align="center"><sub><strong>Local Models &amp; Settings</strong> — 1-click model downloads, Metal/CUDA/CPU, custom vocabulary</sub></p>
    </td>
  </tr>
</table>

## Install

Download the installer for your OS from [Releases](https://github.com/perlyer/Voxi/releases):

| Platform | Package | Recognition Engine |
|---|---|---|
| **macOS** (Apple Silicon) | `.dmg` | `brew install whisper-cpp` (Apple Metal GPU) |
| **Windows** (x64) | `.exe` / `.msi` | Built-in 1-click download in Settings (CPU or NVIDIA CUDA) |
| **Linux** (x64) | `.AppImage` | `whisper-server` from `whisper.cpp` in `PATH` |

<a name="macos"></a>
### macOS (Apple Silicon)
1. Install `whisper.cpp` with Metal acceleration:
   ```bash
   brew install whisper-cpp
   ```
2. Open the `.dmg`, drag **Voxi.app** to **Applications**, and on first launch (unsigned open-source build) either click **System Settings → Privacy &amp; Security → Open Anyway** or run:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
3. Grant **Microphone** and **Screen &amp; System Audio Recording** permissions, then open **Settings** in Voxi to download a Whisper model.

<a name="windows"></a>
### Windows
1. Run the installer from [Releases](https://github.com/perlyer/Voxi/releases) (if SmartScreen appears for an unsigned build, click **More info → Run anyway**).
2. Open **Settings** in Voxi, click **Download whisper.cpp CPU** (9 MB) or **NVIDIA CUDA** (685 MB), and download a model.
   *(Requires [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) and a CPU with AVX.)*

<a name="linux"></a>
### Linux
1. Ensure `whisper-server` from `whisper.cpp` is installed in `PATH` (or set its binary path in **Settings**).
2. Run the `.AppImage` from [Releases](https://github.com/perlyer/Voxi/releases). Voxi captures your default microphone and PipeWire/PulseAudio default sink `.monitor`.

## Whisper Models

| Option | File | Download | Best For |
|---|---|---|---|
| **Base** | `ggml-base.bin` | 148 MB | Fastest transcription on any CPU |
| **Small** | `ggml-small.bin` | 488 MB | Higher accuracy on CPU or GPU |
| **Large v3 Turbo** | `ggml-large-v3-turbo-q5_0.bin` | 574 MB | Maximum accuracy on Apple Metal or NVIDIA CUDA |

All models and Windows engine archives are verified against pinned **SHA-256** checksums.

## Development

Prerequisites: Rust `1.80+`, Node.js `20+`, and on Ubuntu/Debian:
```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libpulse-dev pkg-config libssl-dev libasound2-dev
```

Run checks and start dev mode:
```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop test -- --run
npm --prefix apps/desktop run build

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix apps/desktop run tauri dev
```

## License

Source code is licensed under the [MIT License](./LICENSE).
