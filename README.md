<div align="center">

# ZetaCap Studio 3.0 — Rust + Tauri v2 Edition

![ZetaCap Studio Social Preview](assets/social_preview.png)

[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-111215?style=for-the-badge&logo=windows&logoColor=white)](#)
[![Rust](https://img.shields.io/badge/Core-Rust%20Workspace-111215?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Desktop-Tauri%20v2%20%2B%20React-111215?style=for-the-badge&logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![AI](https://img.shields.io/badge/ASR-Whisper%20%2B%20Gemini%201-111215?style=for-the-badge)](#)
[![License](https://img.shields.io/badge/License-MIT-111215?style=for-the-badge)](LICENSE)
[![Support](https://img.shields.io/badge/Support-PayPal%20%40zetabyteIN-111215?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/zetabyteIN)

### *Native Rust 3D Kinetic Captions, Multilingual OpenType/FML Shaping, YuNet Planar Face Tracking, `/cinetic` Motion Overlays & MCP Automation*

</div>

---

## Overview

**ZetaCap Studio 3.0** is a native **Rust + Tauri v2 + React** desktop captioning and short-form video workstation built for creators and editors. Unlike browser subtitle tools, ZetaCap runs locally with a zero-copy RGBA pipeline (`zetacap-vfx` + `zetacap-media` + FFmpeg), rendering 3D extruded kinetic captions, trilinear `.cube` 3D LUT color grading, continuous YuNet face tracking with roll compensation, and timed Remotion `/cinetic` motion-graphic overlays.

---

## Key Capabilities

### 1. 3D Kinetic Typography & Multilingual OpenType / FML Shaping (`zetacap-vfx`)
- **Vector Rasterization & 3D Extrusion**: Parallel pixel shaders for 3-stop RGB gradients, specular metallic gloss (`0.0–2.5`), outer ambient glow, directional block shadows, and brush highlights via `tiny-skia`.
- **Non-English & Indic Script Support (`rustybuzz`)**: Full OpenType `GSUB`/`GPOS` shaping for Unicode scripts (Malayalam, Hindi, Tamil, Arabic, CJK, etc.) with automatic per-run script fallback so mixed English + non-English lines stay crisp.
- **FML / ML-TT Editor Font Transcoding**: Built-in `fml_malayalam` converter automatically transcodes Unicode Malayalam transcripts into legacy FML/ML-TT glyph slots for stylized editor fonts (e.g. `Malayalam-Editor-Artham.ttf`).
- **Persistent Font Library**: Click **`+ Add Font`** in Typography to validate and install any `.ttf`, `.otf`, or `.ttc` font into `~/Documents/ZetaCap/Fonts`.

### 2. Offline Whisper (Auto-Download) & BYOK Gemini Transcribe 1 (`zetacap-ai`)
- **Local Whisper (Offline)**: Works out of the box with zero `D:` drive requirement (`~/.zetacap/ai_models/whisper` & `~/.zetacap/bin`). Automatically downloads `whisper-cli` + `ggml-{model}.bin` on demand or via **Download Local Whisper** in the **Media** tab.
- **Gemini Transcribe 1 (BYOK · 93 Languages)**: Bring your own Google AI Studio API key (`v1beta/interactions` with native `word_info` timestamps and custom vocabulary biasing) for fast 93-language word-level sync—including Malayalam (`ml-IN`), Hindi, Tamil, and mixed speech.
- **Word Matrix Editor**: Edit words, split/merge chunks, apply per-word font/color overrides, or search-and-replace with full undo/redo history.

### 3. Continuous Dynamic Face Tracking & Auto-Zoom (`zetacap-ai` + `zetacap-media`)
- **YuNet Neural Detection + Pure-Rust Fallback**: Uses `face_detection_yunet_2023mar.onnx` (`tract-onnx`) with 5-point eye-line (`38%`) and head-roll tilt extraction.
- **4 Distinct Tracking Modes**:
  - `Auto-Zoom to Fill Voids (Method B)`: DaVinci Resolve Planar-style 1:1 face lock + head-roll tilt compensation (up to ±4.0°), dynamically expanding zoom to eliminate edge voids.
  - `Cinematic Fluid Gimbal (Pro Steadicam)`: Heavy Gaussian damping for silky camera stabilization.
  - `Dynamic Punch & Reframe`: High-agility speaker lock-on with motion amplification.
  - `Edge Clamping (Method A)`: Level horizon (`0.0°` roll) with strict boundary clamping.
- **Live Preview**: Switching tracking modes updates framing directly on the Cinema Stage preview.

### 4. `/cinetic` Motion Graphics, Rotoscoping & Zero-Copy Export
- **Timed Motion Overlays**: Bake `/cinetic` Remotion 4 transparent RGBA sequences (`editorial_lower_third`, `odometer_metric`, `ui_terminal_card`, `kinetic_callout`, `fluted_glass_card`).
- **Prep & Silence Cut Studio**: Interactive clip trimming, split-at-playhead, waveform silence removal, and BGM mixing.
- **Export Modes**: Direct Hardsub (`H.264 NVENC` / `libx264`), Transparent `ProRes 4444` MOV, or `#00FF00` Green Screen Chroma Matte.

### 5. Native Rust MCP Server (`zetacap-mcp`)
- Built-in Model Context Protocol server (`--mcp`) with 1-click **Register Claude MCP** inside the Studio footer so AI coding agents can transcribe, rectify, preview, and render videos headlessly.

---

## Architecture

```text
rust/
├── crates/
│   ├── zetacap-core/    # Config (~/.zetacap), presets (.zeta/.json), chunking, silence detection
│   ├── zetacap-vfx/     # rustybuzz OpenType shaper, FML transcoder, tiny-skia 3D text & LUTs
│   ├── zetacap-ai/      # Local Whisper auto-downloader, Gemini Transcribe 1, YuNet tracking
│   ├── zetacap-media/   # FFmpeg decode/encode, affine zoom+roll warper, /cinetic overlay baker
│   ├── zetacap-mcp/     # Native stdio MCP server (--mcp)
│   └── zetacap-ui/      # Shared native services & egui harness
studio-ui/
├── src/                 # React + TypeScript + Tailwind v4 frontend
└── src-tauri/           # Tauri v2 desktop binary (zetacap-studio-tauri.exe)
cinetic-renderer/        # Remotion 4 transparent RGBA motion-graphic baker
```

---

## Quickstart (Build from Source)

### Prerequisites
- **Windows 10/11 (64-bit)** (or macOS/Linux for core Rust crates)
- **Rust toolchain** (`cargo` / `rustc` stable)
- **Node.js 20+** & `npm`
- **FFmpeg & FFprobe** available on `PATH`

### 1. Clone & Test Rust Workspace
```bash
git clone https://github.com/Fazzbro/ZetaCap-Studio.git
cd ZetaCap-Studio/rust
cargo test --workspace
```

### 2. Build & Run Desktop App (Tauri v2)
```bash
cd ../studio-ui
npm install
npx tauri build --no-bundle
```
The compiled executable is output to `rust/target/release/zetacap-studio-tauri.exe` (or run `npx tauri dev` for development).

### 3. Run Headless MCP Server
```bash
zetacap-studio-tauri.exe --mcp
```

---

## Support the Creator

If ZetaCap Studio saves you hours of manual editing, consider supporting ongoing development:

[![Support via PayPal](https://img.shields.io/badge/Donate-PayPal%20%40zetabyteIN-111215?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/zetabyteIN)

- **PayPal:** [@zetabyteIN](https://paypal.me/zetabyteIN) (`paypal.me/zetabyteIN`)

---

## License

MIT License — see [LICENSE](LICENSE) for details.
