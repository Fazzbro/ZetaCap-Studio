//! Pure application & UI state for ZetaCap Studio.
//!
//! Separated from `egui` rendering so all word-editing, preset choreography,
//! per-word override locking, Prep Studio trimming, MCP sync, and render-config
//! serialization logic can be unit-tested deterministically without a display server.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zetacap_core::{
    apply_word_replacements, get_installed_presets, load_preset_file, resolve_preset_path,
    save_preset_json, save_zeta_bundle, AppConfig, AudioSegment, PresetChoreographyMode,
    PresetInfo, RenderSettings, RotoscopeWordMode, WordOverride, WordTimestamp, ZoomKeyframe,
};

/// Debounce delay before auto-triggering a background style preview render.
pub const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(800);

/// Top-level screen in the studio window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenMode {
    PrepStudio,
    #[default]
    CaptionStudio,
}

/// The 5 left-sidebar settings tabs matching `project/ui/settings_panel.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Media,
    Typography,
    ThreeDColor,
    AiFx,
    AudioSfx,
}

impl SettingsTab {
    pub const ALL: [Self; 5] = [
        Self::Media,
        Self::Typography,
        Self::ThreeDColor,
        Self::AiFx,
        Self::AudioSfx,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Media => "Media",
            Self::Typography => "Typography",
            Self::ThreeDColor => "3D & Color",
            Self::AiFx => "AI FX",
            Self::AudioSfx => "Audio SFX",
        }
    }
}

/// Fields synced to per-word overrides when `override_active` is true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideField {
    Font1,
    Font2,
    ColorT1,
    ColorT2,
    OffsetX,
    OffsetY,
}

/// Single row in the Interactive Word Editor table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordRow {
    pub id: usize,
    pub word: String,
    pub start: f64,
    pub end: f64,
    pub color: String,
    pub font: String,
    pub x_nudge: f64,
    pub y_nudge: f64,
    pub rotoscope: RotoscopeWordMode,
}

impl WordRow {
    pub fn from_timestamp(w: &WordTimestamp) -> Self {
        Self {
            id: w.index,
            word: w.text.clone(),
            start: w.start,
            end: w.end,
            color: "Default".to_string(),
            font: "None".to_string(),
            x_nudge: 0.0,
            y_nudge: 0.0,
            rotoscope: RotoscopeWordMode::Normal,
        }
    }

    pub fn to_word_timestamp(&self, idx: usize) -> WordTimestamp {
        WordTimestamp {
            index: idx,
            text: self.word.clone(),
            start: self.start,
            end: self.end,
            confidence: None,
        }
    }

    pub fn to_word_override(&self, idx: usize) -> Option<WordOverride> {
        let has_color = WordOverride::parse_color_stops(&self.color).is_some();
        let has_font = WordOverride::is_valid_font_override(&self.font);
        let has_nudge = self.x_nudge.abs() > 1e-6 || self.y_nudge.abs() > 1e-6;
        let has_roto = self.rotoscope != RotoscopeWordMode::Normal;

        if !has_color && !has_font && !has_nudge && !has_roto {
            return None;
        }

        Some(WordOverride {
            word_index: idx,
            text_override: None,
            font_override: if has_font {
                Some(self.font.trim().to_string())
            } else {
                None
            },
            color_override: if has_color {
                Some(self.color.trim().to_string())
            } else {
                None
            },
            x_nudge: self.x_nudge,
            y_nudge: self.y_nudge,
            rotoscope_override: self.rotoscope,
        })
    }

    pub fn reset_overrides(&mut self) {
        self.color = "Default".to_string();
        self.font = "None".to_string();
        self.x_nudge = 0.0;
        self.y_nudge = 0.0;
        self.rotoscope = RotoscopeWordMode::Normal;
    }
}

/// Bounded undo/redo stack for word table edits.
#[derive(Debug, Clone, Default)]
pub struct WordHistory {
    undo_stack: Vec<Vec<WordRow>>,
    redo_stack: Vec<Vec<WordRow>>,
}

impl WordHistory {
    const MAX_ENTRIES: usize = 100;

    pub fn push(&mut self, snapshot: Vec<WordRow>) {
        self.redo_stack.clear();
        self.undo_stack.push(snapshot);
        if self.undo_stack.len() > Self::MAX_ENTRIES {
            self.undo_stack.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self, current: Vec<WordRow>) -> Option<Vec<WordRow>> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, current: Vec<WordRow>) -> Option<Vec<WordRow>> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(current);
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

/// Video clip item with trim segments in Prep Studio.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepVideoItem {
    pub path: PathBuf,
    pub duration_sec: f64,
    pub segments: Vec<(f64, f64)>,
}

impl PrepVideoItem {
    pub fn new(path: PathBuf, duration_sec: f64) -> Self {
        let safe_dur = if duration_sec > 0.0 {
            duration_sec
        } else {
            10.0
        };
        Self {
            path,
            duration_sec: safe_dur,
            segments: vec![(0.0, safe_dur)],
        }
    }

    pub fn filename(&self) -> String {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video")
            .to_string()
    }

    /// Splits whichever segment contains `t` into `(start, t)` and `(t, end)`.
    pub fn split_at(&mut self, t: f64) -> bool {
        for i in 0..self.segments.len() {
            let (s, e) = self.segments[i];
            if s + 0.01 < t && t < e - 0.01 {
                self.segments.remove(i);
                self.segments.insert(i, (t, e));
                self.segments.insert(i, (s, t));
                return true;
            }
        }
        false
    }
}

/// State for Screen 0 (Video Prep Studio).
#[derive(Debug, Clone)]
pub struct PrepStudioState {
    pub videos: Vec<PrepVideoItem>,
    pub selected_video_idx: Option<usize>,
    pub selected_segment_idx: Option<usize>,
    pub music_path: Option<PathBuf>,
    pub music_volume: f32,
    pub playhead_sec: f64,
    pub silence_dialog_open: bool,
    pub silence_mode_podcast: bool,
    pub silence_aggression_db: i32,
}

impl Default for PrepStudioState {
    fn default() -> Self {
        Self {
            videos: Vec::new(),
            selected_video_idx: None,
            selected_segment_idx: None,
            music_path: None,
            music_volume: 0.50,
            playhead_sec: 0.0,
            silence_dialog_open: false,
            silence_mode_podcast: false,
            silence_aggression_db: -35,
        }
    }
}

impl PrepStudioState {
    pub fn add_video(&mut self, path: PathBuf, duration_sec: f64) {
        self.videos.push(PrepVideoItem::new(path, duration_sec));
        if self.selected_video_idx.is_none() {
            self.selected_video_idx = Some(0);
            self.selected_segment_idx = Some(0);
        }
    }

    pub fn reset(&mut self) {
        self.videos.clear();
        self.selected_video_idx = None;
        self.selected_segment_idx = None;
        self.music_path = None;
        self.music_volume = 0.50;
        self.playhead_sec = 0.0;
    }

    pub fn active_video(&self) -> Option<&PrepVideoItem> {
        self.selected_video_idx.and_then(|i| self.videos.get(i))
    }

    pub fn active_video_mut(&mut self) -> Option<&mut PrepVideoItem> {
        self.selected_video_idx.and_then(|i| self.videos.get_mut(i))
    }

    pub fn split_active_at_playhead(&mut self) -> Result<(), String> {
        let t = self.playhead_sec;
        let Some(item) = self.active_video_mut() else {
            return Err("Select a video to preview first!".to_string());
        };
        if item.split_at(t) {
            Ok(())
        } else {
            Err(format!(
                "Timestamp {t:.2}s is not within any active segment!"
            ))
        }
    }

    pub fn delete_selected_segment(&mut self) -> Result<(), String> {
        let Some(seg_idx) = self.selected_segment_idx else {
            return Err("Select a segment first.".to_string());
        };
        let Some(item) = self.active_video_mut() else {
            return Err("No active video selected.".to_string());
        };
        if item.segments.len() <= 1 {
            return Err(
                "Cannot delete the only segment. Remove the video instead.".to_string(),
            );
        }
        if seg_idx < item.segments.len() {
            item.segments.remove(seg_idx);
            self.selected_segment_idx = Some(seg_idx.min(item.segments.len().saturating_sub(1)));
        }
        Ok(())
    }

    pub fn apply_silence_segments(&mut self, segments: &[AudioSegment]) {
        if segments.is_empty() {
            return;
        }
        if let Some(item) = self.active_video_mut() {
            item.segments = segments.iter().map(|s| (s.start, s.end)).collect();
            self.selected_segment_idx = Some(0);
        }
    }
}

/// Active background worker job status shown in the UI progress bar.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerProgressState {
    pub kind: WorkerKind,
    pub fraction: f32,
    pub message: String,
    pub cancel_requested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerKind {
    Transcription,
    FaceTracking,
    SilenceCheck,
    VideoRender,
    PrepCompile,
}

impl WorkerKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Transcription => "Transcribing Video",
            Self::FaceTracking => "Face Tracking Analysis",
            Self::SilenceCheck => "Checking Silences",
            Self::VideoRender => "Rendering Final Video",
            Self::PrepCompile => "Compiling Master Video",
        }
    }
}

/// Toast/status notification banner.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusNotice {
    pub is_error: bool,
    pub text: String,
}

/// Incoming `mcp_sync.json` event matching `project/ui/main_window.py::_poll_mcp_sync`.
#[derive(Debug, Clone, Deserialize)]
pub struct McpSyncEvent {
    #[serde(default)]
    pub timestamp: f64,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// Central pure-Rust state for ZetaCap Studio.
#[derive(Debug)]
pub struct StudioState {
    pub app_config: AppConfig,
    pub screen: ScreenMode,
    pub active_tab: SettingsTab,
    pub settings: RenderSettings,

    // Discovered resources
    pub available_fonts: Vec<String>,
    pub installed_presets: Vec<PresetInfo>,

    // Per-word editor & override mode
    pub words: Vec<WordRow>,
    pub selected_rows: BTreeSet<usize>,
    pub word_search_query: String,
    pub word_replace_query: String,
    pub search_only_mode: bool,
    pub new_word_draft: String,
    pub history: WordHistory,
    pub override_active: bool,
    pub global_settings_cache: Option<RenderSettings>,

    // Preset editing banner
    pub current_editing_preset: Option<PathBuf>,

    // Preview state
    pub preview_timestamp_sec: f64,
    pub video_duration_sec: f64,
    pub show_raw_video: bool,
    pub preview_dirty_since: Option<Instant>,
    pub last_preview_size: Option<(u32, u32)>,
    pub preview_caption_summary: String,

    // Prep studio
    pub prep: PrepStudioState,

    // Diagnostics / results from background workers
    pub detected_face_keyframes: Vec<ZoomKeyframe>,
    pub silence_segments: Vec<AudioSegment>,
    pub last_render_output: Option<PathBuf>,

    // Active workers
    pub active_blocking_worker: Option<WorkerProgressState>,
    pub preview_in_flight: bool,

    // Modals & notifications
    pub paths_modal_open: bool,
    pub paths_draft: AppConfig,
    pub confirm_reset_open: bool,
    pub notice: Option<StatusNotice>,

    // MCP sync polling
    pub last_mcp_timestamp: f64,
}

impl StudioState {
    pub fn new(app_config: AppConfig) -> Self {
        let available_fonts = app_config.get_available_fonts();
        let installed_presets = filtered_installed_presets(&app_config);
        let paths_draft = app_config.clone();

        Self {
            app_config,
            screen: ScreenMode::CaptionStudio,
            active_tab: SettingsTab::Media,
            settings: RenderSettings::default(),
            available_fonts,
            installed_presets,
            words: Vec::new(),
            selected_rows: BTreeSet::new(),
            word_search_query: String::new(),
            word_replace_query: String::new(),
            search_only_mode: false,
            new_word_draft: String::new(),
            history: WordHistory::default(),
            override_active: false,
            global_settings_cache: None,
            current_editing_preset: None,
            preview_timestamp_sec: 0.0,
            video_duration_sec: 10.0,
            show_raw_video: false,
            preview_dirty_since: Some(Instant::now()),
            last_preview_size: None,
            preview_caption_summary: String::new(),
            prep: PrepStudioState::default(),
            detected_face_keyframes: Vec::new(),
            silence_segments: Vec::new(),
            last_render_output: None,
            active_blocking_worker: None,
            preview_in_flight: false,
            paths_modal_open: false,
            paths_draft,
            confirm_reset_open: false,
            notice: None,
            last_mcp_timestamp: 0.0,
        }
    }

    pub fn refresh_resources(&mut self) {
        self.available_fonts = self.app_config.get_available_fonts();
        self.installed_presets = filtered_installed_presets(&self.app_config);
    }

    pub fn mark_preview_dirty(&mut self) {
        self.preview_dirty_since = Some(Instant::now());
    }

    pub fn set_notice(&mut self, is_error: bool, text: impl Into<String>) {
        self.notice = Some(StatusNotice {
            is_error,
            text: text.into(),
        });
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// Populates word table from Whisper transcription while resetting history & selection.
    pub fn populate_words(&mut self, words: &[WordTimestamp]) {
        self.clear_word_selection();
        self.words = words.iter().map(WordRow::from_timestamp).collect();
        for (idx, row) in self.words.iter_mut().enumerate() {
            row.id = idx;
        }
        self.history.clear();
        self.mark_preview_dirty();
    }

    /// Returns the indices of rows matching the search filter.
    pub fn filtered_row_indices(&self) -> Vec<usize> {
        let q = self.word_search_query.trim().to_lowercase();
        if q.is_empty() {
            return (0..self.words.len()).collect();
        }
        self.words
            .iter()
            .enumerate()
            .filter(|(_, r)| r.word.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect()
    }

    /// Edits the word text at `row_idx`, pushing an undo snapshot and preserving Whisper timestamps.
    pub fn edit_word_text(&mut self, row_idx: usize, new_text: String) {
        let Some(row) = self.words.get(row_idx) else {
            return;
        };
        if row.word == new_text {
            return;
        }
        self.history.push(self.words.clone());
        if let Some(row_mut) = self.words.get_mut(row_idx) {
            row_mut.word = new_text;
        }
        self.mark_preview_dirty();
    }

    /// Edits the Whisper start/end timestamps at `row_idx`, clamping `end >= start`.
    pub fn edit_word_timestamps(&mut self, row_idx: usize, start: f64, end: f64) {
        let Some(row) = self.words.get(row_idx) else {
            return;
        };
        let safe_start = start.max(0.0);
        let safe_end = end.max(safe_start);
        if (row.start - safe_start).abs() < 1e-6 && (row.end - safe_end).abs() < 1e-6 {
            return;
        }
        self.history.push(self.words.clone());
        if let Some(row_mut) = self.words.get_mut(row_idx) {
            row_mut.start = safe_start;
            row_mut.end = safe_end;
        }
        self.mark_preview_dirty();
    }

    /// Edits a per-word override field directly in the table cell.
    pub fn edit_word_cell_override(
        &mut self,
        row_idx: usize,
        color: Option<String>,
        font: Option<String>,
        x_nudge: Option<f64>,
        y_nudge: Option<f64>,
        rotoscope: Option<RotoscopeWordMode>,
    ) {
        let Some(row) = self.words.get(row_idx) else {
            return;
        };
        let mut updated = row.clone();
        if let Some(c) = color {
            updated.color = c;
        }
        if let Some(f) = font {
            updated.font = f;
        }
        if let Some(x) = x_nudge {
            updated.x_nudge = x;
        }
        if let Some(y) = y_nudge {
            updated.y_nudge = y;
        }
        if let Some(r) = rotoscope {
            updated.rotoscope = r;
        }
        if updated == *row {
            return;
        }
        self.history.push(self.words.clone());
        self.words[row_idx] = updated;
        self.mark_preview_dirty();
    }

    /// Adds a word after `after_row` (or at the end) without mutating existing Whisper timestamps.
    pub fn add_word(&mut self, after_row: Option<usize>, text: impl Into<String>) {
        let text = text.into().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.history.push(self.words.clone());

        let insert_idx = after_row
            .map(|i| (i + 1).min(self.words.len()))
            .unwrap_or(self.words.len());

        let (start, end) = if self.words.is_empty() {
            (0.0, 0.40)
        } else if insert_idx == 0 {
            let next_start = self.words[0].start;
            let s = (next_start - 0.35).max(0.0);
            let e = if next_start > s + 0.05 {
                next_start
            } else {
                s + 0.35
            };
            (s, e)
        } else if insert_idx >= self.words.len() {
            let prev_end = self.words.last().map(|w| w.end).unwrap_or(0.0);
            (prev_end, prev_end + 0.40)
        } else {
            let prev_end = self.words[insert_idx - 1].end;
            let next_start = self.words[insert_idx].start;
            let end = if next_start > prev_end + 0.08 {
                next_start
            } else {
                prev_end + 0.30
            };
            (prev_end, end)
        };

        self.words.insert(
            insert_idx,
            WordRow {
                id: insert_idx,
                word: text,
                start: (start * 100.0).round() / 100.0,
                end: (end * 100.0).round() / 100.0,
                color: "Default".to_string(),
                font: "None".to_string(),
                x_nudge: 0.0,
                y_nudge: 0.0,
                rotoscope: RotoscopeWordMode::Normal,
            },
        );
        self.reindex_words();
        self.mark_preview_dirty();
    }

    /// Removes all currently selected word rows while preserving Whisper timestamps on remaining words.
    pub fn remove_selected_words(&mut self) -> usize {
        if self.selected_rows.is_empty() {
            return 0;
        }
        self.history.push(self.words.clone());
        let to_remove = self.selected_rows.clone();
        let mut removed = 0usize;
        let mut kept = Vec::with_capacity(self.words.len());
        for (idx, row) in self.words.drain(..).enumerate() {
            if to_remove.contains(&idx) {
                removed += 1;
            } else {
                kept.push(row);
            }
        }
        self.words = kept;
        self.clear_word_selection();
        self.reindex_words();
        if removed > 0 {
            self.mark_preview_dirty();
        }
        removed
    }

    /// Performs phrase/word search & replace across the table while preserving Whisper timestamps
    /// and existing per-word overrides where row alignment matches.
    pub fn replace_words_search(&mut self, query: &str, replacement: &str) -> usize {
        let q = query.trim();
        let repl = replacement.trim();
        if q.is_empty() || repl.is_empty() || self.words.is_empty() {
            return 0;
        }

        let timestamps: Vec<WordTimestamp> = self
            .words
            .iter()
            .enumerate()
            .map(|(i, r)| r.to_word_timestamp(i))
            .collect();
        let mut map = HashMap::new();
        map.insert(q.to_string(), repl.to_string());
        let res = apply_word_replacements(&timestamps, Some(&map), None);

        if res.total_matched == 0 {
            // Fallback: case-insensitive substring replacement within single words when punctuation/tokenization differs
            let q_lower = q.to_lowercase();
            let mut count = 0usize;
            let snapshot = self.words.clone();
            for row in &mut self.words {
                if row.word.to_lowercase().contains(&q_lower) {
                    let updated = replace_case_insensitive(&row.word, q, repl);
                    if updated != row.word {
                        row.word = updated;
                        count += 1;
                    }
                }
            }
            if count > 0 {
                self.history.push(snapshot);
                self.mark_preview_dirty();
            }
            return count;
        }

        self.history.push(self.words.clone());
        let same_len = res.words.len() == self.words.len();
        if same_len {
            for (row, updated) in self.words.iter_mut().zip(res.words.iter()) {
                row.word = updated.text.clone();
                row.start = updated.start;
                row.end = updated.end;
            }
        } else {
            self.words = res.words.iter().map(WordRow::from_timestamp).collect();
            self.clear_word_selection();
        }
        self.reindex_words();
        self.mark_preview_dirty();
        res.total_matched
    }

    pub fn undo_word_edit(&mut self) -> bool {
        let current = self.words.clone();
        if let Some(prev) = self.history.undo(current) {
            self.clear_word_selection();
            self.words = prev;
            self.reindex_words();
            self.mark_preview_dirty();
            true
        } else {
            false
        }
    }

    pub fn redo_word_edit(&mut self) -> bool {
        let current = self.words.clone();
        if let Some(next) = self.history.redo(current) {
            self.clear_word_selection();
            self.words = next;
            self.reindex_words();
            self.mark_preview_dirty();
            true
        } else {
            false
        }
    }

    fn reindex_words(&mut self) {
        for (i, w) in self.words.iter_mut().enumerate() {
            w.id = i;
        }
    }

    /// Selects a word row (entering Word Override Mode, caching global settings, and seeking preview).
    pub fn select_word_row(&mut self, row_idx: usize, toggle_multi: bool) {
        if row_idx >= self.words.len() {
            return;
        }
        if !self.override_active {
            self.global_settings_cache = Some(self.settings.clone());
            self.override_active = true;
        }

        if toggle_multi {
            if self.selected_rows.contains(&row_idx) {
                self.selected_rows.remove(&row_idx);
            } else {
                self.selected_rows.insert(row_idx);
            }
            if self.selected_rows.is_empty() {
                self.clear_word_selection();
                return;
            }
        } else {
            self.selected_rows.clear();
            self.selected_rows.insert(row_idx);
        }

        if let Some(&first_idx) = self.selected_rows.iter().next() {
            if let Some(row) = self.words.get(first_idx).cloned() {
                // Seek preview canvas to the clicked word's start timestamp
                self.preview_timestamp_sec = row.start.max(0.0);

                // Mirror selected word's overrides into active typography/color controls
                if let Some(ref cached) = self.global_settings_cache {
                    let font = if WordOverride::is_valid_font_override(&row.font) {
                        row.font.clone()
                    } else {
                        cached.font_preset.clone()
                    };
                    self.settings.font_preset = font.clone();
                    self.settings.font_preset_choice_2 = font;

                    if let Some((top, mid, bot)) = WordOverride::parse_color_stops(&row.color) {
                        self.settings.t1_top = top.clone();
                        self.settings.t1_mid = mid.clone();
                        self.settings.t1_bot = bot.clone();
                        self.settings.t2_top = top;
                        self.settings.t2_mid = mid;
                        self.settings.t2_bot = bot;
                    } else {
                        self.settings.t1_top = cached.t1_top.clone();
                        self.settings.t1_mid = cached.t1_mid.clone();
                        self.settings.t1_bot = cached.t1_bot.clone();
                        self.settings.t2_top = cached.t2_top.clone();
                        self.settings.t2_mid = cached.t2_mid.clone();
                        self.settings.t2_bot = cached.t2_bot.clone();
                    }

                    self.settings.pos_offset_x = if row.x_nudge.abs() > 1e-6 {
                        row.x_nudge.round() as i32
                    } else {
                        cached.pos_offset_x
                    };
                    self.settings.pos_offset_y = if row.y_nudge.abs() > 1e-6 {
                        row.y_nudge.round() as i32
                    } else {
                        cached.pos_offset_y
                    };
                }
            }
        }
        self.mark_preview_dirty();
    }

    /// Exits Word Override Mode and restores cached global typography/color settings.
    pub fn clear_word_selection(&mut self) {
        self.selected_rows.clear();
        if self.override_active {
            self.override_active = false;
            if let Some(cached) = self.global_settings_cache.take() {
                self.settings.font_preset = cached.font_preset;
                self.settings.font_preset_choice_2 = cached.font_preset_choice_2;
                self.settings.t1_top = cached.t1_top;
                self.settings.t1_mid = cached.t1_mid;
                self.settings.t1_bot = cached.t1_bot;
                self.settings.t2_top = cached.t2_top;
                self.settings.t2_mid = cached.t2_mid;
                self.settings.t2_bot = cached.t2_bot;
                self.settings.pos_offset_x = cached.pos_offset_x;
                self.settings.pos_offset_y = cached.pos_offset_y;
            }
            self.mark_preview_dirty();
        }
    }

    /// Resets per-word overrides on all selected rows.
    pub fn reset_selected_overrides(&mut self) {
        if self.selected_rows.is_empty() {
            return;
        }
        self.history.push(self.words.clone());
        for &idx in &self.selected_rows {
            if let Some(row) = self.words.get_mut(idx) {
                row.reset_overrides();
            }
        }
        self.clear_word_selection();
        self.mark_preview_dirty();
    }

    /// Propagates edits made while in Word Override Mode back into the selected `WordRow`s.
    pub fn sync_override_from_settings(&mut self, field: OverrideField) {
        if !self.override_active || self.selected_rows.is_empty() {
            return;
        }
        let rows: Vec<usize> = self.selected_rows.iter().copied().collect();
        self.history.push(self.words.clone());
        for idx in rows {
            let Some(row) = self.words.get_mut(idx) else {
                continue;
            };
            match field {
                OverrideField::Font1 => row.font = self.settings.font_preset.clone(),
                OverrideField::Font2 => row.font = self.settings.font_preset_choice_2.clone(),
                OverrideField::ColorT1 => {
                    row.color = format!(
                        "{}|{}|{}",
                        self.settings.t1_top, self.settings.t1_mid, self.settings.t1_bot
                    );
                }
                OverrideField::ColorT2 => {
                    row.color = format!(
                        "{}|{}|{}",
                        self.settings.t2_top, self.settings.t2_mid, self.settings.t2_bot
                    );
                }
                OverrideField::OffsetX => row.x_nudge = f64::from(self.settings.pos_offset_x),
                OverrideField::OffsetY => row.y_nudge = f64::from(self.settings.pos_offset_y),
            }
        }
        self.mark_preview_dirty();
    }

    /// Builds the effective `RenderSettings` for preview/render (restoring cached global settings
    /// when `override_active` and disabling multi-preset pool when editing a single pool preset).
    pub fn effective_render_settings(&self) -> RenderSettings {
        let mut s = self.settings.clone();
        if self.current_editing_preset.is_some() {
            s.multi_preset_pool.clear();
            s.multi_preset_mode = PresetChoreographyMode::SinglePreset.as_str().to_string();
        }
        if self.override_active {
            if let Some(ref cached) = self.global_settings_cache {
                s.font_preset = cached.font_preset.clone();
                s.font_preset_choice_2 = cached.font_preset_choice_2.clone();
                s.t1_top = cached.t1_top.clone();
                s.t1_mid = cached.t1_mid.clone();
                s.t1_bot = cached.t1_bot.clone();
                s.t1_shadow = cached.t1_shadow.clone();
                s.t1_glow = cached.t1_glow.clone();
                s.t2_top = cached.t2_top.clone();
                s.t2_mid = cached.t2_mid.clone();
                s.t2_bot = cached.t2_bot.clone();
                s.t2_shadow = cached.t2_shadow.clone();
                s.t2_glow = cached.t2_glow.clone();
                s.pos_offset_x = cached.pos_offset_x;
                s.pos_offset_y = cached.pos_offset_y;
            }
        }
        s
    }

    /// Exports current word rows as `(Vec<WordTimestamp>, Vec<WordOverride>)` preserving Whisper timestamps.
    pub fn export_words_and_overrides(&self) -> (Vec<WordTimestamp>, Vec<WordOverride>) {
        let mut timestamps = Vec::with_capacity(self.words.len());
        let mut overrides = Vec::new();
        for (idx, row) in self.words.iter().enumerate() {
            timestamps.push(row.to_word_timestamp(idx));
            if let Some(ov) = row.to_word_override(idx) {
                overrides.push(ov);
            }
        }
        (timestamps, overrides)
    }

    /// Loads a `.zeta` or `.json` preset file into the studio settings.
    pub fn apply_preset_file(
        &mut self,
        path: &Path,
        update_pool: bool,
        is_pool_edit: bool,
    ) -> Result<String, String> {
        let loaded = load_preset_file(path).map_err(|e| format!("Failed to load preset: {e}"))?;

        let prev_input_video = self.settings.input_video.clone();
        let prev_input_audio = self.settings.input_audio.clone();
        let prev_pool = self.settings.multi_preset_pool.clone();
        let prev_pool_mode = self.settings.multi_preset_mode.clone();
        let prev_lock = self.settings.multi_preset_lock_alignment;
        let prev_zoom = self.settings.multi_preset_unified_zoom;

        self.clear_word_selection();
        self.settings = loaded.settings;

        // Preserve loaded workspace input media unless preset explicitly specifies one
        if self.settings.input_video.is_none() {
            self.settings.input_video = prev_input_video;
        }
        if self.settings.input_audio.is_none() {
            self.settings.input_audio = prev_input_audio;
        }

        if update_pool {
            let mut resolved_pool = Vec::new();
            for item in &self.settings.multi_preset_pool {
                if let Some(rp) = resolve_preset_path(item, &self.app_config) {
                    let rp_str = rp.to_string_lossy().into_owned();
                    if !resolved_pool.contains(&rp_str) {
                        resolved_pool.push(rp_str);
                    }
                } else if !item.trim().is_empty() && !resolved_pool.contains(item) {
                    resolved_pool.push(item.clone());
                }
            }
            self.settings.multi_preset_pool = resolved_pool;
            self.sync_pool_mode_after_change();
        } else {
            self.settings.multi_preset_pool = prev_pool;
            self.settings.multi_preset_mode = prev_pool_mode;
            self.settings.multi_preset_lock_alignment = prev_lock;
            self.settings.multi_preset_unified_zoom = prev_zoom;
        }

        if is_pool_edit {
            self.current_editing_preset = Some(path.to_path_buf());
        } else if !is_pool_edit && update_pool {
            self.current_editing_preset = None;
        }

        self.mark_preview_dirty();
        Ok(loaded.preset_name)
    }

    /// Saves current effective settings to `.zeta` or `.json`.
    pub fn save_preset_to_path(&self, path: &Path) -> Result<(), String> {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ZetaCap Preset");
        let settings = self.effective_render_settings();
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if is_json {
            save_preset_json(path, name, &settings).map_err(|e| format!("Save JSON failed: {e}"))
        } else {
            save_zeta_bundle(path, name, &settings).map_err(|e| format!("Save .zeta failed: {e}"))
        }
    }

    pub fn add_to_preset_pool(&mut self, path: &Path) {
        let s = path.to_string_lossy().into_owned();
        if !s.is_empty() && !self.settings.multi_preset_pool.contains(&s) {
            self.settings.multi_preset_pool.push(s);
            self.sync_pool_mode_after_change();
            self.mark_preview_dirty();
        }
    }

    pub fn remove_from_preset_pool(&mut self, index: usize) {
        if index < self.settings.multi_preset_pool.len() {
            self.settings.multi_preset_pool.remove(index);
            self.sync_pool_mode_after_change();
            self.mark_preview_dirty();
        }
    }

    pub fn clear_preset_pool(&mut self) {
        self.settings.multi_preset_pool.clear();
        self.sync_pool_mode_after_change();
        self.mark_preview_dirty();
    }

    fn sync_pool_mode_after_change(&mut self) {
        let count = self.settings.multi_preset_pool.len();
        if count == 0 {
            self.settings.multi_preset_mode =
                PresetChoreographyMode::SinglePreset.as_str().to_string();
        } else if count >= 2
            && self.settings.multi_preset_mode == PresetChoreographyMode::SinglePreset.as_str()
        {
            self.settings.multi_preset_mode = PresetChoreographyMode::NaturalSentenceCadence
                .as_str()
                .to_string();
        }
    }

    pub fn reset_workspace(&mut self) {
        self.clear_word_selection();
        self.settings = RenderSettings::default();
        self.words.clear();
        self.history.clear();
        self.current_editing_preset = None;
        self.detected_face_keyframes.clear();
        self.silence_segments.clear();
        self.last_render_output = None;
        self.preview_timestamp_sec = 0.0;
        self.mark_preview_dirty();
        self.set_notice(false, "Workspace and preset pool have been reset.");
    }

    /// Parses semicolon-separated video paths from `settings.input_video`.
    pub fn input_video_paths(&self) -> Vec<PathBuf> {
        let Some(raw) = self.settings.input_video.as_deref() else {
            return Vec::new();
        };
        raw.split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect()
    }

    /// Installs a custom `.ttf`/`.otf` font into `USER_FONTS_DIR` and refreshes available fonts.
    pub fn install_custom_font(&mut self, font_path: &Path) -> Result<String, String> {
        let base = font_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid font filename".to_string())?
            .to_string();
        std::fs::create_dir_all(&self.app_config.user_fonts_dir)
            .map_err(|e| format!("Failed creating font dir: {e}"))?;
        let dest = self.app_config.user_fonts_dir.join(&base);
        std::fs::copy(font_path, &dest).map_err(|e| format!("Failed copying font: {e}"))?;
        self.refresh_resources();
        self.settings.font_preset = base.clone();
        self.mark_preview_dirty();
        Ok(base)
    }

    /// Applies queued MCP sync events (`mcp_sync.json`) matching `main_window.py::_poll_mcp_sync`.
    pub fn apply_mcp_sync_events(&mut self, events: &[McpSyncEvent]) -> usize {
        let mut max_ts = self.last_mcp_timestamp;
        let mut applied = 0usize;

        for ev in events {
            if ev.timestamp <= self.last_mcp_timestamp {
                continue;
            }
            let ok = self.apply_single_mcp_event(&ev.action, &ev.payload);
            if ok {
                applied += 1;
            }
            if ev.timestamp > max_ts {
                max_ts = ev.timestamp;
            }
        }
        self.last_mcp_timestamp = max_ts;
        if applied > 0 {
            self.mark_preview_dirty();
        }
        applied
    }

    fn apply_single_mcp_event(&mut self, action: &str, payload: &serde_json::Value) -> bool {
        match action {
            "apply_alternating_styles" => {
                self.settings.multi_font_mode = zetacap_core::MultiFontMode::DualAlternating;
                if let Some(f1) = payload.get("font_1").and_then(|v| v.as_str()) {
                    self.settings.font_preset = f1.to_string();
                }
                if let Some(f2) = payload.get("font_2").and_then(|v| v.as_str()) {
                    self.settings.font_preset_choice_2 = f2.to_string();
                }
                if let Some(c1) = payload.get("color_1").and_then(|v| v.as_str()) {
                    self.settings.t1_top = c1.to_string();
                    self.settings.t1_mid = c1.to_string();
                    self.settings.t1_bot = c1.to_string();
                }
                if let Some(c2) = payload.get("color_2").and_then(|v| v.as_str()) {
                    self.settings.t2_top = c2.to_string();
                    self.settings.t2_mid = c2.to_string();
                    self.settings.t2_bot = c2.to_string();
                }
                if let Some(depth) = payload.get("shadow_depth").and_then(|v| v.as_i64()) {
                    self.settings.show_shadow = depth > 0;
                    self.settings.shadow_depth = depth as i32;
                }
                true
            }
            "update_sfx_settings" => {
                if let Some(en) = payload.get("enable_sfx").and_then(|v| v.as_bool()) {
                    self.settings.sfx.enabled = en;
                }
                if let Some(f) = payload.get("sfx_upload_file").and_then(|v| v.as_str()) {
                    let clean = f.trim().trim_matches('"').trim_matches('\'');
                    self.settings.sfx.upload_file = if clean.is_empty() {
                        None
                    } else {
                        Some(clean.to_string())
                    };
                }
                if let Some(preset) = payload.get("sfx_preset_choice").and_then(|v| v.as_str()) {
                    let clean = preset.trim().trim_matches('"').trim_matches('\'');
                    if Path::new(clean).is_file() {
                        self.settings.sfx.upload_file = Some(clean.to_string());
                    } else if !clean.is_empty() {
                        self.settings.sfx.preset = clean.to_string();
                    }
                }
                true
            }
            "update_animation_settings" => {
                if let Some(y) = payload.get("pos_offset_y").and_then(|v| v.as_i64()) {
                    self.settings.pos_offset_y = y as i32;
                }
                if let Some(ez) = payload.get("enable_auto_zoom").and_then(|v| v.as_bool()) {
                    self.settings.enable_auto_zoom = ez;
                }
                if let Some(zs) = payload.get("zoom_transition_style").and_then(|v| v.as_str()) {
                    self.settings.zoom_transition_style = zs.to_string();
                }
                if let Some(dt) = payload.get("enable_dynamic_tracking").and_then(|v| v.as_bool()) {
                    self.settings.enable_dynamic_tracking = dt;
                }
                if let Some(tm) = payload.get("tracking_mode").and_then(|v| v.as_str()) {
                    if let Ok(parsed) = tm.parse() {
                        self.settings.tracking_mode = parsed;
                    }
                }
                true
            }
            "override_word_style" => {
                let target = payload
                    .get("target_word")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if target.is_empty() {
                    return false;
                }
                let font = payload.get("font").and_then(|v| v.as_str());
                let color_hex = payload.get("color_hex").and_then(|v| v.as_str());
                let mut matched = false;
                for row in &mut self.words {
                    if row.word.to_lowercase().contains(&target) {
                        if let Some(c) = color_hex {
                            row.color = c.to_uppercase();
                            matched = true;
                        }
                        if let Some(f) = font {
                            row.font = f.to_string();
                            matched = true;
                        }
                    }
                }
                matched
            }
            "update_color_grading_settings" => {
                if let Some(style) = payload.get("color_grade_style").and_then(|v| v.as_str()) {
                    if let Ok(parsed) = style.parse() {
                        self.settings.color_grade_style = parsed;
                    }
                }
                if let Some(lut) = payload.get("custom_lut_path").and_then(|v| v.as_str()) {
                    let trimmed = lut.trim();
                    self.settings.custom_lut_path = if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    };
                }
                true
            }
            "set_multi_preset_choreography" => {
                if let Some(mode) = payload.get("multi_preset_mode").and_then(|v| v.as_str()) {
                    self.settings.multi_preset_mode = mode.to_string();
                }
                if let Some(lock) = payload
                    .get("multi_preset_lock_alignment")
                    .and_then(|v| v.as_bool())
                {
                    self.settings.multi_preset_lock_alignment = lock;
                }
                if let Some(zoom) = payload
                    .get("multi_preset_unified_zoom")
                    .and_then(|v| v.as_bool())
                {
                    self.settings.multi_preset_unified_zoom = zoom;
                }
                if let Some(pool) = payload.get("multi_preset_pool").and_then(|v| v.as_array()) {
                    let mut resolved = Vec::new();
                    for item in pool {
                        if let Some(s) = item.as_str() {
                            if let Some(rp) = resolve_preset_path(s, &self.app_config) {
                                resolved.push(rp.to_string_lossy().into_owned());
                            } else if !s.trim().is_empty() {
                                resolved.push(s.to_string());
                            }
                        }
                    }
                    self.settings.multi_preset_pool = resolved;
                    self.sync_pool_mode_after_change();
                }
                true
            }
            "update_face_tracking_settings" => {
                if let Some(en) = payload
                    .get("enable_dynamic_tracking")
                    .and_then(|v| v.as_bool())
                {
                    self.settings.enable_dynamic_tracking = en;
                }
                if let Some(tm) = payload.get("tracking_mode").and_then(|v| v.as_str()) {
                    if let Ok(parsed) = tm.parse() {
                        self.settings.tracking_mode = parsed;
                    }
                }
                if let Some(sm) = payload.get("tracking_smoothness").and_then(|v| v.as_i64()) {
                    self.settings.tracking_smoothness = sm as i32;
                }
                if let Some(st) = payload.get("tracking_start_sec").and_then(|v| v.as_f64()) {
                    self.settings.tracking_start_sec = st;
                }
                if let Some(en) = payload.get("tracking_end_sec").and_then(|v| v.as_f64()) {
                    self.settings.tracking_end_sec = en;
                }
                true
            }
            _ => false,
        }
    }
}

fn filtered_installed_presets(cfg: &AppConfig) -> Vec<PresetInfo> {
    let raw = get_installed_presets(cfg);
    let has_mix_landscape = raw
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case("mix landscape"));
    raw.into_iter()
        .filter(|p| !(has_mix_landscape && p.name.eq_ignore_ascii_case("mix lanscape")))
        .collect()
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let lower_hay = haystack.to_lowercase();
    let lower_needle = needle.to_lowercase();
    if lower_needle.is_empty() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0usize;
    for (idx, _) in lower_hay.match_indices(&lower_needle) {
        if idx >= last && haystack.is_char_boundary(idx) && haystack.is_char_boundary(idx + needle.len()) {
            out.push_str(&haystack[last..idx]);
            out.push_str(replacement);
            last = idx + needle.len();
        }
    }
    out.push_str(&haystack[last..]);
    out
}

/// Builds/merges `claude_desktop_config.json` registering `zetacap --mcp`.
pub fn build_claude_desktop_mcp_config(
    existing_json: Option<&str>,
    exe_path: &Path,
) -> Result<String, String> {
    let mut root: serde_json::Value = match existing_json.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => serde_json::from_str(text).unwrap_or_else(|_| serde_json::json!({})),
        None => serde_json::json!({}),
    };
    if !root.is_object() {
        root = serde_json::json!({});
    }
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "Root config must be JSON object".to_string())?;
    if !obj.contains_key("mcpServers") || !obj["mcpServers"].is_object() {
        obj.insert("mcpServers".to_string(), serde_json::json!({}));
    }
    let servers = obj
        .get_mut("mcpServers")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| "mcpServers must be JSON object".to_string())?;

    servers.insert(
        "zetacap".to_string(),
        serde_json::json!({
            "command": exe_path.to_string_lossy(),
            "args": ["--mcp"],
            "env": {}
        }),
    );

    serde_json::to_string_pretty(&root).map_err(|e| format!("Failed serializing JSON: {e}"))
}

/// Resolves the Claude Desktop config path on Windows/macOS/Linux and writes the `zetacap --mcp` entry.
pub fn write_claude_desktop_mcp_config(exe_path: &Path) -> Result<PathBuf, String> {
    let config_path = find_claude_desktop_config_path()
        .ok_or_else(|| "Could not locate Claude Desktop configuration directory.".to_string())?;
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let existing = std::fs::read_to_string(&config_path).ok();
    let updated = build_claude_desktop_mcp_config(existing.as_deref(), exe_path)?;
    std::fs::write(&config_path, updated)
        .map_err(|e| format!("Failed writing {}: {e}", config_path.display()))?;
    Ok(config_path)
}

fn find_claude_desktop_config_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let localappdata = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);

        let standard = appdata
            .as_ref()
            .map(|d| d.join("Claude").join("claude_desktop_config.json"));

        let mut msix = None;
        if let Some(local) = localappdata {
            let pkgs = local.join("Packages");
            if let Ok(entries) = std::fs::read_dir(&pkgs) {
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        if name.starts_with("Claude_") {
                            msix = Some(
                                entry
                                    .path()
                                    .join("LocalCache")
                                    .join("Roaming")
                                    .join("Claude")
                                    .join("claude_desktop_config.json"),
                            );
                            break;
                        }
                    }
                }
            }
        }

        if let Some(ref p) = msix {
            if p.is_file() {
                return Some(p.clone());
            }
        }
        if let Some(ref p) = standard {
            if p.is_file() {
                return Some(p.clone());
            }
        }
        msix.or(standard)
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs::config_dir().map(|d| d.join("Claude").join("claude_desktop_config.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zetacap_core::PresetChoreographyMode;

    fn test_config(tmp: &Path) -> AppConfig {
        AppConfig {
            opencv_model_dir: tmp.join("opencv"),
            whisper_model_dir: tmp.join("whisper"),
            output_dir: tmp.join("output"),
            user_fonts_dir: tmp.join("fonts"),
            presets_dir: tmp.join("presets"),
            transition_video_path: tmp.join("transition.mov"),
            gemini_api_key: None,
        }
    }

    #[test]
    fn word_editor_add_remove_edit_replace_and_undo_preserves_whisper_timestamps() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StudioState::new(test_config(dir.path()));

        let initial = vec![
            WordTimestamp::new(0, "hello", 0.10, 0.45),
            WordTimestamp::new(1, "world", 0.50, 0.90),
            WordTimestamp::new(2, "today", 1.10, 1.50),
        ];
        state.populate_words(&initial);
        assert_eq!(state.words.len(), 3);

        // Edit text keeps Whisper timestamps intact
        state.edit_word_text(1, "ZetaCap".to_string());
        assert_eq!(state.words[1].word, "ZetaCap");
        assert!((state.words[1].start - 0.50).abs() < 1e-6);
        assert!((state.words[1].end - 0.90).abs() < 1e-6);

        // Undo / Redo
        assert!(state.undo_word_edit());
        assert_eq!(state.words[1].word, "world");
        assert!(state.redo_word_edit());
        assert_eq!(state.words[1].word, "ZetaCap");

        // Add word after row 0 -> existing rows keep exact Whisper timestamps
        state.add_word(Some(0), "awesome");
        assert_eq!(state.words.len(), 4);
        assert_eq!(state.words[1].word, "awesome");
        assert!((state.words[0].start - 0.10).abs() < 1e-6);
        assert!((state.words[2].start - 0.50).abs() < 1e-6);
        assert!((state.words[3].start - 1.10).abs() < 1e-6);

        // Search filter & Search-and-Replace
        state.word_search_query = "zetacap".to_string();
        assert_eq!(state.filtered_row_indices(), vec![2]);
        let replaced = state.replace_words_search("ZetaCap", "Studio");
        assert_eq!(replaced, 1);
        assert_eq!(state.words[2].word, "Studio");
        assert!((state.words[2].start - 0.50).abs() < 1e-6);
        assert!((state.words[2].end - 0.90).abs() < 1e-6);

        // Remove selected word preserves timestamps on remaining words
        state.word_search_query.clear();
        state.select_word_row(1, false);
        let removed = state.remove_selected_words();
        assert_eq!(removed, 1);
        assert_eq!(state.words.len(), 3);
        assert_eq!(state.words[1].word, "Studio");
        assert!((state.words[1].start - 0.50).abs() < 1e-6);
        assert!((state.words[2].start - 1.10).abs() < 1e-6);
    }

    #[test]
    fn word_override_mode_locks_global_settings_and_restores_on_deselect() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StudioState::new(test_config(dir.path()));
        state.settings.t1_top = "#FFBD59".to_string();
        state.settings.pos_offset_y = 25;

        state.populate_words(&[
            WordTimestamp::new(0, "focus", 1.25, 1.80),
            WordTimestamp::new(1, "mode", 1.85, 2.30),
        ]);

        state.select_word_row(0, false);
        assert!(state.override_active);
        assert!((state.preview_timestamp_sec - 1.25).abs() < 1e-6);

        // Mutate color & offset in override mode -> updates selected word only
        state.settings.t1_top = "#00FFAA".to_string();
        state.settings.t1_mid = "#00CC88".to_string();
        state.settings.t1_bot = "#009966".to_string();
        state.sync_override_from_settings(OverrideField::ColorT1);

        state.settings.pos_offset_y = -40;
        state.sync_override_from_settings(OverrideField::OffsetY);

        assert_eq!(state.words[0].color, "#00FFAA|#00CC88|#009966");
        assert!((state.words[0].y_nudge + 40.0).abs() < 1e-6);

        // Effective render settings still preserve cached global settings!
        let eff = state.effective_render_settings();
        assert_eq!(eff.t1_top, "#FFBD59");
        assert_eq!(eff.pos_offset_y, 25);

        // Deselect restores UI controls to global settings
        state.clear_word_selection();
        assert!(!state.override_active);
        assert_eq!(state.settings.t1_top, "#FFBD59");
        assert_eq!(state.settings.pos_offset_y, 25);

        let (_, overrides) = state.export_words_and_overrides();
        assert_eq!(overrides.len(), 1);
        assert_eq!(overrides[0].word_index, 0);
    }

    #[test]
    fn preset_save_load_and_alternating_pool_management() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StudioState::new(test_config(dir.path()));
        state.settings.t1_top = "#112233".to_string();
        state.settings.font_size = 128;

        let zeta_path = dir.path().join("custom_style.zeta");
        state.save_preset_to_path(&zeta_path).unwrap();
        assert!(zeta_path.is_file());

        let json_path = dir.path().join("custom_style.json");
        state.save_preset_to_path(&json_path).unwrap();
        assert!(json_path.is_file());

        state.settings.t1_top = "#FFFFFF".to_string();
        let loaded_name = state.apply_preset_file(&zeta_path, true, false).unwrap();
        assert_eq!(loaded_name, "custom_style");
        assert_eq!(state.settings.t1_top, "#112233");
        assert_eq!(state.settings.font_size, 128);

        // Adding 2 presets auto-activates Natural Sentence Cadence
        state.add_to_preset_pool(&zeta_path);
        assert_eq!(state.settings.multi_preset_pool.len(), 1);
        state.add_to_preset_pool(&json_path);
        assert_eq!(state.settings.multi_preset_pool.len(), 2);
        assert_eq!(
            state.settings.multi_preset_mode,
            PresetChoreographyMode::NaturalSentenceCadence.as_str()
        );

        // Pool edit mode isolates single preset without multi-preset interference
        state.apply_preset_file(&json_path, false, true).unwrap();
        assert!(state.current_editing_preset.is_some());
        let eff = state.effective_render_settings();
        assert!(eff.multi_preset_pool.is_empty());

        state.clear_preset_pool();
        assert_eq!(
            state.settings.multi_preset_mode,
            PresetChoreographyMode::SinglePreset.as_str()
        );
    }

    #[test]
    fn prep_studio_split_delete_and_silence_application() {
        let dir = tempfile::tempdir().unwrap();
        let mut prep = PrepStudioState::default();
        prep.add_video(dir.path().join("clip.mp4"), 12.0);
        prep.playhead_sec = 4.5;
        prep.split_active_at_playhead().unwrap();
        assert_eq!(prep.active_video().unwrap().segments, vec![(0.0, 4.5), (4.5, 12.0)]);

        prep.selected_segment_idx = Some(0);
        prep.delete_selected_segment().unwrap();
        assert_eq!(prep.active_video().unwrap().segments, vec![(4.5, 12.0)]);
        // Cannot delete sole remaining segment
        assert!(prep.delete_selected_segment().is_err());

        prep.apply_silence_segments(&[
            AudioSegment { start: 1.0, end: 3.5 },
            AudioSegment { start: 6.0, end: 10.0 },
        ]);
        assert_eq!(
            prep.active_video().unwrap().segments,
            vec![(1.0, 3.5), (6.0, 10.0)]
        );
    }

    #[test]
    fn mcp_sync_and_claude_desktop_config_merge() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StudioState::new(test_config(dir.path()));
        state.populate_words(&[WordTimestamp::new(0, "amazing", 0.0, 0.5)]);

        let events = vec![
            McpSyncEvent {
                timestamp: 100.0,
                action: "apply_alternating_styles".to_string(),
                payload: serde_json::json!({
                    "font_1": "Fraunces",
                    "font_2": "Poppins Bold",
                    "color_1": "#FF00AA",
                    "shadow_depth": 5
                }),
            },
            McpSyncEvent {
                timestamp: 101.0,
                action: "override_word_style".to_string(),
                payload: serde_json::json!({
                    "target_word": "amazing",
                    "color_hex": "#00ff88"
                }),
            },
        ];
        let applied = state.apply_mcp_sync_events(&events);
        assert_eq!(applied, 2);
        assert_eq!(state.settings.font_preset, "Fraunces");
        assert_eq!(state.settings.t1_top, "#FF00AA");
        assert_eq!(state.settings.shadow_depth, 5);
        assert_eq!(state.words[0].color, "#00FF88");

        let merged = build_claude_desktop_mcp_config(
            Some(r#"{"mcpServers":{"other":{"command":"foo"}}}"#),
            Path::new(r"C:\Apps\zetacap.exe"),
        )
        .unwrap();
        let val: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(val["mcpServers"]["other"]["command"], "foo");
        assert_eq!(val["mcpServers"]["zetacap"]["args"][0], "--mcp");
    }
}
