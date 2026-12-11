# Changelog

All notable changes to **ZetaCap Studio** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [3.0.0] - 2026-12-11
### Added
- **Rust + Tauri v2 + React Architecture**: Rebuilt the entire application as a multi-crate Rust workspace (`zetacap-core`, `zetacap-vfx`, `zetacap-ai`, `zetacap-media`, `zetacap-mcp`, `zetacap-ui`) paired with a Tauri v2 + React desktop frontend (`studio-ui`).
- **3D Kinetic Typography & Multilingual Shaping (`zetacap-vfx`)**: Parallel `tiny-skia` pixel shaders for 3-stop RGB gradients, specular metallic sheen, directional block shadows, `rustybuzz` OpenType shaping for 93+ languages, built-in `fml_malayalam` editor font transcoding, and `+ Add Font` custom font installation.
- **Offline Whisper Auto-Download & Gemini Transcribe 1 BYOK (`zetacap-ai`)**: Zero-config local Whisper model & CLI auto-downloader (`~/.zetacap/ai_models/whisper`) plus Google AI Studio `gemini-transcribe-1` BYOK (`v1beta/interactions`) with native word-level timestamps.
- **Continuous YuNet Planar Face Tracking (`zetacap-ai` + `zetacap-media`)**: 4 distinct camera tracking modes (`Auto-Zoom to Fill Voids`, `Cinematic Fluid Gimbal`, `Dynamic Punch & Reframe`, `Edge Clamping`) with head-roll tilt compensation and live Cinema Stage preview.
- **`/cinetic` Motion Graphics & Native Rust MCP Server (`zetacap-mcp`)**: Remotion 4 transparent RGBA motion overlay baking and 1-click **Register Claude MCP** integration.
- **Inno Setup 7 Installer (`installer.iss`)**: Native Windows x64 installer packaging `zetacap-studio-tauri.exe`, `.zeta` presets, bundled typefaces, `.cube` LUTs, and media assets.
