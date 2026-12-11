use crate::error::{MediaError, Result};
use crate::process::{configure_command, MediaBins};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::{Command, Stdio};

/// Complete metadata probed from a media file via `ffprobe`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoMetadata {
    /// Display width in pixels (accounts for display matrix / rotation).
    pub width: u32,
    /// Display height in pixels (accounts for display matrix / rotation).
    pub height: u32,
    /// Coded stream width before rotation.
    pub raw_width: u32,
    /// Coded stream height before rotation.
    pub raw_height: u32,
    /// Stream display rotation in degrees (e.g., 0, 90, -90, 180, 270).
    pub rotation: i32,
    /// Frame rate in frames per second.
    pub fps: f64,
    /// Total duration in seconds.
    pub duration: f64,
    /// Estimated or reported total video frame count.
    pub frame_count: u64,
    /// Whether the media contains a video stream.
    pub has_video: bool,
    /// Whether the media contains an audio stream.
    pub has_audio: bool,
    /// Video codec name if present (e.g. `"h264"`).
    pub video_codec: Option<String>,
    /// Audio codec name if present (e.g. `"aac"`).
    pub audio_codec: Option<String>,
    /// Audio sample rate in Hz if present.
    pub audio_sample_rate: Option<u32>,
    /// Audio channel count if present.
    pub audio_channels: Option<u16>,
}

impl Default for VideoMetadata {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            raw_width: 0,
            raw_height: 0,
            rotation: 0,
            fps: 30.0,
            duration: 0.0,
            frame_count: 0,
            has_video: false,
            has_audio: false,
            video_codec: None,
            audio_codec: None,
            audio_sample_rate: None,
            audio_channels: None,
        }
    }
}

/// Probes video/audio metadata using the default `ffprobe` in `PATH`.
pub fn probe_video_metadata(path: &Path) -> Result<VideoMetadata> {
    probe_video_metadata_with_bins(path, &MediaBins::default())
}

/// Probes video/audio metadata using explicit `MediaBins`.
pub fn probe_video_metadata_with_bins(path: &Path, bins: &MediaBins) -> Result<VideoMetadata> {
    if !path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "media file does not exist: {}",
            path.display()
        )));
    }

    let mut cmd = Command::new(&bins.ffprobe);
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        MediaError::FfprobeFailed(format!("failed to invoke '{}': {e}", bins.ffprobe))
    })?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(MediaError::FfprobeFailed(format!(
            "ffprobe failed for '{}': {stderr}",
            path.display()
        )));
    }

    let json_str = String::from_utf8_lossy(&out.stdout);
    parse_ffprobe_json(&json_str)
}

/// Parses an FFprobe JSON payload (`-show_format -show_streams`) into `VideoMetadata`.
pub fn parse_ffprobe_json(json_str: &str) -> Result<VideoMetadata> {
    let root: serde_json::Value = serde_json::from_str(json_str)?;
    let streams = root
        .get("streams")
        .and_then(|v| v.as_array())
        .ok_or_else(|| MediaError::FfprobeFailed("missing 'streams' array in ffprobe output".into()))?;

    let format_dur = root
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(parse_json_f64);

    let mut meta = VideoMetadata::default();
    let mut video_stream_dur: Option<f64> = None;
    let mut audio_stream_dur: Option<f64> = None;
    let mut nb_frames_opt: Option<u64> = None;

    for stream in streams {
        let codec_type = stream
            .get("codec_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        if codec_type == "video" && !meta.has_video {
            meta.has_video = true;
            meta.video_codec = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            let raw_w = stream
                .get("width")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            let raw_h = stream
                .get("height")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            meta.raw_width = raw_w;
            meta.raw_height = raw_h;

            let rotation = extract_stream_rotation(stream);
            meta.rotation = rotation;
            if is_quarter_turn(rotation) {
                meta.width = raw_h;
                meta.height = raw_w;
            } else {
                meta.width = raw_w;
                meta.height = raw_h;
            }

            let avg_fps = stream
                .get("avg_frame_rate")
                .and_then(|v| v.as_str())
                .and_then(parse_fraction_fps);
            let r_fps = stream
                .get("r_frame_rate")
                .and_then(|v| v.as_str())
                .and_then(parse_fraction_fps);
            meta.fps = avg_fps
                .or(r_fps)
                .filter(|f| *f > 0.0 && f.is_finite())
                .unwrap_or(30.0);

            video_stream_dur = stream.get("duration").and_then(parse_json_f64);
            nb_frames_opt = stream
                .get("nb_frames")
                .and_then(parse_json_u64);
        } else if codec_type == "audio" && !meta.has_audio {
            meta.has_audio = true;
            meta.audio_codec = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            meta.audio_sample_rate = stream
                .get("sample_rate")
                .and_then(parse_json_u64)
                .map(|v| v as u32);
            meta.audio_channels = stream
                .get("channels")
                .and_then(|v| v.as_u64())
                .map(|v| v as u16);
            audio_stream_dur = stream.get("duration").and_then(parse_json_f64);
        }
    }

    let duration = format_dur
        .or(video_stream_dur)
        .or(audio_stream_dur)
        .or_else(|| {
            nb_frames_opt.map(|n| {
                if meta.fps > 0.0 {
                    n as f64 / meta.fps
                } else {
                    0.0
                }
            })
        })
        .unwrap_or(0.0)
        .max(0.0);

    meta.duration = duration;
    meta.frame_count = nb_frames_opt.unwrap_or_else(|| {
        if meta.has_video && duration > 0.0 && meta.fps > 0.0 {
            (duration * meta.fps).round().max(1.0) as u64
        } else {
            0
        }
    });

    Ok(meta)
}

fn is_quarter_turn(rot: i32) -> bool {
    let norm = ((rot % 360) + 360) % 360;
    norm == 90 || norm == 270
}

fn extract_stream_rotation(stream: &serde_json::Value) -> i32 {
    if let Some(side_data) = stream.get("side_data_list").and_then(|v| v.as_array()) {
        for item in side_data {
            if let Some(rot) = item.get("rotation").and_then(parse_json_f64) {
                return rot.round() as i32;
            }
        }
    }
    if let Some(rot) = stream
        .get("tags")
        .and_then(|t| t.get("rotate"))
        .and_then(parse_json_f64)
    {
        return rot.round() as i32;
    }
    0
}

/// Parses an FFprobe fraction string like `"30000/1001"` or `"30/1"` into `f64`.
pub fn parse_fraction_fps(s: &str) -> Option<f64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num: f64 = num_s.trim().parse().ok()?;
        let den: f64 = den_s.trim().parse().ok()?;
        if den > 0.0 && num > 0.0 {
            Some(num / den)
        } else {
            None
        }
    } else {
        let val: f64 = trimmed.parse().ok()?;
        if val > 0.0 {
            Some(val)
        } else {
            None
        }
    }
}

fn parse_json_f64(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn parse_json_u64(v: &serde_json::Value) -> Option<u64> {
    match v {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}
