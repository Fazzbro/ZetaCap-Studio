use crate::error::{Result, VfxError};
use crate::fml_malayalam::{contains_malayalam_unicode, unicode_to_fml};
use image::{GrayImage, Luma};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};
use zetacap_core::AppConfig;

#[derive(Debug, Clone)]
struct ShapedGlyph {
    glyph_id: ttf_parser::GlyphId,
    cluster: usize,
    x_advance: f32,
    x_offset: f32,
    y_offset: f32,
    tracking_after: f32,
    use_fallback: bool,
}

/// Cached parsed font holding raw bytes for `rustybuzz` OpenType shaping, `ttf_parser` outlines,
/// and `tiny-skia` vector fill/stroke rasterization.
#[derive(Debug, Clone)]
pub struct LoadedFont {
    pub path: PathBuf,
    bytes: Arc<Vec<u8>>,
    face_index: u32,
    is_fml_malayalam: bool,
}

fn detect_fml_malayalam(path: &Path, face: &ttf_parser::Face<'_>) -> bool {
    let has_unicode_ml =
        face.glyph_index('അ').is_some() || face.glyph_index('ക').is_some();
    if has_unicode_ml {
        return false;
    }

    let has_fml_slots = ('A'..='Z').all(|c| face.glyph_index(c).is_some())
        && ('a'..='z').all(|c| face.glyph_index(c).is_some())
        && ['\u{00A1}', '\u{00B3}', '\u{00C0}', '\u{00C2}', '\u{00C4}', '\u{00E5}']
            .iter()
            .all(|&c| face.glyph_index(c).is_some());
    if !has_fml_slots {
        return false;
    }

    let mut name_blob = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    for rec in face.names() {
        if matches!(rec.name_id, 1 | 4 | 6) {
            if let Some(s) = rec.to_string() {
                name_blob.push(' ');
                name_blob.push_str(&s.to_lowercase());
            }
        }
    }

    let name_hints_fml = [
        "fml",
        "ml-tt",
        "mltt",
        "malayalam",
        "artham",
        "revathi",
        "karthika",
        "indulekha",
        "manorama",
    ]
    .iter()
    .any(|kw| name_blob.contains(kw));
    if name_hints_fml {
        return true;
    }

    // Legacy 8-bit FML/ML-TT fonts populate Latin-1 ligature slots without Euro or Extended Latin A/B.
    let has_euro = face.glyph_index('\u{20AC}').is_some();
    let has_ext_latin = (0x0100u32..=0x024Fu32)
        .filter_map(char::from_u32)
        .any(|c| face.glyph_index(c).is_some());
    !has_euro && !has_ext_latin
}

impl LoadedFont {
    /// Loads a `.ttf`, `.otf`, or `.ttc` font file from disk.
    pub fn from_path(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| {
            VfxError::FontLoad(format!("failed to read '{}': {e}", path.display()))
        })?;
        Self::from_bytes(path.to_path_buf(), bytes)
    }

    /// Parses font bytes into a `LoadedFont`.
    pub fn from_bytes(path: PathBuf, bytes: Vec<u8>) -> Result<Self> {
        let arc_bytes = Arc::new(bytes);
        let face = ttf_parser::Face::parse(&arc_bytes, 0).map_err(|e| {
            VfxError::FontLoad(format!("ttf-parser rejected '{}': {e:?}", path.display()))
        })?;
        let is_fml_malayalam = detect_fml_malayalam(&path, &face);
        Ok(Self {
            path,
            bytes: arc_bytes,
            face_index: 0,
            is_fml_malayalam,
        })
    }

    /// Returns `true` if this font uses legacy FML / ML-TT ASCII glyph encoding for Malayalam.
    pub fn is_fml_malayalam(&self) -> bool {
        self.is_fml_malayalam
    }

    /// Converts Unicode Malayalam text to FML ASCII sequences automatically when `self` is an FML font.
    pub fn prepare_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.is_fml_malayalam && contains_malayalam_unicode(text) {
            Cow::Owned(unicode_to_fml(text))
        } else {
            Cow::Borrowed(text)
        }
    }

    #[inline]
    fn is_non_rendering_format_char(ch: char) -> bool {
        ch.is_whitespace() || matches!(ch, '\u{200C}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}')
    }

    /// Returns `true` if every visible character in `text` (after optional FML conversion) maps to a glyph.
    pub fn supports_text(&self, text: &str) -> bool {
        let Ok(face) = ttf_parser::Face::parse(&self.bytes, self.face_index) else {
            return false;
        };
        let eff = self.prepare_text(text);
        for ch in eff.chars() {
            if Self::is_non_rendering_format_char(ch) {
                continue;
            }
            match face.glyph_index(ch) {
                Some(gid) if gid.0 != 0 => {}
                _ => return false,
            }
        }
        true
    }

    /// Returns `true` when `self` supports all non-ASCII script letters/marks in `text`,
    /// or is an FML font covering Malayalam Unicode text. Allows per-run symbol/Latin fallback
    /// without discarding the user's chosen non-English typeface.
    pub fn supports_non_ascii_script(&self, text: &str) -> bool {
        let Ok(face) = ttf_parser::Face::parse(&self.bytes, self.face_index) else {
            return false;
        };
        let eff = self.prepare_text(text);
        let mut saw_non_ascii = false;
        for ch in eff.chars() {
            if Self::is_non_rendering_format_char(ch) || ch.is_ascii() {
                continue;
            }
            saw_non_ascii = true;
            match face.glyph_index(ch) {
                Some(gid) if gid.0 != 0 => {}
                _ => return false,
            }
        }
        saw_non_ascii || (self.is_fml_malayalam && contains_malayalam_unicode(text))
    }

    fn supports_char_on_face(face: &ttf_parser::Face<'_>, ch: char) -> bool {
        if Self::is_non_rendering_format_char(ch) {
            return true;
        }
        face.glyph_index(ch).is_some_and(|gid| gid.0 != 0)
    }

    fn shape_single_run(
        font: &LoadedFont,
        slice: &str,
        byte_base: usize,
        font_size: f32,
        tracking: f32,
        use_fallback: bool,
        out: &mut Vec<ShapedGlyph>,
    ) {
        if slice.is_empty() {
            return;
        }
        let Ok(ttf_face) = ttf_parser::Face::parse(&font.bytes, font.face_index) else {
            return;
        };
        let units_per_em = (ttf_face.units_per_em() as f32).max(1.0);
        let vec_scale = font_size.max(1.0) / units_per_em;
        let Some(rb_face) = rustybuzz::Face::from_slice(&font.bytes, font.face_index) else {
            return;
        };

        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(slice);
        buf.guess_segment_properties();
        let output = rustybuzz::shape(&rb_face, &[], buf);
        let infos = output.glyph_infos();
        let positions = output.glyph_positions();

        for (i, (info, pos)) in infos.iter().zip(positions.iter()).enumerate() {
            let next_cluster = infos.get(i + 1).map(|n| n.cluster);
            let tracking_after = if matches!(next_cluster, Some(nc) if nc != info.cluster) {
                tracking
            } else {
                0.0
            };
            out.push(ShapedGlyph {
                glyph_id: ttf_parser::GlyphId(info.glyph_id as u16),
                cluster: byte_base + info.cluster as usize,
                x_advance: (pos.x_advance as f32) * vec_scale,
                x_offset: (pos.x_offset as f32) * vec_scale,
                y_offset: (pos.y_offset as f32) * vec_scale,
                tracking_after,
                use_fallback,
            });
        }
    }

    fn shape_text_with_fallback(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        fallback: Option<&LoadedFont>,
    ) -> Vec<ShapedGlyph> {
        let eff = self.prepare_text(text);
        let eff_str = eff.as_ref();
        if eff_str.is_empty() {
            return Vec::new();
        }

        let Some(fb) = fallback else {
            let mut glyphs = Vec::new();
            Self::shape_single_run(self, eff_str, 0, font_size, tracking, false, &mut glyphs);
            return glyphs;
        };

        let Ok(primary_face) = ttf_parser::Face::parse(&self.bytes, self.face_index) else {
            return Vec::new();
        };

        if self.supports_text(eff_str) {
            let mut glyphs = Vec::new();
            Self::shape_single_run(self, eff_str, 0, font_size, tracking, false, &mut glyphs);
            return glyphs;
        }

        // Segment into contiguous runs switching to `fallback` only for unsupported characters
        let mut glyphs = Vec::new();
        let mut run_start = 0usize;
        let mut run_fb: Option<bool> = None;

        for (byte_idx, ch) in eff_str.char_indices() {
            let char_fb = if ch.is_whitespace() {
                run_fb.unwrap_or(false)
            } else {
                !Self::supports_char_on_face(&primary_face, ch)
            };

            match run_fb {
                None => {
                    run_fb = Some(char_fb);
                    run_start = byte_idx;
                }
                Some(cur_fb) if cur_fb != char_fb => {
                    let slice = &eff_str[run_start..byte_idx];
                    let font_ref = if cur_fb { fb } else { self };
                    Self::shape_single_run(
                        font_ref,
                        slice,
                        run_start,
                        font_size,
                        tracking,
                        cur_fb,
                        &mut glyphs,
                    );
                    if let Some(last) = glyphs.last_mut() {
                        last.tracking_after = tracking;
                    }
                    run_start = byte_idx;
                    run_fb = Some(char_fb);
                }
                Some(_) => {}
            }
        }

        if let Some(cur_fb) = run_fb {
            let slice = &eff_str[run_start..];
            let font_ref = if cur_fb { fb } else { self };
            Self::shape_single_run(
                font_ref,
                slice,
                run_start,
                font_size,
                tracking,
                cur_fb,
                &mut glyphs,
            );
        }

        glyphs
    }

    fn glyph_scale(&self, font_size: f32) -> f32 {
        let upem = ttf_parser::Face::parse(&self.bytes, self.face_index)
            .map(|f| f.units_per_em() as f32)
            .unwrap_or(1000.0)
            .max(1.0);
        font_size.max(1.0) / upem
    }

    /// Returns the total horizontal pixel width of `text` at `font_size` with `tracking`.
    pub fn measure_line_width(&self, text: &str, font_size: f32, tracking: f32) -> f32 {
        self.measure_line_width_with_fallback(text, font_size, tracking, None)
    }

    /// Returns horizontal pixel width of `text` using optional per-run fallback font.
    pub fn measure_line_width_with_fallback(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        fallback: Option<&LoadedFont>,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Ok(primary_face) = ttf_parser::Face::parse(&self.bytes, self.face_index) else {
            return 0.0;
        };
        let fb_face = fallback.and_then(|f| ttf_parser::Face::parse(&f.bytes, f.face_index).ok());
        let primary_scale = self.glyph_scale(font_size);
        let fb_scale = fallback
            .map(|f| f.glyph_scale(font_size))
            .unwrap_or(primary_scale);

        let glyphs = self.shape_text_with_fallback(text, font_size, tracking, fallback);
        let mut pen_x = 0.0f32;
        let mut max_right = 0.0f32;
        for (i, g) in glyphs.iter().enumerate() {
            let (face_ref, scale) = if g.use_fallback {
                if let Some(ref ff) = fb_face {
                    (ff, fb_scale)
                } else {
                    (&primary_face, primary_scale)
                }
            } else {
                (&primary_face, primary_scale)
            };
            if let Some(bbox) = face_ref.glyph_bounding_box(g.glyph_id) {
                max_right = max_right.max(pen_x + g.x_offset + (bbox.x_max as f32) * scale);
            }
            if i + 1 < glyphs.len() {
                pen_x += g.x_advance + g.tracking_after;
                max_right = max_right.max(pen_x);
            } else {
                max_right = max_right.max(pen_x + g.x_advance);
            }
        }
        max_right.max(0.0)
    }

    /// Computes horizontal pixel advance for a single string (used for highlight prefix offsets).
    pub fn measure_advance(&self, text: &str, font_size: f32, tracking: f32) -> f32 {
        self.measure_advance_with_fallback(text, font_size, tracking, None)
    }

    /// Computes horizontal pixel advance with optional per-run fallback font.
    pub fn measure_advance_with_fallback(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        fallback: Option<&LoadedFont>,
    ) -> f32 {
        let glyphs = self.shape_text_with_fallback(text, font_size, tracking, fallback);
        let mut offset = 0.0f32;
        for (i, g) in glyphs.iter().enumerate() {
            offset += g.x_advance;
            if i + 1 < glyphs.len() {
                offset += g.tracking_after;
            } else {
                offset += tracking;
            }
        }
        offset
    }

    /// Computes vertical slice X ranges `[start_x, end_x)` per cluster or per word matching `text_effect.py`.
    pub fn compute_slice_ranges(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        pad: u32,
        canvas_w: u32,
        per_word: bool,
    ) -> Vec<(u32, u32)> {
        self.compute_slice_ranges_with_fallback(text, font_size, tracking, pad, canvas_w, per_word, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compute_slice_ranges_with_fallback(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        pad: u32,
        canvas_w: u32,
        per_word: bool,
        fallback: Option<&LoadedFont>,
    ) -> Vec<(u32, u32)> {
        if text.is_empty() || canvas_w == 0 {
            return Vec::new();
        }

        let mut midpoints: Vec<i32> = vec![0];
        let mut cursor_x = pad as f32;

        if per_word {
            let words: Vec<&str> = text.split(' ').collect();
            let space_adv = self.measure_line_width_with_fallback(" ", font_size, 0.0, fallback);
            for (i, word) in words.iter().enumerate() {
                let adv = self.measure_line_width_with_fallback(word, font_size, tracking, fallback);
                cursor_x += adv;
                if i + 1 < words.len() {
                    midpoints.push((cursor_x + (space_adv + tracking) * 0.5) as i32);
                    cursor_x += space_adv + tracking;
                } else {
                    midpoints.push(canvas_w as i32);
                }
            }
        } else {
            let glyphs = self.shape_text_with_fallback(text, font_size, tracking, fallback);
            if glyphs.is_empty() {
                return vec![(0, canvas_w)];
            }
            let mut idx = 0;
            while idx < glyphs.len() {
                let cluster_id = glyphs[idx].cluster;
                let mut cluster_adv = 0.0f32;
                let mut end_track = 0.0f32;
                while idx < glyphs.len() && glyphs[idx].cluster == cluster_id {
                    cluster_adv += glyphs[idx].x_advance;
                    end_track = glyphs[idx].tracking_after;
                    idx += 1;
                }
                cursor_x += cluster_adv;
                if idx < glyphs.len() {
                    midpoints.push((cursor_x + end_track * 0.5) as i32);
                    cursor_x += end_track;
                } else {
                    midpoints.push(canvas_w as i32);
                }
            }
        }

        let mut slices = Vec::with_capacity(midpoints.len().saturating_sub(1));
        for pair in midpoints.windows(2) {
            let x1 = pair[0].clamp(0, canvas_w as i32) as u32;
            let x2 = pair[1].clamp(0, canvas_w as i32) as u32;
            if x2 > x1 {
                slices.push((x1, x2));
            }
        }
        slices
    }

    /// Renders a tight single-channel (`Luma8`) shaped text mask with OpenType `GSUB`/`GPOS` shaping
    /// and optional hollow outline-only rendering (`tiny-skia` vector fill/stroke).
    pub fn render_tight_text_mask(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        pad: u32,
        outline_only: bool,
        stroke_width: u32,
    ) -> GrayImage {
        self.render_tight_text_mask_with_fallback(
            text,
            font_size,
            tracking,
            pad,
            outline_only,
            stroke_width,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_tight_text_mask_with_fallback(
        &self,
        text: &str,
        font_size: f32,
        tracking: f32,
        pad: u32,
        outline_only: bool,
        stroke_width: u32,
        fallback: Option<&LoadedFont>,
    ) -> GrayImage {
        if text.trim().is_empty() {
            return GrayImage::new(10, 10);
        }

        let Ok(primary_face) = ttf_parser::Face::parse(&self.bytes, self.face_index) else {
            return GrayImage::new(10, 10);
        };
        let fb_face = fallback.and_then(|f| ttf_parser::Face::parse(&f.bytes, f.face_index).ok());

        let font_size = font_size.max(8.0);
        let primary_scale = self.glyph_scale(font_size);
        let fb_scale = fallback
            .map(|f| f.glyph_scale(font_size))
            .unwrap_or(primary_scale);

        let glyphs = self.shape_text_with_fallback(text, font_size, tracking, fallback);
        if glyphs.is_empty() {
            return GrayImage::new(10, 10);
        }

        let ascent_px = (primary_face.ascender() as f32) * primary_scale;
        let descent_px = (primary_face.descender() as f32) * primary_scale;

        let mut pen_x = 0.0f32;
        let mut min_x = 0.0f32;
        let mut max_x = 0.0f32;
        let mut min_top_rel = -ascent_px;
        let mut max_bot_rel = -descent_px;

        for (i, g) in glyphs.iter().enumerate() {
            let (face_ref, scale) = if g.use_fallback {
                if let Some(ref ff) = fb_face {
                    (ff, fb_scale)
                } else {
                    (&primary_face, primary_scale)
                }
            } else {
                (&primary_face, primary_scale)
            };
            if let Some(bbox) = face_ref.glyph_bounding_box(g.glyph_id) {
                let left = pen_x + g.x_offset + (bbox.x_min as f32) * scale;
                let right = pen_x + g.x_offset + (bbox.x_max as f32) * scale;
                let top_rel = -(bbox.y_max as f32 * scale + g.y_offset);
                let bot_rel = -(bbox.y_min as f32 * scale + g.y_offset);
                min_x = min_x.min(left);
                max_x = max_x.max(right);
                min_top_rel = min_top_rel.min(top_rel);
                max_bot_rel = max_bot_rel.max(bot_rel);
            }
            if i + 1 < glyphs.len() {
                pen_x += g.x_advance + g.tracking_after;
            } else {
                pen_x += g.x_advance;
            }
            max_x = max_x.max(pen_x);
        }

        let extra_stroke = if outline_only { stroke_width * 2 } else { 0 };
        let eff_pad = pad + extra_stroke;
        let start_x = eff_pad as f32 + (-min_x).max(0.0);
        let baseline_y = eff_pad as f32 + (-min_top_rel).max(font_size * 0.8);
        let canvas_w = ((max_x - min_x.min(0.0)).ceil().max(1.0) as u32) + eff_pad * 2 + 16;
        let canvas_h = ((max_bot_rel - min_top_rel).ceil().max(1.0) as u32) + eff_pad * 2 + 16;

        let mask = self.render_shaped_mask(
            &primary_face,
            fb_face.as_ref(),
            &glyphs,
            primary_scale,
            fb_scale,
            start_x,
            baseline_y,
            canvas_w,
            canvas_h,
            outline_only,
            stroke_width.max(1) as f32,
        );

        crop_mask_with_pad(&mask, pad)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shaped_mask(
        &self,
        primary_face: &ttf_parser::Face<'_>,
        fb_face: Option<&ttf_parser::Face<'_>>,
        glyphs: &[ShapedGlyph],
        primary_scale: f32,
        fb_scale: f32,
        start_x: f32,
        baseline_y: f32,
        canvas_w: u32,
        canvas_h: u32,
        outline_only: bool,
        stroke_width: f32,
    ) -> GrayImage {
        let Some(mut pixmap) = Pixmap::new(canvas_w, canvas_h) else {
            return GrayImage::new(canvas_w, canvas_h);
        };

        let mut fill_paint = Paint::default();
        fill_paint.set_color_rgba8(255, 255, 255, 255);
        fill_paint.anti_alias = true;
        fill_paint.blend_mode = BlendMode::SourceOver;

        let stroke = Stroke {
            width: (stroke_width * 2.0).max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };

        let mut cursor_x = start_x;
        let mut paths = Vec::with_capacity(glyphs.len());

        for (i, g) in glyphs.iter().enumerate() {
            let (face_ref, scale) = if g.use_fallback {
                if let Some(ff) = fb_face {
                    (ff, fb_scale)
                } else {
                    (primary_face, primary_scale)
                }
            } else {
                (primary_face, primary_scale)
            };

            let mut builder = SkiaOutlineBuilder {
                pb: PathBuilder::new(),
                origin_x: cursor_x + g.x_offset,
                baseline_y: baseline_y - g.y_offset,
                scale,
            };
            if face_ref.outline_glyph(g.glyph_id, &mut builder).is_some() {
                if let Some(path) = builder.pb.finish() {
                    if outline_only {
                        pixmap.stroke_path(
                            &path,
                            &fill_paint,
                            &stroke,
                            Transform::identity(),
                            None,
                        );
                        paths.push(path);
                    } else {
                        pixmap.fill_path(
                            &path,
                            &fill_paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }

            if i + 1 < glyphs.len() {
                cursor_x += g.x_advance + g.tracking_after;
            }
        }

        if outline_only {
            let mut clear_paint = Paint::default();
            clear_paint.set_color_rgba8(0, 0, 0, 255);
            clear_paint.anti_alias = true;
            clear_paint.blend_mode = BlendMode::Clear;
            for path in &paths {
                pixmap.fill_path(
                    path,
                    &clear_paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }

        let mut mask = GrayImage::new(canvas_w, canvas_h);
        for (idx, px) in pixmap.pixels().iter().enumerate() {
            let x = (idx as u32) % canvas_w;
            let y = (idx as u32) / canvas_w;
            mask.put_pixel(x, y, Luma([px.alpha()]));
        }
        mask
    }
}

struct SkiaOutlineBuilder {
    pb: PathBuilder,
    origin_x: f32,
    baseline_y: f32,
    scale: f32,
}

impl SkiaOutlineBuilder {
    #[inline]
    fn map_pt(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.origin_x + x * self.scale,
            self.baseline_y - y * self.scale,
        )
    }
}

impl ttf_parser::OutlineBuilder for SkiaOutlineBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let (px, py) = self.map_pt(x, y);
        self.pb.move_to(px, py);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (px, py) = self.map_pt(x, y);
        self.pb.line_to(px, py);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (px1, py1) = self.map_pt(x1, y1);
        let (px, py) = self.map_pt(x, y);
        self.pb.quad_to(px1, py1, px, py);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (px1, py1) = self.map_pt(x1, y1);
        let (px2, py2) = self.map_pt(x2, y2);
        let (px, py) = self.map_pt(x, y);
        self.pb.cubic_to(px1, py1, px2, py2, px, py);
    }

    fn close(&mut self) {
        self.pb.close();
    }
}

/// Computes the tight non-zero bounding box `(left, top, right, bottom)` (exclusive `right`, `bottom`)
/// of a `GrayImage`, or `None` if all pixels are zero.
pub fn mask_bbox(mask: &GrayImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = mask.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for y in 0..h {
        for x in 0..w {
            if mask.get_pixel(x, y).0[0] > 0 {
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

fn crop_mask_with_pad(mask: &GrayImage, pad: u32) -> GrayImage {
    let Some((left, top, right, bottom)) = mask_bbox(mask) else {
        return mask.clone();
    };
    let (w, h) = mask.dimensions();
    let crop_l = left.saturating_sub(pad);
    let crop_t = top.saturating_sub(pad);
    let crop_r = (right + pad).min(w);
    let crop_b = (bottom + pad).min(h);
    let cw = crop_r.saturating_sub(crop_l).max(1);
    let ch = crop_b.saturating_sub(crop_t).max(1);

    let mut out = GrayImage::new(cw, ch);
    for y in 0..ch {
        for x in 0..cw {
            let px = mask.get_pixel(crop_l + x, crop_t + y);
            out.put_pixel(x, y, *px);
        }
    }
    out
}

/// Walks workspace / executable ancestors to locate bundled repo assets when running from crates or subdirs.
pub(crate) fn resolve_workspace_asset(
    relative_path: &str,
    config: &AppConfig,
) -> Option<PathBuf> {
    if let Some(p) = config.resolve_asset_path(relative_path) {
        return Some(p);
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            roots.push(anc.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(6) {
            roots.push(anc.to_path_buf());
        }
    }
    let manifest_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for anc in manifest_root.ancestors().take(5) {
        roots.push(anc.to_path_buf());
    }

    for root in roots {
        let cand = root.join(relative_path);
        if cand.exists() {
            return Some(cand);
        }
        let cand_proj = root.join("project").join(relative_path);
        if cand_proj.exists() {
            return Some(cand_proj);
        }
    }

    None
}

/// Resolves a font preset choice, filename, or custom uploaded path to an on-disk `.ttf` / `.otf` file.
pub fn resolve_font_path(
    font_source: Option<&str>,
    custom_upload_file: Option<&str>,
    config: &AppConfig,
) -> Option<PathBuf> {
    let choice = font_source.unwrap_or("").trim();

    if let Some(custom) = custom_upload_file.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(custom);
        let custom_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_file()
            && (choice.is_empty()
                || choice.contains("Custom Uploaded")
                || (!custom_name.is_empty() && choice.eq_ignore_ascii_case(custom_name)))
        {
            return Some(p);
        }
    }

    if !choice.is_empty() {
        let user_cand = config.user_fonts_dir.join(choice);
        if user_cand.is_file() {
            return Some(user_cand);
        }
    }

    let lower = choice.to_lowercase();
    let bundled = if lower.contains("sans-serif bold") || choice.is_empty() {
        let sys_candidates = [
            r"C:\Windows\Fonts\ariblk.ttf",
            r"C:\Windows\Fonts\impact.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
            r"C:\Windows\Fonts\segoeuib.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ];
        for sys in sys_candidates {
            let p = PathBuf::from(sys);
            if p.is_file() {
                return Some(p);
            }
        }
        Some("Poppins-Bold.ttf")
    } else if lower.contains("helvetica bold") && !lower.contains("oblique") {
        Some("Helvetica-Bold.ttf")
    } else if lower.contains("helvetica oblique") {
        Some("Helvetica-Oblique.ttf")
    } else if lower.contains("sf pro") {
        Some("SFPRODISPLAYMEDIUM.OTF")
    } else if lower.contains("fraunces") {
        Some("Fraunces_72pt_Soft-BoldItalic.ttf")
    } else if lower.contains("poppins medium") {
        Some("Poppins-Medium.ttf")
    } else if lower.contains("poppins") {
        Some("Poppins-Bold.ttf")
    } else if lower.contains("mojangles") {
        Some("mojangles.otf")
    } else {
        None
    };

    if let Some(fname) = bundled {
        if let Some(p) = resolve_workspace_asset(fname, config) {
            return Some(p);
        }
    }

    if !choice.is_empty() {
        let direct = PathBuf::from(choice);
        if direct.is_file() {
            return Some(direct);
        }
        if let Some(p) = resolve_workspace_asset(choice, config) {
            return Some(p);
        }
    }

    if let Some(custom) = custom_upload_file.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(p) = config.resolve_font_path(font_source, custom_upload_file) {
        if p.is_file() {
            return Some(p);
        }
    }

    resolve_workspace_asset("Poppins-Bold.ttf", config)
}

/// Thread-safe cache of parsed `LoadedFont` objects keyed by canonical/resolved path.
#[derive(Debug, Default)]
pub struct FontRegistry {
    cache: RwLock<HashMap<PathBuf, Arc<LoadedFont>>>,
}

impl FontRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves and loads (or returns cached) `LoadedFont` for the given preset/path.
    pub fn load_font(
        &self,
        font_source: Option<&str>,
        custom_upload_file: Option<&str>,
        config: &AppConfig,
    ) -> Result<Arc<LoadedFont>> {
        let path = resolve_font_path(font_source, custom_upload_file, config).ok_or_else(|| {
            VfxError::FontLoad(format!(
                "could not resolve font preset='{:?}', custom='{:?}'",
                font_source, custom_upload_file
            ))
        })?;

        self.load_from_path(&path)
    }

    /// Resolves a primary font plus optional per-run fallback font so user-selected non-English
    /// (Unicode or FML/ML-TT) fonts are preserved instead of replaced on partial glyph misses.
    pub fn load_font_for_text_with_fallback(
        &self,
        text: &str,
        font_source: Option<&str>,
        custom_upload_file: Option<&str>,
        config: &AppConfig,
    ) -> Result<(Arc<LoadedFont>, Option<Arc<LoadedFont>>)> {
        let primary = self.load_font(font_source, custom_upload_file, config)?;
        let eff_text = primary.prepare_text(text);
        if primary.supports_text(&eff_text) {
            return Ok((primary, None));
        }

        // If the user's chosen font handles the non-ASCII script (or FML Malayalam), KEEP it as primary
        // and use fallback only for stray missing punctuation / English symbols!
        if primary.supports_non_ascii_script(text) {
            let fb = self.find_fallback_font(&eff_text, config);
            return Ok((primary, fb));
        }

        // Primary font lacks the non-ASCII script entirely (e.g. Latin-only Poppins Bold on Malayalam):
        // promote a matching script font to primary, keeping the chosen font for ASCII tokens.
        if let Some(script_font) = self.find_fallback_font(text, config) {
            return Ok((script_font, Some(primary)));
        }

        Ok((primary, None))
    }

    /// Resolves a primary font that supports `text` (preserving single-font callers).
    pub fn load_font_for_text(
        &self,
        text: &str,
        font_source: Option<&str>,
        custom_upload_file: Option<&str>,
        config: &AppConfig,
    ) -> Result<Arc<LoadedFont>> {
        let (primary, _) =
            self.load_font_for_text_with_fallback(text, font_source, custom_upload_file, config)?;
        Ok(primary)
    }

    fn find_fallback_font(&self, text: &str, config: &AppConfig) -> Option<Arc<LoadedFont>> {
        let wants_non_ascii_script = text
            .chars()
            .any(|c| !c.is_ascii() && !LoadedFont::is_non_rendering_format_char(c));

        let matches = |cand: &LoadedFont| -> bool {
            if cand.supports_text(text) {
                return true;
            }
            wants_non_ascii_script && cand.supports_non_ascii_script(text)
        };

        // 1. Check user-installed Unicode fonts (never pick an unrelated FML font as fallback for another font)
        if config.user_fonts_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&config.user_fonts_dir) {
                let mut paths: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.extension()
                                .and_then(|e| e.to_str())
                                .map(|ext| {
                                    ext.eq_ignore_ascii_case("ttf")
                                        || ext.eq_ignore_ascii_case("otf")
                                        || ext.eq_ignore_ascii_case("ttc")
                                })
                                .unwrap_or(false)
                    })
                    .collect();
                paths.sort();
                for cand in paths {
                    if let Ok(loaded) = self.load_from_path(&cand) {
                        if !loaded.is_fml_malayalam() && matches(&loaded) {
                            return Some(loaded);
                        }
                    }
                }
            }
        }

        // 2. Check OS Unicode / Indic system fallback fonts
        let sys_fallbacks = [
            r"C:\Windows\Fonts\kartikab.ttf",
            r"C:\Windows\Fonts\kartika.ttf",
            r"C:\Windows\Fonts\Nirmala.ttc",
            r"C:\Windows\Fonts\mangalb.ttf",
            r"C:\Windows\Fonts\mangal.ttf",
            r"C:\Windows\Fonts\lathab.ttf",
            r"C:\Windows\Fonts\latha.ttf",
            r"C:\Windows\Fonts\vijayab.ttf",
            r"C:\Windows\Fonts\vijaya.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\YuGothB.ttc",
            r"C:\Windows\Fonts\malgunbd.ttf",
            r"C:\Windows\Fonts\msyhbd.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansMalayalam-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMalayalam-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ];
        for sys in sys_fallbacks {
            let p = Path::new(sys);
            if p.is_file() {
                if let Ok(loaded) = self.load_from_path(p) {
                    if matches(&loaded) {
                        return Some(loaded);
                    }
                }
            }
        }

        None
    }

    /// Loads (or returns cached) `LoadedFont` directly from a concrete path on disk.
    pub fn load_from_path(&self, path: &Path) -> Result<Arc<LoadedFont>> {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Ok(guard) = self.cache.read() {
            if let Some(existing) = guard.get(&key) {
                return Ok(Arc::clone(existing));
            }
        }

        let loaded = Arc::new(LoadedFont::from_path(&key)?);
        if let Ok(mut guard) = self.cache.write() {
            guard.insert(key, Arc::clone(&loaded));
        }
        Ok(loaded)
    }
}
