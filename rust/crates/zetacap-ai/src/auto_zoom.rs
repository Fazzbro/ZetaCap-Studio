use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;
use zetacap_core::{CaptionChunk, RenderSettings, TrackingMode, WordTimestamp, ZoomEasing, ZoomKeyframe};

/// Enriched caption/time interval with face detection center and locked auto-zoom anchor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceInterval {
    pub chunk_index: usize,
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub face_cx: f64,
    pub face_cy: f64,
    pub has_face: bool,
    pub is_zoomed: bool,
    pub locked_face_cx: f64,
    pub locked_face_cy: f64,
}

impl FaceInterval {
    /// Creates an interval defaulting to the canvas center.
    pub fn new(
        chunk_index: usize,
        start: f64,
        end: f64,
        text: impl Into<String>,
        canvas_w: u32,
        canvas_h: u32,
    ) -> Self {
        let cx = (canvas_w.max(1) as f64) / 2.0;
        let cy = (canvas_h.max(1) as f64) / 2.0;
        Self {
            chunk_index,
            start,
            end,
            text: text.into(),
            face_cx: cx,
            face_cy: cy,
            has_face: false,
            is_zoomed: false,
            locked_face_cx: cx,
            locked_face_cy: cy,
        }
    }

    /// Representative sample timestamp at the midpoint of the interval.
    pub fn sample_time(&self) -> f64 {
        (self.start + self.end) * 0.5
    }

    /// Builds a `FaceInterval` from a `CaptionChunk`.
    pub fn from_caption_chunk(chunk: &CaptionChunk, canvas_w: u32, canvas_h: u32) -> Self {
        Self::new(
            chunk.chunk_index,
            chunk.start,
            chunk.end,
            chunk.raw_text.clone(),
            canvas_w,
            canvas_h,
        )
    }

    /// Builds `FaceInterval` entries from caption chunks.
    pub fn from_chunks(chunks: &[CaptionChunk], canvas_w: u32, canvas_h: u32) -> Vec<Self> {
        chunks
            .iter()
            .map(|c| Self::from_caption_chunk(c, canvas_w, canvas_h))
            .collect()
    }

    /// Builds `FaceInterval` entries directly from word timestamps grouped by `max_words_per_chunk`.
    /// Mirrors `backend_renderer.py` lines 2453-2465.
    pub fn from_words(
        words: &[WordTimestamp],
        max_words_per_chunk: usize,
        canvas_w: u32,
        canvas_h: u32,
    ) -> Vec<Self> {
        let chunk_size = max_words_per_chunk.max(1);
        let mut intervals = Vec::new();
        for (idx, chunk) in words.chunks(chunk_size).enumerate() {
            let Some(first) = chunk.first() else {
                continue;
            };
            let Some(last) = chunk.last() else {
                continue;
            };
            if last.end > first.start {
                let text = chunk
                    .iter()
                    .map(|w| w.text.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                intervals.push(Self::new(
                    idx,
                    first.start,
                    last.end,
                    text,
                    canvas_w,
                    canvas_h,
                ));
            }
        }
        intervals
    }
}

/// Strategy controlling when auto-zoom punches in and pulls back out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoomTriggerMode {
    /// Stay wide for `min_cooldown` seconds (default 6.0s), then zoom & hold for `zoom_hold` seconds (default 4.0s).
    IntelligentCadence,
    /// Trigger zoom on emphasis punctuation (`!`, `?`) or high-impact keywords.
    KeywordEmphasis,
    /// Trigger on periodic caption block indices (`j % step == offset`).
    EveryNthBlock { step: usize, offset: usize },
    /// Trigger on caption chunks lasting at least `min_duration_sec` (default 2.0s).
    LongChunksOnly { min_duration_sec: f64 },
}

impl Default for ZoomTriggerMode {
    fn default() -> Self {
        Self::IntelligentCadence
    }
}

impl ZoomTriggerMode {
    /// Parses a UI / Python preset trigger mode string (or numeric slider string).
    pub fn parse(spec: &str) -> Self {
        let trimmed = spec.trim();
        let lower = trimmed.to_lowercase();

        if lower.contains("intelligent") || lower.contains("cadence") || lower.contains("time-based")
        {
            return Self::IntelligentCadence;
        }
        if lower.contains("keyword") || lower.contains("emphasis") {
            return Self::KeywordEmphasis;
        }
        if lower.contains("every 2nd") || lower.contains("2nd caption") {
            return Self::EveryNthBlock { step: 2, offset: 1 };
        }
        if lower.contains("every 3rd") || lower.contains("3rd caption") {
            return Self::EveryNthBlock { step: 3, offset: 1 };
        }
        if lower.contains("every caption") || lower.contains("every block") {
            return Self::EveryNthBlock { step: 1, offset: 0 };
        }
        if lower.contains("long chunk") {
            return Self::LongChunksOnly {
                min_duration_sec: 2.0,
            };
        }
        // Numeric slider values in `RenderSettings.zoom_frequency` default to Intelligent Cadence
        // as in `backend_renderer.py`.
        Self::IntelligentCadence
    }
}

fn impact_words() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        [
            "money",
            "secret",
            "important",
            "listen",
            "look",
            "here",
            "why",
            "how",
            "best",
            "now",
            "never",
            "always",
        ]
        .into_iter()
        .collect()
    })
}

/// Evaluates `ZoomEasing` curve at normalized progress `x in [0.0, 1.0]`.
pub fn evaluate_zoom_curve(easing: ZoomEasing, x: f64) -> f64 {
    easing.eval(x)
}

/// Returns `(transition_duration_sec, ZoomEasing)` for a ZetaCap transition style string.
pub fn transition_params_for_style(style: &str) -> (f64, ZoomEasing) {
    ZoomEasing::from_transition_style(style)
}

/// Evaluates `is_zoomed` across all intervals according to `mode`, `min_cooldown`, and `zoom_hold`.
pub fn evaluate_zoom_triggers(
    intervals: &mut [FaceInterval],
    mode: ZoomTriggerMode,
    min_cooldown: f64,
    zoom_hold: f64,
) {
    let cooldown_sec = min_cooldown.max(0.0);
    let hold_sec = zoom_hold.max(0.0);

    match mode {
        ZoomTriggerMode::IntelligentCadence => {
            let mut current_state = false;
            let mut state_change_time = 0.0;

            for interval in intervals.iter_mut() {
                let t_start = interval.start;
                if !current_state {
                    if t_start >= state_change_time + cooldown_sec {
                        current_state = true;
                        state_change_time = t_start;
                    }
                } else if t_start >= state_change_time + hold_sec {
                    current_state = false;
                    state_change_time = t_start;
                }
                interval.is_zoomed = current_state;
            }
        }
        ZoomTriggerMode::KeywordEmphasis => {
            let impact = impact_words();
            for interval in intervals.iter_mut() {
                let lower = interval.text.to_lowercase();
                let has_punc = lower.contains('!') || lower.contains('?');
                let has_word = lower.split_whitespace().any(|tok| {
                    let clean = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                    impact.contains(tok) || impact.contains(clean)
                });
                interval.is_zoomed = has_punc || has_word;
            }
        }
        ZoomTriggerMode::EveryNthBlock { step, offset } => {
            let step = step.max(1);
            let offset = offset % step;
            for (j, interval) in intervals.iter_mut().enumerate() {
                interval.is_zoomed = j % step == offset;
            }
        }
        ZoomTriggerMode::LongChunksOnly { min_duration_sec } => {
            for interval in intervals.iter_mut() {
                interval.is_zoomed = (interval.end - interval.start) >= min_duration_sec;
            }
        }
    }
}

/// Locks camera anchor coordinates across each contiguous zoomed span (`locked_face_cx`, `locked_face_cy`),
/// averaging detected face centers within the span so the camera never jitters mid-zoom.
/// Wide (`!is_zoomed`) intervals lock to `(canvas_w / 2.0, canvas_h / 2.0)`.
pub fn lock_zoom_anchors(intervals: &mut [FaceInterval], canvas_w: u32, canvas_h: u32) {
    let default_cx = (canvas_w.max(1) as f64) / 2.0;
    let default_cy = (canvas_h.max(1) as f64) / 2.0;

    let mut idx = 0;
    while idx < intervals.len() {
        if intervals[idx].is_zoomed {
            let mut group_end = idx;
            while group_end < intervals.len() && intervals[group_end].is_zoomed {
                group_end += 1;
            }
            let slice = &mut intervals[idx..group_end];
            let count = slice.len() as f64;
            let avg_cx = slice.iter().map(|i| i.face_cx).sum::<f64>() / count;
            let avg_cy = slice.iter().map(|i| i.face_cy).sum::<f64>() / count;
            for inter in slice.iter_mut() {
                inter.locked_face_cx = avg_cx;
                inter.locked_face_cy = avg_cy;
            }
            idx = group_end;
        } else {
            intervals[idx].locked_face_cx = default_cx;
            intervals[idx].locked_face_cy = default_cy;
            idx += 1;
        }
    }
}

/// Smooth transition window between wide and zoomed states at an interval boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoomTransition {
    pub t_start: f64,
    pub t_end: f64,
    pub from_scale: f64,
    pub to_scale: f64,
    pub from_cx: f64,
    pub to_cx: f64,
    pub from_cy: f64,
    pub to_cy: f64,
}

/// Instantaneous camera pose evaluated at timestamp `t`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraPose {
    pub scale: f64,
    pub center_x_px: f64,
    pub center_y_px: f64,
    pub center_x_norm: f64,
    pub center_y_norm: f64,
    pub angle_deg: f64,
    pub is_zoomed: bool,
}

/// Integer pixel crop rectangle for resizing a source frame to implement camera zoom/pan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Complete choreographed auto-zoom schedule with transitions, keyframes, and frame-time evaluator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoZoomSchedule {
    pub intervals: Vec<FaceInterval>,
    pub transitions: Vec<ZoomTransition>,
    pub keyframes: Vec<ZoomKeyframe>,
    pub zoom_factor: f64,
    pub easing: ZoomEasing,
    pub transition_duration: f64,
    pub canvas_w: u32,
    pub canvas_h: u32,
}

impl AutoZoomSchedule {
    /// Evaluates the camera scale and locked center at timestamp `t` (seconds).
    pub fn evaluate_at(&self, t: f64) -> CameraPose {
        let cw = self.canvas_w.max(1) as f64;
        let ch = self.canvas_h.max(1) as f64;
        let default_cx = cw * 0.5;
        let default_cy = ch * 0.5;

        if self.intervals.is_empty() || self.zoom_factor <= 1.001 {
            return CameraPose {
                scale: 1.0,
                center_x_px: default_cx,
                center_y_px: default_cy,
                center_x_norm: 0.5,
                center_y_norm: 0.5,
                angle_deg: 0.0,
                is_zoomed: false,
            };
        }

        if self.transition_duration > 0.0 {
            for trans in &self.transitions {
                if trans.t_start <= t && t < trans.t_end {
                    let span = (trans.t_end - trans.t_start).max(1e-9);
                    let raw_x = ((t - trans.t_start) / span).clamp(0.0, 1.0);
                    let alpha = evaluate_zoom_curve(self.easing, raw_x);
                    let scale = trans.from_scale + (trans.to_scale - trans.from_scale) * alpha;
                    let cx = trans.from_cx + (trans.to_cx - trans.from_cx) * alpha;
                    let cy = trans.from_cy + (trans.to_cy - trans.from_cy) * alpha;
                    return CameraPose {
                        scale,
                        center_x_px: cx,
                        center_y_px: cy,
                        center_x_norm: (cx / cw).clamp(0.0, 1.0),
                        center_y_norm: (cy / ch).clamp(0.0, 1.0),
                        angle_deg: 0.0,
                        is_zoomed: scale > 1.001,
                    };
                }
            }
        }

        let active_idx = find_active_interval_index(&self.intervals, t);
        let cur = &self.intervals[active_idx];
        let is_zoomed = cur.is_zoomed;
        let scale = if is_zoomed { self.zoom_factor } else { 1.0 };
        let cx = if is_zoomed {
            cur.locked_face_cx
        } else {
            default_cx
        };
        let cy = if is_zoomed {
            cur.locked_face_cy
        } else {
            default_cy
        };

        CameraPose {
            scale,
            center_x_px: cx,
            center_y_px: cy,
            center_x_norm: (cx / cw).clamp(0.0, 1.0),
            center_y_norm: (cy / ch).clamp(0.0, 1.0),
            angle_deg: 0.0,
            is_zoomed,
        }
    }

    /// Computes the clamped crop rectangle in `(frame_w, frame_h)` pixel coordinates at `t`.
    /// Returns `None` if `scale <= 1.001` (no zoom crop needed).
    pub fn crop_rect_at(&self, t: f64, frame_w: u32, frame_h: u32) -> Option<CropRect> {
        let pose = self.evaluate_at(t);
        if pose.scale <= 1.001 || frame_w == 0 || frame_h == 0 {
            return None;
        }
        let cw = self.canvas_w.max(1) as f64;
        let ch = self.canvas_h.max(1) as f64;
        let fw = frame_w as f64;
        let fh = frame_h as f64;

        let crop_w = ((fw / pose.scale).floor() as u32).clamp(1, frame_w);
        let crop_h = ((fh / pose.scale).floor() as u32).clamp(1, frame_h);

        let raw_x1 = (pose.center_x_px * (fw / cw) - (crop_w as f64) * 0.5).floor() as i64;
        let raw_y1 = (pose.center_y_px * (fh / ch) - (crop_h as f64) * 0.5).floor() as i64;

        let max_x = (frame_w - crop_w) as i64;
        let max_y = (frame_h - crop_h) as i64;

        let x = raw_x1.clamp(0, max_x) as u32;
        let y = raw_y1.clamp(0, max_y) as u32;

        Some(CropRect {
            x,
            y,
            width: crop_w,
            height: crop_h,
        })
    }
}

fn find_active_interval_index(intervals: &[FaceInterval], t: f64) -> usize {
    for (idx, inter) in intervals.iter().enumerate() {
        if inter.start <= t && t <= inter.end {
            return idx;
        }
    }
    for (idx, inter) in intervals.iter().enumerate() {
        if t < inter.start {
            return idx.saturating_sub(1);
        }
    }
    intervals.len().saturating_sub(1)
}

/// Choreographs auto-zoom triggers, anchor locking, transitions, and `ZoomKeyframe`s
/// using `RenderSettings`.
pub fn choreograph_auto_zoom(
    intervals: &mut [FaceInterval],
    settings: &RenderSettings,
    canvas_w: u32,
    canvas_h: u32,
) -> AutoZoomSchedule {
    choreograph_auto_zoom_with_params(
        intervals,
        settings.zoom_factor,
        ZoomTriggerMode::IntelligentCadence,
        &settings.zoom_transition_style,
        settings.min_cooldown,
        settings.zoom_hold,
        canvas_w,
        canvas_h,
    )
}

/// Choreographs auto-zoom triggers, anchor locking, smooth transition events, and `ZoomKeyframe`s.
#[allow(clippy::too_many_arguments)]
pub fn choreograph_auto_zoom_with_params(
    intervals: &mut [FaceInterval],
    zoom_factor: f64,
    trigger_mode: ZoomTriggerMode,
    transition_style: &str,
    min_cooldown: f64,
    zoom_hold: f64,
    canvas_w: u32,
    canvas_h: u32,
) -> AutoZoomSchedule {
    let cw = canvas_w.max(1);
    let ch = canvas_h.max(1);
    let default_cx = (cw as f64) * 0.5;
    let default_cy = (ch as f64) * 0.5;
    let (trans_dur, easing) = transition_params_for_style(transition_style);

    if intervals.is_empty() || zoom_factor <= 1.001 {
        return AutoZoomSchedule {
            intervals: intervals.to_vec(),
            transitions: Vec::new(),
            keyframes: Vec::new(),
            zoom_factor,
            easing,
            transition_duration: trans_dur,
            canvas_w: cw,
            canvas_h: ch,
        };
    }

    evaluate_zoom_triggers(intervals, trigger_mode, min_cooldown, zoom_hold);
    lock_zoom_anchors(intervals, cw, ch);

    let mut transitions = Vec::new();
    let mut keyframes = Vec::new();

    if let Some(first) = intervals.first() {
        let init_scale = if first.is_zoomed { zoom_factor } else { 1.0 };
        let mut init_kf = ZoomKeyframe::from_pixels(
            0.0,
            init_scale,
            first.locked_face_cx,
            first.locked_face_cy,
            cw,
            ch,
        );
        init_kf.end_time = None;
        init_kf.is_zoomed = first.is_zoomed;
        init_kf.easing = easing;
        keyframes.push(init_kf);
    }

    for j in 1..intervals.len() {
        let prev = &intervals[j - 1];
        let cur = &intervals[j];
        if prev.is_zoomed != cur.is_zoomed {
            let t_event = cur.start;
            let (from_scale, from_cx, from_cy, to_scale, to_cx, to_cy) = if cur.is_zoomed {
                (
                    1.0,
                    default_cx,
                    default_cy,
                    zoom_factor,
                    cur.locked_face_cx,
                    cur.locked_face_cy,
                )
            } else {
                (
                    zoom_factor,
                    prev.locked_face_cx,
                    prev.locked_face_cy,
                    1.0,
                    default_cx,
                    default_cy,
                )
            };

            if trans_dur > 0.0 {
                transitions.push(ZoomTransition {
                    t_start: t_event,
                    t_end: t_event + trans_dur,
                    from_scale,
                    to_scale,
                    from_cx,
                    to_cx,
                    from_cy,
                    to_cy,
                });
            }

            let mut kf = ZoomKeyframe::from_pixels(t_event, to_scale, to_cx, to_cy, cw, ch);
            kf.end_time = if trans_dur > 0.0 {
                Some(t_event + trans_dur)
            } else {
                None
            };
            kf.is_zoomed = cur.is_zoomed;
            kf.easing = easing;
            keyframes.push(kf);
        }
    }

    AutoZoomSchedule {
        intervals: intervals.to_vec(),
        transitions,
        keyframes,
        zoom_factor,
        easing,
        transition_duration: trans_dur,
        canvas_w: cw,
        canvas_h: ch,
    }
}

/// 1D Gaussian smoothing with edge replication padding (`backend_renderer.py::_gaussian_smooth_1d`).
pub fn gaussian_smooth_1d(arr: &[f64], sigma: f64) -> Vec<f64> {
    if arr.len() <= 1 || sigma <= 0.1 {
        return arr.to_vec();
    }
    let radius = ((3.0 * sigma).ceil() as usize).max(1);
    let mut kernel = Vec::with_capacity(radius * 2 + 1);
    let mut sum = 0.0;
    for offset in -(radius as isize)..=(radius as isize) {
        let x = offset as f64;
        let w = (-0.5 * (x / sigma).powi(2)).exp();
        kernel.push(w);
        sum += w;
    }
    for w in &mut kernel {
        *w /= sum;
    }

    let n = arr.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut acc = 0.0;
        for (k_idx, &weight) in kernel.iter().enumerate() {
            let rel = k_idx as isize - radius as isize;
            let src_idx = (i as isize + rel).clamp(0, (n - 1) as isize) as usize;
            acc += arr[src_idx] * weight;
        }
        out.push(acc);
    }
    out
}

/// Raw per-frame face detection sample for continuous dynamic face tracking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FrameFaceSample {
    pub frame_index: usize,
    pub cx_px: f64,
    pub cy_px: f64,
    pub angle_deg: f64,
}

/// Per-frame output point from continuous dynamic face tracking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DynamicTrackingPoint {
    pub zoom: f64,
    pub cx_px: f64,
    pub cy_px: f64,
    pub angle_deg: f64,
    pub alpha: f64,
}

/// Frame-indexed trajectory for continuous dynamic head tracking (`apply_dynamic_face_tracking`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DynamicTrackingSchedule {
    pub fps: f64,
    pub vid_w: u32,
    pub vid_h: u32,
    pub mode: TrackingMode,
    pub points: Vec<DynamicTrackingPoint>,
}

impl DynamicTrackingSchedule {
    /// Returns the tracking pose at timestamp `t` (seconds).
    pub fn evaluate_at(&self, t: f64) -> DynamicTrackingPoint {
        if self.points.is_empty() {
            return DynamicTrackingPoint {
                zoom: 1.0,
                cx_px: (self.vid_w.max(1) as f64) * 0.5,
                cy_px: (self.vid_h.max(1) as f64) * 0.5,
                angle_deg: 0.0,
                alpha: 0.0,
            };
        }
        let idx = ((t * self.fps).floor() as isize).clamp(0, (self.points.len() - 1) as isize)
            as usize;
        self.points[idx]
    }

    /// Exports dense per-frame `ZoomKeyframe`s compatible with `zetacap_media::evaluate_zoom_keyframes`.
    pub fn to_zoom_keyframes(&self) -> Vec<ZoomKeyframe> {
        let vw = self.vid_w.max(1) as f64;
        let vh = self.vid_h.max(1) as f64;
        self.points
            .iter()
            .enumerate()
            .map(|(f, pt)| {
                let mut kf = ZoomKeyframe::from_pixels(
                    (f as f64) / self.fps.max(1.0),
                    pt.zoom,
                    pt.cx_px,
                    pt.cy_px,
                    vw as u32,
                    vh as u32,
                );
                kf.angle_deg = pt.angle_deg;
                kf.end_time = None;
                kf.is_zoomed = pt.zoom > 1.001 || pt.angle_deg.abs() > 0.01;
                kf.easing = ZoomEasing::Linear;
                kf
            })
            .collect()
    }
}

/// Generates a smoothed, amplified, rule-of-thirds camera trajectory from raw per-frame detections.
/// Mirrors `backend_renderer.py::apply_dynamic_face_tracking`.
#[allow(clippy::too_many_arguments)]
pub fn build_dynamic_tracking_schedule(
    samples: &[FrameFaceSample],
    total_frames: usize,
    fps: f64,
    vid_w: u32,
    vid_h: u32,
    mode: TrackingMode,
    tracking_smoothness: i32,
    start_sec: f64,
    end_sec: f64,
) -> DynamicTrackingSchedule {
    let total_frames = total_frames.max(1);
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let vw = vid_w.max(1) as f64;
    let vh = vid_h.max(1) as f64;
    let dur = (total_frames as f64) / fps;
    let trans_dur = 0.50;

    let is_full_video = start_sec <= 0.0 && end_sec <= 0.0;
    let effective_start = if is_full_video {
        0.0
    } else {
        start_sec.max(0.0)
    };
    let mut effective_end = if is_full_video {
        dur
    } else {
        end_sec.min(dur)
    };
    if effective_end <= effective_start {
        effective_end = dur;
    }

    let default_cx = vw * 0.5;
    let default_cy = vh * 0.38;
    let default_ang = 0.0;

    let mut by_frame: Vec<Option<(f64, f64, f64)>> = vec![None; total_frames];
    let mut first_sample: Option<(f64, f64, f64)> = None;
    for s in samples {
        if s.frame_index < total_frames {
            let tuple = (s.cx_px, s.cy_px, s.angle_deg);
            if by_frame[s.frame_index].is_none() {
                by_frame[s.frame_index] = Some(tuple);
            }
            if first_sample.is_none() {
                first_sample = Some(tuple);
            }
        }
    }

    let mut filled_cx = Vec::with_capacity(total_frames);
    let mut filled_cy = Vec::with_capacity(total_frames);
    let mut filled_ang = Vec::with_capacity(total_frames);

    let (mut last_cx, mut last_cy, mut last_ang) =
        first_sample.unwrap_or((default_cx, default_cy, default_ang));
    for item in by_frame.iter().take(total_frames) {
        if let Some((cx, cy, ang)) = *item {
            last_cx = cx;
            last_cy = cy;
            last_ang = ang;
        }
        filled_cx.push(last_cx);
        filled_cy.push(last_cy);
        filled_ang.push(last_ang);
    }

    let smoothness_val = tracking_smoothness.clamp(1, 30) as f64;
    let sigma = match mode {
        TrackingMode::CinematicFluidGimbal => (smoothness_val * 0.45).max(3.0),
        TrackingMode::DynamicPunchReframe => (smoothness_val * 0.14).max(1.0),
        TrackingMode::AutoZoomFillVoids => (smoothness_val * 0.25).max(1.5),
        TrackingMode::EdgeClamping => (smoothness_val * 0.20).max(1.2),
    };
    let smooth_cx = gaussian_smooth_1d(&filled_cx, sigma);
    let smooth_cy = gaussian_smooth_1d(&filled_cy, sigma);
    let smooth_ang = gaussian_smooth_1d(&filled_ang, sigma);

    let start_f = ((effective_start * fps) as usize).min(total_frames);
    let end_f = ((effective_end * fps) as usize).min(total_frames);
    let (neutral_x, neutral_y, neutral_ang) = if end_f > start_f {
        let len = (end_f - start_f) as f64;
        (
            filled_cx[start_f..end_f].iter().sum::<f64>() / len,
            filled_cy[start_f..end_f].iter().sum::<f64>() / len,
            filled_ang[start_f..end_f].iter().sum::<f64>() / len,
        )
    } else {
        (default_cx, default_cy, 0.0)
    };

    let (gain, base_zoom, tilt_gain, max_tilt) = match mode {
        TrackingMode::CinematicFluidGimbal => (1.25, 1.34, 0.35, 2.5),
        TrackingMode::DynamicPunchReframe => (1.65, 1.44, 0.55, 3.5),
        TrackingMode::AutoZoomFillVoids => (1.0, 1.34, 0.65, 4.0),
        TrackingMode::EdgeClamping => (1.0, 1.22, 0.0, 0.0),
    };

    let mut points = Vec::with_capacity(total_frames);
    for f in 0..total_frames {
        let t = (f as f64) / fps;
        let alpha = if is_full_video {
            if t < trans_dur {
                let u = (t / trans_dur).clamp(0.0, 1.0);
                u * u * (3.0 - 2.0 * u)
            } else {
                1.0
            }
        } else if t < effective_start {
            if t >= effective_start - trans_dur {
                let u = ((t - (effective_start - trans_dur)) / trans_dur).clamp(0.0, 1.0);
                u * u * (3.0 - 2.0 * u)
            } else {
                0.0
            }
        } else if t <= effective_end {
            1.0
        } else if t <= effective_end + trans_dur {
            let u = (1.0 - (t - effective_end) / trans_dur).clamp(0.0, 1.0);
            u * u * (3.0 - 2.0 * u)
        } else {
            0.0
        };

        if alpha <= 0.0001 {
            points.push(DynamicTrackingPoint {
                zoom: 1.0,
                cx_px: vw * 0.5,
                cy_px: vh * 0.5,
                angle_deg: 0.0,
                alpha: 0.0,
            });
            continue;
        }

        let mut current_zoom = 1.0 + (base_zoom - 1.0) * alpha;
        let crop_h_base = vh / current_zoom;

        let amp_cx = neutral_x + gain * (smooth_cx[f] - neutral_x);
        let amp_cy = neutral_y + gain * (smooth_cy[f] - neutral_y);
        let amp_ang = (tilt_gain * (smooth_ang[f] - neutral_ang)).clamp(-max_tilt, max_tilt);

        let target_cx = amp_cx;
        let target_cy = amp_cy + 0.15 * crop_h_base;

        let mut cur_cx = vw * 0.5 + (target_cx - vw * 0.5) * alpha;
        let mut cur_cy = vh * 0.5 + (target_cy - vh * 0.5) * alpha;
        let cur_ang = amp_ang * alpha;

        if mode == TrackingMode::AutoZoomFillVoids {
            // DaVinci Planar-style Auto-Zoom Fill Voids: expand zoom dynamically so the rotated
            // viewport centered on the tracked face never exposes edge voids.
            let margin_x = cur_cx.min(vw - cur_cx).max(vw * 0.18);
            let margin_y = cur_cy.min(vh - cur_cy).max(vh * 0.18);
            let rad = cur_ang.to_radians();
            let c = rad.cos().abs();
            let s = rad.sin().abs();
            let req_zx = (0.5 * vw * c + 0.5 * vh * s) / margin_x;
            let req_zy = (0.5 * vw * s + 0.5 * vh * c) / margin_y;
            let fill_zoom = current_zoom.max(req_zx.max(req_zy)).min(1.85);
            current_zoom = 1.0 + (fill_zoom - 1.0) * alpha;
        }

        let crop_w = vw / current_zoom;
        let crop_h = vh / current_zoom;
        cur_cx = cur_cx.clamp(crop_w * 0.5, vw - crop_w * 0.5);
        cur_cy = cur_cy.clamp(crop_h * 0.5, vh - crop_h * 0.5);

        points.push(DynamicTrackingPoint {
            zoom: current_zoom,
            cx_px: cur_cx,
            cy_px: cur_cy,
            angle_deg: cur_ang,
            alpha,
        });
    }

    DynamicTrackingSchedule {
        fps,
        vid_w: vid_w.max(1),
        vid_h: vid_h.max(1),
        mode,
        points,
    }
}

/// Computes camera keyframes for a video using Continuous Dynamic Tracking (when enabled,
/// taking priority as in `backend_renderer.py`) or interval-based Auto-Zoom choreography.
pub fn compute_video_camera_keyframes(
    video_path: &std::path::Path,
    settings: &RenderSettings,
    det_cfg: &crate::face::FaceDetectorConfig,
    canvas_w: u32,
    canvas_h: u32,
) -> crate::error::Result<Vec<ZoomKeyframe>> {
    if !video_path.is_file() || (!settings.enable_dynamic_tracking && !settings.enable_auto_zoom) {
        return Ok(Vec::new());
    }

    if settings.enable_dynamic_tracking {
        let (vid_w, vid_h, fps, total_frames, samples) = crate::face::detect_dynamic_face_samples(
            video_path,
            det_cfg,
            settings.tracking_start_sec,
            settings.tracking_end_sec,
        )?;
        let sched = build_dynamic_tracking_schedule(
            &samples,
            total_frames,
            fps,
            vid_w,
            vid_h,
            settings.tracking_mode,
            settings.tracking_smoothness,
            settings.tracking_start_sec,
            settings.tracking_end_sec,
        );
        return Ok(sched.to_zoom_keyframes());
    }

    let (_, _, _, dur) = crate::face::probe_video_metadata(video_path, &det_cfg.ffprobe_bin)?;
    let dur = dur.max(1.0);
    let mut intervals = Vec::new();
    let step = 2.0_f64;
    let mut t = 0.0;
    let mut idx = 0usize;
    while t < dur {
        intervals.push(FaceInterval::new(
            idx,
            t,
            (t + step).min(dur),
            "",
            canvas_w,
            canvas_h,
        ));
        idx += 1;
        t += step;
    }
    crate::face::detect_face_centers_for_intervals(
        video_path,
        &mut intervals,
        det_cfg,
        canvas_w,
        canvas_h,
    )?;
    Ok(choreograph_auto_zoom(&mut intervals, settings, canvas_w, canvas_h).keyframes)
}
