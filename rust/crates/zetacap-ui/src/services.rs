//! Service bridge connecting `zetacap-ui` to `zetacap-core`, `zetacap-vfx`,
//! `zetacap-media`, `zetacap-ai`, and `zetacap-mcp`.

use image::RgbaImage;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zetacap_ai::{
    compute_video_camera_keyframes, transcribe_media, FaceDetectorConfig, TranscriptCache,
    WhisperConfig,
};
use zetacap_core::{
    get_volume_segments, probe_duration_ffprobe, split_words_into_chunks, AppConfig, AudioSegment,
    ColorGradeStyle, OutputMode, PresetChoreographer, PresetChoreographyMode, RenderSettings,
    WordOverride, WordTimestamp, ZoomKeyframe,
};
use zetacap_media::{
    build_vfx_overlays, compile_video_sync, extract_frame_at, probe_video_metadata,
    render_pipeline, CompileOptions, MediaBins, RenderPipelineRequest, ResampleFilter,
    VideoSegmentConfig,
};
use zetacap_vfx::{StylePreviewRequest, VfxEngine};

/// Output produced by rendering a live style preview frame.
#[derive(Debug, Clone)]
pub struct PreviewRenderOutput {
    pub rgba: RgbaImage,
    pub caption_summary: String,
    pub video_duration_sec: Option<f64>,
}

/// Launches the headless MCP stdio JSON-RPC 2.0 server (`--mcp` flag).
pub fn run_mcp_server() -> Result<(), String> {
    zetacap_mcp::run_stdio_server().map_err(|e| e.to_string())
}

/// Probes media duration via `zetacap-media` (`ffprobe`) with `zetacap-core` fallback.
pub fn probe_video_duration(path: &Path) -> Option<f64> {
    probe_video_metadata(path)
        .ok()
        .map(|m| m.duration)
        .filter(|d| *d > 0.0)
        .or_else(|| probe_duration_ffprobe(path).ok().filter(|d| *d > 0.0))
}

/// Renders a live style preview frame (`zetacap-media` frame extraction + `zetacap-vfx` 3D typography & LUT).
pub fn render_style_preview(
    settings: &RenderSettings,
    words: &[WordTimestamp],
    overrides: &[WordOverride],
    timestamp_sec: f64,
    show_raw_video: bool,
    app_config: &AppConfig,
) -> Result<PreviewRenderOutput, String> {
    let first_video = settings
        .input_video
        .as_deref()
        .and_then(|s| s.split(';').map(str::trim).find(|p| !p.is_empty()))
        .map(PathBuf::from)
        .filter(|p| p.is_file());

    let bins = MediaBins::default();
    let mut video_duration_sec = None;
    let extracted_frame = if let Some(ref vpath) = first_video {
        if let Ok(meta) = probe_video_metadata(vpath) {
            if meta.duration > 0.0 {
                video_duration_sec = Some(meta.duration);
            }
        }
        extract_frame_at(vpath, timestamp_sec.max(0.0), &bins).ok()
    } else {
        None
    };

    let (canvas_w, canvas_h) = if let Some(ref bg) = extracted_frame {
        bg.dimensions()
    } else {
        settings.audio_aspect.dimensions()
    };

    let caption_summary = summarize_active_chunk(settings, words, overrides, timestamp_sec, app_config);

    if show_raw_video {
        let rgba = extracted_frame.unwrap_or_else(|| {
            RgbaImage::from_pixel(canvas_w.max(1), canvas_h.max(1), image::Rgba([15, 23, 42, 255]))
        });
        return Ok(PreviewRenderOutput {
            rgba,
            caption_summary,
            video_duration_sec,
        });
    }

    let engine = VfxEngine::new(app_config.clone());
    let req = StylePreviewRequest {
        background_frame: extracted_frame.as_ref(),
        canvas_size: Some((canvas_w, canvas_h)),
        words,
        overrides,
        preview_timestamp: timestamp_sec,
        settings,
        apply_color_grade: settings.color_grade_style != ColorGradeStyle::None,
        output_path: None,
    };

    let rgba = engine
        .generate_preview_image(&req)
        .map_err(|e| format!("VFX preview error: {e}"))?;

    Ok(PreviewRenderOutput {
        rgba,
        caption_summary,
        video_duration_sec,
    })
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

    let chunks = split_words_into_chunks(src_words, eff_overrides, settings, choreographer.as_mut());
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

/// Runs Whisper transcription via `zetacap-ai` on a background thread.
pub fn transcribe_video(
    video_path: &Path,
    model_size: &str,
    app_config: &AppConfig,
    progress: &(dyn Fn(f32, &str) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<Vec<WordTimestamp>, String> {
    if !video_path.is_file() {
        return Err(format!("Video file not found: {}", video_path.display()));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Transcription cancelled by user.".to_string());
    }
    progress(
        0.15,
        &format!("Transcribing with Whisper '{model_size}'..."),
    );

    let mut cfg = WhisperConfig::default();
    cfg.model_size = model_size.to_string();
    cfg.model_dir = app_config.whisper_model_dir.clone();

    let cache = TranscriptCache::default();
    let out = transcribe_media(video_path, &cfg, Some(&cache))
        .map_err(|e| format!("Transcription failed: {e}"))?;

    if cancel.load(Ordering::Relaxed) {
        return Err("Transcription cancelled by user.".to_string());
    }
    progress(1.0, "Transcription complete.");
    Ok(out.words)
}

/// Runs face tracking / auto-zoom keyframe analysis via `zetacap-ai`.
pub fn analyze_face_tracking(
    video_path: &Path,
    settings: &RenderSettings,
    app_config: &AppConfig,
    progress: &(dyn Fn(f32, &str) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<Vec<ZoomKeyframe>, String> {
    if !video_path.is_file() {
        return Err(format!("Video file not found: {}", video_path.display()));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Face tracking cancelled by user.".to_string());
    }
    progress(0.15, "Probing video metadata...");
    let meta = probe_video_metadata(video_path).map_err(|e| format!("Probe failed: {e}"))?;
    let cw = meta.width.max(1);
    let ch = meta.height.max(1);

    progress(0.45, if settings.enable_dynamic_tracking {
        "Tracking head & roll motion per frame..."
    } else {
        "Detecting faces across intervals..."
    });

    let mut det_cfg = FaceDetectorConfig::default();
    det_cfg.model_choice = settings.face_detector_model.clone();
    det_cfg.yunet_model_path = Some(app_config.yunet_model_path());

    let keyframes = compute_video_camera_keyframes(video_path, settings, &det_cfg, cw, ch)
        .map_err(|e| format!("Face tracking failed: {e}"))?;

    if cancel.load(Ordering::Relaxed) {
        return Err("Face tracking cancelled by user.".to_string());
    }
    progress(1.0, "Face tracking complete.");
    Ok(keyframes)
}

/// Runs silence detection via `zetacap-core` (`ffmpeg -af silencedetect`) or AI word-based speech segments.
pub fn check_silences(
    video_path: &Path,
    podcast_mode: bool,
    aggression_db: i32,
    app_config: &AppConfig,
) -> Result<Vec<AudioSegment>, String> {
    if !video_path.is_file() {
        return Err(format!("Video file not found: {}", video_path.display()));
    }
    if !podcast_mode {
        return get_volume_segments(video_path, aggression_db, 0.5)
            .map_err(|e| format!("Silence check failed: {e}"));
    }

    // Podcast mode: Whisper word timestamps -> padded speech segments
    let mut w_cfg = WhisperConfig::default();
    w_cfg.model_size = "tiny".to_string();
    w_cfg.model_dir = app_config.whisper_model_dir.clone();
    let cache = TranscriptCache::default();
    let out = transcribe_media(video_path, &w_cfg, Some(&cache))
        .map_err(|e| format!("Podcast silence AI transcription failed: {e}"))?;

    Ok(words_to_speech_segments(&out.words, 0.3, out.duration_sec))
}

/// Converts Whisper word timestamps into merged speech `AudioSegment`s with `padding` seconds.
pub fn words_to_speech_segments(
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

/// Runs the final video render pipeline (`zetacap-media` + `zetacap-vfx` + `zetacap-ai`),
/// supporting single or semicolon-separated batch videos.
pub fn render_final_video(
    settings: &RenderSettings,
    words: &[WordTimestamp],
    overrides: &[WordOverride],
    app_config: &AppConfig,
    progress: &(dyn Fn(f32, &str) + Send + Sync),
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Render cancelled by user.".to_string());
    }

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
    let vfx = VfxEngine::new(app_config.clone());
    std::fs::create_dir_all(&app_config.output_dir)
        .map_err(|e| format!("Failed creating output dir: {e}"))?;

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
                    progress(0.05, &format!("Transcribing video {}/{}...", vid_idx + 1, video_list.len()));
                    let w = transcribe_video(
                        Path::new(vp),
                        item_settings.whisper_model_size(),
                        app_config,
                        progress,
                        cancel,
                    )?;
                    (w, Vec::new())
                } else {
                    (words.to_vec(), overrides.to_vec())
                }
            } else {
                (words.to_vec(), overrides.to_vec())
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
                app_config,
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

        let zoom_keyframes = if item_settings.enable_dynamic_tracking || item_settings.enable_auto_zoom {
            if let Some(ref vp) = vid_opt {
                progress(
                    0.12,
                    if item_settings.enable_dynamic_tracking {
                        "Analyzing continuous dynamic head tracking..."
                    } else {
                        "Analyzing face tracking for auto-zoom..."
                    },
                );
                analyze_face_tracking(Path::new(vp), &item_settings, app_config, progress, cancel)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        progress(0.20, "Rendering 3D caption overlays...");
        let mut overlays = build_vfx_overlays(&chunks, canvas_w, canvas_h, &item_settings, &vfx)
            .map_err(|e| format!("Overlay generation failed: {e}"))?;

        if !item_settings.motion_cues.is_empty() {
            let motion_cache = app_config.output_dir.join(".motion_cache");
            let mut motion_overlays = zetacap_media::bake_motion_cues_to_overlays(
                &item_settings.motion_cues,
                canvas_w,
                canvas_h,
                30.0,
                &motion_cache,
                Some(progress),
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
        let output_path = app_config
            .output_dir
            .join(format!("{stem}_captioned_{uid}.{ext}"));

        let req = RenderPipelineRequest {
            settings: &item_settings,
            app_config,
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
            cancel: Arc::clone(cancel),
            progress_cb: Some(progress),
        };

        let res = render_pipeline(req).map_err(|e| format!("Render pipeline failed: {e}"))?;
        last_out = Some(res.output_path);
    }

    last_out.ok_or_else(|| "No output file was rendered.".to_string())
}

/// Compiles trimmed Prep Studio clips and optional background music via `zetacap-media`.
pub fn compile_prep_videos(
    clips: &[(PathBuf, f64, f64)],
    music_path: Option<&Path>,
    music_volume: f32,
    app_config: &AppConfig,
    progress: &(dyn Fn(f32, &str) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    if clips.is_empty() {
        return Err("No clips to compile.".to_string());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Compile cancelled by user.".to_string());
    }
    progress(0.15, "Compiling master video with FFmpeg...");
    let segments = clips
        .iter()
        .map(|(p, s, e)| VideoSegmentConfig {
            path: p.clone(),
            start: *s,
            end: *e,
        })
        .collect();
    let mut opts = CompileOptions::new(segments);
    opts.music_path = music_path.map(Path::to_path_buf);
    opts.music_volume = f64::from(music_volume);

    let out = compile_video_sync(&opts, app_config, Some(cancel), &MediaBins::default())
        .map_err(|e| format!("Compile failed: {e}"))?;
    progress(1.0, "Compile complete.");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_to_speech_segments_merges_overlapping_windows() {
        let words = vec![
            WordTimestamp::new(0, "Hello", 1.0, 1.2),
            WordTimestamp::new(1, "world", 1.5, 1.8),
            WordTimestamp::new(2, "again", 4.0, 4.3),
        ];
        let segs = words_to_speech_segments(&words, 0.3, 10.0);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start - 0.7).abs() < 1e-6);
        assert!((segs[0].end - 2.1).abs() < 1e-6);
        assert!((segs[1].start - 3.7).abs() < 1e-6);
        assert!((segs[1].end - 4.6).abs() < 1e-6);
    }

    #[test]
    fn live_style_preview_renders_rgba_via_zetacap_vfx() {
        let mut cfg = AppConfig::default();
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let root = manifest
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .expect("workspace root");
        cfg.presets_dir = root.join("presets");

        let mut settings = RenderSettings::default();
        settings.font_size = 72;
        settings.bottom_font_size = 72;

        let out = render_style_preview(&settings, &[], &[], 0.0, false, &cfg)
            .expect("style preview render should succeed");
        assert_eq!(out.rgba.dimensions(), (1080, 1920));
        assert!(!out.caption_summary.is_empty());
    }
}
