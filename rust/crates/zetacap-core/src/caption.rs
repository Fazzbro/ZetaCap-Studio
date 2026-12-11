use crate::preset::PresetChoreographer;
use crate::types::{
    CaptionChunk, CaptionLine, RenderSettings, RotoscopeWordMode, WordOverride, WordTimestamp,
};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Capitalizes the first character of a trimmed caption line while preserving remaining casing.
pub fn format_caption_text(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = String::with_capacity(trimmed.len());
            for ch in first.to_uppercase() {
                out.push(ch);
            }
            out.push_str(chars.as_str());
            out
        }
    }
}

/// Applies `WordOverride` entries onto transcript words, preserving timestamps and filtering `[DELETED]` words.
pub fn apply_word_overrides(
    words: &[WordTimestamp],
    overrides: &[WordOverride],
) -> Vec<(WordTimestamp, Option<WordOverride>)> {
    let mut by_idx: HashMap<usize, &WordOverride> = HashMap::new();
    for ov in overrides {
        by_idx.insert(ov.word_index, ov);
    }

    let mut result = Vec::with_capacity(words.len());
    for (pos, w) in words.iter().enumerate() {
        let lookup_idx = if w.index == 0 && pos > 0 { pos } else { w.index };
        let ov = by_idx.get(&lookup_idx).copied();

        if let Some(ov_ref) = ov {
            if ov_ref.rotoscope_override == RotoscopeWordMode::Deleted {
                continue;
            }
            let mut updated = w.clone();
            if let Some(ref txt) = ov_ref.text_override {
                let t = txt.trim();
                if !t.is_empty() {
                    updated.text = t.to_string();
                }
            }
            if !updated.text.trim().is_empty() {
                result.push((updated, Some(ov_ref.clone())));
            }
        } else if !w.text.trim().is_empty() {
            result.push((w.clone(), None));
        }
    }

    result
}

fn build_caption_line(items: &[(WordTimestamp, Option<WordOverride>)]) -> CaptionLine {
    let words: Vec<WordTimestamp> = items.iter().map(|(w, _)| w.clone()).collect();
    let raw_joined = words
        .iter()
        .map(|w| w.text.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let text = format_caption_text(&raw_joined);

    let mut font_override = None;
    let mut color_override = None;
    let mut x_nudge = 0.0;
    let mut y_nudge = 0.0;
    let mut rotoscope_override = RotoscopeWordMode::Normal;

    for (_, ov_opt) in items {
        if let Some(ov) = ov_opt {
            x_nudge += ov.x_nudge;
            y_nudge += ov.y_nudge;

            if font_override.is_none() {
                if let Some(ref f) = ov.font_override {
                    if WordOverride::is_valid_font_override(f) {
                        font_override = Some(f.trim().to_string());
                    }
                }
            }

            if color_override.is_none() {
                if let Some(ref c) = ov.color_override {
                    color_override = WordOverride::parse_color_stops(c);
                }
            }

            if rotoscope_override == RotoscopeWordMode::Normal
                && ov.rotoscope_override != RotoscopeWordMode::Normal
            {
                rotoscope_override = ov.rotoscope_override;
            }
        }
    }

    CaptionLine {
        text,
        words,
        font_override,
        color_override,
        x_nudge,
        y_nudge,
        rotoscope_override,
    }
}

/// Splits a slice of words into top and optional bottom `CaptionLine` according to `RenderSettings`.
pub fn format_chunk_lines(
    items: &[(WordTimestamp, Option<WordOverride>)],
    settings: &RenderSettings,
) -> (CaptionLine, Option<CaptionLine>) {
    let char_limit = settings.max_chars_per_line.max(10);
    let is_single_line = settings.lines_mode.is_single_line();

    if is_single_line || items.len() <= 1 {
        return (build_caption_line(items), None);
    }

    if items.len() == 2 {
        return (
            build_caption_line(&items[0..1]),
            Some(build_caption_line(&items[1..2])),
        );
    }

    let mut best_mid = 1usize;
    let mut min_diff = usize::MAX;

    for mid in 1..items.len() {
        let l1 = items[..mid]
            .iter()
            .map(|(w, _)| w.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        let l2 = items[mid..]
            .iter()
            .map(|(w, _)| w.text.trim())
            .collect::<Vec<_>>()
            .join(" ");

        let l1_chars = l1.chars().count();
        let l2_chars = l2.chars().count();

        if l1_chars > char_limit && mid > 1 {
            continue;
        }

        let diff = l1_chars.abs_diff(l2_chars);
        if diff < min_diff {
            min_diff = diff;
            best_mid = mid;
        }
    }

    (
        build_caption_line(&items[..best_mid]),
        Some(build_caption_line(&items[best_mid..])),
    )
}

/// Splits word timestamps into renderable `CaptionChunk`s with 1-line / 2-line stacked formatting and `WordOverride`s.
pub fn split_words_into_chunks(
    words: &[WordTimestamp],
    overrides: &[WordOverride],
    settings: &RenderSettings,
    choreographer: Option<&mut PresetChoreographer>,
) -> Vec<CaptionChunk> {
    let effective = apply_word_overrides(words, overrides);
    if effective.is_empty() {
        return Vec::new();
    }

    let chunk_size = settings.max_words_per_chunk.max(1);
    let raw_slices: Vec<&[(WordTimestamp, Option<WordOverride>)]> =
        effective.chunks(chunk_size).collect();

    let mut choreographer_opt = choreographer;
    if let Some(ref mut ch) = choreographer_opt {
        let word_groups: Vec<Vec<WordTimestamp>> = raw_slices
            .iter()
            .map(|sl| sl.iter().map(|(w, _)| w.clone()).collect())
            .collect();
        ch.plan_schedule(&word_groups);
    }

    let mut out = Vec::with_capacity(raw_slices.len());
    for (chunk_idx, slice) in raw_slices.iter().enumerate() {
        let chunk_words: Vec<WordTimestamp> = slice.iter().map(|(w, _)| w.clone()).collect();
        let start = chunk_words.first().map(|w| w.start).unwrap_or(0.0);
        let mut end = chunk_words.last().map(|w| w.end).unwrap_or(0.0);
        if end <= start {
            end = start + 0.1;
        }

        let (preset_index, effective_style) = if let Some(ref ch) = choreographer_opt {
            let p_idx = ch
                .chunk_assignments()
                .get(chunk_idx)
                .copied()
                .unwrap_or(0);
            let style = ch.get_style_for_chunk(chunk_idx, Some(settings));
            (p_idx, Some(style))
        } else {
            (0, None)
        };

        let style_ref = effective_style.as_ref().unwrap_or(settings);
        let (top_line, bottom_line) = format_chunk_lines(slice, style_ref);
        let raw_text = chunk_words
            .iter()
            .map(|w| w.text.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        out.push(CaptionChunk {
            chunk_index: chunk_idx,
            start,
            end,
            words: chunk_words,
            top_line,
            bottom_line,
            raw_text,
            preset_index,
            resolved_style: effective_style.map(Box::new),
        });
    }

    out
}

/// Formats seconds as `MM:SS.CC` for transcript review output.
pub fn format_timestamp(sec: f64) -> String {
    let sec = sec.max(0.0);
    let m = (sec / 60.0).floor() as u64;
    let mut s = (sec % 60.0).floor() as u64;
    let mut cs = ((sec % 1.0) * 100.0).round() as u64;
    if cs >= 100 {
        s += 1;
        cs = 0;
    }
    format!("{m:02}:{s:02}.{cs:02}")
}

/// Groups words into numbered transcript chunks respecting sentence punctuation, pauses (>0.45s), `max_words`, and `max_chars`.
/// Mirrors `mcp_server.py::format_words_into_caption_chunks`.
pub fn format_words_into_caption_chunks(
    words_list: &[WordTimestamp],
    max_words: usize,
    max_chars: usize,
) -> (Vec<String>, Vec<Vec<WordTimestamp>>) {
    let mut chunks: Vec<Vec<WordTimestamp>> = Vec::new();
    let mut curr_chunk: Vec<WordTimestamp> = Vec::new();
    let max_w = max_words.max(1);

    for (idx, w) in words_list.iter().enumerate() {
        let mut entry = w.clone();
        entry.index = idx;

        if let Some(prev) = curr_chunk.last() {
            let time_gap = w.start - prev.end;
            let curr_char_len: usize = curr_chunk
                .iter()
                .map(|x| x.text.chars().count())
                .sum::<usize>()
                + curr_chunk.len().saturating_sub(1);
            let ends_sentence = [".", "!", "?", ","]
                .iter()
                .any(|p| prev.text.trim_end().ends_with(p));

            if curr_chunk.len() >= max_w
                || curr_char_len >= max_chars
                || ends_sentence
                || time_gap > 0.45
            {
                chunks.push(std::mem::take(&mut curr_chunk));
            }
        }

        curr_chunk.push(entry);
    }

    if !curr_chunk.is_empty() {
        chunks.push(curr_chunk);
    }

    let mut formatted_lines = Vec::with_capacity(chunks.len());
    for (c_idx, chunk) in chunks.iter().enumerate() {
        let t_start = format_timestamp(chunk.first().map(|w| w.start).unwrap_or(0.0));
        let t_end = format_timestamp(chunk.last().map(|w| w.end).unwrap_or(0.0));
        let start_idx = chunk.first().map(|w| w.index).unwrap_or(0);
        let end_idx = chunk.last().map(|w| w.index).unwrap_or(0);
        let range_str = if start_idx == end_idx {
            format!("#{start_idx}")
        } else {
            format!("#{start_idx}-#{end_idx}")
        };
        let chunk_text = chunk
            .iter()
            .map(|x| x.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        formatted_lines.push(format!(
            "{:3}. [{} -> {}] ({:>7}): \"{}\"",
            c_idx + 1,
            t_start,
            t_end,
            range_str,
            chunk_text
        ));
    }

    (formatted_lines, chunks)
}

/// Normalizes a word token for phrase matching (strips punctuation, lowercases, normalizes smart apostrophes).
pub fn normalize_token(token: &str) -> String {
    token
        .replace(['\u{2019}', '\u{2018}'], "'")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Outcome of transcript word/phrase replacement.
#[derive(Debug, Clone, PartialEq)]
pub struct WordReplacementResult {
    pub words: Vec<WordTimestamp>,
    pub total_matched: usize,
    pub logs: Vec<String>,
    pub unmatched: Vec<String>,
}

fn trailing_punct_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"([.,!?;:]+)$").expect("valid trailing punct regex"))
}

/// Applies index-based and phrase-based transcript replacements while preserving micro-timing.
/// Mirrors `mcp_server.py::apply_word_replacements`.
pub fn apply_word_replacements(
    words_list: &[WordTimestamp],
    word_replacements: Option<&HashMap<String, String>>,
    word_index_replacements: Option<&HashMap<usize, String>>,
) -> WordReplacementResult {
    let mut words = words_list.to_vec();
    for (i, w) in words.iter_mut().enumerate() {
        w.index = i;
    }

    let mut total_matched = 0usize;
    let mut logs = Vec::new();
    let mut unmatched = Vec::new();

    if let Some(idx_map) = word_index_replacements {
        let mut keys: Vec<usize> = idx_map.keys().copied().collect();
        keys.sort_unstable();
        for idx in keys {
            if let Some(new_text) = idx_map.get(&idx) {
                if idx < words.len() {
                    let old_text = words[idx].text.clone();
                    let trimmed = new_text.trim().to_string();
                    words[idx].text = trimmed.clone();
                    total_matched += 1;
                    logs.push(format!(
                        "• Word #{idx} ('{old_text}') replaced with '{trimmed}'"
                    ));
                } else {
                    unmatched.push(format!(
                        "Word index #{idx} is out of range (0-{})",
                        words.len().saturating_sub(1)
                    ));
                }
            }
        }
    }

    if let Some(phrase_map) = word_replacements {
        let mut pairs: Vec<(&String, &String)> = phrase_map.iter().collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));

        let punct_re = trailing_punct_regex();

        for (target_phrase, repl_phrase) in pairs {
            let target_norm: Vec<String> = target_phrase
                .split_whitespace()
                .map(normalize_token)
                .filter(|s| !s.is_empty())
                .collect();
            let repl_tokens: Vec<String> = repl_phrase
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();

            if target_norm.is_empty() || repl_tokens.is_empty() {
                continue;
            }

            let n_target = target_norm.len();
            let mut phrase_matches = 0usize;
            let mut i = 0usize;

            while i + n_target <= words.len() {
                let window_matches = (0..n_target)
                    .all(|k| normalize_token(&words[i + k].text) == target_norm[k]);

                if window_matches {
                    phrase_matches += 1;
                    total_matched += 1;

                    let t_start = words[i].start;
                    let t_end = words[i + n_target - 1].end;
                    let total_dur = (t_end - t_start).max(0.05);

                    let orig_matched = words[i..i + n_target]
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");

                    let mut curr_repl_tokens = repl_tokens.clone();
                    let last_orig = &words[i + n_target - 1].text;
                    if let Some(cap) = punct_re.captures(last_orig) {
                        if let Some(last_tok) = curr_repl_tokens.last_mut() {
                            if !punct_re.is_match(last_tok) {
                                last_tok.push_str(&cap[1]);
                            }
                        }
                    }

                    let repl_joined = curr_repl_tokens.join(" ");
                    logs.push(format!(
                        "• Replaced '{orig_matched}' -> '{repl_joined}' at t={t_start:.2}s - {t_end:.2}s (words #{i}-#{})",
                        i + n_target - 1
                    ));

                    let mut new_span = Vec::with_capacity(curr_repl_tokens.len());
                    if curr_repl_tokens.len() == n_target {
                        for (k, tok) in curr_repl_tokens.into_iter().enumerate() {
                            new_span.push(WordTimestamp {
                                index: i + k,
                                text: tok,
                                start: words[i + k].start,
                                end: words[i + k].end,
                                confidence: words[i + k].confidence,
                            });
                        }
                    } else {
                        let dur_per_word = total_dur / (curr_repl_tokens.len() as f64);
                        for (r_idx, tok) in curr_repl_tokens.into_iter().enumerate() {
                            let w_s = ((t_start + (r_idx as f64) * dur_per_word) * 1000.0).round()
                                / 1000.0;
                            let w_e = ((t_start + ((r_idx + 1) as f64) * dur_per_word) * 1000.0)
                                .round()
                                / 1000.0;
                            new_span.push(WordTimestamp {
                                index: i + r_idx,
                                text: tok,
                                start: w_s,
                                end: w_e,
                                confidence: None,
                            });
                        }
                    }

                    let advance = new_span.len();
                    words.splice(i..i + n_target, new_span);
                    i += advance;
                } else {
                    i += 1;
                }
            }

            if phrase_matches == 0 {
                unmatched.push(format!(
                    "Phrase \"{target_phrase}\" not found in transcript"
                ));
            }
        }
    }

    for (idx, w) in words.iter_mut().enumerate() {
        w.index = idx;
    }

    WordReplacementResult {
        words,
        total_matched,
        logs,
        unmatched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_token_and_format_timestamp() {
        assert_eq!(normalize_token("ZetaCap’s!"), "zetacaps");
        assert_eq!(normalize_token("  ‘Hello-World’ "), "helloworld");
        assert_eq!(format_timestamp(0.0), "00:00.00");
        assert_eq!(format_timestamp(65.999), "01:06.00");
    }

    #[test]
    fn test_uneven_phrase_replacement_preserves_punctuation_and_span() {
        let words = vec![
            WordTimestamp::new(0, "use", 0.0, 0.2),
            WordTimestamp::new(1, "AI.", 0.2, 0.8),
        ];
        let mut repl = HashMap::new();
        repl.insert("ai".to_string(), "Artificial Intelligence".to_string());
        let res = apply_word_replacements(&words, Some(&repl), None);
        assert_eq!(res.total_matched, 1);
        assert_eq!(res.words.len(), 3);
        assert_eq!(res.words[1].text, "Artificial");
        assert_eq!(res.words[2].text, "Intelligence.");
        assert!((res.words[1].start - 0.2).abs() < 1e-6);
        assert!((res.words[2].end - 0.8).abs() < 1e-6);
    }

    #[test]
    fn test_word_override_with_nonzero_sliced_index_does_not_collide_with_pos() {
        let words = vec![WordTimestamp::new(5, "keep", 1.0, 1.5)];
        let overrides = vec![WordOverride {
            word_index: 0,
            rotoscope_override: RotoscopeWordMode::Deleted,
            ..Default::default()
        }];
        let out = apply_word_overrides(&words, &overrides);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0.text, "keep");
    }
}
