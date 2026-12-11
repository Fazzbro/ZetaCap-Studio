use image::{Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zetacap_core::{
    AppConfig, AudioAspectRatio, CaptionChunk, CaptionLine, ColorGradeStyle, OutputMode,
    RenderSettings, SfxConfig, SfxTriggerMode, TextAnimationStyle, WordTimestamp, ZoomEasing,
    ZoomKeyframe,
};
use zetacap_media::{
    alpha_composite_rgba_onto, apply_camera_transform_rgba, apply_classic_wipe_rgba,
    build_compile_plan, build_vfx_overlays, canvas_dimensions_for_aspect, compile_video_sync,
    composite_rotoscope_foreground, compose_single_frame, compute_sfx_events,
    configure_command, evaluate_zoom_keyframes, extract_audio_wav, extract_frame_at,
    generate_green_screen_frame, mix_audio_with_sfx_to_wav, parse_ffprobe_json,
    probe_video_metadata, render_pipeline, resolve_sfx_path, CameraFrameTransform,
    CompileOptions, DecodeConfig, FrameColorGrader, LayerPlacement, MediaBins, MediaError,
    NoColorGrade, PixelFormat, RenderPipelineRequest, ResampleFilter, RotoscopeMaskFrame,
    RotoscopeMaskProvider, TimedOverlay, VfxColorGrader, VideoCodecPreference, VideoFrameDecoder,
    VideoMetadata, VideoSegmentConfig,
};

fn generate_test_video_with_audio(
    out_path: &Path,
    width: u32,
    height: u32,
    fps: u32,
    duration_sec: f64,
    color: &str,
) {
    let size = format!("{width}x{height}");
    let rate = fps.to_string();
    let dur = format!("{duration_sec:.3}");
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-hide_banner",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("color=c={color}:s={size}:r={rate}:d={dur}"),
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency=440:sample_rate=44100:duration={dur}"),
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
    ])
    .arg(out_path)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    configure_command(&mut cmd);
    let out = cmd.output().expect("spawn ffmpeg for test fixture");
    assert!(
        out.status.success(),
        "ffmpeg fixture failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn generate_test_wav(out_path: &Path, freq: u32, duration_sec: f64) {
    let dur = format!("{duration_sec:.3}");
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-hide_banner",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency={freq}:sample_rate=44100:duration={dur}"),
        "-ac",
        "2",
        "-c:a",
        "pcm_s16le",
    ])
    .arg(out_path)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    configure_command(&mut cmd);
    let out = cmd.output().expect("spawn ffmpeg wav fixture");
    assert!(
        out.status.success(),
        "ffmpeg wav fixture failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn test_parse_ffprobe_json_rotation_and_streams() {
    let json = r#"{
        "streams": [
            {
                "codec_type": "video",
                "codec_name": "h264",
                "width": 1920,
                "height": 1080,
                "avg_frame_rate": "30000/1001",
                "r_frame_rate": "30/1",
                "duration": "12.500",
                "nb_frames": "375",
                "side_data_list": [
                    { "side_data_type": "Display Matrix", "rotation": -90 }
                ]
            },
            {
                "codec_type": "audio",
                "codec_name": "aac",
                "sample_rate": "48000",
                "channels": 2,
                "duration": "12.500"
            }
        ],
        "format": {
            "duration": "12.500"
        }
    }"#;

    let meta = parse_ffprobe_json(json).expect("valid ffprobe json");
    assert!(meta.has_video);
    assert!(meta.has_audio);
    assert_eq!(meta.raw_width, 1920);
    assert_eq!(meta.raw_height, 1080);
    assert_eq!(meta.width, 1080);
    assert_eq!(meta.height, 1920);
    assert_eq!(meta.rotation, -90);
    assert!((meta.fps - 29.97).abs() < 0.01);
    assert!((meta.duration - 12.5).abs() < 0.001);
    assert_eq!(meta.frame_count, 375);
    assert_eq!(meta.audio_sample_rate, Some(48000));
    assert_eq!(meta.audio_channels, Some(2));
}

#[test]
fn test_parse_ffprobe_json_audio_only() {
    let json = r#"{
        "streams": [
            {
                "codec_type": "audio",
                "codec_name": "mp3",
                "sample_rate": "44100",
                "channels": 2
            }
        ],
        "format": {
            "duration": "8.25"
        }
    }"#;
    let meta = parse_ffprobe_json(json).expect("valid audio json");
    assert!(!meta.has_video);
    assert!(meta.has_audio);
    assert_eq!(meta.width, 0);
    assert_eq!(meta.height, 0);
    assert!((meta.duration - 8.25).abs() < 0.001);
}

#[test]
fn test_green_screen_canvas_dimensions_and_color() {
    assert_eq!(
        canvas_dimensions_for_aspect(AudioAspectRatio::Portrait9x16),
        (1080, 1920)
    );
    assert_eq!(
        canvas_dimensions_for_aspect(AudioAspectRatio::Landscape16x9),
        (1920, 1080)
    );
    assert_eq!(
        canvas_dimensions_for_aspect(AudioAspectRatio::Square1x1),
        (1080, 1080)
    );

    let (w, h, frame) = generate_green_screen_frame(AudioAspectRatio::Square1x1);
    assert_eq!((w, h), (1080, 1080));
    assert_eq!(frame.len(), 1080 * 1080 * 4);
    assert_eq!(&frame[0..4], &[0, 255, 0, 255]);
    assert_eq!(&frame[frame.len() - 4..], &[0, 255, 0, 255]);
}

#[test]
fn test_zoom_keyframe_evaluation_and_crop_resample() {
    let kfs = vec![
        ZoomKeyframe {
            time: 0.0,
            end_time: None,
            scale: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            angle_deg: 0.0,
            is_zoomed: false,
            easing: ZoomEasing::QuinticSmootherstep,
        },
        ZoomKeyframe {
            time: 1.0,
            end_time: Some(1.6),
            scale: 2.0,
            center_x: 0.25,
            center_y: 0.25,
            angle_deg: 2.0,
            is_zoomed: true,
            easing: ZoomEasing::QuinticSmootherstep,
        },
        ZoomKeyframe {
            time: 3.0,
            end_time: Some(3.6),
            scale: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            angle_deg: 0.0,
            is_zoomed: false,
            easing: ZoomEasing::QuinticSmootherstep,
        },
    ];

    let before = evaluate_zoom_keyframes(&kfs, 0.5);
    assert!((before.scale - 1.0).abs() < 1e-6);

    let mid = evaluate_zoom_keyframes(&kfs, 1.3);
    assert!((mid.scale - 1.5).abs() < 1e-4);
    assert!((mid.center_x_norm - 0.375).abs() < 1e-4);
    assert!((mid.angle_deg - 1.0).abs() < 1e-4);

    let hold = evaluate_zoom_keyframes(&kfs, 2.2);
    assert!((hold.scale - 2.0).abs() < 1e-6);
    assert!((hold.center_x_norm - 0.25).abs() < 1e-6);

    let after = evaluate_zoom_keyframes(&kfs, 4.0);
    assert!((after.scale - 1.0).abs() < 1e-6);

    // Quadrant color check with Bilinear & Lanczos3
    let w = 40u32;
    let h = 40u32;
    let mut src = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            if x < 20 && y < 20 {
                src[idx..idx + 4].copy_from_slice(&[255, 0, 0, 255]); // Top-left red
            } else {
                src[idx..idx + 4].copy_from_slice(&[0, 0, 255, 255]); // Rest blue
            }
        }
    }

    for filter in [ResampleFilter::Bilinear, ResampleFilter::Lanczos3] {
        let mut dst = vec![0u8; (w * h * 4) as usize];
        apply_camera_transform_rgba(
            &src,
            w,
            h,
            &mut dst,
            w,
            h,
            CameraFrameTransform {
                scale: 2.0,
                center_x_norm: 0.25,
                center_y_norm: 0.25,
                angle_deg: 0.0,
            },
            filter,
        );
        // Center of output should be strictly red from top-left quadrant
        let center_idx = (((h / 2) * w + (w / 2)) * 4) as usize;
        assert!(dst[center_idx] > 240 && dst[center_idx + 2] < 15);
    }

    // Subpixel affine tilt transform
    let mut tilted = vec![0u8; (w * h * 4) as usize];
    apply_camera_transform_rgba(
        &src,
        w,
        h,
        &mut tilted,
        w,
        h,
        CameraFrameTransform {
            scale: 1.5,
            center_x_norm: 0.25,
            center_y_norm: 0.25,
            angle_deg: 2.0,
        },
        ResampleFilter::Bilinear,
    );
    let center_idx = (((h / 2) * w + (w / 2)) * 4) as usize;
    assert!(tilted[center_idx] > 200);
}

#[test]
fn test_sfx_event_scheduling_and_asset_resolution() {
    let chunks = vec![
        CaptionChunk {
            chunk_index: 0,
            start: 0.0,
            end: 0.6,
            words: vec![
                WordTimestamp::new(0, "Hello", 0.0, 0.2),
                WordTimestamp::new(1, "world", 0.25, 0.6),
            ],
            ..Default::default()
        },
        CaptionChunk {
            chunk_index: 1,
            start: 0.65,
            end: 1.2,
            words: vec![WordTimestamp::new(2, "fast", 0.65, 1.2)],
            ..Default::default()
        },
        CaptionChunk {
            chunk_index: 2,
            start: 1.3,
            end: 1.9,
            words: vec![WordTimestamp::new(3, "captions", 1.3, 1.9)],
            ..Default::default()
        },
    ];

    let sfx_chunk = SfxConfig {
        enabled: true,
        volume: 0.4,
        trigger_mode: SfxTriggerMode::EveryChunk,
        cooldown: 0.7,
        ..Default::default()
    };
    let ev_chunk = compute_sfx_events(&chunks, &sfx_chunk);
    // chunk 0 at 0.0; chunk 1 at 0.65 (< 0.7 cooldown -> skipped); chunk 2 at 1.3 (>= 0.7 -> fired)
    assert_eq!(ev_chunk.len(), 2);
    assert!((ev_chunk[0].time_sec - 0.0).abs() < 1e-6);
    assert!((ev_chunk[1].time_sec - 1.3).abs() < 1e-6);

    let sfx_second = SfxConfig {
        enabled: true,
        volume: 0.3,
        trigger_mode: SfxTriggerMode::EverySecondChunk,
        cooldown: 0.1,
        ..Default::default()
    };
    let ev_second = compute_sfx_events(&chunks, &sfx_second);
    // 1-based chunk_counter % 2 == 1 -> chunk_index 0 and chunk_index 2
    assert_eq!(ev_second.len(), 2);
    assert!((ev_second[0].time_sec - 0.0).abs() < 1e-6);
    assert!((ev_second[1].time_sec - 1.3).abs() < 1e-6);

    let sfx_word = SfxConfig {
        enabled: true,
        volume: 0.5,
        trigger_mode: SfxTriggerMode::EveryWord,
        cooldown: 0.3,
        ..Default::default()
    };
    let ev_word = compute_sfx_events(&chunks, &sfx_word);
    // words at 0.0 (fires), 0.25 (skip <0.3), 0.65 (fires), 1.3 (fires)
    assert_eq!(ev_word.len(), 3);

    // Built-in SFX asset resolution from workspace
    let app_cfg = AppConfig::default();
    let resolved = resolve_sfx_path(&sfx_chunk, &app_cfg);
    assert!(
        resolved.as_ref().is_some_and(|p| p.is_file()),
        "expected built-in Mixkit SFX asset to resolve: {resolved:?}"
    );
}

#[test]
fn test_alpha_composite_wipe_lut_and_rotoscope_layers() {
    // 1. Alpha composite with negative off-screen coordinates (must clip without panic)
    let mut dst = vec![10, 20, 30, 255].repeat(16 * 16);
    let src = vec![200, 100, 50, 255].repeat(8 * 8);
    alpha_composite_rgba_onto(&mut dst, 16, 16, &src, 8, 8, -4, -4);
    assert_eq!(&dst[0..4], &[200, 100, 50, 255]);
    assert_eq!(&dst[((10 * 16 + 10) * 4)..((10 * 16 + 10) * 4 + 4)], &[10, 20, 30, 255]);

    // 2. Classic wipe filter at t=0 zeroes alpha
    let mut wipe_buf = vec![255, 255, 255, 255].repeat(40 * 10);
    apply_classic_wipe_rgba(&mut wipe_buf, 40, 10, 0.0, 0.35, 10);
    assert_eq!(wipe_buf[3], 0);

    // 3. 3D .cube LUT parsing and trilinear grading via zetacap-vfx
    let cube_text = "\
TITLE \"InvertRedBlue\"
LUT_3D_SIZE 2
0.0 0.0 0.0
0.0 0.0 1.0
0.0 1.0 0.0
0.0 1.0 1.0
1.0 0.0 0.0
1.0 0.0 1.0
1.0 1.0 0.0
1.0 1.0 1.0
";
    let lut = zetacap_media::zetacap_vfx::CubeLut::from_cube_str(cube_text).expect("valid cube LUT");
    let grader = VfxColorGrader::from_lut(lut);
    let mut px = vec![255, 0, 0, 255];
    grader.grade_frame_rgba(&mut px, 1, 1);
    assert_eq!(px, vec![0, 0, 255, 255]);

    // 3b. build_vfx_overlays integration with zetacap-vfx
    let vfx_engine = zetacap_media::zetacap_vfx::VfxEngine::new(AppConfig::default());
    let mut vfx_settings = RenderSettings::default();
    vfx_settings.font_size = 48;
    vfx_settings.bottom_font_size = 48;
    let vfx_chunks = vec![CaptionChunk {
        chunk_index: 0,
        start: 0.0,
        end: 1.0,
        top_line: CaptionLine {
            text: "Hello".to_string(),
            ..Default::default()
        },
        bottom_line: Some(CaptionLine {
            text: "World".to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }];
    let vfx_overlays = build_vfx_overlays(&vfx_chunks, 320, 240, &vfx_settings, &vfx_engine)
        .expect("build_vfx_overlays");
    assert_eq!(vfx_overlays.len(), 2);
    assert!(vfx_overlays[0].frame_at(0.5).is_some());

    // 4. Rotoscope foreground compositing (behind-speaker + subject + outline-over-subject)
    let w = 10u32;
    let h = 10u32;
    let bg_src = vec![10, 10, 200, 255].repeat((w * h) as usize); // Blue video frame
    let behind_img = RgbaImage::from_pixel(4, 4, Rgba([255, 255, 0, 255])); // Yellow caption behind
    let outline_img = RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])); // Red outline over

    let overlays = vec![
        TimedOverlay::static_overlay(
            behind_img,
            2,
            2,
            0.0,
            2.0,
            LayerPlacement::BehindSpeaker,
            TextAnimationStyle::ClassicWipe,
        ),
        TimedOverlay::static_overlay(
            outline_img,
            3,
            3,
            0.0,
            2.0,
            LayerPlacement::OutlineOverSubject,
            TextAnimationStyle::ClassicWipe,
        ),
    ];

    // Speaker mask covers x in 3..7, y in 3..7
    let mut alpha = vec![0.0_f32; (w * h) as usize];
    for y in 3..7 {
        for x in 3..7 {
            alpha[(y * w + x) as usize] = 1.0;
        }
    }
    let mask = RotoscopeMaskFrame {
        width: w,
        height: h,
        alpha,
    };

    let composed = compose_single_frame(
        &bg_src,
        w,
        h,
        w,
        h,
        1.0, // settled after wipe
        CameraFrameTransform::default(),
        ResampleFilter::Bilinear,
        &NoColorGrade,
        &overlays,
        Some(&mask),
        false,
    );

    // Pixel (2, 2): outside speaker mask -> behind caption (yellow) is visible
    let p_2_2 = ((2 * w + 2) * 4) as usize;
    assert_eq!(&composed[p_2_2..p_2_2 + 3], &[255, 255, 0]);
    // Pixel (5, 5): inside speaker mask & outside outline -> original speaker (blue) occludes yellow caption
    let p_5_5 = ((5 * w + 5) * 4) as usize;
    assert_eq!(&composed[p_5_5..p_5_5 + 3], &[10, 10, 200]);
    // Pixel (3, 3): inside outline_over_subject -> red outline renders in front of speaker
    let p_3_3 = ((3 * w + 3) * 4) as usize;
    assert_eq!(&composed[p_3_3..p_3_3 + 3], &[255, 0, 0]);

    // Check threshold cleanup (< 0.06 spills are suppressed)
    let mut comp_spill = vec![255, 255, 255, 255];
    let src_black = vec![0, 0, 0, 255];
    let spill_mask = RotoscopeMaskFrame {
        width: 1,
        height: 1,
        alpha: vec![0.05],
    };
    composite_rotoscope_foreground(&mut comp_spill, &src_black, &spill_mask, 1, 1);
    assert_eq!(&comp_spill[0..3], &[255, 255, 255]);
}

#[test]
fn test_build_compile_plan_filtergraph() {
    let dir = tempfile::tempdir().unwrap();
    let v1 = dir.path().join("a.mp4");
    let v2 = dir.path().join("b.mp4");
    let trans = dir.path().join("trans.mov");
    let mus = dir.path().join("mus.mp3");
    std::fs::write(&v1, b"x").unwrap();
    std::fs::write(&v2, b"y").unwrap();
    std::fs::write(&trans, b"z").unwrap();
    std::fs::write(&mus, b"m").unwrap();

    let segs = vec![
        VideoSegmentConfig {
            path: v1,
            start: 0.0,
            end: 2.0,
        },
        VideoSegmentConfig {
            path: v2,
            start: 1.0,
            end: 3.5,
        },
    ];
    let metas = vec![
        VideoMetadata {
            width: 1080,
            height: 1920,
            duration: 5.0,
            has_video: true,
            has_audio: true,
            ..Default::default()
        },
        VideoMetadata {
            width: 1080,
            height: 1920,
            duration: 5.0,
            has_video: true,
            has_audio: false,
            ..Default::default()
        },
    ];

    let plan = build_compile_plan(
        &segs,
        &metas,
        Some(&mus),
        0.4,
        Some(&trans),
        dir.path().join("out.mp4"),
    )
    .expect("compile plan");

    assert!(plan.has_transition);
    let fg_idx = plan
        .args
        .iter()
        .position(|a| a == "-filter_complex")
        .expect("has -filter_complex");
    let fg = &plan.args[fg_idx + 1];
    assert!(fg.contains("concat=n=2:v=1:a=1[base_v][base_a]"));
    assert!(fg.contains("aevalsrc=0:"));
    assert!(fg.contains("blend=all_mode='screen'"));
    assert!(fg.contains("amix=inputs=2:duration=first"));
}

#[test]
fn test_ffmpeg_probe_decode_extract_and_burn_in_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    let input_mp4 = dir.path().join("input.mp4");
    generate_test_video_with_audio(&input_mp4, 320, 240, 25, 0.4, "blue");

    let bins = MediaBins::default();
    let meta = probe_video_metadata(&input_mp4).expect("probe video");
    assert_eq!(meta.width, 320);
    assert_eq!(meta.height, 240);
    assert!((meta.fps - 25.0).abs() < 0.5);
    assert!(meta.duration > 0.3);
    assert!(meta.has_video);
    assert!(meta.has_audio);

    // Single frame extraction
    let thumb = extract_frame_at(&input_mp4, 0.1, &bins).expect("extract frame");
    assert_eq!(thumb.dimensions(), (320, 240));
    let px = thumb.get_pixel(160, 120);
    assert!(px[2] > 200 && px[0] < 40, "expected blue pixel, got {px:?}");

    // Streaming raw decoder
    let mut decoder =
        VideoFrameDecoder::open(&input_mp4, DecodeConfig::default(), &bins).expect("open decoder");
    let mut frame_buf = Vec::new();
    let mut count = 0u64;
    while decoder.read_frame_into(&mut frame_buf).expect("read frame") {
        assert_eq!(frame_buf.len(), 320 * 240 * 4);
        count += 1;
    }
    assert!((8..=12).contains(&count), "expected ~10 frames, got {count}");

    // 16kHz mono WAV extraction
    let wav_16k = dir.path().join("whisper.wav");
    extract_audio_wav(&input_mp4, &wav_16k, 16_000, 1, &bins).expect("extract wav");
    let wav_meta = probe_video_metadata(&wav_16k).expect("probe wav");
    assert!(wav_meta.has_audio);
    assert_eq!(wav_meta.audio_sample_rate, Some(16_000));
    assert_eq!(wav_meta.audio_channels, Some(1));

    // SFX mixing test
    let sfx_wav = dir.path().join("sfx.wav");
    generate_test_wav(&sfx_wav, 880, 0.1);
    let mixed_wav = dir.path().join("mixed.wav");
    let events = vec![zetacap_media::SfxEvent {
        time_sec: 0.1,
        volume: 0.5,
    }];
    let produced = mix_audio_with_sfx_to_wav(
        Some(&input_mp4),
        meta.duration,
        Some(&sfx_wav),
        &events,
        &mixed_wav,
        &bins,
    )
    .expect("mix audio + sfx");
    assert!(produced);
    assert!(mixed_wav.is_file());

    // End-to-end Burn-In render with zoom keyframe, LUT grade, caption overlay, rotoscope mask, SFX
    struct CenterSpeakerMask;
    impl RotoscopeMaskProvider for CenterSpeakerMask {
        fn mask_for_frame(
            &mut self,
            _frame_idx: u64,
            _timestamp_sec: f64,
            _src_rgba: &[u8],
            width: u32,
            height: u32,
        ) -> zetacap_media::Result<Option<RotoscopeMaskFrame>> {
            let mut alpha = vec![0.0_f32; (width * height) as usize];
            for y in (height / 4)..(height * 3 / 4) {
                for x in (width / 4)..(width * 3 / 4) {
                    alpha[(y * width + x) as usize] = 1.0;
                }
            }
            Ok(Some(RotoscopeMaskFrame {
                width,
                height,
                alpha,
            }))
        }
    }

    let mut settings = RenderSettings::default();
    settings.input_video = Some(input_mp4.to_string_lossy().into_owned());
    settings.output_mode = OutputMode::BurnIn;
    settings.color_grade_style = ColorGradeStyle::VibrantPop;
    settings.rotoscope_enable = true;
    settings.rotoscope_start_sec = 0.0;
    settings.rotoscope_end_sec = 1.0;
    settings.sfx.enabled = true;
    settings.sfx.upload_file = Some(sfx_wav.to_string_lossy().into_owned());

    let chunks = vec![CaptionChunk {
        chunk_index: 0,
        start: 0.0,
        end: 0.4,
        top_line: CaptionLine {
            text: "TEST".to_string(),
            ..Default::default()
        },
        ..Default::default()
    }];
    let caption_img = RgbaImage::from_pixel(80, 30, Rgba([255, 255, 0, 255]));
    let overlays = vec![TimedOverlay::static_overlay(
        caption_img,
        10,
        10,
        0.0,
        0.4,
        LayerPlacement::BehindSpeaker,
        TextAnimationStyle::ClassicWipe,
    )];
    let kfs = vec![ZoomKeyframe {
        time: 0.0,
        end_time: Some(0.3),
        scale: 1.2,
        center_x: 0.5,
        center_y: 0.5,
        angle_deg: 0.0,
        is_zoomed: true,
        easing: ZoomEasing::QuinticSmootherstep,
    }];

    let progress_log: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_log_clone = Arc::clone(&progress_log);
    let progress_cb = move |pct: f32, _msg: &str| {
        progress_log_clone.lock().unwrap().push(pct);
    };

    let out_mp4 = dir.path().join("burn_out.mp4");
    let mut roto = CenterSpeakerMask;
    let res = render_pipeline(RenderPipelineRequest {
        settings: &settings,
        app_config: &AppConfig::default(),
        output_path: out_mp4.clone(),
        chunks: &chunks,
        overlays: &overlays,
        zoom_keyframes: &kfs,
        color_grader: None,
        rotoscope: Some(&mut roto),
        resample_filter: ResampleFilter::Bilinear,
        codec_preference: Some(VideoCodecPreference::AutoNvencWithFallback),
        batch_size: 4,
        bins: bins.clone(),
        cancel: Arc::new(AtomicBool::new(false)),
        progress_cb: Some(&progress_cb),
    })
    .expect("burn-in pipeline");

    assert!(out_mp4.is_file());
    assert!(res.frames_rendered >= 8);
    assert!(res.had_audio);
    assert_eq!(res.sfx_events_mixed, 1);

    let out_meta = probe_video_metadata(&out_mp4).expect("probe burn-in output");
    assert_eq!(out_meta.width, 320);
    assert_eq!(out_meta.height, 240);
    assert!(out_meta.has_audio);

    let logged = progress_log.lock().unwrap();
    assert!(!logged.is_empty());
    assert!((*logged.last().unwrap() - 1.0).abs() < 1e-4);
}

#[test]
fn test_green_screen_transparent_mov_cancel_and_compile() {
    let dir = tempfile::tempdir().unwrap();
    let audio_wav = dir.path().join("voice.wav");
    generate_test_wav(&audio_wav, 330, 0.25);

    let bins = MediaBins::default();
    let mut settings = RenderSettings::default();
    settings.input_audio = Some(audio_wav.to_string_lossy().into_owned());
    settings.audio_aspect = AudioAspectRatio::Square1x1;
    settings.output_mode = OutputMode::GreenScreenMatte;
    settings.sfx.enabled = false;

    // 1. Green screen 1:1 audio-only render (using 256+ dims? 1080x1080 is default 1:1)
    let overlay_img = RgbaImage::from_pixel(120, 60, Rgba([255, 0, 0, 255]));
    let overlays = vec![TimedOverlay::static_overlay(
        overlay_img,
        480,
        510,
        0.0,
        0.25,
        LayerPlacement::InFrontOfSpeaker,
        TextAnimationStyle::Slide,
    )];

    let green_mp4 = dir.path().join("green_1x1.mp4");
    let green_res = render_pipeline(RenderPipelineRequest {
        settings: &settings,
        app_config: &AppConfig::default(),
        output_path: green_mp4.clone(),
        chunks: &[],
        overlays: &overlays,
        zoom_keyframes: &[],
        color_grader: None,
        rotoscope: None,
        resample_filter: ResampleFilter::Bilinear,
        codec_preference: Some(VideoCodecPreference::Libx264),
        batch_size: 4,
        bins: bins.clone(),
        cancel: Arc::new(AtomicBool::new(false)),
        progress_cb: None,
    })
    .expect("green screen pipeline");

    assert_eq!((green_res.width, green_res.height), (1080, 1080));
    assert!(green_res.had_audio);
    let green_frame = extract_frame_at(&green_mp4, 0.1, &bins).expect("extract green frame");
    let corner = green_frame.get_pixel(10, 10);
    assert!(
        corner[1] > 230 && corner[0] < 25 && corner[2] < 25,
        "expected green screen corner, got {corner:?}"
    );

    // 2. Transparent MOV output (ProRes 4444 alpha)
    settings.output_mode = OutputMode::TransparentMov;
    let mov_out = dir.path().join("captions_alpha.mov");
    let mov_res = render_pipeline(RenderPipelineRequest {
        settings: &settings,
        app_config: &AppConfig::default(),
        output_path: mov_out.clone(),
        chunks: &[],
        overlays: &overlays,
        zoom_keyframes: &[],
        color_grader: None,
        rotoscope: None,
        resample_filter: ResampleFilter::Bilinear,
        codec_preference: Some(VideoCodecPreference::ProRes4444Alpha),
        batch_size: 4,
        bins: bins.clone(),
        cancel: Arc::new(AtomicBool::new(false)),
        progress_cb: None,
    })
    .expect("transparent mov pipeline");
    assert_eq!(mov_res.codec_used, "prores_ks");
    let mov_meta = probe_video_metadata(&mov_out).expect("probe transparent mov");
    assert_eq!(mov_meta.video_codec.as_deref(), Some("prores"));

    // 3. Cancellation via AtomicBool
    let cancel_token = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel_token);
    let cancel_cb = move |pct: f32, _msg: &str| {
        if pct >= 0.25 {
            cancel_trigger.store(true, Ordering::Relaxed);
        }
    };
    let cancelled_out = dir.path().join("cancelled.mp4");
    settings.output_mode = OutputMode::GreenScreenMatte;
    let cancel_err = render_pipeline(RenderPipelineRequest {
        settings: &settings,
        app_config: &AppConfig::default(),
        output_path: cancelled_out.clone(),
        chunks: &[],
        overlays: &overlays,
        zoom_keyframes: &[],
        color_grader: None,
        rotoscope: None,
        resample_filter: ResampleFilter::Bilinear,
        codec_preference: Some(VideoCodecPreference::Libx264),
        batch_size: 2,
        bins: bins.clone(),
        cancel: cancel_token,
        progress_cb: Some(&cancel_cb),
    })
    .expect_err("render must abort on cancel");
    assert!(matches!(cancel_err, MediaError::Cancelled));
    assert!(!cancelled_out.exists());

    // 4. compile_video_sync segment concatenation
    let seg_a = dir.path().join("seg_a.mp4");
    let seg_b = dir.path().join("seg_b.mp4");
    generate_test_video_with_audio(&seg_a, 320, 240, 25, 0.4, "red");
    generate_test_video_with_audio(&seg_b, 320, 240, 25, 0.4, "green");

    let compiled_out = dir.path().join("compiled.mp4");
    let mut compile_opts = CompileOptions::new(vec![
        VideoSegmentConfig {
            path: seg_a,
            start: 0.0,
            end: 0.3,
        },
        VideoSegmentConfig {
            path: seg_b,
            start: 0.1,
            end: 0.4,
        },
    ]);
    compile_opts.output_path = Some(compiled_out.clone());
    // Disable transition video for deterministic pure concat check
    let mut cfg = AppConfig::default();
    cfg.transition_video_path = PathBuf::from("nonexistent_transition.mov");

    let out_compiled =
        compile_video_sync(&compile_opts, &cfg, None, &bins).expect("compile_video_sync");
    let comp_meta = probe_video_metadata(&out_compiled).expect("probe compiled");
    assert_eq!(comp_meta.width, 320);
    assert_eq!(comp_meta.height, 240);
    assert!(comp_meta.has_audio);
    assert!(
        comp_meta.duration >= 0.45 && comp_meta.duration <= 0.75,
        "expected ~0.6s duration, got {}",
        comp_meta.duration
    );

    // 5. RGB24 raw decode + 256x256 AutoNvencWithFallback pipe encode check
    let mut rgb_dec = VideoFrameDecoder::open(
        &out_compiled,
        DecodeConfig {
            pix_fmt: PixelFormat::Rgb24,
            target_size: Some((256, 256)),
            ..Default::default()
        },
        &bins,
    )
    .expect("rgb24 decoder");
    let first_rgb = rgb_dec.read_frame().expect("read rgb24").expect("frame 0");
    assert_eq!(first_rgb.len(), 256 * 256 * 3);

    let nvenc_or_x264_out = dir.path().join("auto_256.mp4");
    let mut enc_cfg = zetacap_media::EncodeConfig::new(256, 256, 25.0, &nvenc_or_x264_out);
    enc_cfg.pix_fmt = PixelFormat::Rgb24;
    enc_cfg.codec = VideoCodecPreference::AutoNvencWithFallback;
    let mut enc = zetacap_media::VideoPipeEncoder::start(&enc_cfg, &bins).expect("start rgb24 enc");
    for _ in 0..3 {
        enc.write_frame(&first_rgb).expect("write rgb24 frame");
    }
    let finished_path = enc.finish().expect("finish rgb24 enc");
    assert!(zetacap_media::output_file_ready(&finished_path));
}
