//! MCP JSON-RPC 2.0 server implementation and ZetaCap tool dispatcher.

use crate::backend::{CompileSegment, McpBackend, NativeStudioBackend, ProgressCallback, RenderRequest};
use crate::error::{McpError, Result};
use crate::jobs::RenderJobRegistry;
use crate::logging;
use crate::protocol::{
    negotiate_protocol_version, ImplementationInfo, IncomingMessage, InitializeParams,
    InitializeResult, JsonRpcError, JsonRpcResponse, ServerCapabilities, ToolCallParams,
    ToolCallResult, ToolsCapability, ToolsListResult, ERR_INVALID_PARAMS, ERR_METHOD_NOT_FOUND,
};
use crate::tools::all_tool_definitions;
use crate::transcript_cache::{
    clean_path_str, format_captions_markdown, format_rectification_markdown, normalize_abs_path,
    now_unix_secs, rectify_words, CachedTranscript, TranscriptCache, TranscriptHistoryEntry,
};
use crate::transport::RpcHandler;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zetacap_core::{
    get_installed_presets, get_volume_segments, load_preset_file, resolve_preset_path, AppConfig,
    RenderSettings, WordTimestamp,
};

#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub app_config: AppConfig,
    pub transcript_cache_dir: PathBuf,
    pub mcp_sync_path: PathBuf,
    pub async_duration_threshold_secs: f64,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        let app_config = AppConfig::load();
        let sync_path = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("mcp_sync.json");
        Self {
            app_config,
            transcript_cache_dir: AppConfig::transcripts_dir(),
            mcp_sync_path: sync_path,
            async_duration_threshold_secs: 45.0,
        }
    }
}

/// Model Context Protocol server exposing ZetaCap Studio capabilities over JSON-RPC 2.0.
pub struct McpServer {
    config: McpServerConfig,
    backend: Arc<dyn McpBackend>,
    cache: TranscriptCache,
    jobs: RenderJobRegistry,
}

impl McpServer {
    pub fn new(config: McpServerConfig, backend: Arc<dyn McpBackend>) -> Self {
        let cache = TranscriptCache::new(config.transcript_cache_dir.clone());
        Self {
            config,
            backend,
            cache,
            jobs: RenderJobRegistry::new(),
        }
    }

    pub fn new_native() -> Self {
        Self::new(McpServerConfig::default(), Arc::new(NativeStudioBackend::new()))
    }

    pub fn with_app_config(app_config: AppConfig) -> Self {
        let mut cfg = McpServerConfig::default();
        cfg.app_config = app_config.clone();
        Self::new(
            cfg,
            Arc::new(NativeStudioBackend::with_app_config(app_config)),
        )
    }

    pub fn jobs(&self) -> &RenderJobRegistry {
        &self.jobs
    }

    pub fn cache(&self) -> &TranscriptCache {
        &self.cache
    }

    pub fn config(&self) -> &McpServerConfig {
        &self.config
    }

    /// Directly invokes an MCP tool by name with JSON arguments (useful for in-process callers and tests).
    pub fn call_tool(&self, name: &str, arguments: Option<Value>) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let args_map = match arguments {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m,
            Some(_) => {
                return Err(JsonRpcError::new(
                    ERR_INVALID_PARAMS,
                    "tools/call arguments must be a JSON object",
                ));
            }
        };

        match name {
            "get_video_captions" => self.tool_get_video_captions(&args_map),
            "rectify_video_captions" => self.tool_rectify_video_captions(&args_map),
            "render_captions_video" => self.tool_render_captions_video(&args_map),
            "get_render_status" => self.tool_get_render_status(&args_map),
            "list_presets" | "list_available_presets" => self.tool_list_presets(),
            "compile_and_trim_video" => self.tool_compile_and_trim_video(&args_map),
            "auto_cut_silences_video" => self.tool_auto_cut_silences_video(&args_map),
            "apply_alternating_styles" => self.tool_apply_alternating_styles(&args_map),
            "update_animation_settings" => self.tool_update_animation_settings(&args_map),
            "update_face_tracking_settings" => self.tool_update_face_tracking_settings(&args_map),
            "update_sfx_settings" => self.tool_update_sfx_settings(&args_map),
            "update_color_grading_settings" => self.tool_update_color_grading_settings(&args_map),
            "override_word_style" => self.tool_override_word_style(&args_map),
            "set_multi_preset_choreography" => self.tool_set_multi_preset_choreography(&args_map),
            unknown => Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                format!("Unknown tool: '{unknown}'"),
            )),
        }
    }

    fn handle_initialize(&self, params: Option<Value>) -> std::result::Result<Value, JsonRpcError> {
        let parsed: InitializeParams = match params {
            None | Some(Value::Null) => InitializeParams::default(),
            Some(v) => serde_json::from_value(v).map_err(|e| {
                JsonRpcError::new(ERR_INVALID_PARAMS, format!("Invalid initialize params: {e}"))
            })?,
        };

        if let Some(ref client) = parsed.client_info {
            logging::info(format!(
                "MCP client initialized: {} {}",
                client.name, client.version
            ));
        }

        let res = InitializeResult {
            protocol_version: negotiate_protocol_version(parsed.protocol_version.as_deref()),
            capabilities: ServerCapabilities {
                tools: Some(ToolsCapability {
                    list_changed: false,
                }),
            },
            server_info: ImplementationInfo {
                name: "ZetaCap AI Automation".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            instructions: Some(
                "ZetaCap Studio MCP server for Whisper transcription, caption rectification, preset choreography, and video rendering."
                    .to_string(),
            ),
        };

        serde_json::to_value(res).map_err(|e| {
            JsonRpcError::new(
                crate::protocol::ERR_INTERNAL,
                format!("Failed to serialize InitializeResult: {e}"),
            )
        })
    }

    fn handle_tools_list(&self) -> std::result::Result<Value, JsonRpcError> {
        let res = ToolsListResult {
            tools: all_tool_definitions(),
        };
        serde_json::to_value(res).map_err(|e| {
            JsonRpcError::new(
                crate::protocol::ERR_INTERNAL,
                format!("Failed to serialize ToolsListResult: {e}"),
            )
        })
    }

    fn handle_tools_call(&self, params: Option<Value>) -> std::result::Result<Value, JsonRpcError> {
        let Some(val) = params else {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "Missing params for tools/call",
            ));
        };
        let call_params: ToolCallParams = serde_json::from_value(val).map_err(|e| {
            JsonRpcError::new(ERR_INVALID_PARAMS, format!("Invalid tools/call params: {e}"))
        })?;
        let res = self.call_tool(&call_params.name, call_params.arguments)?;
        serde_json::to_value(res).map_err(|e| {
            JsonRpcError::new(
                crate::protocol::ERR_INTERNAL,
                format!("Failed to serialize ToolCallResult: {e}"),
            )
        })
    }

    // --- Tool Handlers ---

    fn tool_get_video_captions(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let raw_path = req_string(args, "video_path")?;
        let clean = clean_path_str(&raw_path);
        let path = PathBuf::from(&clean);
        if !path.is_file() {
            return Ok(ToolCallResult::error_text(format!(
                "Error: Video file not found at '{clean}'."
            )));
        }

        let model = opt_string(args, "transcription_model").unwrap_or_else(|| "tiny".to_string());
        let force_retranscribe = opt_bool(args, "force_retranscribe").unwrap_or(false);

        if !force_retranscribe {
            if let Some(cached) = self.cache.load(&path) {
                if !cached.words.is_empty() {
                    let duration = if cached.video_duration > 0.0 {
                        cached.video_duration
                    } else {
                        self.backend.probe_duration(&path).unwrap_or(0.0)
                    };
                    let md = format_captions_markdown(&path, &cached.words, duration, true, &model);
                    return Ok(ToolCallResult::text(md));
                }
            }
        }

        let words = match self.backend.transcribe(&path, &model) {
            Ok(w) => w,
            Err(e) => {
                return Ok(ToolCallResult::error_text(format!(
                    "Error transcribing video: {e}"
                )));
            }
        };

        let duration = self.backend.probe_duration(&path).unwrap_or(0.0);
        let entry = CachedTranscript {
            video_path: normalize_abs_path(&path).to_string_lossy().into_owned(),
            video_duration: duration,
            transcription_model: model.clone(),
            words: words.clone(),
            updated_at: now_unix_secs(),
            history: Vec::new(),
        };
        if let Err(e) = self.cache.save(&path, &entry) {
            logging::warn(format!("Failed to write transcript cache: {e}"));
        }

        let md = format_captions_markdown(&path, &words, duration, false, &model);
        Ok(ToolCallResult::text(md))
    }

    fn tool_rectify_video_captions(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let raw_path = req_string(args, "video_path")?;
        let clean = clean_path_str(&raw_path);
        let path = PathBuf::from(&clean);
        if !path.is_file() {
            return Ok(ToolCallResult::error_text(format!(
                "Error: Video file not found at '{clean}'."
            )));
        }

        let word_replacements = opt_string_map(args, "word_replacements")?;
        let word_index_replacements = opt_string_map(args, "word_index_replacements")?;

        let mut cached = self.cache.load(&path);
        if cached.as_ref().map(|c| c.words.is_empty()).unwrap_or(true) {
            let words = match self.backend.transcribe(&path, "tiny") {
                Ok(w) => w,
                Err(e) => {
                    return Ok(ToolCallResult::error_text(format!(
                        "Error transcribing video before rectification: {e}"
                    )));
                }
            };
            let duration = self.backend.probe_duration(&path).unwrap_or(0.0);
            let fresh = CachedTranscript {
                video_path: normalize_abs_path(&path).to_string_lossy().into_owned(),
                video_duration: duration,
                transcription_model: "tiny".to_string(),
                words,
                updated_at: now_unix_secs(),
                history: Vec::new(),
            };
            let _ = self.cache.save(&path, &fresh);
            cached = Some(fresh);
        }

        let Some(mut data) = cached else {
            return Ok(ToolCallResult::error_text(format!(
                "Error: Unable to load or generate transcript cache for '{clean}'."
            )));
        };

        let original_words = data.words.clone();
        let res = rectify_words(
            &original_words,
            word_replacements.as_ref(),
            word_index_replacements.as_ref(),
        );

        if res.total_matched == 0 {
            let md = format_rectification_markdown(&path, &res, &original_words);
            return Ok(ToolCallResult::text(md));
        }

        data.history.push(TranscriptHistoryEntry {
            timestamp: now_unix_secs(),
            word_replacements,
            word_index_replacements,
            total_matched: res.total_matched,
            logs: res.logs.clone(),
        });
        data.words = res.words.clone();
        data.updated_at = now_unix_secs();

        if let Err(e) = self.cache.save(&path, &data) {
            logging::warn(format!("Failed to persist rectified transcript cache: {e}"));
        }

        let md = format_rectification_markdown(&path, &res, &original_words);
        Ok(ToolCallResult::text(md))
    }

    fn tool_list_presets(&self) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let presets = get_installed_presets(&self.config.app_config);
        let json_str = serde_json::to_string_pretty(&presets).map_err(|e| {
            JsonRpcError::new(
                crate::protocol::ERR_INTERNAL,
                format!("Failed to serialize presets: {e}"),
            )
        })?;
        Ok(ToolCallResult::text(json_str))
    }

    fn tool_get_render_status(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let job_id = opt_string(args, "job_id");
        let status_val = self.jobs.get_status_json(job_id.as_deref());
        let json_str = serde_json::to_string_pretty(&status_val).map_err(|e| {
            JsonRpcError::new(
                crate::protocol::ERR_INTERNAL,
                format!("Failed to serialize job status: {e}"),
            )
        })?;
        Ok(ToolCallResult::text(json_str))
    }

    fn tool_render_captions_video(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let raw_path = req_string(args, "video_path")?;
        let clean_video = clean_path_str(&raw_path);
        let video_path = PathBuf::from(&clean_video);
        if !video_path.is_file() {
            return Ok(ToolCallResult::error_text(format!(
                "Error: Video file not found at '{clean_video}'."
            )));
        }

        let transcription_model =
            opt_string(args, "transcription_model").unwrap_or_else(|| "tiny".to_string());
        let use_cached_transcript = opt_bool(args, "use_cached_transcript").unwrap_or(true);
        let word_replacements = opt_string_map(args, "word_replacements")?;
        let async_mode = opt_bool(args, "async_mode");

        let settings = match self.build_render_settings(&clean_video, args) {
            Ok(s) => s,
            Err(e) => {
                return Ok(ToolCallResult::error_text(format!(
                    "Error configuring render settings: {e}"
                )));
            }
        };

        // Load cached transcript and apply inline replacements if provided.
        let mut active_words: Option<Vec<WordTimestamp>> = if use_cached_transcript {
            self.cache
                .load(&video_path)
                .map(|c| c.words)
                .filter(|w| !w.is_empty())
        } else {
            None
        };

        if let Some(ref repls) = word_replacements {
            if !repls.is_empty() {
                let base_words = match active_words.take() {
                    Some(w) => w,
                    None => match self.backend.transcribe(&video_path, &transcription_model) {
                        Ok(w) => {
                            let dur = self.backend.probe_duration(&video_path).unwrap_or(0.0);
                            let entry = CachedTranscript {
                                video_path: normalize_abs_path(&video_path)
                                    .to_string_lossy()
                                    .into_owned(),
                                video_duration: dur,
                                transcription_model: transcription_model.clone(),
                                words: w.clone(),
                                updated_at: now_unix_secs(),
                                history: Vec::new(),
                            };
                            let _ = self.cache.save(&video_path, &entry);
                            w
                        }
                        Err(e) => {
                            return Ok(ToolCallResult::error_text(format!(
                                "Error transcribing video for word replacements: {e}"
                            )));
                        }
                    },
                };

                let res = rectify_words(&base_words, Some(repls), None);
                let mut existing = self.cache.load(&video_path).unwrap_or(CachedTranscript {
                    video_path: normalize_abs_path(&video_path)
                        .to_string_lossy()
                        .into_owned(),
                    video_duration: self.backend.probe_duration(&video_path).unwrap_or(0.0),
                    transcription_model: transcription_model.clone(),
                    words: res.words.clone(),
                    updated_at: now_unix_secs(),
                    history: Vec::new(),
                });
                existing.history.push(TranscriptHistoryEntry {
                    timestamp: now_unix_secs(),
                    word_replacements: Some(repls.clone()),
                    word_index_replacements: None,
                    total_matched: res.total_matched,
                    logs: res.logs.clone(),
                });
                existing.words = res.words.clone();
                existing.updated_at = now_unix_secs();
                let _ = self.cache.save(&video_path, &existing);

                if res.total_matched > 0 {
                    logging::info(format!(
                        "Applied {} word replacements directly during render.",
                        res.total_matched
                    ));
                } else {
                    logging::warn(format!(
                        "word_replacements provided during render but 0 matches found: {:?}",
                        res.unmatched
                    ));
                }
                active_words = Some(res.words);
            }
        }

        let video_dur = self.backend.probe_duration(&video_path).unwrap_or(0.0);
        let is_async = async_mode
            .unwrap_or_else(|| video_dur > self.config.async_duration_threshold_secs);

        if is_async {
            let job_id = self.jobs.create_job(clean_video.clone(), video_dur);
            let jobs_clone = self.jobs.clone();
            let backend_clone = Arc::clone(&self.backend);
            let job_id_bg = job_id.clone();

            let progress_cb: ProgressCallback = {
                let jobs_p = self.jobs.clone();
                let jid = job_id.clone();
                Arc::new(move |pct, msg| {
                    jobs_p.update_progress(&jid, pct, Some(msg));
                })
            };

            let req = RenderRequest {
                settings,
                cached_words: active_words,
                transcription_model,
                progress: Some(progress_cb),
            };

            let spawn_res = std::thread::Builder::new()
                .name(format!("zetacap-mcp-{job_id_bg}"))
                .spawn(move || {
                    jobs_clone.mark_running(
                        &job_id_bg,
                        "Processing video with Whisper and graphics engine...",
                    );
                    match backend_clone.render_video(req) {
                        Ok(out_path) => {
                            let abs = normalize_abs_path(&out_path)
                                .to_string_lossy()
                                .into_owned();
                            jobs_clone.mark_completed(&job_id_bg, abs);
                        }
                        Err(e) => {
                            jobs_clone.mark_failed(&job_id_bg, e.to_string());
                        }
                    }
                });

            if let Err(e) = spawn_res {
                self.jobs.mark_failed(&job_id, e.to_string());
                return Ok(ToolCallResult::error_text(format!(
                    "Error spawning background render thread: {e}"
                )));
            }

            let resp = json!({
                "status": "STARTED",
                "job_id": job_id,
                "video_path": clean_video,
                "video_duration_seconds": (video_dur * 100.0).round() / 100.0,
                "message": format!(
                    "Video rendering started in background (Job ID: '{job_id}') to prevent MCP client timeout. Call get_render_status('{job_id}') to monitor progress and receive the final video path when complete."
                ),
                "next_step": format!("Call get_render_status('{job_id}') to check status and wait for completion.")
            });
            let pretty = serde_json::to_string_pretty(&resp).unwrap_or_else(|_| resp.to_string());
            return Ok(ToolCallResult::text(pretty));
        }

        let req = RenderRequest {
            settings,
            cached_words: active_words,
            transcription_model,
            progress: None,
        };
        match self.backend.render_video(req) {
            Ok(out_path) => Ok(ToolCallResult::text(
                normalize_abs_path(&out_path).to_string_lossy().into_owned(),
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Error rendering captions: {e}"
            ))),
        }
    }

    fn tool_compile_and_trim_video(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let Some(configs_val) = args.get("video_configs") else {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "Missing required parameter 'video_configs'",
            ));
        };
        let segments: Vec<CompileSegment> =
            serde_json::from_value(configs_val.clone()).map_err(|e| {
                JsonRpcError::new(
                    ERR_INVALID_PARAMS,
                    format!("Invalid 'video_configs' array: {e}"),
                )
            })?;
        let music_path = opt_string(args, "music_path").map(|s| PathBuf::from(clean_path_str(&s)));
        let music_volume = opt_f64(args, "music_volume").unwrap_or(0.5);

        match self.backend.compile_videos(
            &segments,
            music_path.as_deref(),
            music_volume,
            &self.config.app_config,
        ) {
            Ok(out) => Ok(ToolCallResult::text(
                normalize_abs_path(&out).to_string_lossy().into_owned(),
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Error compiling video: {e}"
            ))),
        }
    }

    fn tool_auto_cut_silences_video(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let raw_path = req_string(args, "video_path")?;
        let clean = clean_path_str(&raw_path);
        let path = PathBuf::from(&clean);
        if !path.is_file() {
            return Ok(ToolCallResult::error_text(format!(
                "Error: Video file not found at '{clean}'."
            )));
        }
        let noise_db = opt_i64(args, "noise_db").unwrap_or(-35) as i32;
        let min_dur = opt_f64(args, "min_dur").unwrap_or(0.5);

        let segments = match get_volume_segments(&path, noise_db, min_dur) {
            Ok(s) => s,
            Err(e) => {
                return Ok(ToolCallResult::error_text(format!(
                    "Error cutting silences: {e}"
                )));
            }
        };

        if segments.is_empty() {
            return Ok(ToolCallResult::text("No audible segments found in video."));
        }

        let compile_segs: Vec<CompileSegment> = segments
            .into_iter()
            .map(|seg| CompileSegment {
                path: clean.clone(),
                start: seg.start,
                end: seg.end,
            })
            .collect();

        match self
            .backend
            .compile_videos(&compile_segs, None, 0.5, &self.config.app_config)
        {
            Ok(out) => Ok(ToolCallResult::text(
                normalize_abs_path(&out).to_string_lossy().into_owned(),
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Error cutting silences: {e}"
            ))),
        }
    }

    fn tool_apply_alternating_styles(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let font_1 = req_string(args, "font_1")?;
        let font_2 = req_string(args, "font_2")?;
        let color_1 = opt_string(args, "color_1");
        let color_2 = opt_string(args, "color_2");
        let shadow_depth = opt_i64(args, "shadow_depth").unwrap_or(0);

        match self.write_mcp_sync(
            "apply_alternating_styles",
            json!({
                "font_1": font_1,
                "font_2": font_2,
                "color_1": color_1,
                "color_2": color_2,
                "shadow_depth": shadow_depth
            }),
        ) {
            Ok(()) => Ok(ToolCallResult::text(
                "Live sync command sent to ZetaCap. The UI will update instantly.",
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_update_animation_settings(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let mut payload = Map::new();
        payload.insert(
            "pos_offset_y".to_string(),
            json!(opt_i64(args, "pos_offset_y").unwrap_or(0)),
        );
        payload.insert(
            "enable_auto_zoom".to_string(),
            json!(opt_bool(args, "enable_auto_zoom").unwrap_or(false)),
        );
        payload.insert(
            "zoom_transition_style".to_string(),
            json!(opt_string(args, "zoom_transition_style")
                .unwrap_or_else(|| "🌊 Lush S-Curve Cinematic Glide".to_string())),
        );
        if let Some(dt) = opt_bool(args, "enable_dynamic_tracking") {
            payload.insert("enable_dynamic_tracking".to_string(), json!(dt));
        }
        if let Some(tm) = opt_string(args, "tracking_mode") {
            payload.insert("tracking_mode".to_string(), json!(tm));
        }

        match self.write_mcp_sync("update_animation_settings", Value::Object(payload)) {
            Ok(()) => Ok(ToolCallResult::text(
                "Live sync command sent to ZetaCap. The UI will update instantly.",
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_update_face_tracking_settings(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let enable_dynamic_tracking = opt_bool(args, "enable_dynamic_tracking").unwrap_or(true);
        let tracking_mode = opt_string(args, "tracking_mode")
            .unwrap_or_else(|| "Auto-Zoom to Fill Voids (Method B)".to_string());
        let tracking_smoothness = opt_i64(args, "tracking_smoothness").unwrap_or(15);
        let tracking_start_sec = opt_f64(args, "tracking_start_sec").unwrap_or(0.0);
        let tracking_end_sec = opt_f64(args, "tracking_end_sec").unwrap_or(0.0);

        match self.write_mcp_sync(
            "update_face_tracking_settings",
            json!({
                "enable_dynamic_tracking": enable_dynamic_tracking,
                "tracking_mode": tracking_mode,
                "tracking_smoothness": tracking_smoothness,
                "tracking_start_sec": tracking_start_sec,
                "tracking_end_sec": tracking_end_sec
            }),
        ) {
            Ok(()) => {
                let status = if enable_dynamic_tracking {
                    "enabled"
                } else {
                    "disabled"
                };
                Ok(ToolCallResult::text(format!(
                    "Live sync command sent to ZetaCap. Dynamic face tracking {status} ({tracking_mode}, smoothness={tracking_smoothness})."
                )))
            }
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_update_sfx_settings(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let enable_sfx = req_bool(args, "enable_sfx")?;
        let sfx_preset_choice = opt_string(args, "sfx_preset_choice");
        let mut sfx_upload_file = opt_string(args, "sfx_upload_file").map(|s| clean_path_str(&s));

        if let Some(ref choice) = sfx_preset_choice {
            let cleaned = clean_path_str(choice);
            let p = Path::new(&cleaned);
            if p.is_file() {
                sfx_upload_file = Some(cleaned);
            }
        }

        let target = sfx_upload_file
            .clone()
            .or_else(|| sfx_preset_choice.clone())
            .unwrap_or_else(|| "default".to_string());

        match self.write_mcp_sync(
            "update_sfx_settings",
            json!({
                "enable_sfx": enable_sfx,
                "sfx_preset_choice": sfx_preset_choice,
                "sfx_upload_file": sfx_upload_file
            }),
        ) {
            Ok(()) => {
                let state = if enable_sfx { "enabled" } else { "disabled" };
                Ok(ToolCallResult::text(format!(
                    "Live sync command sent to ZetaCap. SFX {state} (sound: {target})."
                )))
            }
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_update_color_grading_settings(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let color_grade_style =
            opt_string(args, "color_grade_style").unwrap_or_else(|| "None".to_string());
        let custom_lut_path = opt_string(args, "custom_lut_path").map(|s| clean_path_str(&s));

        match self.write_mcp_sync(
            "update_color_grading_settings",
            json!({
                "color_grade_style": color_grade_style,
                "custom_lut_path": custom_lut_path
            }),
        ) {
            Ok(()) => Ok(ToolCallResult::text(
                "Live sync command sent to ZetaCap. The UI will update instantly.",
            )),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_override_word_style(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let target_word = req_string(args, "target_word")?;
        let font = opt_string(args, "font");
        let color_hex = opt_string(args, "color_hex");

        match self.write_mcp_sync(
            "override_word_style",
            json!({
                "target_word": target_word,
                "font": font,
                "color_hex": color_hex
            }),
        ) {
            Ok(()) => Ok(ToolCallResult::text(format!(
                "Live sync command sent to ZetaCap to style the word '{target_word}'."
            ))),
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to send sync command: {e}"
            ))),
        }
    }

    fn tool_set_multi_preset_choreography(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<ToolCallResult, JsonRpcError> {
        let cadence_mode = opt_string(args, "cadence_mode")
            .unwrap_or_else(|| "Natural Sentence Cadence (Recommended)".to_string());
        let lock_alignment = opt_bool(args, "lock_alignment").unwrap_or(true);
        let unified_zoom = opt_bool(args, "unified_zoom").unwrap_or(true);

        let mut resolved = Vec::new();
        if let Some(arr) = args.get("preset_paths").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(raw) = item.as_str() {
                    if let Some(rp) = resolve_preset_path(raw, &self.config.app_config) {
                        let s = rp.to_string_lossy().into_owned();
                        if !resolved.contains(&s) {
                            resolved.push(s);
                        }
                    }
                }
            }
        }

        let effective_mode =
            if resolved.len() >= 2 && cadence_mode == "Single Preset (Disabled)" {
                "Natural Sentence Cadence (Recommended)".to_string()
            } else {
                cadence_mode
            };

        match self.write_mcp_sync(
            "set_multi_preset_choreography",
            json!({
                "multi_preset_mode": effective_mode,
                "multi_preset_pool": resolved,
                "multi_preset_lock_alignment": lock_alignment,
                "multi_preset_unified_zoom": unified_zoom
            }),
        ) {
            Ok(()) => {
                let names: Vec<String> = resolved
                    .iter()
                    .filter_map(|p| {
                        Path::new(p)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_string)
                    })
                    .collect();
                Ok(ToolCallResult::text(format!(
                    "Choreography pool configured with {} presets ({}) in mode '{}'.",
                    resolved.len(),
                    names.join(", "),
                    effective_mode
                )))
            }
            Err(e) => Ok(ToolCallResult::error_text(format!(
                "Failed to configure choreography: {e}"
            ))),
        }
    }

    // --- Settings Resolution & Live Sync ---

    fn write_mcp_sync(&self, action_name: &str, payload: Value) -> Result<()> {
        if let Some(parent) = self.config.mcp_sync_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let mut current: Vec<Value> = if self.config.mcp_sync_path.is_file() {
            let content = std::fs::read_to_string(&self.config.mcp_sync_path).unwrap_or_default();
            let trimmed = content.trim();
            if trimmed.is_empty() {
                Vec::new()
            } else {
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(Value::Array(arr)) => arr,
                    Ok(obj @ Value::Object(_)) => vec![obj],
                    _ => Vec::new(),
                }
            }
        } else {
            Vec::new()
        };

        current.push(json!({
            "timestamp": now_unix_secs(),
            "action": action_name,
            "payload": payload
        }));
        std::fs::write(&self.config.mcp_sync_path, serde_json::to_string(&current)?)?;
        Ok(())
    }

    fn read_latest_mcp_sync(&self, action_name: &str) -> Option<Map<String, Value>> {
        if !self.config.mcp_sync_path.is_file() {
            return None;
        }
        let content = std::fs::read_to_string(&self.config.mcp_sync_path).ok()?;
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return None;
        }
        let val: Value = serde_json::from_str(trimmed).ok()?;
        let items: Vec<Value> = match val {
            Value::Array(arr) => arr,
            obj @ Value::Object(_) => vec![obj],
            _ => return None,
        };
        for item in items.into_iter().rev() {
            if item.get("action").and_then(|v| v.as_str()) == Some(action_name) {
                if let Some(payload) = item.get("payload").and_then(|v| v.as_object()) {
                    return Some(payload.clone());
                }
            }
        }
        None
    }

    pub fn build_render_settings(
        &self,
        clean_video: &str,
        args: &Map<String, Value>,
    ) -> Result<RenderSettings> {
        let mut merged = serde_json::to_value(RenderSettings::default())?
            .as_object()
            .cloned()
            .unwrap_or_default();

        merged.insert(
            "input_video".to_string(),
            Value::String(clean_video.to_string()),
        );

        // 1. Apply live mcp_sync defaults if available
        if let Some(sync_sfx) = self.read_latest_mcp_sync("update_sfx_settings") {
            merge_json_map(&mut merged, &sync_sfx);
        }
        if let Some(sync_anim) = self.read_latest_mcp_sync("update_animation_settings") {
            merge_json_map(&mut merged, &sync_anim);
        }
        if let Some(sync_ft) = self.read_latest_mcp_sync("update_face_tracking_settings") {
            merge_json_map(&mut merged, &sync_ft);
        }
        if let Some(sync_choreo) = self.read_latest_mcp_sync("set_multi_preset_choreography") {
            merge_json_map(&mut merged, &sync_choreo);
        }

        // 2. Load preset_path (.zeta or .json) if requested
        if let Some(raw_preset) = opt_string(args, "preset_path") {
            let resolved = resolve_preset_path(&raw_preset, &self.config.app_config).ok_or_else(
                || McpError::InvalidParams(format!("Preset '{raw_preset}' not found")),
            )?;
            let loaded = load_preset_file(&resolved)?;
            merge_json_map(&mut merged, &loaded.raw_settings);

            // Resolve any relative/named presets inside the preset's own multi_preset_pool
            if let Some(Value::Array(pool)) = merged.get("multi_preset_pool").cloned() {
                let resolved_pool = self.resolve_preset_pool(&pool);
                if !resolved_pool.is_empty() {
                    merged.insert(
                        "multi_preset_pool".to_string(),
                        Value::Array(resolved_pool.into_iter().map(Value::String).collect()),
                    );
                    let mode_is_single = merged
                        .get("multi_preset_mode")
                        .and_then(|v| v.as_str())
                        .map(|m| m == "Single Preset (Disabled)")
                        .unwrap_or(true);
                    if mode_is_single {
                        merged.insert(
                            "multi_preset_mode".to_string(),
                            Value::String("Natural Sentence Cadence (Recommended)".to_string()),
                        );
                    }
                }
            }
        }

        // 3. Apply explicit caller arguments on top (so caller overrides never get wiped by preset defaults)
        merge_json_map(&mut merged, args);

        // Handle transcription_model -> accuracy_level mapping if accuracy_level wasn't specified directly
        if !args.contains_key("accuracy_level") {
            if let Some(tm) = opt_string(args, "transcription_model") {
                let lower = tm.to_lowercase();
                let acc = if lower == "tiny" {
                    "Fast (Default)"
                } else {
                    "High Accuracy"
                };
                merged.insert("accuracy_level".to_string(), Value::String(acc.to_string()));
            }
        }

        // Auto-detect if caller passed an audio file path into sfx_preset_choice
        if let Some(preset_val) = merged
            .get("sfx_preset_dropdown")
            .and_then(|v| v.as_str())
            .map(clean_path_str)
        {
            if Path::new(&preset_val).is_file() {
                merged.insert("sfx_upload_file".to_string(), Value::String(preset_val));
                merged.insert("enable_sfx".to_string(), Value::Bool(true));
            }
        }
        if let Some(upload_val) = merged
            .get("sfx_upload_file")
            .and_then(|v| v.as_str())
            .map(clean_path_str)
        {
            if !upload_val.is_empty() {
                let exists = Path::new(&upload_val).is_file();
                merged.insert("sfx_upload_file".to_string(), Value::String(upload_val));
                if exists && !args.contains_key("enable_sfx") {
                    merged.insert("enable_sfx".to_string(), Value::Bool(true));
                }
            }
        }

        // Resolve caller-provided multi_preset_pool if present
        if let Some(Value::Array(pool)) = args.get("multi_preset_pool") {
            let resolved_pool = self.resolve_preset_pool(pool);
            let pool_len = resolved_pool.len();
            merged.insert(
                "multi_preset_pool".to_string(),
                Value::Array(resolved_pool.into_iter().map(Value::String).collect()),
            );
            if pool_len >= 2
                && !args.contains_key("multi_preset_mode")
                && merged
                    .get("multi_preset_mode")
                    .and_then(|v| v.as_str())
                    .map(|m| m == "Single Preset (Disabled)")
                    .unwrap_or(true)
            {
                merged.insert(
                    "multi_preset_mode".to_string(),
                    Value::String("Natural Sentence Cadence (Recommended)".to_string()),
                );
            }
        }

        // Ensure input_video remains the normalized video path
        merged.insert(
            "input_video".to_string(),
            Value::String(clean_video.to_string()),
        );

        let settings: RenderSettings = serde_json::from_value(Value::Object(merged))?;
        Ok(settings)
    }

    fn resolve_preset_pool(&self, raw_pool: &[Value]) -> Vec<String> {
        let mut resolved = Vec::new();
        for item in raw_pool {
            if let Some(s) = item.as_str() {
                if let Some(rp) = resolve_preset_path(s, &self.config.app_config) {
                    let path_str = rp.to_string_lossy().into_owned();
                    if !resolved.contains(&path_str) {
                        resolved.push(path_str);
                    }
                }
            }
        }
        resolved
    }
}

impl RpcHandler for McpServer {
    fn handle_message(&self, msg: IncomingMessage) -> Option<JsonRpcResponse> {
        let Some(id) = msg.id.clone() else {
            // Notifications produce NO JSON-RPC response on stdout.
            match msg.method.as_str() {
                "notifications/initialized" | "initialized" => {
                    logging::info("MCP client sent initialized notification");
                }
                "notifications/cancelled" => {
                    logging::debug("MCP client cancelled a pending notification/request");
                }
                other => {
                    logging::debug(format!("Ignored MCP notification '{other}'"));
                }
            }
            return None;
        };

        let result = match msg.method.as_str() {
            "initialize" => self.handle_initialize(msg.params),
            "ping" => Ok(json!({})),
            "tools/list" => self.handle_tools_list(),
            "tools/call" => self.handle_tools_call(msg.params),
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err(JsonRpcError::new(
                ERR_METHOD_NOT_FOUND,
                format!("Method not found: '{other}'"),
            )),
        };

        Some(match result {
            Ok(val) => JsonRpcResponse::ok(id, val),
            Err(err) => JsonRpcResponse::err(id, err),
        })
    }
}

fn canonicalize_settings_key(key: &str) -> &str {
    match key {
        "font_preset_choice" | "font_preset" => "font_preset_dropdown",
        "font_file" => "font_upload",
        "output_mode" => "output_mode_dropdown",
        "lines_per_caption" | "lines_mode" => "lines_mode_dropdown",
        "sfx_preset_choice" | "sfx_preset" => "sfx_preset_dropdown",
        "audio_aspect_ratio" => "audio_aspect",
        "font_size" => "font_size_slider",
        "bottom_font_size" => "bottom_font_size_slider",
        "t1_top_hex" => "t1_top",
        "t1_mid_hex" => "t1_mid",
        "t1_bot_hex" => "t1_bot",
        "t1_shadow_hex" => "t1_shadow",
        "t2_top_hex" => "t2_top",
        "t2_mid_hex" => "t2_mid",
        "t2_bot_hex" => "t2_bot",
        "t2_shadow_hex" => "t2_shadow",
        "t1_glow_hex" => "t1_glow",
        "t2_glow_hex" => "t2_glow",
        "max_words_per_chunk" => "max_words_slider",
        "max_chars_per_line" => "max_chars_slider",
        "sfx_volume" => "sfx_volume_slider",
        "sfx_cooldown" => "sfx_cooldown_slider",
        "min_cooldown" => "min_cooldown_slider",
        "zoom_hold" => "zoom_hold_slider",
        other => other,
    }
}

fn merge_json_map(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    const IGNORED_KEYS: &[&str] = &[
        "video_path",
        "input_video",
        "input_audio",
        "preset_path",
        "word_replacements",
        "use_cached_transcript",
        "async_mode",
        "transcription_model",
    ];
    for (k, v) in src {
        if v.is_null() {
            continue;
        }
        let canonical = canonicalize_settings_key(k);
        if IGNORED_KEYS.contains(&canonical) {
            continue;
        }
        dst.insert(canonical.to_string(), v.clone());
    }
}

fn req_string(args: &Map<String, Value>, key: &str) -> std::result::Result<String, JsonRpcError> {
    match args.get(key).and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => Ok(s.to_string()),
        _ => Err(JsonRpcError::new(
            ERR_INVALID_PARAMS,
            format!("Missing or invalid required string parameter '{key}'"),
        )),
    }
}

fn req_bool(args: &Map<String, Value>, key: &str) -> std::result::Result<bool, JsonRpcError> {
    match args.get(key).and_then(|v| v.as_bool()) {
        Some(b) => Ok(b),
        None => Err(JsonRpcError::new(
            ERR_INVALID_PARAMS,
            format!("Missing or invalid required boolean parameter '{key}'"),
        )),
    }
}

fn opt_string(args: &Map<String, Value>, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn opt_bool(args: &Map<String, Value>, key: &str) -> Option<bool> {
    args.get(key).and_then(|v| v.as_bool())
}

fn opt_i64(args: &Map<String, Value>, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_f64().map(|f| f.round() as i64))
    })
}

fn opt_f64(args: &Map<String, Value>, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64())
}

fn opt_string_map(
    args: &Map<String, Value>,
    key: &str,
) -> std::result::Result<Option<HashMap<String, String>>, JsonRpcError> {
    let Some(val) = args.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(obj) = val.as_object() else {
        return Err(JsonRpcError::new(
            ERR_INVALID_PARAMS,
            format!("Parameter '{key}' must be a JSON object"),
        ));
    };
    let mut map = HashMap::with_capacity(obj.len());
    for (k, v) in obj {
        let s = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => {
                return Err(JsonRpcError::new(
                    ERR_INVALID_PARAMS,
                    format!("Value for '{k}' in '{key}' must be a string"),
                ));
            }
        };
        map.insert(k.clone(), s);
    }
    Ok(Some(map))
}
