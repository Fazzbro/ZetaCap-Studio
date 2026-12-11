use crate::auto_zoom::{FaceInterval, FrameFaceSample};
use crate::error::{AiError, Result};
use image::{imageops::FilterType, RgbImage};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use tract_onnx::prelude::*;
use zetacap_core::AppConfig;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn configure_command(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Fixed spatial input dimension for OpenCV's `face_detection_yunet_2023mar.onnx`.
pub const YUNET_INPUT_SIZE: u32 = 640;
/// Feature pyramid strides emitted by `face_detection_yunet_2023mar.onnx`.
pub const YUNET_STRIDES: [usize; 3] = [8, 16, 32];

/// Axis-aligned bounding box in source frame pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceBoundingBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl FaceBoundingBox {
    pub fn area(&self) -> f32 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Computes Intersection-over-Union with `other` in `[0.0, 1.0]`.
    pub fn iou(&self, other: &Self) -> f32 {
        let ax1 = self.x;
        let ay1 = self.y;
        let ax2 = self.x + self.width.max(0.0);
        let ay2 = self.y + self.height.max(0.0);

        let bx1 = other.x;
        let by1 = other.y;
        let bx2 = other.x + other.width.max(0.0);
        let by2 = other.y + other.height.max(0.0);

        let ix1 = ax1.max(bx1);
        let iy1 = ay1.max(by1);
        let ix2 = ax2.min(bx2);
        let iy2 = ay2.min(by2);

        let inter = (ix2 - ix1).max(0.0) * (iy2 - iy1).max(0.0);
        if inter <= 0.0 {
            return 0.0;
        }
        let union = self.area() + other.area() - inter;
        if union <= 0.0 {
            0.0
        } else {
            inter / union
        }
    }
}

/// 5-point facial landmarks predicted by YuNet (in source frame pixels).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceLandmarks {
    pub right_eye: (f32, f32),
    pub left_eye: (f32, f32),
    pub nose: (f32, f32),
    pub right_mouth: (f32, f32),
    pub left_mouth: (f32, f32),
}

/// Detected face with bounding box, confidence score, and optional 5-point landmarks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaceDetection {
    pub bbox: FaceBoundingBox,
    pub score: f32,
    pub landmarks: Option<FaceLandmarks>,
}

impl FaceDetection {
    pub fn area(&self) -> f32 {
        self.bbox.area()
    }

    pub fn center(&self) -> (f32, f32) {
        self.bbox.center()
    }

    /// Eye-line anchor (`38%` down the bounding box) used by continuous dynamic head tracking.
    pub fn eye_line_anchor(&self) -> (f32, f32) {
        (
            self.bbox.x + self.bbox.width * 0.5,
            self.bbox.y + self.bbox.height * 0.38,
        )
    }

    /// Head roll tilt angle in degrees derived from the eye landmarks (`0.0` if landmarks absent).
    pub fn head_tilt_degrees(&self) -> f32 {
        let Some(kps) = self.landmarks else {
            return 0.0;
        };
        let dy = kps.left_eye.1 - kps.right_eye.1;
        let dx = kps.left_eye.0 - kps.right_eye.0;
        if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
            return 0.0;
        }
        dy.atan2(dx).to_degrees()
    }
}

/// Face detector backend selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetectorBackendKind {
    #[default]
    YuNet,
    PureRustFallback,
}

impl DetectorBackendKind {
    pub fn from_model_choice(choice: &str) -> Self {
        let lower = choice.to_lowercase();
        if lower.contains("haar") || lower.contains("fallback") || lower.contains("pure") {
            Self::PureRustFallback
        } else {
            Self::YuNet
        }
    }
}

/// Configuration for face detection and video frame sampling.
#[derive(Debug, Clone)]
pub struct FaceDetectorConfig {
    pub model_choice: String,
    pub yunet_model_path: Option<PathBuf>,
    pub score_threshold: f32,
    pub nms_threshold: f32,
    pub top_k: usize,
    pub ffmpeg_bin: String,
    pub ffprobe_bin: String,
}

impl Default for FaceDetectorConfig {
    fn default() -> Self {
        let app = AppConfig::load();
        Self {
            model_choice: "YuNet Deep Neural Network".to_string(),
            yunet_model_path: Some(app.yunet_model_path()),
            score_threshold: 0.60,
            nms_threshold: 0.30,
            top_k: 5000,
            ffmpeg_bin: "ffmpeg".to_string(),
            ffprobe_bin: "ffprobe".to_string(),
        }
    }
}

/// Preprocessed letterboxed `[1, 3, 640, 640]` BGR float32 tensor and scale metadata for YuNet.
#[derive(Debug, Clone, PartialEq)]
pub struct YuNetPreparedInput {
    pub nchw_bgr: Vec<f32>,
    pub scale: f32,
    pub resized_w: u32,
    pub resized_h: u32,
    pub orig_w: u32,
    pub orig_h: u32,
}

/// Prepares an RGB image into YuNet's `[1, 3, 640, 640]` BGR float32 (`0..255`) NCHW tensor
/// using aspect-ratio-preserving letterboxing (top-left anchored, zero-padded).
pub fn preprocess_yunet_bgr_nchw(rgb: &RgbImage) -> YuNetPreparedInput {
    let orig_w = rgb.width().max(1);
    let orig_h = rgb.height().max(1);
    let target = YUNET_INPUT_SIZE as f32;
    let scale = (target / (orig_w as f32)).min(target / (orig_h as f32));
    let resized_w = ((orig_w as f32) * scale)
        .round()
        .clamp(1.0, target) as u32;
    let resized_h = ((orig_h as f32) * scale)
        .round()
        .clamp(1.0, target) as u32;

    let resized = if resized_w == orig_w && resized_h == orig_h {
        std::borrow::Cow::Borrowed(rgb)
    } else {
        std::borrow::Cow::Owned(image::imageops::resize(
            rgb,
            resized_w,
            resized_h,
            FilterType::Triangle,
        ))
    };

    let side = YUNET_INPUT_SIZE as usize;
    let plane_len = side * side;
    let mut nchw_bgr = vec![0.0_f32; 3 * plane_len];

    let raw = resized.as_raw();
    let rw = resized_w as usize;
    let rh = resized_h as usize;

    for y in 0..rh {
        let src_row = y * rw * 3;
        let dst_row = y * side;
        for x in 0..rw {
            let s = src_row + x * 3;
            let d = dst_row + x;
            // BGR plane order matching OpenCV FaceDetectorYN / YuNet ONNX
            nchw_bgr[d] = raw[s + 2] as f32;
            nchw_bgr[plane_len + d] = raw[s + 1] as f32;
            nchw_bgr[2 * plane_len + d] = raw[s] as f32;
        }
    }

    YuNetPreparedInput {
        nchw_bgr,
        scale,
        resized_w,
        resized_h,
        orig_w,
        orig_h,
    }
}

/// Borrowed slices for the 12 output heads emitted by `face_detection_yunet_2023mar.onnx`
/// across strides `[8, 16, 32]`.
pub struct YuNetRawOutputs<'a> {
    pub cls: [&'a [f32]; 3],
    pub obj: [&'a [f32]; 3],
    pub bbox: [&'a [f32]; 3],
    pub kps: [&'a [f32]; 3],
}

/// Decodes YuNet's multi-stride anchor-free heads (`cls`, `obj`, `bbox`, `kps`) into
/// source-frame pixel [`FaceDetection`]s and applies greedy Non-Maximum Suppression.
pub fn decode_yunet_outputs(
    outputs: &YuNetRawOutputs<'_>,
    scale: f32,
    orig_w: u32,
    orig_h: u32,
    score_threshold: f32,
    nms_threshold: f32,
    top_k: usize,
) -> Vec<FaceDetection> {
    let inv_scale = if scale > 0.0 { 1.0 / scale } else { 1.0 };
    let max_w = orig_w as f32;
    let max_h = orig_h as f32;
    let mut candidates = Vec::new();

    for (s_idx, &stride) in YUNET_STRIDES.iter().enumerate() {
        let grid = (YUNET_INPUT_SIZE as usize) / stride;
        let expected_cells = grid * grid;
        let cls_slice = outputs.cls[s_idx];
        let obj_slice = outputs.obj[s_idx];
        let bbox_slice = outputs.bbox[s_idx];
        let kps_slice = outputs.kps[s_idx];

        let cells = expected_cells
            .min(cls_slice.len())
            .min(obj_slice.len())
            .min(bbox_slice.len() / 4);

        for idx in 0..cells {
            let cls = cls_slice[idx].clamp(0.0, 1.0);
            let obj = obj_slice[idx].clamp(0.0, 1.0);
            let score = (cls * obj).sqrt();
            if score < score_threshold {
                continue;
            }

            let row = (idx / grid) as f32;
            let col = (idx % grid) as f32;
            let stride_f = stride as f32;

            let b = &bbox_slice[idx * 4..idx * 4 + 4];
            let cx = (col + b[0]) * stride_f * inv_scale;
            let cy = (row + b[1]) * stride_f * inv_scale;
            let w = (b[2].clamp(-10.0, 10.0).exp() * stride_f) * inv_scale;
            let h = (b[3].clamp(-10.0, 10.0).exp() * stride_f) * inv_scale;

            let x1 = (cx - w * 0.5).clamp(0.0, max_w);
            let y1 = (cy - h * 0.5).clamp(0.0, max_h);
            let x2 = (cx + w * 0.5).clamp(0.0, max_w);
            let y2 = (cy + h * 0.5).clamp(0.0, max_h);
            let cw = (x2 - x1).max(0.0);
            let ch = (y2 - y1).max(0.0);
            if cw < 2.0 || ch < 2.0 {
                continue;
            }

            let landmarks = if kps_slice.len() >= (idx + 1) * 10 {
                let k = &kps_slice[idx * 10..idx * 10 + 10];
                let pt = |pair: usize| -> (f32, f32) {
                    (
                        ((col + k[pair * 2]) * stride_f * inv_scale).clamp(0.0, max_w),
                        ((row + k[pair * 2 + 1]) * stride_f * inv_scale).clamp(0.0, max_h),
                    )
                };
                Some(FaceLandmarks {
                    right_eye: pt(0),
                    left_eye: pt(1),
                    nose: pt(2),
                    right_mouth: pt(3),
                    left_mouth: pt(4),
                })
            } else {
                None
            };

            candidates.push(FaceDetection {
                bbox: FaceBoundingBox {
                    x: x1,
                    y: y1,
                    width: cw,
                    height: ch,
                },
                score,
                landmarks,
            });
        }
    }

    nms_detections(&mut candidates, nms_threshold, top_k)
}

/// Applies greedy Non-Maximum Suppression sorted descending by confidence score.
pub fn nms_detections(
    detections: &mut [FaceDetection],
    iou_threshold: f32,
    top_k: usize,
) -> Vec<FaceDetection> {
    detections.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<FaceDetection> = Vec::with_capacity(detections.len().min(top_k));

    for det in detections.iter() {
        if kept.len() >= top_k {
            break;
        }
        let suppressed = kept
            .iter()
            .any(|k| k.bbox.iou(&det.bbox) > iou_threshold);
        if !suppressed {
            kept.push(*det);
        }
    }
    kept
}

/// Pure-Rust ONNX Runtime-free YuNet face detector powered by `tract-onnx`.
pub struct YuNetDetector {
    plan: Arc<TypedRunnableModel>,
    pub score_threshold: f32,
    pub nms_threshold: f32,
    pub top_k: usize,
}

impl YuNetDetector {
    /// Loads `face_detection_yunet_2023mar.onnx` into an optimized `tract-onnx` runnable plan.
    pub fn load(
        model_path: &Path,
        score_threshold: f32,
        nms_threshold: f32,
        top_k: usize,
    ) -> Result<Self> {
        if !model_path.is_file() {
            return Err(AiError::ModelLoad(format!(
                "YuNet ONNX model not found at '{}'",
                model_path.display()
            )));
        }

        let model = tract_onnx::onnx()
            .model_for_path(model_path)
            .map_err(|e| AiError::ModelLoad(format!("failed to read ONNX model: {e}")))?
            .with_input_fact(0, f32::fact([1, 3, 640, 640]).into())
            .map_err(|e| AiError::ModelLoad(format!("failed to set YuNet input fact: {e}")))?
            .into_optimized()
            .map_err(|e| AiError::ModelLoad(format!("failed to optimize YuNet graph: {e}")))?
            .into_runnable()
            .map_err(|e| AiError::ModelLoad(format!("failed to build YuNet runnable plan: {e}")))?;

        Ok(Self {
            plan: model,
            score_threshold,
            nms_threshold,
            top_k,
        })
    }

    /// Runs YuNet inference on an RGB image and returns NMS-filtered face detections.
    pub fn detect(&self, rgb: &RgbImage) -> Result<Vec<FaceDetection>> {
        let prep = preprocess_yunet_bgr_nchw(rgb);
        let tensor = Tensor::from_shape(
            &[1, 3, YUNET_INPUT_SIZE as usize, YUNET_INPUT_SIZE as usize],
            &prep.nchw_bgr,
        )
        .map_err(|e| AiError::Inference(format!("failed to build YuNet input tensor: {e}")))?;

        let outputs = self
            .plan
            .run(tvec!(tensor.into()))
            .map_err(|e| AiError::Inference(format!("YuNet inference failed: {e}")))?;

        if outputs.len() < 12 {
            return Err(AiError::Inference(format!(
                "expected 12 YuNet output tensors, got {}",
                outputs.len()
            )));
        }

        let slice_of = |idx: usize| -> Result<&[f32]> {
            let plain = outputs[idx]
                .try_as_plain_ram()
                .map_err(|e| AiError::Inference(format!("output tensor {idx} not plain RAM: {e}")))?;
            plain
                .as_slice::<f32>()
                .map_err(|e| AiError::Inference(format!("output tensor {idx} type mismatch: {e}")))
        };

        let raw = YuNetRawOutputs {
            cls: [slice_of(0)?, slice_of(1)?, slice_of(2)?],
            obj: [slice_of(3)?, slice_of(4)?, slice_of(5)?],
            bbox: [slice_of(6)?, slice_of(7)?, slice_of(8)?],
            kps: [slice_of(9)?, slice_of(10)?, slice_of(11)?],
        };

        Ok(decode_yunet_outputs(
            &raw,
            prep.scale,
            prep.orig_w,
            prep.orig_h,
            self.score_threshold,
            self.nms_threshold,
            self.top_k,
        ))
    }
}

/// Pure-Rust zero-dependency fallback face detector using YCbCr skin-chrominance integral images,
/// facial contrast, and horizontal symmetry heuristics when YuNet ONNX weights are unavailable.
#[derive(Debug, Clone, Copy)]
pub struct PureRustFaceDetector {
    pub min_score: f32,
}

impl Default for PureRustFaceDetector {
    fn default() -> Self {
        Self { min_score: 0.45 }
    }
}

impl PureRustFaceDetector {
    pub fn detect(&self, rgb: &RgbImage) -> Vec<FaceDetection> {
        let orig_w = rgb.width();
        let orig_h = rgb.height();
        if orig_w < 16 || orig_h < 16 {
            return Vec::new();
        }

        let max_side = orig_w.max(orig_h) as f32;
        let scale = (160.0 / max_side).min(1.0);
        let sw = ((orig_w as f32) * scale).round().max(16.0) as usize;
        let sh = ((orig_h as f32) * scale).round().max(16.0) as usize;

        let small = if sw == orig_w as usize && sh == orig_h as usize {
            std::borrow::Cow::Borrowed(rgb)
        } else {
            std::borrow::Cow::Owned(image::imageops::resize(
                rgb,
                sw as u32,
                sh as u32,
                FilterType::Triangle,
            ))
        };

        let stride = sw + 1;
        let mut skin_sat = vec![0_u32; stride * (sh + 1)];
        let mut luma_sat = vec![0_f64; stride * (sh + 1)];
        let raw = small.as_raw();

        for y in 0..sh {
            let mut row_skin = 0_u32;
            let mut row_luma = 0_f64;
            for x in 0..sw {
                let p = (y * sw + x) * 3;
                let r = raw[p] as f32;
                let g = raw[p + 1] as f32;
                let b = raw[p + 2] as f32;

                let y_val = 0.299 * r + 0.587 * g + 0.114 * b;
                let cb = 128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b;
                let cr = 128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b;

                let is_skin = y_val > 55.0
                    && (77.0..=127.0).contains(&cb)
                    && (133.0..=173.0).contains(&cr)
                    && r > g
                    && (r - g) > 12.0;

                if is_skin {
                    row_skin += 1;
                }
                row_luma += y_val as f64;

                let cur = (y + 1) * stride + (x + 1);
                let above = y * stride + (x + 1);
                skin_sat[cur] = skin_sat[above] + row_skin;
                luma_sat[cur] = luma_sat[above] + row_luma;
            }
        }

        let rect_skin = |x0: usize, y0: usize, x1: usize, y1: usize| -> u32 {
            skin_sat[y1 * stride + x1] + skin_sat[y0 * stride + x0]
                - skin_sat[y0 * stride + x1]
                - skin_sat[y1 * stride + x0]
        };
        let rect_luma = |x0: usize, y0: usize, x1: usize, y1: usize| -> f64 {
            luma_sat[y1 * stride + x1] + luma_sat[y0 * stride + x0]
                - luma_sat[y0 * stride + x1]
                - luma_sat[y1 * stride + x0]
        };

        let min_dim = sw.min(sh);
        let mut best: Option<FaceDetection> = None;
        let inv_scale = 1.0 / scale;

        for frac in [0.16_f32, 0.24, 0.34, 0.46, 0.60] {
            let bw = ((min_dim as f32) * frac).round() as usize;
            let bh = ((bw as f32) * 1.22).round() as usize;
            if bw < 10 || bh < 12 || bw >= sw || bh >= sh {
                continue;
            }
            let step = (bw / 5).max(2);
            let area = (bw * bh) as f32;

            for y0 in (0..=(sh - bh)).step_by(step) {
                for x0 in (0..=(sw - bw)).step_by(step) {
                    let x1 = x0 + bw;
                    let y1 = y0 + bh;
                    let skin_count = rect_skin(x0, y0, x1, y1) as f32;
                    let skin_ratio = skin_count / area;
                    if skin_ratio < 0.36 {
                        continue;
                    }

                    // Facial interior check: upper-mid eye/cheek region contrast & left/right symmetry
                    let mid_x = x0 + bw / 2;
                    let left_luma = rect_luma(x0, y0, mid_x, y1) / (((bw / 2) * bh).max(1) as f64);
                    let right_luma =
                        rect_luma(mid_x, y0, x1, y1) / (((bw - bw / 2) * bh).max(1) as f64);
                    let sym_penalty = ((left_luma - right_luma).abs() / 255.0) as f32;
                    let symmetry = (1.0 - sym_penalty * 2.0).clamp(0.0, 1.0);

                    let score = skin_ratio * 0.72 + symmetry * 0.28;
                    if score < self.min_score {
                        continue;
                    }

                    let candidate = FaceDetection {
                        bbox: FaceBoundingBox {
                            x: (x0 as f32) * inv_scale,
                            y: (y0 as f32) * inv_scale,
                            width: (bw as f32) * inv_scale,
                            height: (bh as f32) * inv_scale,
                        },
                        score: score.min(0.99),
                        landmarks: None,
                    };

                    let replace = match best {
                        None => true,
                        Some(prev) => {
                            let cand_rank = candidate.score * candidate.area().sqrt();
                            let prev_rank = prev.score * prev.area().sqrt();
                            cand_rank > prev_rank
                        }
                    };
                    if replace {
                        best = Some(candidate);
                    }
                }
            }
        }

        best.into_iter().collect()
    }
}

/// Unified face detector supporting YuNet ONNX (`tract-onnx`) with automatic pure-Rust fallback.
pub struct FaceDetector {
    yunet: Option<YuNetDetector>,
    fallback: PureRustFaceDetector,
    active_backend: DetectorBackendKind,
}

impl FaceDetector {
    /// Builds a `FaceDetector` from config, loading YuNet ONNX if configured & present on disk,
    /// otherwise seamlessly using the pure-Rust fallback detector.
    pub fn from_config(config: &FaceDetectorConfig) -> Self {
        let preferred = DetectorBackendKind::from_model_choice(&config.model_choice);
        if preferred == DetectorBackendKind::YuNet {
            if let Some(ref model_path) = config.yunet_model_path {
                if let Ok(yunet) = YuNetDetector::load(
                    model_path,
                    config.score_threshold,
                    config.nms_threshold,
                    config.top_k,
                ) {
                    return Self {
                        yunet: Some(yunet),
                        fallback: PureRustFaceDetector::default(),
                        active_backend: DetectorBackendKind::YuNet,
                    };
                }
            }
        }
        Self {
            yunet: None,
            fallback: PureRustFaceDetector::default(),
            active_backend: DetectorBackendKind::PureRustFallback,
        }
    }

    pub fn active_backend(&self) -> DetectorBackendKind {
        self.active_backend
    }

    /// Detects faces in `rgb`, falling back cleanly if YuNet errors.
    pub fn detect_faces(&self, rgb: &RgbImage) -> Vec<FaceDetection> {
        if let Some(ref yunet) = self.yunet {
            if let Ok(dets) = yunet.detect(rgb) {
                return dets;
            }
        }
        self.fallback.detect(rgb)
    }

    /// Returns the largest detected face by bounding-box area (`video_service.py` policy).
    pub fn largest_face(&self, rgb: &RgbImage) -> Option<FaceDetection> {
        self.detect_faces(rgb)
            .into_iter()
            .max_by(|a, b| a.area().total_cmp(&b.area()))
    }
}

/// Probes `(width, height, fps, duration_sec)` of a video file via `ffprobe`.
pub fn probe_video_metadata(video_path: &Path, ffprobe_bin: &str) -> Result<(u32, u32, f64, f64)> {
    if !video_path.exists() {
        return Err(AiError::MediaNotFound(video_path.display().to_string()));
    }
    let mut cmd = Command::new(ffprobe_bin);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,r_frame_rate:format=duration",
        "-of",
        "json",
    ])
    .arg(video_path);
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        AiError::Ffmpeg(format!("failed to invoke '{ffprobe_bin}': {e}"))
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AiError::Ffmpeg(format!(
            "ffprobe failed for '{}': {}",
            video_path.display(),
            stderr.trim()
        )));
    }

    let val: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let stream = val
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| AiError::Ffmpeg("no video stream found in ffprobe output".to_string()))?;

    let width = stream
        .get("width")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let height = stream
        .get("height")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    if width == 0 || height == 0 {
        return Err(AiError::Ffmpeg("invalid video dimensions from ffprobe".to_string()));
    }

    let fps_str = stream
        .get("r_frame_rate")
        .and_then(|v| v.as_str())
        .unwrap_or("30/1");
    let fps = parse_frame_rate(fps_str).unwrap_or(30.0);

    let duration = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| {
            d.as_f64()
                .or_else(|| d.as_str().and_then(|s| s.parse::<f64>().ok()))
        })
        .unwrap_or(0.0);

    Ok((width, height, fps, duration))
}

fn parse_frame_rate(rate: &str) -> Option<f64> {
    if let Some((num_s, den_s)) = rate.split_once('/') {
        let num: f64 = num_s.trim().parse().ok()?;
        let den: f64 = den_s.trim().parse().ok()?;
        if den > 0.0 && num > 0.0 {
            return Some(num / den);
        }
    } else if let Ok(v) = rate.trim().parse::<f64>() {
        if v > 0.0 {
            return Some(v);
        }
    }
    None
}

fn compute_sample_dimensions(vid_w: u32, vid_h: u32, max_dim: u32) -> (u32, u32) {
    let max_src = vid_w.max(vid_h).max(1);
    if max_src <= max_dim {
        return (vid_w, vid_h);
    }
    let scale = (max_dim as f64) / (max_src as f64);
    let sw = (((vid_w as f64) * scale).round() as u32).max(2) & !1;
    let sh = (((vid_h as f64) * scale).round() as u32).max(2) & !1;
    (sw.max(2), sh.max(2))
}

/// Decodes a single RGB24 frame from `video_path` at `timestamp_sec` using `ffmpeg`.
pub fn extract_frame_rgb_at(
    video_path: &Path,
    timestamp_sec: f64,
    out_w: u32,
    out_h: u32,
    ffmpeg_bin: &str,
) -> Result<RgbImage> {
    let ts = format!("{:.3}", timestamp_sec.max(0.0));
    let scale_filter = format!("scale={out_w}:{out_h}");
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-v", "error", "-ss", &ts, "-i"])
        .arg(video_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &scale_filter,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ]);
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        AiError::Ffmpeg(format!("failed to invoke '{ffmpeg_bin}': {e}"))
    })?;
    let expected = (out_w as usize) * (out_h as usize) * 3;
    if !out.status.success() || out.stdout.len() < expected {
        return Err(AiError::Ffmpeg(format!(
            "failed to decode frame at t={ts}s from '{}'",
            video_path.display()
        )));
    }
    RgbImage::from_raw(out_w, out_h, out.stdout[..expected].to_vec())
        .ok_or_else(|| AiError::Ffmpeg("failed to construct RgbImage from ffmpeg buffer".to_string()))
}

fn extract_sampled_frames_stream(
    video_path: &Path,
    sample_fps: f64,
    out_w: u32,
    out_h: u32,
    start_sec: Option<f64>,
    end_sec: Option<f64>,
    ffmpeg_bin: &str,
) -> Result<Vec<(f64, RgbImage)>> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-v", "error"]);
    let start_val = start_sec.unwrap_or(0.0).max(0.0);
    if start_val > 0.0 {
        cmd.args(["-ss", &format!("{start_val:.3}")]);
    }
    cmd.arg("-i").arg(video_path);
    if let Some(end_val) = end_sec {
        if end_val > start_val {
            cmd.args(["-t", &format!("{:.3}", end_val - start_val)]);
        }
    }
    let vf = format!("fps={sample_fps:.4},scale={out_w}:{out_h}");
    cmd.args([
        "-vf",
        &vf,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    configure_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| {
        AiError::Ffmpeg(format!("failed to spawn '{ffmpeg_bin}': {e}"))
    })?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| AiError::Ffmpeg("missing ffmpeg stdout pipe".to_string()))?;

    let frame_bytes = (out_w as usize) * (out_h as usize) * 3;
    let mut frames = Vec::new();
    let mut buf = vec![0_u8; frame_bytes];
    let mut idx = 0usize;

    loop {
        let mut read_total = 0usize;
        while read_total < frame_bytes {
            let n = stdout.read(&mut buf[read_total..])?;
            if n == 0 {
                break;
            }
            read_total += n;
        }
        if read_total < frame_bytes {
            break;
        }
        if let Some(img) = RgbImage::from_raw(out_w, out_h, buf.clone()) {
            let t = start_val + (idx as f64) / sample_fps;
            frames.push((t, img));
        }
        idx += 1;
    }

    let status = child.wait()?;
    if !status.success() && frames.is_empty() {
        return Err(AiError::Ffmpeg(format!(
            "ffmpeg stream decode failed for '{}'",
            video_path.display()
        )));
    }
    Ok(frames)
}

/// Enriches `intervals` in-place using pre-sampled `(timestamp_sec, RgbImage)` frames.
/// Carries forward the most recent detected face center when a frame contains no face
/// (`video_service.py` parity).
pub fn detect_face_centers_on_frames(
    detector: &FaceDetector,
    sampled_frames: &[(f64, RgbImage)],
    intervals: &mut [FaceInterval],
    canvas_w: u32,
    canvas_h: u32,
) {
    let cw = canvas_w.max(1) as f64;
    let ch = canvas_h.max(1) as f64;
    let mut last_cx = cw * 0.5;
    let mut last_cy = ch * 0.5;

    for interval in intervals.iter_mut() {
        let t_sample = interval.sample_time();
        let nearest = sampled_frames.iter().min_by(|(ta, _), (tb, _)| {
            (ta - t_sample)
                .abs()
                .total_cmp(&(tb - t_sample).abs())
        });

        let mut face_found = false;
        if let Some((_, frame)) = nearest {
            if let Some(det) = detector.largest_face(frame) {
                let (fx, fy) = det.center();
                let fw = frame.width().max(1) as f64;
                let fh = frame.height().max(1) as f64;
                last_cx = (fx as f64) * (cw / fw);
                last_cy = (fy as f64) * (ch / fh);
                face_found = true;
            }
        }

        interval.face_cx = last_cx;
        interval.face_cy = last_cy;
        interval.has_face = face_found;
    }
}

/// Samples representative frames from `video_path` for each interval and enriches
/// `face_cx`, `face_cy`, and `has_face` (`video_service.py::detect_face_centers_for_intervals`).
pub fn detect_face_centers_for_intervals(
    video_path: &Path,
    intervals: &mut [FaceInterval],
    config: &FaceDetectorConfig,
    canvas_w: u32,
    canvas_h: u32,
) -> Result<()> {
    if intervals.is_empty() {
        return Ok(());
    }
    let (vid_w, vid_h, _fps, _dur) = probe_video_metadata(video_path, &config.ffprobe_bin)?;
    let (sample_w, sample_h) = compute_sample_dimensions(vid_w, vid_h, YUNET_INPUT_SIZE);
    let detector = FaceDetector::from_config(config);

    if intervals.len() <= 8 {
        let cw = canvas_w.max(1) as f64;
        let ch = canvas_h.max(1) as f64;
        let mut last_cx = cw * 0.5;
        let mut last_cy = ch * 0.5;

        for interval in intervals.iter_mut() {
            let t_sample = interval.sample_time();
            let mut face_found = false;
            if let Ok(frame) = extract_frame_rgb_at(
                video_path,
                t_sample,
                sample_w,
                sample_h,
                &config.ffmpeg_bin,
            ) {
                if let Some(det) = detector.largest_face(&frame) {
                    let (fx, fy) = det.center();
                    last_cx = (fx as f64) * (cw / (sample_w as f64));
                    last_cy = (fy as f64) * (ch / (sample_h as f64));
                    face_found = true;
                }
            }
            interval.face_cx = last_cx;
            interval.face_cy = last_cy;
            interval.has_face = face_found;
        }
    } else {
        let sampled_frames = extract_sampled_frames_stream(
            video_path,
            4.0,
            sample_w,
            sample_h,
            None,
            None,
            &config.ffmpeg_bin,
        )?;
        detect_face_centers_on_frames(&detector, &sampled_frames, intervals, canvas_w, canvas_h);
    }

    Ok(())
}

/// Samples frames across `[start_sec, end_sec]` (or whole video when both `<= 0`) for
/// continuous dynamic face tracking (`backend_renderer.py::apply_dynamic_face_tracking`).
/// Returns `(vid_w, vid_h, fps, total_frames, samples)`.
pub fn detect_dynamic_face_samples(
    video_path: &Path,
    config: &FaceDetectorConfig,
    start_sec: f64,
    end_sec: f64,
) -> Result<(u32, u32, f64, usize, Vec<FrameFaceSample>)> {
    let (vid_w, vid_h, fps, dur) = probe_video_metadata(video_path, &config.ffprobe_bin)?;
    let total_frames = ((dur * fps).floor() as usize).max(1);
    let trans_dur = 0.50;
    let is_full = start_sec <= 0.0 && end_sec <= 0.0;
    let eff_start = if is_full { 0.0 } else { start_sec.max(0.0) };
    let mut eff_end = if is_full { dur } else { end_sec.min(dur) };
    if eff_end <= eff_start {
        eff_end = dur;
    }

    let detect_start = if is_full {
        0.0
    } else {
        (eff_start - trans_dur - 0.5).max(0.0)
    };
    let detect_end = if is_full {
        dur
    } else {
        (eff_end + trans_dur + 0.5).min(dur)
    };

    let proc_w = 480_u32.min(vid_w.max(2)) & !1;
    let proc_h = ((((proc_w as f64) * (vid_h as f64) / (vid_w.max(1) as f64)).round() as u32)
        .max(2))
        & !1;

    let frames = extract_sampled_frames_stream(
        video_path,
        fps,
        proc_w.max(2),
        proc_h.max(2),
        Some(detect_start),
        Some(detect_end),
        &config.ffmpeg_bin,
    )?;

    let detector = FaceDetector::from_config(config);
    let scale_x = (vid_w as f64) / (proc_w.max(2) as f64);
    let scale_y = (vid_h as f64) / (proc_h.max(2) as f64);

    let mut samples = Vec::with_capacity(frames.len());
    for (t, img) in frames {
        let frame_idx = ((t * fps).round() as usize).min(total_frames - 1);
        if let Some(det) = detector.largest_face(&img) {
            let (ex, ey) = det.eye_line_anchor();
            samples.push(FrameFaceSample {
                frame_index: frame_idx,
                cx_px: (ex as f64) * scale_x,
                cy_px: (ey as f64) * scale_y,
                angle_deg: det.head_tilt_degrees() as f64,
            });
        }
    }

    Ok((vid_w, vid_h, fps, total_frames, samples))
}
