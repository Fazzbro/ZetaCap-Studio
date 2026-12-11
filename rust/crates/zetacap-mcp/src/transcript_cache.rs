//! Transcript caching, RFC 1321 MD5 cache keys, and word/phrase rectification helpers.

use crate::error::Result;
use crate::logging;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use zetacap_core::{
    apply_word_replacements, format_words_into_caption_chunks, AppConfig, WordReplacementResult,
    WordTimestamp,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptHistoryEntry {
    pub timestamp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_replacements: Option<HashMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_index_replacements: Option<HashMap<String, String>>,
    pub total_matched: usize,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedTranscript {
    pub video_path: String,
    pub video_duration: f64,
    pub transcription_model: String,
    pub words: Vec<WordTimestamp>,
    pub updated_at: f64,
    #[serde(default)]
    pub history: Vec<TranscriptHistoryEntry>,
}

/// Strips outer whitespace and surrounding single/double quotes from user-supplied paths.
pub fn clean_path_str(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let trimmed = s
            .strip_prefix('"')
            .and_then(|x| x.strip_suffix('"'))
            .or_else(|| s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')));
        match trimmed {
            Some(inner) => s = inner.trim(),
            None => break,
        }
    }
    s.to_string()
}

/// Normalizes a path into a clean absolute path without Windows `\\?\` UNC prefixes.
pub fn normalize_abs_path(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::Prefix(p) => {
                let s = p.as_os_str().to_string_lossy();
                if let Some(stripped) = s.strip_prefix(r"\\?\") {
                    normalized.push(stripped);
                } else {
                    normalized.push(p.as_os_str());
                }
            }
            Component::RootDir => normalized.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => normalized.push(s),
        }
    }
    normalized
}

fn safe_base_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^a-zA-Z0-9_\-]").expect("valid safe_base regex"))
}

/// Pure-Rust RFC 1321 MD5 digest formatted as 32 lowercase hex chars.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            *word = u32::from_le_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for val in [a0, b0, c0, d0] {
        for byte in val.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

pub fn now_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Manages JSON transcript caching under `~/Documents/ZetaCap/Transcripts` (or a custom directory).
#[derive(Debug, Clone)]
pub struct TranscriptCache {
    cache_dir: PathBuf,
}

impl Default for TranscriptCache {
    fn default() -> Self {
        Self::new(AppConfig::transcripts_dir())
    }
}

impl TranscriptCache {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self { cache_dir }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Computes `<safe_base>_<md5[:10]>_transcript.json` matching `mcp_server.py`.
    pub fn cache_path_for(&self, video_path: &Path) -> PathBuf {
        let abs = normalize_abs_path(video_path);
        let stem = abs
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("video");
        let safe_base = safe_base_regex().replace_all(stem, "_").into_owned();

        let file_stat = match std::fs::metadata(&abs) {
            Ok(meta) => {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| format!("{:.3}", d.as_secs_f64()))
                    .unwrap_or_else(|| "0".to_string());
                format!("{}_{}", meta.len(), mtime)
            }
            Err(_) => String::new(),
        };

        let digest_input = format!("{}_{}", abs.to_string_lossy(), file_stat);
        let key = &md5_hex(digest_input.as_bytes())[..10];
        self.cache_dir
            .join(format!("{safe_base}_{key}_transcript.json"))
    }

    pub fn load(&self, video_path: &Path) -> Option<CachedTranscript> {
        let cache_file = self.cache_path_for(video_path);
        if cache_file.is_file() {
            return Self::read_cache_file(&cache_file);
        }

        // Fallback scan for `<safe_base>_*_transcript.json` written by Python `mcp_server.py`
        // or `zetacap-ai` (which may format `mtime` slightly differently in the MD5 suffix).
        let abs_target = normalize_abs_path(video_path)
            .to_string_lossy()
            .to_lowercase();
        let stem = normalize_abs_path(video_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("video")
            .to_string();
        let safe_base = safe_base_regex().replace_all(&stem, "_").into_owned();
        let prefix = format!("{safe_base}_");

        if let Ok(entries) = std::fs::read_dir(&self.cache_dir) {
            let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if fname.starts_with(&prefix) && fname.ends_with("_transcript.json") {
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH);
                    candidates.push((mtime, p));
                }
            }
            candidates.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, cand) in candidates {
                if let Some(parsed) = Self::read_cache_file(&cand) {
                    let entry_abs = normalize_abs_path(Path::new(&parsed.video_path))
                        .to_string_lossy()
                        .to_lowercase();
                    if entry_abs == abs_target {
                        return Some(parsed);
                    }
                }
            }
        }

        None
    }

    fn read_cache_file(cache_file: &Path) -> Option<CachedTranscript> {
        match std::fs::read_to_string(cache_file) {
            Ok(raw) => match serde_json::from_str::<CachedTranscript>(&raw) {
                Ok(parsed) => Some(parsed),
                Err(e) => {
                    logging::warn(format!(
                        "Failed to parse transcript cache '{}': {e}",
                        cache_file.display()
                    ));
                    None
                }
            },
            Err(e) => {
                logging::warn(format!(
                    "Failed to read transcript cache '{}': {e}",
                    cache_file.display()
                ));
                None
            }
        }
    }

    pub fn save(&self, video_path: &Path, transcript: &CachedTranscript) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.cache_dir)?;
        let cache_file = self.cache_path_for(video_path);
        let json = serde_json::to_string_pretty(transcript)?;
        std::fs::write(&cache_file, json)?;
        Ok(cache_file)
    }
}

/// Parses string-keyed index map (JSON keys are strings) into `usize` keys + error messages for invalid keys.
pub fn parse_index_replacements(
    raw_map: Option<&HashMap<String, String>>,
) -> (Option<HashMap<usize, String>>, Vec<String>) {
    let Some(map) = raw_map else {
        return (None, Vec::new());
    };
    if map.is_empty() {
        return (None, Vec::new());
    }

    let mut parsed = HashMap::new();
    let mut invalid = Vec::new();
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();

    for k in keys {
        let cleaned = k.trim().trim_start_matches('#');
        match cleaned.parse::<usize>() {
            Ok(idx) => {
                if let Some(val) = map.get(k) {
                    parsed.insert(idx, val.clone());
                }
            }
            Err(_) => {
                invalid.push(format!("Invalid word index '{k}'"));
            }
        }
    }

    (
        if parsed.is_empty() { None } else { Some(parsed) },
        invalid,
    )
}

/// Applies index & phrase replacements via `zetacap-core`, preserving invalid index warnings.
pub fn rectify_words(
    words: &[WordTimestamp],
    word_replacements: Option<&HashMap<String, String>>,
    word_index_replacements: Option<&HashMap<String, String>>,
) -> WordReplacementResult {
    let (parsed_idx, mut invalid_idx_msgs) = parse_index_replacements(word_index_replacements);
    let mut res = apply_word_replacements(words, word_replacements, parsed_idx.as_ref());
    if !invalid_idx_msgs.is_empty() {
        invalid_idx_msgs.extend(res.unmatched);
        res.unmatched = invalid_idx_msgs;
    }
    res
}

/// Formats `get_video_captions` markdown output matching `mcp_server.py`.
pub fn format_captions_markdown(
    video_path: &Path,
    words: &[WordTimestamp],
    duration: f64,
    is_cached: bool,
    transcription_model: &str,
) -> String {
    let (formatted_lines, chunks) = format_words_into_caption_chunks(words, 3, 18);
    let full_text = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let basename = video_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("video");
    let status_tag = if is_cached {
        "Cached Transcript".to_string()
    } else {
        format!("Newly Transcribed ({transcription_model})")
    };

    let mut out = vec![
        format!("### Video Caption Transcript: `{basename}`"),
        format!(
            "**Status**: {status_tag} | **Duration**: {duration:.1}s | **Total Words**: {} | **Caption Chunks**: {}",
            words.len(),
            chunks.len()
        ),
        String::new(),
        "#### Numbered Caption Chunks:".to_string(),
        "```text".to_string(),
    ];
    out.extend(formatted_lines);
    out.extend([
        "```".to_string(),
        String::new(),
        "#### Continuous Speech Transcript:".to_string(),
        format!("> \"{full_text}\""),
        String::new(),
        "---".to_string(),
        "**How to rectify captions in chat:**".to_string(),
        "- To replace any misheard names or words, call `rectify_video_captions(video_path=..., word_replacements={\"wrong text\": \"correct text\"})`.".to_string(),
        "- Or pass `word_replacements` directly into `render_captions_video`.".to_string(),
        "- The cached/rectified words will be used automatically during rendering without re-running Whisper.".to_string(),
    ]);
    out.join("\n")
}

/// Formats `rectify_video_captions` warning or success markdown output.
pub fn format_rectification_markdown(
    video_path: &Path,
    res: &WordReplacementResult,
    original_words: &[WordTimestamp],
) -> String {
    let basename = video_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("video");

    if res.total_matched == 0 {
        let (formatted_lines, _) = format_words_into_caption_chunks(original_words, 3, 18);
        let full_text = original_words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let unmatched_desc = if res.unmatched.is_empty() {
            "• No replacements matched.".to_string()
        } else {
            res.unmatched
                .iter()
                .map(|u| format!("• {u}"))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let mut out = vec![
            format!("### Caption Rectification Warning: 0 Matches Found for `{basename}`"),
            String::new(),
            "**None of the requested phrases were found in the current transcript:**".to_string(),
            unmatched_desc,
            String::new(),
            "Tips for rectifying:".to_string(),
            "- Check the exact words and spelling in the numbered transcript chunks below."
                .to_string(),
            "- You can use word index replacement directly (e.g. `word_index_replacements={\"35\": \"fielding\"}`).".to_string(),
            "- Or specify a shorter unique substring (e.g. `word_replacements={\"feeling\": \"fielding\"}`).".to_string(),
            String::new(),
            "#### Current Numbered Caption Chunks (Unchanged):".to_string(),
            "```text".to_string(),
        ];
        out.extend(formatted_lines);
        out.extend([
            "```".to_string(),
            String::new(),
            "#### Current Full Transcript:".to_string(),
            format!("> \"{full_text}\""),
        ]);
        return out.join("\n");
    }

    let (formatted_lines, _) = format_words_into_caption_chunks(&res.words, 3, 18);
    let full_text = res
        .words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let changes_text = if res.logs.is_empty() {
        "Replacements applied.".to_string()
    } else {
        res.logs.join("\n")
    };
    let warnings_text = if res.unmatched.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n**Unmatched Phrases (0 occurrences found):**\n{}",
            res.unmatched
                .iter()
                .map(|u| format!("• {u}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };

    let mut out = vec![
        format!("### Captions Rectified Successfully for `{basename}`"),
        format!("**Total Replacements Applied**: {}", res.total_matched),
        String::new(),
        "**Changes Applied:**".to_string(),
        format!("{changes_text}{warnings_text}"),
        String::new(),
        "#### Updated Numbered Caption Chunks:".to_string(),
        "```text".to_string(),
    ];
    out.extend(formatted_lines);
    out.extend([
        "```".to_string(),
        String::new(),
        "#### Updated Full Transcript:".to_string(),
        format!("> \"{full_text}\""),
        String::new(),
        "---".to_string(),
        "Call `render_captions_video` with this `video_path` to reuse this rectified transcript without re-running Whisper.".to_string(),
    ]);
    out.join("\n")
}
