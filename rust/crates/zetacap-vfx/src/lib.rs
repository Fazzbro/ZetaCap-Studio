//! VFX rendering crate for ZetaCap Studio (3D kinetic typography, specular gloss, 3D LUTs).

pub mod animation;
pub mod color;
pub mod error;
pub mod fml_malayalam;
pub mod font;
pub mod lut;
pub mod preview;
pub mod text_renderer;

pub use zetacap_core;

pub use animation::{
    animate_caption_layer, apply_wipe_filter, ease_out_back, get_entry_tilt, get_spring_scale,
    make_rise_position, smooth_spring, smooth_spring_with_w, transform_rgba_scale_tilt,
    wipe_alpha_at, KineticPreset, KineticTextEffect,
};
pub use color::{
    hex_to_rgb, hex_to_rgba, parse_hex_rgb_or_default, sample_vertical_gradient_row,
    GradientStops,
};
pub use error::{Result, VfxError};
pub use font::{resolve_font_path, FontRegistry, LoadedFont};
pub use lut::{apply_auto_correct_bytes, apply_color_grade_bytes, CubeLut};
pub use preview::{
    default_sample_words, generate_style_preview, generate_style_preview_image,
    StylePreviewRequest,
};
pub use text_renderer::{
    alpha_composite_at, build_extruded_text_layer, effective_layer_pad, gaussian_blur_gray,
    gaussian_blur_rgba, render_caption_chunk, render_custom_rotoscope_layer, rgba_alpha_bbox,
    RenderedCaptionBlock, TextLayerStyle,
};

use std::path::PathBuf;
use zetacap_core::{AppConfig, CaptionChunk, ColorGradeStyle, RenderSettings};

/// Stateful convenience facade bundling `AppConfig` and a shared thread-safe `FontRegistry`.
#[derive(Debug, Default)]
pub struct VfxEngine {
    pub config: AppConfig,
    pub fonts: FontRegistry,
}

impl VfxEngine {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            fonts: FontRegistry::new(),
        }
    }

    pub fn load_lut(
        &self,
        style: ColorGradeStyle,
        custom_lut_path: Option<&str>,
    ) -> Result<Option<CubeLut>> {
        CubeLut::resolve_and_load(style, custom_lut_path, &self.config)
    }

    pub fn render_chunk(
        &self,
        chunk: &CaptionChunk,
        canvas_w: u32,
        canvas_h: u32,
        base_settings: &RenderSettings,
    ) -> Result<RenderedCaptionBlock> {
        render_caption_chunk(
            chunk,
            canvas_w,
            canvas_h,
            base_settings,
            &self.fonts,
            &self.config,
            None,
        )
    }

    pub fn generate_preview(&self, req: &StylePreviewRequest<'_>) -> Result<PathBuf> {
        generate_style_preview(req, &self.fonts, &self.config)
    }

    pub fn generate_preview_image(
        &self,
        req: &StylePreviewRequest<'_>,
    ) -> Result<image::RgbaImage> {
        generate_style_preview_image(req, &self.fonts, &self.config)
    }
}
