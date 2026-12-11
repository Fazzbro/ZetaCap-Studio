use crate::error::{AiError, Result};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zetacap_core::{apply_word_replacements, probe_duration_with_bin, AppConfig, WordReplacementResult, WordTimestamp};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn configure_command(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

fn unix_timestamp_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn clean_abs_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    #[cfg(windows)]
    {
        let s = abs.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    abs
}

fn normalize_path_key(path: &Path) -> String {
    let abs = clean_abs_path(path);
    let s = abs.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        s.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        s
    }
}

fn sanitize_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("media");
    stem.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Audit log record stored in `TranscriptCacheEntry::history` matching `mcp_server.py`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptRectificationRecord {
    pub timestamp: f64,
    #[serde(default)]
    pub word_replacements: Option<HashMap<String, String>>,
    #[serde(default)]
    pub word_index_replacements: Option<HashMap<usize, String>>,
    #[serde(default)]
    pub total_matched: usize,
    #[serde(default)]
    pub logs: Vec<String>,
}

/// Word-level transcript cache payload compatible with `mcp_server.py` (`*_transcript.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptCacheEntry {
    pub video_path: String,
    #[serde(default)]
    pub video_duration: f64,
    #[serde(default = "default_model_tiny")]
    pub transcription_model: String,
    #[serde(default)]
    pub words: Vec<WordTimestamp>,
    #[serde(default)]
    pub updated_at: f64,
    #[serde(default)]
    pub history: Vec<TranscriptRectificationRecord>,
}

fn default_model_tiny() -> String {
    "tiny".to_string()
}

impl TranscriptCacheEntry {
    /// Normalizes sequential `index` fields (`0..len`) across cached words.
    pub fn reindex_words(&mut self) {
        for (i, w) in self.words.iter_mut().enumerate() {
            w.index = i;
        }
    }
}

/// Manages JSON word-level transcript caches in `~/Documents/ZetaCap/Transcripts`
/// (with fallback discovery in `~/.zetacap/cache`).
#[derive(Debug, Clone)]
pub struct TranscriptCache {
    pub cache_dir: PathBuf,
    pub fallback_dir: Option<PathBuf>,
}

impl Default for TranscriptCache {
    fn default() -> Self {
        Self {
            cache_dir: AppConfig::transcripts_dir(),
            fallback_dir: Some(AppConfig::config_dir().join("cache")),
        }
    }
}

impl TranscriptCache {
    /// Creates a transcript cache rooted at an explicit directory.
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            fallback_dir: None,
        }
    }

    /// Returns `~/.zetacap/cache`.
    pub fn zetacap_cache_dir() -> PathBuf {
        AppConfig::config_dir().join("cache")
    }

    /// Computes the deterministic cache file path `{safe_base}_{md5_10}_transcript.json`.
    pub fn cache_path_for(&self, video_path: &Path) -> PathBuf {
        let abs = clean_abs_path(video_path);
        let safe_base = sanitize_stem(&abs);
        let file_stat = match std::fs::metadata(&abs) {
            Ok(meta) => {
                let mtime_secs = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("{}_{}", meta.len(), mtime_secs)
            }
            Err(_) => String::new(),
        };
        let key_input = format!("{}_{}", abs.to_string_lossy(), file_stat);
        let mut hasher = Md5::new();
        hasher.update(key_input.as_bytes());
        let digest = hasher.finalize();
        let hex_full = format!("{digest:x}");
        let short_key = &hex_full[..10.min(hex_full.len())];
        self.cache_dir
            .join(format!("{safe_base}_{short_key}_transcript.json"))
    }

    /// Loads a cached transcript if present. Falls back to scanning `<safe_base>_*_transcript.json`
    /// by matching `video_path` so caches created by Python `mcp_server.py` are reused seamlessly.
    pub fn load(&self, video_path: &Path) -> Result<Option<TranscriptCacheEntry>> {
        let exact = self.cache_path_for(video_path);
        if exact.is_file() {
            let content = std::fs::read_to_string(&exact)?;
            let mut entry: TranscriptCacheEntry = serde_json::from_str(&content)?;
            entry.reindex_words();
            return Ok(Some(entry));
        }

        let target_norm = normalize_path_key(video_path);
        let safe_base = sanitize_stem(&clean_abs_path(video_path));
        let prefix = format!("{safe_base}_");

        let mut dirs = vec![self.cache_dir.clone()];
        if let Some(ref fb) = self.fallback_dir {
            if fb != &self.cache_dir {
                dirs.push(fb.clone());
            }
        }

        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
            for item in entries.flatten() {
                let p = item.path();
                if !p.is_file() {
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if fname.starts_with(&prefix) && fname.ends_with("_transcript.json") {
                    let mtime = item
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH);
                    candidates.push((mtime, p));
                }
            }
            candidates.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, cand_path) in candidates {
                if let Ok(raw) = std::fs::read_to_string(&cand_path) {
                    if let Ok(mut entry) = serde_json::from_str::<TranscriptCacheEntry>(&raw) {
                        if normalize_path_key(Path::new(&entry.video_path)) == target_norm {
                            entry.reindex_words();
                            return Ok(Some(entry));
                        }
                    }
                }
            }
        }

        Ok(None)
    }

    /// Saves `entry` to the transcript cache directory and returns the written path.
    pub fn save(&self, video_path: &Path, entry: &TranscriptCacheEntry) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.cache_dir)?;
        let out_path = self.cache_path_for(video_path);
        let json = serde_json::to_string_pretty(entry)?;
        std::fs::write(&out_path, json)?;
        Ok(out_path)
    }

    /// Applies word/phrase replacements to a cached transcript and persists history.
    pub fn rectify(
        &self,
        video_path: &Path,
        word_replacements: Option<&HashMap<String, String>>,
        word_index_replacements: Option<&HashMap<usize, String>>,
    ) -> Result<(TranscriptCacheEntry, WordReplacementResult)> {
        let mut entry = self.load(video_path)?.ok_or_else(|| {
            AiError::Transcription(format!(
                "No cached transcript found for '{}'",
                video_path.display()
            ))
        })?;

        let result = apply_word_replacements(
            &entry.words,
            word_replacements,
            word_index_replacements,
        );
        if result.total_matched > 0 {
            entry.words = result.words.clone();
            entry.updated_at = unix_timestamp_now();
            entry.history.push(TranscriptRectificationRecord {
                timestamp: entry.updated_at,
                word_replacements: word_replacements.cloned(),
                word_index_replacements: word_index_replacements.cloned(),
                total_matched: result.total_matched,
                logs: result.logs.clone(),
            });
            self.save(video_path, &entry)?;
        }

        Ok((entry, result))
    }
}

/// Transcription execution backend preference.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WhisperBackendKind {
    /// Auto-detect: `whisper-cli`/`whisper.cpp` -> Python `whisper_timestamped` -> `whisper` CLI.
    #[default]
    Auto,
    /// Native `whisper.cpp` (`whisper-cli` / `main`) emitting JSON (`-oj`).
    WhisperCpp {
        cli_bin: PathBuf,
        model_bin: Option<PathBuf>,
    },
    /// Python `whisper_timestamped` (matches existing ZetaCap Python models in `WHISPER_MODEL_DIR`).
    PythonWhisperTimestamped { python_bin: PathBuf },
    /// OpenAI Whisper CLI (`whisper` executable with `--word_timestamps True -f json`).
    WhisperCli { cli_bin: PathBuf },
}

/// Configuration for Whisper speech-to-text transcription.
#[derive(Debug, Clone)]
pub struct WhisperConfig {
    pub model_size: String,
    pub model_dir: PathBuf,
    pub language: Option<String>,
    pub ffmpeg_bin: String,
    pub ffprobe_bin: String,
    pub backend: WhisperBackendKind,
    pub use_cache: bool,
    pub force_retranscribe: bool,
    pub auto_download: bool,
}

impl Default for WhisperConfig {
    fn default() -> Self {
        let app = AppConfig::load();
        Self {
            model_size: "tiny".to_string(),
            model_dir: app.whisper_model_dir,
            language: Some("en".to_string()),
            ffmpeg_bin: "ffmpeg".to_string(),
            ffprobe_bin: "ffprobe".to_string(),
            backend: WhisperBackendKind::Auto,
            use_cache: true,
            force_retranscribe: false,
            auto_download: true,
        }
    }
}

/// Result returned by [`transcribe_media`].
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptionOutput {
    pub words: Vec<WordTimestamp>,
    pub duration_sec: f64,
    pub model_size: String,
    pub from_cache: bool,
    pub cache_path: Option<PathBuf>,
}

/// Extracts 16 kHz mono 16-bit PCM WAV from a video or audio file via `ffmpeg`.
pub fn extract_audio_wav_16k(media_path: &Path, wav_out: &Path, ffmpeg_bin: &str) -> Result<()> {
    if !media_path.exists() {
        return Err(AiError::MediaNotFound(media_path.display().to_string()));
    }
    if let Some(parent) = wav_out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-y")
        .arg("-i")
        .arg(media_path)
        .args(["-vn", "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1"])
        .arg(wav_out);
    configure_command(&mut cmd);

    let output = cmd.output().map_err(|e| {
        AiError::Ffmpeg(format!("failed to invoke '{ffmpeg_bin}': {e}"))
    })?;

    if !output.status.success() || !wav_out.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AiError::Ffmpeg(format!(
            "ffmpeg WAV extraction failed for '{}': {}",
            media_path.display(),
            stderr.trim()
        )));
    }
    Ok(())
}

/// Parses word-level timestamps from Whisper JSON output.
/// Supports:
/// - `whisper_timestamped` / `openai-whisper` (`{"segments": [{"words": [...]}]}`)
/// - `whisper.cpp` `-oj` (`{"transcription": [{"timestamps": {"from", "to"}, "offsets": {"from", "to"}, "text", "tokens": [...]}]}`)
/// - ZetaCap cache format (`{"words": [...]}`) or a bare array `[...]`.
pub fn parse_whisper_json_words(json_str: &str) -> Result<Vec<WordTimestamp>> {
    let val: serde_json::Value = serde_json::from_str(json_str)?;
    let mut words = Vec::new();

    if let Some(arr) = val.as_array() {
        collect_word_objects(arr, &mut words);
    } else if let Some(arr) = val.get("words").and_then(|v| v.as_array()) {
        collect_word_objects(arr, &mut words);
    } else if let Some(segments) = val.get("segments").and_then(|v| v.as_array()) {
        for seg in segments {
            if let Some(seg_words) = seg.get("words").and_then(|v| v.as_array()) {
                collect_word_objects(seg_words, &mut words);
            } else if let (Some(text), Some(start), Some(end)) = (
                seg.get("text").and_then(|v| v.as_str()),
                seg.get("start").and_then(|v| v.as_f64()),
                seg.get("end").and_then(|v| v.as_f64()),
            ) {
                split_segment_text_proportionally(text, start, end, &mut words);
            }
        }
    } else if let Some(trans) = val.get("transcription").and_then(|v| v.as_array()) {
        parse_whisper_cpp_transcription(trans, &mut words);
    }

    for (idx, w) in words.iter_mut().enumerate() {
        w.index = idx;
        if w.end < w.start {
            w.end = w.start + 0.05;
        }
    }

    Ok(words)
}

fn collect_word_objects(arr: &[serde_json::Value], out: &mut Vec<WordTimestamp>) {
    for item in arr {
        let Some(text) = item
            .get("text")
            .or_else(|| item.get("word"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let start = item
            .get("start")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .max(0.0);
        let end = item
            .get("end")
            .and_then(|v| v.as_f64())
            .unwrap_or(start + 0.1)
            .max(start);
        let confidence = item
            .get("confidence")
            .or_else(|| item.get("probability"))
            .and_then(|v| v.as_f64());
        out.push(WordTimestamp {
            index: out.len(),
            text: text.to_string(),
            start,
            end,
            confidence,
        });
    }
}

fn split_segment_text_proportionally(
    text: &str,
    start: f64,
    end: f64,
    out: &mut Vec<WordTimestamp>,
) {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.is_empty() {
        return;
    }
    let dur = (end - start).max(0.05 * tokens.len() as f64);
    let step = dur / (tokens.len() as f64);
    for (i, tok) in tokens.into_iter().enumerate() {
        let ws = start + (i as f64) * step;
        let we = start + ((i + 1) as f64) * step;
        out.push(WordTimestamp {
            index: out.len(),
            text: tok.to_string(),
            start: (ws * 1000.0).round() / 1000.0,
            end: (we * 1000.0).round() / 1000.0,
            confidence: None,
        });
    }
}

fn parse_whisper_cpp_timestamp(ts: &str) -> Option<f64> {
    // Format "HH:MM:SS,mmm" or "HH:MM:SS.mmm"
    let norm = ts.trim().replace(',', ".");
    let parts: Vec<&str> = norm.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let s: f64 = parts[2].parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

fn parse_whisper_cpp_transcription(trans: &[serde_json::Value], out: &mut Vec<WordTimestamp>) {
    for seg in trans {
        if let Some(tokens) = seg.get("tokens").and_then(|v| v.as_array()) {
            let mut current_word = String::new();
            let mut word_start: Option<f64> = None;
            let mut word_end: f64 = 0.0;
            let mut word_prob: Option<f64> = None;

            for tok in tokens {
                let raw_tok = tok.get("text").and_then(|v| v.as_str()).unwrap_or("");
                if raw_tok.is_empty() || raw_tok.starts_with("[_") || raw_tok.starts_with("<|") {
                    continue;
                }
                let tok_start = tok
                    .get("offsets")
                    .and_then(|o| o.get("from"))
                    .and_then(|v| v.as_f64())
                    .map(|ms| ms / 1000.0)
                    .or_else(|| {
                        tok.get("timestamps")
                            .and_then(|t| t.get("from"))
                            .and_then(|v| v.as_str())
                            .and_then(parse_whisper_cpp_timestamp)
                    });
                let tok_end = tok
                    .get("offsets")
                    .and_then(|o| o.get("to"))
                    .and_then(|v| v.as_f64())
                    .map(|ms| ms / 1000.0)
                    .or_else(|| {
                        tok.get("timestamps")
                            .and_then(|t| t.get("to"))
                            .and_then(|v| v.as_str())
                            .and_then(parse_whisper_cpp_timestamp)
                    });
                let prob = tok.get("p").and_then(|v| v.as_f64());

                let starts_new_word = raw_tok.starts_with(' ') && !current_word.is_empty();
                if starts_new_word {
                    let trimmed = current_word.trim();
                    if !trimmed.is_empty() {
                        let s = word_start.unwrap_or(0.0);
                        out.push(WordTimestamp {
                            index: out.len(),
                            text: trimmed.to_string(),
                            start: s,
                            end: word_end.max(s),
                            confidence: word_prob,
                        });
                    }
                    current_word.clear();
                    word_start = None;
                    word_prob = None;
                }

                current_word.push_str(raw_tok);
                if word_start.is_none() {
                    word_start = tok_start;
                }
                if let Some(te) = tok_end {
                    word_end = te;
                }
                if word_prob.is_none() {
                    word_prob = prob;
                }
            }

            let trimmed = current_word.trim();
            if !trimmed.is_empty() {
                let s = word_start.unwrap_or(0.0);
                out.push(WordTimestamp {
                    index: out.len(),
                    text: trimmed.to_string(),
                    start: s,
                    end: word_end.max(s),
                    confidence: word_prob,
                });
            }
            continue;
        }

        let Some(text) = seg.get("text").and_then(|v| v.as_str()) else {
            continue;
        };
        let start = seg
            .get("offsets")
            .and_then(|o| o.get("from"))
            .and_then(|v| v.as_f64())
            .map(|ms| ms / 1000.0)
            .or_else(|| {
                seg.get("timestamps")
                    .and_then(|t| t.get("from"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_whisper_cpp_timestamp)
            })
            .unwrap_or(0.0);
        let end = seg
            .get("offsets")
            .and_then(|o| o.get("to"))
            .and_then(|v| v.as_f64())
            .map(|ms| ms / 1000.0)
            .or_else(|| {
                seg.get("timestamps")
                    .and_then(|t| t.get("to"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_whisper_cpp_timestamp)
            })
            .unwrap_or(start + 0.1);
        split_segment_text_proportionally(text, start, end, out);
    }
}

fn find_executable_in_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for cand in candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn find_whisper_cpp_cli() -> Option<PathBuf> {
    let exe_names = ["whisper-cli.exe", "whisper-cli", "whisper-cpp.exe"];
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            for name in exe_names {
                let direct = dir.join(name);
                if direct.is_file() {
                    return Some(direct);
                }
                let in_bin = dir.join("bin").join(name);
                if in_bin.is_file() {
                    return Some(in_bin);
                }
            }
        }
    }
    let bin_dir = AppConfig::bin_dir();
    for name in exe_names {
        let cand = bin_dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    find_executable_in_path(&exe_names)
}

/// Normalizes a Whisper model size identifier into the `whisper.cpp` GGML filename stem.
pub fn normalize_whisper_model_name(model_size: &str) -> String {
    let lower = model_size.trim().to_lowercase();
    match lower.as_str() {
        "" => "tiny".to_string(),
        "large" | "large-v2" => "large-v3".to_string(),
        other => other.to_string(),
    }
}

/// Returns the Hugging Face download URL for `ggml-{model_size}.bin`.
pub fn whisper_model_download_url(model_size: &str) -> String {
    let norm = normalize_whisper_model_name(model_size);
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{norm}.bin")
}

/// Status of the local offline Whisper runtime (`whisper-cli` + `ggml-*.bin` or Python fallback).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocalWhisperStatus {
    pub ready: bool,
    pub has_cli: bool,
    pub has_model: bool,
    pub has_python_fallback: bool,
    pub model_size: String,
    pub model_dir: String,
    pub model_path: Option<String>,
    pub cli_path: Option<String>,
}

/// Inspects whether offline Whisper transcription can run locally without downloading anything.
pub fn inspect_local_whisper_status(model_dir: &Path, model_size: &str) -> LocalWhisperStatus {
    let norm = normalize_whisper_model_name(model_size);
    let cli = find_whisper_cpp_cli();
    let model = find_ggml_model(model_dir, &norm);
    let has_py = find_python_with_whisper().is_some()
        || find_executable_in_path(&["whisper.exe", "whisper"]).is_some();
    let has_cli = cli.is_some();
    let has_model = model.is_some();
    LocalWhisperStatus {
        ready: (has_cli && has_model) || has_py,
        has_cli,
        has_model,
        has_python_fallback: has_py,
        model_size: norm,
        model_dir: model_dir.to_string_lossy().into_owned(),
        model_path: model.map(|p| p.to_string_lossy().into_owned()),
        cli_path: cli.map(|p| p.to_string_lossy().into_owned()),
    }
}

fn download_to_file_with_progress(
    url: &str,
    dest: &Path,
    label: &str,
    progress_base: f32,
    progress_span: f32,
    progress_cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension("part");
    let resp = ureq::get(url)
        .call()
        .map_err(|e| AiError::ModelLoad(format!("Download failed ({url}): {e}")))?;

    let total_bytes: Option<u64> = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&n| n > 0);

    let mut reader = resp.into_reader();
    let mut out = std::fs::File::create(&part)?;
    let mut buf = [0u8; 65_536];
    let mut downloaded: u64 = 0;
    let mut last_pct: i32 = -1;

    loop {
        let n = std::io::Read::read(&mut reader, &mut buf)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut out, &buf[..n])?;
        downloaded += n as u64;
        if let Some(cb) = progress_cb {
            let pct = match total_bytes {
                Some(tot) => ((downloaded as f32 / tot as f32).clamp(0.0, 1.0) * 100.0) as i32,
                None => 0,
            };
            if pct != last_pct && (pct % 2 == 0 || downloaded == total_bytes.unwrap_or(0)) {
                last_pct = pct;
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let msg = if let Some(tot) = total_bytes {
                    let mb_tot = tot as f64 / (1024.0 * 1024.0);
                    format!("Downloading {label}: {mb_done:.1} / {mb_tot:.1} MB ({pct}%)")
                } else {
                    format!("Downloading {label}: {mb_done:.1} MB")
                };
                let frac = progress_base + progress_span * (pct as f32 / 100.0);
                cb(frac, &msg);
            }
        }
    }
    std::io::Write::flush(&mut out)?;
    drop(out);
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// Downloads `ggml-{model_size}.bin` into `model_dir` if not already present.
pub fn download_whisper_model(
    model_dir: &Path,
    model_size: &str,
    progress_cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>,
) -> Result<PathBuf> {
    let norm = normalize_whisper_model_name(model_size);
    if let Some(existing) = find_ggml_model(model_dir, &norm) {
        return Ok(existing);
    }
    let dest = model_dir.join(format!("ggml-{norm}.bin"));
    let url = whisper_model_download_url(&norm);
    download_to_file_with_progress(
        &url,
        &dest,
        &format!("ggml-{norm}.bin"),
        0.2,
        0.78,
        progress_cb,
    )?;
    Ok(dest)
}

/// Ensures `whisper-cli` binary exists locally (downloading Windows x64 `whisper.cpp` release into `~/.zetacap/bin`).
pub fn ensure_whisper_cpp_cli(
    progress_cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>,
) -> Result<PathBuf> {
    if let Some(existing) = find_whisper_cpp_cli() {
        return Ok(existing);
    }

    #[cfg(target_os = "windows")]
    {
        let bin_dir = AppConfig::bin_dir();
        std::fs::create_dir_all(&bin_dir)?;
        let zip_path = bin_dir.join("whisper-bin-x64.zip");
        let url = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
        download_to_file_with_progress(
            url,
            &zip_path,
            "whisper-cli runtime",
            0.02,
            0.18,
            progress_cb,
        )?;

        let file = std::fs::File::open(&zip_path)?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| AiError::ModelLoad(format!("Invalid whisper-bin zip: {e}")))?;

        for idx in 0..archive.len() {
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| AiError::ModelLoad(format!("Zip entry error: {e}")))?;
            if entry.is_dir() {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let Some(fname) = enclosed.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = fname.to_lowercase();
            if lower.ends_with(".exe") || lower.ends_with(".dll") {
                let out_path = bin_dir.join(fname);
                let mut out_file = std::fs::File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out_file)?;
            }
        }
        let _ = std::fs::remove_file(&zip_path);

        find_whisper_cpp_cli().ok_or_else(|| {
            AiError::ModelLoad(
                "Downloaded whisper.cpp archive did not contain whisper-cli.exe".to_string(),
            )
        })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = progress_cb;
        Err(AiError::ModelLoad(
            "No local `whisper-cli` binary found on PATH. Install `whisper-cpp` or Python `whisper`."
                .to_string(),
        ))
    }
}

/// Ensures both a Whisper runtime and the requested GGML model are downloaded locally.
pub fn ensure_local_whisper_ready(
    model_dir: &Path,
    model_size: &str,
    progress_cb: Option<&(dyn Fn(f32, &str) + Send + Sync)>,
) -> Result<LocalWhisperStatus> {
    let status = inspect_local_whisper_status(model_dir, model_size);
    if status.ready {
        return Ok(status);
    }
    ensure_whisper_cpp_cli(progress_cb)?;
    download_whisper_model(model_dir, model_size, progress_cb)?;
    if let Some(cb) = progress_cb {
        cb(1.0, "Local Whisper model & runtime ready.");
    }
    Ok(inspect_local_whisper_status(model_dir, model_size))
}

fn find_ggml_model(model_dir: &Path, model_size: &str) -> Option<PathBuf> {
    let norm = normalize_whisper_model_name(model_size);
    let names = [
        format!("ggml-{norm}.en.bin"),
        format!("ggml-{norm}.bin"),
        format!("ggml-{model_size}.en.bin"),
        format!("ggml-{model_size}.bin"),
        format!("{norm}.bin"),
    ];
    let dirs = [
        model_dir.to_path_buf(),
        AppConfig::config_dir().join("ai_models").join("whisper"),
    ];
    for dir in dirs {
        for name in &names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn python_has_whisper(python_bin: &Path) -> bool {
    let mut cmd = Command::new(python_bin);
    cmd.args(["-c", "import whisper_timestamped"]);
    configure_command(&mut cmd);
    if cmd.output().map(|o| o.status.success()).unwrap_or(false) {
        return true;
    }
    let mut cmd2 = Command::new(python_bin);
    cmd2.args(["-c", "import whisper"]);
    configure_command(&mut cmd2);
    cmd2.output().map(|o| o.status.success()).unwrap_or(false)
}

fn find_python_with_whisper() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(p) = find_executable_in_path(&["python.exe", "python", "python3.exe", "python3"]) {
        candidates.push(p);
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs").join("Python");
            for ver in ["Python310", "Python311", "Python312", "Python39"] {
                let p = base.join(ver).join("python.exe");
                if p.is_file() {
                    candidates.push(p);
                }
            }
        }
    }
    candidates.into_iter().find(|p| python_has_whisper(p))
}

fn run_whisper_cpp(
    cli_bin: &Path,
    model_bin: &Path,
    wav_path: &Path,
    out_prefix: &Path,
    language: Option<&str>,
) -> Result<Vec<WordTimestamp>> {
    let mut cmd = Command::new(cli_bin);
    cmd.arg("-m")
        .arg(model_bin)
        .arg("-f")
        .arg(wav_path)
        .args(["-oj", "-ml", "1", "-of"])
        .arg(out_prefix);
    if let Some(lang) = language {
        cmd.args(["-l", lang]);
    }
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        AiError::Transcription(format!("failed to invoke '{}': {e}", cli_bin.display()))
    })?;
    let json_path = PathBuf::from(format!("{}.json", out_prefix.display()));
    if !out.status.success() || !json_path.is_file() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AiError::Transcription(format!(
            "whisper-cli failed: {}",
            stderr.trim()
        )));
    }
    let json_str = std::fs::read_to_string(json_path)?;
    parse_whisper_json_words(&json_str)
}

fn run_python_whisper(
    python_bin: &Path,
    wav_path: &Path,
    out_json: &Path,
    config: &WhisperConfig,
) -> Result<Vec<WordTimestamp>> {
    let script = r#"
import json, sys
wav_path, out_json, model_size, model_dir, lang = sys.argv[1:6]
try:
    import whisper_timestamped as wt
    import torch
    device = "cuda" if torch.cuda.is_available() else "cpu"
    model = wt.load_model(model_size, device=device, download_root=model_dir)
    kwargs = {}
    if lang and lang != "auto":
        kwargs["language"] = lang
    result = wt.transcribe(model, wav_path, **kwargs)
except ImportError:
    import whisper
    import torch
    device = "cuda" if torch.cuda.is_available() else "cpu"
    model = whisper.load_model(model_size, device=device, download_root=model_dir)
    kwargs = {"word_timestamps": True}
    if lang and lang != "auto":
        kwargs["language"] = lang
    result = model.transcribe(wav_path, **kwargs)
with open(out_json, "w", encoding="utf-8") as f:
    json.dump(result, f)
"#;

    let lang_arg = config.language.as_deref().unwrap_or("auto");
    let mut cmd = Command::new(python_bin);
    cmd.args(["-c", script])
        .arg(wav_path)
        .arg(out_json)
        .arg(&config.model_size)
        .arg(&config.model_dir)
        .arg(lang_arg);
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        AiError::Transcription(format!(
            "failed to invoke python '{}': {e}",
            python_bin.display()
        ))
    })?;
    if !out.status.success() || !out_json.is_file() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AiError::Transcription(format!(
            "Python whisper transcription failed: {}",
            stderr.trim()
        )));
    }
    let json_str = std::fs::read_to_string(out_json)?;
    parse_whisper_json_words(&json_str)
}

fn run_whisper_cli_openai(
    cli_bin: &Path,
    wav_path: &Path,
    out_dir: &Path,
    config: &WhisperConfig,
) -> Result<Vec<WordTimestamp>> {
    let mut cmd = Command::new(cli_bin);
    cmd.arg(wav_path)
        .args([
            "--model",
            &config.model_size,
            "--model_dir",
            &config.model_dir.to_string_lossy(),
            "--word_timestamps",
            "True",
            "--output_format",
            "json",
            "--output_dir",
            &out_dir.to_string_lossy(),
        ]);
    if let Some(ref lang) = config.language {
        cmd.args(["--language", lang]);
    }
    configure_command(&mut cmd);

    let out = cmd.output().map_err(|e| {
        AiError::Transcription(format!("failed to invoke '{}': {e}", cli_bin.display()))
    })?;
    let stem = wav_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio");
    let json_path = out_dir.join(format!("{stem}.json"));
    if !out.status.success() || !json_path.is_file() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AiError::Transcription(format!(
            "whisper CLI failed: {}",
            stderr.trim()
        )));
    }
    let json_str = std::fs::read_to_string(json_path)?;
    parse_whisper_json_words(&json_str)
}

/// Transcribes `media_path` using Whisper (or returns cached word-level timestamps when available).
/// Extracts 16 kHz mono PCM WAV via `ffmpeg`, executes the configured/auto-detected Whisper backend
/// without polluting stdout, and stores results in `cache` if provided.
pub fn transcribe_media(
    media_path: &Path,
    config: &WhisperConfig,
    cache: Option<&TranscriptCache>,
) -> Result<TranscriptionOutput> {
    if !media_path.exists() {
        return Err(AiError::MediaNotFound(media_path.display().to_string()));
    }

    if config.use_cache && !config.force_retranscribe {
        if let Some(cache_store) = cache {
            if let Some(entry) = cache_store.load(media_path)? {
                if !entry.words.is_empty() {
                    let duration_sec = if entry.video_duration > 0.0 {
                        entry.video_duration
                    } else {
                        probe_duration_with_bin(media_path, &config.ffprobe_bin).unwrap_or(0.0)
                    };
                    return Ok(TranscriptionOutput {
                        words: entry.words,
                        duration_sec,
                        model_size: entry.transcription_model,
                        from_cache: true,
                        cache_path: Some(cache_store.cache_path_for(media_path)),
                    });
                }
            }
        }
    }

    let tmp_dir = tempfile::tempdir()?;
    let wav_path = tmp_dir.path().join("audio_16k.wav");
    extract_audio_wav_16k(media_path, &wav_path, &config.ffmpeg_bin)?;

    let words = match &config.backend {
        WhisperBackendKind::WhisperCpp { cli_bin, model_bin } => {
            let resolved_model = model_bin
                .clone()
                .or_else(|| find_ggml_model(&config.model_dir, &config.model_size))
                .ok_or_else(|| {
                    AiError::ModelLoad(format!(
                        "No ggml-{}.bin found in '{}'",
                        config.model_size,
                        config.model_dir.display()
                    ))
                })?;
            let out_prefix = tmp_dir.path().join("whisper_cpp_out");
            run_whisper_cpp(
                cli_bin,
                &resolved_model,
                &wav_path,
                &out_prefix,
                config.language.as_deref(),
            )?
        }
        WhisperBackendKind::PythonWhisperTimestamped { python_bin } => {
            let out_json = tmp_dir.path().join("whisper_py.json");
            run_python_whisper(python_bin, &wav_path, &out_json, config)?
        }
        WhisperBackendKind::WhisperCli { cli_bin } => {
            run_whisper_cli_openai(cli_bin, &wav_path, tmp_dir.path(), config)?
        }
        WhisperBackendKind::Auto => {
            let mut tried = Vec::new();
            let mut result_words = None;

            if let Some(cli) = find_whisper_cpp_cli() {
                if let Some(ggml) = find_ggml_model(&config.model_dir, &config.model_size) {
                    let out_prefix = tmp_dir.path().join("whisper_cpp_out");
                    match run_whisper_cpp(
                        &cli,
                        &ggml,
                        &wav_path,
                        &out_prefix,
                        config.language.as_deref(),
                    ) {
                        Ok(w) => result_words = Some(w),
                        Err(e) => tried.push(format!("whisper-cli: {e}")),
                    }
                }
            }

            if result_words.is_none() {
                if let Some(py) = find_python_with_whisper() {
                    let out_json = tmp_dir.path().join("whisper_py.json");
                    match run_python_whisper(&py, &wav_path, &out_json, config) {
                        Ok(w) => result_words = Some(w),
                        Err(e) => tried.push(format!("python whisper: {e}")),
                    }
                }
            }

            if result_words.is_none() {
                if let Some(cli) = find_executable_in_path(&["whisper.exe", "whisper"]) {
                    match run_whisper_cli_openai(&cli, &wav_path, tmp_dir.path(), config) {
                        Ok(w) => result_words = Some(w),
                        Err(e) => tried.push(format!("whisper cli: {e}")),
                    }
                }
            }

            if result_words.is_none() && config.auto_download {
                match ensure_local_whisper_ready(&config.model_dir, &config.model_size, None) {
                    Ok(st) => {
                        if let (Some(cli_p), Some(mod_p)) = (st.cli_path, st.model_path) {
                            let out_prefix = tmp_dir.path().join("whisper_cpp_out");
                            match run_whisper_cpp(
                                Path::new(&cli_p),
                                Path::new(&mod_p),
                                &wav_path,
                                &out_prefix,
                                config.language.as_deref(),
                            ) {
                                Ok(w) => result_words = Some(w),
                                Err(e) => tried.push(format!("whisper-cli (downloaded): {e}")),
                            }
                        }
                    }
                    Err(e) => tried.push(format!("auto-download: {e}")),
                }
            }

            result_words.ok_or_else(|| {
                let detail = if tried.is_empty() {
                    "No Whisper runtime found (checked whisper-cli + ggml model, Python whisper_timestamped/whisper, and whisper CLI).".to_string()
                } else {
                    tried.join("; ")
                };
                AiError::Transcription(detail)
            })?
        }
    };

    if words.is_empty() {
        return Err(AiError::Transcription(
            "No speech/words detected in media.".to_string(),
        ));
    }

    let duration_sec = probe_duration_with_bin(media_path, &config.ffprobe_bin)
        .unwrap_or_else(|_| words.last().map(|w| w.end).unwrap_or(0.0));

    let cache_path = if let Some(cache_store) = cache {
        let entry = TranscriptCacheEntry {
            video_path: clean_abs_path(media_path).to_string_lossy().to_string(),
            video_duration: duration_sec,
            transcription_model: config.model_size.clone(),
            words: words.clone(),
            updated_at: unix_timestamp_now(),
            history: Vec::new(),
        };
        Some(cache_store.save(media_path, &entry)?)
    } else {
        None
    };

    Ok(TranscriptionOutput {
        words,
        duration_sec,
        model_size: config.model_size.clone(),
        from_cache: false,
        cache_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_model_normalization_and_urls() {
        assert_eq!(normalize_whisper_model_name("tiny"), "tiny");
        assert_eq!(normalize_whisper_model_name(" Large "), "large-v3");
        assert_eq!(
            whisper_model_download_url("small"),
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin"
        );
    }

    #[test]
    fn inspect_local_whisper_detects_ggml_model_in_custom_dir() {
        let dir = tempfile::tempdir().unwrap();
        let st_missing = inspect_local_whisper_status(dir.path(), "tiny");
        assert!(!st_missing.has_model);

        let model_file = dir.path().join("ggml-tiny.bin");
        std::fs::write(&model_file, b"ggml-test").unwrap();
        let st_found = inspect_local_whisper_status(dir.path(), "tiny");
        assert!(st_found.has_model);
        assert_eq!(
            st_found.model_path.as_deref(),
            Some(model_file.to_string_lossy().as_ref())
        );
    }
}
