use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

fn deserialize_opt_string_nonempty<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }))
}

fn deserialize_f64_or_string<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        serde_json::Value::String(s) => Ok(s.trim().parse::<f64>().unwrap_or(0.0)),
        _ => Ok(0.0),
    }
}

fn deserialize_u32_from_num_or_str<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Number(n) => Ok(n
            .as_u64()
            .map(|u| u as u32)
            .or_else(|| n.as_f64().map(|f| f.round().max(0.0) as u32))
            .unwrap_or(3)),
        serde_json::Value::String(s) => {
            if let Ok(parsed) = s.trim().parse::<f64>() {
                return Ok(parsed.round().max(1.0) as u32);
            }
            let lower = s.to_lowercase();
            if lower.contains("3rd") {
                Ok(3)
            } else if lower.contains("2nd") {
                Ok(2)
            } else if lower.contains("every caption") {
                Ok(1)
            } else {
                Ok(3)
            }
        }
        _ => Ok(3),
    }
}

fn deserialize_i32_or_float<'de, D>(deserializer: D) -> Result<i32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::Number(n) => Ok(n
            .as_i64()
            .map(|i| i as i32)
            .or_else(|| n.as_f64().map(|f| f.round() as i32))
            .unwrap_or(0)),
        serde_json::Value::String(s) => Ok(s
            .trim()
            .parse::<f64>()
            .map(|f| f.round() as i32)
            .unwrap_or(0)),
        _ => Ok(0),
    }
}

/// Speech-to-text transcription backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranscriptionBackend {
    #[default]
    LocalWhisper,
    GeminiTranscribe1,
}

impl TranscriptionBackend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalWhisper => "Local Whisper (Offline)",
            Self::GeminiTranscribe1 => "Gemini Transcribe 1 (BYOK · 93 Languages)",
        }
    }
}

impl fmt::Display for TranscriptionBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TranscriptionBackend {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("gemini") || lower.contains("transcribe 1") {
            Ok(Self::GeminiTranscribe1)
        } else {
            Ok(Self::LocalWhisper)
        }
    }
}

impl Serialize for TranscriptionBackend {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TranscriptionBackend {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Output render destination mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputMode {
    #[default]
    BurnIn,
    GreenScreenMatte,
    TransparentMov,
}

impl OutputMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BurnIn => "Burn directly into original video",
            Self::GreenScreenMatte => "Green Screen Matte (Only Captions on #00FF00)",
            Self::TransparentMov => "Export as Transparent MOV (Captions Only)",
        }
    }

    pub fn is_burn_in(&self) -> bool {
        matches!(self, Self::BurnIn)
    }
}

impl fmt::Display for OutputMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OutputMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("burn") || lower.contains("hardsub") {
            Ok(Self::BurnIn)
        } else if lower.contains("transparent") || lower.contains("mov") {
            Ok(Self::TransparentMov)
        } else if lower.contains("green") || lower.contains("chroma") || lower.contains("matte") {
            Ok(Self::GreenScreenMatte)
        } else {
            Ok(Self::BurnIn)
        }
    }
}

impl Serialize for OutputMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for OutputMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// 3D LUT / color grading preset style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorGradeStyle {
    #[default]
    None,
    AutoCorrect,
    CinematicTealOrange,
    VibrantPop,
    MoodyBw,
    CustomUpload,
}

impl ColorGradeStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::AutoCorrect => "Auto-Correct",
            Self::CinematicTealOrange => "Cinematic Teal & Orange",
            Self::VibrantPop => "Vibrant Pop",
            Self::MoodyBw => "Moody B&W",
            Self::CustomUpload => "Custom Upload (.cube)",
        }
    }
}

impl fmt::Display for ColorGradeStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ColorGradeStyle {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("teal") || lower.contains("orange") {
            Ok(Self::CinematicTealOrange)
        } else if lower.contains("vibrant") {
            Ok(Self::VibrantPop)
        } else if lower.contains("moody") || lower.contains("b&w") || lower.contains("bw") {
            Ok(Self::MoodyBw)
        } else if lower.contains("auto") {
            Ok(Self::AutoCorrect)
        } else if lower.contains("custom") || lower.contains(".cube") {
            Ok(Self::CustomUpload)
        } else {
            Ok(Self::None)
        }
    }
}

impl Serialize for ColorGradeStyle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ColorGradeStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Continuous dynamic face tracking strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackingMode {
    CinematicFluidGimbal,
    DynamicPunchReframe,
    #[default]
    AutoZoomFillVoids,
    EdgeClamping,
}

impl TrackingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CinematicFluidGimbal => "Cinematic Fluid Gimbal (Pro Steadicam)",
            Self::DynamicPunchReframe => "Dynamic Punch & Reframe",
            Self::AutoZoomFillVoids => "Auto-Zoom to Fill Voids (Method B)",
            Self::EdgeClamping => "Edge Clamping (Method A)",
        }
    }
}

impl fmt::Display for TrackingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TrackingMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("gimbal") || lower.contains("steadicam") {
            Ok(Self::CinematicFluidGimbal)
        } else if lower.contains("punch") || lower.contains("reframe") {
            Ok(Self::DynamicPunchReframe)
        } else if lower.contains("edge") || lower.contains("method a") {
            Ok(Self::EdgeClamping)
        } else {
            Ok(Self::AutoZoomFillVoids)
        }
    }
}

impl Serialize for TrackingMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TrackingMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Text entrance animation preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAnimationStyle {
    #[default]
    ClassicWipe,
    FadeInBlur,
    Slide,
}

impl TextAnimationStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ClassicWipe => "Classic Wipe (Default)",
            Self::FadeInBlur => "Fade-in Blur",
            Self::Slide => "Slide",
        }
    }
}

impl fmt::Display for TextAnimationStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TextAnimationStyle {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("fade") || lower.contains("blur") {
            Ok(Self::FadeInBlur)
        } else if lower.contains("slide") {
            Ok(Self::Slide)
        } else {
            Ok(Self::ClassicWipe)
        }
    }
}

impl Serialize for TextAnimationStyle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TextAnimationStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Caption line wrapping / stacking mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinesMode {
    #[default]
    Auto,
    SingleLine,
    TwoLines,
}

impl LinesMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "Auto (Wrap if needed)",
            Self::SingleLine => "Single Line Forced",
            Self::TwoLines => "Two Lines Forced",
        }
    }

    pub fn is_single_line(&self) -> bool {
        matches!(self, Self::SingleLine)
    }
}

impl fmt::Display for LinesMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LinesMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("single") || lower.contains("1 line") || lower.trim() == "1" {
            Ok(Self::SingleLine)
        } else if lower.contains("two") || lower.contains("2 line") || lower.trim() == "2" {
            Ok(Self::TwoLines)
        } else {
            Ok(Self::Auto)
        }
    }
}

impl Serialize for LinesMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LinesMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(1) => Ok(Self::SingleLine),
                Some(2) => Ok(Self::TwoLines),
                _ => Ok(Self::Auto),
            },
            serde_json::Value::String(s) => Ok(Self::from_str(&s).unwrap_or_default()),
            _ => Ok(Self::Auto),
        }
    }
}

/// Multi-font mode between top and bottom lines or chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MultiFontMode {
    #[default]
    SinglePrimary,
    DualAlternating,
    DualRandom,
    ChunkWiseAlternation,
    LineWiseContrast,
}

impl MultiFontMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SinglePrimary => "Single Primary Font",
            Self::DualAlternating => "Dual Fonts (Alternating)",
            Self::DualRandom => "Dual Fonts (Random)",
            Self::ChunkWiseAlternation => "Chunk-Wise Alternation",
            Self::LineWiseContrast => "Line-Wise Contrast",
        }
    }
}

impl fmt::Display for MultiFontMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MultiFontMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("chunk") {
            Ok(Self::ChunkWiseAlternation)
        } else if lower.contains("line-wise") || lower.contains("line wise") {
            Ok(Self::LineWiseContrast)
        } else if lower.contains("random") {
            Ok(Self::DualRandom)
        } else if lower.contains("dual") || lower.contains("alternating") {
            Ok(Self::DualAlternating)
        } else {
            Ok(Self::SinglePrimary)
        }
    }
}

impl Serialize for MultiFontMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for MultiFontMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::Bool(b) => Ok(if b {
                Self::DualAlternating
            } else {
                Self::SinglePrimary
            }),
            serde_json::Value::String(s) => Ok(Self::from_str(&s).unwrap_or_default()),
            _ => Ok(Self::SinglePrimary),
        }
    }
}

/// Specular 3D gloss & shadow application scope across top and bottom caption lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sheen3dScope {
    #[default]
    BothLines,
    TopLineOnly,
    BottomLineOnly,
    Disabled,
}

impl Sheen3dScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BothLines => "Both Lines (Top + Bottom - Default)",
            Self::TopLineOnly => "Top Line Only (Upper Line)",
            Self::BottomLineOnly => "Bottom Line Only (Lower Line)",
            Self::Disabled => "Disabled (Flat 2D Typography)",
        }
    }

    pub fn applies_to_top(&self) -> bool {
        matches!(self, Self::BothLines | Self::TopLineOnly)
    }

    pub fn applies_to_bottom(&self) -> bool {
        matches!(self, Self::BothLines | Self::BottomLineOnly)
    }
}

impl fmt::Display for Sheen3dScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Sheen3dScope {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("disabled") || lower.contains("flat") {
            Ok(Self::Disabled)
        } else if lower.contains("top") && !lower.contains("both") && !lower.contains("bottom") {
            Ok(Self::TopLineOnly)
        } else if lower.contains("bottom") && !lower.contains("both") && !lower.contains("top") {
            Ok(Self::BottomLineOnly)
        } else {
            Ok(Self::BothLines)
        }
    }
}

impl Serialize for Sheen3dScope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Sheen3dScope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::Number(n) => {
                if n.as_f64().unwrap_or(0.0) <= 0.0 {
                    Ok(Self::Disabled)
                } else {
                    Ok(Self::BothLines)
                }
            }
            serde_json::Value::String(s) => Ok(Self::from_str(&s).unwrap_or_default()),
            _ => Ok(Self::BothLines),
        }
    }
}

/// Vertical baseline anchor for caption placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalAlignment {
    #[default]
    Center,
    Bottom,
    Top,
    UpperThird,
    BottomThird,
    BottomEdge,
}

impl VerticalAlignment {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Center => "Center",
            Self::Bottom => "Bottom",
            Self::Top => "Top",
            Self::UpperThird => "Upper Third",
            Self::BottomThird => "Bottom-Third",
            Self::BottomEdge => "Bottom Edge",
        }
    }

    /// Fractional height ratio matching Python `backend_renderer.py`.
    pub fn base_y_ratio(&self) -> f64 {
        match self {
            Self::Center => 0.50,
            Self::UpperThird | Self::Top => 0.28,
            Self::BottomEdge => 0.82,
            Self::Bottom | Self::BottomThird => 0.60,
        }
    }
}

impl fmt::Display for VerticalAlignment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for VerticalAlignment {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("center") {
            Ok(Self::Center)
        } else if lower.contains("upper third") {
            Ok(Self::UpperThird)
        } else if lower.contains("top") {
            Ok(Self::Top)
        } else if lower.contains("bottom edge") {
            Ok(Self::BottomEdge)
        } else if lower.contains("bottom-third") || lower.contains("lower third") {
            Ok(Self::BottomThird)
        } else if lower.contains("bottom") {
            Ok(Self::Bottom)
        } else {
            Ok(Self::Center)
        }
    }
}

impl Serialize for VerticalAlignment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for VerticalAlignment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Output canvas aspect ratio for audio-only or green-screen renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioAspectRatio {
    #[default]
    Portrait9x16,
    Landscape16x9,
    Square1x1,
}

impl AudioAspectRatio {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Portrait9x16 => "9:16 (TikTok/Reels)",
            Self::Landscape16x9 => "16:9 (YouTube)",
            Self::Square1x1 => "1:1 (Square)",
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Portrait9x16 => (1080, 1920),
            Self::Landscape16x9 => (1920, 1080),
            Self::Square1x1 => (1080, 1080),
        }
    }
}

impl fmt::Display for AudioAspectRatio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AudioAspectRatio {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("16:9") || lower.contains("landscape") || lower.contains("horizontal") {
            Ok(Self::Landscape16x9)
        } else if lower.contains("1:1") || lower.contains("square") {
            Ok(Self::Square1x1)
        } else {
            Ok(Self::Portrait9x16)
        }
    }
}

impl Serialize for AudioAspectRatio {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AudioAspectRatio {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// When SFX pop-up cues are triggered during caption rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SfxTriggerMode {
    #[default]
    EveryChunk,
    EverySecondChunk,
    EveryWord,
}

impl SfxTriggerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EveryChunk => "Every New Caption Chunk (Every 2-4 Words)",
            Self::EverySecondChunk => "Every 2nd Chunk (More Reserved / Occasional)",
            Self::EveryWord => "Every Single Word Pop-Up (High Energy / Fast Paced)",
        }
    }
}

impl fmt::Display for SfxTriggerMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SfxTriggerMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("every single word") || lower.contains("every word") {
            Ok(Self::EveryWord)
        } else if lower.contains("2nd") || lower.contains("second") {
            Ok(Self::EverySecondChunk)
        } else {
            Ok(Self::EveryChunk)
        }
    }
}

impl Serialize for SfxTriggerMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SfxTriggerMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Audio SFX configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SfxConfig {
    #[serde(rename = "enable_sfx")]
    pub enabled: bool,

    #[serde(
        rename = "sfx_preset_dropdown",
        alias = "sfx_preset_choice",
        alias = "sfx_preset"
    )]
    pub preset: String,

    #[serde(
        rename = "sfx_upload_file",
        deserialize_with = "deserialize_opt_string_nonempty"
    )]
    pub upload_file: Option<String>,

    #[serde(rename = "sfx_volume_slider", alias = "sfx_volume")]
    pub volume: f64,

    #[serde(rename = "sfx_trigger_mode")]
    pub trigger_mode: SfxTriggerMode,

    #[serde(rename = "sfx_cooldown_slider", alias = "sfx_cooldown")]
    pub cooldown: f64,
}

impl Default for SfxConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: "Mixkit Modern Technology Select (Default - 0.5s Clean Click)".to_string(),
            upload_file: None,
            volume: 0.30,
            trigger_mode: SfxTriggerMode::EveryChunk,
            cooldown: 0.35,
        }
    }
}

/// Per-word rotoscope placement override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotoscopeWordMode {
    #[default]
    Normal,
    BehindSpeaker,
    InFrontOfSpeaker,
    OutlineOverSubject,
    Deleted,
}

impl RotoscopeWordMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "Normal (Default)",
            Self::BehindSpeaker => "Text Behind Speaker (Masked - Layer 2)",
            Self::InFrontOfSpeaker => "Text In Front of Speaker (Unmasked - Layer 4)",
            Self::OutlineOverSubject => "Outline Over Subject (Masking Effect)",
            Self::Deleted => "[DELETED] (Remove Word from Video)",
        }
    }
}

impl fmt::Display for RotoscopeWordMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RotoscopeWordMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("deleted") {
            Ok(Self::Deleted)
        } else if lower.contains("behind") {
            Ok(Self::BehindSpeaker)
        } else if lower.contains("in front") {
            Ok(Self::InFrontOfSpeaker)
        } else if lower.contains("outline") {
            Ok(Self::OutlineOverSubject)
        } else {
            Ok(Self::Normal)
        }
    }
}

impl Serialize for RotoscopeWordMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for RotoscopeWordMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

/// Easing curve used by auto-zoom camera transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ZoomEasing {
    #[default]
    QuinticSmootherstep,
    CosineEaseInOut,
    CubicEaseOut,
    Linear,
    Instant,
}

impl ZoomEasing {
    pub fn from_transition_style(style: &str) -> (f64, Self) {
        let lower = style.to_lowercase();
        if lower.contains("lush s-curve")
            || lower.contains("ease-in-out")
            || lower.contains("smooth cinematic")
        {
            (0.60, Self::QuinticSmootherstep)
        } else if lower.contains("standard cinematic") || lower.contains("0.35s") {
            (0.35, Self::CosineEaseInOut)
        } else if lower.contains("fast snappy") || lower.contains("0.20s") {
            (0.20, Self::CubicEaseOut)
        } else {
            (0.0, Self::Instant)
        }
    }

    pub fn eval(&self, x: f64) -> f64 {
        let u = x.clamp(0.0, 1.0);
        match self {
            Self::QuinticSmootherstep => u * u * u * (u * (u * 6.0 - 15.0) + 10.0),
            Self::CosineEaseInOut => 0.5 * (1.0 - (std::f64::consts::PI * u).cos()),
            Self::CubicEaseOut => 1.0 - (1.0 - u).powi(3),
            Self::Linear => u,
            Self::Instant => 1.0,
        }
    }
}

/// Camera zoom / face-tracking keyframe in normalized `[0.0, 1.0]` frame coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoomKeyframe {
    pub time: f64,
    pub end_time: Option<f64>,
    pub scale: f64,
    pub center_x: f64,
    pub center_y: f64,
    #[serde(default)]
    pub angle_deg: f64,
    pub is_zoomed: bool,
    pub easing: ZoomEasing,
}

impl Default for ZoomKeyframe {
    fn default() -> Self {
        Self {
            time: 0.0,
            end_time: None,
            scale: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            angle_deg: 0.0,
            is_zoomed: false,
            easing: ZoomEasing::QuinticSmootherstep,
        }
    }
}

impl ZoomKeyframe {
    pub fn from_pixels(
        time: f64,
        scale: f64,
        px_x: f64,
        px_y: f64,
        width: u32,
        height: u32,
    ) -> Self {
        let w = (width.max(1)) as f64;
        let h = (height.max(1)) as f64;
        Self {
            time,
            end_time: None,
            scale,
            center_x: (px_x / w).clamp(0.0, 1.0),
            center_y: (px_y / h).clamp(0.0, 1.0),
            angle_deg: 0.0,
            is_zoomed: scale > 1.001,
            easing: ZoomEasing::QuinticSmootherstep,
        }
    }

    pub fn center_px(&self, width: u32, height: u32) -> (f64, f64) {
        (
            self.center_x * (width.max(1) as f64),
            self.center_y * (height.max(1) as f64),
        )
    }
}

/// Word-level transcript timing item emitted by Whisper or edited in the Word Editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordTimestamp {
    #[serde(alias = "idx", alias = "id")]
    pub index: usize,
    #[serde(alias = "word")]
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub confidence: Option<f64>,
}

impl Default for WordTimestamp {
    fn default() -> Self {
        Self {
            index: 0,
            text: String::new(),
            start: 0.0,
            end: 0.0,
            confidence: None,
        }
    }
}

impl WordTimestamp {
    pub fn new(index: usize, text: impl Into<String>, start: f64, end: f64) -> Self {
        Self {
            index,
            text: text.into(),
            start,
            end,
            confidence: None,
        }
    }
}

/// Per-word style/position/text override from the interactive Word Editor or MCP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordOverride {
    pub word_index: usize,
    pub text_override: Option<String>,
    pub font_override: Option<String>,
    pub color_override: Option<String>,
    pub x_nudge: f64,
    pub y_nudge: f64,
    pub rotoscope_override: RotoscopeWordMode,
}

impl Default for WordOverride {
    fn default() -> Self {
        Self {
            word_index: 0,
            text_override: None,
            font_override: None,
            color_override: None,
            x_nudge: 0.0,
            y_nudge: 0.0,
            rotoscope_override: RotoscopeWordMode::Normal,
        }
    }
}

impl WordOverride {
    /// Parses either a single `#RRGGBB` hex string or a 3-stop `"#TOP|#MID|#BOT"` string.
    pub fn parse_color_stops(color_override: &str) -> Option<(String, String, String)> {
        let trimmed = color_override.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("none")
            || trimmed.eq_ignore_ascii_case("default")
        {
            return None;
        }
        if trimmed.contains('|') {
            let parts: Vec<&str> = trimmed.split('|').map(|s| s.trim()).collect();
            if parts.len() >= 3 {
                return Some((
                    parts[0].to_string(),
                    parts[1].to_string(),
                    parts[2].to_string(),
                ));
            }
            if !parts.is_empty() && parts[0].starts_with('#') {
                return Some((
                    parts[0].to_string(),
                    parts[0].to_string(),
                    parts[0].to_string(),
                ));
            }
        } else if trimmed.starts_with('#') {
            return Some((
                trimmed.to_string(),
                trimmed.to_string(),
                trimmed.to_string(),
            ));
        }
        None
    }

    pub fn is_valid_font_override(font: &str) -> bool {
        let t = font.trim();
        !t.is_empty()
            && !t.eq_ignore_ascii_case("none")
            && !t.eq_ignore_ascii_case("default")
            && !t.starts_with("None (Use Primary")
    }
}

/// One formatted line (Top or Bottom) within a `CaptionChunk`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CaptionLine {
    pub text: String,
    pub words: Vec<WordTimestamp>,
    pub font_override: Option<String>,
    pub color_override: Option<(String, String, String)>,
    pub x_nudge: f64,
    pub y_nudge: f64,
    pub rotoscope_override: RotoscopeWordMode,
}

/// A rendered caption block spanning 1 or 2 stacked lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CaptionChunk {
    pub chunk_index: usize,
    pub start: f64,
    pub end: f64,
    pub words: Vec<WordTimestamp>,
    pub top_line: CaptionLine,
    pub bottom_line: Option<CaptionLine>,
    pub raw_text: String,
    pub preset_index: usize,
    pub resolved_style: Option<Box<RenderSettings>>,
}

impl CaptionChunk {
    pub fn duration(&self) -> f64 {
        let d = self.end - self.start;
        if d > 0.0 {
            d
        } else {
            0.1
        }
    }
}

/// Timed motion-graphic overlay cue powered by `/cinetic` + `haute-motion-director`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionCue {
    pub id: String,
    pub preset: String,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub placement: RotoscopeWordMode,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub x_offset: i32,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub y_offset: i32,
    pub scale: f64,
    pub motion_blur: bool,
    pub props: serde_json::Value,
}

impl Default for MotionCue {
    fn default() -> Self {
        Self {
            id: "cue_1".to_string(),
            preset: "editorial_lower_third".to_string(),
            start_sec: 0.5,
            duration_sec: 3.0,
            placement: RotoscopeWordMode::InFrontOfSpeaker,
            x_offset: 0,
            y_offset: 0,
            scale: 1.0,
            motion_blur: true,
            props: serde_json::json!({
                "title": "Alex Rivera",
                "subtitle": "Product Architect",
                "accent": "#E5DFC5",
                "surface": "#141413",
                "textColor": "#FBFBF9"
            }),
        }
    }
}

/// Complete studio configuration & render settings matching ZetaCap's `.zeta` / `.json` schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderSettings {
    // --- Media Sources ---
    #[serde(default, deserialize_with = "deserialize_opt_string_nonempty")]
    pub input_video: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_string_nonempty")]
    pub input_audio: Option<String>,
    #[serde(alias = "audio_aspect_ratio")]
    pub audio_aspect: AudioAspectRatio,
    pub accuracy_level: String,
    #[serde(rename = "output_mode_dropdown", alias = "output_mode")]
    pub output_mode: OutputMode,

    // --- Typography ---
    #[serde(
        rename = "font_preset_dropdown",
        alias = "font_preset",
        alias = "font_preset_choice"
    )]
    pub font_preset: String,
    #[serde(
        alias = "font_file",
        deserialize_with = "deserialize_opt_string_nonempty"
    )]
    pub font_upload: Option<String>,
    pub multi_font_mode: MultiFontMode,
    #[serde(alias = "font_preset_2")]
    pub font_preset_choice_2: String,
    #[serde(default, deserialize_with = "deserialize_opt_string_nonempty")]
    pub font_file_2: Option<String>,
    #[serde(
        rename = "font_size_slider",
        alias = "font_size",
        deserialize_with = "deserialize_i32_or_float"
    )]
    pub font_size: i32,
    #[serde(
        rename = "bottom_font_size_slider",
        alias = "bottom_font_size",
        deserialize_with = "deserialize_i32_or_float"
    )]
    pub bottom_font_size: i32,

    // --- Chunking & Layout ---
    #[serde(rename = "max_words_slider", alias = "max_words_per_chunk")]
    pub max_words_per_chunk: usize,
    #[serde(rename = "max_chars_slider", alias = "max_chars_per_line")]
    pub max_chars_per_line: usize,
    #[serde(
        rename = "lines_mode_dropdown",
        alias = "lines_mode",
        alias = "lines_per_caption"
    )]
    pub lines_mode: LinesMode,
    pub line_spacing_scale: f64,
    pub vertical_alignment: VerticalAlignment,
    pub text_animation_style: TextAnimationStyle,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub pos_offset_x: i32,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub pos_offset_y: i32,
    pub random_brush_highlights: bool,

    // --- 3D Plastic, Specular Sheen, Glow & Color ---
    pub show_shadow: bool,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub shadow_depth: i32,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub shadow_step_x: i32,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub shadow_step_y: i32,
    pub sheen_3d_scope: Sheen3dScope,
    pub gloss_intensity: f64,
    #[serde(alias = "t1_top_hex")]
    pub t1_top: String,
    #[serde(alias = "t1_mid_hex")]
    pub t1_mid: String,
    #[serde(alias = "t1_bot_hex")]
    pub t1_bot: String,
    #[serde(alias = "t1_shadow_hex")]
    pub t1_shadow: String,
    #[serde(alias = "t2_top_hex")]
    pub t2_top: String,
    #[serde(alias = "t2_mid_hex")]
    pub t2_mid: String,
    #[serde(alias = "t2_bot_hex")]
    pub t2_bot: String,
    #[serde(alias = "t2_shadow_hex")]
    pub t2_shadow: String,
    pub show_glow: bool,
    #[serde(alias = "t1_glow_hex")]
    pub t1_glow: String,
    #[serde(alias = "t2_glow_hex")]
    pub t2_glow: String,
    pub glow_strength: f64,
    pub bg_box_enable: bool,
    pub bg_box_color: String,

    // --- Color Grading ---
    pub color_grade_style: ColorGradeStyle,
    #[serde(default, deserialize_with = "deserialize_opt_string_nonempty")]
    pub custom_lut_path: Option<String>,

    // --- AI Auto-Zoom & Dynamic Face Tracking ---
    pub enable_auto_zoom: bool,
    pub zoom_factor: f64,
    #[serde(deserialize_with = "deserialize_u32_from_num_or_str")]
    pub zoom_frequency: u32,
    pub zoom_transition_style: String,
    pub face_detector_model: String,
    #[serde(rename = "min_cooldown_slider", alias = "min_cooldown")]
    pub min_cooldown: f64,
    #[serde(rename = "zoom_hold_slider", alias = "zoom_hold")]
    pub zoom_hold: f64,
    pub enable_dynamic_tracking: bool,
    pub tracking_mode: TrackingMode,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub tracking_smoothness: i32,
    #[serde(deserialize_with = "deserialize_f64_or_string")]
    pub tracking_start_sec: f64,
    #[serde(deserialize_with = "deserialize_f64_or_string")]
    pub tracking_end_sec: f64,

    // --- Audio SFX ---
    #[serde(flatten)]
    pub sfx: SfxConfig,

    // --- Rotoscope & 3D Parallax ---
    pub rotoscope_enable: bool,
    pub enable_3d_parallax: bool,
    pub rotoscope_style: String,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub rotoscope_outline_width: i32,
    pub custom_roto_text: String,
    pub custom_roto_font: String,
    #[serde(default, deserialize_with = "deserialize_opt_string_nonempty")]
    pub custom_roto_font_file: Option<String>,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub custom_roto_font_size: i32,
    pub custom_roto_color: String,
    pub custom_roto_show_glow: bool,
    pub custom_roto_glow_color: String,
    pub custom_roto_glow_strength: f64,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub custom_roto_pos_x: i32,
    #[serde(deserialize_with = "deserialize_i32_or_float")]
    pub custom_roto_pos_y: i32,
    pub rotoscope_start_sec: f64,
    pub rotoscope_end_sec: f64,
    pub rotoscope_downsample: String,

    // --- Multi-Preset Choreography ---
    pub multi_preset_mode: String,
    pub multi_preset_pool: Vec<String>,
    pub multi_preset_lock_alignment: bool,
    pub multi_preset_unified_zoom: bool,

    // --- Motion Graphics Cues (/cinetic + haute-motion-director) ---
    #[serde(default)]
    pub motion_cues: Vec<MotionCue>,

    // --- Cloud BYOK Transcription ---
    #[serde(default)]
    pub transcription_backend: TranscriptionBackend,
    #[serde(default)]
    pub custom_vocabulary: Vec<String>,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            input_video: None,
            input_audio: None,
            audio_aspect: AudioAspectRatio::Portrait9x16,
            accuracy_level: "Fast (Default)".to_string(),
            output_mode: OutputMode::BurnIn,

            font_preset: "Poppins Bold".to_string(),
            font_upload: None,
            multi_font_mode: MultiFontMode::SinglePrimary,
            font_preset_choice_2: "Poppins Bold".to_string(),
            font_file_2: None,
            font_size: 145,
            bottom_font_size: 145,

            max_words_per_chunk: 2,
            max_chars_per_line: 28,
            lines_mode: LinesMode::Auto,
            line_spacing_scale: 0.82,
            vertical_alignment: VerticalAlignment::Center,
            text_animation_style: TextAnimationStyle::ClassicWipe,
            pos_offset_x: 0,
            pos_offset_y: 0,
            random_brush_highlights: false,

            show_shadow: true,
            shadow_depth: 3,
            shadow_step_x: 1,
            shadow_step_y: 1,
            sheen_3d_scope: Sheen3dScope::BothLines,
            gloss_intensity: 0.7,
            t1_top: "#FFBD59".to_string(),
            t1_mid: "#FF7300".to_string(),
            t1_bot: "#E53900".to_string(),
            t1_shadow: "#3D1400".to_string(),
            t2_top: "#FFFFFF".to_string(),
            t2_mid: "#FFFFFF".to_string(),
            t2_bot: "#E2E8F0".to_string(),
            t2_shadow: "#222225".to_string(),
            show_glow: true,
            t1_glow: "#FF7300".to_string(),
            t2_glow: "#222225".to_string(),
            glow_strength: 1.0,
            bg_box_enable: false,
            bg_box_color: "#F5F2DA".to_string(),

            color_grade_style: ColorGradeStyle::None,
            custom_lut_path: None,

            enable_auto_zoom: false,
            zoom_factor: 1.18,
            zoom_frequency: 3,
            zoom_transition_style: "🌊 Lush S-Curve Cinematic Glide".to_string(),
            face_detector_model: "YuNet Deep Neural Network".to_string(),
            min_cooldown: 6.0,
            zoom_hold: 4.0,
            enable_dynamic_tracking: false,
            tracking_mode: TrackingMode::AutoZoomFillVoids,
            tracking_smoothness: 15,
            tracking_start_sec: 0.0,
            tracking_end_sec: 0.0,

            sfx: SfxConfig::default(),

            rotoscope_enable: false,
            enable_3d_parallax: false,
            rotoscope_style: "Text Behind Speaker (Standard Full Rotoscope - Default)".to_string(),
            rotoscope_outline_width: 3,
            custom_roto_text: "CUSTOM TEXT".to_string(),
            custom_roto_font: "Poppins Bold".to_string(),
            custom_roto_font_file: None,
            custom_roto_font_size: 150,
            custom_roto_color: "#FFFFFF".to_string(),
            custom_roto_show_glow: false,
            custom_roto_glow_color: "#FF7300".to_string(),
            custom_roto_glow_strength: 1.0,
            custom_roto_pos_x: 0,
            custom_roto_pos_y: 0,
            rotoscope_start_sec: 0.0,
            rotoscope_end_sec: 5.0,
            rotoscope_downsample: "0.25 (Fastest / Recommended - 60 FPS)".to_string(),

            multi_preset_mode: "Single Preset (Disabled)".to_string(),
            multi_preset_pool: Vec::new(),
            multi_preset_lock_alignment: true,
            multi_preset_unified_zoom: true,
            motion_cues: Vec::new(),
            transcription_backend: TranscriptionBackend::LocalWhisper,
            custom_vocabulary: Vec::new(),
        }
    }
}

impl RenderSettings {
    /// Returns the Whisper model size identifier (`"tiny"` or `"small"`).
    pub fn whisper_model_size(&self) -> &'static str {
        if self.accuracy_level.to_lowercase().contains("fast") {
            "tiny"
        } else {
            "small"
        }
    }

    /// Parses the rotoscope downsample ratio string into a float (`0.5`, `0.25`, or `0.125`).
    pub fn rotoscope_downsample_ratio(&self) -> f32 {
        if self.rotoscope_downsample.contains("0.50") {
            0.50
        } else if self.rotoscope_downsample.contains("0.125") {
            0.125
        } else {
            0.25
        }
    }

    /// Returns whether the selected face detector model prefers YuNet ONNX.
    pub fn prefers_yunet(&self) -> bool {
        self.face_detector_model.to_lowercase().contains("yunet")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_settings_json_roundtrip_with_flattened_sfx() {
        let mut settings = RenderSettings::default();
        settings.font_preset = "Fraunces".to_string();
        settings.sfx.enabled = false;
        settings.sfx.volume = 0.75;
        settings.sfx.trigger_mode = SfxTriggerMode::EveryWord;
        settings.sfx.upload_file = Some("click.wav".to_string());

        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"enable_sfx\":false"));
        assert!(json.contains("\"sfx_volume_slider\":0.75"));

        let decoded: RenderSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, settings);
    }

    #[test]
    fn test_empty_strings_deserialize_to_none() {
        let raw = serde_json::json!({
            "input_video": "",
            "font_upload": "   ",
            "sfx_upload_file": "",
            "custom_lut_path": ""
        });
        let decoded: RenderSettings = serde_json::from_value(raw).unwrap();
        assert_eq!(decoded.input_video, None);
        assert_eq!(decoded.font_upload, None);
        assert_eq!(decoded.sfx.upload_file, None);
        assert_eq!(decoded.custom_lut_path, None);
    }

    #[test]
    fn test_settings_helpers() {
        let mut settings = RenderSettings::default();
        assert_eq!(settings.whisper_model_size(), "tiny");
        settings.accuracy_level = "High Accuracy (Requires Background Download)".to_string();
        assert_eq!(settings.whisper_model_size(), "small");

        assert!((settings.rotoscope_downsample_ratio() - 0.25).abs() < 1e-6);
        settings.rotoscope_downsample = "0.50 (Medium)".to_string();
        assert!((settings.rotoscope_downsample_ratio() - 0.50).abs() < 1e-6);
        settings.rotoscope_downsample = "0.125 (Ultra Fast)".to_string();
        assert!((settings.rotoscope_downsample_ratio() - 0.125).abs() < 1e-6);
    }

    #[test]
    fn test_motion_cues_roundtrip_and_default() {
        let mut settings = RenderSettings::default();
        assert!(settings.motion_cues.is_empty());
        settings.motion_cues.push(MotionCue::default());
        let json = serde_json::to_string(&settings).unwrap();
        let decoded: RenderSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.motion_cues.len(), 1);
        assert_eq!(decoded.motion_cues[0].preset, "editorial_lower_third");
    }
}
