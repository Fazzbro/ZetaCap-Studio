use crate::error::{Result, VfxError};
use crate::font::resolve_workspace_asset;
use image::{RgbImage, RgbaImage};
use rayon::prelude::*;
use std::path::Path;
use zetacap_core::{AppConfig, ColorGradeStyle};

/// Parsed Adobe `.cube` 3D Lookup Table with trilinear hardware-grade CPU interpolation.
#[derive(Debug, Clone, PartialEq)]
pub struct CubeLut {
    pub title: String,
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// Flattened `(B * size + G) * size + R` lattice table.
    table: Vec<[f32; 3]>,
}

impl CubeLut {
    /// Parses a 3D `.cube` LUT file from disk.
    pub fn from_file(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path).map_err(|e| {
            VfxError::InvalidLut(format!("failed to read '{}': {e}", path.display()))
        })?;
        Self::from_cube_str(&content)
    }

    /// Parses a 3D `.cube` LUT from UTF-8 text content.
    pub fn from_cube_str(content: &str) -> Result<Self> {
        let mut title = String::new();
        let mut size: Option<usize> = None;
        let mut domain_min = [0.0f32, 0.0, 0.0];
        let mut domain_max = [1.0f32, 1.0, 1.0];
        let mut table: Vec<[f32; 3]> = Vec::new();

        for (line_no, raw_line) in content.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Some(rest) = line.strip_prefix("TITLE") {
                title = rest.trim().trim_matches('"').to_string();
                continue;
            }
            if let Some(rest) = line.strip_prefix("LUT_3D_SIZE") {
                let parsed: usize = rest.trim().parse().map_err(|_| {
                    VfxError::InvalidLut(format!("invalid LUT_3D_SIZE at line {}", line_no + 1))
                })?;
                if parsed < 2 || parsed > 256 {
                    return Err(VfxError::InvalidLut(format!(
                        "unsupported LUT_3D_SIZE {parsed} (expected 2..=256)"
                    )));
                }
                size = Some(parsed);
                table.reserve(parsed * parsed * parsed);
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MIN") {
                domain_min = parse_triple(rest, line_no + 1)?;
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MAX") {
                domain_max = parse_triple(rest, line_no + 1)?;
                continue;
            }
            if line.starts_with("LUT_1D_SIZE") || line.starts_with("LUT_1D_INPUT_RANGE") {
                return Err(VfxError::InvalidLut(
                    "1D LUTs are not supported; expected 3D .cube LUT".to_string(),
                ));
            }

            let rgb = parse_triple(line, line_no + 1)?;
            table.push(rgb);
        }

        let size = size.ok_or_else(|| {
            VfxError::InvalidLut("missing LUT_3D_SIZE header in .cube file".to_string())
        })?;
        let expected = size * size * size;
        if table.len() != expected {
            return Err(VfxError::InvalidLut(format!(
                "expected {expected} RGB entries for LUT_3D_SIZE {size}, found {}",
                table.len()
            )));
        }

        Ok(Self {
            title,
            size,
            domain_min,
            domain_max,
            table,
        })
    }

    /// Resolves and loads the `.cube` LUT for a `ColorGradeStyle` + optional custom path.
    /// Returns `Ok(None)` for `ColorGradeStyle::None` or `ColorGradeStyle::AutoCorrect`.
    pub fn resolve_and_load(
        style: ColorGradeStyle,
        custom_lut_path: Option<&str>,
        config: &AppConfig,
    ) -> Result<Option<Self>> {
        let path_buf = match style {
            ColorGradeStyle::None | ColorGradeStyle::AutoCorrect => return Ok(None),
            ColorGradeStyle::CinematicTealOrange => resolve_lut_asset(
                "Cinematic_Teal_Orange.cube",
                config,
            )?,
            ColorGradeStyle::VibrantPop => resolve_lut_asset("Vibrant_Pop.cube", config)?,
            ColorGradeStyle::MoodyBw => resolve_lut_asset("Moody_BW.cube", config)?,
            ColorGradeStyle::CustomUpload => {
                let raw = custom_lut_path.map(str::trim).unwrap_or("");
                if raw.is_empty() {
                    return Err(VfxError::InvalidLut(
                        "custom LUT style selected but no .cube path provided".to_string(),
                    ));
                }
                let p = Path::new(raw);
                if !p.is_file() {
                    return Err(VfxError::InvalidLut(format!(
                        "custom .cube file not found: '{}'",
                        p.display()
                    )));
                }
                p.to_path_buf()
            }
        };

        Ok(Some(Self::from_file(&path_buf)?))
    }

    /// Evaluates the 3D LUT using trilinear interpolation on normalized `[0.0, 1.0]` RGB input.
    #[inline]
    pub fn sample_trilinear(&self, rgb: [f32; 3]) -> [f32; 3] {
        let max_idx = (self.size - 1) as f32;
        let norm = |v: f32, c: usize| -> f32 {
            let span = self.domain_max[c] - self.domain_min[c];
            if span.abs() < 1e-6 {
                0.0
            } else {
                ((v - self.domain_min[c]) / span).clamp(0.0, 1.0)
            }
        };

        let rx = norm(rgb[0], 0) * max_idx;
        let gy = norm(rgb[1], 1) * max_idx;
        let bz = norm(rgb[2], 2) * max_idx;

        let r0 = (rx.floor() as usize).min(self.size - 2);
        let g0 = (gy.floor() as usize).min(self.size - 2);
        let b0 = (bz.floor() as usize).min(self.size - 2);
        let r1 = r0 + 1;
        let g1 = g0 + 1;
        let b1 = b0 + 1;

        let dr = rx - r0 as f32;
        let dg = gy - g0 as f32;
        let db = bz - b0 as f32;

        let idx = |r: usize, g: usize, b: usize| -> usize { (b * self.size + g) * self.size + r };

        let c000 = self.table[idx(r0, g0, b0)];
        let c100 = self.table[idx(r1, g0, b0)];
        let c010 = self.table[idx(r0, g1, b0)];
        let c110 = self.table[idx(r1, g1, b0)];
        let c001 = self.table[idx(r0, g0, b1)];
        let c101 = self.table[idx(r1, g0, b1)];
        let c011 = self.table[idx(r0, g1, b1)];
        let c111 = self.table[idx(r1, g1, b1)];

        let mut out = [0.0f32; 3];
        for ch in 0..3 {
            let c00 = c000[ch] + (c100[ch] - c000[ch]) * dr;
            let c10 = c010[ch] + (c110[ch] - c010[ch]) * dr;
            let c01 = c001[ch] + (c101[ch] - c001[ch]) * dr;
            let c11 = c011[ch] + (c111[ch] - c011[ch]) * dr;

            let c0 = c00 + (c10 - c00) * dg;
            let c1 = c01 + (c11 - c01) * dg;

            out[ch] = (c0 + (c1 - c0) * db).clamp(0.0, 1.0);
        }
        out
    }

    /// Grades packed `RGB8` bytes in-place in parallel using `rayon`.
    pub fn apply_to_rgb_bytes(&self, rgb: &mut [u8]) {
        rgb.par_chunks_exact_mut(3).for_each(|px| {
            let out = self.sample_trilinear([
                px[0] as f32 / 255.0,
                px[1] as f32 / 255.0,
                px[2] as f32 / 255.0,
            ]);
            px[0] = (out[0] * 255.0).round().clamp(0.0, 255.0) as u8;
            px[1] = (out[1] * 255.0).round().clamp(0.0, 255.0) as u8;
            px[2] = (out[2] * 255.0).round().clamp(0.0, 255.0) as u8;
        });
    }

    /// Grades packed `RGBA8` bytes in-place in parallel using `rayon`, preserving the alpha channel.
    pub fn apply_to_rgba_bytes(&self, rgba: &mut [u8]) {
        rgba.par_chunks_exact_mut(4).for_each(|px| {
            let out = self.sample_trilinear([
                px[0] as f32 / 255.0,
                px[1] as f32 / 255.0,
                px[2] as f32 / 255.0,
            ]);
            px[0] = (out[0] * 255.0).round().clamp(0.0, 255.0) as u8;
            px[1] = (out[1] * 255.0).round().clamp(0.0, 255.0) as u8;
            px[2] = (out[2] * 255.0).round().clamp(0.0, 255.0) as u8;
        });
    }

    /// Grades an `image::RgbImage` in-place.
    pub fn apply_to_rgb_image(&self, img: &mut RgbImage) {
        self.apply_to_rgb_bytes(img.as_mut());
    }

    /// Grades an `image::RgbaImage` in-place, preserving alpha.
    pub fn apply_to_rgba_image(&self, img: &mut RgbaImage) {
        self.apply_to_rgba_bytes(img.as_mut());
    }
}

/// Applies automatic contrast stretch / color balance in-place for `ColorGradeStyle::AutoCorrect`.
pub fn apply_auto_correct_bytes(bytes: &mut [u8], stride: usize) {
    if stride < 3 || bytes.len() < stride {
        return;
    }
    let mut mins = [255u8; 3];
    let mut maxs = [0u8; 3];
    for px in bytes.chunks_exact(stride) {
        for c in 0..3 {
            mins[c] = mins[c].min(px[c]);
            maxs[c] = maxs[c].max(px[c]);
        }
    }
    let scales: [f32; 3] = std::array::from_fn(|c| {
        let span = maxs[c].saturating_sub(mins[c]);
        if span > 16 {
            255.0 / span as f32
        } else {
            1.0
        }
    });
    bytes.par_chunks_exact_mut(stride).for_each(|px| {
        for c in 0..3 {
            if scales[c] != 1.0 {
                let v = (px[c].saturating_sub(mins[c]) as f32) * scales[c];
                px[c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    });
}

/// Convenience helper for applying a `ColorGradeStyle` directly to a packed RGB or RGBA buffer.
pub fn apply_color_grade_bytes(
    bytes: &mut [u8],
    is_rgba: bool,
    style: ColorGradeStyle,
    custom_lut_path: Option<&str>,
    config: &AppConfig,
) -> Result<()> {
    match style {
        ColorGradeStyle::None => Ok(()),
        ColorGradeStyle::AutoCorrect => {
            apply_auto_correct_bytes(bytes, if is_rgba { 4 } else { 3 });
            Ok(())
        }
        _ => {
            if let Some(lut) = CubeLut::resolve_and_load(style, custom_lut_path, config)? {
                if is_rgba {
                    lut.apply_to_rgba_bytes(bytes);
                } else {
                    lut.apply_to_rgb_bytes(bytes);
                }
            }
            Ok(())
        }
    }
}

fn resolve_lut_asset(filename: &str, config: &AppConfig) -> Result<std::path::PathBuf> {
    let rel_candidates = [
        format!("project/assets/luts/{filename}"),
        format!("assets/luts/{filename}"),
    ];
    for rel in rel_candidates {
        if let Some(p) = resolve_workspace_asset(&rel, config) {
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(VfxError::InvalidLut(format!(
        "built-in LUT file missing: {filename}"
    )))
}

fn parse_triple(s: &str, line_no: usize) -> Result<[f32; 3]> {
    let mut parts = s.split_whitespace();
    let p0 = parts
        .next()
        .ok_or_else(|| VfxError::InvalidLut(format!("expected 3 floats at line {line_no}")))?;
    let p1 = parts
        .next()
        .ok_or_else(|| VfxError::InvalidLut(format!("expected 3 floats at line {line_no}")))?;
    let p2 = parts
        .next()
        .ok_or_else(|| VfxError::InvalidLut(format!("expected 3 floats at line {line_no}")))?;

    let r: f32 = p0
        .parse()
        .map_err(|_| VfxError::InvalidLut(format!("invalid float '{p0}' at line {line_no}")))?;
    let g: f32 = p1
        .parse()
        .map_err(|_| VfxError::InvalidLut(format!("invalid float '{p1}' at line {line_no}")))?;
    let b: f32 = p2
        .parse()
        .map_err(|_| VfxError::InvalidLut(format!("invalid float '{p2}' at line {line_no}")))?;

    Ok([r, g, b])
}
