use crate::error::{MediaError, Result};
use crate::probe::{probe_video_metadata_with_bins, VideoMetadata};
use crate::process::{configure_command, MediaBins};
use image::RgbaImage;
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use zetacap_core::AudioAspectRatio;

/// Pixel layout for raw FFmpeg pipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PixelFormat {
    Rgb24,
    #[default]
    Rgba32,
}

impl PixelFormat {
    pub fn ffmpeg_name(&self) -> &'static str {
        match self {
            Self::Rgb24 => "rgb24",
            Self::Rgba32 => "rgba",
        }
    }

    pub fn bytes_per_pixel(&self) -> usize {
        match self {
            Self::Rgb24 => 3,
            Self::Rgba32 => 4,
        }
    }
}

/// Options controlling `VideoFrameDecoder` raw pipe output.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodeConfig {
    pub pix_fmt: PixelFormat,
    pub target_size: Option<(u32, u32)>,
    pub target_fps: Option<f64>,
    pub start_sec: Option<f64>,
    pub duration_sec: Option<f64>,
}

impl Default for DecodeConfig {
    fn default() -> Self {
        Self {
            pix_fmt: PixelFormat::Rgba32,
            target_size: None,
            target_fps: None,
            start_sec: None,
            duration_sec: None,
        }
    }
}

/// Streaming zero-overhead raw frame decoder backed by an `ffmpeg` stdout pipe.
///
/// FFmpeg automatically applies stream display rotation so output frame dimensions
/// match `VideoMetadata::width` and `VideoMetadata::height` (unless overridden by `target_size`).
pub struct VideoFrameDecoder {
    child: Child,
    reader: BufReader<ChildStdout>,
    width: u32,
    height: u32,
    fps: f64,
    pix_fmt: PixelFormat,
    frame_byte_len: usize,
    frames_decoded: u64,
    finished: bool,
}

impl VideoFrameDecoder {
    /// Opens a streaming raw video pipe from `video_path`.
    pub fn open(video_path: &Path, config: DecodeConfig, bins: &MediaBins) -> Result<Self> {
        let meta = probe_video_metadata_with_bins(video_path, bins)?;
        Self::open_with_metadata(video_path, &meta, config, bins)
    }

    /// Opens a streaming raw video pipe using pre-probed `VideoMetadata`.
    pub fn open_with_metadata(
        video_path: &Path,
        meta: &VideoMetadata,
        config: DecodeConfig,
        bins: &MediaBins,
    ) -> Result<Self> {
        if !meta.has_video || meta.width == 0 || meta.height == 0 {
            return Err(MediaError::InvalidInput(format!(
                "file has no valid video stream: {}",
                video_path.display()
            )));
        }

        let (out_w, out_h) = config.target_size.unwrap_or((meta.width, meta.height));
        if out_w == 0 || out_h == 0 {
            return Err(MediaError::InvalidInput("target frame dimensions must be > 0".into()));
        }

        let mut cmd = Command::new(&bins.ffmpeg);
        cmd.args(["-hide_banner", "-v", "error"]);

        if let Some(ss) = config.start_sec.filter(|s| *s > 0.0) {
            cmd.args(["-ss", &format!("{ss:.6}")]);
        }

        cmd.arg("-i").arg(video_path);

        if let Some(dur) = config.duration_sec.filter(|d| *d > 0.0) {
            cmd.args(["-t", &format!("{dur:.6}")]);
        }

        let mut vf_parts: Vec<String> = Vec::new();
        if let Some(fps) = config.target_fps.filter(|f| *f > 0.0) {
            vf_parts.push(format!("fps={fps:.6}"));
        }
        if let Some((tw, th)) = config.target_size {
            if tw != meta.width || th != meta.height {
                vf_parts.push(format!("scale={tw}:{th}:flags=bilinear"));
            }
        }
        if !vf_parts.is_empty() {
            cmd.args(["-vf", &vf_parts.join(",")]);
        }

        cmd.args([
            "-an",
            "-sn",
            "-dn",
            "-f",
            "rawvideo",
            "-pix_fmt",
            config.pix_fmt.ffmpeg_name(),
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        configure_command(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| MediaError::FfmpegFailed {
            stage: "decode_open".to_string(),
            message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
        })?;

        let stdout = child.stdout.take().ok_or_else(|| MediaError::FfmpegFailed {
            stage: "decode_open".to_string(),
            message: "failed to capture ffmpeg stdout pipe".to_string(),
        })?;

        let frame_byte_len = (out_w as usize) * (out_h as usize) * config.pix_fmt.bytes_per_pixel();
        let reader_cap = frame_byte_len.clamp(64 * 1024, 8 * 1024 * 1024);

        Ok(Self {
            child,
            reader: BufReader::with_capacity(reader_cap, stdout),
            width: out_w,
            height: out_h,
            fps: config.target_fps.unwrap_or(meta.fps),
            pix_fmt: config.pix_fmt,
            frame_byte_len,
            frames_decoded: 0,
            finished: false,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn fps(&self) -> f64 {
        self.fps
    }

    pub fn pix_fmt(&self) -> PixelFormat {
        self.pix_fmt
    }

    pub fn frame_byte_len(&self) -> usize {
        self.frame_byte_len
    }

    pub fn frames_decoded(&self) -> u64 {
        self.frames_decoded
    }

    /// Reads the next raw frame directly into `buf` (resizing it to `frame_byte_len`), avoiding per-frame allocations.
    ///
    /// Returns `Ok(true)` if a frame was read, `Ok(false)` at clean EOF.
    pub fn read_frame_into(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        if self.finished {
            return Ok(false);
        }

        buf.resize(self.frame_byte_len, 0);
        let mut total_read = 0usize;
        while total_read < self.frame_byte_len {
            let n = self.reader.read(&mut buf[total_read..])?;
            if n == 0 {
                break;
            }
            total_read += n;
        }

        if total_read == 0 {
            self.finished = true;
            let status = self.child.wait()?;
            if !status.success() {
                let mut err_msg = String::new();
                if let Some(mut stderr) = self.child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err_msg);
                }
                if !err_msg.trim().is_empty() {
                    return Err(MediaError::FfmpegFailed {
                        stage: "decode_stream".to_string(),
                        message: err_msg.trim().to_string(),
                    });
                }
            }
            return Ok(false);
        }

        if total_read < self.frame_byte_len {
            self.finished = true;
            return Err(MediaError::FfmpegFailed {
                stage: "decode_stream".to_string(),
                message: format!(
                    "truncated video frame: expected {} bytes, got {} bytes",
                    self.frame_byte_len, total_read
                ),
            });
        }

        self.frames_decoded += 1;
        Ok(true)
    }

    /// Reads the next raw frame into a newly allocated buffer.
    pub fn read_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let mut buf = Vec::with_capacity(self.frame_byte_len);
        if self.read_frame_into(&mut buf)? {
            Ok(Some(buf))
        } else {
            Ok(None)
        }
    }

    /// Decodes a batch of up to `batch_size` frames into reusable `buffers`.
    pub fn read_batch(&mut self, batch_size: usize) -> Result<Vec<Vec<u8>>> {
        let cap = batch_size.max(1);
        let mut batch = Vec::with_capacity(cap);
        for _ in 0..cap {
            let mut buf = Vec::with_capacity(self.frame_byte_len);
            if !self.read_frame_into(&mut buf)? {
                break;
            }
            batch.push(buf);
        }
        Ok(batch)
    }

    /// Terminates the underlying `ffmpeg` decoder process immediately.
    pub fn cancel(&mut self) {
        if !self.finished {
            self.finished = true;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Drop for VideoFrameDecoder {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Extracts a single RGBA frame at `timestamp_sec` (useful for live style previews and thumbnails).
pub fn extract_frame_at(
    video_path: &Path,
    timestamp_sec: f64,
    bins: &MediaBins,
) -> Result<RgbaImage> {
    let meta = probe_video_metadata_with_bins(video_path, bins)?;
    if !meta.has_video || meta.width == 0 || meta.height == 0 {
        return Err(MediaError::InvalidInput(format!(
            "file has no valid video stream: {}",
            video_path.display()
        )));
    }

    let safe_ts = if meta.duration > 0.1 {
        timestamp_sec.clamp(0.0, (meta.duration - 0.05).max(0.0))
    } else {
        timestamp_sec.max(0.0)
    };

    if let Ok(img) = extract_frame_exact(video_path, safe_ts, meta.width, meta.height, bins) {
        return Ok(img);
    }

    // Fallback to frame 0 if seek landed past the last keyframe/frame
    extract_frame_exact(video_path, 0.0, meta.width, meta.height, bins)
}

fn extract_frame_exact(
    video_path: &Path,
    timestamp_sec: f64,
    width: u32,
    height: u32,
    bins: &MediaBins,
) -> Result<RgbaImage> {
    let mut cmd = Command::new(&bins.ffmpeg);
    cmd.args(["-hide_banner", "-v", "error"]);
    if timestamp_sec > 0.0 {
        cmd.args(["-ss", &format!("{timestamp_sec:.6}")]);
    }
    cmd.arg("-i")
        .arg(video_path)
        .args([
            "-frames:v",
            "1",
            "-an",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| MediaError::FfmpegFailed {
        stage: "extract_frame_at".to_string(),
        message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
    })?;

    let expected = (width as usize) * (height as usize) * 4;
    if !out.status.success() || out.stdout.len() < expected {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(MediaError::FfmpegFailed {
            stage: "extract_frame_at".to_string(),
            message: if stderr.is_empty() {
                format!(
                    "expected {} RGBA bytes, got {}",
                    expected,
                    out.stdout.len()
                )
            } else {
                stderr
            },
        });
    }

    let mut raw = out.stdout;
    raw.truncate(expected);
    RgbaImage::from_raw(width, height, raw).ok_or_else(|| MediaError::FfmpegFailed {
        stage: "extract_frame_at".to_string(),
        message: "failed to construct RgbaImage from raw frame".to_string(),
    })
}

/// Returns canonical `(width, height)` canvas dimensions for `AudioAspectRatio`.
/// - `9:16` -> `(1080, 1920)`
/// - `16:9` -> `(1920, 1080)`
/// - `1:1`  -> `(1080, 1080)`
pub fn canvas_dimensions_for_aspect(aspect: AudioAspectRatio) -> (u32, u32) {
    aspect.dimensions()
}

/// Generates a solid RGBA frame of `width x height` filled with `rgba`.
pub fn generate_solid_canvas_frame(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let pixel_count = (width as usize) * (height as usize);
    let mut buf = Vec::with_capacity(pixel_count * 4);
    for _ in 0..pixel_count {
        buf.extend_from_slice(&rgba);
    }
    buf
}

/// Generates a `#00FF00` green screen RGBA canvas frame (`[0, 255, 0, 255]`) for the given aspect ratio.
pub fn generate_green_screen_frame(aspect: AudioAspectRatio) -> (u32, u32, Vec<u8>) {
    let (w, h) = canvas_dimensions_for_aspect(aspect);
    let buf = generate_solid_canvas_frame(w, h, [0, 255, 0, 255]);
    (w, h, buf)
}

/// Generates a `#00FF00` green screen RGB24 canvas frame (`[0, 255, 0]`) for arbitrary dimensions.
pub fn generate_green_screen_rgb24(width: u32, height: u32) -> Vec<u8> {
    let pixel_count = (width as usize) * (height as usize);
    let mut buf = Vec::with_capacity(pixel_count * 3);
    for _ in 0..pixel_count {
        buf.extend_from_slice(&[0, 255, 0]);
    }
    buf
}
