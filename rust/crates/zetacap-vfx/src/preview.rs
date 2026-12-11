use crate::error::Result;
use crate::font::FontRegistry;
use crate::lut::apply_color_grade_bytes;
use crate::text_renderer::{
    alpha_composite_at, render_caption_chunk, render_custom_rotoscope_layer,
};
use image::{Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use zetacap_core::{
    split_words_into_chunks, AppConfig, CaptionChunk, PresetChoreographer, PresetChoreographyMode,
    RenderSettings, RotoscopeWordMode, WordOverride, WordTimestamp,
};

/// Input parameters for instant high-res PNG style preview generation (`generate_style_preview`).
#[derive(Debug, Clone)]
pub struct StylePreviewRequest<'a> {
    /// Optional decoded background video frame (e.g. from `zetacap-media`).
    /// When `None`, falls back to the studio slate `#0F172A` canvas.
    pub background_frame: Option<&'a RgbaImage>,
    /// Optional explicit canvas size `(width, height)`. Defaults to background dimensions or `1080x1920`.
    pub canvas_size: Option<(u32, u32)>,
    /// Transcript words (falls back to default sample words when empty).
    pub words: &'a [WordTimestamp],
    /// Per-word overrides from the Word Editor.
    pub overrides: &'a [WordOverride],
    /// Active timestamp in seconds used to select the matching caption chunk.
    pub preview_timestamp: f64,
    /// Studio styling & typography settings.
    pub settings: &'a RenderSettings,
    /// Whether to apply `settings.color_grade_style` to `background_frame` during preview.
    pub apply_color_grade: bool,
    /// Optional output PNG path (defaults to `config.output_dir.join("live_style_preview.png")`).
    pub output_path: Option<&'a Path>,
}

impl<'a> StylePreviewRequest<'a> {
    pub fn new(settings: &'a RenderSettings) -> Self {
        Self {
            background_frame: None,
            canvas_size: None,
            words: &[],
            overrides: &[],
            preview_timestamp: 0.0,
            settings,
            apply_color_grade: false,
            output_path: None,
        }
    }
}

/// Default sample words used by Live Style Preview when no transcript has been extracted yet.
pub fn default_sample_words() -> Vec<WordTimestamp> {
    [
        "stop",
        "posting",
        "disconnected",
        "videos",
        "because",
        "nobody",
        "watches",
        "them",
    ]
    .iter()
    .enumerate()
    .map(|(i, w)| WordTimestamp::new(i, *w, i as f64 * 0.4, (i + 1) as f64 * 0.4))
    .collect()
}

/// Renders an instant RGBA style preview matching `backend_renderer.py::generate_style_preview_gui`.
pub fn generate_style_preview_image(
    req: &StylePreviewRequest<'_>,
    font_registry: &FontRegistry,
    config: &AppConfig,
) -> Result<RgbaImage> {
    let mut canvas = if let Some(bg) = req.background_frame {
        bg.clone()
    } else {
        let (w, h) = req.canvas_size.unwrap_or((1080, 1920));
        RgbaImage::from_pixel(w.max(1), h.max(1), Rgba([15, 23, 42, 255]))
    };

    if req.apply_color_grade {
        let (w, h) = canvas.dimensions();
        let _ = (w, h);
        apply_color_grade_bytes(
            canvas.as_mut(),
            true,
            req.settings.color_grade_style,
            req.settings.custom_lut_path.as_deref(),
            config,
        )?;
    }

    let (canvas_w, canvas_h) = canvas.dimensions();

    let owned_samples;
    let source_words: &[WordTimestamp] = if req.words.is_empty() {
        owned_samples = default_sample_words();
        &owned_samples
    } else {
        req.words
    };

    let mut choreographer_opt = if !req.settings.multi_preset_pool.is_empty() {
        let mode: PresetChoreographyMode = req
            .settings
            .multi_preset_mode
            .parse()
            .unwrap_or(PresetChoreographyMode::SinglePreset);
        Some(PresetChoreographer::new(
            &req.settings.multi_preset_pool,
            mode,
            req.settings.multi_preset_lock_alignment,
            req.settings.multi_preset_unified_zoom,
            req.settings.clone(),
            config,
        ))
    } else {
        None
    };

    let chunks = split_words_into_chunks(
        source_words,
        req.overrides,
        req.settings,
        choreographer_opt.as_mut(),
    );

    let selected_chunk: Option<&CaptionChunk> = if chunks.is_empty() {
        None
    } else if req.words.is_empty() {
        chunks.first()
    } else {
        let mut matched: Option<&CaptionChunk> = None;
        for c in &chunks {
            if c.start - 0.01 <= req.preview_timestamp && req.preview_timestamp <= c.end + 0.1 {
                if matched.is_none() || req.preview_timestamp >= c.start - 0.01 {
                    matched = Some(c);
                }
            }
        }
        if matched.is_none() && req.preview_timestamp <= 0.01 {
            matched = chunks.first();
        }
        matched
    };

    if let Some((roto_img, rx, ry)) =
        render_custom_rotoscope_layer(req.settings, canvas_w, canvas_h, font_registry, config)?
    {
        if req.preview_timestamp >= req.settings.rotoscope_start_sec
            && req.preview_timestamp <= req.settings.rotoscope_end_sec
        {
            alpha_composite_at(&mut canvas, &roto_img, rx, ry);
        }
    }

    if let Some(chunk) = selected_chunk {
        let rendered = render_caption_chunk(
            chunk,
            canvas_w,
            canvas_h,
            req.settings,
            font_registry,
            config,
            None,
        )?;
        let _is_behind = chunk.top_line.rotoscope_override == RotoscopeWordMode::BehindSpeaker
            || chunk
                .bottom_line
                .as_ref()
                .is_some_and(|b| b.rotoscope_override == RotoscopeWordMode::BehindSpeaker);
        alpha_composite_at(&mut canvas, &rendered.image, rendered.x, rendered.y);
    }

    Ok(canvas)
}

/// Renders the style preview and saves it as a PNG file, returning the written file path.
pub fn generate_style_preview(
    req: &StylePreviewRequest<'_>,
    font_registry: &FontRegistry,
    config: &AppConfig,
) -> Result<PathBuf> {
    let img = generate_style_preview_image(req, font_registry, config)?;
    let target = req
        .output_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| config.output_dir.join("live_style_preview.png"));

    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    // Save RGB PNG (matching Python `bg.convert("RGB").save(preview_path, "PNG")`)
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    rgb.save_with_format(&target, image::ImageFormat::Png)?;
    Ok(target)
}
