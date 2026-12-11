use crate::decode::PixelFormat;
use crate::error::{MediaError, Result};
use crate::process::{configure_command, is_nvenc_available, MediaBins};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// Target encoder strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoCodecPreference {
    /// Use `h264_nvenc` when hardware probe passes and dimensions are valid (>=256x256), else `libx264`.
    #[default]
    AutoNvencWithFallback,
    /// Force software `libx264`.
    Libx264,
    /// Force NVIDIA `h264_nvenc`.
    NvencOnly,
    /// Apple ProRes 4444 with alpha (`yuva444p10le`) in `.mov` for `OutputMode::TransparentMov`.
    ProRes4444Alpha,
    /// QuickTime Animation RLE (`qtrle`, `argb`) in `.mov` for lossless transparent overlays.
    QtrleAlpha,
}

/// Configuration for `VideoPipeEncoder`.
#[derive(Debug, Clone)]
pub struct EncodeConfig {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub pix_fmt: PixelFormat,
    pub output_path: PathBuf,
    pub audio_path: Option<PathBuf>,
    pub codec: VideoCodecPreference,
    pub crf: u8,
    pub x264_preset: String,
    pub audio_bitrate: String,
}

impl EncodeConfig {
    pub fn new(width: u32, height: u32, fps: f64, output_path: impl Into<PathBuf>) -> Self {
        Self {
            width,
            height,
            fps: if fps > 0.0 { fps } else { 30.0 },
            pix_fmt: PixelFormat::Rgba32,
            output_path: output_path.into(),
            audio_path: None,
            codec: VideoCodecPreference::AutoNvencWithFallback,
            crf: 23,
            x264_preset: "veryfast".to_string(),
            audio_bitrate: "192k".to_string(),
        }
    }
}

/// Direct `ffmpeg` stdin pipe encoder (zero temporary image sequence overhead).
pub struct VideoPipeEncoder {
    child: Child,
    writer: Option<BufWriter<ChildStdin>>,
    frame_byte_len: usize,
    frames_written: u64,
    selected_codec: &'static str,
    output_path: PathBuf,
    finished: bool,
}

impl VideoPipeEncoder {
    /// Resolves the concrete FFmpeg encoder name from `VideoCodecPreference`, dimensions, and runtime NVENC probe.
    pub fn resolve_codec(
        pref: VideoCodecPreference,
        width: u32,
        height: u32,
        ffmpeg_bin: &str,
    ) -> Result<&'static str> {
        match pref {
            VideoCodecPreference::Libx264 => Ok("libx264"),
            VideoCodecPreference::NvencOnly => {
                if is_nvenc_available(ffmpeg_bin) {
                    Ok("h264_nvenc")
                } else {
                    Err(MediaError::CodecUnavailable(
                        "h264_nvenc is not available on this machine".into(),
                    ))
                }
            }
            VideoCodecPreference::AutoNvencWithFallback => {
                // NVENC enforces minimum encoder dimensions (~145px) and H.264 requires >=256x256 safely.
                if width >= 256
                    && height >= 256
                    && width % 2 == 0
                    && height % 2 == 0
                    && is_nvenc_available(ffmpeg_bin)
                {
                    Ok("h264_nvenc")
                } else {
                    Ok("libx264")
                }
            }
            VideoCodecPreference::ProRes4444Alpha => Ok("prores_ks"),
            VideoCodecPreference::QtrleAlpha => Ok("qtrle"),
        }
    }

    /// Spawns the FFmpeg encoder process waiting for raw video frames on stdin.
    pub fn start(config: &EncodeConfig, bins: &MediaBins) -> Result<Self> {
        if config.width == 0 || config.height == 0 {
            return Err(MediaError::InvalidInput(
                "encoder width and height must be > 0".into(),
            ));
        }

        if let Some(parent) = config.output_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let selected_codec =
            Self::resolve_codec(config.codec, config.width, config.height, &bins.ffmpeg)?;

        let size_arg = format!("{}x{}", config.width, config.height);
        let fps_arg = format!("{:.6}", config.fps);
        let crf_arg = config.crf.to_string();

        let mut cmd = Command::new(&bins.ffmpeg);
        cmd.arg("-y")
            .args(["-hide_banner", "-v", "error"])
            .args([
                "-f",
                "rawvideo",
                "-vcodec",
                "rawvideo",
                "-s",
                &size_arg,
                "-pix_fmt",
                config.pix_fmt.ffmpeg_name(),
                "-r",
                &fps_arg,
                "-i",
                "-",
            ]);

        let has_audio = config
            .audio_path
            .as_ref()
            .is_some_and(|p| p.is_file());
        if let Some(ref audio) = config.audio_path {
            if has_audio {
                cmd.arg("-i").arg(audio);
            }
        }

        if has_audio {
            cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        } else {
            cmd.args(["-map", "0:v:0", "-an"]);
        }

        let needs_even_pad = (selected_codec == "libx264" || selected_codec == "h264_nvenc")
            && (config.width % 2 != 0 || config.height % 2 != 0);
        if needs_even_pad {
            cmd.args(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"]);
        }

        match selected_codec {
            "h264_nvenc" => {
                cmd.args([
                    "-c:v",
                    "h264_nvenc",
                    "-preset",
                    "p4",
                    "-tune",
                    "hq",
                    "-rc",
                    "vbr",
                    "-cq",
                    &crf_arg,
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "yuv420p",
                ]);
            }
            "libx264" => {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    &config.x264_preset,
                    "-crf",
                    &crf_arg,
                    "-pix_fmt",
                    "yuv420p",
                ]);
            }
            "prores_ks" => {
                cmd.args([
                    "-c:v",
                    "prores_ks",
                    "-profile:v",
                    "4444",
                    "-vendor",
                    "apl0",
                    "-pix_fmt",
                    "yuva444p10le",
                ]);
            }
            "qtrle" => {
                cmd.args(["-c:v", "qtrle", "-pix_fmt", "argb"]);
            }
            _ => unreachable!(),
        }

        if has_audio {
            cmd.args([
                "-c:a",
                "aac",
                "-b:a",
                &config.audio_bitrate,
                "-shortest",
            ]);
        }

        let is_mp4 = config
            .output_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        if is_mp4 {
            cmd.args(["-movflags", "+faststart"]);
        }

        cmd.arg(&config.output_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        configure_command(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| MediaError::FfmpegFailed {
            stage: "encode_start".to_string(),
            message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
        })?;

        let stdin = child.stdin.take().ok_or_else(|| MediaError::FfmpegFailed {
            stage: "encode_start".to_string(),
            message: "failed to capture ffmpeg stdin pipe".to_string(),
        })?;

        let frame_byte_len =
            (config.width as usize) * (config.height as usize) * config.pix_fmt.bytes_per_pixel();
        let writer_cap = frame_byte_len.clamp(64 * 1024, 8 * 1024 * 1024);

        Ok(Self {
            child,
            writer: Some(BufWriter::with_capacity(writer_cap, stdin)),
            frame_byte_len,
            frames_written: 0,
            selected_codec,
            output_path: config.output_path.clone(),
            finished: false,
        })
    }

    pub fn selected_codec(&self) -> &'static str {
        self.selected_codec
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub fn frame_byte_len(&self) -> usize {
        self.frame_byte_len
    }

    /// Writes a single raw frame into the FFmpeg stdin pipe.
    pub fn write_frame(&mut self, frame_bytes: &[u8]) -> Result<()> {
        if self.finished {
            return Err(MediaError::FfmpegFailed {
                stage: "encode_write".to_string(),
                message: "encoder is already closed".into(),
            });
        }
        if frame_bytes.len() != self.frame_byte_len {
            return Err(MediaError::InvalidInput(format!(
                "raw frame size mismatch: expected {} bytes, got {} bytes",
                self.frame_byte_len,
                frame_bytes.len()
            )));
        }

        let writer = self.writer.as_mut().ok_or_else(|| MediaError::FfmpegFailed {
            stage: "encode_write".to_string(),
            message: "encoder stdin pipe already closed".into(),
        })?;

        if let Err(e) = writer.write_all(frame_bytes) {
            let mut err_msg = format!("pipe write error: {e}");
            self.writer.take();
            let _ = self.child.wait();
            if let Some(mut stderr) = self.child.stderr.take() {
                let mut s = String::new();
                if stderr.read_to_string(&mut s).is_ok() && !s.trim().is_empty() {
                    err_msg = s.trim().to_string();
                }
            }
            self.finished = true;
            return Err(MediaError::FfmpegFailed {
                stage: "encode_write".to_string(),
                message: err_msg,
            });
        }

        self.frames_written += 1;
        Ok(())
    }

    /// Flushes the pipe, closes stdin, and waits for FFmpeg to finalize the output container.
    pub fn finish(mut self) -> Result<PathBuf> {
        if !self.finished {
            if let Some(mut w) = self.writer.take() {
                let _ = w.flush();
                drop(w);
            }
            let status = self.child.wait()?;
            self.finished = true;

            if !status.success() {
                let mut err_msg = String::new();
                if let Some(mut stderr) = self.child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err_msg);
                }
                return Err(MediaError::FfmpegFailed {
                    stage: "encode_finish".to_string(),
                    message: if err_msg.trim().is_empty() {
                        format!("ffmpeg exited with status {status}")
                    } else {
                        err_msg.trim().to_string()
                    },
                });
            }
        }

        Ok(self.output_path.clone())
    }

    /// Aborts encoding immediately (on cancellation) and removes any partial output file.
    pub fn abort(mut self) {
        self.finished = true;
        self.writer.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.output_path);
    }
}

impl Drop for VideoPipeEncoder {
    fn drop(&mut self) {
        if !self.finished {
            self.writer.take();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Checks if an output path exists and is non-empty (utility for tests/verification).
pub fn output_file_ready(path: &Path) -> bool {
    path.is_file() && path.metadata().map(|m| m.len() > 0).unwrap_or(false)
}
