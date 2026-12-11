use crate::font::LoadedFont;
use crate::text_renderer::{alpha_composite_at, gaussian_blur_rgba};
use image::RgbaImage;
use rayon::prelude::*;
use tiny_skia::{Pixmap, PixmapPaint, Transform};
use zetacap_core::TextAnimationStyle;

/// Bounce easing matching `animation_service.py::ease_out_back`.
#[inline]
pub fn ease_out_back(progress: f64) -> f64 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    let p = progress - 1.0;
    1.0 + c3 * p.powi(3) + c1 * p.powi(2)
}

/// Critically damped spring interpolation (`w = 8.0`) matching `text_effect.py::smooth_spring`.
#[inline]
pub fn smooth_spring(t: f64) -> f64 {
    smooth_spring_with_w(t, 8.0)
}

/// Critically damped spring interpolation with configurable angular frequency `w`.
#[inline]
pub fn smooth_spring_with_w(t: f64, w: f64) -> f64 {
    1.0 - (-w * t).exp() * (1.0 + w * t)
}

/// Kinetic zoom bounce starting at 75%, overshooting ~115%, settling at 100%.
#[inline]
pub fn get_spring_scale(t: f64, duration: f64) -> f64 {
    if duration <= 0.0 || t >= duration {
        return 1.0;
    }
    let p = (t / duration).clamp(0.0, 1.0);
    1.0 - 0.25 * (1.0 - p).powi(3) + 1.5 * p * (1.0 - p).powi(2)
}

/// Rotational tilt overshoot starting around `start_angle` degrees and settling smoothly at `0.0`.
#[inline]
pub fn get_entry_tilt(t: f64, duration: f64, start_angle: f64) -> f64 {
    if duration <= 0.0 || t >= duration {
        return 0.0;
    }
    let p = (t / duration).clamp(0.0, 1.0);
    start_angle * (1.0 - p).powi(2)
}

/// Pop-in rise position interpolation matching `animation_service.py::make_rise_anim`.
#[inline]
pub fn make_rise_position(
    base_x: f64,
    base_y: f64,
    t: f64,
    chunk_duration: f64,
    travel_dist: f64,
    offset_x: f64,
    offset_y: f64,
) -> (f64, f64) {
    let anim_dur = chunk_duration.min(0.25).max(1e-4);
    let progress = (t / anim_dur).clamp(0.0, 1.0);
    let eased = if progress < 1.0 {
        ease_out_back(progress)
    } else {
        1.0
    };
    let start_y = base_y + travel_dist;
    let current_y = start_y - (travel_dist * eased);
    (base_x + offset_x, current_y + offset_y)
}

/// Computes horizontal wipe alpha multiplier in `[0.0, 1.0]` at column `x` for quadratic left-to-right wipe.
#[inline]
pub fn wipe_alpha_at(x: u32, width: u32, t: f64, duration: f64, feather_width: u32) -> f32 {
    if duration <= 0.0 || t >= duration || width == 0 {
        return 1.0;
    }
    let raw = (t / duration).clamp(0.0, 1.0);
    let progress = 1.0 - (1.0 - raw).powi(2);
    let current_w = ((width as f64) * progress) as u32;
    if x >= current_w {
        return 0.0;
    }
    let feather_start = current_w.saturating_sub(feather_width);
    if x < feather_start || current_w <= feather_start {
        return 1.0;
    }
    let span = (current_w - feather_start).max(1) as f32;
    let pos = (x - feather_start) as f32;
    (1.0 - (pos / span)).clamp(0.0, 1.0)
}

/// Applies the quadratic left-to-right feathered wipe filter (`Classic Wipe (Default)`) to an `RgbaImage`.
pub fn apply_wipe_filter(
    img: &RgbaImage,
    t: f64,
    duration: f64,
    feather_width: u32,
) -> RgbaImage {
    let (w, h) = img.dimensions();
    if duration <= 0.0 || t >= duration || w == 0 || h == 0 {
        return img.clone();
    }

    let col_multipliers: Vec<f32> = (0..w)
        .map(|x| wipe_alpha_at(x, w, t, duration, feather_width))
        .collect();

    let mut out = img.clone();
    let w_usize = w as usize;
    out.as_mut()
        .par_chunks_mut(w_usize * 4)
        .for_each(|row| {
            for (x, &m) in col_multipliers.iter().enumerate() {
                let oi = x * 4;
                if m == 0.0 {
                    row[oi] = 0;
                    row[oi + 1] = 0;
                    row[oi + 2] = 0;
                    row[oi + 3] = 0;
                } else if m < 1.0 {
                    row[oi + 3] = ((row[oi + 3] as f32) * m).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
    out
}

/// Applies subpixel scale and tilt rotation around the image center using `tiny-skia`.
pub fn transform_rgba_scale_tilt(img: &RgbaImage, scale: f64, angle_deg: f64) -> RgbaImage {
    if (scale - 1.0).abs() < 1e-4 && angle_deg.abs() < 1e-4 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let Some(src_pix) = rgba_to_premul_pixmap(img) else {
        return img.clone();
    };
    let Some(mut dst_pix) = Pixmap::new(w, h) else {
        return img.clone();
    };

    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let transform = Transform::from_translate(-cx, -cy)
        .post_scale(scale as f32, scale as f32)
        .post_rotate(angle_deg as f32)
        .post_translate(cx, cy);

    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: tiny_skia::BlendMode::SourceOver,
        quality: tiny_skia::FilterQuality::Bilinear,
    };
    dst_pix.draw_pixmap(0, 0, src_pix.as_ref(), &paint, transform, None);
    premul_pixmap_to_rgba(&dst_pix)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KineticPreset {
    FadeInBlur,
    Slide,
}

#[derive(Debug, Clone)]
struct KineticSlice {
    x_offset: i32,
    image: RgbaImage,
}

/// Pre-sliced physics-based staggered text animation layer matching `text_effect.py::TextEffect`.
#[derive(Debug, Clone)]
pub struct KineticTextEffect {
    pub full_img: RgbaImage,
    pub preset: KineticPreset,
    pub stagger_step: f64,
    pub segment_duration: f64,
    slices: Vec<KineticSlice>,
}

impl KineticTextEffect {
    /// Builds a `KineticTextEffect` calibrated to `chunk_duration` (matching `backend_renderer.py`).
    pub fn from_style(
        full_img: RgbaImage,
        text: &str,
        font: &LoadedFont,
        font_size: f32,
        pad: u32,
        tracking: f32,
        style: TextAnimationStyle,
        chunk_duration: f64,
    ) -> Self {
        let (preset, per_word) = match style {
            TextAnimationStyle::FadeInBlur => (KineticPreset::FadeInBlur, false),
            TextAnimationStyle::Slide | TextAnimationStyle::ClassicWipe => {
                (KineticPreset::Slide, true)
            }
        };

        let num_units = if per_word {
            text.split(' ').count().max(1)
        } else {
            text.chars().count().max(1)
        };
        let dur = chunk_duration.max(0.1);
        let desired_stagger = (dur * 0.4) / (num_units.saturating_sub(1)).max(1) as f64;
        let desired_segment = dur * 0.5;
        let speed_reveal = 0.15 / desired_stagger.max(1e-4);
        let speed_segment = 0.7 / desired_segment.max(1e-4);

        Self::new_with_params(
            full_img,
            text,
            font,
            font_size,
            pad,
            tracking,
            preset,
            per_word,
            speed_reveal,
            speed_segment,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_params(
        full_img: RgbaImage,
        text: &str,
        font: &LoadedFont,
        font_size: f32,
        pad: u32,
        tracking: f32,
        preset: KineticPreset,
        per_word: bool,
        speed_reveal: f64,
        speed_segment: f64,
    ) -> Self {
        let stagger_step = 0.15 / if speed_reveal > 0.0 { speed_reveal } else { 1.0 };
        let segment_duration = 0.7 / if speed_segment > 0.0 { speed_segment } else { 1.0 };
        let (w, h) = full_img.dimensions();
        let ranges = font.compute_slice_ranges(text, font_size, tracking, pad, w, per_word);

        let slices = if ranges.is_empty() && w > 0 && h > 0 {
            vec![KineticSlice {
                x_offset: 0,
                image: full_img.clone(),
            }]
        } else {
            ranges
                .into_iter()
                .map(|(x1, x2)| {
                    let sw = x2 - x1;
                    let mut crop = RgbaImage::new(sw, h);
                    for y in 0..h {
                        for x in 0..sw {
                            crop.put_pixel(x, y, *full_img.get_pixel(x1 + x, y));
                        }
                    }
                    KineticSlice {
                        x_offset: x1 as i32,
                        image: crop,
                    }
                })
                .collect()
        };

        Self {
            full_img,
            preset,
            stagger_step,
            segment_duration,
            slices,
        }
    }

    /// Returns `true` when every character/word slice has completed its spring settle.
    pub fn is_settled(&self, t: f64) -> bool {
        (0..self.slices.len())
            .all(|i| (t - (i as f64) * self.stagger_step) >= self.segment_duration)
    }

    /// Renders the animated RGBA layer frame at local clip timestamp `t >= 0.0`.
    pub fn render_frame(&self, t: f64) -> RgbaImage {
        let t = t.max(0.0);
        if self.is_settled(t) || self.slices.is_empty() {
            return self.full_img.clone();
        }

        let (w, h) = self.full_img.dimensions();
        let global_fade_time = (self.segment_duration * 0.5).min(0.2);
        let global_opacity = if global_fade_time > 0.0 {
            (t / global_fade_time).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let rendered_slices: Vec<Option<(i32, i32, RgbaImage)>> = self
            .slices
            .par_iter()
            .enumerate()
            .map(|(i, slice)| {
                let local_t = t - (i as f64) * self.stagger_step;
                let progress = if local_t <= 0.0 {
                    0.0
                } else if local_t >= self.segment_duration {
                    1.0
                } else {
                    smooth_spring(local_t / self.segment_duration).clamp(0.0, 1.0)
                };

                let (blur_radius, y_offset, opacity) = match self.preset {
                    KineticPreset::FadeInBlur => (
                        (20.0 * (1.0 - progress)).max(0.0),
                        40.0 * (1.0 - progress),
                        (255.0 * global_opacity).round().clamp(0.0, 255.0) as u8,
                    ),
                    KineticPreset::Slide => (
                        0.0,
                        40.0 * (1.0 - progress),
                        (255.0 * progress).round().clamp(0.0, 255.0) as u8,
                    ),
                };

                if opacity == 0 {
                    return None;
                }

                let mut working = slice.image.clone();
                if opacity < 255 {
                    let scale = opacity as f32 / 255.0;
                    for px in working.pixels_mut() {
                        px.0[3] = ((px.0[3] as f32) * scale).round().clamp(0.0, 255.0) as u8;
                    }
                }
                if blur_radius > 0.5 {
                    working = gaussian_blur_rgba(&working, blur_radius as f32);
                }

                Some((slice.x_offset, y_offset.round() as i32, working))
            })
            .collect();

        let mut frame = RgbaImage::new(w, h);
        for item in rendered_slices.into_iter().flatten() {
            alpha_composite_at(&mut frame, &item.2, item.0, item.1);
        }
        frame
    }
}

/// Convenience animation function supporting `ClassicWipe`, `FadeInBlur`, and `Slide`.
#[allow(clippy::too_many_arguments)]
pub fn animate_caption_layer(
    img: &RgbaImage,
    text: &str,
    font: &LoadedFont,
    font_size: f32,
    pad: u32,
    tracking: f32,
    style: TextAnimationStyle,
    t: f64,
    chunk_duration: f64,
) -> RgbaImage {
    match style {
        TextAnimationStyle::ClassicWipe => {
            let wipe_dur = (chunk_duration * 0.8).min(0.35);
            apply_wipe_filter(img, t, wipe_dur, 35)
        }
        TextAnimationStyle::FadeInBlur | TextAnimationStyle::Slide => {
            let effect = KineticTextEffect::from_style(
                img.clone(),
                text,
                font,
                font_size,
                pad,
                tracking,
                style,
                chunk_duration,
            );
            effect.render_frame(t)
        }
    }
}

fn rgba_to_premul_pixmap(img: &RgbaImage) -> Option<Pixmap> {
    let (w, h) = img.dimensions();
    let mut pixmap = Pixmap::new(w, h)?;
    let dst = pixmap.data_mut();
    for (dst_px, src_px) in dst.chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
        let a = src_px[3] as f32 / 255.0;
        dst_px[0] = (src_px[0] as f32 * a).round().clamp(0.0, 255.0) as u8;
        dst_px[1] = (src_px[1] as f32 * a).round().clamp(0.0, 255.0) as u8;
        dst_px[2] = (src_px[2] as f32 * a).round().clamp(0.0, 255.0) as u8;
        dst_px[3] = src_px[3];
    }
    Some(pixmap)
}

fn premul_pixmap_to_rgba(pixmap: &Pixmap) -> RgbaImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for (dst_px, src_px) in out.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
        let a_u8 = src_px[3];
        if a_u8 == 0 {
            continue;
        }
        if a_u8 == 255 {
            dst_px.copy_from_slice(src_px);
            continue;
        }
        let a = a_u8 as f32 / 255.0;
        dst_px[0] = (src_px[0] as f32 / a).round().clamp(0.0, 255.0) as u8;
        dst_px[1] = (src_px[1] as f32 / a).round().clamp(0.0, 255.0) as u8;
        dst_px[2] = (src_px[2] as f32 / a).round().clamp(0.0, 255.0) as u8;
        dst_px[3] = a_u8;
    }
    RgbaImage::from_raw(w, h, out).unwrap_or_else(|| RgbaImage::new(w, h))
}
