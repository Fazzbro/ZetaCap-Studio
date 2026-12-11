use image::{Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use zetacap_core::{
    split_words_into_chunks, AppConfig, ColorGradeStyle, LinesMode, RenderSettings, Sheen3dScope,
    TextAnimationStyle, VerticalAlignment, WordOverride, WordTimestamp,
};
use zetacap_vfx::{
    alpha_composite_at, apply_color_grade_bytes, apply_wipe_filter, build_extruded_text_layer,
    ease_out_back, generate_style_preview, generate_style_preview_image, get_entry_tilt,
    get_spring_scale, hex_to_rgb, hex_to_rgba, make_rise_position, render_caption_chunk,
    resolve_font_path, sample_vertical_gradient_row, smooth_spring, transform_rgba_scale_tilt,
    CubeLut, FontRegistry, GradientStops, KineticTextEffect, StylePreviewRequest, TextLayerStyle,
    VfxEngine,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn test_config(temp_dir: &Path) -> AppConfig {
    let root = repo_root();
    AppConfig {
        opencv_model_dir: temp_dir.join("opencv"),
        whisper_model_dir: temp_dir.join("whisper"),
        output_dir: temp_dir.join("outputs"),
        user_fonts_dir: temp_dir.join("user_fonts"),
        presets_dir: root.join("presets"),
        transition_video_path: root.join("project/assets/transition_landscape.mov"),
        gemini_api_key: None,
    }
}

#[test]
fn font_resolution_and_all_bundled_fonts_render() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    cfg.ensure_directories().unwrap();

    // Copy a bundled font into USER_FONTS_DIR to verify custom user font resolution.
    let poppins_path = repo_root().join("Poppins-Bold.ttf");
    assert!(poppins_path.is_file(), "expected repo Poppins-Bold.ttf");
    let custom_user_font = cfg.user_fonts_dir.join("MyBrandFont.ttf");
    std::fs::copy(&poppins_path, &custom_user_font).unwrap();

    let registry = FontRegistry::new();

    for font_name in [
        "Poppins Bold",
        "Poppins Medium",
        "Helvetica Bold",
        "Helvetica Oblique",
        "SF Pro Display",
        "Fraunces",
        "Mojangles",
        "MyBrandFont.ttf",
    ] {
        let resolved = resolve_font_path(Some(font_name), None, &cfg);
        assert!(
            resolved.as_ref().is_some_and(|p| p.is_file()),
            "font '{font_name}' failed to resolve: {resolved:?}"
        );
        let loaded = registry
            .load_font(Some(font_name), None, &cfg)
            .unwrap_or_else(|e| panic!("failed to load '{font_name}': {e}"));

        let mask = loaded.render_tight_text_mask("ZetaCap", 96.0, -4.0, 20, false, 3);
        let non_zero = mask.pixels().filter(|p| p.0[0] > 0).count();
        assert!(
            non_zero > 100,
            "expected non-empty rasterized mask for '{font_name}', got {non_zero} pixels"
        );
        assert!(loaded.measure_line_width("ZetaCap", 96.0, -4.0) > 50.0);
    }

    // Explicit custom uploaded font path
    let custom_resolved = resolve_font_path(
        Some("Custom Uploaded (Use File Below)"),
        Some(custom_user_font.to_str().unwrap()),
        &cfg,
    );
    assert_eq!(custom_resolved.as_deref(), Some(custom_user_font.as_path()));

    // Outline-only rendering for rotoscope outline over subject mode
    let loaded = registry.load_font(Some("Poppins Bold"), None, &cfg).unwrap();
    let outline = loaded.render_tight_text_mask("O", 160.0, 0.0, 20, true, 4);
    let outline_px = outline.pixels().filter(|p| p.0[0] > 0).count();
    assert!(outline_px > 50, "expected hollow outline pixels");
    let (ow, oh) = outline.dimensions();
    let center_alpha = outline.get_pixel(ow / 2, oh / 2).0[0];
    assert_eq!(center_alpha, 0, "interior of hollow 'O' must remain empty");
}

#[test]
fn gradient_and_specular_gloss_math() {
    assert_eq!(hex_to_rgb("#FF7300").unwrap(), [255, 115, 0]);
    assert_eq!(hex_to_rgb("fff").unwrap(), [255, 255, 255]);
    assert_eq!(hex_to_rgba("#11223380").unwrap(), [0x11, 0x22, 0x33, 0x80]);
    assert!(hex_to_rgb("invalid").is_err());

    let stops = GradientStops::new([255, 200, 0], [200, 80, 0], [100, 10, 0]);

    // Flat (gloss_intensity = 0.0) hits exact endpoints and midpoint
    assert_eq!(
        sample_vertical_gradient_row(0.0, stops, 0.0, false),
        [255, 200, 0]
    );
    assert_eq!(
        sample_vertical_gradient_row(0.5, stops, 0.0, false),
        [200, 80, 0]
    );
    let flat_bot = sample_vertical_gradient_row(1.0, stops, 0.0, false);
    assert!(flat_bot[0] < 100, "bottom inner bevel darkens bottom edge");

    // Specular gloss brightens top rim (0.05) and metallic horizon (0.42)
    let flat_rim = sample_vertical_gradient_row(0.05, stops, 0.0, false);
    let glossy_rim = sample_vertical_gradient_row(0.05, stops, 2.0, false);
    assert!(glossy_rim[2] > flat_rim[2] + 100);

    let flat_horizon = sample_vertical_gradient_row(0.42, stops, 0.0, false);
    let glossy_horizon = sample_vertical_gradient_row(0.42, stops, 2.2, false);
    assert!(glossy_horizon[1] > flat_horizon[1] + 80);

    // Outline-only ignores gloss
    assert_eq!(
        sample_vertical_gradient_row(0.05, stops, 2.5, true),
        sample_vertical_gradient_row(0.05, stops, 0.0, true)
    );
}

#[test]
fn extruded_3d_shadow_glow_bg_box_and_brush() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let registry = FontRegistry::new();

    let plain_style = TextLayerStyle {
        font_source: "Poppins Bold".to_string(),
        font_size: 110,
        gloss_intensity: 0.0,
        show_shadow: false,
        show_glow: false,
        ..Default::default()
    };
    let plain =
        build_extruded_text_layer("STOP", &plain_style, &registry, &cfg, None).unwrap();

    let rich_style = TextLayerStyle {
        font_source: "Poppins Bold".to_string(),
        font_size: 110,
        gloss_intensity: 1.5,
        show_shadow: true,
        shadow_depth: 8,
        shadow_step_x: 2,
        shadow_step_y: 2,
        show_glow: true,
        glow_hex: "#FF7300".to_string(),
        glow_strength: 1.3,
        highlight_word: Some("STOP".to_string()),
        ..Default::default()
    };
    let brush_path = repo_root().join("assets/brush_green.png");
    let rich = build_extruded_text_layer(
        "STOP NOW",
        &rich_style,
        &registry,
        &cfg,
        if brush_path.is_file() {
            Some(brush_path.as_path())
        } else {
            None
        },
    )
    .unwrap();

    let plain_ink = plain.pixels().filter(|p| p.0[3] > 0).count();
    let rich_ink = rich.pixels().filter(|p| p.0[3] > 0).count();
    assert!(
        rich_ink > plain_ink,
        "extrusion + glow + brush should expand non-transparent coverage"
    );

    // Verify green pixels exist from highlighted word / green brush
    let green_dominant = rich
        .pixels()
        .filter(|p| p.0[3] > 128 && p.0[1] > p.0[0].saturating_add(30) && p.0[1] > p.0[2].saturating_add(30))
        .count();
    assert!(
        green_dominant > 100,
        "expected green-dominant pixels for highlight word + brush_green.png"
    );

    // Negative shadow steps should not panic or drop pixels
    let neg_shadow_style = TextLayerStyle {
        shadow_step_x: -2,
        shadow_step_y: -2,
        shadow_depth: 6,
        show_glow: false,
        ..plain_style
    };
    let neg =
        build_extruded_text_layer("TEST", &neg_shadow_style, &registry, &cfg, None).unwrap();
    assert!(neg.pixels().filter(|p| p.0[3] > 0).count() > 50);

    // Stacked 2-line caption chunk with background box & TopLineOnly sheen scope
    let mut settings = RenderSettings::default();
    settings.bg_box_enable = true;
    settings.bg_box_color = "#F5F2DA".to_string();
    settings.lines_mode = LinesMode::TwoLines;
    settings.sheen_3d_scope = Sheen3dScope::TopLineOnly;

    let words = vec![
        WordTimestamp::new(0, "stop", 0.0, 0.5),
        WordTimestamp::new(1, "scrolling", 0.5, 1.0),
    ];
    let chunks = split_words_into_chunks(&words, &[], &settings, None);
    assert_eq!(chunks.len(), 1);
    let block = render_caption_chunk(&chunks[0], 1080, 1920, &settings, &registry, &cfg, None)
        .unwrap();
    assert!(block.bottom_layer.is_some());
    assert!(block.bg_box.is_some());
    // Corner pixel of background box should match #F5F2DA
    let (ref box_img, _, _) = block.bg_box.unwrap();
    assert_eq!(box_img.get_pixel(0, 0).0, [0xF5, 0xF2, 0xDA, 255]);
}

#[test]
fn kinetic_animation_math_and_text_effect() {
    assert!((ease_out_back(0.0) - 0.0).abs() < 1e-6);
    assert!(ease_out_back(0.6) > 1.0, "ease_out_back overshoots 1.0");
    assert!((ease_out_back(1.0) - 1.0).abs() < 1e-6);

    assert!((smooth_spring(0.0) - 0.0).abs() < 1e-6);
    assert!(smooth_spring(1.5) > 0.999);

    assert!((get_spring_scale(0.0, 0.25) - 0.75).abs() < 1e-6);
    assert!(get_spring_scale(0.10, 0.25) > 1.0);
    assert!((get_spring_scale(0.25, 0.25) - 1.0).abs() < 1e-6);

    assert!((get_entry_tilt(0.0, 0.25, -2.8) - (-2.8)).abs() < 1e-6);
    assert!((get_entry_tilt(0.25, 0.25, -2.8) - 0.0).abs() < 1e-6);

    let (rx0, ry0) = make_rise_position(100.0, 200.0, 0.0, 1.0, 80.0, 5.0, -5.0);
    assert!((rx0 - 105.0).abs() < 1e-6);
    assert!((ry0 - 275.0).abs() < 1e-6);
    let (_, ry1) = make_rise_position(100.0, 200.0, 0.25, 1.0, 80.0, 5.0, -5.0);
    assert!((ry1 - 195.0).abs() < 1e-6);

    // Wipe filter verification
    let src = RgbaImage::from_pixel(200, 40, Rgba([255, 128, 0, 255]));
    let w0 = apply_wipe_filter(&src, 0.0, 0.3, 35);
    assert!(w0.pixels().all(|p| p.0[3] == 0));

    let w_mid = apply_wipe_filter(&src, 0.1, 0.3, 35);
    assert_eq!(w_mid.get_pixel(5, 20).0[3], 255);
    assert_eq!(w_mid.get_pixel(195, 20).0[3], 0);

    let w_end = apply_wipe_filter(&src, 0.3, 0.3, 35);
    assert_eq!(w_end.get_pixel(195, 20).0[3], 255);

    // KineticTextEffect (FadeInBlur & Slide)
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let registry = FontRegistry::new();
    let font = registry.load_font(Some("Poppins Bold"), None, &cfg).unwrap();

    let style = TextLayerStyle {
        font_source: "Poppins Bold".to_string(),
        font_size: 90,
        tracking: -4,
        show_glow: false,
        ..Default::default()
    };
    let text = "Hello World";
    let layer = build_extruded_text_layer(text, &style, &registry, &cfg, None).unwrap();

    let blur_fx = KineticTextEffect::from_style(
        layer.clone(),
        text,
        &font,
        90.0,
        35,
        -4.0,
        TextAnimationStyle::FadeInBlur,
        1.0,
    );
    let mid_frame = blur_fx.render_frame(0.05);
    assert_ne!(mid_frame.as_raw(), layer.as_raw());
    let settled = blur_fx.render_frame(2.0);
    assert_eq!(settled.as_raw(), layer.as_raw());

    let slide_fx = KineticTextEffect::from_style(
        layer.clone(),
        text,
        &font,
        90.0,
        35,
        -4.0,
        TextAnimationStyle::Slide,
        1.0,
    );
    let slide_settled = slide_fx.render_frame(2.0);
    assert_eq!(slide_settled.as_raw(), layer.as_raw());

    let tilted = transform_rgba_scale_tilt(&layer, 1.12, -2.5);
    assert_eq!(tilted.dimensions(), layer.dimensions());
    assert!(tilted.pixels().filter(|p| p.0[3] > 0).count() > 100);
}

#[test]
fn cube_lut_parsing_and_trilinear_color_grading() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());

    // 1. Built-in Moody B&W LUT produces monochrome RGB
    let bw_lut = CubeLut::resolve_and_load(ColorGradeStyle::MoodyBw, None, &cfg)
        .unwrap()
        .expect("Moody B&W LUT should load");
    assert_eq!(bw_lut.size, 17);

    let mut rgba = vec![200, 60, 40, 123, 50, 180, 220, 255];
    bw_lut.apply_to_rgba_bytes(&mut rgba);
    assert_eq!(rgba[3], 123, "alpha must be preserved");
    assert_eq!(rgba[7], 255);
    assert!(rgba[0].abs_diff(rgba[1]) <= 1 && rgba[1].abs_diff(rgba[2]) <= 1);
    assert!(rgba[4].abs_diff(rgba[5]) <= 1 && rgba[5].abs_diff(rgba[6]) <= 1);

    // 2. Built-in Teal & Orange + Vibrant Pop LUTs load and transform pixels
    let teal_lut = CubeLut::resolve_and_load(ColorGradeStyle::CinematicTealOrange, None, &cfg)
        .unwrap()
        .unwrap();
    assert_eq!(teal_lut.size, 17);
    let pop_lut = CubeLut::resolve_and_load(ColorGradeStyle::VibrantPop, None, &cfg)
        .unwrap()
        .unwrap();
    assert_eq!(pop_lut.size, 17);

    let sample_in = [180u8, 100, 80];
    let mut pop_px = sample_in;
    pop_lut.apply_to_rgb_bytes(&mut pop_px);
    assert_ne!(pop_px, sample_in);

    // 3. Custom .cube parsing + exact trilinear interpolation + DOMAIN_MIN/MAX
    let cube_str = "\
TITLE \"Invert_2x2x2\"
LUT_3D_SIZE 2
DOMAIN_MIN 0.0 0.0 0.0
DOMAIN_MAX 1.0 1.0 1.0
1.0 1.0 1.0
0.0 1.0 1.0
1.0 0.0 1.0
0.0 0.0 1.0
1.0 1.0 0.0
0.0 1.0 0.0
1.0 0.0 0.0
0.0 0.0 0.0
";
    let inv = CubeLut::from_cube_str(cube_str).unwrap();
    let mid = inv.sample_trilinear([0.25, 0.5, 0.75]);
    assert!((mid[0] - 0.75).abs() < 1e-5);
    assert!((mid[1] - 0.50).abs() < 1e-5);
    assert!((mid[2] - 0.25).abs() < 1e-5);

    // Custom upload via file
    let custom_cube = tmp.path().join("custom.cube");
    std::fs::write(&custom_cube, cube_str).unwrap();
    let mut rgb_buf = vec![64u8, 128, 192];
    apply_color_grade_bytes(
        &mut rgb_buf,
        false,
        ColorGradeStyle::CustomUpload,
        Some(custom_cube.to_str().unwrap()),
        &cfg,
    )
    .unwrap();
    assert!((rgb_buf[0] as i32 - 191).abs() <= 1);
    assert!((rgb_buf[1] as i32 - 127).abs() <= 1);
    assert!((rgb_buf[2] as i32 - 63).abs() <= 1);

    // Malformed LUT rejected
    assert!(CubeLut::from_cube_str("LUT_3D_SIZE 2\n0.0 0.0 0.0\n").is_err());
}

#[test]
fn style_preview_png_generation() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    cfg.ensure_directories().unwrap();

    let engine = VfxEngine::new(cfg.clone());
    let mut settings = RenderSettings::default();
    settings.vertical_alignment = VerticalAlignment::Center;
    settings.bg_box_enable = true;

    let out_png = tmp.path().join("preview_default.png");
    let mut req = StylePreviewRequest::new(&settings);
    req.output_path = Some(&out_png);

    let saved = generate_style_preview(&req, &engine.fonts, &cfg).unwrap();
    assert_eq!(saved, out_png);
    assert!(out_png.is_file());

    let decoded = image::open(&out_png).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (1080, 1920));
    // Verify pixels differ from solid slate background (#0F172A) where caption/box rendered
    let changed = decoded
        .pixels()
        .filter(|p| p.0[0] != 15 || p.0[1] != 23 || p.0[2] != 42)
        .count();
    assert!(changed > 5_000, "expected rendered caption pixels in preview");

    // Preview with custom background frame, transcript words, override, and color grade
    let bg = RgbaImage::from_pixel(720, 1280, Rgba([200, 80, 60, 255]));
    let words = vec![
        WordTimestamp::new(0, "rust", 0.0, 0.5),
        WordTimestamp::new(1, "vfx", 0.5, 1.0),
    ];
    let overrides = vec![WordOverride {
        word_index: 1,
        color_override: Some("#00FF00|#00AA00|#005500".to_string()),
        ..Default::default()
    }];
    settings.color_grade_style = ColorGradeStyle::MoodyBw;
    settings.bg_box_enable = false;

    let mut req2 = StylePreviewRequest::new(&settings);
    req2.background_frame = Some(&bg);
    req2.words = &words;
    req2.overrides = &overrides;
    req2.preview_timestamp = 0.6;
    req2.apply_color_grade = true;

    let img2 = generate_style_preview_image(&req2, &engine.fonts, &cfg).unwrap();
    assert_eq!(img2.dimensions(), (720, 1280));
    // Top-left corner came from background frame graded by Moody B&W -> monochrome
    let corner = img2.get_pixel(0, 0).0;
    assert!(corner[0].abs_diff(corner[1]) <= 1 && corner[1].abs_diff(corner[2]) <= 1);

    // Ensure alpha_composite_at sanity on small buffer
    let mut dst = RgbaImage::from_pixel(10, 10, Rgba([0, 0, 0, 255]));
    let src = RgbaImage::from_pixel(4, 4, Rgba([200, 100, 50, 128]));
    alpha_composite_at(&mut dst, &src, -2, -2);
    assert_eq!(dst.get_pixel(0, 0).0[3], 255);
    assert!(dst.get_pixel(0, 0).0[0] > 90);
}

#[test]
fn non_english_font_install_and_unicode_malayalam_shaping() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    cfg.ensure_directories().unwrap();
    let registry = FontRegistry::new();

    // 1. User font install workflow copies a font into USER_FONTS_DIR and surfaces it in get_available_fonts()
    let sample_src = repo_root().join("Poppins-Bold.ttf");
    let copied_src = tmp.path().join("Malayalam-Sample.ttf");
    std::fs::copy(&sample_src, &copied_src).unwrap();
    let installed_name = cfg.install_user_font(&copied_src).unwrap();
    assert_eq!(installed_name, "Malayalam-Sample.ttf");
    assert!(cfg.get_available_fonts().contains(&installed_name));
    assert_eq!(
        resolve_font_path(Some(&installed_name), None, &cfg).as_deref(),
        Some(cfg.user_fonts_dir.join(&installed_name).as_path())
    );

    // 2. If Windows Kartika/Nirmala or Linux Noto Malayalam exists, verify real Unicode Malayalam
    // OpenType shaping + script fallback when primary preset is Latin-only Poppins Bold
    let ml_text = "മലയാളം നമസ്കാരം";
    let primary_latin = registry.load_font(Some("Poppins Bold"), None, &cfg).unwrap();
    assert!(!primary_latin.supports_text(ml_text));

    let resolved_ml = registry
        .load_font_for_text(ml_text, Some("Poppins Bold"), None, &cfg)
        .unwrap();
    if resolved_ml.supports_text(ml_text) {
        let mask = resolved_ml.render_tight_text_mask(ml_text, 96.0, 0.0, 20, false, 2);
        let non_zero = mask.pixels().filter(|p| p.0[0] > 0).count();
        assert!(
            non_zero > 500,
            "expected non-empty shaped Malayalam mask pixels, got {non_zero}"
        );
        let ranges = resolved_ml.compute_slice_ranges(ml_text, 96.0, 0.0, 20, mask.width(), true);
        assert_eq!(ranges.len(), 2, "expected 2 per-word kinetic slices for Malayalam phrase");

        let style = TextLayerStyle {
            font_source: "Poppins Bold".to_string(),
            font_size: 96,
            ..Default::default()
        };
        let layer = build_extruded_text_layer(ml_text, &style, &registry, &cfg, None).unwrap();
        assert!(layer.pixels().filter(|p| p.0[3] > 0).count() > 500);
    }

    // 3. Different Unicode Malayalam fonts (e.g. Windows kartika.ttf vs kartikab.ttf) produce distinct pixels
    let kartika = Path::new(r"C:\Windows\Fonts\kartika.ttf");
    let kartikab = Path::new(r"C:\Windows\Fonts\kartikab.ttf");
    if kartika.is_file() && kartikab.is_file() {
        let style_reg = TextLayerStyle {
            font_source: kartika.to_string_lossy().into_owned(),
            font_size: 96,
            ..Default::default()
        };
        let style_bold = TextLayerStyle {
            font_source: kartikab.to_string_lossy().into_owned(),
            font_size: 96,
            ..Default::default()
        };
        let img_reg = build_extruded_text_layer("നിങ്ങൾ?", &style_reg, &registry, &cfg, None).unwrap();
        let img_bold = build_extruded_text_layer("നിങ്ങൾ?", &style_bold, &registry, &cfg, None).unwrap();
        assert_ne!(
            img_reg.as_raw(),
            img_bold.as_raw(),
            "distinct Malayalam fonts must produce distinct rendered pixels"
        );
    }

    // 4. FML / Malayalam-Editor-Artham.ttf detection + automatic Unicode->FML rendering if installed
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let artham = PathBuf::from(home)
            .join("Documents")
            .join("ZetaCap")
            .join("Fonts")
            .join("Malayalam-Editor-Artham.ttf");
        if artham.is_file() {
            let loaded_artham = registry.load_from_path(&artham).unwrap();
            assert!(
                loaded_artham.is_fml_malayalam(),
                "Malayalam-Editor-Artham.ttf must be detected as FML Malayalam"
            );
            let style_artham = TextLayerStyle {
                font_source: artham.to_string_lossy().into_owned(),
                font_size: 96,
                ..Default::default()
            };
            let style_default = TextLayerStyle {
                font_source: "Poppins Bold".to_string(),
                font_size: 96,
                ..Default::default()
            };
            let img_artham =
                build_extruded_text_layer("നിങ്ങൾ ടൈപ്പ്?", &style_artham, &registry, &cfg, None)
                    .unwrap();
            let img_default =
                build_extruded_text_layer("നിങ്ങൾ ടൈപ്പ്?", &style_default, &registry, &cfg, None)
                    .unwrap();
            assert!(img_artham.pixels().filter(|p| p.0[3] > 0).count() > 500);
            assert_ne!(
                img_artham.as_raw(),
                img_default.as_raw(),
                "FML Malayalam font must render distinctly from default fallback"
            );
        }
    }
}
