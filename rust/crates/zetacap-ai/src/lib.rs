//! AI face detection, auto-zoom camera choreography, continuous head tracking,
//! and Whisper word-level transcription + caching for ZetaCap Studio.

pub mod auto_zoom;
pub mod error;
pub mod face;
pub mod gemini_transcribe;
pub mod whisper;

pub use auto_zoom::{
    build_dynamic_tracking_schedule, choreograph_auto_zoom, choreograph_auto_zoom_with_params,
    compute_video_camera_keyframes, evaluate_zoom_curve, evaluate_zoom_triggers,
    gaussian_smooth_1d, lock_zoom_anchors, transition_params_for_style, AutoZoomSchedule,
    CameraPose, CropRect, DynamicTrackingPoint, DynamicTrackingSchedule, FaceInterval,
    FrameFaceSample, ZoomTransition, ZoomTriggerMode,
};
pub use error::{AiError, Result};
pub use face::{
    decode_yunet_outputs, detect_dynamic_face_samples, detect_face_centers_for_intervals,
    detect_face_centers_on_frames, extract_frame_rgb_at, nms_detections, preprocess_yunet_bgr_nchw,
    probe_video_metadata, DetectorBackendKind, FaceBoundingBox, FaceDetection, FaceDetector,
    FaceDetectorConfig, FaceLandmarks, PureRustFaceDetector, YuNetDetector, YuNetPreparedInput,
    YuNetRawOutputs, YUNET_INPUT_SIZE, YUNET_STRIDES,
};
pub use gemini_transcribe::{parse_gemini_word_timestamps, transcribe_with_gemini};
pub use whisper::{
    download_whisper_model, ensure_local_whisper_ready, ensure_whisper_cpp_cli,
    extract_audio_wav_16k, inspect_local_whisper_status, normalize_whisper_model_name,
    parse_whisper_json_words, transcribe_media, whisper_model_download_url, LocalWhisperStatus,
    TranscriptCache, TranscriptCacheEntry, TranscriptRectificationRecord, TranscriptionOutput,
    WhisperBackendKind, WhisperConfig,
};
pub use zetacap_core;
