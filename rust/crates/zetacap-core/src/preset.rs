use crate::config::AppConfig;
use crate::error::{CoreError, Result};
use crate::types::{RenderSettings, WordTimestamp};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

const IGNORED_JSON_FILES: &[&str] = &[
    "mcp_sync.json",
    "test_mcp.json",
    "project.json",
    "package.json",
    "config.json",
];

const ASSET_KEYS: &[&str] = &[
    "font_upload",
    "font_file_2",
    "custom_roto_font_file",
    "sfx_upload_file",
    "custom_lut_path",
];

const CHOREOGRAPHY_STYLE_KEYS: &[&str] = &[
    "font_preset_dropdown",
    "font_upload",
    "multi_font_mode",
    "font_preset_choice_2",
    "font_file_2",
    "font_size_slider",
    "bottom_font_size_slider",
    "show_shadow",
    "shadow_depth",
    "shadow_step_x",
    "shadow_step_y",
    "sheen_3d_scope",
    "gloss_intensity",
    "t1_top",
    "t1_mid",
    "t1_bot",
    "t1_shadow",
    "t2_top",
    "t2_mid",
    "t2_bot",
    "t2_shadow",
    "show_glow",
    "t1_glow",
    "t2_glow",
    "glow_strength",
    "bg_box_enable",
    "bg_box_color",
    "random_brush_highlights",
    "text_animation_style",
    "lines_mode_dropdown",
    "line_spacing_scale",
    "max_words_slider",
    "max_chars_slider",
];

const ALIGNMENT_STYLE_KEYS: &[&str] = &["vertical_alignment", "pos_offset_x", "pos_offset_y"];

/// Preset file format on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetFormat {
    #[serde(rename = ".zeta")]
    Zeta,
    #[serde(rename = ".json")]
    Json,
}

impl PresetFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Zeta => ".zeta",
            Self::Json => ".json",
        }
    }
}

/// Metadata describing an installed preset file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetInfo {
    pub name: String,
    pub filename: String,
    pub path: PathBuf,
    pub format: PresetFormat,
}

/// Loaded preset payload containing both typed `RenderSettings` and raw JSON override map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadedPreset {
    pub preset_name: String,
    pub source_path: Option<PathBuf>,
    pub extract_dir: Option<PathBuf>,
    pub settings: RenderSettings,
    pub raw_settings: serde_json::Map<String, serde_json::Value>,
}

/// On-disk envelope for `.json` and `.zeta` `project.json` files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetEnvelope {
    pub preset_name: String,
    pub settings: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_fonts: Option<std::collections::HashMap<String, String>>,
}

/// Multi-preset alternation cadence mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PresetChoreographyMode {
    #[default]
    SinglePreset,
    AlternatingEveryChunk,
    AlternatingEveryTwoChunks,
    NaturalSentenceCadence,
}

impl PresetChoreographyMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SinglePreset => "Single Preset (Disabled)",
            Self::AlternatingEveryChunk => "Alternating (Every Chunk)",
            Self::AlternatingEveryTwoChunks => "Alternating (Every 2 Chunks)",
            Self::NaturalSentenceCadence => "Natural Sentence Cadence (Recommended)",
        }
    }
}

impl fmt::Display for PresetChoreographyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PresetChoreographyMode {
    type Err = ();

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        if lower.contains("every 2") {
            Ok(Self::AlternatingEveryTwoChunks)
        } else if lower.contains("every chunk") || lower.contains("alternating (every chunk)") {
            Ok(Self::AlternatingEveryChunk)
        } else if lower.contains("natural") || lower.contains("sentence") {
            Ok(Self::NaturalSentenceCadence)
        } else {
            Ok(Self::SinglePreset)
        }
    }
}

impl Serialize for PresetChoreographyMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PresetChoreographyMode {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::from_str(&s).unwrap_or_default())
    }
}

fn normalize_preset_token(s: &str) -> String {
    s.to_lowercase()
        .replace(".zeta", "")
        .replace(".json", "")
        .replace([' ', '_', '-'], "")
}

fn preset_search_dirs(config: &AppConfig) -> Vec<PathBuf> {
    let mut dirs = vec![config.presets_dir.clone()];
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("presets"));
        dirs.push(cwd.clone());
        if let Some(p1) = cwd.parent() {
            dirs.push(p1.join("presets"));
            dirs.push(p1.to_path_buf());
        }
    }
    dirs
}

fn is_ignored_json_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|fname| IGNORED_JSON_FILES.iter().any(|ignored| *ignored == fname))
}

/// Resolves a preset name, partial name, filename, or path to an existing `.zeta` or `.json` file.
pub fn resolve_preset_path(source: &str, config: &AppConfig) -> Option<PathBuf> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    let direct = PathBuf::from(trimmed);
    if direct.is_file() {
        return Some(std::fs::canonicalize(&direct).unwrap_or(direct));
    }

    let dirs = preset_search_dirs(config);
    let basename = Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(trimmed);

    for d in &dirs {
        if !d.is_dir() {
            continue;
        }
        let candidates = [
            d.join(trimmed),
            d.join(basename),
            d.join(format!("{trimmed}.zeta")),
            d.join(format!("{trimmed}.json")),
            d.join(format!("{basename}.zeta")),
            d.join(format!("{basename}.json")),
        ];
        for c in candidates {
            if c.is_file() && !is_ignored_json_file(&c) {
                return Some(std::fs::canonicalize(&c).unwrap_or(c));
            }
        }
    }

    let norm = normalize_preset_token(trimmed);
    if norm.is_empty() {
        return None;
    }

    for d in &dirs {
        if !d.is_dir() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(d) {
            let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            files.sort();
            for p in files {
                if !p.is_file() {
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !(fname.ends_with(".zeta") || fname.ends_with(".json")) {
                    continue;
                }
                if IGNORED_JSON_FILES.iter().any(|ignored| ignored == &fname) {
                    continue;
                }
                let fn_norm = normalize_preset_token(fname);
                if fn_norm.contains(&norm) || norm.contains(&fn_norm) {
                    return Some(std::fs::canonicalize(&p).unwrap_or(p));
                }
            }
        }
    }

    None
}

/// Lists all installed `.zeta` and `.json` presets across configured preset directories.
pub fn get_installed_presets(config: &AppConfig) -> Vec<PresetInfo> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut list = Vec::new();

    for d in preset_search_dirs(config) {
        if !d.is_dir() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&d) {
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for p in paths {
                if !p.is_file() {
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !(fname.ends_with(".zeta") || fname.ends_with(".json")) {
                    continue;
                }
                if IGNORED_JSON_FILES.iter().any(|ignored| ignored == &fname) {
                    continue;
                }
                let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
                if !seen.insert(canon.clone()) {
                    continue;
                }
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(fname)
                    .trim()
                    .to_string();
                let format = if fname.ends_with(".zeta") {
                    PresetFormat::Zeta
                } else {
                    PresetFormat::Json
                };
                list.push(PresetInfo {
                    name,
                    filename: fname.to_string(),
                    path: canon,
                    format,
                });
            }
        }
    }

    list
}

fn extract_embedded_fonts(
    root: &serde_json::Value,
    settings_map: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<()> {
    let Some(embedded) = root.get("embedded_fonts").and_then(|v| v.as_object()) else {
        return Ok(());
    };
    if embedded.is_empty() {
        return Ok(());
    }

    let font_dir = std::env::temp_dir().join("zetacap_fonts");
    std::fs::create_dir_all(&font_dir)?;

    for (font_name, b64_val) in embedded {
        let Some(b64_str) = b64_val.as_str() else {
            continue;
        };
        let safe_name = Path::new(font_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("embedded_font.ttf");
        let dest = font_dir.join(safe_name);
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64_str.trim()) {
            std::fs::write(&dest, bytes)?;
            let dest_str = dest.to_string_lossy().into_owned();
            for key in ["font_upload", "font_file_2", "custom_roto_font_file"] {
                if settings_map.get(key).and_then(|v| v.as_str()) == Some(font_name.as_str()) {
                    settings_map.insert(key.to_string(), serde_json::Value::String(dest_str.clone()));
                }
            }
        }
    }

    Ok(())
}

/// Loads a `.json` or `.zeta` preset file from an explicit path.
pub fn load_preset_file(path: &Path) -> Result<LoadedPreset> {
    if !path.is_file() {
        return Err(CoreError::InvalidPreset {
            path: path.display().to_string(),
            reason: "file does not exist".to_string(),
        });
    }

    let is_zeta = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zeta"))
        .unwrap_or(false);

    let default_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preset")
        .to_string();

    if !is_zeta {
        let content = std::fs::read_to_string(path)?;
        let root: serde_json::Value = serde_json::from_str(&content)?;
        let preset_name = root
            .get("preset_name")
            .and_then(|v| v.as_str())
            .unwrap_or(&default_name)
            .to_string();
        let mut settings_map = root
            .get("settings")
            .and_then(|v| v.as_object())
            .cloned()
            .or_else(|| root.as_object().cloned())
            .ok_or_else(|| CoreError::InvalidPreset {
                path: path.display().to_string(),
                reason: "expected JSON object in preset".to_string(),
            })?;

        extract_embedded_fonts(&root, &mut settings_map)?;
        let settings: RenderSettings =
            serde_json::from_value(serde_json::Value::Object(settings_map.clone()))?;

        return Ok(LoadedPreset {
            preset_name,
            source_path: Some(path.to_path_buf()),
            extract_dir: None,
            settings,
            raw_settings: settings_map,
        });
    }

    // `.zeta` ZIP bundle
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let extract_dir = std::env::temp_dir().join(format!(
        "zetacap_choreography_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    ));
    std::fs::create_dir_all(&extract_dir)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = extract_dir.join(&rel_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_file = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
        }
    }

    let project_json = extract_dir.join("project.json");
    if !project_json.is_file() {
        return Err(CoreError::InvalidPreset {
            path: path.display().to_string(),
            reason: "project.json is missing inside .zeta bundle".to_string(),
        });
    }

    let content = std::fs::read_to_string(&project_json)?;
    let root: serde_json::Value = serde_json::from_str(&content)?;
    let preset_name = root
        .get("preset_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&default_name)
        .to_string();
    let mut settings_map = root
        .get("settings")
        .and_then(|v| v.as_object())
        .cloned()
        .or_else(|| root.as_object().cloned())
        .ok_or_else(|| CoreError::InvalidPreset {
            path: path.display().to_string(),
            reason: "project.json settings must be a JSON object".to_string(),
        })?;

    for key in ASSET_KEYS {
        if let Some(val) = settings_map.get(*key).and_then(|v| v.as_str()) {
            let normalized = val.replace('\\', "/");
            if normalized.starts_with("assets/") {
                let resolved_asset = extract_dir.join(&normalized);
                if resolved_asset.exists() {
                    settings_map.insert(
                        (*key).to_string(),
                        serde_json::Value::String(resolved_asset.to_string_lossy().into_owned()),
                    );
                }
            }
        }
    }

    let settings: RenderSettings =
        serde_json::from_value(serde_json::Value::Object(settings_map.clone()))?;

    Ok(LoadedPreset {
        preset_name,
        source_path: Some(path.to_path_buf()),
        extract_dir: Some(extract_dir),
        settings,
        raw_settings: settings_map,
    })
}

/// Resolves and loads a preset from a name, partial name, filename, or path.
pub fn load_preset_data(source: &str, config: &AppConfig) -> Result<LoadedPreset> {
    let resolved = resolve_preset_path(source, config).ok_or_else(|| CoreError::InvalidPreset {
        path: source.to_string(),
        reason: "preset could not be found".to_string(),
    })?;
    load_preset_file(&resolved)
}

/// Saves `RenderSettings` as a standalone `.json` preset file.
pub fn save_preset_json(path: &Path, preset_name: &str, settings: &RenderSettings) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let envelope = PresetEnvelope {
        preset_name: preset_name.to_string(),
        settings: serde_json::to_value(settings)?,
        embedded_fonts: None,
    };
    let json = serde_json::to_string_pretty(&envelope)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Saves `RenderSettings` and any existing referenced font/LUT/SFX files into a `.zeta` ZIP bundle.
pub fn save_zeta_bundle(path: &Path, preset_name: &str, settings: &RenderSettings) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut settings_val = serde_json::to_value(settings)?;
    let mut bundled_assets: Vec<(String, Vec<u8>)> = Vec::new();
    let mut used_names: HashSet<String> = HashSet::new();

    if let Some(obj) = settings_val.as_object_mut() {
        for key in ASSET_KEYS {
            let Some(orig_path_str) = obj.get(*key).and_then(|v| v.as_str()).map(str::to_string) else {
                continue;
            };
            let orig_path = PathBuf::from(&orig_path_str);
            if !orig_path.is_file() {
                continue;
            }
            let base = orig_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("asset.bin")
                .to_string();

            let mut target_name = base.clone();
            if !used_names.insert(target_name.clone()) {
                target_name = format!("{}_{}", key, base);
                used_names.insert(target_name.clone());
            }

            let mut buf = Vec::new();
            std::fs::File::open(&orig_path)?.read_to_end(&mut buf)?;
            let rel_zip_path = format!("assets/{target_name}");
            bundled_assets.push((rel_zip_path.clone(), buf));
            obj.insert((*key).to_string(), serde_json::Value::String(rel_zip_path));
        }
    }

    let envelope = PresetEnvelope {
        preset_name: preset_name.to_string(),
        settings: settings_val,
        embedded_fonts: None,
    };
    let project_json_bytes = serde_json::to_vec_pretty(&envelope)?;

    let out_file = std::fs::File::create(path)?;
    let mut zip_writer = zip::ZipWriter::new(out_file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    zip_writer.add_directory("assets/", options)?;
    for (rel_path, data) in bundled_assets {
        zip_writer.start_file(rel_path, options)?;
        zip_writer.write_all(&data)?;
    }
    zip_writer.start_file("project.json", options)?;
    zip_writer.write_all(&project_json_bytes)?;
    zip_writer.finish()?;

    Ok(())
}

/// Multi-Preset Choreography Engine for alternating styles, cadence detection, and alignment locking.
#[derive(Debug, Clone)]
pub struct PresetChoreographer {
    pub presets: Vec<LoadedPreset>,
    pub mode: PresetChoreographyMode,
    pub lock_alignment: bool,
    pub unified_zoom: bool,
    pub master_defaults: RenderSettings,
    chunk_assignments: Vec<usize>,
}

impl PresetChoreographer {
    /// Creates a choreographer by resolving and loading a pool of preset paths/names.
    pub fn new(
        preset_pool: &[String],
        mode: PresetChoreographyMode,
        lock_alignment: bool,
        unified_zoom: bool,
        master_defaults: RenderSettings,
        config: &AppConfig,
    ) -> Self {
        let mut presets = Vec::new();
        for source in preset_pool {
            if let Ok(loaded) = load_preset_data(source, config) {
                presets.push(loaded);
            }
        }
        Self::from_presets(
            presets,
            mode,
            lock_alignment,
            unified_zoom,
            master_defaults,
        )
    }

    /// Creates a choreographer directly from pre-loaded presets.
    pub fn from_presets(
        presets: Vec<LoadedPreset>,
        mode: PresetChoreographyMode,
        lock_alignment: bool,
        unified_zoom: bool,
        master_defaults: RenderSettings,
    ) -> Self {
        let effective_mode = if presets.len() >= 2 && mode == PresetChoreographyMode::SinglePreset {
            PresetChoreographyMode::NaturalSentenceCadence
        } else {
            mode
        };

        Self {
            presets,
            mode: effective_mode,
            lock_alignment,
            unified_zoom,
            master_defaults,
            chunk_assignments: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        !self.presets.is_empty()
    }

    pub fn chunk_assignments(&self) -> &[usize] {
        &self.chunk_assignments
    }

    /// Assigns a preset index `(0..presets.len())` to each chunk based on cadence strategy.
    pub fn plan_schedule(&mut self, chunks: &[Vec<WordTimestamp>]) -> &[usize] {
        self.chunk_assignments.clear();
        if chunks.is_empty() {
            return &self.chunk_assignments;
        }

        let n_presets = self.presets.len();
        let num_chunks = chunks.len();
        if !self.is_active()
            || n_presets <= 1
            || self.mode == PresetChoreographyMode::SinglePreset
        {
            self.chunk_assignments = vec![0; num_chunks];
            return &self.chunk_assignments;
        }

        match self.mode {
            PresetChoreographyMode::AlternatingEveryChunk => {
                self.chunk_assignments = (0..num_chunks).map(|i| i % n_presets).collect();
            }
            PresetChoreographyMode::AlternatingEveryTwoChunks => {
                self.chunk_assignments = (0..num_chunks).map(|i| (i / 2) % n_presets).collect();
            }
            PresetChoreographyMode::NaturalSentenceCadence => {
                let mut curr_idx = 0usize;
                for (idx, chunk) in chunks.iter().enumerate() {
                    self.chunk_assignments.push(curr_idx);

                    let chunk_text = chunk
                        .iter()
                        .map(|w| w.text.trim())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let ends_sentence = [".", "!", "?", "\u{2014}", "..."]
                        .iter()
                        .any(|p| chunk_text.ends_with(p));

                    let mut has_long_pause = false;
                    if idx + 1 < num_chunks {
                        let curr_end = chunk.last().map(|w| w.end).unwrap_or(0.0);
                        let next_start = chunks[idx + 1].first().map(|w| w.start).unwrap_or(0.0);
                        if (next_start - curr_end) >= 0.45 {
                            has_long_pause = true;
                        }
                    }

                    if ends_sentence || has_long_pause {
                        curr_idx = (curr_idx + 1) % n_presets;
                    }
                }
            }
            PresetChoreographyMode::SinglePreset => {
                self.chunk_assignments = vec![0; num_chunks];
            }
        }

        &self.chunk_assignments
    }

    /// Resolves the merged `RenderSettings` for `chunk_idx`, preserving alignment if `lock_alignment` is true.
    pub fn get_style_for_chunk(
        &self,
        chunk_idx: usize,
        fallback: Option<&RenderSettings>,
    ) -> RenderSettings {
        let fb = fallback.unwrap_or(&self.master_defaults);
        if !self.is_active() || self.presets.is_empty() {
            return fb.clone();
        }

        let p_idx = if chunk_idx < self.chunk_assignments.len() {
            self.chunk_assignments[chunk_idx]
        } else {
            chunk_idx % self.presets.len()
        };
        let preset = &self.presets[p_idx % self.presets.len()];

        let Ok(mut merged_val) = serde_json::to_value(fb) else {
            return fb.clone();
        };
        if let Some(merged_obj) = merged_val.as_object_mut() {
            for key in CHOREOGRAPHY_STYLE_KEYS {
                if let Some(val) = preset.raw_settings.get(*key) {
                    if !val.is_null() {
                        merged_obj.insert((*key).to_string(), val.clone());
                    }
                }
            }
            if !self.lock_alignment {
                for key in ALIGNMENT_STYLE_KEYS {
                    if let Some(val) = preset.raw_settings.get(*key) {
                        if !val.is_null() {
                            merged_obj.insert((*key).to_string(), val.clone());
                        }
                    }
                }
            }
        }

        serde_json::from_value(merged_val).unwrap_or_else(|_| fb.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invalid_zeta_missing_project_json_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        let bad_zeta = dir.path().join("bad.zeta");
        {
            let file = std::fs::File::create(&bad_zeta).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("other.txt", opts).unwrap();
            zw.write_all(b"hello").unwrap();
            zw.finish().unwrap();
        }
        let err = load_preset_file(&bad_zeta).unwrap_err();
        assert!(matches!(err, CoreError::InvalidPreset { .. }));
    }

    #[test]
    fn test_resolve_preset_ignores_non_preset_json_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mcp_sync.json"), "{}").unwrap();
        let mut cfg = AppConfig::default();
        cfg.presets_dir = dir.path().to_path_buf();
        assert_eq!(resolve_preset_path("mcp_sync", &cfg), None);
    }
}
