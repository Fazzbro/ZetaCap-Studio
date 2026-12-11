use rayon::prelude::*;
use zetacap_core::{ZoomEasing, ZoomKeyframe};

/// Resampling kernel used for camera crop/zoom and affine framing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResampleFilter {
    #[default]
    Bilinear,
    Lanczos3,
}

/// Evaluated per-frame camera transform in normalized `[0.0, 1.0]` center coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFrameTransform {
    pub scale: f64,
    pub center_x_norm: f64,
    pub center_y_norm: f64,
    pub angle_deg: f64,
}

impl Default for CameraFrameTransform {
    fn default() -> Self {
        Self {
            scale: 1.0,
            center_x_norm: 0.5,
            center_y_norm: 0.5,
            angle_deg: 0.0,
        }
    }
}

impl CameraFrameTransform {
    pub fn is_identity(&self) -> bool {
        (self.scale - 1.0).abs() <= 0.0005 && self.angle_deg.abs() < 0.01
    }
}

#[inline]
fn pose_from_keyframe(kf: &ZoomKeyframe) -> CameraFrameTransform {
    CameraFrameTransform {
        scale: kf.scale.max(1.0),
        center_x_norm: kf.center_x.clamp(0.0, 1.0),
        center_y_norm: kf.center_y.clamp(0.0, 1.0),
        angle_deg: kf.angle_deg,
    }
}

/// Evaluates camera zoom/pan/tilt state at timestamp `t` across ordered `ZoomKeyframe`s in `O(log N)`.
///
/// Supports two keyframe representations seamlessly:
/// 1. Transition events where `end_time: Some(t_end)` specifies an eased transition from the
///    preceding keyframe state over `[time, t_end]`, holding at the keyframe state afterwards.
/// 2. Dense or sparse point keyframes where `end_time: None` interpolates to the next keyframe
///    (or holds if `easing == ZoomEasing::Instant`).
pub fn evaluate_zoom_keyframes(keyframes: &[ZoomKeyframe], t: f64) -> CameraFrameTransform {
    if keyframes.is_empty() {
        return CameraFrameTransform::default();
    }

    if keyframes.len() == 1 {
        let k = &keyframes[0];
        if let Some(t_end) = k.end_time {
            if t < k.time {
                return CameraFrameTransform::default();
            }
            if t < t_end && t_end > k.time {
                let alpha = k.easing.eval((t - k.time) / (t_end - k.time));
                return lerp_transform(
                    CameraFrameTransform::default(),
                    pose_from_keyframe(k),
                    alpha,
                );
            }
        }
        return pose_from_keyframe(k);
    }

    // Binary search for the first keyframe strictly after `t`
    let next_idx = keyframes.partition_point(|kf| kf.time <= t);
    if next_idx == 0 {
        let first = &keyframes[0];
        if first.end_time.is_some() && first.time > 0.0 {
            return CameraFrameTransform::default();
        }
        return pose_from_keyframe(first);
    }

    let prev_idx = next_idx - 1;
    let prev_kf = &keyframes[prev_idx];

    if let Some(t_end) = prev_kf.end_time {
        if t < t_end && t_end > prev_kf.time {
            let from_pose = if prev_idx > 0 {
                pose_from_keyframe(&keyframes[prev_idx - 1])
            } else {
                CameraFrameTransform::default()
            };
            let alpha = prev_kf.easing.eval((t - prev_kf.time) / (t_end - prev_kf.time));
            return lerp_transform(from_pose, pose_from_keyframe(prev_kf), alpha);
        }
        return pose_from_keyframe(prev_kf);
    }

    // Point keyframe interpolation to next keyframe if present and not Instant
    if next_idx < keyframes.len() {
        let next_kf = &keyframes[next_idx];
        if next_kf.end_time.is_none()
            && prev_kf.easing != ZoomEasing::Instant
            && next_kf.time > prev_kf.time
        {
            let alpha = prev_kf
                .easing
                .eval((t - prev_kf.time) / (next_kf.time - prev_kf.time));
            return lerp_transform(
                pose_from_keyframe(prev_kf),
                pose_from_keyframe(next_kf),
                alpha,
            );
        }
    }

    pose_from_keyframe(prev_kf)
}

fn lerp_transform(
    a: CameraFrameTransform,
    b: CameraFrameTransform,
    alpha: f64,
) -> CameraFrameTransform {
    let u = alpha.clamp(0.0, 1.0);
    CameraFrameTransform {
        scale: a.scale + (b.scale - a.scale) * u,
        center_x_norm: a.center_x_norm + (b.center_x_norm - a.center_x_norm) * u,
        center_y_norm: a.center_y_norm + (b.center_y_norm - a.center_y_norm) * u,
        angle_deg: a.angle_deg + (b.angle_deg - a.angle_deg) * u,
    }
}

/// Applies parallel camera crop/zoom (and optional affine roll angle) onto an RGBA8 buffer.
///
/// Matches `video_service.py::apply_auto_zoom_to_clip` and `backend_renderer.py::apply_dynamic_face_tracking`,
/// using subpixel sampling so smooth transitions never exhibit integer truncation jitter.
pub fn apply_camera_transform_rgba(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    transform: CameraFrameTransform,
    filter: ResampleFilter,
) {
    let expected_src = (src_w as usize) * (src_h as usize) * 4;
    let expected_dst = (dst_w as usize) * (dst_h as usize) * 4;
    if src.len() < expected_src || dst.len() < expected_dst || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }

    if transform.is_identity() && src_w == dst_w && src_h == dst_h {
        dst[..expected_dst].copy_from_slice(&src[..expected_dst]);
        return;
    }

    let scale = transform.scale.max(1.0);
    let sw = src_w as f64;
    let sh = src_h as f64;
    let dw = dst_w as f64;
    let dh = dst_h as f64;

    if transform.angle_deg.abs() < 0.01 {
        // Pure crop & zoom fast path (no rotation trig per pixel)
        let crop_w = (sw / scale).clamp(1.0, sw);
        let crop_h = (sh / scale).clamp(1.0, sh);

        let cx = transform.center_x_norm.clamp(0.0, 1.0) * sw;
        let cy = transform.center_y_norm.clamp(0.0, 1.0) * sh;

        let x1 = (cx - crop_w * 0.5).clamp(0.0, (sw - crop_w).max(0.0));
        let y1 = (cy - crop_h * 0.5).clamp(0.0, (sh - crop_h).max(0.0));

        let step_x = crop_w / dw;
        let step_y = crop_h / dh;
        let row_bytes = (dst_w as usize) * 4;

        dst[..expected_dst]
            .par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(dy, row)| {
                let sy = y1 + (dy as f64 + 0.5) * step_y - 0.5;
                for dx in 0..(dst_w as usize) {
                    let sx = x1 + (dx as f64 + 0.5) * step_x - 0.5;
                    let px = match filter {
                        ResampleFilter::Bilinear => sample_bilinear_rgba(src, src_w, src_h, sx, sy, false),
                        ResampleFilter::Lanczos3 => sample_lanczos3_rgba(src, src_w, src_h, sx, sy, false),
                    };
                    let idx = dx * 4;
                    row[idx..idx + 4].copy_from_slice(&px);
                }
            });
    } else {
        // Affine zoom + roll warp centered on `(cx, cy)` mapped to `(dst_w/2, dst_h/2)` with reflect borders.
        let cx = transform.center_x_norm.clamp(0.0, 1.0) * sw;
        let cy = transform.center_y_norm.clamp(0.0, 1.0) * sh;
        let rad = transform.angle_deg.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let inv_scale_x = (sw / dw) / scale;
        let inv_scale_y = (sh / dh) / scale;
        let half_dw = dw * 0.5;
        let half_dh = dh * 0.5;
        let row_bytes = (dst_w as usize) * 4;

        dst[..expected_dst]
            .par_chunks_mut(row_bytes)
            .enumerate()
            .for_each(|(dy, row)| {
                let oy = (dy as f64 + 0.5 - half_dh) * inv_scale_y;
                for dx in 0..(dst_w as usize) {
                    let ox = (dx as f64 + 0.5 - half_dw) * inv_scale_x;
                    // Inverse rotation (matches OpenCV positive CCW angle in image coords)
                    let sx = cx + ox * cos_a + oy * sin_a - 0.5;
                    let sy = cy - ox * sin_a + oy * cos_a - 0.5;
                    let px = match filter {
                        ResampleFilter::Bilinear => sample_bilinear_rgba(src, src_w, src_h, sx, sy, true),
                        ResampleFilter::Lanczos3 => sample_lanczos3_rgba(src, src_w, src_h, sx, sy, true),
                    };
                    let idx = dx * 4;
                    row[idx..idx + 4].copy_from_slice(&px);
                }
            });
    }
}

#[inline]
fn reflect_index(mut i: i32, len: i32) -> usize {
    if len <= 1 {
        return 0;
    }
    while i < 0 || i >= len {
        if i < 0 {
            i = -i;
        }
        if i >= len {
            i = 2 * len - 2 - i;
            if i < 0 {
                i = 0;
            }
        }
    }
    i as usize
}

#[inline]
fn clamp_index(i: i32, len: i32) -> usize {
    i.clamp(0, len - 1) as usize
}

#[inline]
fn fetch_rgba(src: &[u8], w: u32, h: u32, x: i32, y: i32, reflect: bool) -> [f32; 4] {
    let xi = if reflect {
        reflect_index(x, w as i32)
    } else {
        clamp_index(x, w as i32)
    };
    let yi = if reflect {
        reflect_index(y, h as i32)
    } else {
        clamp_index(y, h as i32)
    };
    let idx = (yi * (w as usize) + xi) * 4;
    [
        src[idx] as f32,
        src[idx + 1] as f32,
        src[idx + 2] as f32,
        src[idx + 3] as f32,
    ]
}

#[inline]
fn sample_bilinear_rgba(src: &[u8], w: u32, h: u32, sx: f64, sy: f64, reflect: bool) -> [u8; 4] {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let fx = (sx - x0 as f64) as f32;
    let fy = (sy - y0 as f64) as f32;

    let p00 = fetch_rgba(src, w, h, x0, y0, reflect);
    let p10 = fetch_rgba(src, w, h, x0 + 1, y0, reflect);
    let p01 = fetch_rgba(src, w, h, x0, y0 + 1, reflect);
    let p11 = fetch_rgba(src, w, h, x0 + 1, y0 + 1, reflect);

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    let mut out = [0u8; 4];
    for c in 0..4 {
        let v = p00[c] * w00 + p10[c] * w10 + p01[c] * w01 + p11[c] * w11;
        out[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

#[inline]
fn lanczos3_weight(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-6 {
        return 1.0;
    }
    if ax >= 3.0 {
        return 0.0;
    }
    let pi_x = std::f64::consts::PI * ax;
    let pi_x3 = pi_x / 3.0;
    (pi_x.sin() / pi_x) * (pi_x3.sin() / pi_x3)
}

#[inline]
fn sample_lanczos3_rgba(src: &[u8], w: u32, h: u32, sx: f64, sy: f64, reflect: bool) -> [u8; 4] {
    let x_base = sx.floor() as i32;
    let y_base = sy.floor() as i32;

    let mut wx = [0.0_f64; 6];
    let mut wy = [0.0_f64; 6];
    let mut sum_wx = 0.0_f64;
    let mut sum_wy = 0.0_f64;

    for i in 0..6 {
        let k = (i as i32) - 2;
        let vx = lanczos3_weight((x_base + k) as f64 - sx);
        let vy = lanczos3_weight((y_base + k) as f64 - sy);
        wx[i] = vx;
        wy[i] = vy;
        sum_wx += vx;
        sum_wy += vy;
    }

    if sum_wx > 0.0 {
        for v in &mut wx {
            *v /= sum_wx;
        }
    }
    if sum_wy > 0.0 {
        for v in &mut wy {
            *v /= sum_wy;
        }
    }

    let mut acc = [0.0_f64; 4];
    for j in 0..6 {
        let ky = y_base + (j as i32) - 2;
        let w_y = wy[j];
        if w_y == 0.0 {
            continue;
        }
        let mut row_acc = [0.0_f64; 4];
        for i in 0..6 {
            let kx = x_base + (i as i32) - 2;
            let w_x = wx[i];
            if w_x == 0.0 {
                continue;
            }
            let p = fetch_rgba(src, w, h, kx, ky, reflect);
            for c in 0..4 {
                row_acc[c] += (p[c] as f64) * w_x;
            }
        }
        for c in 0..4 {
            acc[c] += row_acc[c] * w_y;
        }
    }

    [
        acc[0].round().clamp(0.0, 255.0) as u8,
        acc[1].round().clamp(0.0, 255.0) as u8,
        acc[2].round().clamp(0.0, 255.0) as u8,
        acc[3].round().clamp(0.0, 255.0) as u8,
    ]
}
