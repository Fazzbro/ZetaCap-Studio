use image::{Rgb, RgbImage};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zetacap_ai::{
    build_dynamic_tracking_schedule, choreograph_auto_zoom_with_params, decode_yunet_outputs,
    detect_face_centers_for_intervals, detect_face_centers_on_frames, evaluate_zoom_curve,
    evaluate_zoom_triggers, gaussian_smooth_1d, nms_detections,
    parse_whisper_json_words, preprocess_yunet_bgr_nchw, transition_params_for_style,
    DetectorBackendKind, FaceBoundingBox, FaceDetection, FaceDetector, FaceDetectorConfig,
    FaceInterval, FrameFaceSample, PureRustFaceDetector, TranscriptCache, TranscriptCacheEntry,
    YuNetDetector, YuNetRawOutputs, ZoomTriggerMode, YUNET_INPUT_SIZE, YUNET_STRIDES,
};
use zetacap_core::{TrackingMode, WordTimestamp, ZoomEasing};

fn make_intervals(specs: &[(f64, f64, &str)]) -> Vec<FaceInterval> {
    specs
        .iter()
        .enumerate()
        .map(|(i, (s, e, txt))| FaceInterval::new(i, *s, *e, *txt, 1080, 1920))
        .collect()
}

#[test]
fn smoothing_curves_boundary_and_midpoint_values() {
    // Quintic Smootherstep (0.60s)
    let (dur_q, ease_q) = transition_params_for_style("🌊 Lush S-Curve Cinematic Glide");
    assert!((dur_q - 0.60).abs() < 1e-6);
    assert_eq!(ease_q, ZoomEasing::QuinticSmootherstep);
    assert!((evaluate_zoom_curve(ease_q, 0.0) - 0.0).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_q, 0.5) - 0.5).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_q, 1.0) - 1.0).abs() < 1e-9);
    // Check quintic formula at x=0.25: 0.25^3 * (0.25 * (1.5 - 15) + 10) = 0.015625 * 6.625 = 0.103515625
    assert!((evaluate_zoom_curve(ease_q, 0.25) - 0.103_515_625).abs() < 1e-9);

    // Cosine Ease (0.35s)
    let (dur_c, ease_c) = transition_params_for_style("Standard Cinematic (0.35s)");
    assert!((dur_c - 0.35).abs() < 1e-6);
    assert_eq!(ease_c, ZoomEasing::CosineEaseInOut);
    assert!((evaluate_zoom_curve(ease_c, 0.0) - 0.0).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_c, 0.5) - 0.5).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_c, 1.0) - 1.0).abs() < 1e-9);

    // Cubic Ease-Out (0.20s)
    let (dur_f, ease_f) = transition_params_for_style("Fast Snappy (0.20s)");
    assert!((dur_f - 0.20).abs() < 1e-6);
    assert_eq!(ease_f, ZoomEasing::CubicEaseOut);
    assert!((evaluate_zoom_curve(ease_f, 0.0) - 0.0).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_f, 0.5) - 0.875).abs() < 1e-9);
    assert!((evaluate_zoom_curve(ease_f, 1.0) - 1.0).abs() < 1e-9);

    // Instant Cut (0.00s)
    let (dur_i, ease_i) = transition_params_for_style("Instant Cut (TikTok Style)");
    assert!((dur_i - 0.0).abs() < 1e-6);
    assert_eq!(ease_i, ZoomEasing::Instant);
    assert!((evaluate_zoom_curve(ease_i, 0.0) - 1.0).abs() < 1e-9);
}

#[test]
fn intelligent_cadence_stay_wide_6s_then_hold_zoom_4s() {
    let mut intervals = make_intervals(&[
        (0.0, 2.0, "intro one"),
        (2.0, 4.0, "intro two"),
        (4.0, 5.9, "still wide"),
        (6.0, 7.5, "punch in"),
        (7.5, 9.5, "still zoomed"),
        (10.0, 12.0, "pull back wide"),
        (14.0, 15.9, "wide cooldown"),
        (16.0, 18.0, "second zoom"),
    ]);

    evaluate_zoom_triggers(&mut intervals, ZoomTriggerMode::IntelligentCadence, 6.0, 4.0);
    let flags: Vec<bool> = intervals.iter().map(|i| i.is_zoomed).collect();
    assert_eq!(
        flags,
        vec![false, false, false, true, true, false, false, true]
    );
}

#[test]
fn keyword_emphasis_and_periodic_triggers() {
    let mut intervals = make_intervals(&[
        (0.0, 1.0, "normal speech"),
        (1.0, 2.0, "big secret!"),
        (2.0, 3.0, "about money here"),
        (3.0, 6.0, "a very long pause chunk"),
        (6.0, 7.0, "why?"),
    ]);

    evaluate_zoom_triggers(&mut intervals, ZoomTriggerMode::KeywordEmphasis, 6.0, 4.0);
    assert_eq!(
        intervals.iter().map(|i| i.is_zoomed).collect::<Vec<_>>(),
        vec![false, true, true, false, true]
    );

    evaluate_zoom_triggers(
        &mut intervals,
        ZoomTriggerMode::EveryNthBlock { step: 2, offset: 1 },
        6.0,
        4.0,
    );
    assert_eq!(
        intervals.iter().map(|i| i.is_zoomed).collect::<Vec<_>>(),
        vec![false, true, false, true, false]
    );

    evaluate_zoom_triggers(
        &mut intervals,
        ZoomTriggerMode::LongChunksOnly {
            min_duration_sec: 2.0,
        },
        6.0,
        4.0,
    );
    assert_eq!(
        intervals.iter().map(|i| i.is_zoomed).collect::<Vec<_>>(),
        vec![false, false, false, true, false]
    );
}

#[test]
fn anchor_locking_averages_contiguous_zoom_and_eliminates_jitter() {
    let mut intervals = make_intervals(&[
        (0.0, 3.0, "wide 1"),
        (3.0, 6.0, "wide 2"),
        (6.0, 7.5, "zoom 1"),
        (7.5, 9.0, "zoom 2"),
        (9.0, 10.0, "zoom 3"),
        (10.0, 12.0, "wide 3"),
    ]);
    // Simulate slight frame-to-frame face jitter inside the zoomed span
    intervals[0].face_cx = 300.0;
    intervals[0].face_cy = 400.0;
    intervals[2].face_cx = 400.0;
    intervals[2].face_cy = 500.0;
    intervals[3].face_cx = 430.0;
    intervals[3].face_cy = 530.0;
    intervals[4].face_cx = 460.0;
    intervals[4].face_cy = 560.0;

    let schedule = choreograph_auto_zoom_with_params(
        &mut intervals,
        1.25,
        ZoomTriggerMode::IntelligentCadence,
        "Lush S-Curve",
        6.0,
        4.0,
        1080,
        1920,
    );

    // Wide intervals lock to exact canvas center (540, 960)
    assert!((intervals[0].locked_face_cx - 540.0).abs() < 1e-6);
    assert!((intervals[0].locked_face_cy - 960.0).abs() < 1e-6);
    assert!((intervals[5].locked_face_cx - 540.0).abs() < 1e-6);

    // Zoomed run (indices 2..5) locks to mean (430.0, 530.0) across all three intervals
    for i in 2..=4 {
        assert!((intervals[i].locked_face_cx - 430.0).abs() < 1e-6);
        assert!((intervals[i].locked_face_cy - 530.0).abs() < 1e-6);
    }

    // Should generate Zoom-In at t=6.0s and Zoom-Out at t=10.0s with 0.60s duration
    assert_eq!(schedule.transitions.len(), 2);
    assert!((schedule.transitions[0].t_start - 6.0).abs() < 1e-6);
    assert!((schedule.transitions[0].t_end - 6.6).abs() < 1e-6);
    assert!((schedule.transitions[1].t_start - 10.0).abs() < 1e-6);

    // At t=6.30s (midpoint of zoom-in), quintic smootherstep evaluates to 0.5
    let mid_pose = schedule.evaluate_at(6.30);
    assert!((mid_pose.scale - 1.125).abs() < 1e-6);
    assert!((mid_pose.center_x_px - 485.0).abs() < 1e-6);

    // During hold (t=8.0s), pose stays locked at (430, 530), scale 1.25, crop rect stays in bounds
    let hold_pose = schedule.evaluate_at(8.0);
    assert!((hold_pose.scale - 1.25).abs() < 1e-6);
    assert!((hold_pose.center_x_px - 430.0).abs() < 1e-6);
    let crop = schedule.crop_rect_at(8.0, 1080, 1920).unwrap();
    assert!(crop.x + crop.width <= 1080);
    assert!(crop.y + crop.height <= 1920);
    // Keyframes match zetacap-media transition event contract: initial wide + zoom-in [6.0,6.6] + zoom-out [10.0,10.6]
    assert_eq!(schedule.keyframes.len(), 3);
    assert!((schedule.keyframes[0].scale - 1.0).abs() < 1e-6);
    assert!(schedule.keyframes[0].end_time.is_none());
    assert!((schedule.keyframes[1].time - 6.0).abs() < 1e-6);
    assert!((schedule.keyframes[1].end_time.unwrap() - 6.6).abs() < 1e-6);
    assert!((schedule.keyframes[1].scale - 1.25).abs() < 1e-6);
    assert!((schedule.keyframes[2].time - 10.0).abs() < 1e-6);
    assert!((schedule.keyframes[2].end_time.unwrap() - 10.6).abs() < 1e-6);
    assert!((schedule.keyframes[2].scale - 1.0).abs() < 1e-6);
}

#[test]
fn yunet_tensor_preprocessing_letterboxes_bgr_nchw() {
    let mut rgb = RgbImage::new(720, 1280);
    // Paint a 4x4 top-left block so 2x Triangle downsampling preserves exact RGB values
    for y in 0..4 {
        for x in 0..4 {
            rgb.put_pixel(x, y, Rgb([210, 120, 45]));
        }
    }
    // Bottom-right pixel inside portrait frame
    rgb.put_pixel(719, 1279, Rgb([10, 20, 30]));

    let prep = preprocess_yunet_bgr_nchw(&rgb);
    assert!((prep.scale - 0.5).abs() < 1e-6);
    assert_eq!(prep.resized_w, 360);
    assert_eq!(prep.resized_h, 640);
    assert_eq!(
        prep.nchw_bgr.len(),
        3 * (YUNET_INPUT_SIZE as usize) * (YUNET_INPUT_SIZE as usize)
    );

    let plane = (YUNET_INPUT_SIZE as usize) * (YUNET_INPUT_SIZE as usize);
    // Pixel (0, 0) in BGR order
    assert!((prep.nchw_bgr[0] - 45.0).abs() <= 1.0);
    assert!((prep.nchw_bgr[plane] - 120.0).abs() <= 1.0);
    assert!((prep.nchw_bgr[2 * plane] - 210.0).abs() <= 1.0);

    // Zero-padded right margin at x=500, y=100 must be 0.0 across all planes
    let pad_idx = 100 * (YUNET_INPUT_SIZE as usize) + 500;
    assert_eq!(prep.nchw_bgr[pad_idx], 0.0);
    assert_eq!(prep.nchw_bgr[plane + pad_idx], 0.0);
    assert_eq!(prep.nchw_bgr[2 * plane + pad_idx], 0.0);
}

#[test]
fn yunet_postprocessing_decodes_boxes_landmarks_and_nms() {
    // Allocate synthetic YuNet head outputs for strides [8, 16, 32]
    let counts: [usize; 3] = YUNET_STRIDES.map(|s| ((YUNET_INPUT_SIZE as usize) / s).pow(2));
    let mut cls = counts.map(|c| vec![0.0_f32; c]);
    let mut obj = counts.map(|c| vec![0.0_f32; c]);
    let mut bbox = counts.map(|c| vec![0.0_f32; c * 4]);
    let mut kps = counts.map(|c| vec![0.0_f32; c * 10]);

    // Inject two overlapping faces at stride=32 (grid 20x20) around cell (row=5, col=5)
    // and one separate face at cell (row=14, col=10).
    let idx_a = 5 * 20 + 5;
    cls[2][idx_a] = 0.90;
    obj[2][idx_a] = 0.90; // score = 0.90
    bbox[2][idx_a * 4] = 0.0; // dx
    bbox[2][idx_a * 4 + 1] = 0.0; // dy
    bbox[2][idx_a * 4 + 2] = (3.0_f32).ln(); // w = 3 * 32 = 96 in 640-space -> 192 at scale=0.5
    bbox[2][idx_a * 4 + 3] = (4.0_f32).ln(); // h = 4 * 32 = 128 in 640-space -> 256 at scale=0.5
    // Landmarks: right_eye at (-0.5, -0.5), left_eye at (+0.5, -0.5)
    kps[2][idx_a * 10] = -0.5;
    kps[2][idx_a * 10 + 1] = -0.5;
    kps[2][idx_a * 10 + 2] = 0.5;
    kps[2][idx_a * 10 + 3] = -0.5;

    // Duplicate overlapping candidate at adjacent cell (row=5, col=6) with lower score 0.70
    let idx_b = 5 * 20 + 6;
    cls[2][idx_b] = 0.70;
    obj[2][idx_b] = 0.70;
    bbox[2][idx_b * 4] = -0.9;
    bbox[2][idx_b * 4 + 1] = 0.0;
    bbox[2][idx_b * 4 + 2] = (3.0_f32).ln();
    bbox[2][idx_b * 4 + 3] = (4.0_f32).ln();

    // Distinct second face far away at (row=14, col=10)
    let idx_c = 14 * 20 + 10;
    cls[2][idx_c] = 0.80;
    obj[2][idx_c] = 0.80;
    bbox[2][idx_c * 4] = 0.0;
    bbox[2][idx_c * 4 + 1] = 0.0;
    bbox[2][idx_c * 4 + 2] = (2.0_f32).ln();
    bbox[2][idx_c * 4 + 3] = (2.5_f32).ln();

    let raw = YuNetRawOutputs {
        cls: [&cls[0], &cls[1], &cls[2]],
        obj: [&obj[0], &obj[1], &obj[2]],
        bbox: [&bbox[0], &bbox[1], &bbox[2]],
        kps: [&kps[0], &kps[1], &kps[2]],
    };

    let dets = decode_yunet_outputs(&raw, 0.5, 720, 1280, 0.60, 0.30, 5000);
    // idx_b should be suppressed by NMS against idx_a, leaving 2 detections
    assert_eq!(dets.len(), 2);
    assert!((dets[0].score - 0.90).abs() < 1e-4);
    // Center of idx_a = (5 * 32) / 0.5 = 320, w=192, h=256 => x = 320 - 96 = 224, y = 320 - 128 = 192
    assert!((dets[0].bbox.x - 224.0).abs() < 1e-2);
    assert!((dets[0].bbox.y - 192.0).abs() < 1e-2);
    assert!((dets[0].bbox.width - 192.0).abs() < 1e-2);
    assert!((dets[0].bbox.height - 256.0).abs() < 1e-2);
    assert!(dets[0].head_tilt_degrees().abs() < 1e-3);

    // Also test direct NMS helper
    let mut manual = vec![
        FaceDetection {
            bbox: FaceBoundingBox {
                x: 10.0,
                y: 10.0,
                width: 100.0,
                height: 100.0,
            },
            score: 0.9,
            landmarks: None,
        },
        FaceDetection {
            bbox: FaceBoundingBox {
                x: 15.0,
                y: 15.0,
                width: 100.0,
                height: 100.0,
            },
            score: 0.8,
            landmarks: None,
        },
    ];
    let kept = nms_detections(&mut manual, 0.3, 10);
    assert_eq!(kept.len(), 1);
}

#[test]
fn pure_rust_fallback_detector_and_carry_forward() {
    // Draw a synthetic skin-colored face region on dark background
    let mut img_with_face = RgbImage::from_pixel(320, 320, Rgb([15, 20, 30]));
    for y in 70..190 {
        for x in 110..210 {
            img_with_face.put_pixel(x, y, Rgb([218, 165, 130]));
        }
    }
    let blank_img = RgbImage::from_pixel(320, 320, Rgb([15, 20, 30]));

    let detector = FaceDetector::from_config(&FaceDetectorConfig {
        model_choice: "PureRustFallback".to_string(),
        yunet_model_path: None,
        ..Default::default()
    });
    assert_eq!(detector.active_backend(), DetectorBackendKind::PureRustFallback);

    let fb = PureRustFaceDetector::default();
    let dets = fb.detect(&img_with_face);
    assert!(!dets.is_empty(), "expected synthetic skin face to be detected");
    let (cx, cy) = dets[0].center();
    assert!((cx - 160.0).abs() < 45.0, "cx={cx}");
    assert!((cy - 130.0).abs() < 45.0, "cy={cy}");

    // Verify blank frame produces no face and carries forward previous center
    assert!(fb.detect(&blank_img).is_empty());
    let mut intervals = make_intervals(&[(0.0, 1.0, "has face"), (1.0, 2.0, "no face")]);
    detect_face_centers_on_frames(
        &detector,
        &[(0.5, img_with_face), (1.5, blank_img)],
        &mut intervals,
        1080,
        1920,
    );
    assert!(intervals[0].has_face);
    assert!(!intervals[1].has_face);
    assert!((intervals[1].face_cx - intervals[0].face_cx).abs() < 1e-6);
    assert!((intervals[1].face_cy - intervals[0].face_cy).abs() < 1e-6);
}

#[test]
fn dynamic_tracking_smoothing_and_clamping() {
    let smoothed = gaussian_smooth_1d(&[100.0, 200.0, 100.0, 100.0, 100.0], 1.5);
    assert_eq!(smoothed.len(), 5);
    assert!(smoothed[1] < 200.0 && smoothed[1] > 100.0);

    let samples = vec![
        FrameFaceSample {
            frame_index: 10,
            cx_px: 360.0,
            cy_px: 480.0,
            angle_deg: 2.0,
        },
        FrameFaceSample {
            frame_index: 30,
            cx_px: 420.0,
            cy_px: 460.0,
            angle_deg: -1.0,
        },
    ];
    let sched = build_dynamic_tracking_schedule(
        &samples,
        90,
        30.0,
        720,
        1280,
        TrackingMode::CinematicFluidGimbal,
        15,
        0.0,
        0.0,
    );
    assert_eq!(sched.points.len(), 90);
    assert!((sched.evaluate_at(0.0).zoom - 1.0).abs() < 1e-6);
    let active = sched.evaluate_at(1.0);
    assert!((active.zoom - 1.34).abs() < 1e-4);
    assert!(active.angle_deg >= -2.5 && active.angle_deg <= 2.5);
    let kfs = sched.to_zoom_keyframes();
    assert_eq!(kfs.len(), 90);
    assert!((kfs[30].scale - 1.34).abs() < 1e-4);
    assert!((kfs[30].angle_deg - active.angle_deg).abs() < 1e-6);

    // Verify all 4 tracking modes produce genuinely distinct zoom/tilt/void-fill behavior
    let off_center = vec![
        FrameFaceSample {
            frame_index: 5,
            cx_px: 190.0,
            cy_px: 420.0,
            angle_deg: 5.0,
        },
        FrameFaceSample {
            frame_index: 40,
            cx_px: 280.0,
            cy_px: 450.0,
            angle_deg: -4.0,
        },
    ];
    let gimbal = build_dynamic_tracking_schedule(
        &off_center,
        90,
        30.0,
        720,
        1280,
        TrackingMode::CinematicFluidGimbal,
        15,
        0.0,
        0.0,
    )
    .evaluate_at(1.0);
    let punch = build_dynamic_tracking_schedule(
        &off_center,
        90,
        30.0,
        720,
        1280,
        TrackingMode::DynamicPunchReframe,
        15,
        0.0,
        0.0,
    )
    .evaluate_at(1.0);
    let void_fill = build_dynamic_tracking_schedule(
        &off_center,
        90,
        30.0,
        720,
        1280,
        TrackingMode::AutoZoomFillVoids,
        15,
        0.0,
        0.0,
    )
    .evaluate_at(1.0);
    let edge_clamp = build_dynamic_tracking_schedule(
        &off_center,
        90,
        30.0,
        720,
        1280,
        TrackingMode::EdgeClamping,
        15,
        0.0,
        0.0,
    )
    .evaluate_at(1.0);

    assert!(punch.zoom > gimbal.zoom);
    assert!(void_fill.zoom > edge_clamp.zoom);
    assert!(edge_clamp.angle_deg.abs() < 1e-6, "EdgeClamping keeps level horizon");
    assert!(void_fill.angle_deg.abs() > 0.1, "Planar Fill Voids compensates head tilt");
}

#[test]
fn whisper_json_parsing_and_transcript_cache_roundtrip() {
    // 1. whisper_timestamped JSON
    let wt_json = r#"{
        "segments": [
            {
                "words": [
                    {"text": "Hello", "start": 0.10, "end": 0.45, "confidence": 0.98},
                    {"text": "Zetta", "start": 0.46, "end": 0.80},
                    {"text": "Cap!", "start": 0.81, "end": 1.15}
                ]
            }
        ]
    }"#;
    let words = parse_whisper_json_words(wt_json).unwrap();
    assert_eq!(words.len(), 3);
    assert_eq!(words[0].text, "Hello");
    assert_eq!(words[1].index, 1);

    // 2. whisper.cpp -oj token JSON
    let wcpp_json = r#"{
        "transcription": [
            {
                "tokens": [
                    {"text": " Hello", "offsets": {"from": 100, "to": 400}, "p": 0.95},
                    {"text": " world", "offsets": {"from": 420, "to": 700}, "p": 0.92},
                    {"text": "!", "offsets": {"from": 700, "to": 750}, "p": 0.99},
                    {"text": "[_BEG_]", "offsets": {"from": 0, "to": 0}}
                ]
            }
        ]
    }"#;
    let cpp_words = parse_whisper_json_words(wcpp_json).unwrap();
    assert_eq!(cpp_words.len(), 2);
    assert_eq!(cpp_words[0].text, "Hello");
    assert!((cpp_words[0].start - 0.10).abs() < 1e-6);
    assert_eq!(cpp_words[1].text, "world!");

    // 3. TranscriptCache save / load / rectify matching mcp_server.py schema
    let tmp = tempfile::tempdir().unwrap();
    let fake_video = tmp.path().join("my test clip.mp4");
    std::fs::write(&fake_video, b"dummy-video-bytes").unwrap();

    let cache = TranscriptCache::new(tmp.path().join("cache"));
    let entry = TranscriptCacheEntry {
        video_path: fake_video.to_string_lossy().to_string(),
        video_duration: 12.5,
        transcription_model: "tiny".to_string(),
        words: words.clone(),
        updated_at: 1000.0,
        history: Vec::new(),
    };
    let saved_path = cache.save(&fake_video, &entry).unwrap();
    assert!(saved_path.is_file());
    assert!(saved_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("my_test_clip_"));

    let loaded = cache.load(&fake_video).unwrap().expect("cache hit");
    assert_eq!(loaded.words.len(), 3);

    let mut phrase_map = HashMap::new();
    phrase_map.insert("zetta cap".to_string(), "ZetaCap".to_string());
    let (rectified, res) = cache
        .rectify(&fake_video, Some(&phrase_map), None)
        .unwrap();
    assert_eq!(res.total_matched, 1);
    assert_eq!(rectified.words.len(), 2);
    assert_eq!(rectified.words[1].text, "ZetaCap!");
    assert_eq!(rectified.history.len(), 1);
}

#[test]
fn real_yunet_model_and_sample_video_integration_if_present() {
    let model_path = PathBuf::from(r"D:\ai_models\opencv\face_detection_yunet_2023mar.onnx");
    if !model_path.is_file() {
        return;
    }

    let detector = YuNetDetector::load(&model_path, 0.60, 0.30, 5000)
        .expect("YuNet ONNX model should load cleanly with tract-onnx");

    let sample_video = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .unwrap()
        .join("video_3s.mp4");

    if !sample_video.is_file() {
        return;
    }

    let mut intervals = make_intervals(&[(0.0, 1.5, "first"), (1.5, 3.0, "second")]);
    let cfg = FaceDetectorConfig {
        model_choice: "YuNet Deep Neural Network".to_string(),
        yunet_model_path: Some(model_path),
        ..Default::default()
    };
    detect_face_centers_for_intervals(&sample_video, &mut intervals, &cfg, 720, 1280)
        .expect("real video face sampling should succeed");

    // Verify YuNet detected the speaker face around ~(350, 420) in 720x1280 video_3s.mp4
    assert!(intervals[0].has_face, "expected YuNet to detect face in video_3s.mp4");
    assert!(intervals[0].face_cx > 200.0 && intervals[0].face_cx < 500.0);
    assert!(intervals[0].face_cy > 200.0 && intervals[0].face_cy < 650.0);

    // Also verify batch streaming path (>8 intervals) on the same sample video
    let mut batch_intervals: Vec<FaceInterval> = (0..10)
        .map(|i| FaceInterval::new(i, i as f64 * 0.25, (i + 1) as f64 * 0.25, "word", 720, 1280))
        .collect();
    detect_face_centers_for_intervals(&sample_video, &mut batch_intervals, &cfg, 720, 1280)
        .expect("batch streaming face detection should succeed");
    assert!(batch_intervals[0].has_face);

    // Also verify WAV extraction produces a valid 16kHz mono RIFF WAV
    let wav_tmp = tempfile::tempdir().unwrap();
    let wav_path = wav_tmp.path().join("audio_16k.wav");
    zetacap_ai::extract_audio_wav_16k(&sample_video, &wav_path, "ffmpeg")
        .expect("ffmpeg 16kHz WAV extraction should succeed");
    let wav_bytes = std::fs::read(&wav_path).unwrap();
    assert!(wav_bytes.len() > 44);
    assert_eq!(&wav_bytes[0..4], b"RIFF");
    assert_eq!(&wav_bytes[8..12], b"WAVE");

    let _ = detector;
}

#[test]
fn trigger_mode_parsing_and_missing_media_errors() {
    assert_eq!(
        ZoomTriggerMode::parse("Intelligent Cadence (Stay Wide 6s -> Zoom 4s)"),
        ZoomTriggerMode::IntelligentCadence
    );
    assert_eq!(
        ZoomTriggerMode::parse("Keyword / Emphasis"),
        ZoomTriggerMode::KeywordEmphasis
    );
    assert_eq!(
        ZoomTriggerMode::parse("Every 2nd Caption Block"),
        ZoomTriggerMode::EveryNthBlock { step: 2, offset: 1 }
    );
    assert_eq!(
        ZoomTriggerMode::parse("Every 3rd Caption Block"),
        ZoomTriggerMode::EveryNthBlock { step: 3, offset: 1 }
    );
    assert_eq!(
        ZoomTriggerMode::parse("Every Caption Block"),
        ZoomTriggerMode::EveryNthBlock { step: 1, offset: 0 }
    );
    assert_eq!(
        ZoomTriggerMode::parse("Only on Long Chunks"),
        ZoomTriggerMode::LongChunksOnly {
            min_duration_sec: 2.0
        }
    );

    let err = zetacap_ai::transcribe_media(
        Path::new("nonexistent_video_12345.mp4"),
        &zetacap_ai::WhisperConfig::default(),
        None,
    )
    .unwrap_err();
    assert!(matches!(err, zetacap_ai::AiError::MediaNotFound(_)));
}

#[test]
fn transcript_cache_matches_python_hash_fallback_by_video_path() {
    let tmp = tempfile::tempdir().unwrap();
    let video_path = tmp.path().join("sample clip.mp4");
    std::fs::write(&video_path, b"video").unwrap();

    let cache_dir = tmp.path().join("Transcripts");
    std::fs::create_dir_all(&cache_dir).unwrap();

    // Simulate a Python-written cache file with Python's float mtime md5 hash
    let py_cache_file = cache_dir.join("sample_clip_deadbeef12_transcript.json");
    let entry = TranscriptCacheEntry {
        video_path: video_path.to_string_lossy().to_string(),
        video_duration: 5.0,
        transcription_model: "tiny".to_string(),
        words: vec![WordTimestamp::new(0, "Hi", 0.1, 0.4)],
        updated_at: 42.0,
        history: Vec::new(),
    };
    std::fs::write(&py_cache_file, serde_json::to_string_pretty(&entry).unwrap()).unwrap();

    let cache = TranscriptCache::new(&cache_dir);
    let loaded = cache
        .load(&video_path)
        .unwrap()
        .expect("should match Python-hashed transcript cache by video_path");
    assert_eq!(loaded.words.len(), 1);
    assert_eq!(loaded.words[0].text, "Hi");
}

#[test]
fn existing_python_transcript_cache_loads_if_present() {
    let docs_cache = TranscriptCache::default();
    let sample_cache = docs_cache
        .cache_dir
        .join("8_ad523710f1_transcript.json");
    if !sample_cache.is_file() {
        return;
    }
    let raw = std::fs::read_to_string(&sample_cache).unwrap();
    let mut entry: TranscriptCacheEntry = serde_json::from_str(&raw).unwrap();
    entry.reindex_words();
    assert!(!entry.words.is_empty());
    assert_eq!(entry.words[0].index, 0);
    // Also verify `parse_whisper_json_words` accepts ZetaCap cache JSON directly
    let parsed: Vec<WordTimestamp> = parse_whisper_json_words(&raw).unwrap();
    assert_eq!(parsed.len(), entry.words.len());
}

#[test]
#[ignore = "requires GEMINI_TEST_API_KEY and GEMINI_TEST_MEDIA env vars"]
fn live_gemini_transcribe_1_e2e_from_env() {
    let api_key = std::env::var("GEMINI_TEST_API_KEY")
        .expect("GEMINI_TEST_API_KEY must be set");
    let media_path = std::env::var("GEMINI_TEST_MEDIA")
        .expect("GEMINI_TEST_MEDIA must be set");

    let out = zetacap_ai::transcribe_with_gemini(
        Path::new(&media_path),
        &api_key,
        &[],
        None,
    )
    .expect("live transcribe_with_gemini should succeed");

    assert!(!out.words.is_empty(), "expected transcribed words");
    for w in &out.words {
        assert!(!w.text.is_empty());
        assert!(w.end > w.start, "invalid timing on {:?}", w);
    }
    println!(
        "Live Gemini Transcribe 1 OK: {} words, duration={:.2}s, sample={:?}",
        out.words.len(),
        out.duration_sec,
        &out.words[..out.words.len().min(6)]
    );
}
