use crate::compositor::{CaptionLayerSource, LayerPlacement, TimedOverlay};
use crate::error::{MediaError, Result};
use crate::process::configure_command;
use image::RgbaImage;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use zetacap_core::{MotionCue, RotoscopeWordMode};

fn map_placement(mode: RotoscopeWordMode) -> LayerPlacement {
    match mode {
        RotoscopeWordMode::BehindSpeaker => LayerPlacement::BehindSpeaker,
        RotoscopeWordMode::OutlineOverSubject => LayerPlacement::OutlineOverSubject,
        _ => LayerPlacement::InFrontOfSpeaker,
    }
}

/// Deterministic 64-bit FNV-1a hex key for caching baked Remotion RGBA frame sequences.
pub fn cue_cache_key(cue: &MotionCue, width: u32, height: u32, fps: f64) -> String {
    let payload = serde_json::json!({
        "preset": cue.preset,
        "duration_sec": (cue.duration_sec * 1000.0).round(),
        "x_offset": cue.x_offset,
        "y_offset": cue.y_offset,
        "scale": (cue.scale * 1000.0).round(),
        "motion_blur": cue.motion_blur,
        "props": cue.props,
        "width": width,
        "height": height,
        "fps": (fps * 100.0).round(),
    });
    let s = serde_json::to_string(&payload).unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Locates the `cinetic-renderer/` Remotion project directory.
pub fn find_cinetic_renderer_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("cinetic-renderer"));
            if let Some(p1) = dir.parent() {
                candidates.push(p1.join("cinetic-renderer"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("cinetic-renderer"));
        if let Some(p1) = cwd.parent() {
            candidates.push(p1.join("cinetic-renderer"));
            if let Some(p2) = p1.parent() {
                candidates.push(p2.join("cinetic-renderer"));
            }
        }
    }
    candidates.push(PathBuf::from(r"d:\Python_Projects\captions\cinetic-renderer"));
    candidates
        .into_iter()
        .find(|p| p.join("render-cue.mjs").is_file())
}

fn collect_sorted_png_frames(dir: &Path) -> Vec<PathBuf> {
    let mut indexed: BTreeMap<(usize, String), PathBuf> = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let is_png = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.eq_ignore_ascii_case("png"))
            .unwrap_or(false);
        if !is_png {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let digits: String = stem.chars().filter(|c| c.is_ascii_digit()).collect();
        let num = digits.parse::<usize>().unwrap_or(usize::MAX);
        indexed.insert((num, stem), p);
    }
    indexed.into_values().collect()
}

/// Bakes `MotionCue` entries into cached transparent RGBA PNG sequences via `cinetic-renderer`
/// (Remotion 4) and wraps each as a `TimedOverlay` for `zetacap-media::compositor`.
pub fn bake_motion_cues_to_overlays(
    cues: &[MotionCue],
    width: u32,
    height: u32,
    fps: f64,
    cache_root: &Path,
    progress_cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>,
) -> Result<Vec<TimedOverlay>> {
    if cues.is_empty() {
        return Ok(Vec::new());
    }
    let renderer_dir = find_cinetic_renderer_dir().ok_or_else(|| {
        MediaError::InvalidInput(
            "cinetic-renderer/render-cue.mjs not found; cannot bake motion graphics".to_string(),
        )
    })?;
    std::fs::create_dir_all(cache_root)?;

    let mut overlays = Vec::with_capacity(cues.len());
    let eff_fps = if fps > 0.0 { fps } else { 30.0 };

    for (idx, cue) in cues.iter().enumerate() {
        if cue.placement == RotoscopeWordMode::Deleted || cue.duration_sec <= 0.05 {
            continue;
        }
        if let Some(cb) = progress_cb {
            cb(
                0.16 + 0.04 * (idx as f32 / cues.len().max(1) as f32),
                &format!("Baking motion graphic {}/{} ({})...", idx + 1, cues.len(), cue.preset),
            );
        }

        let key = cue_cache_key(cue, width, height, eff_fps);
        let cue_dir = cache_root.join(&key);
        let manifest = cue_dir.join("_manifest.json");

        if !manifest.is_file() {
            std::fs::create_dir_all(&cue_dir)?;
            let cue_json_path = cue_dir.join("cue.json");
            let json_bytes = serde_json::to_vec_pretty(cue)?;
            std::fs::write(&cue_json_path, json_bytes)?;

            let mut cmd = Command::new("node");
            cmd.current_dir(&renderer_dir)
                .arg("render-cue.mjs")
                .arg("--cue-json")
                .arg(&cue_json_path)
                .arg("--out-dir")
                .arg(&cue_dir)
                .arg("--width")
                .arg(width.to_string())
                .arg("--height")
                .arg(height.to_string())
                .arg("--fps")
                .arg(format!("{eff_fps:.2}"));
            configure_command(&mut cmd);

            let out = cmd.output().map_err(|e| MediaError::FfmpegFailed {
                stage: "cinetic_motion".to_string(),
                message: format!("Failed spawning node render-cue.mjs: {e}"),
            })?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                return Err(MediaError::FfmpegFailed {
                    stage: "cinetic_motion".to_string(),
                    message: format!("Motion graphic render failed for '{}': {}", cue.preset, stderr),
                });
            }
        }

        let frame_paths = collect_sorted_png_frames(&cue_dir);
        if frame_paths.is_empty() {
            continue;
        }

        let frames_arc = Arc::new(frame_paths);
        let last_cached: Arc<Mutex<Option<(usize, RgbaImage)>>> = Arc::new(Mutex::new(None));
        let start_sec = cue.start_sec.max(0.0);
        let end_sec = start_sec + cue.duration_sec.max(0.1);
        let placement = map_placement(cue.placement);

        let source = CaptionLayerSource::Dynamic(Arc::new(move |local_t: f64| {
            let idx = ((local_t.max(0.0)) * eff_fps).floor() as usize;
            let clamped = idx.min(frames_arc.len().saturating_sub(1));
            if let Ok(guard) = last_cached.lock() {
                if let Some((cached_idx, ref img)) = *guard {
                    if cached_idx == clamped {
                        return Some(img.clone());
                    }
                }
            }
            let img = image::open(&frames_arc[clamped]).ok()?.to_rgba8();
            if let Ok(mut guard) = last_cached.lock() {
                *guard = Some((clamped, img.clone()));
            }
            Some(img)
        }));

        overlays.push(TimedOverlay {
            start_sec,
            end_sec,
            x: 0,
            y: 0,
            placement,
            source,
        });
    }

    Ok(overlays)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cue_cache_key_is_deterministic_and_sensitive_to_changes() {
        let mut cue = MotionCue::default();
        let k1 = cue_cache_key(&cue, 1080, 1920, 30.0);
        let k2 = cue_cache_key(&cue, 1080, 1920, 30.0);
        assert_eq!(k1, k2);

        cue.preset = "odometer_metric".to_string();
        let k3 = cue_cache_key(&cue, 1080, 1920, 30.0);
        assert_ne!(k1, k3);
    }
}
