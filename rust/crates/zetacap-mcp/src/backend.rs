//! Execution backend decoupling MCP protocol/orchestration from native media/AI engines.

use crate::error::{McpError, Result};
use crate::logging;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use zetacap_ai::{
    choreograph_auto_zoom, compute_video_camera_keyframes, detect_face_centers_for_intervals,
    transcribe_media, FaceDetectorConfig, FaceInterval, WhisperConfig,
};
use zetacap_core::{
    probe_duration_ffprobe, split_words_into_chunks, AppConfig, OutputMode, PresetChoreographer,
    PresetChoreographyMode, RenderSettings, WordTimestamp, ZoomKeyframe,
};
use zetacap_media::{
    build_vfx_overlays, canvas_dimensions_for_aspect, compile_video_sync, probe_video_metadata,
    render_pipeline, CompileOptions, MediaBins, RenderPipelineRequest, ResampleFilter,
    VideoSegmentConfig,
};
use zetacap_vfx::VfxEngine;

pub type ProgressCallback = Arc<dyn Fn(f64, &str) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompileSegment {
    pub path: String,
    pub start: f64,
    #[serde(default)]
    pub end: f64,
}

#[derive(Clone)]
pub struct RenderRequest {
    pub settings: RenderSettings,
    pub cached_words: Option<Vec<WordTimestamp>>,
    pub transcription_model: String,
    pub progress: Option<ProgressCallback>,
}

/// Pluggable execution backend for transcription, probing, rendering, and video compilation.
pub trait McpBackend: Send + Sync {
    fn probe_duration(&self, video_path: &Path) -> Result<f64>;
    fn transcribe(&self, video_path: &Path, model: &str) -> Result<Vec<WordTimestamp>>;
    fn render_video(&self, req: RenderRequest) -> Result<PathBuf>;
    fn compile_videos(
        &self,
        segments: &[CompileSegment],
        music_path: Option<&Path>,
        music_volume: f64,
        config: &AppConfig,
    ) -> Result<PathBuf>;
}

/// Native Rust backend powered by `zetacap-core`, `zetacap-ai`, `zetacap-vfx`, and `zetacap-media`.
#[derive(Debug, Clone)]
pub struct NativeStudioBackend {
    app_config: AppConfig,
}

impl Default for NativeStudioBackend {
    fn default() -> Self {
        Self {
            app_config: AppConfig::load(),
        }
    }
}

impl NativeStudioBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_app_config(app_config: AppConfig) -> Self {
        Self { app_config }
    }

    fn build_zoom_keyframes(
        &self,
        video_path: Option<&Path>,
        settings: &RenderSettings,
        chunks: &[zetacap_core::CaptionChunk],
        canvas_w: u32,
        canvas_h: u32,
    ) -> Vec<ZoomKeyframe> {
        let Some(vp) = video_path.filter(|p| p.is_file()) else {
            return Vec::new();
        };

        let det_cfg = FaceDetectorConfig {
            model_choice: settings.face_detector_model.clone(),
            yunet_model_path: Some(self.app_config.yunet_model_path()),
            ..FaceDetectorConfig::default()
        };

        if settings.enable_dynamic_tracking {
            match compute_video_camera_keyframes(vp, settings, &det_cfg, canvas_w, canvas_h) {
                Ok(kfs) => return kfs,
                Err(e) => {
                    logging::warn(format!("Dynamic face tracking skipped: {e}"));
                }
            }
        }

        if settings.enable_auto_zoom && !chunks.is_empty() {
            let mut intervals = FaceInterval::from_chunks(chunks, canvas_w, canvas_h);
            if let Err(e) =
                detect_face_centers_for_intervals(vp, &mut intervals, &det_cfg, canvas_w, canvas_h)
            {
                logging::warn(format!("Face center detection fallback to frame center: {e}"));
            }
            let sched = choreograph_auto_zoom(&mut intervals, settings, canvas_w, canvas_h);
            return sched.keyframes;
        }

        Vec::new()
    }
}

impl McpBackend for NativeStudioBackend {
    fn probe_duration(&self, video_path: &Path) -> Result<f64> {
        if let Ok(meta) = probe_video_metadata(video_path) {
            if meta.duration > 0.0 {
                return Ok(meta.duration);
            }
        }
        match probe_duration_ffprobe(video_path) {
            Ok(d) => Ok(d),
            Err(e) => {
                logging::warn(format!("ffprobe duration fallback to 0.0: {e}"));
                Ok(0.0)
            }
        }
    }

    fn transcribe(&self, video_path: &Path, model: &str) -> Result<Vec<WordTimestamp>> {
        let mut cfg = WhisperConfig::default();
        cfg.model_size = model.to_string();
        cfg.model_dir = self.app_config.whisper_model_dir.clone();
        cfg.use_cache = false;
        cfg.force_retranscribe = true;

        let out = transcribe_media(video_path, &cfg, None)
            .map_err(|e| McpError::ToolExecution(format!("Whisper transcription failed: {e}")))?;
        Ok(out.words)
    }

    fn render_video(&self, req: RenderRequest) -> Result<PathBuf> {
        let emit = |pct: f64, msg: &str| {
            if let Some(ref cb) = req.progress {
                cb(pct, msg);
            }
        };

        let video_path = req
            .settings
            .input_video
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_file());
        let audio_path = req
            .settings
            .input_audio
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_file());
        let media_path = video_path.or(audio_path).ok_or_else(|| {
            McpError::InvalidParams(
                "render_captions_video requires an existing input video or audio file".to_string(),
            )
        })?;

        emit(0.05, "Probing media metadata...");
        let (canvas_w, canvas_h) = match video_path {
            Some(vp) => {
                let meta = probe_video_metadata(vp).map_err(|e| {
                    McpError::ToolExecution(format!("Failed to probe video metadata: {e}"))
                })?;
                (meta.width.max(2), meta.height.max(2))
            }
            None => canvas_dimensions_for_aspect(req.settings.audio_aspect),
        };

        let words = match req.cached_words {
            Some(w) if !w.is_empty() => w,
            _ => {
                emit(0.10, "Transcribing audio with Whisper...");
                self.transcribe(media_path, &req.transcription_model)?
            }
        };

        emit(0.18, "Choreographing presets and caption chunks...");
        let choreo_mode = req
            .settings
            .multi_preset_mode
            .parse()
            .unwrap_or(PresetChoreographyMode::SinglePreset);
        let mut choreographer = if !req.settings.multi_preset_pool.is_empty() {
            Some(PresetChoreographer::new(
                &req.settings.multi_preset_pool,
                choreo_mode,
                req.settings.multi_preset_lock_alignment,
                req.settings.multi_preset_unified_zoom,
                req.settings.clone(),
                &self.app_config,
            ))
        } else {
            None
        };

        let chunks = split_words_into_chunks(&words, &[], &req.settings, choreographer.as_mut());

        emit(0.22, "Rendering 3D caption typography layers...");
        let vfx = VfxEngine::new(self.app_config.clone());
        let mut overlays = build_vfx_overlays(&chunks, canvas_w, canvas_h, &req.settings, &vfx)
            .map_err(|e| McpError::ToolExecution(format!("VFX overlay error: {e}")))?;

        if !req.settings.motion_cues.is_empty() {
            emit(0.26, "Baking /cinetic motion graphics overlays...");
            let motion_cache = self.app_config.output_dir.join(".motion_cache");
            let mut motion_overlays = zetacap_media::bake_motion_cues_to_overlays(
                &req.settings.motion_cues,
                canvas_w,
                canvas_h,
                30.0,
                &motion_cache,
                None,
            )
            .map_err(|e| McpError::ToolExecution(format!("Motion graphics bake error: {e}")))?;
            overlays.append(&mut motion_overlays);
        }

        let zoom_keyframes =
            self.build_zoom_keyframes(video_path, &req.settings, &chunks, canvas_w, canvas_h);

        std::fs::create_dir_all(&self.app_config.output_dir)?;
        let stem = media_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("captioned");
        let ext = if req.settings.output_mode == OutputMode::TransparentMov {
            "mov"
        } else {
            "mp4"
        };
        let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let output_path = self
            .app_config
            .output_dir
            .join(format!("zetacap_{stem}_{short_id}.{ext}"));

        let cancel = Arc::new(AtomicBool::new(false));
        let progress_bridge: Option<Box<dyn Fn(f32, &str) + Send + Sync>> =
            req.progress.as_ref().map(|cb| {
                let cb_clone = Arc::clone(cb);
                Box::new(move |pct: f32, msg: &str| {
                    let mapped = 0.25 + (pct as f64).clamp(0.0, 1.0) * 0.75;
                    cb_clone(mapped, msg);
                }) as Box<dyn Fn(f32, &str) + Send + Sync>
            });

        let pipeline_req = RenderPipelineRequest {
            settings: &req.settings,
            app_config: &self.app_config,
            output_path,
            chunks: &chunks,
            overlays: &overlays,
            zoom_keyframes: &zoom_keyframes,
            color_grader: None,
            rotoscope: None,
            resample_filter: ResampleFilter::Bilinear,
            codec_preference: None,
            batch_size: 8,
            bins: MediaBins::default(),
            cancel,
            progress_cb: progress_bridge.as_deref(),
        };

        let result = render_pipeline(pipeline_req)
            .map_err(|e| McpError::ToolExecution(format!("Media render pipeline failed: {e}")))?;

        Ok(result.output_path)
    }

    fn compile_videos(
        &self,
        segments: &[CompileSegment],
        music_path: Option<&Path>,
        music_volume: f64,
        config: &AppConfig,
    ) -> Result<PathBuf> {
        if segments.is_empty() {
            return Err(McpError::InvalidParams(
                "No active segments to compile.".to_string(),
            ));
        }
        let segs: Vec<VideoSegmentConfig> = segments
            .iter()
            .map(|s| VideoSegmentConfig {
                path: PathBuf::from(&s.path),
                start: s.start,
                end: s.end,
            })
            .collect();

        let mut opts = CompileOptions::new(segs);
        opts.music_path = music_path.map(Path::to_path_buf);
        opts.music_volume = music_volume;

        compile_video_sync(&opts, config, None, &MediaBins::default())
            .map_err(|e| McpError::ToolExecution(format!("Compile failed: {e}")))
    }
}
