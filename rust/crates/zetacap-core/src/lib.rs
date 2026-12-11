//! Core domain models, configuration, caption formatting, preset choreography, and silence detection
//! for ZetaCap Studio.

pub mod caption;
pub mod config;
pub mod error;
pub mod preset;
pub mod silence;
pub mod types;

pub use caption::{
    apply_word_overrides, apply_word_replacements, format_caption_text, format_chunk_lines,
    format_timestamp, format_words_into_caption_chunks, normalize_token, split_words_into_chunks,
    WordReplacementResult,
};
pub use config::{AppConfig, BUILTIN_FONTS};
pub use error::{CoreError, Result};
pub use preset::{
    get_installed_presets, load_preset_data, load_preset_file, resolve_preset_path,
    save_preset_json, save_zeta_bundle, LoadedPreset, PresetChoreographer, PresetChoreographyMode,
    PresetEnvelope, PresetFormat, PresetInfo,
};
pub use silence::{
    get_volume_segments, get_volume_segments_with_bins, invert_silences_to_sound_segments,
    parse_duration_from_ffmpeg_stderr, parse_silencedetect_stderr, probe_duration_ffprobe,
    probe_duration_with_bin, AudioSegment, SilenceConfig, SilenceInterval,
};
pub use types::{
    AudioAspectRatio, CaptionChunk, CaptionLine, ColorGradeStyle, LinesMode, MotionCue,
    MultiFontMode, OutputMode, RenderSettings, RotoscopeWordMode, SfxConfig, SfxTriggerMode,
    Sheen3dScope, TextAnimationStyle, TrackingMode, TranscriptionBackend, VerticalAlignment,
    WordOverride, WordTimestamp, ZoomEasing, ZoomKeyframe,
};
