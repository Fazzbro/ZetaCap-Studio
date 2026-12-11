//! Google `Gemini Transcribe 1` (`gemini-transcribe-1`) BYOK cloud transcription client.
//!
//! Extracts compact 16 kHz mono MP3 audio via FFmpeg, uploads via the Gemini Files API,
//! requests word-level timestamps in 93 languages (with optional custom vocabulary biasing),
//! and caches the result in `TranscriptCache`.

use crate::error::{AiError, Result};
use crate::whisper::{TranscriptCache, TranscriptCacheEntry, TranscriptionOutput};
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;
use zetacap_core::{probe_duration_with_bin, WordTimestamp};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn configure_cmd(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

fn extract_compact_mp3(media_path: &Path, out_mp3: &Path) -> Result<()> {
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y")
        .arg("-i")
        .arg(media_path)
        .arg("-vn")
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg("16000")
        .arg("-b:a")
        .arg("48k")
        .arg(out_mp3);
    configure_cmd(&mut cmd);

    let out = cmd
        .output()
        .map_err(|e| AiError::Transcription(format!("Failed spawning ffmpeg: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AiError::Transcription(format!(
            "FFmpeg audio extraction failed: {stderr}"
        )));
    }
    Ok(())
}

fn parse_gemini_time_secs(val: &serde_json::Value) -> Option<f64> {
    if let Some(n) = val.as_f64() {
        return n.is_finite().then_some(n);
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        let num_str = trimmed.strip_suffix('s').unwrap_or(trimmed).trim();
        if let Ok(n) = num_str.parse::<f64>() {
            return n.is_finite().then_some(n);
        }
    }
    None
}

/// Extracts native word-level timestamps from Gemini Transcribe 1 `word_info` annotations
/// inside Interactions API `outputs` or `steps[*].content[*].annotations`.
pub fn extract_word_info_annotations(val: &serde_json::Value) -> Option<Vec<WordTimestamp>> {
    for container_key in ["outputs", "steps"] {
        let Some(items) = val.get(container_key).and_then(|v| v.as_array()) else {
            continue;
        };
        let mut words = Vec::new();
        let mut prev_end = 0.0_f64;

        let mut collect_annotations = |anns: &[serde_json::Value]| {
            for ann in anns {
                let text = ann
                    .get("text")
                    .or_else(|| ann.get("word"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if text.is_empty() {
                    continue;
                }
                let start_opt = ann
                    .get("start_offset")
                    .or_else(|| ann.get("start_time"))
                    .or_else(|| ann.get("start"))
                    .and_then(parse_gemini_time_secs);
                let end_opt = ann
                    .get("end_offset")
                    .or_else(|| ann.get("end_time"))
                    .or_else(|| ann.get("end"))
                    .and_then(parse_gemini_time_secs);

                if start_opt.is_none() && end_opt.is_none() {
                    continue;
                }

                let start = start_opt.unwrap_or(prev_end).max(0.0);
                let end = end_opt.unwrap_or(start + 0.25).max(start + 0.02);
                prev_end = end;

                words.push(WordTimestamp {
                    index: words.len(),
                    text,
                    start,
                    end,
                    confidence: None,
                });
            }
        };

        for item in items {
            if let Some(anns) = item.get("annotations").and_then(|v| v.as_array()) {
                collect_annotations(anns);
            }
            if let Some(parts) = item.get("content").and_then(|v| v.as_array()) {
                for part in parts {
                    if let Some(anns) = part.get("annotations").and_then(|v| v.as_array()) {
                        collect_annotations(anns);
                    }
                }
            }
        }

        if !words.is_empty() {
            return Some(words);
        }
    }

    None
}

/// Parses a JSON array (or markdown-fenced JSON array) of `{word, start, end}` objects
/// returned by `gemini-transcribe-1` into normalized `WordTimestamp` items.
pub fn parse_gemini_word_timestamps(raw_text: &str) -> Result<Vec<WordTimestamp>> {
    let trimmed = raw_text.trim();
    let json_slice = if let Some(start) = trimmed.find('[') {
        if let Some(end) = trimmed.rfind(']') {
            &trimmed[start..=end]
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let arr: Vec<serde_json::Value> = serde_json::from_str(json_slice).map_err(|e| {
        AiError::Transcription(format!(
            "Failed parsing Gemini word timestamps JSON: {e}"
        ))
    })?;

    let mut words = Vec::with_capacity(arr.len());
    let mut prev_end = 0.0_f64;

    for item in arr {
        let text = item
            .get("word")
            .or_else(|| item.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let start = item
            .get("start")
            .and_then(|v| v.as_f64())
            .unwrap_or(prev_end)
            .max(0.0);
        let end = item
            .get("end")
            .and_then(|v| v.as_f64())
            .unwrap_or(start + 0.25)
            .max(start + 0.02);
        prev_end = end;

        words.push(WordTimestamp {
            index: words.len(),
            text,
            start,
            end,
            confidence: None,
        });
    }

    Ok(words)
}

/// Extracts model text across Gemini `generateContent` (`candidates`) and Interactions API
/// (`outputs`, `steps`, `output_text`) REST response schemas.
pub fn extract_text_from_gemini_json(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.get("output_text").and_then(|v| v.as_str()) {
        if !s.trim().is_empty() {
            return Some(s.to_string());
        }
    }

    // Interactions API `outputs`: [{ "type": "text", "text": "..." }] or [{ "content": [...] }]
    if let Some(outputs) = val.get("outputs").and_then(|v| v.as_array()) {
        for item in outputs.iter().rev() {
            if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                if !t.trim().is_empty() {
                    return Some(t.to_string());
                }
            }
            if let Some(parts) = item.get("content").and_then(|v| v.as_array()) {
                for p in parts {
                    if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            return Some(t.to_string());
                        }
                    }
                }
            }
        }
    }

    // Interactions API `steps`: [{ "step_type": "model_output", "content": [{ "type": "text", "text": "..." }] }]
    if let Some(steps) = val.get("steps").and_then(|v| v.as_array()) {
        for step in steps.iter().rev() {
            if let Some(parts) = step.get("content").and_then(|v| v.as_array()) {
                for p in parts {
                    if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            return Some(t.to_string());
                        }
                    }
                }
            }
        }
    }

    // Standard `generateContent` `candidates`
    if let Some(t) = val
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.get(0))
        .and_then(|p| p.get("text"))
        .and_then(|t| t.as_str())
    {
        if !t.trim().is_empty() {
            return Some(t.to_string());
        }
    }

    None
}

/// Transcribes `media_path` using Google's `gemini-transcribe-1` API with a user-supplied API key.
pub fn transcribe_with_gemini(
    media_path: &Path,
    api_key: &str,
    custom_vocabulary: &[String],
    cache: Option<&TranscriptCache>,
) -> Result<TranscriptionOutput> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AiError::Transcription(
            "Google AI Studio API key is empty. Add your key in Media -> Gemini Transcribe 1."
                .to_string(),
        ));
    }
    if !media_path.is_file() {
        return Err(AiError::Transcription(format!(
            "Media file not found: {}",
            media_path.display()
        )));
    }

    let duration_sec = probe_duration_with_bin(media_path, "ffprobe").unwrap_or(0.0);

    // 1. Extract compact 16kHz mono MP3
    let tmp_mp3 = NamedTempFile::with_suffix(".mp3")
        .map_err(|e| AiError::Transcription(format!("Temp file error: {e}")))?;
    extract_compact_mp3(media_path, tmp_mp3.path())?;
    let audio_bytes = std::fs::read(tmp_mp3.path())
        .map_err(|e| AiError::Transcription(format!("Failed reading audio: {e}")))?;

    // 2. Upload via Gemini Files API (raw upload protocol)
    let upload_url = format!(
        "https://generativelanguage.googleapis.com/upload/v1beta/files?key={key}"
    );
    let upload_resp = ureq::post(&upload_url)
        .set("X-Goog-Upload-Protocol", "raw")
        .set("X-Goog-Upload-Command", "start, upload, finalize")
        .set("X-Goog-Upload-Header-Content-Length", &audio_bytes.len().to_string())
        .set("X-Goog-Upload-Header-Content-Type", "audio/mpeg")
        .set("Content-Type", "audio/mpeg")
        .send_bytes(&audio_bytes)
        .map_err(|e| AiError::Transcription(format!("Gemini file upload failed: {e}")))?;

    let upload_json: serde_json::Value = upload_resp
        .into_json()
        .map_err(|e| AiError::Transcription(format!("Gemini upload JSON error: {e}")))?;

    let file_uri = upload_json
        .get("file")
        .and_then(|f| f.get("uri"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| {
            AiError::Transcription("Gemini upload response missing file.uri".to_string())
        })?
        .to_string();

    // 3. Call gemini-transcribe-1 requesting word-level JSON timestamps
    let vocab_note = if custom_vocabulary.is_empty() {
        String::new()
    } else {
        format!(
            " Prioritize these exact spellings/terms if spoken: {}.",
            custom_vocabulary.join(", ")
        )
    };
    let prompt = format!(
        "Transcribe this audio accurately in its spoken language with exact word-level timestamps. \
        Return ONLY a JSON array of objects with keys \"word\" (string), \"start\" (number in seconds), \
        and \"end\" (number in seconds).{vocab_note}"
    );

    let gen_url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={key}"
    );
    let body = serde_json::json!({
        "contents": [{
            "parts": [
                { "file_data": { "mime_type": "audio/mpeg", "file_uri": file_uri } },
                { "text": prompt }
            ]
        }],
        "generationConfig": {
            "responseMimeType": "application/json",
            "temperature": 0.0
        }
    });

    // Try Gemini Transcribe 1 via Interactions API with verbatim + word-level timestamp annotations;
    // fallback to Gemini 2.5 Flash generateContent only when the Interactions endpoint is unavailable.
    let interactions_url = "https://generativelanguage.googleapis.com/v1beta/interactions";
    let mut transcription_config = serde_json::json!({
        "mode": {
            "type": "verbatim",
            "timestamp_granularities": ["word"]
        }
    });
    let clean_vocab: Vec<String> = custom_vocabulary
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(1000)
        .collect();
    if !clean_vocab.is_empty() {
        transcription_config["custom_vocabulary"] = serde_json::json!(clean_vocab);
    }

    let interactions_body = serde_json::json!({
        "model": "gemini-transcribe-1",
        "input": [
            { "type": "audio", "uri": file_uri }
        ],
        "generation_config": {
            "transcription_config": transcription_config
        }
    });

    let mut gen_json: serde_json::Value = match ureq::post(interactions_url)
        .set("x-goog-api-key", key)
        .send_json(interactions_body)
    {
        Ok(resp) => resp.into_json().map_err(|e| {
            AiError::Transcription(format!("Gemini Interactions JSON error: {e}"))
        })?,
        Err(ureq::Error::Status(code, r)) if matches!(code, 400 | 401 | 403) => {
            let err_body = r.into_string().unwrap_or_default();
            return Err(AiError::Transcription(format!(
                "Gemini Transcribe 1 HTTP {code}: {err_body}"
            )));
        }
        Err(_) => {
            let resp = match ureq::post(&gen_url).send_json(body) {
                Ok(r) => r,
                Err(ureq::Error::Status(code, r)) => {
                    let err_body = r.into_string().unwrap_or_default();
                    return Err(AiError::Transcription(format!(
                        "Gemini API HTTP {code}: {err_body}"
                    )));
                }
                Err(e) => {
                    return Err(AiError::Transcription(format!(
                        "Gemini request failed: {e}"
                    )));
                }
            };
            resp.into_json().map_err(|e| {
                AiError::Transcription(format!("Gemini response JSON error: {e}"))
            })?
        }
    };

    // Poll Interactions API if status is in_progress / queued
    for _ in 0..180 {
        let status = gen_json
            .get("status")
            .and_then(|s| s.as_str())
            .unwrap_or("");
        if status == "failed" || status == "cancelled" {
            return Err(AiError::Transcription(format!(
                "Gemini interaction {status}: {gen_json}"
            )));
        }
        if status != "in_progress" && status != "queued" {
            break;
        }
        let Some(id) = gen_json.get("id").and_then(|v| v.as_str()) else {
            break;
        };
        std::thread::sleep(std::time::Duration::from_secs(1));
        let poll_url = format!(
            "https://generativelanguage.googleapis.com/v1beta/interactions/{id}"
        );
        if let Ok(resp) = ureq::get(&poll_url).set("x-goog-api-key", key).call() {
            if let Ok(next_json) = resp.into_json::<serde_json::Value>() {
                gen_json = next_json;
            }
        }
    }

    let words = if let Some(annotated_words) = extract_word_info_annotations(&gen_json) {
        annotated_words
    } else {
        let text_out = extract_text_from_gemini_json(&gen_json).ok_or_else(|| {
            AiError::Transcription(format!(
                "Gemini response contained no word timestamps or text: {gen_json}"
            ))
        })?;
        parse_gemini_word_timestamps(&text_out)?
    };

    // 4. Persist to shared TranscriptCache so downstream render/rectify reuses it
    let mut cache_path = None;
    if let Some(c) = cache {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let entry = TranscriptCacheEntry {
            video_path: media_path.to_string_lossy().into_owned(),
            video_duration: duration_sec,
            transcription_model: "gemini-transcribe-1".to_string(),
            words: words.clone(),
            updated_at: now,
            history: Vec::new(),
        };
        if let Ok(saved_p) = c.save(media_path, &entry) {
            cache_path = Some(saved_p);
        }
    }

    Ok(TranscriptionOutput {
        words,
        duration_sec,
        from_cache: false,
        model_size: "gemini-transcribe-1".to_string(),
        cache_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gemini_word_timestamps_with_markdown_fence() {
        let raw = "```json\n[\n  {\"word\": \"Hola\", \"start\": 0.1, \"end\": 0.4},\n  {\"word\": \"mundo\", \"start\": 0.45, \"end\": 0.9}\n]\n```";
        let words = parse_gemini_word_timestamps(raw).unwrap();
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "Hola");
        assert!((words[1].end - 0.9).abs() < 1e-6);
    }

    #[test]
    fn extracts_text_from_interactions_steps_and_outputs() {
        let steps_json = serde_json::json!({
            "id": "v1_abc",
            "status": "completed",
            "steps": [{
                "step_type": "model_output",
                "content": [{ "type": "text", "text": "[{\"word\":\"Hi\",\"start\":0.1,\"end\":0.3}]" }]
            }]
        });
        assert!(extract_text_from_gemini_json(&steps_json).is_some());

        let outputs_json = serde_json::json!({
            "id": "v1_def",
            "status": "completed",
            "outputs": [{ "type": "text", "text": "[{\"word\":\"Yo\",\"start\":0.0,\"end\":0.2}]" }]
        });
        assert!(extract_text_from_gemini_json(&outputs_json).is_some());
    }

    #[test]
    fn extracts_native_word_info_annotations_with_offset_strings() {
        let resp = serde_json::json!({
            "id": "v1_word_info",
            "status": "completed",
            "steps": [{
                "type": "model_output",
                "content": [{
                    "type": "text",
                    "text": "I left my $30,000 business",
                    "annotations": [
                        {
                            "type": "word_info",
                            "text": "I",
                            "start_offset": "0.080s",
                            "end_offset": "0.200s"
                        },
                        {
                            "type": "word_info",
                            "text": "$30,000",
                            "start_offset": "0.640s",
                            "end_offset": "1.600s"
                        }
                    ]
                }]
            }]
        });
        let words = extract_word_info_annotations(&resp).expect("expected word_info words");
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "I");
        assert!((words[0].start - 0.08).abs() < 1e-6);
        assert!((words[0].end - 0.2).abs() < 1e-6);
        assert_eq!(words[1].text, "$30,000");
        assert!((words[1].start - 0.64).abs() < 1e-6);
        assert!((words[1].end - 1.6).abs() < 1e-6);
    }

    #[test]
    fn ignores_untimed_phrase_word_info_annotations() {
        let resp = serde_json::json!({
            "id": "v1_untimed",
            "status": "completed",
            "steps": [{
                "type": "model_output",
                "content": [{
                    "type": "text",
                    "text": "Hello world",
                    "annotations": [{
                        "type": "word_info",
                        "start_index": 0,
                        "end_index": 11,
                        "text": "Hello world"
                    }]
                }]
            }]
        });
        assert!(extract_word_info_annotations(&resp).is_none());
    }
}
