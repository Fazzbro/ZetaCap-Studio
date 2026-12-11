use crate::error::{MediaError, Result};
use crate::probe::{probe_video_metadata_with_bins, VideoMetadata};
use crate::process::{configure_command, MediaBins};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use zetacap_core::AppConfig;

/// One video segment to trim and concatenate in `compile_video_sync`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoSegmentConfig {
    pub path: PathBuf,
    pub start: f64,
    /// End time in seconds (`<= 0.0` or greater than duration uses clip duration).
    pub end: f64,
}

/// Parameters for compiling/trimming multiple video segments with optional screen-blend transitions and background music.
#[derive(Debug, Clone)]
pub struct CompileOptions {
    pub segments: Vec<VideoSegmentConfig>,
    pub music_path: Option<PathBuf>,
    pub music_volume: f64,
    pub transition_video_path: Option<PathBuf>,
    pub output_path: Option<PathBuf>,
}

impl CompileOptions {
    pub fn new(segments: Vec<VideoSegmentConfig>) -> Self {
        Self {
            segments,
            music_path: None,
            music_volume: 0.5,
            transition_video_path: None,
            output_path: None,
        }
    }
}

/// Constructed FFmpeg arguments for `compile_video_sync` (separated for unit testing).
#[derive(Debug, Clone)]
pub struct CompileFfmpegPlan {
    pub args: Vec<String>,
    pub output_path: PathBuf,
    pub target_width: u32,
    pub target_height: u32,
    pub has_transition: bool,
}

/// Pure builder constructing the FFmpeg complex filtergraph from probed segment metadata.
///
/// Mirrors `project/services/compile_service.py::compile_video_sync`.
pub fn build_compile_plan(
    segments: &[VideoSegmentConfig],
    segment_metas: &[VideoMetadata],
    music_path: Option<&Path>,
    music_volume: f64,
    transition_video_path: Option<&Path>,
    output_path: PathBuf,
) -> Result<CompileFfmpegPlan> {
    if segments.is_empty() || segments.len() != segment_metas.len() {
        return Err(MediaError::InvalidInput(
            "segments must be non-empty and match metadata length".into(),
        ));
    }

    let first_meta = &segment_metas[0];
    let target_w = if first_meta.width > 0 {
        first_meta.width
    } else {
        1080
    };
    let target_h = if first_meta.height > 0 {
        first_meta.height
    } else {
        1920
    };

    let unique_videos: HashSet<&Path> = segments.iter().map(|s| s.path.as_path()).collect();
    let has_transition = transition_video_path
        .is_some_and(|p| p.is_file())
        && unique_videos.len() > 1;

    let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into(), "-v".into(), "error".into()];

    for seg in segments {
        args.push("-i".into());
        args.push(seg.path.to_string_lossy().into_owned());
    }

    let trans_idx = segments.len();
    if has_transition {
        if let Some(tp) = transition_video_path {
            args.push("-i".into());
            args.push(tp.to_string_lossy().into_owned());
        }
    }

    let mut filter_parts: Vec<String> = Vec::new();
    let mut concat_inputs = String::new();
    let mut cut_times: Vec<f64> = Vec::new();
    let mut current_time = 0.0_f64;

    for (i, (seg, meta)) in segments.iter().zip(segment_metas.iter()).enumerate() {
        let dur = if meta.duration > 0.0 { meta.duration } else { 0.1 };
        let start = seg.start.max(0.0);
        let mut end = if seg.end > 0.0 { seg.end } else { dur };
        end = end.min(dur);
        let seg_dur = (end - start).max(0.01);

        if i + 1 < segments.len() {
            current_time += seg_dur;
            cut_times.push(current_time);
        }

        // FFmpeg auto-rotates input streams prior to filter_complex by default.
        let v_filter = format!(
            "[{i}:v]trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS,scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2,format=yuv420p[v{i}]"
        );
        let a_filter = if meta.has_audio {
            format!(
                "[{i}:a]atrim=start={start:.6}:end={end:.6},asetpts=PTS-STARTPTS,aresample=44100[a{i}]"
            )
        } else {
            format!("aevalsrc=0:d={seg_dur:.6}:s=44100[a{i}]")
        };

        filter_parts.push(v_filter);
        filter_parts.push(a_filter);
        concat_inputs.push_str(&format!("[v{i}][a{i}]"));
    }

    filter_parts.push(format!(
        "{concat_inputs}concat=n={}:v=1:a=1[base_v][base_a]",
        segments.len()
    ));

    let (out_v, out_a) = if has_transition && !cut_times.is_empty() {
        let trans_dur = 0.256_f64;
        let num_cuts = cut_times.len();

        let v_splits: String = (0..num_cuts).map(|j| format!("[tv{j}]")).collect();
        let a_splits: String = (0..num_cuts).map(|j| format!("[ta{j}]")).collect();

        filter_parts.push(format!(
            "[{trans_idx}:v]scale={target_w}:{target_h},split={num_cuts}{v_splits}"
        ));
        filter_parts.push(format!(
            "[{trans_idx}:a]aresample=44100,asplit={num_cuts}{a_splits}"
        ));

        let mut last_v = "base_v".to_string();
        let mut audio_mix_inputs = "[base_a]".to_string();

        for (j, &c_time) in cut_times.iter().enumerate() {
            let delay = (c_time - (trans_dur / 2.0)).max(0.0);
            filter_parts.push(format!(
                "[tv{j}]setpts=PTS-STARTPTS+({delay:.6}/TB)[tv_shift{j}]"
            ));
            let next_v = format!("blend_v{j}");
            filter_parts.push(format!(
                "[{last_v}][tv_shift{j}]blend=all_mode='screen':enable='between(t,{delay:.6},{:.6})'[{next_v}]",
                delay + trans_dur
            ));
            last_v = next_v;

            let delay_ms = (delay * 1000.0).round() as u64;
            filter_parts.push(format!(
                "[ta{j}]adelay=delays='{delay_ms}|{delay_ms}':all=1[ta_shift{j}]"
            ));
            audio_mix_inputs.push_str(&format!("[ta_shift{j}]"));
        }

        filter_parts.push(format!(
            "{audio_mix_inputs}amix=inputs={}:duration=first:dropout_transition=0[blend_a]",
            num_cuts + 1
        ));

        (format!("[{last_v}]"), "[blend_a]".to_string())
    } else {
        ("[base_v]".to_string(), "[base_a]".to_string())
    };

    let map_a = if let Some(mp) = music_path.filter(|p| p.is_file()) {
        let music_idx = if has_transition {
            trans_idx + 1
        } else {
            trans_idx
        };
        args.push("-stream_loop".into());
        args.push("-1".into());
        args.push("-i".into());
        args.push(mp.to_string_lossy().into_owned());
        filter_parts.push(format!(
            "[{music_idx}:a]volume={music_volume:.4},aresample=44100[mus]"
        ));
        filter_parts.push(format!(
            "{out_a}[mus]amix=inputs=2:duration=first:dropout_transition=0[finala]"
        ));
        "[finala]".to_string()
    } else {
        out_a
    };

    let filtergraph = filter_parts.join(";");
    args.extend([
        "-filter_complex".into(),
        filtergraph,
        "-map".into(),
        out_v,
        "-map".into(),
        map_a,
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "fast".into(),
        "-crf".into(),
        "23".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-movflags".into(),
        "+faststart".into(),
        output_path.to_string_lossy().into_owned(),
    ]);

    Ok(CompileFfmpegPlan {
        args,
        output_path,
        target_width: target_w,
        target_height: target_h,
        has_transition,
    })
}

/// Synchronously trims, scales, concatenates, and mixes segments via an FFmpeg filtergraph.
pub fn compile_video_sync(
    options: &CompileOptions,
    app_config: &AppConfig,
    cancel: Option<&AtomicBool>,
    bins: &MediaBins,
) -> Result<PathBuf> {
    if options.segments.is_empty() {
        return Err(MediaError::InvalidInput(
            "no active segments to compile".into(),
        ));
    }

    if let Some(c) = cancel {
        if c.load(Ordering::Relaxed) {
            return Err(MediaError::Cancelled);
        }
    }

    let mut metas = Vec::with_capacity(options.segments.len());
    for seg in &options.segments {
        if !seg.path.is_file() {
            return Err(MediaError::InvalidInput(format!(
                "segment file does not exist: {}",
                seg.path.display()
            )));
        }
        metas.push(probe_video_metadata_with_bins(&seg.path, bins)?);
    }

    let out_path = if let Some(ref p) = options.output_path {
        p.clone()
    } else {
        std::fs::create_dir_all(&app_config.output_dir)?;
        let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
        app_config
            .output_dir
            .join(format!("temp_compiled_video_{short_id}.mp4"))
    };

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let transition_path = options
        .transition_video_path
        .as_deref()
        .or_else(|| {
            if app_config.transition_video_path.is_file() {
                Some(app_config.transition_video_path.as_path())
            } else {
                None
            }
        });

    let plan = build_compile_plan(
        &options.segments,
        &metas,
        options.music_path.as_deref(),
        options.music_volume,
        transition_path,
        out_path.clone(),
    )?;

    let mut cmd = Command::new(&bins.ffmpeg);
    cmd.args(&plan.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| MediaError::FfmpegFailed {
        stage: "compile_video_sync".to_string(),
        message: format!("failed to spawn '{}': {e}", bins.ffmpeg),
    })?;

    loop {
        if let Some(c) = cancel {
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&plan.output_path);
                return Err(MediaError::Cancelled);
            }
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let mut err = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    use std::io::Read;
                    let _ = stderr.read_to_string(&mut err);
                }
                return Err(MediaError::FfmpegFailed {
                    stage: "compile_video_sync".to_string(),
                    message: err.trim().to_string(),
                });
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    Ok(plan.output_path)
}
