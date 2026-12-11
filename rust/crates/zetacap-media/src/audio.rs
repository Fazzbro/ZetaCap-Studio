use crate::error::{MediaError, Result};
use crate::process::{configure_command, MediaBins};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use zetacap_core::{AppConfig, CaptionChunk, SfxConfig, SfxTriggerMode};

const MIX_SAMPLE_RATE: u32 = 44_100;
const MIX_CHANNELS: usize = 2;

/// A scheduled SFX pop-up trigger event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SfxEvent {
    pub time_sec: f64,
    pub volume: f64,
}

/// Resolves an SFX preset or uploaded file path to an existing audio file on disk.
///
/// Mirrors `project/services/video_service.py::resolve_and_load_sfx_clip` and
/// `project/services/backend_renderer.py::resolve_and_load_sfx_clip`.
pub fn resolve_sfx_path(sfx: &SfxConfig, app_config: &AppConfig) -> Option<PathBuf> {
    if !sfx.enabled {
        return None;
    }

    // 1. Check direct file paths first (upload_file, then preset if it's a path)
    let candidates = [sfx.upload_file.as_deref(), Some(sfx.preset.as_str())];
    for cand_opt in candidates {
        if let Some(raw) = cand_opt {
            let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("none") {
                let p = PathBuf::from(trimmed);
                if p.is_file() {
                    return Some(std::fs::canonicalize(&p).unwrap_or(p));
                }
            }
        }
    }

    // 2. Match built-in SFX presets in `project/assets/`
    let preset = sfx.preset.trim();
    if preset.is_empty() || preset.eq_ignore_ascii_case("none") {
        return None;
    }

    let rel_asset = if preset.contains("Mixkit Modern Technology") {
        Some("assets/mixkit-modern-technology-select-3124.wav")
    } else if preset.contains("Motion Design AfterEffects Pop") {
        Some("assets/hi-sfx-aftereffects-videoediting-motiondesign-motiongraphi_49nxh1eV (1).mp3")
    } else if preset.contains("UI Caption Accent") {
        Some("assets/ui cap.mp3")
    } else {
        None
    };

    rel_asset.and_then(|rel| app_config.resolve_asset_path(rel))
}

/// Computes SFX trigger timestamps across `chunks` respecting `trigger_mode`, `cooldown`, and `volume`.
///
/// Mirrors `project/services/backend_renderer.py` lines 2592–2619.
pub fn compute_sfx_events(chunks: &[CaptionChunk], sfx: &SfxConfig) -> Vec<SfxEvent> {
    if !sfx.enabled {
        return Vec::new();
    }

    let cooldown = sfx.cooldown.max(0.0);
    let volume = sfx.volume.clamp(0.0, 5.0);
    let mut events = Vec::new();
    let mut last_sfx_time = -999.0_f64;

    for (idx, chunk) in chunks.iter().enumerate() {
        let chunk_counter = idx + 1;
        match sfx.trigger_mode {
            SfxTriggerMode::EveryWord => {
                for w in &chunk.words {
                    let w_start = w.start.max(0.0);
                    if (w_start - last_sfx_time) >= cooldown {
                        events.push(SfxEvent {
                            time_sec: w_start,
                            volume,
                        });
                        last_sfx_time = w_start;
                    }
                }
            }
            SfxTriggerMode::EverySecondChunk => {
                let c_start = chunk.start.max(0.0);
                if chunk_counter % 2 == 1 && (c_start - last_sfx_time) >= cooldown {
                    events.push(SfxEvent {
                        time_sec: c_start,
                        volume,
                    });
                    last_sfx_time = c_start;
                }
            }
            SfxTriggerMode::EveryChunk => {
                let c_start = chunk.start.max(0.0);
                if (c_start - last_sfx_time) >= cooldown {
                    events.push(SfxEvent {
                        time_sec: c_start,
                        volume,
                    });
                    last_sfx_time = c_start;
                }
            }
        }
    }

    events
}

/// Decodes an audio/video file's audio track into interleaved `f32` stereo samples at `sample_rate`.
pub fn decode_audio_f32_stereo(
    path: &Path,
    sample_rate: u32,
    bins: &MediaBins,
) -> Result<Vec<f32>> {
    if !path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "audio file does not exist: {}",
            path.display()
        )));
    }

    let sr_str = sample_rate.to_string();
    let mut cmd = Command::new(&bins.ffmpeg);
    cmd.args(["-hide_banner", "-v", "error"])
        .arg("-i")
        .arg(path)
        .args([
            "-vn",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-f",
            "f32le",
            "-acodec",
            "pcm_f32le",
            "-ar",
            &sr_str,
            "-ac",
            "2",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| MediaError::FfmpegFailed {
        stage: "decode_audio_f32".to_string(),
        message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
    })?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(MediaError::FfmpegFailed {
            stage: "decode_audio_f32".to_string(),
            message: stderr,
        });
    }

    let n_floats = out.stdout.len() / 4;
    let mut samples = Vec::with_capacity(n_floats);
    for chunk in out.stdout.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(samples)
}

/// Mixes an optional base audio track with scheduled `SfxEvent`s into a 16-bit stereo 44.1 kHz WAV file.
///
/// Streams in small fixed blocks so memory stays O(1) regardless of video length and supports
/// arbitrary numbers of SFX events without exceeding FFmpeg filtergraph command-line limits.
/// Returns `Ok(true)` if an audio WAV was written, or `Ok(false)` if neither base audio nor SFX cues exist.
pub fn mix_audio_with_sfx_to_wav(
    base_audio_path: Option<&Path>,
    total_duration: f64,
    sfx_path: Option<&Path>,
    events: &[SfxEvent],
    out_wav: &Path,
    bins: &MediaBins,
) -> Result<bool> {
    let has_base = base_audio_path.is_some();
    let active_sfx = if let Some(sp) = sfx_path {
        if !events.is_empty() && sp.is_file() {
            Some(decode_audio_f32_stereo(sp, MIX_SAMPLE_RATE, bins)?)
        } else {
            None
        }
    } else {
        None
    };

    if !has_base && active_sfx.is_none() {
        return Ok(false);
    }

    if let Some(parent) = out_wav.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    // Spawn streaming base audio decoder if base audio is present
    let mut base_child = if let Some(bp) = base_audio_path {
        let mut cmd = Command::new(&bins.ffmpeg);
        cmd.args(["-hide_banner", "-v", "error"])
            .arg("-i")
            .arg(bp)
            .args([
                "-vn",
                "-f",
                "f32le",
                "-acodec",
                "pcm_f32le",
                "-ar",
                "44100",
                "-ac",
                "2",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_command(&mut cmd);
        let child = cmd.spawn().map_err(|e| MediaError::FfmpegFailed {
            stage: "mix_audio_decode_base".to_string(),
            message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
        })?;
        Some(child)
    } else {
        None
    };

    let mut base_reader = base_child
        .as_mut()
        .and_then(|c| c.stdout.take())
        .map(|stdout| BufReader::with_capacity(256 * 1024, stdout));

    let sfx_samples = active_sfx.as_deref().unwrap_or(&[]);
    let sfx_frames = sfx_samples.len() / MIX_CHANNELS;

    // Precompute frame spans for each SFX event
    let event_spans: Vec<(usize, usize, f32)> = if sfx_frames > 0 {
        events
            .iter()
            .map(|ev| {
                let start_frame = (ev.time_sec.max(0.0) * MIX_SAMPLE_RATE as f64).round() as usize;
                (start_frame, start_frame + sfx_frames, ev.volume as f32)
            })
            .collect()
    } else {
        Vec::new()
    };

    let target_frames = if total_duration > 0.0 {
        (total_duration * MIX_SAMPLE_RATE as f64).round().max(1.0) as usize
    } else {
        0
    };

    let file = File::create(out_wav)?;
    let mut writer = BufWriter::with_capacity(256 * 1024, file);
    write_wav_header(&mut writer, MIX_SAMPLE_RATE, MIX_CHANNELS as u16, 0)?;

    const BLOCK_FRAMES: usize = 22_050; // 0.5 seconds per block
    let mut raw_bytes = vec![0u8; BLOCK_FRAMES * MIX_CHANNELS * 4];
    let mut mix_f32 = vec![0.0_f32; BLOCK_FRAMES * MIX_CHANNELS];
    let mut out_pcm = vec![0u8; BLOCK_FRAMES * MIX_CHANNELS * 2];

    let mut frame_cursor = 0usize;
    let mut base_eof = base_reader.is_none();

    loop {
        if target_frames > 0 && frame_cursor >= target_frames {
            break;
        }
        if target_frames == 0 && base_eof {
            break;
        }

        let frames_this_block = if target_frames > 0 {
            BLOCK_FRAMES.min(target_frames - frame_cursor)
        } else {
            BLOCK_FRAMES
        };
        let samples_this_block = frames_this_block * MIX_CHANNELS;
        mix_f32[..samples_this_block].fill(0.0);

        if let Some(ref mut reader) = base_reader {
            if !base_eof {
                let bytes_wanted = samples_this_block * 4;
                let mut filled = 0usize;
                while filled < bytes_wanted {
                    let n = reader.read(&mut raw_bytes[filled..bytes_wanted])?;
                    if n == 0 {
                        base_eof = true;
                        break;
                    }
                    filled += n;
                }
                let complete_samples = filled / 4;
                for i in 0..complete_samples {
                    let o = i * 4;
                    mix_f32[i] = f32::from_le_bytes([
                        raw_bytes[o],
                        raw_bytes[o + 1],
                        raw_bytes[o + 2],
                        raw_bytes[o + 3],
                    ]);
                }
                if target_frames == 0 && complete_samples == 0 && base_eof {
                    break;
                }
            }
        }

        // Overlay any active SFX events intersecting [frame_cursor, frame_cursor + frames_this_block)
        let block_end = frame_cursor + frames_this_block;
        for &(ev_start, ev_end, vol) in &event_spans {
            if ev_end <= frame_cursor || ev_start >= block_end {
                continue;
            }
            let overlap_start = frame_cursor.max(ev_start);
            let overlap_end = block_end.min(ev_end);
            for f in overlap_start..overlap_end {
                let dst_base = (f - frame_cursor) * MIX_CHANNELS;
                let src_base = (f - ev_start) * MIX_CHANNELS;
                mix_f32[dst_base] += sfx_samples[src_base] * vol;
                mix_f32[dst_base + 1] += sfx_samples[src_base + 1] * vol;
            }
        }

        // Convert to i16 PCM
        let pcm_bytes_len = samples_this_block * 2;
        for i in 0..samples_this_block {
            let clamped = mix_f32[i].clamp(-1.0, 1.0);
            let q = (clamped * 32767.0).round() as i16;
            let b = q.to_le_bytes();
            out_pcm[i * 2] = b[0];
            out_pcm[i * 2 + 1] = b[1];
        }
        writer.write_all(&out_pcm[..pcm_bytes_len])?;

        frame_cursor += frames_this_block;
        if target_frames == 0 && base_eof {
            break;
        }
    }

    writer.flush()?;
    let data_bytes = (frame_cursor as u64) * (MIX_CHANNELS as u64) * 2;
    let mut file = writer.into_inner().map_err(|e| e.into_error())?;
    file.seek(SeekFrom::Start(0))?;
    write_wav_header(&mut file, MIX_SAMPLE_RATE, MIX_CHANNELS as u16, data_bytes as u32)?;
    file.flush()?;

    if let Some(mut child) = base_child {
        let status = child.wait()?;
        if !status.success() {
            let mut err = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut err);
            }
            if !err.trim().is_empty() {
                return Err(MediaError::FfmpegFailed {
                    stage: "mix_audio_decode_base".to_string(),
                    message: err.trim().to_string(),
                });
            }
        }
    }

    Ok(true)
}

fn write_wav_header<W: Write>(
    w: &mut W,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
) -> std::io::Result<()> {
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let riff_size = 36u32.saturating_add(data_bytes);

    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    w.write_all(&1u16.to_le_bytes())?; // PCM format = 1
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?; // Bits per sample
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}
