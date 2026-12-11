use crate::error::{MediaError, Result};
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Binary paths for `ffmpeg` and `ffprobe`. Defaults to `"ffmpeg"` and `"ffprobe"` in `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaBins {
    pub ffmpeg: String,
    pub ffprobe: String,
}

impl Default for MediaBins {
    fn default() -> Self {
        Self {
            ffmpeg: "ffmpeg".to_string(),
            ffprobe: "ffprobe".to_string(),
        }
    }
}

impl MediaBins {
    pub fn new(ffmpeg: impl Into<String>, ffprobe: impl Into<String>) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
        }
    }
}

/// Applies platform process flags (`CREATE_NO_WINDOW` on Windows) to prevent console flash.
pub fn configure_command(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

static NVENC_CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();

/// Probes whether `h264_nvenc` initializes cleanly at runtime on this machine.
///
/// Uses a 256x256 synthetic test frame because NVENC rejects tiny frames (< ~145px).
/// Results are cached per `ffmpeg` binary path for zero overhead on subsequent renders.
pub fn is_nvenc_available(ffmpeg_bin: &str) -> bool {
    let cache = NVENC_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(&cached) = guard.get(ffmpeg_bin) {
            return cached;
        }
    }

    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args([
        "-hide_banner",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=256x256:d=0.1",
        "-c:v",
        "h264_nvenc",
        "-f",
        "null",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let ok = cmd
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);

    if let Ok(mut guard) = cache.lock() {
        guard.insert(ffmpeg_bin.to_string(), ok);
    }
    ok
}

/// Extracts audio from a video or audio file to a 16-bit PCM WAV file (commonly 16 kHz mono for Whisper).
pub fn extract_audio_wav(
    media_path: &Path,
    out_wav: &Path,
    sample_rate: u32,
    channels: u16,
    bins: &MediaBins,
) -> Result<()> {
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "media file does not exist: {}",
            media_path.display()
        )));
    }
    if let Some(parent) = out_wav.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let sr_str = sample_rate.max(8000).to_string();
    let ch_str = channels.max(1).to_string();

    let mut cmd = Command::new(&bins.ffmpeg);
    cmd.arg("-y")
        .args(["-v", "error"])
        .arg("-i")
        .arg(media_path)
        .args([
            "-vn",
            "-acodec",
            "pcm_s16le",
            "-ar",
            &sr_str,
            "-ac",
            &ch_str,
        ])
        .arg(out_wav)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| MediaError::FfmpegFailed {
        stage: "extract_audio_wav".to_string(),
        message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
    })?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(MediaError::FfmpegFailed {
            stage: "extract_audio_wav".to_string(),
            message: stderr,
        });
    }

    Ok(())
}

/// Checks if a file is an audio stream by probing via `ffprobe` (helper for Option A vs Option B).
pub fn has_executable_ffmpeg(bins: &MediaBins) -> bool {
    let mut cmd = Command::new(&bins.ffmpeg);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_command(&mut cmd);
    let ff_ok = cmd.status().map(|s| s.success()).unwrap_or(false);

    let mut cmd_p = Command::new(&bins.ffprobe);
    cmd_p
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_command(&mut cmd_p);
    let fp_ok = cmd_p.status().map(|s| s.success()).unwrap_or(false);

    ff_ok && fp_ok
}
