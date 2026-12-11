//! Tauri v2 command bridge connecting the React Archetype-10 ("Werk") UI
//! directly to `zetacap-core`, `zetacap-vfx`, `zetacap-media`, `zetacap-ai`, and `zetacap-mcp`.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use image::{codecs::png::PngEncoder, ColorType, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use zetacap_ai::{
    build_dynamic_tracking_schedule, compute_video_camera_keyframes, ensure_local_whisper_ready,
    inspect_local_whisper_status, transcribe_media, transcribe_with_gemini, FaceDetector,
    FaceDetectorConfig, FrameFaceSample, LocalWhisperStatus, TranscriptCache, WhisperConfig,
};
use zetacap_core::{
    apply_word_replacements, get_installed_presets, get_volume_segments, load_preset_file,
    probe_duration_ffprobe, resolve_preset_path, save_preset_json, save_zeta_bundle,
    split_words_into_chunks, AppConfig, AudioSegment, ColorGradeStyle, OutputMode,
    PresetChoreographer, PresetChoreographyMode, PresetInfo, RenderSettings,
    WordOverride, WordTimestamp, ZoomKeyframe,
};
use zetacap_media::{
    apply_camera_transform_rgba, build_vfx_overlays, compile_video_sync, extract_frame_at,
    probe_video_metadata, render_pipeline, CameraFrameTransform, CompileOptions, MediaBins,
    RenderPipelineRequest, ResampleFilter, VideoSegmentConfig,
};
use zetacap_vfx::{StylePreviewRequest, VfxEngine};

/// Shared backend state managed by Tauri.
pub struct TauriStudioState {
    pub app_config: Mutex<AppConfig>,
    pub active_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

impl Default for TauriStudioState {
    fn default() -> Self {
        Self {
            app_config: Mutex::new(AppConfig::load()),
            active_cancel: Mutex::new(None),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitialStateDto {
    pub default_settings: RenderSettings,
    pub presets: Vec<PresetInfo>,
    pub builtin_fonts: Vec<String>,
    pub output_dir: String,
    pub presets_dir: String,
    pub whisper_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewResponseDto {
    pub image_data_url: String,
    pub width: u32,
    pub height: u32,
    pub caption_summary: String,
    pub video_duration_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeVideoDto {
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEventPayload {
    pub job: String,
    pub fraction: f32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordReplacementDto {
    pub words: Vec<WordTimestamp>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrepClipInput {
    pub path: String,
    pub start: f64,
    pub end: f64,
}

fn encode_rgba_to_data_url(rgba: &RgbaImage) -> Result<String, String> {
    let (w, h) = rgba.dimensions();
    let mut buf = Vec::with_capacity((w * h) as usize);
    let encoder = PngEncoder::new(Cursor::new(&mut buf));
    encoder
        .write_image(rgba.as_raw(), w, h, ColorType::Rgba8.into())
        .map_err(|e| format!("PNG encode error: {e}"))?;
    Ok(format!("data:image/png;base64,{}", BASE64.encode(&buf)))
}

fn summarize_active_chunk(
    settings: &RenderSettings,
    words: &[WordTimestamp],
    overrides: &[WordOverride],
    timestamp_sec: f64,
    app_config: &AppConfig,
) -> String {
    let owned_samples;
    let src_words: &[WordTimestamp] = if words.is_empty() {
        owned_samples = zetacap_vfx::default_sample_words();
        &owned_samples
    } else {
        words
    };
    let eff_overrides = if words.is_empty() { &[] } else { overrides };

    let mut choreographer = if !settings.multi_preset_pool.is_empty() {
        let mode: PresetChoreographyMode = settings
            .multi_preset_mode
            .parse()
            .unwrap_or(PresetChoreographyMode::SinglePreset);
        Some(PresetChoreographer::new(
            &settings.multi_preset_pool,
            mode,
            settings.multi_preset_lock_alignment,
            settings.multi_preset_unified_zoom,
            settings.clone(),
            app_config,
        ))
    } else {
        None
    };

    let chunks =
        split_words_into_chunks(src_words, eff_overrides, settings, choreographer.as_mut());
    if chunks.is_empty() {
        return String::new();
    }

    let selected = if words.is_empty() {
        chunks.first()
    } else {
        let mut matched = None;
        for c in &chunks {
            if c.start - 0.01 <= timestamp_sec && timestamp_sec <= c.end + 0.1 {
                if matched.is_none() || timestamp_sec >= c.start - 0.01 {
                    matched = Some(c);
                }
            }
        }
        if matched.is_none() && timestamp_sec <= 0.01 {
            matched = chunks.first();
        }
        matched
    };

    match selected {
        Some(c) => match c.bottom_line {
            Some(ref bot) => format!("{} / {}", c.top_line.text, bot.text),
            None => c.top_line.text.clone(),
        },
        None => "(No caption at timestamp)".to_string(),
    }
}

fn words_to_speech_segments(
    words: &[WordTimestamp],
    padding: f64,
    max_duration: f64,
) -> Vec<AudioSegment> {
    let mut segments: Vec<AudioSegment> = Vec::new();
    for w in words {
        let s = (w.start - padding).max(0.0);
        let e = if max_duration > 0.0 {
            (w.end + padding).min(max_duration)
        } else {
            w.end + padding
        };
        if let Some(last) = segments.last_mut() {
            if s <= last.end {
                last.end = last.end.max(e);
                continue;
            }
        }
        segments.push(AudioSegment { start: s, end: e });
    }
    segments
}

fn new_cancel_token(state: &State<'_, TauriStudioState>) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.active_cancel.lock() {
        *guard = Some(Arc::clone(&cancel));
    }
    cancel
}

fn clear_cancel_token(state: &State<'_, TauriStudioState>) {
    if let Ok(mut guard) = state.active_cancel.lock() {
        *guard = None;
    }
}

#[tauri::command]
fn get_initial_state(state: State<'_, TauriStudioState>) -> Result<InitialStateDto, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let _ = cfg.ensure_directories();
    let presets = get_installed_presets(&cfg);
    Ok(InitialStateDto {
        default_settings: RenderSettings::default(),
        presets,
        builtin_fonts: cfg.get_available_fonts(),
        output_dir: cfg.output_dir.to_string_lossy().into_owned(),
        presets_dir: cfg.presets_dir.to_string_lossy().into_owned(),
        whisper_dir: cfg.whisper_model_dir.to_string_lossy().into_owned(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportFontResultDto {
    pub font_name: String,
    pub installed_path: String,
    pub available_fonts: Vec<String>,
}

#[tauri::command]
fn import_custom_font_cmd(
    source_path: String,
    state: State<'_, TauriStudioState>,
) -> Result<ImportFontResultDto, String> {
    let src = Path::new(source_path.trim());
    // Verify the font file parses cleanly before installing into USER_FONTS_DIR
    zetacap_vfx::LoadedFont::from_path(src)
        .map_err(|e| format!("Invalid or unsupported font file: {e}"))?;

    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let font_name = cfg
        .install_user_font(src)
        .map_err(|e| format!("Failed installing font: {e}"))?;
    let installed_path = cfg
        .user_fonts_dir
        .join(&font_name)
        .to_string_lossy()
        .into_owned();
    let available_fonts = cfg.get_available_fonts();

    Ok(ImportFontResultDto {
        font_name,
        installed_path,
        available_fonts,
    })
}

#[tauri::command]
fn list_presets(state: State<'_, TauriStudioState>) -> Result<Vec<PresetInfo>, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    Ok(get_installed_presets(&cfg))
}

#[tauri::command]
fn load_preset(
    name_or_path: String,
    state: State<'_, TauriStudioState>,
) -> Result<(String, RenderSettings), String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let path = resolve_preset_path(&name_or_path, &cfg)
        .ok_or_else(|| format!("Preset not found: {name_or_path}"))?;
    let loaded = load_preset_file(&path)
        .map_err(|e| format!("Failed loading preset: {e}"))?;
    let label = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Preset")
        .to_string();
    Ok((label, loaded.settings))
}

#[tauri::command]
fn save_preset(
    path: String,
    settings: RenderSettings,
) -> Result<String, String> {
    let p = PathBuf::from(&path);
    let preset_name = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("workspace");
    let is_zeta = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("zeta"))
        .unwrap_or(false);
    if is_zeta {
        save_zeta_bundle(&p, preset_name, &settings).map_err(|e| format!("Save failed: {e}"))?;
    } else {
        save_preset_json(&p, preset_name, &settings).map_err(|e| format!("Save failed: {e}"))?;
    }
    Ok(p.to_string_lossy().into_owned())
}

#[tauri::command]
fn probe_video(path: String) -> Result<ProbeVideoDto, String> {
    let p = Path::new(&path);
    if !p.is_file() {
        return Err(format!("Video file not found: {path}"));
    }
    if let Ok(meta) = probe_video_metadata(p) {
        return Ok(ProbeVideoDto {
            duration_sec: meta.duration.max(0.0),
            width: meta.width.max(1),
            height: meta.height.max(1),
            fps: if meta.fps > 0.0 { meta.fps } else { 30.0 },
        });
    }
    let dur = probe_duration_ffprobe(p).unwrap_or(10.0);
    Ok(ProbeVideoDto {
        duration_sec: dur.max(0.0),
        width: 1080,
        height: 1920,
        fps: 30.0,
    })
}

#[tauri::command]
async fn render_style_preview_cmd(
    settings: RenderSettings,
    words: Vec<WordTimestamp>,
    overrides: Vec<WordOverride>,
    timestamp_sec: f64,
    show_raw_video: bool,
    state: State<'_, TauriStudioState>,
) -> Result<PreviewResponseDto, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();

    tauri::async_runtime::spawn_blocking(move || {
        let first_video = settings
            .input_video
            .as_deref()
            .and_then(|s| s.split(';').map(str::trim).find(|p| !p.is_empty()))
            .map(PathBuf::from)
            .filter(|p| p.is_file());

        let bins = MediaBins::default();
        let mut video_duration_sec = None;
        let mut extracted_frame = if let Some(ref vpath) = first_video {
            if let Ok(meta) = probe_video_metadata(vpath) {
                if meta.duration > 0.0 {
                    video_duration_sec = Some(meta.duration);
                }
            }
            extract_frame_at(vpath, timestamp_sec.max(0.0), &bins).ok()
        } else {
            None
        };

        // Preview live dynamic face tracking crop/tilt on the extracted frame when active
        if !show_raw_video && settings.enable_dynamic_tracking {
            if let Some(ref bg) = extracted_frame {
                let (bw, bh) = bg.dimensions();
                let in_window = (settings.tracking_start_sec <= 0.0
                    && settings.tracking_end_sec <= 0.0)
                    || (timestamp_sec >= settings.tracking_start_sec
                        && (settings.tracking_end_sec <= settings.tracking_start_sec
                            || timestamp_sec <= settings.tracking_end_sec));
                if in_window && bw > 1 && bh > 1 {
                    let mut det_cfg = FaceDetectorConfig::default();
                    det_cfg.model_choice = settings.face_detector_model.clone();
                    det_cfg.yunet_model_path = Some(cfg.yunet_model_path());
                    let rgb = image::DynamicImage::ImageRgba8(bg.clone()).to_rgb8();
                    let detector = FaceDetector::from_config(&det_cfg);
                    if let Some(det) = detector.largest_face(&rgb) {
                        let (ex, ey) = det.eye_line_anchor();
                        let sample = FrameFaceSample {
                            frame_index: 30,
                            cx_px: ex as f64,
                            cy_px: ey as f64,
                            angle_deg: det.head_tilt_degrees() as f64,
                        };
                        let sched = build_dynamic_tracking_schedule(
                            &[sample],
                            60,
                            30.0,
                            bw,
                            bh,
                            settings.tracking_mode,
                            settings.tracking_smoothness,
                            0.0,
                            0.0,
                        );
                        let pose = sched.evaluate_at(1.2);
                        let mut tracked = vec![0u8; (bw as usize) * (bh as usize) * 4];
                        apply_camera_transform_rgba(
                            bg.as_raw(),
                            bw,
                            bh,
                            &mut tracked,
                            bw,
                            bh,
                            CameraFrameTransform {
                                scale: pose.zoom.max(1.0),
                                center_x_norm: (pose.cx_px / (bw as f64)).clamp(0.0, 1.0),
                                center_y_norm: (pose.cy_px / (bh as f64)).clamp(0.0, 1.0),
                                angle_deg: pose.angle_deg,
                            },
                            ResampleFilter::Bilinear,
                        );
                        if let Some(tracked_img) = RgbaImage::from_raw(bw, bh, tracked) {
                            extracted_frame = Some(tracked_img);
                        }
                    }
                }
            }
        }

        let (canvas_w, canvas_h) = if let Some(ref bg) = extracted_frame {
            bg.dimensions()
        } else {
            settings.audio_aspect.dimensions()
        };

        let caption_summary =
            summarize_active_chunk(&settings, &words, &overrides, timestamp_sec, &cfg);

        let rgba = if show_raw_video {
            extracted_frame.unwrap_or_else(|| {
                RgbaImage::from_pixel(
                    canvas_w.max(1),
                    canvas_h.max(1),
                    image::Rgba([15, 15, 14, 255]),
                )
            })
        } else {
            let engine = VfxEngine::new(cfg.clone());
            let req = StylePreviewRequest {
                background_frame: extracted_frame.as_ref(),
                canvas_size: Some((canvas_w, canvas_h)),
                words: &words,
                overrides: &overrides,
                preview_timestamp: timestamp_sec,
                settings: &settings,
                apply_color_grade: settings.color_grade_style != ColorGradeStyle::None,
                output_path: None,
            };
            engine
                .generate_preview_image(&req)
                .map_err(|e| format!("VFX preview error: {e}"))?
        };

        // Scale preview down softly to max 720px height for snappy WebView transport
        let (rw, rh) = rgba.dimensions();
        let scaled = if rh > 780 {
            let ratio = 780.0 / (rh as f64);
            let nw = ((rw as f64) * ratio).round().max(1.0) as u32;
            image::imageops::resize(&rgba, nw, 780, image::imageops::FilterType::Triangle)
        } else {
            rgba
        };
        let (sw, sh) = scaled.dimensions();
        let image_data_url = encode_rgba_to_data_url(&scaled)?;

        Ok(PreviewResponseDto {
            image_data_url,
            width: sw,
            height: sh,
            caption_summary,
            video_duration_sec,
        })
    })
    .await
    .map_err(|e| format!("Preview worker panic: {e}"))?
}

#[tauri::command]
fn check_local_whisper_status_cmd(
    accuracy_level: String,
    state: State<'_, TauriStudioState>,
) -> Result<LocalWhisperStatus, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let model_size = if accuracy_level.to_lowercase().contains("fast") {
        "tiny"
    } else {
        "small"
    };
    Ok(inspect_local_whisper_status(&cfg.whisper_model_dir, model_size))
}

#[tauri::command]
async fn download_local_whisper_cmd(
    accuracy_level: String,
    app: AppHandle,
    state: State<'_, TauriStudioState>,
) -> Result<LocalWhisperStatus, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let model_size = if accuracy_level.to_lowercase().contains("fast") {
        "tiny".to_string()
    } else {
        "small".to_string()
    };

    tauri::async_runtime::spawn_blocking(move || {
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "whisper_download".to_string(),
                fraction: 0.02,
                message: format!("Preparing local Whisper ({model_size}) download..."),
            },
        );
        let app_ref = &app;
        let progress_cb = move |fraction: f32, msg: &str| {
            let _ = app_ref.emit(
                "studio-progress",
                ProgressEventPayload {
                    job: "whisper_download".to_string(),
                    fraction,
                    message: msg.to_string(),
                },
            );
        };
        ensure_local_whisper_ready(&cfg.whisper_model_dir, &model_size, Some(&progress_cb))
            .map_err(|e| format!("Local Whisper download failed: {e}"))
    })
    .await
    .map_err(|e| format!("Whisper download panic: {e}"))?
}

#[tauri::command]
fn get_gemini_api_key_status_cmd(state: State<'_, TauriStudioState>) -> Result<bool, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?;
    Ok(cfg
        .gemini_api_key
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false))
}

#[tauri::command]
fn save_gemini_api_key_cmd(
    api_key: String,
    state: State<'_, TauriStudioState>,
) -> Result<bool, String> {
    let trimmed = api_key.trim().to_string();
    let mut cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?;
    cfg.gemini_api_key = if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.clone())
    };
    cfg.save().map_err(|e| format!("Failed saving config: {e}"))?;
    Ok(!trimmed.is_empty())
}

#[tauri::command]
async fn transcribe_video_cmd(
    video_path: String,
    model_size: String,
    backend: Option<String>,
    custom_vocabulary: Option<Vec<String>>,
    app: AppHandle,
    state: State<'_, TauriStudioState>,
) -> Result<Vec<WordTimestamp>, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let cancel = new_cancel_token(&state);
    let use_gemini = backend
        .as_deref()
        .map(|b| b.to_lowercase().contains("gemini"))
        .unwrap_or(false);

    let res = tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&video_path);
        if !p.is_file() {
            return Err(format!("Video file not found: {video_path}"));
        }
        let cache = TranscriptCache::default();
        if use_gemini {
            let api_key = cfg.gemini_api_key.as_deref().unwrap_or("");
            let _ = app.emit(
                "studio-progress",
                ProgressEventPayload {
                    job: "transcription".to_string(),
                    fraction: 0.2,
                    message: "Uploading audio to Gemini Transcribe 1...".to_string(),
                },
            );
            let vocab = custom_vocabulary.unwrap_or_default();
            let out = transcribe_with_gemini(p, api_key, &vocab, Some(&cache))
                .map_err(|e| format!("Gemini Transcribe 1 failed: {e}"))?;
            if cancel.load(Ordering::Relaxed) {
                return Err("Transcription cancelled.".to_string());
            }
            let _ = app.emit(
                "studio-progress",
                ProgressEventPayload {
                    job: "transcription".to_string(),
                    fraction: 1.0,
                    message: "Gemini transcription complete.".to_string(),
                },
            );
            return Ok(out.words);
        }

        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "transcription".to_string(),
                fraction: 0.15,
                message: format!("Transcribing with Whisper '{model_size}'..."),
            },
        );
        let mut w_cfg = WhisperConfig::default();
        w_cfg.model_size = model_size;
        w_cfg.model_dir = cfg.whisper_model_dir.clone();
        let out = transcribe_media(p, &w_cfg, Some(&cache))
            .map_err(|e| format!("Transcription failed: {e}"))?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Transcription cancelled.".to_string());
        }
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "transcription".to_string(),
                fraction: 1.0,
                message: "Transcription complete.".to_string(),
            },
        );
        Ok(out.words)
    })
    .await
    .map_err(|e| format!("Transcription worker panic: {e}"))?;

    clear_cancel_token(&state);
    res
}

#[tauri::command]
async fn analyze_face_tracking_cmd(
    video_path: String,
    settings: RenderSettings,
    app: AppHandle,
    state: State<'_, TauriStudioState>,
) -> Result<Vec<ZoomKeyframe>, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let cancel = new_cancel_token(&state);

    let res = tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&video_path);
        if !p.is_file() {
            return Err(format!("Video file not found: {video_path}"));
        }
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "face_tracking".to_string(),
                fraction: 0.2,
                message: "Probing video & detecting faces...".to_string(),
            },
        );
        let meta = probe_video_metadata(p).map_err(|e| format!("Probe failed: {e}"))?;
        let cw = meta.width.max(1);
        let ch = meta.height.max(1);

        if cancel.load(Ordering::Relaxed) {
            return Err("Face tracking cancelled.".to_string());
        }

        let mut det_cfg = FaceDetectorConfig::default();
        det_cfg.model_choice = settings.face_detector_model.clone();
        det_cfg.yunet_model_path = Some(cfg.yunet_model_path());
        let mut preview_settings = settings.clone();
        if !preview_settings.enable_dynamic_tracking && !preview_settings.enable_auto_zoom {
            preview_settings.enable_auto_zoom = true;
        }
        let keyframes = compute_video_camera_keyframes(p, &preview_settings, &det_cfg, cw, ch)
            .map_err(|e| format!("Face tracking failed: {e}"))?;
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "face_tracking".to_string(),
                fraction: 1.0,
                message: "Face tracking complete.".to_string(),
            },
        );
        Ok(keyframes)
    })
    .await
    .map_err(|e| format!("Face tracking panic: {e}"))?;

    clear_cancel_token(&state);
    res
}

#[tauri::command]
async fn check_silences_cmd(
    video_path: String,
    podcast_mode: bool,
    aggression_db: i32,
    state: State<'_, TauriStudioState>,
) -> Result<Vec<AudioSegment>, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();

    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&video_path);
        if !p.is_file() {
            return Err(format!("Video file not found: {video_path}"));
        }
        if !podcast_mode {
            return get_volume_segments(p, aggression_db, 0.5)
                .map_err(|e| format!("Silence detection failed: {e}"));
        }
        let mut w_cfg = WhisperConfig::default();
        w_cfg.model_size = "tiny".to_string();
        w_cfg.model_dir = cfg.whisper_model_dir.clone();
        let cache = TranscriptCache::default();
        let out = transcribe_media(p, &w_cfg, Some(&cache))
            .map_err(|e| format!("Podcast AI silence detection failed: {e}"))?;
        Ok(words_to_speech_segments(&out.words, 0.3, out.duration_sec))
    })
    .await
    .map_err(|e| format!("Silence check panic: {e}"))?
}

#[tauri::command]
fn replace_words_cmd(
    words: Vec<WordTimestamp>,
    query: String,
    replacement: String,
) -> WordReplacementDto {
    let mut map = std::collections::HashMap::new();
    if !query.trim().is_empty() {
        map.insert(query, replacement);
    }
    let res = apply_word_replacements(&words, Some(&map), None);
    WordReplacementDto {
        words: res.words,
        count: res.total_matched,
    }
}

#[tauri::command]
async fn render_final_video_cmd(
    settings: RenderSettings,
    words: Vec<WordTimestamp>,
    overrides: Vec<WordOverride>,
    app: AppHandle,
    state: State<'_, TauriStudioState>,
) -> Result<String, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let cancel = new_cancel_token(&state);

    let res = tauri::async_runtime::spawn_blocking(move || {
        let video_list: Vec<Option<String>> = match settings.input_video.as_deref() {
            Some(raw) if !raw.trim().is_empty() => raw
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Some(s.to_string()))
                .collect(),
            _ => {
                if settings.input_audio.is_some() {
                    vec![None]
                } else {
                    return Err("Please select an input video or audio file first.".to_string());
                }
            }
        };

        let is_batch = video_list.len() > 1;
        let bins = MediaBins::default();
        let vfx = VfxEngine::new(cfg.clone());
        std::fs::create_dir_all(&cfg.output_dir)
            .map_err(|e| format!("Failed creating output dir: {e}"))?;

        let app_ref = &app;
        let progress_cb = move |fraction: f32, msg: &str| {
            let _ = app_ref.emit(
                "studio-progress",
                ProgressEventPayload {
                    job: "render".to_string(),
                    fraction,
                    message: msg.to_string(),
                },
            );
        };

        let mut last_out: Option<PathBuf> = None;

        for (vid_idx, vid_opt) in video_list.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Render cancelled by user.".to_string());
            }

            let mut item_settings = settings.clone();
            item_settings.input_video = vid_opt.clone();

            let (item_words, item_overrides): (Vec<WordTimestamp>, Vec<WordOverride>) =
                if is_batch || words.is_empty() {
                    if let Some(ref vp) = vid_opt {
                        progress_cb(
                            0.05,
                            &format!("Transcribing clip {}/{}...", vid_idx + 1, video_list.len()),
                        );
                        let mut w_cfg = WhisperConfig::default();
                        w_cfg.model_size = item_settings.whisper_model_size().to_string();
                        w_cfg.model_dir = cfg.whisper_model_dir.clone();
                        let cache = TranscriptCache::default();
                        let out = transcribe_media(Path::new(vp), &w_cfg, Some(&cache))
                            .map_err(|e| format!("Transcription failed: {e}"))?;
                        (out.words, Vec::new())
                    } else {
                        (words.clone(), overrides.clone())
                    }
                } else {
                    (words.clone(), overrides.clone())
                };

            let (canvas_w, canvas_h) = if let Some(ref vp) = vid_opt {
                let meta = probe_video_metadata(Path::new(vp))
                    .map_err(|e| format!("Failed probing video: {e}"))?;
                (meta.width.max(1), meta.height.max(1))
            } else {
                item_settings.audio_aspect.dimensions()
            };

            let mut choreographer = if !item_settings.multi_preset_pool.is_empty() {
                let mode: PresetChoreographyMode = item_settings
                    .multi_preset_mode
                    .parse()
                    .unwrap_or(PresetChoreographyMode::SinglePreset);
                Some(PresetChoreographer::new(
                    &item_settings.multi_preset_pool,
                    mode,
                    item_settings.multi_preset_lock_alignment,
                    item_settings.multi_preset_unified_zoom,
                    item_settings.clone(),
                    &cfg,
                ))
            } else {
                None
            };

            let chunks = split_words_into_chunks(
                &item_words,
                &item_overrides,
                &item_settings,
                choreographer.as_mut(),
            );

            let zoom_keyframes: Vec<ZoomKeyframe> =
                if item_settings.enable_dynamic_tracking || item_settings.enable_auto_zoom {
                    if let Some(ref vp) = vid_opt {
                        progress_cb(
                            0.12,
                            if item_settings.enable_dynamic_tracking {
                                "Analyzing continuous dynamic head tracking..."
                            } else {
                                "Analyzing face tracking for auto-zoom..."
                            },
                        );
                        let mut det_cfg = FaceDetectorConfig::default();
                        det_cfg.model_choice = item_settings.face_detector_model.clone();
                        det_cfg.yunet_model_path = Some(cfg.yunet_model_path());
                        compute_video_camera_keyframes(
                            Path::new(vp),
                            &item_settings,
                            &det_cfg,
                            canvas_w,
                            canvas_h,
                        )
                        .map_err(|e| format!("Face tracking failed: {e}"))?
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };

            progress_cb(0.22, "Rendering 3D caption overlays...");
            let mut overlays = build_vfx_overlays(&chunks, canvas_w, canvas_h, &item_settings, &vfx)
                .map_err(|e| format!("Overlay generation failed: {e}"))?;

            if !item_settings.motion_cues.is_empty() {
                let motion_cache = cfg.output_dir.join(".motion_cache");
                let mut motion_overlays = zetacap_media::bake_motion_cues_to_overlays(
                    &item_settings.motion_cues,
                    canvas_w,
                    canvas_h,
                    30.0,
                    &motion_cache,
                    Some(&progress_cb),
                )
                .map_err(|e| format!("Motion graphics bake failed: {e}"))?;
                overlays.append(&mut motion_overlays);
            }

            let stem = vid_opt
                .as_deref()
                .and_then(|p| Path::new(p).file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("zetacap_output");
            let ext = if item_settings.output_mode == OutputMode::TransparentMov {
                "mov"
            } else {
                "mp4"
            };
            let uid = &uuid::Uuid::new_v4().simple().to_string()[..6];
            let output_path = cfg
                .output_dir
                .join(format!("{stem}_captioned_{uid}.{ext}"));

            let req = RenderPipelineRequest {
                settings: &item_settings,
                app_config: &cfg,
                output_path: output_path.clone(),
                chunks: &chunks,
                overlays: &overlays,
                zoom_keyframes: &zoom_keyframes,
                color_grader: None,
                rotoscope: None,
                resample_filter: ResampleFilter::Bilinear,
                codec_preference: None,
                batch_size: 16,
                bins: bins.clone(),
                cancel: Arc::clone(&cancel),
                progress_cb: Some(&progress_cb),
            };

            let res =
                render_pipeline(req).map_err(|e| format!("Render pipeline failed: {e}"))?;
            last_out = Some(res.output_path);
        }

        last_out
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| "No output file was rendered.".to_string())
    })
    .await
    .map_err(|e| format!("Render panic: {e}"))?;

    clear_cancel_token(&state);
    res
}

#[tauri::command]
async fn compile_prep_videos_cmd(
    clips: Vec<PrepClipInput>,
    music_path: Option<String>,
    music_volume: f32,
    app: AppHandle,
    state: State<'_, TauriStudioState>,
) -> Result<String, String> {
    let cfg = state
        .app_config
        .lock()
        .map_err(|_| "Config mutex poisoned".to_string())?
        .clone();
    let cancel = new_cancel_token(&state);

    let res = tauri::async_runtime::spawn_blocking(move || {
        if clips.is_empty() {
            return Err("No clips to compile.".to_string());
        }
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "compile".to_string(),
                fraction: 0.2,
                message: "Compiling master sequence via FFmpeg...".to_string(),
            },
        );
        let segments: Vec<VideoSegmentConfig> = clips
            .into_iter()
            .map(|c| VideoSegmentConfig {
                path: PathBuf::from(c.path),
                start: c.start,
                end: c.end,
            })
            .collect();
        let mut opts = CompileOptions::new(segments);
        opts.music_path = music_path.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
        opts.music_volume = f64::from(music_volume);

        let out = compile_video_sync(&opts, &cfg, Some(&cancel), &MediaBins::default())
            .map_err(|e| format!("Compile failed: {e}"))?;
        let _ = app.emit(
            "studio-progress",
            ProgressEventPayload {
                job: "compile".to_string(),
                fraction: 1.0,
                message: "Master compilation complete.".to_string(),
            },
        );
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("Compile panic: {e}"))?;

    clear_cancel_token(&state);
    res
}

#[tauri::command]
fn cancel_active_job(state: State<'_, TauriStudioState>) {
    if let Ok(guard) = state.active_cancel.lock() {
        if let Some(ref flag) = *guard {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
fn open_folder_cmd(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpStatusDto {
    pub registered: bool,
    pub config_path: String,
    pub command: String,
}

fn claude_desktop_config_path() -> PathBuf {
    let appdata = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("AppData")
                .join("Roaming")
        });
    appdata.join("Claude").join("claude_desktop_config.json")
}

#[tauri::command]
fn check_claude_mcp_status_cmd() -> McpStatusDto {
    let cfg_path = claude_desktop_config_path();
    let cfg_str = cfg_path.to_string_lossy().into_owned();
    if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(cmd) = val
                .get("mcpServers")
                .and_then(|s| s.get("zetacap"))
                .and_then(|z| z.get("command"))
                .and_then(|c| c.as_str())
            {
                return McpStatusDto {
                    registered: true,
                    config_path: cfg_str,
                    command: cmd.to_string(),
                };
            }
        }
    }
    McpStatusDto {
        registered: false,
        config_path: cfg_str,
        command: String::new(),
    }
}

#[tauri::command]
fn register_claude_mcp_cmd() -> Result<McpStatusDto, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Failed getting exe: {e}"))?;
    let preferred_mcp_exe = exe
        .parent()
        .map(|d| d.join("zetacap.exe"))
        .filter(|p| p.is_file())
        .unwrap_or(exe);
    let exe_str = preferred_mcp_exe.to_string_lossy().into_owned();

    let cfg_path = claude_desktop_config_path();
    if let Some(parent) = cfg_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating Claude dir: {e}"))?;
    }
    let mut root: serde_json::Value = if cfg_path.is_file() {
        std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}))
    } else {
        serde_json::json!({})
    };
    if !root.is_object() {
        root = serde_json::json!({});
    }
    let mcp = root
        .as_object_mut()
        .unwrap()
        .entry("mcpServers")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(obj) = mcp.as_object_mut() {
        obj.insert(
            "zetacap".to_string(),
            serde_json::json!({
                "command": exe_str,
                "args": ["--mcp"]
            }),
        );
    }
    let formatted = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    std::fs::write(&cfg_path, formatted).map_err(|e| format!("Failed writing config: {e}"))?;

    Ok(McpStatusDto {
        registered: true,
        config_path: cfg_path.to_string_lossy().into_owned(),
        command: exe_str,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        if let Err(err) = zetacap_mcp::run_stdio_server() {
            eprintln!("[zetacap --mcp] error: {err}");
            std::process::exit(1);
        }
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(TauriStudioState::default())
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            list_presets,
            load_preset,
            save_preset,
            probe_video,
            render_style_preview_cmd,
            transcribe_video_cmd,
            analyze_face_tracking_cmd,
            check_silences_cmd,
            replace_words_cmd,
            render_final_video_cmd,
            compile_prep_videos_cmd,
            cancel_active_job,
            open_folder_cmd,
            check_claude_mcp_status_cmd,
            register_claude_mcp_cmd,
            get_gemini_api_key_status_cmd,
            save_gemini_api_key_cmd,
            check_local_whisper_status_cmd,
            download_local_whisper_cmd,
            import_custom_font_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ZetaCap Studio Tauri application");
}
