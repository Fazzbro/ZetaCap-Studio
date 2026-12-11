//! Zero-overhead FFmpeg decode/composite/encode media pipeline for ZetaCap Studio.

pub mod audio;
pub mod compile;
pub mod compositor;
pub mod decode;
pub mod encoder;
pub mod error;
pub mod motion_overlay;
pub mod probe;
pub mod process;
pub mod transform;

pub use audio::{
    compute_sfx_events, decode_audio_f32_stereo, mix_audio_with_sfx_to_wav, resolve_sfx_path,
    SfxEvent,
};
pub use compile::{
    build_compile_plan, compile_video_sync, CompileFfmpegPlan, CompileOptions, VideoSegmentConfig,
};
pub use compositor::{
    alpha_composite_rgba_onto, apply_classic_wipe_rgba, build_vfx_overlays,
    composite_rotoscope_foreground, compose_single_frame, render_pipeline, smooth_spring,
    CaptionLayerSource, FrameColorGrader, LayerPlacement, NoColorGrade, NoRotoscope,
    RenderPipelineRequest, RenderPipelineResult, RotoscopeMaskFrame, RotoscopeMaskProvider,
    TimedOverlay, VfxColorGrader,
};
pub use decode::{
    canvas_dimensions_for_aspect, extract_frame_at, generate_green_screen_frame,
    generate_green_screen_rgb24, generate_solid_canvas_frame, DecodeConfig, PixelFormat,
    VideoFrameDecoder,
};
pub use encoder::{output_file_ready, EncodeConfig, VideoCodecPreference, VideoPipeEncoder};
pub use error::{MediaError, Result};
pub use motion_overlay::{bake_motion_cues_to_overlays, cue_cache_key};
pub use probe::{
    parse_ffprobe_json, parse_fraction_fps, probe_video_metadata, probe_video_metadata_with_bins,
    VideoMetadata,
};
pub use process::{configure_command, extract_audio_wav, has_executable_ffmpeg, is_nvenc_available, MediaBins};
pub use transform::{
    apply_camera_transform_rgba, evaluate_zoom_keyframes, CameraFrameTransform, ResampleFilter,
};

pub use zetacap_core;
pub use zetacap_vfx;
