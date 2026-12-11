use crate::error::{CoreError, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Detected interval of silence from FFmpeg's `silencedetect` filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilenceInterval {
    pub start: f64,
    pub end: Option<f64>,
}

/// Active (audible) audio segment `(start, end)` in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioSegment {
    pub start: f64,
    pub end: f64,
}

impl AudioSegment {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// Parameters for FFmpeg `silencedetect`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SilenceConfig {
    pub noise_db: i32,
    pub min_dur: f64,
}

impl Default for SilenceConfig {
    fn default() -> Self {
        Self {
            noise_db: -35,
            min_dur: 0.5,
        }
    }
}

fn silence_start_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"silence_start:\s+([\d\.\-]+)").expect("valid regex"))
}

fn silence_end_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"silence_end:\s+([\d\.\-]+)").expect("valid regex"))
}

fn duration_header_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").expect("valid regex"))
}

/// Parses FFmpeg `silencedetect` stderr lines into `SilenceInterval`s.
pub fn parse_silencedetect_stderr(stderr: &str) -> Vec<SilenceInterval> {
    let start_re = silence_start_regex();
    let end_re = silence_end_regex();
    let mut silences: Vec<SilenceInterval> = Vec::new();

    for line in stderr.lines() {
        if line.contains("silence_start") {
            if let Some(cap) = start_re.captures(line) {
                if let Ok(val) = cap[1].parse::<f64>() {
                    silences.push(SilenceInterval {
                        start: val.max(0.0),
                        end: None,
                    });
                }
            }
        } else if line.contains("silence_end") {
            if let Some(cap) = end_re.captures(line) {
                if let Ok(val) = cap[1].parse::<f64>() {
                    if let Some(last) = silences.last_mut() {
                        if last.end.is_none() {
                            last.end = Some(val.max(0.0));
                        }
                    }
                }
            }
        }
    }

    silences
}

/// Parses FFmpeg `Duration: HH:MM:SS.xx` header from stderr as a duration fallback.
pub fn parse_duration_from_ffmpeg_stderr(stderr: &str) -> Option<f64> {
    let cap = duration_header_regex().captures(stderr)?;
    let hours: f64 = cap[1].parse().ok()?;
    let mins: f64 = cap[2].parse().ok()?;
    let secs: f64 = cap[3].parse().ok()?;
    Some(hours * 3600.0 + mins * 60.0 + secs)
}

/// Inverts silence intervals over `[0.0, total_duration]` to produce active sound segments.
pub fn invert_silences_to_sound_segments(
    silences: &[SilenceInterval],
    total_duration: f64,
) -> Vec<AudioSegment> {
    let mut sound_segments = Vec::new();
    let mut current_time = 0.0_f64;

    for s in silences {
        let Some(end) = s.end else {
            continue;
        };
        if s.start > current_time {
            sound_segments.push(AudioSegment {
                start: current_time,
                end: s.start,
            });
        }
        current_time = end;
    }

    if current_time < total_duration {
        sound_segments.push(AudioSegment {
            start: current_time,
            end: total_duration,
        });
    }

    sound_segments
}

fn configure_command(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Probes total media duration in seconds using `ffprobe`.
pub fn probe_duration_ffprobe(filepath: &Path) -> Result<f64> {
    probe_duration_with_bin(filepath, "ffprobe")
}

/// Probes total media duration using an explicit `ffprobe` binary path/name.
pub fn probe_duration_with_bin(filepath: &Path, ffprobe_bin: &str) -> Result<f64> {
    let mut cmd = Command::new(ffprobe_bin);
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
    ])
    .arg(filepath);
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        CoreError::FfmpegError(format!("failed to invoke '{ffprobe_bin}': {e}"))
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(CoreError::FfmpegError(format!(
            "ffprobe failed for '{}': {}",
            filepath.display(),
            err.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout.trim().parse::<f64>().map_err(|e| {
        CoreError::FfmpegError(format!(
            "failed to parse ffprobe duration '{}': {e}",
            stdout.trim()
        ))
    })
}

/// Runs `ffmpeg -af silencedetect` on `filepath` and returns active sound segments `(start, end)`.
/// Mirrors `project/services/silence_service.py::get_volume_segments`.
pub fn get_volume_segments(
    filepath: &Path,
    noise_db: i32,
    min_dur: f64,
) -> Result<Vec<AudioSegment>> {
    get_volume_segments_with_bins(filepath, noise_db, min_dur, "ffmpeg", "ffprobe")
}

/// Runs silence detection with explicit `ffmpeg` and `ffprobe` executable paths.
pub fn get_volume_segments_with_bins(
    filepath: &Path,
    noise_db: i32,
    min_dur: f64,
    ffmpeg_bin: &str,
    ffprobe_bin: &str,
) -> Result<Vec<AudioSegment>> {
    if !filepath.exists() {
        return Err(CoreError::MediaNotFound(filepath.display().to_string()));
    }

    let filter = format!("silencedetect=noise={noise_db}dB:d={min_dur}");
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-i")
        .arg(filepath)
        .args(["-af", &filter, "-f", "null", "-"]);
    configure_command(&mut cmd);

    let output = cmd.output().map_err(|e| {
        CoreError::FfmpegError(format!("failed to invoke '{ffmpeg_bin}': {e}"))
    })?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && !stderr.contains("Duration:") && !stderr.contains("silence_") {
        return Err(CoreError::FfmpegError(format!(
            "ffmpeg silencedetect failed ({}): {}",
            output.status,
            stderr.trim()
        )));
    }

    let silences = parse_silencedetect_stderr(&stderr);
    let duration = probe_duration_with_bin(filepath, ffprobe_bin)
        .ok()
        .or_else(|| parse_duration_from_ffmpeg_stderr(&stderr))
        .unwrap_or(9999.0);

    Ok(invert_silences_to_sound_segments(&silences, duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invert_leading_and_full_silence_edge_cases() {
        let leading = vec![SilenceInterval {
            start: 0.0,
            end: Some(1.5),
        }];
        assert_eq!(
            invert_silences_to_sound_segments(&leading, 3.0),
            vec![AudioSegment {
                start: 1.5,
                end: 3.0
            }]
        );

        let all_silent = vec![SilenceInterval {
            start: 0.0,
            end: Some(3.0),
        }];
        assert!(invert_silences_to_sound_segments(&all_silent, 3.0).is_empty());

        let incomplete = vec![SilenceInterval {
            start: 2.0,
            end: None,
        }];
        assert_eq!(
            invert_silences_to_sound_segments(&incomplete, 3.0),
            vec![AudioSegment {
                start: 0.0,
                end: 3.0
            }]
        );
    }

    #[test]
    fn test_missing_media_returns_media_not_found() {
        let err = get_volume_segments(Path::new("nonexistent_video_file_12345.mp4"), -35, 0.5)
            .unwrap_err();
        assert!(matches!(err, CoreError::MediaNotFound(_)));
    }
}
