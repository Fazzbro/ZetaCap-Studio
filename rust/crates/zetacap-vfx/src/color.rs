use crate::error::{Result, VfxError};

/// Three-stop vertical gradient RGB color definition (`top -> mid -> bot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradientStops {
    pub top: [u8; 3],
    pub mid: [u8; 3],
    pub bot: [u8; 3],
}

impl GradientStops {
    pub const fn new(top: [u8; 3], mid: [u8; 3], bot: [u8; 3]) -> Self {
        Self { top, mid, bot }
    }

    pub fn from_hex(top: &str, mid: &str, bot: &str) -> Result<Self> {
        Ok(Self {
            top: hex_to_rgb(top)?,
            mid: hex_to_rgb(mid)?,
            bot: hex_to_rgb(bot)?,
        })
    }

    pub fn from_hex_or_default(top: &str, mid: &str, bot: &str, fallback: Self) -> Self {
        Self {
            top: parse_hex_rgb_or_default(top, fallback.top),
            mid: parse_hex_rgb_or_default(mid, fallback.mid),
            bot: parse_hex_rgb_or_default(bot, fallback.bot),
        }
    }
}

/// Parses `#RRGGBB`, `RRGGBB`, `#RRGGBBAA`, or `#RGB` into `[r, g, b]`.
pub fn hex_to_rgb(hex: &str) -> Result<[u8; 3]> {
    let [r, g, b, _] = hex_to_rgba(hex)?;
    Ok([r, g, b])
}

/// Parses `#RRGGBB`, `#RRGGBBAA`, or `#RGB` into `[r, g, b, a]`.
pub fn hex_to_rgba(hex: &str) -> Result<[u8; 4]> {
    let trimmed = hex.trim().trim_start_matches('#');
    match trimmed.len() {
        3 => {
            let bytes = trimmed.as_bytes();
            let nibble = |b: u8| -> Result<u8> {
                let pair = [b, b];
                let s = std::str::from_utf8(&pair)
                    .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
                u8::from_str_radix(s, 16).map_err(|_| VfxError::InvalidColor(hex.to_string()))
            };
            Ok([nibble(bytes[0])?, nibble(bytes[1])?, nibble(bytes[2])?, 255])
        }
        6 => {
            let r = u8::from_str_radix(&trimmed[0..2], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            let g = u8::from_str_radix(&trimmed[2..4], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            let b = u8::from_str_radix(&trimmed[4..6], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            Ok([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&trimmed[0..2], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            let g = u8::from_str_radix(&trimmed[2..4], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            let b = u8::from_str_radix(&trimmed[4..6], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            let a = u8::from_str_radix(&trimmed[6..8], 16)
                .map_err(|_| VfxError::InvalidColor(hex.to_string()))?;
            Ok([r, g, b, a])
        }
        _ => Err(VfxError::InvalidColor(hex.to_string())),
    }
}

/// Parses a hex RGB string, returning `default` if invalid or `"None"`.
pub fn parse_hex_rgb_or_default(hex: &str, default: [u8; 3]) -> [u8; 3] {
    if hex.trim().eq_ignore_ascii_case("none") || hex.trim().is_empty() {
        return default;
    }
    hex_to_rgb(hex).unwrap_or(default)
}

/// Evaluates the 3-stop cubic Hermite vertical gradient with specular gloss highlights
/// and bottom inner bevel shading matching `backend_renderer.py::build_top_layer_extruded_plastic`.
pub fn sample_vertical_gradient_row(
    ratio: f32,
    stops: GradientStops,
    gloss_intensity: f32,
    outline_only: bool,
) -> [u8; 3] {
    let ratio = ratio.clamp(0.0, 1.0);

    // 1. 3-Stop Hermite S-Curve Gradient
    let (mut r, mut g, mut b) = if ratio <= 0.5 {
        let t = ratio * 2.0;
        let smooth = t * t * (3.0 - 2.0 * t);
        (
            stops.top[0] as f32 * (1.0 - smooth) + stops.mid[0] as f32 * smooth,
            stops.top[1] as f32 * (1.0 - smooth) + stops.mid[1] as f32 * smooth,
            stops.top[2] as f32 * (1.0 - smooth) + stops.mid[2] as f32 * smooth,
        )
    } else {
        let t = (ratio - 0.5) * 2.0;
        let smooth = t * t * (3.0 - 2.0 * t);
        (
            stops.mid[0] as f32 * (1.0 - smooth) + stops.bot[0] as f32 * smooth,
            stops.mid[1] as f32 * (1.0 - smooth) + stops.bot[1] as f32 * smooth,
            stops.mid[2] as f32 * (1.0 - smooth) + stops.bot[2] as f32 * smooth,
        )
    };

    // 2. Specular Gloss & Metallic Sheen (gloss_intensity 0.0..=2.5)
    let g_val = gloss_intensity.clamp(0.0, 2.5);
    if g_val > 0.0 && !outline_only {
        // Top Specular Glass Rim (Upper 22%)
        if ratio < 0.22 {
            let rim = (1.0 - (ratio / 0.22)).powf(1.2) * 0.95 * g_val;
            let k = rim.min(1.0);
            r += (255.0 - r) * k;
            g += (255.0 - g) * k;
            b += (255.0 - b) * k;
        }

        // Polished Studio Glass / Acrylic Body Reflection (Upper 50%)
        if ratio < 0.50 {
            let body = (1.0 - (ratio / 0.50)).powf(1.4) * 0.45 * g_val;
            let k = body.min(1.0);
            r += (255.0 - r) * k;
            g += (255.0 - g) * k;
            b += (255.0 - b) * k;
        }

        // Ultra Metallic Shine Horizon Band across ratio ~ 0.35 to 0.49
        let horizon_dist = (ratio - 0.42).abs();
        if horizon_dist < 0.07 {
            let horizon_shine = (1.0 - (horizon_dist / 0.07)).powf(1.8) * 0.65 * g_val;
            let k = horizon_shine.min(1.0);
            r += (255.0 - r) * k;
            g += (255.0 - g) * k;
            b += (255.0 - b) * k;
        }
    }

    // 3. Inner Bevel Shading near bottom edge (subtle darkening when gloss active)
    if ratio > 0.82 && !outline_only {
        let bevel = (((ratio - 0.82) / 0.18) * 0.4 * g_val.max(1.0)).clamp(0.0, 0.95);
        r *= 1.0 - bevel;
        g *= 1.0 - bevel;
        b *= 1.0 - bevel;
    }

    [
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
    ]
}
