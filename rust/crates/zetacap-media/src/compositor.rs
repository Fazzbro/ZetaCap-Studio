use crate::audio::{compute_sfx_events, mix_audio_with_sfx_to_wav, resolve_sfx_path};
use crate::decode::{
    canvas_dimensions_for_aspect, generate_solid_canvas_frame, DecodeConfig, PixelFormat,
    VideoFrameDecoder,
};
use crate::encoder::{EncodeConfig, VideoCodecPreference, VideoPipeEncoder};
use crate::error::{MediaError, Result};
use crate::probe::{probe_video_metadata_with_bins, VideoMetadata};
use crate::process::MediaBins;
use crate::transform::{
    apply_camera_transform_rgba, evaluate_zoom_keyframes, CameraFrameTransform, ResampleFilter,
};
use image::{imageops, RgbaImage};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zetacap_core::{
    AppConfig, CaptionChunk, ColorGradeStyle, OutputMode, RenderSettings, TextAnimationStyle,
    ZoomKeyframe,
};

/// Z-order placement relative to the rotoscoped speaker foreground mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayerPlacement {
    BehindSpeaker,
    #[default]
    InFrontOfSpeaker,
    OutlineOverSubject,
}

/// Overlay image source for a timed caption or custom rotoscope layer.
pub enum CaptionLayerSource {
    /// Pre-rendered static RGBA image animated via `ClassicWipe`, `FadeInBlur`, or `Slide`.
    Static {
        image: RgbaImage,
        animation: TextAnimationStyle,
    },
    /// Dynamic per-local-time RGBA frame generator (e.g., character/word staggered `zetacap-vfx` `TextEffect`).
    Dynamic(Arc<dyn Fn(f64) -> Option<RgbaImage> + Send + Sync>),
}

/// Timed caption or graphic overlay positioned on the output canvas.
pub struct TimedOverlay {
    pub start_sec: f64,
    pub end_sec: f64,
    pub x: i32,
    pub y: i32,
    pub placement: LayerPlacement,
    pub source: CaptionLayerSource,
}

impl TimedOverlay {
    pub fn static_overlay(
        image: RgbaImage,
        x: i32,
        y: i32,
        start_sec: f64,
        end_sec: f64,
        placement: LayerPlacement,
        animation: TextAnimationStyle,
    ) -> Self {
        Self {
            start_sec,
            end_sec,
            x,
            y,
            placement,
            source: CaptionLayerSource::Static { image, animation },
        }
    }

    pub fn is_active_at(&self, t: f64) -> bool {
        t >= self.start_sec && t <= self.end_sec
    }

    /// Evaluates the overlay RGBA frame at timeline time `t` (with animation applied).
    pub fn frame_at(&self, t: f64) -> Option<RgbaImage> {
        if !self.is_active_at(t) {
            return None;
        }
        let dur = (self.end_sec - self.start_sec).max(0.1);
        let local_t = (t - self.start_sec).max(0.0);

        match &self.source {
            CaptionLayerSource::Static { image, animation } => {
                let mut frame = image.clone();
                match animation {
                    TextAnimationStyle::ClassicWipe => {
                        let wipe_dur = 0.35_f64.min(dur * 0.8);
                        let (fw, fh) = frame.dimensions();
                        apply_classic_wipe_rgba(
                            frame.as_mut(),
                            fw,
                            fh,
                            local_t,
                            wipe_dur,
                            35,
                        );
                    }
                    TextAnimationStyle::Slide => {
                        let anim_dur = 0.35_f64.min(dur * 0.5);
                        let p = if anim_dur > 0.0 && local_t < anim_dur {
                            smooth_spring(local_t / anim_dur)
                        } else {
                            1.0
                        };
                        if p < 0.999 {
                            scale_alpha_rgba(frame.as_mut(), p as f32);
                        }
                    }
                    TextAnimationStyle::FadeInBlur => {
                        let anim_dur = 0.35_f64.min(dur * 0.5);
                        if anim_dur > 0.0 && local_t < anim_dur {
                            let p = smooth_spring(local_t / anim_dur);
                            let sigma = (20.0 * (1.0 - p)).max(0.0) as f32;
                            if sigma > 0.4 {
                                frame = imageops::blur(&frame, sigma * 0.35);
                            }
                            let fade = (local_t / (anim_dur * 0.5)).clamp(0.0, 1.0) as f32;
                            scale_alpha_rgba(frame.as_mut(), fade);
                        }
                    }
                }
                Some(frame)
            }
            CaptionLayerSource::Dynamic(generator) => generator(local_t),
        }
    }

    /// Computes `(x, y)` including any vertical entrance offset (e.g. Slide / FadeInBlur rise).
    pub fn position_at(&self, t: f64) -> (i32, i32) {
        let dur = (self.end_sec - self.start_sec).max(0.1);
        let local_t = (t - self.start_sec).max(0.0);
        match &self.source {
            CaptionLayerSource::Static { animation, .. }
                if matches!(animation, TextAnimationStyle::Slide | TextAnimationStyle::FadeInBlur) =>
            {
                let anim_dur = 0.35_f64.min(dur * 0.5);
                if anim_dur > 0.0 && local_t < anim_dur {
                    let p = smooth_spring(local_t / anim_dur);
                    let dy = (40.0 * (1.0 - p)).round() as i32;
                    return (self.x, self.y + dy);
                }
                (self.x, self.y)
            }
            _ => (self.x, self.y),
        }
    }
}

/// Critically damped spring easing matching `project/services/text_effect.py::smooth_spring`.
#[inline]
pub fn smooth_spring(t: f64) -> f64 {
    let t = t.max(0.0);
    let w = 8.0;
    1.0 - (-w * t).exp() * (1.0 + w * t)
}

/// Applies left-to-right quadratic ease-out wipe with horizontal alpha feathering.
///
/// Mirrors `project/services/animation_service.py::apply_wipe_filter`.
pub fn apply_classic_wipe_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    local_t: f64,
    wipe_dur: f64,
    feather_width: u32,
) {
    if wipe_dur <= 0.0 || local_t >= wipe_dur || width == 0 || height == 0 {
        return;
    }
    let progress = (local_t / wipe_dur).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - progress).powi(2);
    let current_w = ((width as f64) * eased) as u32;
    if current_w >= width {
        return;
    }

    let fw = feather_width.min(current_w);
    let feather_start = current_w.saturating_sub(fw);
    let row_bytes = (width as usize) * 4;

    rgba.par_chunks_mut(row_bytes).for_each(|row| {
        if feather_start < current_w {
            let span = (current_w - feather_start) as f32;
            for x in feather_start..current_w {
                let ramp = if span > 1.0 {
                    1.0 - ((x - feather_start) as f32 / (span - 1.0))
                } else {
                    0.0
                }
                .clamp(0.0, 1.0);
                let idx = (x as usize) * 4;
                row[idx + 3] = ((row[idx + 3] as f32) * ramp).round().clamp(0.0, 255.0) as u8;
            }
        }
        let zero_start = (current_w as usize) * 4;
        row[zero_start..].fill(0);
    });
}

fn scale_alpha_rgba(rgba: &mut [u8], scale: f32) {
    let s = scale.clamp(0.0, 1.0);
    for px in rgba.chunks_exact_mut(4) {
        px[3] = ((px[3] as f32) * s).round().clamp(0.0, 255.0) as u8;
    }
}

/// Alpha-composites `src` RGBA8 buffer onto `dst` RGBA8 buffer at `(pos_x, pos_y)`, clipping off-screen bounds.
///
/// Mirrors `backend_renderer.py::alpha_composite_onto` and handles negative positions safely.
pub fn alpha_composite_rgba_onto(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    pos_x: i32,
    pos_y: i32,
) {
    if dst_w == 0 || dst_h == 0 || src_w == 0 || src_h == 0 {
        return;
    }

    let x1 = pos_x.max(0);
    let y1 = pos_y.max(0);
    let x2 = (pos_x.saturating_add(src_w as i32)).min(dst_w as i32);
    let y2 = (pos_y.saturating_add(src_h as i32)).min(dst_h as i32);

    if x2 <= x1 || y2 <= y1 {
        return;
    }

    let cx1 = (x1 - pos_x) as usize;
    let cy1 = (y1 - pos_y) as usize;
    let span_w = (x2 - x1) as usize;
    let y1_u = y1 as usize;
    let y2_u = y2 as usize;
    let x1_u = x1 as usize;
    let dst_stride = (dst_w as usize) * 4;
    let src_stride = (src_w as usize) * 4;

    dst[y1_u * dst_stride..y2_u * dst_stride]
        .par_chunks_mut(dst_stride)
        .enumerate()
        .for_each(|(row_off, dst_row)| {
            let sy = cy1 + row_off;
            let src_row = &src[sy * src_stride..(sy + 1) * src_stride];
            for dx in 0..span_w {
                let s_idx = (cx1 + dx) * 4;
                let sa = src_row[s_idx + 3];
                if sa == 0 {
                    continue;
                }
                let d_idx = (x1_u + dx) * 4;
                if sa == 255 {
                    dst_row[d_idx..d_idx + 4].copy_from_slice(&src_row[s_idx..s_idx + 4]);
                } else {
                    let a = sa as u32;
                    let inv_a = 255 - a;
                    dst_row[d_idx] =
                        ((src_row[s_idx] as u32 * a + dst_row[d_idx] as u32 * inv_a + 127) / 255)
                            as u8;
                    dst_row[d_idx + 1] = ((src_row[s_idx + 1] as u32 * a
                        + dst_row[d_idx + 1] as u32 * inv_a
                        + 127)
                        / 255) as u8;
                    dst_row[d_idx + 2] = ((src_row[s_idx + 2] as u32 * a
                        + dst_row[d_idx + 2] as u32 * inv_a
                        + 127)
                        / 255) as u8;
                    dst_row[d_idx + 3] =
                        (a + (dst_row[d_idx + 3] as u32 * inv_a + 127) / 255).min(255) as u8;
                }
            }
        });
}

/// Foreground speaker alpha matte returned by a rotoscope segmentation provider (e.g., RVM in `zetacap-ai`).
#[derive(Debug, Clone)]
pub struct RotoscopeMaskFrame {
    pub width: u32,
    pub height: u32,
    /// Alpha values in `[0.0, 1.0]`, length `width * height`.
    pub alpha: Vec<f32>,
}

/// Trait for providing per-frame foreground speaker mattes for Layer-2 text-behind-subject compositing.
pub trait RotoscopeMaskProvider: Send {
    fn mask_for_frame(
        &mut self,
        frame_idx: u64,
        timestamp_sec: f64,
        src_rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Option<RotoscopeMaskFrame>>;
}

/// No-op rotoscope mask provider when rotoscoping is disabled.
#[derive(Debug, Default)]
pub struct NoRotoscope;

impl RotoscopeMaskProvider for NoRotoscope {
    fn mask_for_frame(
        &mut self,
        _frame_idx: u64,
        _timestamp_sec: f64,
        _src_rgba: &[u8],
        _width: u32,
        _height: u32,
    ) -> Result<Option<RotoscopeMaskFrame>> {
        Ok(None)
    }
}

/// Trait for per-frame LUT or color-grading transforms applied during compositing.
///
/// Allows `zetacap-vfx`'s 3D `.cube` LUT grader to plug into `zetacap-media` seamlessly.
pub trait FrameColorGrader: Send + Sync {
    fn grade_frame_rgba(&self, rgba: &mut [u8], width: u32, height: u32);
}

/// No-op color grader used when `ColorGradeStyle::None`.
#[derive(Debug, Default)]
pub struct NoColorGrade;

impl FrameColorGrader for NoColorGrade {
    fn grade_frame_rgba(&self, _rgba: &mut [u8], _width: u32, _height: u32) {}
}

/// Color grader delegating 3D `.cube` LUT trilinear interpolation and auto-contrast to `zetacap-vfx`.
#[derive(Debug, Clone)]
pub struct VfxColorGrader {
    style: ColorGradeStyle,
    lut: Option<zetacap_vfx::CubeLut>,
}

impl VfxColorGrader {
    /// Resolves and loads the `.cube` LUT for `style` (or prepares `AutoCorrect`) via `zetacap-vfx`.
    pub fn new(
        style: ColorGradeStyle,
        custom_lut_path: Option<&str>,
        app_config: &AppConfig,
    ) -> Result<Self> {
        let lut = zetacap_vfx::CubeLut::resolve_and_load(style, custom_lut_path, app_config)?;
        Ok(Self { style, lut })
    }

    /// Creates a `VfxColorGrader` from a pre-loaded `zetacap_vfx::CubeLut`.
    pub fn from_lut(lut: zetacap_vfx::CubeLut) -> Self {
        Self {
            style: ColorGradeStyle::CustomUpload,
            lut: Some(lut),
        }
    }
}

impl FrameColorGrader for VfxColorGrader {
    fn grade_frame_rgba(&self, rgba: &mut [u8], _width: u32, _height: u32) {
        match self.style {
            ColorGradeStyle::None => {}
            ColorGradeStyle::AutoCorrect => {
                zetacap_vfx::apply_auto_correct_bytes(rgba, 4);
            }
            _ => {
                if let Some(ref lut) = self.lut {
                    lut.apply_to_rgba_bytes(rgba);
                }
            }
        }
    }
}

fn resolve_line_placement(
    line_roto: zetacap_core::RotoscopeWordMode,
    settings: &RenderSettings,
) -> (LayerPlacement, bool) {
    use zetacap_core::RotoscopeWordMode;
    let roto_main = settings.rotoscope_enable && settings.custom_roto_text.trim().is_empty();
    let style_behind = settings.rotoscope_style.contains("Text Behind Speaker");
    let style_outline = settings.rotoscope_style.contains("Outline Over Subject");

    let has_outline = line_roto == RotoscopeWordMode::OutlineOverSubject;
    let is_in_front = line_roto == RotoscopeWordMode::InFrontOfSpeaker;
    let is_behind = line_roto == RotoscopeWordMode::BehindSpeaker;

    let behind = !is_in_front && (is_behind || (roto_main && (style_behind || style_outline || has_outline)));
    let placement = if behind {
        LayerPlacement::BehindSpeaker
    } else {
        LayerPlacement::InFrontOfSpeaker
    };
    let needs_outline = roto_main && (style_outline || has_outline);
    (placement, needs_outline)
}

fn build_line_overlay_source(
    layer_img: RgbaImage,
    text: &str,
    font_source: &str,
    font_upload: Option<&str>,
    font_size: u32,
    pad: u32,
    tracking: f32,
    anim_style: TextAnimationStyle,
    chunk_dur: f64,
    vfx: &zetacap_vfx::VfxEngine,
) -> CaptionLayerSource {
    if matches!(anim_style, TextAnimationStyle::FadeInBlur | TextAnimationStyle::Slide) {
        if let Ok(loaded_font) = vfx
            .fonts
            .load_font(Some(font_source), font_upload, &vfx.config)
        {
            let effect = Arc::new(zetacap_vfx::KineticTextEffect::from_style(
                layer_img,
                text,
                &loaded_font,
                font_size as f32,
                pad,
                tracking,
                anim_style,
                chunk_dur,
            ));
            return CaptionLayerSource::Dynamic(Arc::new(move |local_t| {
                Some(effect.render_frame(local_t))
            }));
        }
    }
    CaptionLayerSource::Static {
        image: layer_img,
        animation: anim_style,
    }
}

/// Renders all `CaptionChunk`s and optional custom rotoscope text via `zetacap-vfx` into `TimedOverlay`s
/// ready for `render_pipeline`.
pub fn build_vfx_overlays(
    chunks: &[CaptionChunk],
    canvas_w: u32,
    canvas_h: u32,
    settings: &RenderSettings,
    vfx: &zetacap_vfx::VfxEngine,
) -> Result<Vec<TimedOverlay>> {
    let mut overlays = Vec::new();

    for chunk in chunks {
        let block = vfx.render_chunk(chunk, canvas_w, canvas_h, settings)?;
        let eff_style = chunk.resolved_style.as_deref().unwrap_or(settings);
        let dur = chunk.duration();
        let (top_placement, top_outline) =
            resolve_line_placement(chunk.top_line.rotoscope_override, settings);

        // Background box sits at same Z-order as top line
        if let Some((bg_img, bx, by)) = block.bg_box {
            overlays.push(TimedOverlay {
                start_sec: chunk.start,
                end_sec: chunk.end,
                x: bx,
                y: by,
                placement: top_placement,
                source: CaptionLayerSource::Dynamic(Arc::new(move |_| Some(bg_img.clone()))),
            });
        }

        // Top line
        if !chunk.top_line.text.trim().is_empty() {
            let src = build_line_overlay_source(
                block.top_layer,
                &chunk.top_line.text,
                &block.top_font_source,
                block.top_font_upload.as_deref(),
                block.top_font_size,
                block.top_pad,
                block.top_tracking,
                eff_style.text_animation_style,
                dur,
                vfx,
            );
            overlays.push(TimedOverlay {
                start_sec: chunk.start,
                end_sec: chunk.end,
                x: block.top_pos.0,
                y: block.top_pos.1,
                placement: top_placement,
                source: src,
            });

            if top_outline {
                let mut out_style = zetacap_vfx::TextLayerStyle {
                    font_source: block.top_font_source.clone(),
                    font_upload: block.top_font_upload.clone(),
                    font_size: block.top_font_size,
                    tracking: block.top_tracking.round() as i32,
                    top_hex: eff_style.t1_top.clone(),
                    mid_hex: eff_style.t1_mid.clone(),
                    bot_hex: eff_style.t1_bot.clone(),
                    shadow_hex: eff_style.t1_shadow.clone(),
                    gloss_intensity: eff_style.gloss_intensity as f32,
                    show_shadow: false,
                    shadow_depth: eff_style.shadow_depth,
                    shadow_step_x: eff_style.shadow_step_x,
                    shadow_step_y: eff_style.shadow_step_y,
                    outline_only: true,
                    stroke_width: settings.rotoscope_outline_width.max(1) as u32,
                    show_glow: eff_style.show_glow,
                    glow_hex: eff_style.t1_glow.clone(),
                    glow_strength: eff_style.glow_strength as f32,
                    highlight_word: None,
                };
                if let Some((ref t, ref m, ref b)) = chunk.top_line.color_override {
                    out_style.top_hex = t.clone();
                    out_style.mid_hex = m.clone();
                    out_style.bot_hex = b.clone();
                }
                let out_img = zetacap_vfx::build_extruded_text_layer(
                    &chunk.top_line.text,
                    &out_style,
                    &vfx.fonts,
                    &vfx.config,
                    None,
                )?;
                overlays.push(TimedOverlay::static_overlay(
                    out_img,
                    block.top_pos.0,
                    block.top_pos.1,
                    chunk.start,
                    chunk.end,
                    LayerPlacement::OutlineOverSubject,
                    TextAnimationStyle::ClassicWipe,
                ));
            }
        }

        // Bottom line
        if let (Some(bot_line), Some(bot_img), Some(bot_pos)) = (
            chunk.bottom_line.as_ref(),
            block.bottom_layer,
            block.bottom_pos,
        ) {
            if !bot_line.text.trim().is_empty() {
                let (bot_placement, bot_outline) =
                    resolve_line_placement(bot_line.rotoscope_override, settings);
                let src = build_line_overlay_source(
                    bot_img,
                    &bot_line.text,
                    &block.bottom_font_source,
                    block.bottom_font_upload.as_deref(),
                    block.bottom_font_size,
                    block.bottom_pad,
                    block.bottom_tracking,
                    eff_style.text_animation_style,
                    dur,
                    vfx,
                );
                overlays.push(TimedOverlay {
                    start_sec: chunk.start,
                    end_sec: chunk.end,
                    x: bot_pos.0,
                    y: bot_pos.1,
                    placement: bot_placement,
                    source: src,
                });

                if bot_outline {
                    let mut out_style = zetacap_vfx::TextLayerStyle {
                        font_source: block.bottom_font_source.clone(),
                        font_upload: block.bottom_font_upload.clone(),
                        font_size: block.bottom_font_size,
                        tracking: block.bottom_tracking.round() as i32,
                        top_hex: eff_style.t2_top.clone(),
                        mid_hex: eff_style.t2_mid.clone(),
                        bot_hex: eff_style.t2_bot.clone(),
                        shadow_hex: eff_style.t2_shadow.clone(),
                        gloss_intensity: eff_style.gloss_intensity as f32,
                        show_shadow: false,
                        shadow_depth: eff_style.shadow_depth,
                        shadow_step_x: eff_style.shadow_step_x,
                        shadow_step_y: eff_style.shadow_step_y,
                        outline_only: true,
                        stroke_width: settings.rotoscope_outline_width.max(1) as u32,
                        show_glow: eff_style.show_glow,
                        glow_hex: eff_style.t2_glow.clone(),
                        glow_strength: eff_style.glow_strength as f32,
                        highlight_word: None,
                    };
                    if let Some((ref t, ref m, ref b)) = bot_line.color_override {
                        out_style.top_hex = t.clone();
                        out_style.mid_hex = m.clone();
                        out_style.bot_hex = b.clone();
                    }
                    let out_img = zetacap_vfx::build_extruded_text_layer(
                        &bot_line.text,
                        &out_style,
                        &vfx.fonts,
                        &vfx.config,
                        None,
                    )?;
                    overlays.push(TimedOverlay::static_overlay(
                        out_img,
                        bot_pos.0,
                        bot_pos.1,
                        chunk.start,
                        chunk.end,
                        LayerPlacement::OutlineOverSubject,
                        TextAnimationStyle::ClassicWipe,
                    ));
                }
            }
        }
    }

    // Custom Rotoscope Text (Layer 2: Behind Speaker)
    if let Some((custom_img, cx, cy)) = zetacap_vfx::render_custom_rotoscope_layer(
        settings,
        canvas_w,
        canvas_h,
        &vfx.fonts,
        &vfx.config,
    )? {
        overlays.push(TimedOverlay {
            start_sec: settings.rotoscope_start_sec,
            end_sec: settings.rotoscope_end_sec,
            x: cx,
            y: cy,
            placement: LayerPlacement::BehindSpeaker,
            source: CaptionLayerSource::Dynamic(Arc::new(move |_| Some(custom_img.clone()))),
        });
    }

    Ok(overlays)
}

/// Applies rotoscope foreground subject matte (`pha`) over the behind-speaker composite.
///
/// Applies the `(pha - 0.06) / 0.94` spill-fringe cleanup threshold from `backend_renderer.py` line 3073,
/// using original ungraded/graded `src_rgba` pixels rather than synthetic RVM foreground estimates.
pub fn composite_rotoscope_foreground(
    behind_comp: &mut [u8],
    src_rgba: &[u8],
    mask: &RotoscopeMaskFrame,
    width: u32,
    height: u32,
) {
    let pixel_count = (width as usize) * (height as usize);
    if behind_comp.len() < pixel_count * 4
        || src_rgba.len() < pixel_count * 4
        || mask.alpha.len() < pixel_count
    {
        return;
    }

    behind_comp[..pixel_count * 4]
        .par_chunks_mut(4)
        .enumerate()
        .for_each(|(idx, dst_px)| {
            let raw_a = mask.alpha[idx];
            let a = ((raw_a - 0.06) / 0.94).clamp(0.0, 1.0);
            if a <= 0.001 {
                return;
            }
            let s_idx = idx * 4;
            if a >= 0.999 {
                dst_px[0] = src_rgba[s_idx];
                dst_px[1] = src_rgba[s_idx + 1];
                dst_px[2] = src_rgba[s_idx + 2];
            } else {
                let inv_a = 1.0 - a;
                dst_px[0] = (src_rgba[s_idx] as f32 * a + dst_px[0] as f32 * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                dst_px[1] = (src_rgba[s_idx + 1] as f32 * a + dst_px[1] as f32 * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                dst_px[2] = (src_rgba[s_idx + 2] as f32 * a + dst_px[2] as f32 * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        });
}

/// Composes a single RGBA frame at timestamp `t`.
pub fn compose_single_frame(
    base_src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    t: f64,
    camera: CameraFrameTransform,
    resample: ResampleFilter,
    color_grader: &dyn FrameColorGrader,
    overlays: &[TimedOverlay],
    rotoscope_mask: Option<&RotoscopeMaskFrame>,
    enable_3d_parallax: bool,
) -> Vec<u8> {
    let dst_len = (dst_w as usize) * (dst_h as usize) * 4;
    let mut base_frame = vec![0u8; dst_len];

    // 1. Camera crop/zoom/affine transform
    apply_camera_transform_rgba(
        base_src_rgba,
        src_w,
        src_h,
        &mut base_frame,
        dst_w,
        dst_h,
        camera,
        resample,
    );

    // 2. Color grading (3D LUT)
    color_grader.grade_frame_rgba(&mut base_frame, dst_w, dst_h);

    // Save foreground clean frame if rotoscoping is active on this frame
    let has_roto_mask = rotoscope_mask.is_some();
    let fg_clean = if has_roto_mask {
        Some(base_frame.clone())
    } else {
        None
    };

    // 3. Behind-speaker layers (Layer 2)
    for ov in overlays
        .iter()
        .filter(|o| o.placement == LayerPlacement::BehindSpeaker && o.is_active_at(t))
    {
        if let Some(ov_img) = ov.frame_at(t) {
            let (ox, oy) = ov.position_at(t);
            alpha_composite_rgba_onto(
                &mut base_frame,
                dst_w,
                dst_h,
                ov_img.as_raw(),
                ov_img.width(),
                ov_img.height(),
                ox,
                oy,
            );
        }
    }

    // 4. Optional 3D parallax + rotoscope speaker foreground (Layer 3) + Outline Over Subject
    if let (Some(mask), Some(clean_fg)) = (rotoscope_mask, fg_clean.as_ref()) {
        if enable_3d_parallax {
            let bg_scale = (1.05 - (t / 3.0) * 0.05).max(1.0);
            let bg_shift_norm = ((t / 3.0) * 30.0) / (dst_w.max(1) as f64);
            let mut parallax_bg = vec![0u8; dst_len];
            apply_camera_transform_rgba(
                &base_frame,
                dst_w,
                dst_h,
                &mut parallax_bg,
                dst_w,
                dst_h,
                CameraFrameTransform {
                    scale: bg_scale,
                    center_x_norm: (0.5 - bg_shift_norm).clamp(0.0, 1.0),
                    center_y_norm: 0.5,
                    angle_deg: 0.0,
                },
                resample,
            );
            base_frame = parallax_bg;
        }

        composite_rotoscope_foreground(&mut base_frame, clean_fg, mask, dst_w, dst_h);

        if enable_3d_parallax {
            let fg_scale = 1.0 + (t / 3.0) * 0.05;
            let fg_shift_norm = (-(t / 3.0) * 20.0) / (dst_w.max(1) as f64);
            let mut parallax_fg = vec![0u8; dst_len];
            apply_camera_transform_rgba(
                &base_frame,
                dst_w,
                dst_h,
                &mut parallax_fg,
                dst_w,
                dst_h,
                CameraFrameTransform {
                    scale: fg_scale,
                    center_x_norm: (0.5 - fg_shift_norm).clamp(0.0, 1.0),
                    center_y_norm: 0.5,
                    angle_deg: 0.0,
                },
                resample,
            );
            base_frame = parallax_fg;
        }

        for ov in overlays
            .iter()
            .filter(|o| o.placement == LayerPlacement::OutlineOverSubject && o.is_active_at(t))
        {
            if let Some(ov_img) = ov.frame_at(t) {
                let (ox, oy) = ov.position_at(t);
                alpha_composite_rgba_onto(
                    &mut base_frame,
                    dst_w,
                    dst_h,
                    ov_img.as_raw(),
                    ov_img.width(),
                    ov_img.height(),
                    ox,
                    oy,
                );
            }
        }
    }

    // 5. In-front-of-speaker layers (Layer 4)
    for ov in overlays
        .iter()
        .filter(|o| o.placement == LayerPlacement::InFrontOfSpeaker && o.is_active_at(t))
    {
        if let Some(ov_img) = ov.frame_at(t) {
            let (ox, oy) = ov.position_at(t);
            alpha_composite_rgba_onto(
                &mut base_frame,
                dst_w,
                dst_h,
                ov_img.as_raw(),
                ov_img.width(),
                ov_img.height(),
                ox,
                oy,
            );
        }
    }

    base_frame
}

/// Complete inputs for executing a full video render via `render_pipeline`.
pub struct RenderPipelineRequest<'a> {
    pub settings: &'a RenderSettings,
    pub app_config: &'a AppConfig,
    pub output_path: PathBuf,
    pub chunks: &'a [CaptionChunk],
    pub overlays: &'a [TimedOverlay],
    pub zoom_keyframes: &'a [ZoomKeyframe],
    pub color_grader: Option<&'a dyn FrameColorGrader>,
    pub rotoscope: Option<&'a mut dyn RotoscopeMaskProvider>,
    pub resample_filter: ResampleFilter,
    pub codec_preference: Option<VideoCodecPreference>,
    pub batch_size: usize,
    pub bins: MediaBins,
    pub cancel: Arc<AtomicBool>,
    pub progress_cb: Option<&'a (dyn Fn(f32, &str) + Send + Sync)>,
}

/// Summary returned after a successful render.
#[derive(Debug, Clone)]
pub struct RenderPipelineResult {
    pub output_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames_rendered: u64,
    pub codec_used: String,
    pub had_audio: bool,
    pub sfx_events_mixed: usize,
}

fn emit_progress(cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>, pct: f32, msg: &str) {
    if let Some(f) = cb {
        f(pct.clamp(0.0, 1.0), msg);
    }
}

fn check_cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(MediaError::Cancelled)
    } else {
        Ok(())
    }
}

/// Executes the full decode -> parallel `rayon` composite -> audio/SFX mix -> FFmpeg encode pipeline.
pub fn render_pipeline(mut req: RenderPipelineRequest<'_>) -> Result<RenderPipelineResult> {
    check_cancelled(&req.cancel)?;
    emit_progress(req.progress_cb, 0.05, "Probing media streams...");

    let input_video = req
        .settings
        .input_video
        .as_deref()
        .map(Path::new)
        .filter(|p| p.is_file());
    let input_audio = req
        .settings
        .input_audio
        .as_deref()
        .map(Path::new)
        .filter(|p| p.is_file());

    if input_video.is_none() && input_audio.is_none() {
        return Err(MediaError::InvalidInput(
            "either input_video or input_audio must point to an existing file".into(),
        ));
    }

    if req.settings.output_mode == OutputMode::BurnIn && input_video.is_none() {
        return Err(MediaError::InvalidInput(
            "Burn-In output mode requires an existing input_video".into(),
        ));
    }

    let video_meta: Option<VideoMetadata> = match input_video {
        Some(vp) => Some(probe_video_metadata_with_bins(vp, &req.bins)?),
        None => None,
    };
    let audio_meta: Option<VideoMetadata> = match input_audio {
        Some(ap) => Some(probe_video_metadata_with_bins(ap, &req.bins)?),
        None => None,
    };

    let (canvas_w, canvas_h, fps, duration, base_has_audio, base_audio_path) =
        if let Some(ref vm) = video_meta {
            let (cw, ch) = if req.settings.output_mode == OutputMode::BurnIn {
                (vm.width, vm.height)
            } else {
                (vm.width, vm.height)
            };
            let fps = if vm.fps > 0.0 { vm.fps } else { 30.0 };
            let (has_a, a_path) = if let Some(ap) = input_audio {
                (
                    audio_meta.as_ref().is_some_and(|am| am.has_audio),
                    Some(ap.to_path_buf()),
                )
            } else {
                (vm.has_audio, input_video.map(Path::to_path_buf))
            };
            (cw, ch, fps, vm.duration, has_a, a_path)
        } else {
            let am = audio_meta.as_ref().expect("input_audio checked above");
            let (cw, ch) = canvas_dimensions_for_aspect(req.settings.audio_aspect);
            (
                cw,
                ch,
                30.0,
                am.duration,
                am.has_audio,
                input_audio.map(Path::to_path_buf),
            )
        };

    if canvas_w == 0 || canvas_h == 0 {
        return Err(MediaError::InvalidInput(
            "resolved canvas width/height must be > 0".into(),
        ));
    }

    check_cancelled(&req.cancel)?;
    emit_progress(req.progress_cb, 0.15, "Preparing audio & SFX track...");

    // Compute SFX cue schedule & mix WAV if needed
    let sfx_events = compute_sfx_events(req.chunks, &req.settings.sfx);
    let sfx_path = resolve_sfx_path(&req.settings.sfx, req.app_config);
    let temp_wav_holder: Option<tempfile::NamedTempFile>;
    let final_audio_path: Option<PathBuf>;
    let mixed_sfx_count: usize;

    if !sfx_events.is_empty() && sfx_path.is_some() {
        let tmp_wav = tempfile::Builder::new()
            .prefix("zetacap_mix_")
            .suffix(".wav")
            .tempfile()?;
        let wav_path = tmp_wav.path().to_path_buf();
        let produced = mix_audio_with_sfx_to_wav(
            if base_has_audio {
                base_audio_path.as_deref()
            } else {
                None
            },
            duration,
            sfx_path.as_deref(),
            &sfx_events,
            &wav_path,
            &req.bins,
        )?;
        if produced {
            mixed_sfx_count = sfx_events.len();
            final_audio_path = Some(wav_path);
            temp_wav_holder = Some(tmp_wav);
        } else {
            mixed_sfx_count = 0;
            final_audio_path = None;
            temp_wav_holder = None;
        }
    } else if base_has_audio {
        mixed_sfx_count = 0;
        final_audio_path = base_audio_path;
        temp_wav_holder = None;
    } else {
        mixed_sfx_count = 0;
        final_audio_path = None;
        temp_wav_holder = None;
    }

    check_cancelled(&req.cancel)?;

    // Resolve color grader (caller-supplied grader or zetacap-vfx VfxColorGrader)
    let owned_vfx_grader =
        if req.color_grader.is_none() && req.settings.output_mode == OutputMode::BurnIn {
            Some(VfxColorGrader::new(
                req.settings.color_grade_style,
                req.settings.custom_lut_path.as_deref(),
                req.app_config,
            )?)
        } else {
            None
        };
    let no_grade = NoColorGrade;
    let active_grader: &dyn FrameColorGrader = if let Some(g) = req.color_grader {
        g
    } else if let Some(ref grader) = owned_vfx_grader {
        grader
    } else {
        &no_grade
    };

    // Determine encoder codec & pixel format
    let codec_pref = req.codec_preference.unwrap_or(match req.settings.output_mode {
        OutputMode::TransparentMov => VideoCodecPreference::ProRes4444Alpha,
        OutputMode::BurnIn | OutputMode::GreenScreenMatte => {
            VideoCodecPreference::AutoNvencWithFallback
        }
    });

    let mut enc_cfg = EncodeConfig::new(canvas_w, canvas_h, fps, &req.output_path);
    enc_cfg.pix_fmt = PixelFormat::Rgba32;
    enc_cfg.audio_path = final_audio_path.clone();
    enc_cfg.codec = codec_pref;

    let mut encoder = VideoPipeEncoder::start(&enc_cfg, &req.bins)?;
    let codec_used = encoder.selected_codec().to_string();

    emit_progress(
        req.progress_cb,
        0.25,
        &format!("Compositing & encoding frames ({codec_used})..."),
    );

    let batch_size = req.batch_size.max(1);
    let mut frames_rendered = 0u64;

    if req.settings.output_mode == OutputMode::BurnIn {
        let vp = input_video.expect("burn-in video verified above");
        let vm = video_meta.as_ref().expect("burn-in meta verified above");
        let mut decoder = VideoFrameDecoder::open_with_metadata(
            vp,
            vm,
            DecodeConfig {
                pix_fmt: PixelFormat::Rgba32,
                target_size: None,
                target_fps: None,
                start_sec: None,
                duration_sec: None,
            },
            &req.bins,
        )?;
        let total_est = vm.frame_count.max(1);

        loop {
            if req.cancel.load(Ordering::Relaxed) {
                decoder.cancel();
                encoder.abort();
                drop(temp_wav_holder);
                return Err(MediaError::Cancelled);
            }

            let raw_batch = decoder.read_batch(batch_size)?;
            if raw_batch.is_empty() {
                break;
            }

            let batch_start_idx = frames_rendered;

            // Optional sequential rotoscope mask generation for frames inside rotoscope window
            let mut roto_masks: Vec<Option<RotoscopeMaskFrame>> = Vec::with_capacity(raw_batch.len());
            if let Some(ref mut roto_provider) = req.rotoscope {
                for (offset, src_frame) in raw_batch.iter().enumerate() {
                    if req.cancel.load(Ordering::Relaxed) {
                        decoder.cancel();
                        encoder.abort();
                        drop(temp_wav_holder);
                        return Err(MediaError::Cancelled);
                    }
                    let f_idx = batch_start_idx + offset as u64;
                    let t = (f_idx as f64) / fps;
                    let in_window = req.settings.rotoscope_enable
                        && t >= req.settings.rotoscope_start_sec
                        && t <= req.settings.rotoscope_end_sec;
                    let mask = if in_window {
                        roto_provider.mask_for_frame(f_idx, t, src_frame, canvas_w, canvas_h)?
                    } else {
                        None
                    };
                    roto_masks.push(mask);
                }
            } else {
                roto_masks.resize_with(raw_batch.len(), || None);
            }

            // Parallel Rayon compositing across batch
            let rendered_batch: Vec<Vec<u8>> = raw_batch
                .par_iter()
                .zip(roto_masks.par_iter())
                .enumerate()
                .map(|(offset, (src_frame, mask_opt))| {
                    let f_idx = batch_start_idx + offset as u64;
                    let t = (f_idx as f64) / fps;
                    let cam = evaluate_zoom_keyframes(req.zoom_keyframes, t);
                    compose_single_frame(
                        src_frame,
                        canvas_w,
                        canvas_h,
                        canvas_w,
                        canvas_h,
                        t,
                        cam,
                        req.resample_filter,
                        active_grader,
                        req.overlays,
                        mask_opt.as_ref(),
                        req.settings.enable_3d_parallax,
                    )
                })
                .collect();

            for frame_rgba in &rendered_batch {
                if req.cancel.load(Ordering::Relaxed) {
                    decoder.cancel();
                    encoder.abort();
                    drop(temp_wav_holder);
                    return Err(MediaError::Cancelled);
                }
                encoder.write_frame(frame_rgba)?;
                frames_rendered += 1;
            }

            let pct = 0.25 + 0.70 * ((frames_rendered as f32) / (total_est as f32)).min(1.0);
            emit_progress(
                req.progress_cb,
                pct,
                &format!("Rendered {frames_rendered}/{total_est} frames"),
            );
        }
    } else {
        // GreenScreenMatte (#00FF00) or TransparentMov ([0,0,0,0])
        let fill_rgba = match req.settings.output_mode {
            OutputMode::GreenScreenMatte => [0, 255, 0, 255],
            OutputMode::TransparentMov => [0, 0, 0, 0],
            OutputMode::BurnIn => unreachable!(),
        };
        let total_frames = ((duration * fps).round().max(1.0)) as u64;
        let canvas_template = generate_solid_canvas_frame(canvas_w, canvas_h, fill_rgba);

        let mut frame_cursor = 0u64;
        while frame_cursor < total_frames {
            if req.cancel.load(Ordering::Relaxed) {
                encoder.abort();
                drop(temp_wav_holder);
                return Err(MediaError::Cancelled);
            }

            let count = (batch_size as u64).min(total_frames - frame_cursor) as usize;
            let rendered_batch: Vec<Vec<u8>> = (0..count)
                .into_par_iter()
                .map(|offset| {
                    let f_idx = frame_cursor + offset as u64;
                    let t = (f_idx as f64) / fps;
                    let mut out = canvas_template.clone();
                    for ov in req.overlays.iter().filter(|o| o.is_active_at(t)) {
                        if let Some(ov_img) = ov.frame_at(t) {
                            let (ox, oy) = ov.position_at(t);
                            alpha_composite_rgba_onto(
                                &mut out,
                                canvas_w,
                                canvas_h,
                                ov_img.as_raw(),
                                ov_img.width(),
                                ov_img.height(),
                                ox,
                                oy,
                            );
                        }
                    }
                    out
                })
                .collect();

            for frame_rgba in &rendered_batch {
                if req.cancel.load(Ordering::Relaxed) {
                    encoder.abort();
                    drop(temp_wav_holder);
                    return Err(MediaError::Cancelled);
                }
                encoder.write_frame(frame_rgba)?;
                frames_rendered += 1;
            }

            frame_cursor += count as u64;
            let pct = 0.25 + 0.70 * ((frames_rendered as f32) / (total_frames as f32)).min(1.0);
            emit_progress(
                req.progress_cb,
                pct,
                &format!("Rendered {frames_rendered}/{total_frames} frames"),
            );
        }
    }

    check_cancelled(&req.cancel)?;
    emit_progress(req.progress_cb, 0.96, "Finalizing output file...");
    let final_out = encoder.finish()?;
    drop(temp_wav_holder);
    emit_progress(req.progress_cb, 1.0, "Done!");

    Ok(RenderPipelineResult {
        output_path: final_out,
        width: canvas_w,
        height: canvas_h,
        fps,
        frames_rendered,
        codec_used,
        had_audio: final_audio_path.is_some(),
        sfx_events_mixed: mixed_sfx_count,
    })
}
