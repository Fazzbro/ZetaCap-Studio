use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Built-in font names matching `project/core/config.py` and root bundled typefaces.
pub const BUILTIN_FONTS: &[&str] = &[
    "Poppins Bold",
    "Sans-Serif Bold",
    "Helvetica Bold",
    "Helvetica Oblique",
    "SF Pro Display",
    "Fraunces",
    "Poppins Medium",
    "Mojangles",
];

/// Global ZetaCap Studio configuration persisted at `~/.zetacap/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(rename = "OPENCV_MODEL_DIR", alias = "opencv_model_dir")]
    pub opencv_model_dir: PathBuf,

    #[serde(rename = "WHISPER_MODEL_DIR", alias = "whisper_model_dir")]
    pub whisper_model_dir: PathBuf,

    #[serde(rename = "OUTPUT_DIR", alias = "output_dir")]
    pub output_dir: PathBuf,

    #[serde(rename = "USER_FONTS_DIR", alias = "user_fonts_dir")]
    pub user_fonts_dir: PathBuf,

    #[serde(rename = "PRESETS_DIR", alias = "presets_dir")]
    pub presets_dir: PathBuf,

    #[serde(rename = "TRANSITION_VIDEO_PATH", alias = "transition_video_path")]
    pub transition_video_path: PathBuf,

    #[serde(rename = "GEMINI_API_KEY", alias = "gemini_api_key", default)]
    pub gemini_api_key: Option<String>,
}

fn home_dir_fallback() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn documents_dir_fallback() -> PathBuf {
    dirs::document_dir().unwrap_or_else(|| home_dir_fallback().join("Documents"))
}

fn find_existing_path(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.exists()).cloned()
}

fn default_ai_model_dir(kind: &str) -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ai_models").join(kind));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("ai_models").join(kind));
        if let Some(parent) = cwd.parent() {
            candidates.push(parent.join("ai_models").join(kind));
        }
    }
    let home_default = home_dir_fallback()
        .join(".zetacap")
        .join("ai_models")
        .join(kind);
    candidates.push(home_default.clone());

    #[cfg(target_os = "windows")]
    {
        let legacy_d = PathBuf::from(format!(r"D:\ai_models\{kind}"));
        if legacy_d.is_dir() {
            candidates.push(legacy_d);
        }
    }

    find_existing_path(&candidates).unwrap_or(home_default)
}

fn default_presets_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("presets"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("presets"));
        if let Some(p1) = cwd.parent() {
            candidates.push(p1.join("presets"));
            if let Some(p2) = p1.parent() {
                candidates.push(p2.join("presets"));
            }
        }
    }
    candidates.push(PathBuf::from(r"d:\Python_Projects\captions\presets"));
    find_existing_path(&candidates).unwrap_or_else(|| home_dir_fallback().join(".zetacap").join("presets"))
}

fn default_transition_video_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join("transition_landscape.mov"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("project").join("assets").join("transition_landscape.mov"));
        candidates.push(cwd.join("assets").join("transition_landscape.mov"));
        if let Some(p1) = cwd.parent() {
            candidates.push(p1.join("project").join("assets").join("transition_landscape.mov"));
        }
    }
    candidates.push(PathBuf::from(
        r"d:\Python_Projects\captions\project\assets\transition_landscape.mov",
    ));
    find_existing_path(&candidates)
        .unwrap_or_else(|| PathBuf::from("project/assets/transition_landscape.mov"))
}

impl Default for AppConfig {
    fn default() -> Self {
        let docs = documents_dir_fallback();
        Self {
            opencv_model_dir: default_ai_model_dir("opencv"),
            whisper_model_dir: default_ai_model_dir("whisper"),
            output_dir: docs.join("ZetaCap").join("Outputs"),
            user_fonts_dir: docs.join("ZetaCap").join("Fonts"),
            presets_dir: default_presets_dir(),
            transition_video_path: default_transition_video_path(),
            gemini_api_key: None,
        }
    }
}

impl AppConfig {
    /// Primary ZetaCap config directory (`~/.zetacap`).
    pub fn config_dir() -> PathBuf {
        home_dir_fallback().join(".zetacap")
    }

    /// Primary ZetaCap config file (`~/.zetacap/config.json`).
    pub fn default_config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    /// Legacy config file (`~/.tiny_word_editor_pro/config.json`).
    pub fn legacy_config_path() -> PathBuf {
        home_dir_fallback()
            .join(".tiny_word_editor_pro")
            .join("config.json")
    }

    /// Local runtime binaries directory (`~/.zetacap/bin`).
    pub fn bin_dir() -> PathBuf {
        Self::config_dir().join("bin")
    }

    /// Log directory (`~/.zetacap/logs`).
    pub fn logs_dir() -> PathBuf {
        Self::config_dir().join("logs")
    }

    /// Transcript cache directory (`~/Documents/ZetaCap/Transcripts`).
    pub fn transcripts_dir() -> PathBuf {
        documents_dir_fallback().join("ZetaCap").join("Transcripts")
    }

    /// Path to YuNet ONNX face detection model.
    pub fn yunet_model_path(&self) -> PathBuf {
        self.opencv_model_dir.join("face_detection_yunet_2023mar.onnx")
    }

    /// Path to OpenCV Haar cascade fallback face model.
    pub fn haar_model_path(&self) -> PathBuf {
        self.opencv_model_dir
            .join("haarcascade_frontalface_default.xml")
    }

    /// Loads config from `~/.zetacap/config.json` (falling back to legacy path or defaults).
    pub fn load() -> Self {
        let primary = Self::default_config_path();
        if primary.is_file() {
            if let Ok(cfg) = Self::load_from(&primary) {
                return cfg;
            }
        }
        let legacy = Self::legacy_config_path();
        if legacy.is_file() {
            if let Ok(cfg) = Self::load_from(&legacy) {
                return cfg;
            }
        }
        Self::default()
    }

    /// Loads config from an explicit JSON file, merging onto defaults for missing/empty keys.
    pub fn load_from(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let raw: serde_json::Value = serde_json::from_str(&content)?;
        let mut cfg = Self::default();

        if let Some(obj) = raw.as_object() {
            if let Some(v) = obj
                .get("OPENCV_MODEL_DIR")
                .or_else(|| obj.get("opencv_model_dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.opencv_model_dir = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("WHISPER_MODEL_DIR")
                .or_else(|| obj.get("whisper_model_dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.whisper_model_dir = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("OUTPUT_DIR")
                .or_else(|| obj.get("output_dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.output_dir = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("USER_FONTS_DIR")
                .or_else(|| obj.get("user_fonts_dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.user_fonts_dir = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("PRESETS_DIR")
                .or_else(|| obj.get("presets_dir"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.presets_dir = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("TRANSITION_VIDEO_PATH")
                .or_else(|| obj.get("transition_video_path"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.transition_video_path = PathBuf::from(v);
            }
            if let Some(v) = obj
                .get("GEMINI_API_KEY")
                .or_else(|| obj.get("gemini_api_key"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                cfg.gemini_api_key = Some(v.trim().to_string());
            }
        }

        Ok(cfg)
    }

    /// Saves config to `~/.zetacap/config.json`.
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::default_config_path())
    }

    /// Saves config to an explicit JSON file, creating parent directories if needed.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Ensures configured directories exist on disk.
    pub fn ensure_directories(&self) -> Result<()> {
        std::fs::create_dir_all(&self.opencv_model_dir)?;
        std::fs::create_dir_all(&self.whisper_model_dir)?;
        std::fs::create_dir_all(&self.output_dir)?;
        std::fs::create_dir_all(&self.user_fonts_dir)?;
        std::fs::create_dir_all(Self::config_dir())?;
        std::fs::create_dir_all(Self::bin_dir())?;
        Ok(())
    }

    /// Copies a custom `.ttf` / `.otf` / `.ttc` font file into `USER_FONTS_DIR` and returns its filename.
    pub fn install_user_font(&self, source_path: &Path) -> Result<String> {
        if !source_path.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Font file not found: {}", source_path.display()),
            )
            .into());
        }
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        if !(ext.eq_ignore_ascii_case("ttf")
            || ext.eq_ignore_ascii_case("otf")
            || ext.eq_ignore_ascii_case("ttc"))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Only .ttf, .otf, and .ttc font files are supported",
            )
            .into());
        }
        let file_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid font filename")
            })?
            .to_string();

        std::fs::create_dir_all(&self.user_fonts_dir)?;
        let dest = self.user_fonts_dir.join(&file_name);
        let same_file = std::fs::canonicalize(source_path).ok()
            == std::fs::canonicalize(&dest).ok()
            && dest.is_file();
        if !same_file {
            std::fs::copy(source_path, &dest)?;
        }
        Ok(file_name)
    }

    /// Discovers built-in fonts plus `.ttf`/`.otf`/`.ttc` files inside `USER_FONTS_DIR`.
    pub fn get_available_fonts(&self) -> Vec<String> {
        let mut fonts: Vec<String> = BUILTIN_FONTS.iter().map(|s| (*s).to_string()).collect();

        if self.user_fonts_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&self.user_fonts_dir) {
                let mut user_fonts = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                            if ext.eq_ignore_ascii_case("ttf")
                                || ext.eq_ignore_ascii_case("otf")
                                || ext.eq_ignore_ascii_case("ttc")
                            {
                                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                                    user_fonts.push(name.to_string());
                                }
                            }
                        }
                    }
                }
                user_fonts.sort();
                fonts.extend(user_fonts);
            }
        }

        fonts
    }

    /// Resolves a workspace/bundled asset relative path (e.g. `project/assets/luts/Vibrant_Pop.cube`).
    pub fn resolve_asset_path(&self, relative_path: &str) -> Option<PathBuf> {
        let direct = PathBuf::from(relative_path);
        if direct.exists() {
            return Some(direct);
        }

        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.to_path_buf());
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.clone());
            if let Some(p1) = cwd.parent() {
                roots.push(p1.to_path_buf());
                if let Some(p2) = p1.parent() {
                    roots.push(p2.to_path_buf());
                }
            }
        }
        if let Some(presets_parent) = self.presets_dir.parent() {
            roots.push(presets_parent.to_path_buf());
        }

        for root in roots {
            let cand = root.join(relative_path);
            if cand.exists() {
                return Some(cand);
            }
            let cand_proj = root.join("project").join(relative_path);
            if cand_proj.exists() {
                return Some(cand_proj);
            }
        }
        None
    }

    /// Resolves a font preset name, filename, or custom path against user fonts, repo fonts, and system fonts.
    pub fn resolve_font_path(
        &self,
        font_source: Option<&str>,
        custom_upload_file: Option<&str>,
    ) -> Option<PathBuf> {
        let choice = font_source.unwrap_or("").trim();

        // Check custom upload first if explicitly chosen, matches custom filename, or font_source is empty.
        if let Some(custom) = custom_upload_file.map(str::trim).filter(|s| !s.is_empty()) {
            let custom_path = PathBuf::from(custom);
            let custom_name = custom_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if custom_path.is_file()
                && (choice.is_empty()
                    || choice.contains("Custom Uploaded")
                    || (!custom_name.is_empty() && choice.eq_ignore_ascii_case(custom_name)))
            {
                return Some(custom_path);
            }
        }

        // Check user fonts directory by filename.
        if !choice.is_empty() {
            let user_cand = self.user_fonts_dir.join(choice);
            if user_cand.is_file() {
                return Some(user_cand);
            }
        }

        // Map built-in font presets to bundled font filenames.
        let lower = choice.to_lowercase();
        let bundled_filename = if lower.contains("sans-serif bold") || choice.is_empty() {
            let sys_candidates = [
                r"C:\Windows\Fonts\ariblk.ttf",
                r"C:\Windows\Fonts\impact.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                r"C:\Windows\Fonts\segoeuib.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            ];
            for sys in sys_candidates {
                let p = PathBuf::from(sys);
                if p.is_file() {
                    return Some(p);
                }
            }
            Some("Poppins-Bold.ttf")
        } else if lower.contains("helvetica bold") && !lower.contains("oblique") {
            Some("Helvetica-Bold.ttf")
        } else if lower.contains("helvetica oblique") {
            Some("Helvetica-Oblique.ttf")
        } else if lower.contains("sf pro") {
            Some("SFPRODISPLAYMEDIUM.OTF")
        } else if lower.contains("fraunces") {
            Some("Fraunces_72pt_Soft-BoldItalic.ttf")
        } else if lower.contains("poppins medium") {
            Some("Poppins-Medium.ttf")
        } else if lower.contains("poppins") {
            Some("Poppins-Bold.ttf")
        } else if lower.contains("mojangles") {
            Some("mojangles.otf")
        } else {
            None
        };

        if let Some(fname) = bundled_filename {
            if let Some(resolved) = self.resolve_asset_path(fname) {
                return Some(resolved);
            }
        }

        if !choice.is_empty() {
            let direct = PathBuf::from(choice);
            if direct.is_file() {
                return Some(direct);
            }
        }
        if let Some(custom) = custom_upload_file.map(str::trim).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(custom);
            if p.is_file() {
                return Some(p);
            }
        }

        self.resolve_asset_path("Poppins-Bold.ttf")
    }
}
