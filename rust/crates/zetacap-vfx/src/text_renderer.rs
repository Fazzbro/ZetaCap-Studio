use crate::color::{
    hex_to_rgba, parse_hex_rgb_or_default, sample_vertical_gradient_row, GradientStops,
};
use crate::error::Result;
use crate::font::{mask_bbox, resolve_workspace_asset, FontRegistry};
use image::{imageops, GrayImage, Rgba, RgbaImage};
use rayon::prelude::*;
use std::path::Path;
use zetacap_core::{AppConfig, CaptionChunk, MultiFontMode, RenderSettings, VerticalAlignment};

/// Per-line rendering configuration for the 3D extruded kinetic typography engine.
#[derive(Debug, Clone)]
pub struct TextLayerStyle {
    pub font_source: String,
    pub font_upload: Option<String>,
    pub font_size: u32,
    pub tracking: i32,
    pub top_hex: String,
    pub mid_hex: String,
    pub bot_hex: String,
    pub shadow_hex: String,
    pub gloss_intensity: f32,
    pub show_shadow: bool,
    pub shadow_depth: i32,
    pub shadow_step_x: i32,
    pub shadow_step_y: i32,
    pub outline_only: bool,
    pub stroke_width: u32,
    pub show_glow: bool,
    pub glow_hex: String,
    pub glow_strength: f32,
    pub highlight_word: Option<String>,
}

impl Default for TextLayerStyle {
    fn default() -> Self {
        Self {
            font_source: "Poppins Bold".to_string(),
            font_upload: None,
            font_size: 135,
            tracking: -5,
            top_hex: "#FFD56B".to_string(),
            mid_hex: "#FF7300".to_string(),
            bot_hex: "#E53900".to_string(),
            shadow_hex: "#1A0000".to_string(),
            gloss_intensity: 0.7,
            show_shadow: true,
            shadow_depth: 3,
            shadow_step_x: 1,
            shadow_step_y: 1,
            outline_only: false,
            stroke_width: 3,
            show_glow: true,
            glow_hex: "#FF7300".to_string(),
            glow_strength: 1.0,
            highlight_word: None,
        }
    }
}

/// Complete rendered stacked caption block (plus separated lines/box for kinetic animations).
#[derive(Debug, Clone)]
pub struct RenderedCaptionBlock {
    /// Combined RGBA image of background box (if enabled) + top line + bottom line.
    pub image: RgbaImage,
    /// Destination X coordinate of `image` on the full video canvas.
    pub x: i32,
    /// Destination Y coordinate of `image` on the full video canvas.
    pub y: i32,
    /// Individual top line RGBA layer (with padding).
    pub top_layer: RgbaImage,
    /// Destination `(x, y)` of `top_layer` on the full video canvas.
    pub top_pos: (i32, i32),
    /// Effective tracking (px) used for the top line.
    pub top_tracking: f32,
    /// Effective pad (px) used for the top line.
    pub top_pad: u32,
    /// Effective scaled font size (px) used for the top line.
    pub top_font_size: u32,
    /// Effective resolved font path for top line.
    pub top_font_source: String,
    pub top_font_upload: Option<String>,
    /// Optional bottom line RGBA layer (with padding).
    pub bottom_layer: Option<RgbaImage>,
    /// Destination `(x, y)` of `bottom_layer` on the full video canvas.
    pub bottom_pos: Option<(i32, i32)>,
    pub bottom_tracking: f32,
    pub bottom_pad: u32,
    pub bottom_font_size: u32,
    pub bottom_font_source: String,
    pub bottom_font_upload: Option<String>,
    /// Optional solid background box `(image, canvas_x, canvas_y)`.
    pub bg_box: Option<(RgbaImage, i32, i32)>,
}

/// Computes internal layer padding matching `backend_renderer.py`.
#[inline]
pub fn effective_layer_pad(show_glow: bool, glow_strength: f32) -> u32 {
    if show_glow {
        (45.0 + (glow_strength.max(0.0) * 40.0)).round() as u32
    } else {
        35
    }
}

/// Straight-alpha Porter-Duff `source-over` composite of `src` onto `dst` at `(dst_x, dst_y)`.
/// Safely clips outside `dst` bounds so negative offsets never panic.
pub fn alpha_composite_at(dst: &mut RgbaImage, src: &RgbaImage, dst_x: i32, dst_y: i32) {
    let (dw, dh) = dst.dimensions();
    let (sw, sh) = src.dimensions();
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return;
    }

    let x_start = dst_x.max(0);
    let y_start = dst_y.max(0);
    let x_end = (dst_x + sw as i32).min(dw as i32);
    let y_end = (dst_y + sh as i32).min(dh as i32);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    let copy_w = (x_end - x_start) as u32;
    let src_x0 = (x_start - dst_x) as u32;
    let dst_raw = dst.as_mut();
    let src_raw = src.as_raw();

    for y in y_start..y_end {
        let dy = y as u32;
        let sy = (y - dst_y) as u32;
        let dst_row_off = (dy * dw + x_start as u32) as usize * 4;
        let src_row_off = (sy * sw + src_x0) as usize * 4;

        for i in 0..copy_w as usize {
            let si = src_row_off + i * 4;
            let sa_u8 = src_raw[si + 3];
            if sa_u8 == 0 {
                continue;
            }
            let di = dst_row_off + i * 4;
            if sa_u8 == 255 {
                dst_raw[di..di + 4].copy_from_slice(&src_raw[si..si + 4]);
                continue;
            }

            let da_u8 = dst_raw[di + 3];
            if da_u8 == 0 {
                dst_raw[di..di + 4].copy_from_slice(&src_raw[si..si + 4]);
                continue;
            }

            let sa = sa_u8 as f32 / 255.0;
            let da = da_u8 as f32 / 255.0;
            let inv_sa = 1.0 - sa;
            let out_a = sa + da * inv_sa;
            if out_a <= 1e-6 {
                dst_raw[di..di + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            for c in 0..3 {
                let s_c = src_raw[si + c] as f32 * sa;
                let d_c = dst_raw[di + c] as f32 * da * inv_sa;
                dst_raw[di + c] = ((s_c + d_c) / out_a).round().clamp(0.0, 255.0) as u8;
            }
            dst_raw[di + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Fast parallel separable Gaussian blur on a single-channel `GrayImage`.
pub fn gaussian_blur_gray(src: &GrayImage, radius: f32) -> GrayImage {
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 || radius <= 0.1 {
        return src.clone();
    }

    let sigma = (radius / 2.0).max(0.5);
    let half = (sigma * 3.0).ceil() as usize;
    let mut kernel = Vec::with_capacity(half * 2 + 1);
    let mut sum = 0.0f32;
    for i in -(half as isize)..=(half as isize) {
        let val = (-0.5 * ((i as f32) / sigma).powi(2)).exp();
        kernel.push(val);
        sum += val;
    }
    for k in &mut kernel {
        *k /= sum;
    }

    let src_raw = src.as_raw();
    let w_usize = w as usize;
    let h_usize = h as usize;

    // Horizontal pass
    let mut horiz = vec![0.0f32; w_usize * h_usize];
    horiz
        .par_chunks_mut(w_usize)
        .enumerate()
        .for_each(|(y, out_row)| {
            let row = &src_raw[y * w_usize..(y + 1) * w_usize];
            for x in 0..w_usize {
                let mut acc = 0.0f32;
                for (ki, &kv) in kernel.iter().enumerate() {
                    let sx = (x as isize + ki as isize - half as isize)
                        .clamp(0, (w_usize - 1) as isize) as usize;
                    acc += (row[sx] as f32) * kv;
                }
                out_row[x] = acc;
            }
        });

    // Vertical pass
    let mut out = vec![0u8; w_usize * h_usize];
    out.par_chunks_mut(w_usize)
        .enumerate()
        .for_each(|(y, out_row)| {
            for x in 0..w_usize {
                let mut acc = 0.0f32;
                for (ki, &kv) in kernel.iter().enumerate() {
                    let sy = (y as isize + ki as isize - half as isize)
                        .clamp(0, (h_usize - 1) as isize) as usize;
                    acc += horiz[sy * w_usize + x] * kv;
                }
                out_row[x] = acc.round().clamp(0.0, 255.0) as u8;
            }
        });

    GrayImage::from_raw(w, h, out).unwrap_or_else(|| src.clone())
}

/// Fast parallel separable Gaussian blur on an `RgbaImage` (premultiplied to prevent dark halo fringes).
pub fn gaussian_blur_rgba(src: &RgbaImage, radius: f32) -> RgbaImage {
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 || radius <= 0.1 {
        return src.clone();
    }

    let sigma = (radius / 2.0).max(0.5);
    let half = (sigma * 3.0).ceil() as usize;
    let mut kernel = Vec::with_capacity(half * 2 + 1);
    let mut sum = 0.0f32;
    for i in -(half as isize)..=(half as isize) {
        let val = (-0.5 * ((i as f32) / sigma).powi(2)).exp();
        kernel.push(val);
        sum += val;
    }
    for k in &mut kernel {
        *k /= sum;
    }

    let src_raw = src.as_raw();
    let w_usize = w as usize;
    let h_usize = h as usize;

    let mut horiz = vec![0.0f32; w_usize * h_usize * 4];
    horiz
        .par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y, out_row)| {
            let row = &src_raw[y * w_usize * 4..(y + 1) * w_usize * 4];
            for x in 0..w_usize {
                let mut acc = [0.0f32; 4];
                for (ki, &kv) in kernel.iter().enumerate() {
                    let sx = (x as isize + ki as isize - half as isize)
                        .clamp(0, (w_usize - 1) as isize) as usize;
                    let si = sx * 4;
                    let a = row[si + 3] as f32 / 255.0;
                    acc[0] += (row[si] as f32 * a) * kv;
                    acc[1] += (row[si + 1] as f32 * a) * kv;
                    acc[2] += (row[si + 2] as f32 * a) * kv;
                    acc[3] += (row[si + 3] as f32) * kv;
                }
                let oi = x * 4;
                out_row[oi..oi + 4].copy_from_slice(&acc);
            }
        });

    let mut out = vec![0u8; w_usize * h_usize * 4];
    out.par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y, out_row)| {
            for x in 0..w_usize {
                let mut acc = [0.0f32; 4];
                for (ki, &kv) in kernel.iter().enumerate() {
                    let sy = (y as isize + ki as isize - half as isize)
                        .clamp(0, (h_usize - 1) as isize) as usize;
                    let si = (sy * w_usize + x) * 4;
                    acc[0] += horiz[si] * kv;
                    acc[1] += horiz[si + 1] * kv;
                    acc[2] += horiz[si + 2] * kv;
                    acc[3] += horiz[si + 3] * kv;
                }
                let oi = x * 4;
                let a = (acc[3] / 255.0).clamp(0.0, 1.0);
                if a > 1e-4 {
                    out_row[oi] = (acc[0] / a).round().clamp(0.0, 255.0) as u8;
                    out_row[oi + 1] = (acc[1] / a).round().clamp(0.0, 255.0) as u8;
                    out_row[oi + 2] = (acc[2] / a).round().clamp(0.0, 255.0) as u8;
                    out_row[oi + 3] = acc[3].round().clamp(0.0, 255.0) as u8;
                }
            }
        });

    RgbaImage::from_raw(w, h, out).unwrap_or_else(|| src.clone())
}

/// Builds a single 3D extruded plastic + specular gloss + glow + optional brush-highlighted text layer.
pub fn build_extruded_text_layer(
    text: &str,
    style: &TextLayerStyle,
    font_registry: &FontRegistry,
    config: &AppConfig,
    brush_asset_override: Option<&Path>,
) -> Result<RgbaImage> {
    if text.trim().is_empty() {
        return Ok(RgbaImage::new(10, 10));
    }

    let (font, fallback_font) = font_registry.load_font_for_text_with_fallback(
        text,
        Some(&style.font_source),
        style.font_upload.as_deref(),
        config,
    )?;

    let eff_pad = effective_layer_pad(style.show_glow, style.glow_strength);
    let extra_shadow_pad = if style.show_shadow && style.shadow_depth > 0 {
        let max_step = style.shadow_step_x.abs().max(style.shadow_step_y.abs()) as u32;
        (style.shadow_depth as u32) * max_step
    } else {
        0
    };
    let pad = eff_pad.max(extra_shadow_pad + 10);

    let text_mask = font.render_tight_text_mask_with_fallback(
        text,
        style.font_size as f32,
        style.tracking as f32,
        pad,
        style.outline_only,
        style.stroke_width.max(1),
        fallback_font.as_deref(),
    );
    let (w, h) = text_mask.dimensions();

    let stops = GradientStops::from_hex_or_default(
        &style.top_hex,
        &style.mid_hex,
        &style.bot_hex,
        GradientStops::new([255, 213, 107], [255, 115, 0], [229, 57, 0]),
    );
    let shadow_rgb = parse_hex_rgb_or_default(&style.shadow_hex, [26, 0, 0]);

    let (t_top, t_bot) = match mask_bbox(&text_mask) {
        Some((_, top, _, bot)) => (top as f32, bot as f32),
        None => (0.0, h as f32),
    };
    let t_h = (t_bot - t_top).max(1.0);
    let g_val = style.gloss_intensity.clamp(0.0, 2.5);

    // Parallel vertical gradient + specular gloss face fill
    let mask_raw = text_mask.as_raw();
    let w_usize = w as usize;
    let mut grad_raw = vec![0u8; w_usize * h as usize * 4];
    grad_raw
        .par_chunks_mut(w_usize * 4)
        .enumerate()
        .for_each(|(y, out_row)| {
            let ratio = ((y as f32 - t_top) / t_h).clamp(0.0, 1.0);
            let rgb = sample_vertical_gradient_row(ratio, stops, g_val, style.outline_only);
            let m_row = &mask_raw[y * w_usize..(y + 1) * w_usize];
            for x in 0..w_usize {
                let alpha = m_row[x];
                if alpha > 0 {
                    let oi = x * 4;
                    out_row[oi] = rgb[0];
                    out_row[oi + 1] = rgb[1];
                    out_row[oi + 2] = rgb[2];
                    out_row[oi + 3] = alpha;
                }
            }
        });

    let base_grad = RgbaImage::from_raw(w, h, grad_raw).unwrap_or_else(|| RgbaImage::new(w, h));
    if style.outline_only {
        return Ok(base_grad);
    }

    let mut composite = RgbaImage::new(w, h);

    // 1. Solid 3D Block Extrusion Shadow Stack (back-to-front with AO darkening)
    if style.show_shadow && style.shadow_depth > 0 {
        let depth = style.shadow_depth;
        for i in (1..=depth).rev() {
            let ao_factor =
                (1.0 - ((i as f32 / depth.max(1) as f32).powf(1.2)) * 0.65).max(0.25);
            let r_ao = (shadow_rgb[0] as f32 * ao_factor).round().clamp(0.0, 255.0) as u8;
            let g_ao = (shadow_rgb[1] as f32 * ao_factor).round().clamp(0.0, 255.0) as u8;
            let b_ao = (shadow_rgb[2] as f32 * ao_factor).round().clamp(0.0, 255.0) as u8;

            let layer_i = tint_mask_rgba(&text_mask, [r_ao, g_ao, b_ao]);
            alpha_composite_at(
                &mut composite,
                &layer_i,
                i * style.shadow_step_x,
                i * style.shadow_step_y,
            );
        }
    }

    // 2. Outer Ambient Glow / Halo
    let glow_trim = style.glow_hex.trim();
    if style.show_glow && !glow_trim.is_empty() && !glow_trim.eq_ignore_ascii_case("none") {
        let glow_rgb = parse_hex_rgb_or_default(glow_trim, [255, 115, 0]);
        let strength = if style.glow_strength <= 0.0 {
            0.001
        } else {
            style.glow_strength
        };
        let radius = ((style.font_size as f32) * 0.06 * strength).max(1.0);
        let glow_mask = gaussian_blur_gray(&text_mask, radius);
        let glow_layer = tint_mask_rgba(&glow_mask, glow_rgb);
        let passes = if strength > 1.0 {
            ((strength * 2.0) as usize).max(1)
        } else {
            1
        };
        for _ in 0..passes {
            alpha_composite_at(&mut composite, &glow_layer, 0, 0);
        }
    }

    // 3. Main gradient face
    alpha_composite_at(&mut composite, &base_grad, 0, 0);

    // 4. Inner Top Edge Shine Bevel (scales with gloss_intensity)
    if g_val > 0.0 {
        let offset_y = ((style.font_size as f32 * 0.028) as u32).max(2);
        let bevel_scale = ((150.0 * g_val).min(255.0)) / 255.0;
        let mut shine_layer = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let m = text_mask.get_pixel(x, y).0[0];
                if m == 0 {
                    continue;
                }
                let shifted = if y >= offset_y {
                    text_mask.get_pixel(x, y - offset_y).0[0]
                } else {
                    0
                };
                let edge = m.saturating_sub(shifted);
                if edge > 0 {
                    let a = ((edge as f32) * bevel_scale).round().clamp(0.0, 255.0) as u8;
                    if a > 0 {
                        shine_layer.put_pixel(x, y, Rgba([255, 255, 255, a]));
                    }
                }
            }
        }
        alpha_composite_at(&mut composite, &shine_layer, 0, 0);
    }

    // 5. Optional Green Brush Highlight Word Overlay (`assets/brush_green.png`)
    if let Some(ref hw) = style.highlight_word {
        if !hw.is_empty() {
            if let Some(byte_idx) = text.find(hw.as_str()) {
                let prefix = &text[..byte_idx];
                let x_offset = font
                    .measure_advance_with_fallback(
                        prefix,
                        style.font_size as f32,
                        style.tracking as f32,
                        fallback_font.as_deref(),
                    )
                    .round() as i32;

                let mut hl_style = style.clone();
                hl_style.top_hex = "#32CD32".to_string();
                hl_style.mid_hex = "#228B22".to_string();
                hl_style.bot_hex = "#006400".to_string();
                hl_style.glow_hex = "#32CD32".to_string();
                hl_style.highlight_word = None;

                if let Ok(hl_img) =
                    build_extruded_text_layer(hw, &hl_style, font_registry, config, None)
                {
                    let brush_path = brush_asset_override
                        .map(|p| p.to_path_buf())
                        .or_else(|| resolve_workspace_asset("assets/brush_green.png", config));

                    if let Some(bp) = brush_path {
                        if bp.is_file() {
                            if let Ok(brush_dyn) = image::open(&bp) {
                                let brush = brush_dyn.to_rgba8();
                                let brush_w = hl_img.width().saturating_sub(70).max(10);
                                let brush_h = ((brush.height() as f32)
                                    * (brush_w as f32 / brush.width().max(1) as f32))
                                    .round()
                                    .max(5.0) as u32;
                                let resized_brush = imageops::resize(
                                    &brush,
                                    brush_w,
                                    brush_h,
                                    imageops::FilterType::Lanczos3,
                                );
                                let baseline_y = 35 + ((style.font_size as f32 * 0.72) as i32);
                                let brush_y = baseline_y - (brush_h as i32 / 2)
                                    + (style.font_size as f32 * 0.15) as i32;
                                alpha_composite_at(
                                    &mut composite,
                                    &resized_brush,
                                    x_offset + 35,
                                    brush_y,
                                );
                            }
                        }
                    }
                    alpha_composite_at(&mut composite, &hl_img, x_offset, 0);
                }
            }
        }
    }

    Ok(composite)
}

fn tint_mask_rgba(mask: &GrayImage, rgb: [u8; 3]) -> RgbaImage {
    let (w, h) = mask.dimensions();
    let m_raw = mask.as_raw();
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for (idx, &alpha) in m_raw.iter().enumerate() {
        if alpha > 0 {
            let oi = idx * 4;
            out[oi] = rgb[0];
            out[oi + 1] = rgb[1];
            out[oi + 2] = rgb[2];
            out[oi + 3] = alpha;
        }
    }
    RgbaImage::from_raw(w, h, out).unwrap_or_else(|| RgbaImage::new(w, h))
}

/// Computes the tight non-zero alpha bounding box `(left, top, right, bottom)` of an `RgbaImage`.
pub fn rgba_alpha_bbox(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] > 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    if found {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

/// Resolves primary & secondary fonts and colors for a `CaptionChunk` and renders the complete
/// stacked caption block (1 or 2 lines + optional background box + auto-fit scaling).
pub fn render_caption_chunk(
    chunk: &CaptionChunk,
    canvas_w: u32,
    canvas_h: u32,
    base_settings: &RenderSettings,
    font_registry: &FontRegistry,
    config: &AppConfig,
    brush_asset_override: Option<&Path>,
) -> Result<RenderedCaptionBlock> {
    let style = chunk
        .resolved_style
        .as_deref()
        .unwrap_or(base_settings);

    let text1 = chunk.top_line.text.trim();
    let text2 = chunk
        .bottom_line
        .as_ref()
        .map(|l| l.text.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("");

    // Multi-font resolution
    let (mut font_1, mut upload_1, mut font_2, mut upload_2) = match style.multi_font_mode {
        MultiFontMode::SinglePrimary => (
            style.font_preset.clone(),
            style.font_upload.clone(),
            style.font_preset.clone(),
            style.font_upload.clone(),
        ),
        MultiFontMode::ChunkWiseAlternation if chunk.chunk_index % 2 == 1 => {
            let f = if style.font_preset_choice_2 == "Same as Primary Font (Single Font Mode)" {
                style.font_preset.clone()
            } else {
                style.font_preset_choice_2.clone()
            };
            let u = if f.contains("Custom Uploaded") {
                style.font_file_2.clone()
            } else {
                style.font_upload.clone()
            };
            (f.clone(), u.clone(), f, u)
        }
        _ => {
            let f2 = if style.font_preset_choice_2 == "Same as Primary Font (Single Font Mode)" {
                style.font_preset.clone()
            } else {
                style.font_preset_choice_2.clone()
            };
            let u2 = if f2.contains("Custom Uploaded") {
                style.font_file_2.clone()
            } else {
                style.font_upload.clone()
            };
            (style.font_preset.clone(), style.font_upload.clone(), f2, u2)
        }
    };

    if let Some(ref f_ov) = chunk.top_line.font_override {
        font_1 = f_ov.clone();
        upload_1 = None;
    }
    if let Some(ref bot) = chunk.bottom_line {
        if let Some(ref f_ov) = bot.font_override {
            font_2 = f_ov.clone();
            if !f_ov.contains("Custom") {
                upload_2 = None;
            }
        }
    }

    // Auto-scale font size down so line width fits within 90% of canvas width
    let mut top_size = style.font_size.max(24) as u32;
    let mut bot_size = style.bottom_font_size.max(24) as u32;

    let (f1_obj, f1_fb) =
        font_registry.load_font_for_text_with_fallback(text1, Some(&font_1), upload_1.as_deref(), config)?;
    let (f2_obj, f2_fb) =
        font_registry.load_font_for_text_with_fallback(text2, Some(&font_2), upload_2.as_deref(), config)?;

    let has_complex_script = |s: &str| s.chars().any(|c| (c as u32) >= 0x0600);
    let top_track_ratio = if has_complex_script(text1) { 0.0 } else { -0.04 };
    let bot_track_ratio = if has_complex_script(text2) { 0.0 } else { -0.04 };

    let w1 = if !text1.is_empty() {
        f1_obj.measure_line_width_with_fallback(
            text1,
            top_size as f32,
            top_size as f32 * top_track_ratio,
            f1_fb.as_deref(),
        )
    } else {
        0.0
    };
    let w2 = if !text2.is_empty() {
        f2_obj.measure_line_width_with_fallback(
            text2,
            bot_size as f32,
            bot_size as f32 * bot_track_ratio,
            f2_fb.as_deref(),
        )
    } else {
        0.0
    };
    let max_line_w = w1.max(w2);
    let max_allowed_w = (canvas_w as f32 * 0.90).max(1.0);
    if max_line_w > max_allowed_w {
        let factor = max_allowed_w / max_line_w;
        top_size = ((top_size as f32 * factor) as u32).max(24);
        bot_size = ((bot_size as f32 * factor) as u32).max(24);
    }

    let eff_t1_stops = chunk
        .top_line
        .color_override
        .clone()
        .unwrap_or_else(|| (style.t1_top.clone(), style.t1_mid.clone(), style.t1_bot.clone()));
    let eff_t2_stops = chunk
        .bottom_line
        .as_ref()
        .and_then(|l| l.color_override.clone())
        .unwrap_or_else(|| (style.t2_top.clone(), style.t2_mid.clone(), style.t2_bot.clone()));

    let (hl_t1, hl_t2) = if style.random_brush_highlights && chunk.duration() > 0.1 {
        let hash = deterministic_highlight_hash(chunk.start);
        if hash % 100 < 45 {
            let w1_hl = if !chunk.top_line.words.is_empty() {
                Some(chunk.top_line.words[hash as usize % chunk.top_line.words.len()].text.clone())
            } else {
                None
            };
            let w2_hl = chunk.bottom_line.as_ref().and_then(|b| {
                if !b.words.is_empty() {
                    Some(b.words[hash as usize % b.words.len()].text.clone())
                } else {
                    None
                }
            });
            (w1_hl, w2_hl)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let l1_gloss = if style.sheen_3d_scope.applies_to_top() {
        style.gloss_intensity as f32
    } else {
        0.0
    };
    let l2_gloss = if style.sheen_3d_scope.applies_to_bottom() {
        style.gloss_intensity as f32
    } else {
        0.0
    };

    let top_tracking = ((top_size as f32) * top_track_ratio) as i32;
    let bot_tracking = ((bot_size as f32) * bot_track_ratio) as i32;
    let eff_pad = effective_layer_pad(style.show_glow, style.glow_strength as f32);

    let top_layer = build_extruded_text_layer(
        text1,
        &TextLayerStyle {
            font_source: font_1.clone(),
            font_upload: upload_1.clone(),
            font_size: top_size,
            tracking: top_tracking,
            top_hex: eff_t1_stops.0,
            mid_hex: eff_t1_stops.1,
            bot_hex: eff_t1_stops.2,
            shadow_hex: style.t1_shadow.clone(),
            gloss_intensity: l1_gloss,
            show_shadow: style.show_shadow,
            shadow_depth: style.shadow_depth,
            shadow_step_x: style.shadow_step_x,
            shadow_step_y: style.shadow_step_y,
            outline_only: false,
            stroke_width: 3,
            show_glow: style.show_glow,
            glow_hex: style.t1_glow.clone(),
            glow_strength: style.glow_strength as f32,
            highlight_word: hl_t1,
        },
        font_registry,
        config,
        brush_asset_override,
    )?;

    let bottom_layer = if !text2.is_empty() {
        Some(build_extruded_text_layer(
            text2,
            &TextLayerStyle {
                font_source: font_2.clone(),
                font_upload: upload_2.clone(),
                font_size: bot_size,
                tracking: bot_tracking,
                top_hex: eff_t2_stops.0,
                mid_hex: eff_t2_stops.1,
                bot_hex: eff_t2_stops.2,
                shadow_hex: style.t2_shadow.clone(),
                gloss_intensity: l2_gloss,
                show_shadow: style.show_shadow,
                shadow_depth: style.shadow_depth,
                shadow_step_x: style.shadow_step_x,
                shadow_step_y: style.shadow_step_y,
                outline_only: false,
                stroke_width: 3,
                show_glow: style.show_glow,
                glow_hex: style.t2_glow.clone(),
                glow_strength: style.glow_strength as f32,
                highlight_word: hl_t2,
            },
            font_registry,
            config,
            brush_asset_override,
        )?)
    } else {
        None
    };

    let (w_top, h_top) = top_layer.dimensions();
    let (w_bot, h_bot) = bottom_layer
        .as_ref()
        .map(|b| b.dimensions())
        .unwrap_or((0, 0));

    let nudge_x_1 = chunk.top_line.x_nudge.round() as i32;
    let nudge_y_1 = chunk.top_line.y_nudge.round() as i32;
    let nudge_x_2 = chunk
        .bottom_line
        .as_ref()
        .map(|b| b.x_nudge.round() as i32)
        .unwrap_or(0);
    let nudge_y_2 = chunk
        .bottom_line
        .as_ref()
        .map(|b| b.y_nudge.round() as i32)
        .unwrap_or(0);

    // Local stacked canvas layout (matching render_stacked_captions_png)
    let mut stack_w = (w_top.max(w_bot) + 40) as i32;
    let mut lx_top = (stack_w - w_top as i32) / 2 + nudge_x_1;
    let mut ly_top = 30 + nudge_y_1;
    let mut lx_bot = (stack_w - w_bot as i32) / 2 + nudge_x_2;
    let mut ly_bot = if bottom_layer.is_some() {
        let line_gap = (top_size as f32 * 0.82 * style.line_spacing_scale as f32) as i32;
        30 + line_gap + nudge_y_2
    } else {
        ly_top + h_top as i32
    };

    stack_w = stack_w
        .max(lx_top + w_top as i32 + 40)
        .max(if bottom_layer.is_some() {
            lx_bot + w_bot as i32 + 40
        } else {
            0
        });
    let mut stack_h = (ly_top + h_top as i32)
        .max(if bottom_layer.is_some() {
            ly_bot + h_bot as i32
        } else {
            0
        })
        + 30;

    let min_lx = if bottom_layer.is_some() {
        lx_top.min(lx_bot)
    } else {
        lx_top
    };
    let min_ly = if bottom_layer.is_some() {
        ly_top.min(ly_bot)
    } else {
        ly_top
    };
    if min_lx < 0 {
        lx_top -= min_lx;
        lx_bot -= min_lx;
        stack_w -= min_lx;
    }
    if min_ly < 0 {
        ly_top -= min_ly;
        ly_bot -= min_ly;
        stack_h -= min_ly;
    }

    let mut stacked = RgbaImage::new(stack_w.max(1) as u32, stack_h.max(1) as u32);

    // Optional solid background box using tight ink bounding boxes
    let mut bg_box_local: Option<(RgbaImage, i32, i32)> = None;
    if style.bg_box_enable {
        let bbox_top = rgba_alpha_bbox(&top_layer).unwrap_or((0, 0, w_top, h_top));
        let mut bx1 = lx_top + bbox_top.0 as i32;
        let mut by1 = ly_top + bbox_top.1 as i32;
        let mut bx2 = lx_top + bbox_top.2 as i32;
        let mut by2 = ly_top + bbox_top.3 as i32;

        if let Some(ref bot) = bottom_layer {
            let bbox_bot = rgba_alpha_bbox(bot).unwrap_or((0, 0, w_bot, h_bot));
            bx1 = bx1.min(lx_bot + bbox_bot.0 as i32);
            by1 = by1.min(ly_bot + bbox_bot.1 as i32);
            bx2 = bx2.max(lx_bot + bbox_bot.2 as i32);
            by2 = by2.max(ly_bot + bbox_bot.3 as i32);
        }

        let pad_x = (top_size as f32 * 0.08).max(8.0) as i32;
        let pad_y = (top_size as f32 * 0.04).max(4.0) as i32;

        let rect_x1 = bx1 - pad_x;
        let rect_y1 = by1 - pad_y;
        let rect_w = (bx2 + pad_x - rect_x1).max(1) as u32;
        let rect_h = (by2 + pad_y - rect_y1).max(1) as u32;

        let box_rgba = hex_to_rgba(&style.bg_box_color).unwrap_or([245, 242, 218, 255]);
        let box_img = RgbaImage::from_pixel(rect_w, rect_h, Rgba(box_rgba));
        alpha_composite_at(&mut stacked, &box_img, rect_x1, rect_y1);
        bg_box_local = Some((box_img, rect_x1, rect_y1));
    }

    alpha_composite_at(&mut stacked, &top_layer, lx_top, ly_top);
    if let Some(ref bot) = bottom_layer {
        alpha_composite_at(&mut stacked, bot, lx_bot, ly_bot);
    }

    // Alignment on target video canvas
    let valign = if base_settings.multi_preset_lock_alignment {
        base_settings.vertical_alignment
    } else {
        style.vertical_alignment
    };
    let (off_x, off_y) = if base_settings.multi_preset_lock_alignment {
        (base_settings.pos_offset_x, base_settings.pos_offset_y)
    } else {
        (style.pos_offset_x, style.pos_offset_y)
    };

    let base_y_ratio = match valign {
        VerticalAlignment::Center => 0.50,
        VerticalAlignment::UpperThird | VerticalAlignment::Top => 0.28,
        VerticalAlignment::BottomEdge => 0.82,
        VerticalAlignment::Bottom | VerticalAlignment::BottomThird => 0.60,
    };

    let stack_x = (canvas_w as i32 - stacked.width() as i32) / 2 + off_x;
    let stack_y =
        (canvas_h as f64 * base_y_ratio) as i32 - (stacked.height() as i32 / 2) + off_y;

    let top_pos = (stack_x + lx_top, stack_y + ly_top);
    let bottom_pos = bottom_layer
        .as_ref()
        .map(|_| (stack_x + lx_bot, stack_y + ly_bot));
    let bg_box = bg_box_local.map(|(img, rx, ry)| (img, stack_x + rx, stack_y + ry));

    Ok(RenderedCaptionBlock {
        image: stacked,
        x: stack_x,
        y: stack_y,
        top_layer,
        top_pos,
        top_tracking: top_tracking as f32,
        top_pad: eff_pad,
        top_font_size: top_size,
        top_font_source: font_1,
        top_font_upload: upload_1,
        bottom_layer,
        bottom_pos,
        bottom_tracking: bot_tracking as f32,
        bottom_pad: eff_pad,
        bottom_font_size: bot_size,
        bottom_font_source: font_2,
        bottom_font_upload: upload_2,
        bg_box,
    })
}

/// Renders custom rotoscope foreground/background text layer centered with `custom_roto_pos_x/y`.
pub fn render_custom_rotoscope_layer(
    settings: &RenderSettings,
    canvas_w: u32,
    canvas_h: u32,
    font_registry: &FontRegistry,
    config: &AppConfig,
) -> Result<Option<(RgbaImage, i32, i32)>> {
    let text = settings.custom_roto_text.trim();
    if !settings.rotoscope_enable || text.is_empty() {
        return Ok(None);
    }

    let font_size = settings.custom_roto_font_size.max(12) as u32;
    let tracking = -((font_size as f32 * 0.04) as i32);

    let img = build_extruded_text_layer(
        text,
        &TextLayerStyle {
            font_source: settings.custom_roto_font.clone(),
            font_upload: settings.custom_roto_font_file.clone(),
            font_size,
            tracking,
            top_hex: settings.custom_roto_color.clone(),
            mid_hex: settings.custom_roto_color.clone(),
            bot_hex: settings.custom_roto_color.clone(),
            shadow_hex: "#000000".to_string(),
            gloss_intensity: 0.0,
            show_shadow: false,
            shadow_depth: 0,
            shadow_step_x: 0,
            shadow_step_y: 0,
            outline_only: false,
            stroke_width: 3,
            show_glow: settings.custom_roto_show_glow,
            glow_hex: settings.custom_roto_glow_color.clone(),
            glow_strength: settings.custom_roto_glow_strength as f32,
            highlight_word: None,
        },
        font_registry,
        config,
        None,
    )?;

    let x = (canvas_w as i32 - img.width() as i32) / 2 + settings.custom_roto_pos_x;
    let y = (canvas_h as i32 - img.height() as i32) / 2 + settings.custom_roto_pos_y;
    Ok(Some((img, x, y)))
}

fn deterministic_highlight_hash(start_time: f64) -> u64 {
    let key = format!("{start_time:.2}");
    // FNV-1a 64-bit deterministic hash
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
