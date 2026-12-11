use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use zetacap_core::{
    apply_word_overrides, apply_word_replacements, format_caption_text,
    format_words_into_caption_chunks, get_installed_presets, get_volume_segments,
    invert_silences_to_sound_segments, load_preset_data, load_preset_file,
    parse_duration_from_ffmpeg_stderr, parse_silencedetect_stderr, resolve_preset_path,
    save_preset_json, save_zeta_bundle, split_words_into_chunks, AppConfig, AudioAspectRatio,
    AudioSegment, ColorGradeStyle, LinesMode, MultiFontMode, OutputMode, PresetChoreographer,
    PresetChoreographyMode, PresetFormat, RenderSettings, RotoscopeWordMode, SfxConfig,
    SfxTriggerMode, Sheen3dScope, SilenceInterval, TextAnimationStyle, TrackingMode,
    VerticalAlignment, WordOverride, WordTimestamp, ZoomEasing, ZoomKeyframe,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("workspace root parent")
        .to_path_buf()
}

#[test]
fn app_config_roundtrip_and_font_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let fonts_dir = dir.path().join("fonts");
    let out_dir = dir.path().join("outputs");
    let opencv_dir = dir.path().join("opencv");
    let whisper_dir = dir.path().join("whisper");
    let presets_dir = dir.path().join("presets");
    let cfg_path = dir.path().join("config.json");

    let cfg = AppConfig {
        opencv_model_dir: opencv_dir.clone(),
        whisper_model_dir: whisper_dir.clone(),
        output_dir: out_dir.clone(),
        user_fonts_dir: fonts_dir.clone(),
        presets_dir: presets_dir.clone(),
        transition_video_path: dir.path().join("transition.mov"),
        gemini_api_key: None,
    };

    cfg.ensure_directories().unwrap();
    assert!(opencv_dir.is_dir());
    assert!(whisper_dir.is_dir());
    assert!(out_dir.is_dir());
    assert!(fonts_dir.is_dir());

    std::fs::write(fonts_dir.join("CustomDisplay.ttf"), b"fake-ttf").unwrap();
    std::fs::write(fonts_dir.join("BrandSerif.OTF"), b"fake-otf").unwrap();
    std::fs::write(fonts_dir.join("readme.txt"), b"ignored").unwrap();

    cfg.save_to(&cfg_path).unwrap();
    let loaded = AppConfig::load_from(&cfg_path).unwrap();
    assert_eq!(loaded.opencv_model_dir, opencv_dir);
    assert_eq!(loaded.whisper_model_dir, whisper_dir);
    assert_eq!(loaded.output_dir, out_dir);
    assert_eq!(loaded.user_fonts_dir, fonts_dir);
    assert_eq!(loaded.presets_dir, presets_dir);

    assert_eq!(
        loaded.yunet_model_path(),
        opencv_dir.join("face_detection_yunet_2023mar.onnx")
    );
    assert_eq!(
        loaded.haar_model_path(),
        opencv_dir.join("haarcascade_frontalface_default.xml")
    );

    let fonts = loaded.get_available_fonts();
    assert!(fonts.contains(&"Poppins Bold".to_string()));
    assert!(fonts.contains(&"SF Pro Display".to_string()));
    assert!(fonts.contains(&"CustomDisplay.ttf".to_string()));
    assert!(fonts.contains(&"BrandSerif.OTF".to_string()));
    assert!(!fonts.contains(&"readme.txt".to_string()));

    // Legacy config with license keys should load cleanly without failing
    let legacy_json = serde_json::json!({
        "OPENCV_MODEL_DIR": opencv_dir,
        "WHISPER_MODEL_DIR": whisper_dir,
        "GUMROAD_LICENSE_KEY": "IGNORED-KEY",
        "ACTIVATED_HWID": "IGNORED-HWID"
    });
    let legacy_path = dir.path().join("legacy_config.json");
    std::fs::write(&legacy_path, serde_json::to_string_pretty(&legacy_json).unwrap()).unwrap();
    let loaded_legacy = AppConfig::load_from(&legacy_path).unwrap();
    assert_eq!(loaded_legacy.opencv_model_dir, opencv_dir);
}

#[test]
fn app_config_resolves_repo_fonts() {
    let mut cfg = AppConfig::default();
    let root = repo_root();
    cfg.presets_dir = root.join("presets");

    for name in [
        "Poppins Bold",
        "Helvetica Bold",
        "Helvetica Oblique",
        "SF Pro Display",
        "Fraunces",
        "Mojangles",
    ] {
        let resolved = cfg.resolve_font_path(Some(name), None);
        assert!(
            resolved.as_ref().is_some_and(|p| p.is_file()),
            "expected font '{name}' to resolve to an existing file, got {resolved:?}"
        );
    }
}

#[test]
fn domain_enums_and_zoom_keyframe_conversions() {
    assert_eq!(
        "Burn directly into Video (Hardsubs)"
            .parse::<OutputMode>()
            .unwrap(),
        OutputMode::BurnIn
    );
    assert_eq!(
        "Green Screen Matte (Only Captions on #00FF00)"
            .parse::<OutputMode>()
            .unwrap(),
        OutputMode::GreenScreenMatte
    );
    assert_eq!(
        "Export as Transparent MOV (Captions Only)"
            .parse::<OutputMode>()
            .unwrap(),
        OutputMode::TransparentMov
    );

    assert_eq!(
        "Cinematic Teal & Orange"
            .parse::<ColorGradeStyle>()
            .unwrap(),
        ColorGradeStyle::CinematicTealOrange
    );
    assert_eq!(
        "Cinematic Fluid Gimbal (Pro Steadicam)"
            .parse::<TrackingMode>()
            .unwrap(),
        TrackingMode::CinematicFluidGimbal
    );
    assert_eq!(
        "Fade-in Blur".parse::<TextAnimationStyle>().unwrap(),
        TextAnimationStyle::FadeInBlur
    );

    let lm_int: LinesMode = serde_json::from_str("1").unwrap();
    assert_eq!(lm_int, LinesMode::SingleLine);
    let lm_two: LinesMode = serde_json::from_str("\"2 Lines (Top + Bottom Stack)\"").unwrap();
    assert_eq!(lm_two, LinesMode::TwoLines);

    let mf_bool: MultiFontMode = serde_json::from_str("true").unwrap();
    assert_eq!(mf_bool, MultiFontMode::DualAlternating);

    let sheen_num: Sheen3dScope = serde_json::from_str("100.0").unwrap();
    assert_eq!(sheen_num, Sheen3dScope::BothLines);
    assert!(Sheen3dScope::TopLineOnly.applies_to_top());
    assert!(!Sheen3dScope::TopLineOnly.applies_to_bottom());

    assert_eq!(
        AudioAspectRatio::Portrait9x16.dimensions(),
        (1080, 1920)
    );
    assert_eq!(
        AudioAspectRatio::Landscape16x9.dimensions(),
        (1920, 1080)
    );
    assert_eq!(AudioAspectRatio::Square1x1.dimensions(), (1080, 1080));

    assert!((VerticalAlignment::Center.base_y_ratio() - 0.50).abs() < 1e-6);
    assert!((VerticalAlignment::UpperThird.base_y_ratio() - 0.28).abs() < 1e-6);
    assert!((VerticalAlignment::BottomEdge.base_y_ratio() - 0.82).abs() < 1e-6);
    assert!((VerticalAlignment::BottomThird.base_y_ratio() - 0.60).abs() < 1e-6);

    let kf = ZoomKeyframe::from_pixels(1.5, 1.25, 540.0, 480.0, 1080, 1920);
    assert!(kf.is_zoomed);
    assert!((kf.center_x - 0.5).abs() < 1e-6);
    assert!((kf.center_y - 0.25).abs() < 1e-6);
    assert_eq!(kf.center_px(1080, 1920), (540.0, 480.0));

    assert!((ZoomEasing::QuinticSmootherstep.eval(0.0) - 0.0).abs() < 1e-6);
    assert!((ZoomEasing::QuinticSmootherstep.eval(0.5) - 0.5).abs() < 1e-6);
    assert!((ZoomEasing::QuinticSmootherstep.eval(1.0) - 1.0).abs() < 1e-6);

    let sfx = SfxConfig::default();
    assert!(sfx.enabled);
    assert_eq!(sfx.trigger_mode, SfxTriggerMode::EveryChunk);
}

#[test]
fn caption_chunk_splitting_formatting_and_overrides() {
    assert_eq!(format_caption_text("  hello world "), "Hello world");
    assert_eq!(format_caption_text("zetaCap"), "ZetaCap");
    assert_eq!(format_caption_text("   "), "");

    let words = vec![
        WordTimestamp::new(0, "stop", 0.0, 0.3),
        WordTimestamp::new(1, "posting", 0.3, 0.6),
        WordTimestamp::new(2, "disconnected", 0.6, 1.0),
        WordTimestamp::new(3, "videos", 1.0, 1.4),
        WordTimestamp::new(4, "today", 1.4, 1.8),
    ];

    // 1. Two-line stacked mode (max_words = 4 -> chunk 0 has 4 words, chunk 1 has 1 word)
    let mut settings = RenderSettings::default();
    settings.max_words_per_chunk = 4;
    settings.max_chars_per_line = 22;
    settings.lines_mode = LinesMode::Auto;

    let chunks = split_words_into_chunks(&words, &[], &settings, None);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].top_line.text, "Stop posting");
    assert_eq!(
        chunks[0].bottom_line.as_ref().unwrap().text,
        "Disconnected videos"
    );
    assert_eq!(chunks[1].top_line.text, "Today");
    assert!(chunks[1].bottom_line.is_none());

    // 2. Single-line forced mode
    settings.lines_mode = LinesMode::SingleLine;
    settings.max_words_per_chunk = 3;
    let single_chunks = split_words_into_chunks(&words, &[], &settings, None);
    assert_eq!(single_chunks.len(), 2);
    assert_eq!(single_chunks[0].top_line.text, "Stop posting disconnected");
    assert!(single_chunks[0].bottom_line.is_none());
    assert_eq!(single_chunks[1].top_line.text, "Videos today");
    assert!(single_chunks[1].bottom_line.is_none());

    // 3. Per-word overrides: text edit, color 3-stop, font override, x/y nudge, deletion
    settings.lines_mode = LinesMode::TwoLines;
    settings.max_words_per_chunk = 2;
    let overrides = vec![
        WordOverride {
            word_index: 0,
            text_override: Some("quit".to_string()),
            font_override: Some("Fraunces".to_string()),
            color_override: Some("#FF0000|#AA0000|#550000".to_string()),
            x_nudge: 12.0,
            y_nudge: -6.0,
            rotoscope_override: RotoscopeWordMode::BehindSpeaker,
        },
        WordOverride {
            word_index: 2,
            rotoscope_override: RotoscopeWordMode::Deleted,
            ..Default::default()
        },
        WordOverride {
            word_index: 3,
            color_override: Some("#00FF00".to_string()),
            x_nudge: 4.0,
            y_nudge: 8.0,
            ..Default::default()
        },
    ];

    let overridden = apply_word_overrides(&words, &overrides);
    assert_eq!(overridden.len(), 4); // word #2 deleted

    let ov_chunks = split_words_into_chunks(&words, &overrides, &settings, None);
    assert_eq!(ov_chunks.len(), 2);
    assert_eq!(ov_chunks[0].top_line.text, "Quit");
    assert_eq!(
        ov_chunks[0].top_line.font_override.as_deref(),
        Some("Fraunces")
    );
    assert_eq!(
        ov_chunks[0].top_line.color_override,
        Some((
            "#FF0000".to_string(),
            "#AA0000".to_string(),
            "#550000".to_string()
        ))
    );
    assert!((ov_chunks[0].top_line.x_nudge - 12.0).abs() < 1e-6);
    assert!((ov_chunks[0].top_line.y_nudge + 6.0).abs() < 1e-6);
    assert_eq!(
        ov_chunks[0].top_line.rotoscope_override,
        RotoscopeWordMode::BehindSpeaker
    );
    assert_eq!(ov_chunks[0].bottom_line.as_ref().unwrap().text, "Posting");
    assert_eq!(ov_chunks[1].top_line.text, "Videos");
    assert_eq!(
        ov_chunks[1].top_line.color_override,
        Some((
            "#00FF00".to_string(),
            "#00FF00".to_string(),
            "#00FF00".to_string()
        ))
    );
    assert_eq!(ov_chunks[1].bottom_line.as_ref().unwrap().text, "Today");
}

#[test]
fn transcript_chunk_formatting_and_replacements() {
    let words = vec![
        WordTimestamp::new(0, "Hello", 0.0, 0.3),
        WordTimestamp::new(1, "world,", 0.3, 0.6),
        WordTimestamp::new(2, "zetta", 0.6, 0.9),
        WordTimestamp::new(3, "cap", 0.9, 1.2),
        WordTimestamp::new(4, "rocks!", 1.8, 2.2),
    ];

    let (lines, chunks) = format_words_into_caption_chunks(&words, 3, 18);
    assert_eq!(chunks.len(), 3); // split on comma after world, and pause (1.8 - 1.2 = 0.6 > 0.45) before rocks!
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("#0-#1"));
    assert!(lines[1].contains("#2-#3"));

    let mut phrase_repl = HashMap::new();
    phrase_repl.insert("zetta cap".to_string(), "ZetaCap".to_string());
    let mut idx_repl = HashMap::new();
    idx_repl.insert(0usize, "Hey".to_string());

    let res = apply_word_replacements(&words, Some(&phrase_repl), Some(&idx_repl));
    assert_eq!(res.total_matched, 2);
    assert!(res.unmatched.is_empty());
    assert_eq!(res.words.len(), 4);
    assert_eq!(res.words[0].text, "Hey");
    assert_eq!(res.words[2].text, "ZetaCap");
    assert!((res.words[2].start - 0.6).abs() < 1e-6);
    assert!((res.words[2].end - 1.2).abs() < 1e-6);
}

#[test]
fn load_all_real_repo_presets_and_roundtrip_zeta_bundle() {
    let root = repo_root();
    let mut cfg = AppConfig::default();
    cfg.presets_dir = root.join("presets");

    let installed = get_installed_presets(&cfg);
    assert!(
        installed.iter().any(|p| p.format == PresetFormat::Zeta),
        "expected .zeta presets in {}",
        cfg.presets_dir.display()
    );

    // Every .zeta in repo presets/ must deserialize cleanly
    for info in &installed {
        if info.format == PresetFormat::Zeta {
            let loaded = load_preset_file(&info.path)
                .unwrap_or_else(|e| panic!("failed to load {}: {e}", info.path.display()));
            assert!(!loaded.preset_name.is_empty());
        }
    }

    // Fuzzy preset lookup
    let resolved = resolve_preset_path("clean white", &cfg).expect("resolve clean white");
    assert!(resolved.is_file());
    let loaded_cw = load_preset_data("clean white landscape", &cfg).unwrap();
    assert_eq!(loaded_cw.settings.lines_mode, LinesMode::SingleLine);

    // Real legacy .json preset with embedded base64 font
    let legacy_json = root.join("alexhormozi vertical .json");
    if legacy_json.is_file() {
        let loaded_ah = load_preset_file(&legacy_json).unwrap();
        assert_eq!(loaded_ah.settings.multi_font_mode, MultiFontMode::DualAlternating);
        if let Some(font_path) = loaded_ah.settings.font_upload {
            assert!(Path::new(&font_path).is_file());
        }
    }

    // Roundtrip .json and .zeta bundle with bundled font, LUT, and SFX
    let temp = tempfile::tempdir().unwrap();
    let fake_font = temp.path().join("custom_test_font.ttf");
    let fake_lut = temp.path().join("custom_test.cube");
    let fake_sfx = temp.path().join("pop.wav");
    std::fs::write(&fake_font, b"TTF-BYTES").unwrap();
    std::fs::write(&fake_lut, b"LUT_3D_SIZE 2\n0 0 0\n1 1 1\n").unwrap();
    std::fs::write(&fake_sfx, b"RIFF-WAV").unwrap();

    let mut settings = RenderSettings::default();
    settings.font_preset = "Custom Uploaded Font".to_string();
    settings.font_upload = Some(fake_font.to_string_lossy().into_owned());
    settings.color_grade_style = ColorGradeStyle::CustomUpload;
    settings.custom_lut_path = Some(fake_lut.to_string_lossy().into_owned());
    settings.sfx.upload_file = Some(fake_sfx.to_string_lossy().into_owned());
    settings.t1_top = "#123456".to_string();

    let json_out = temp.path().join("test_preset.json");
    save_preset_json(&json_out, "Test Preset JSON", &settings).unwrap();
    let loaded_json = load_preset_file(&json_out).unwrap();
    assert_eq!(loaded_json.preset_name, "Test Preset JSON");
    assert_eq!(loaded_json.settings.t1_top, "#123456");

    let zeta_out = temp.path().join("test_bundle.zeta");
    save_zeta_bundle(&zeta_out, "Test Bundle", &settings).unwrap();
    let loaded_zeta = load_preset_file(&zeta_out).unwrap();
    assert_eq!(loaded_zeta.preset_name, "Test Bundle");
    assert_eq!(loaded_zeta.settings.t1_top, "#123456");

    let extracted_font = loaded_zeta.settings.font_upload.as_deref().unwrap();
    let extracted_lut = loaded_zeta.settings.custom_lut_path.as_deref().unwrap();
    let extracted_sfx = loaded_zeta.settings.sfx.upload_file.as_deref().unwrap();
    assert!(Path::new(extracted_font).is_file());
    assert!(Path::new(extracted_lut).is_file());
    assert!(Path::new(extracted_sfx).is_file());
    assert_eq!(std::fs::read(extracted_font).unwrap(), b"TTF-BYTES");
    assert_eq!(std::fs::read(extracted_sfx).unwrap(), b"RIFF-WAV");
}

#[test]
fn preset_choreographer_cadence_and_alignment_lock() {
    let dir = tempfile::tempdir().unwrap();
    let p1_path = dir.path().join("p1.json");
    let p2_path = dir.path().join("p2.json");

    let mut s1 = RenderSettings::default();
    s1.t1_top = "#FF0000".to_string();
    s1.vertical_alignment = VerticalAlignment::Top;
    s1.pos_offset_y = -100;
    save_preset_json(&p1_path, "P1", &s1).unwrap();

    let mut s2 = RenderSettings::default();
    s2.t1_top = "#00FF00".to_string();
    s2.vertical_alignment = VerticalAlignment::BottomEdge;
    s2.pos_offset_y = 200;
    save_preset_json(&p2_path, "P2", &s2).unwrap();

    let mut master = RenderSettings::default();
    master.vertical_alignment = VerticalAlignment::Center;
    master.pos_offset_y = 42;

    let l1 = load_preset_file(&p1_path).unwrap();
    let l2 = load_preset_file(&p2_path).unwrap();

    // Natural Sentence Cadence: switches on sentence punctuation (chunk 0 ends with '.') and pause >= 0.45 (chunk 2 -> 3)
    let chunks = vec![
        vec![WordTimestamp::new(0, "Hello.", 0.0, 0.4)],
        vec![WordTimestamp::new(1, "Next", 0.5, 0.8)],
        vec![WordTimestamp::new(2, "clause", 0.8, 1.1)],
        vec![WordTimestamp::new(3, "after", 1.7, 2.0)], // gap = 0.6 >= 0.45
    ];

    let mut choreo_locked = PresetChoreographer::from_presets(
        vec![l1.clone(), l2.clone()],
        PresetChoreographyMode::SinglePreset, // auto-upgrades to NaturalSentenceCadence
        true,
        true,
        master.clone(),
    );
    assert_eq!(
        choreo_locked.mode,
        PresetChoreographyMode::NaturalSentenceCadence
    );
    let schedule = choreo_locked.plan_schedule(&chunks).to_vec();
    assert_eq!(schedule, vec![0, 1, 1, 0]);

    let style_chunk_1 = choreo_locked.get_style_for_chunk(1, Some(&master));
    assert_eq!(style_chunk_1.t1_top, "#00FF00");
    // Alignment stays locked to master
    assert_eq!(style_chunk_1.vertical_alignment, VerticalAlignment::Center);
    assert_eq!(style_chunk_1.pos_offset_y, 42);

    // Unlocked alignment allows preset's vertical_alignment & offset
    let mut choreo_unlocked = PresetChoreographer::from_presets(
        vec![l1, l2],
        PresetChoreographyMode::AlternatingEveryChunk,
        false,
        true,
        master.clone(),
    );
    let alt_sched = choreo_unlocked.plan_schedule(&chunks).to_vec();
    assert_eq!(alt_sched, vec![0, 1, 0, 1]);
    let unlocked_1 = choreo_unlocked.get_style_for_chunk(1, Some(&master));
    assert_eq!(unlocked_1.vertical_alignment, VerticalAlignment::BottomEdge);
    assert_eq!(unlocked_1.pos_offset_y, 200);
}

#[test]
fn silence_detection_parsing_inversion_and_ffmpeg_integration() {
    let sample_stderr = "\
Input #0, wav, from 'test.wav':
  Duration: 00:00:05.00, bitrate: 256 kb/s
[silencedetect @ 0x1] silence_start: 1.00
[silencedetect @ 0x1] silence_end: 2.25 | silence_duration: 1.25
[silencedetect @ 0x1] silence_start: 3.50
[silencedetect @ 0x1] silence_end: 4.00 | silence_duration: 0.50
";
    let parsed_dur = parse_duration_from_ffmpeg_stderr(sample_stderr).unwrap();
    assert!((parsed_dur - 5.0).abs() < 1e-6);

    let silences = parse_silencedetect_stderr(sample_stderr);
    assert_eq!(
        silences,
        vec![
            SilenceInterval {
                start: 1.0,
                end: Some(2.25)
            },
            SilenceInterval {
                start: 3.5,
                end: Some(4.0)
            },
        ]
    );

    let segments = invert_silences_to_sound_segments(&silences, parsed_dur);
    assert_eq!(
        segments,
        vec![
            AudioSegment {
                start: 0.0,
                end: 1.0
            },
            AudioSegment {
                start: 2.25,
                end: 3.5
            },
            AudioSegment {
                start: 4.0,
                end: 5.0
            },
        ]
    );

    // End-to-end FFmpeg silencedetect verification using a generated 3.0s WAV (1s tone + 1s silence + 1s tone)
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("tone_silence_tone.wav");
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=16000:cl=mono:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-filter_complex",
            "[0:a][1:a][2:a]concat=n=3:v=0:a=1[out]",
            "-map",
            "[out]",
            "-ar",
            "16000",
        ])
        .arg(&wav_path)
        .output()
        .expect("ffmpeg must be available in PATH");
    assert!(
        status.status.success(),
        "ffmpeg synthesis failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );

    let active = get_volume_segments(&wav_path, -35, 0.4).unwrap();
    assert_eq!(active.len(), 2, "expected 2 audible segments, got {active:?}");
    assert!(active[0].start < 0.1);
    assert!((active[0].end - 1.0).abs() < 0.15);
    assert!((active[1].start - 2.0).abs() < 0.15);
    assert!((active[1].end - 3.0).abs() < 0.15);
}
