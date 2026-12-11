use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zetacap_core::{
    save_preset_json, AppConfig, LinesMode, OutputMode, RenderSettings, TrackingMode,
    WordTimestamp,
};
use zetacap_mcp::backend::{CompileSegment, McpBackend, RenderRequest};
use zetacap_mcp::error::{McpError, Result};
use zetacap_mcp::logging;
use zetacap_mcp::protocol::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE, JSONRPC_VERSION,
};
use zetacap_mcp::server::{McpServer, McpServerConfig};
use zetacap_mcp::transcript_cache::md5_hex;
use zetacap_mcp::transport::serve_streams;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

struct MockBackend {
    duration: f64,
    transcribe_calls: AtomicUsize,
    render_calls: AtomicUsize,
    fail_render: bool,
    render_delay: Duration,
    last_render_settings: Mutex<Option<RenderSettings>>,
    last_cached_words: Mutex<Option<Vec<WordTimestamp>>>,
    words_to_emit: Mutex<Vec<WordTimestamp>>,
}

impl MockBackend {
    fn new(duration: f64) -> Self {
        Self {
            duration,
            transcribe_calls: AtomicUsize::new(0),
            render_calls: AtomicUsize::new(0),
            fail_render: false,
            render_delay: Duration::from_millis(0),
            last_render_settings: Mutex::new(None),
            last_cached_words: Mutex::new(None),
            words_to_emit: Mutex::new(vec![
                WordTimestamp::new(0, "Hello", 0.0, 0.3),
                WordTimestamp::new(1, "world,", 0.3, 0.6),
                WordTimestamp::new(2, "zetta", 0.6, 0.9),
                WordTimestamp::new(3, "cap", 0.9, 1.2),
                WordTimestamp::new(4, "rocks!", 1.8, 2.2),
            ]),
        }
    }
}

impl McpBackend for MockBackend {
    fn probe_duration(&self, _video_path: &Path) -> Result<f64> {
        Ok(self.duration)
    }

    fn transcribe(&self, _video_path: &Path, _model: &str) -> Result<Vec<WordTimestamp>> {
        self.transcribe_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.words_to_emit.lock().unwrap().clone())
    }

    fn render_video(&self, req: RenderRequest) -> Result<PathBuf> {
        self.render_calls.fetch_add(1, Ordering::SeqCst);
        *self.last_render_settings.lock().unwrap() = Some(req.settings.clone());
        *self.last_cached_words.lock().unwrap() = req.cached_words.clone();

        if let Some(ref cb) = req.progress {
            cb(0.25, "Rendering typography...");
        }
        if !self.render_delay.is_zero() {
            std::thread::sleep(self.render_delay);
        }
        if self.fail_render {
            return Err(McpError::ToolExecution("simulated encoder failure".to_string()));
        }
        if let Some(ref cb) = req.progress {
            cb(0.95, "Finalizing MP4...");
        }

        let base = req
            .settings
            .input_video
            .as_deref()
            .unwrap_or("output.mp4");
        let out = Path::new(base).with_file_name("rendered_captioned.mp4");
        Ok(out)
    }

    fn compile_videos(
        &self,
        segments: &[CompileSegment],
        _music_path: Option<&Path>,
        _music_volume: f64,
        config: &AppConfig,
    ) -> Result<PathBuf> {
        if segments.is_empty() {
            return Err(McpError::InvalidParams("empty segments".to_string()));
        }
        Ok(config.output_dir.join("compiled_mock.mp4"))
    }
}

fn make_test_server(dir: &Path, duration: f64) -> (McpServer, Arc<MockBackend>, PathBuf) {
    let mut app_cfg = AppConfig::default();
    app_cfg.output_dir = dir.join("outputs");
    app_cfg.user_fonts_dir = dir.join("fonts");
    app_cfg.presets_dir = repo_root().join("presets");

    let cfg = McpServerConfig {
        app_config: app_cfg,
        transcript_cache_dir: dir.join("transcripts"),
        mcp_sync_path: dir.join("mcp_sync.json"),
        async_duration_threshold_secs: 45.0,
    };

    let video_path = dir.join("sample clip.mp4");
    std::fs::write(&video_path, b"fake-mp4-bytes").unwrap();

    let backend = Arc::new(MockBackend::new(duration));
    let server = McpServer::new(cfg, backend.clone());
    (server, backend, video_path)
}

#[test]
fn md5_matches_rfc1321_vectors() {
    assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(
        md5_hex(b"message digest"),
        "f96b697d7cb7938d525a2f31aaf161d0"
    );
}

#[test]
fn jsonrpc_framing_initialize_notifications_errors_and_batching() {
    let dir = tempfile::tempdir().unwrap();
    let (server, _, _) = make_test_server(dir.path(), 12.0);

    let input_lines = [
        // 1. Valid initialize request
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "1.0" }
            }
        })
        .to_string(),
        // 2. Blank line (ignored silently)
        "   ".to_string(),
        // 3. Notification (no "id" -> MUST emit zero output!)
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        })
        .to_string(),
        // 4. Ping with string ID
        json!({
            "jsonrpc": "2.0",
            "id": "ping-42",
            "method": "ping"
        })
        .to_string(),
        // 5. Malformed JSON -> -32700 Parse error
        "{not valid json".to_string(),
        // 6. Wrong jsonrpc version -> -32600 Invalid Request
        json!({
            "jsonrpc": "1.0",
            "id": 9,
            "method": "ping"
        })
        .to_string(),
        // 7. Unknown method -> -32601 Method not found
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "does/not/exist"
        })
        .to_string(),
        // 8. Batch containing 1 notification + 1 request -> returns 1-element array
        json!([
            { "jsonrpc": "2.0", "method": "notifications/cancelled" },
            { "jsonrpc": "2.0", "id": 11, "method": "ping" }
        ])
        .to_string(),
    ]
    .join("\n")
        + "\n";

    let mut out_bytes = Vec::new();
    serve_streams(Cursor::new(input_lines.as_bytes()), &mut out_bytes, &server).unwrap();

    let out_str = String::from_utf8(out_bytes).unwrap();
    let lines: Vec<&str> = out_str.lines().collect();
    // Notifications and blank lines must produce NO output lines.
    assert_eq!(lines.len(), 6, "unexpected output lines:\n{out_str}");

    let r0: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(r0["jsonrpc"], JSONRPC_VERSION);
    assert_eq!(r0["id"], 1);
    assert_eq!(r0["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(r0["result"]["serverInfo"]["name"], "ZetaCap AI Automation");
    assert!(r0["result"]["capabilities"]["tools"].is_object());

    let r1: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(r1["id"], "ping-42");
    assert_eq!(r1["result"], json!({}));

    let r2: Value = serde_json::from_str(lines[2]).unwrap();
    assert_eq!(r2["id"], Value::Null);
    assert_eq!(r2["error"]["code"], ERR_PARSE);

    let r3: Value = serde_json::from_str(lines[3]).unwrap();
    assert_eq!(r3["id"], 9);
    assert_eq!(r3["error"]["code"], ERR_INVALID_REQUEST);

    let r4: Value = serde_json::from_str(lines[4]).unwrap();
    assert_eq!(r4["id"], 10);
    assert_eq!(r4["error"]["code"], ERR_METHOD_NOT_FOUND);

    let r5: Value = serde_json::from_str(lines[5]).unwrap();
    let arr = r5.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], 11);
    assert_eq!(arr[0]["result"], json!({}));
}

#[test]
fn tools_list_schema_and_dispatch_validation() {
    let dir = tempfile::tempdir().unwrap();
    let (server, _, _) = make_test_server(dir.path(), 10.0);

    let req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list"
    })
    .to_string()
        + "\n";
    let mut out = Vec::new();
    serve_streams(Cursor::new(req.as_bytes()), &mut out, &server).unwrap();

    let resp: Value = serde_json::from_slice(&out).unwrap();
    let tools = resp["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();

    for required_tool in [
        "get_video_captions",
        "rectify_video_captions",
        "render_captions_video",
        "get_render_status",
        "list_presets",
        "compile_and_trim_video",
        "auto_cut_silences_video",
    ] {
        assert!(
            names.contains(&required_tool),
            "missing required tool '{required_tool}' in tools/list: {names:?}"
        );
    }

    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(!tool["description"].as_str().unwrap().is_empty(), "empty description for {name}");
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "inputSchema for {name} must be object");
        assert!(schema["properties"].is_object(), "properties missing for {name}");
    }

    // Unknown tool returns ERR_INVALID_PARAMS
    let bad_tool_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "nonexistent_tool", "arguments": {} }
    })
    .to_string()
        + "\n";
    let mut bad_out = Vec::new();
    serve_streams(Cursor::new(bad_tool_req.as_bytes()), &mut bad_out, &server).unwrap();
    let bad_resp: Value = serde_json::from_slice(&bad_out).unwrap();
    assert_eq!(bad_resp["error"]["code"], ERR_INVALID_PARAMS);

    // Missing required parameter returns ERR_INVALID_PARAMS
    let missing_arg_req = json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": { "name": "get_video_captions", "arguments": {} }
    })
    .to_string()
        + "\n";
    let mut missing_out = Vec::new();
    serve_streams(
        Cursor::new(missing_arg_req.as_bytes()),
        &mut missing_out,
        &server,
    )
    .unwrap();
    let missing_resp: Value = serde_json::from_slice(&missing_out).unwrap();
    assert_eq!(missing_resp["error"]["code"], ERR_INVALID_PARAMS);
}

#[test]
fn captions_cache_preview_and_transcript_rectification() {
    let dir = tempfile::tempdir().unwrap();
    let (server, backend, video_path) = make_test_server(dir.path(), 15.5);
    let video_str = video_path.to_string_lossy().into_owned();

    // Missing video returns error text cleanly
    let missing_res = server
        .call_tool(
            "get_video_captions",
            Some(json!({ "video_path": dir.path().join("nope.mp4") })),
        )
        .unwrap();
    assert!(missing_res.is_error);

    // 1. Initial transcription -> populates cache + numbered chunks
    let res1 = server
        .call_tool(
            "get_video_captions",
            Some(json!({ "video_path": format!("\"{video_str}\"") })),
        )
        .unwrap();
    assert!(!res1.is_error);
    assert_eq!(backend.transcribe_calls.load(Ordering::SeqCst), 1);
    let txt1 = match &res1.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    assert!(txt1.contains("Newly Transcribed (tiny)"));
    assert!(txt1.contains("1. [00:00.00 -> 00:00.60] (  #0-#1): \"Hello world,\""));
    assert!(txt1.contains("2. [00:00.60 -> 00:01.20] (  #2-#3): \"zetta cap\""));
    assert!(txt1.contains("3. [00:01.80 -> 00:02.20] (     #4): \"rocks!\""));

    // 2. Second call uses cache without calling Whisper again
    let res2 = server
        .call_tool(
            "get_video_captions",
            Some(json!({ "video_path": video_str })),
        )
        .unwrap();
    assert_eq!(backend.transcribe_calls.load(Ordering::SeqCst), 1);
    let txt2 = match &res2.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    assert!(txt2.contains("Cached Transcript"));

    // 3. Rectify by both word index and phrase replacement
    let rect_res = server
        .call_tool(
            "rectify_video_captions",
            Some(json!({
                "video_path": video_str,
                "word_index_replacements": { "0": "Hey" },
                "word_replacements": { "zetta cap": "ZetaCap" }
            })),
        )
        .unwrap();
    assert!(!rect_res.is_error);
    let rect_txt = match &rect_res.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    assert!(rect_txt.contains("Captions Rectified Successfully"));
    assert!(rect_txt.contains("**Total Replacements Applied**: 2"));
    assert!(rect_txt.contains("Hey world, ZetaCap rocks!"));

    // Verify cache persistence & micro-timing preservation
    let cached = server.cache().load(&video_path).unwrap();
    assert_eq!(cached.words.len(), 4);
    assert_eq!(cached.words[0].text, "Hey");
    assert_eq!(cached.words[2].text, "ZetaCap");
    assert!((cached.words[2].start - 0.6).abs() < 1e-6);
    assert!((cached.words[2].end - 1.2).abs() < 1e-6);
    assert_eq!(cached.history.len(), 1);

    // Fallback scan loads compatible cache files written with Python/zetacap-ai hash suffixes
    let compat_dir = dir.path().join("compat_cache");
    std::fs::create_dir_all(&compat_dir).unwrap();
    let compat_file = compat_dir.join("sample_clip_deadbeef01_transcript.json");
    std::fs::write(&compat_file, serde_json::to_string_pretty(&cached).unwrap()).unwrap();
    let compat_cache = zetacap_mcp::TranscriptCache::new(compat_dir);
    let compat_loaded = compat_cache.load(&video_path).unwrap();
    assert_eq!(compat_loaded.words.len(), 4);

    // 4. Unmatched rectification returns warning and preserves cached transcript
    let warn_res = server
        .call_tool(
            "rectify_video_captions",
            Some(json!({
                "video_path": video_str,
                "word_replacements": { "nonexistent phrase": "Replacement" },
                "word_index_replacements": { "abc": "BadIdx" }
            })),
        )
        .unwrap();
    let warn_txt = match &warn_res.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    assert!(warn_txt.contains("Warning: 0 Matches Found"));
    assert!(warn_txt.contains("Invalid word index 'abc'"));
    assert!(warn_txt.contains("nonexistent phrase"));
    assert_eq!(server.cache().load(&video_path).unwrap().history.len(), 1);

    // 5. Force re-transcribe invokes backend again
    let _ = server
        .call_tool(
            "get_video_captions",
            Some(json!({ "video_path": video_str, "force_retranscribe": true })),
        )
        .unwrap();
    assert_eq!(backend.transcribe_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn list_presets_and_render_with_preset_overrides_sync_and_async() {
    let dir = tempfile::tempdir().unwrap();
    let (mut server, backend, video_path) = make_test_server(dir.path(), 12.0);
    let video_str = video_path.to_string_lossy().into_owned();

    // 1. list_presets finds real repo presets
    let presets_res = server.call_tool("list_presets", None).unwrap();
    let presets_txt = match &presets_res.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    let presets: Vec<Value> = serde_json::from_str(presets_txt).unwrap();
    assert!(
        presets.iter().any(|p| p["filename"] == "clean white.zeta"),
        "expected clean white.zeta in installed presets: {presets:?}"
    );
    // Alias works too
    let alias_res = server.call_tool("list_available_presets", None).unwrap();
    assert!(!alias_res.is_error);

    // 2. Create a custom JSON preset and SFX file to test preset loading + caller override priority
    let custom_preset_path = dir.path().join("studio_custom.json");
    let mut preset_settings = RenderSettings::default();
    preset_settings.t1_top = "#AABBCC".to_string();
    preset_settings.lines_mode = LinesMode::SingleLine;
    preset_settings.enable_dynamic_tracking = false;
    preset_settings.tracking_mode = TrackingMode::EdgeClamping;
    save_preset_json(&custom_preset_path, "Studio Custom", &preset_settings).unwrap();

    let custom_sfx = dir.path().join("pop.wav");
    std::fs::write(&custom_sfx, b"RIFF-WAV").unwrap();

    // Populate transcript cache via get_video_captions first
    let _ = server
        .call_tool("get_video_captions", Some(json!({ "video_path": video_str })))
        .unwrap();
    assert_eq!(backend.transcribe_calls.load(Ordering::SeqCst), 1);

    // Sync render with preset + caller overrides + inline word_replacements
    let sync_res = server
        .call_tool(
            "render_captions_video",
            Some(json!({
                "video_path": video_str,
                "preset_path": custom_preset_path,
                "output_mode": "Export as Transparent MOV (Captions Only)",
                "enable_dynamic_tracking": true,
                "tracking_mode": "Cinematic Fluid Gimbal (Pro Steadicam)",
                "t1_top_hex": "#112233",
                "sfx_preset_choice": custom_sfx,
                "word_replacements": { "zetta cap": "ZetaCap" },
                "async_mode": false
            })),
        )
        .unwrap();
    assert!(!sync_res.is_error);
    // Should reuse cached transcript without calling Whisper again
    assert_eq!(backend.transcribe_calls.load(Ordering::SeqCst), 1);
    assert_eq!(backend.render_calls.load(Ordering::SeqCst), 1);

    let captured_settings = backend.last_render_settings.lock().unwrap().clone().unwrap();
    assert_eq!(captured_settings.lines_mode, LinesMode::SingleLine); // from preset
    assert_eq!(captured_settings.t1_top, "#112233"); // caller override wins over preset #AABBCC
    assert!(captured_settings.enable_dynamic_tracking); // caller override wins
    assert_eq!(
        captured_settings.tracking_mode,
        TrackingMode::CinematicFluidGimbal
    );
    assert_eq!(captured_settings.output_mode, OutputMode::TransparentMov);
    assert_eq!(
        captured_settings.sfx.upload_file.as_deref(),
        Some(custom_sfx.to_string_lossy().as_ref())
    );

    let captured_words = backend.last_cached_words.lock().unwrap().clone().unwrap();
    assert_eq!(captured_words[2].text, "ZetaCap");

    // 3. Real .zeta preset loading also works
    let zeta_res = server
        .call_tool(
            "render_captions_video",
            Some(json!({
                "video_path": video_str,
                "preset_path": "clean white landscape",
                "async_mode": false
            })),
        )
        .unwrap();
    assert!(!zeta_res.is_error);
    let zeta_settings = backend.last_render_settings.lock().unwrap().clone().unwrap();
    assert_eq!(zeta_settings.lines_mode, LinesMode::SingleLine);

    // 4. Auto-async for videos > 45s + polling get_render_status
    let mut cfg_long = server.config().clone();
    cfg_long.async_duration_threshold_secs = 45.0;
    let mut long_backend = MockBackend::new(62.5);
    long_backend.render_delay = Duration::from_millis(60);
    let long_backend = Arc::new(long_backend);
    server = McpServer::new(cfg_long, long_backend.clone());

    // Initially NOT_FOUND
    let empty_status = server.call_tool("get_render_status", None).unwrap();
    let empty_txt = match &empty_status.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    let empty_val: Value = serde_json::from_str(empty_txt).unwrap();
    assert_eq!(empty_val["status"], "NOT_FOUND");

    let start_res = server
        .call_tool(
            "render_captions_video",
            Some(json!({ "video_path": video_str })),
        )
        .unwrap();
    assert!(!start_res.is_error);
    let start_txt = match &start_res.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    let start_val: Value = serde_json::from_str(start_txt).unwrap();
    assert_eq!(start_val["status"], "STARTED");
    let job_id = start_val["job_id"].as_str().unwrap().to_string();
    assert!(job_id.starts_with("render_"));

    // Poll until COMPLETED (or timeout)
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut final_status = Value::Null;
    while Instant::now() < deadline {
        let st_res = server
            .call_tool("get_render_status", Some(json!({ "job_id": job_id })))
            .unwrap();
        let st_txt = match &st_res.content[0] {
            zetacap_mcp::ToolContent::Text { text } => text,
        };
        let st_val: Value = serde_json::from_str(st_txt).unwrap();
        if st_val["status"] == "COMPLETED" {
            final_status = st_val;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(final_status["status"], "COMPLETED");
    assert_eq!(final_status["progress"], 100);
    assert!(final_status["output_path"]
        .as_str()
        .unwrap()
        .ends_with("rendered_captioned.mp4"));

    // Omitting job_id resolves most recent job
    let latest_res = server.call_tool("get_render_status", None).unwrap();
    let latest_txt = match &latest_res.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    let latest_val: Value = serde_json::from_str(latest_txt).unwrap();
    assert_eq!(latest_val["job_id"], job_id);

    // 5. Failed background job reports FAILED + error
    let mut fail_backend = MockBackend::new(10.0);
    fail_backend.fail_render = true;
    let fail_server = McpServer::new(server.config().clone(), Arc::new(fail_backend));
    let fail_start = fail_server
        .call_tool(
            "render_captions_video",
            Some(json!({ "video_path": video_str, "async_mode": true })),
        )
        .unwrap();
    let fail_start_txt = match &fail_start.content[0] {
        zetacap_mcp::ToolContent::Text { text } => text,
    };
    let fail_job_id = serde_json::from_str::<Value>(fail_start_txt).unwrap()["job_id"]
        .as_str()
        .unwrap()
        .to_string();

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut fail_status = Value::Null;
    while Instant::now() < deadline {
        let st = fail_server
            .call_tool("get_render_status", Some(json!({ "job_id": fail_job_id })))
            .unwrap();
        let st_txt = match &st.content[0] {
            zetacap_mcp::ToolContent::Text { text } => text,
        };
        let st_val: Value = serde_json::from_str(st_txt).unwrap();
        if st_val["status"] == "FAILED" {
            fail_status = st_val;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fail_status["status"], "FAILED");
    assert!(fail_status["error"]
        .as_str()
        .unwrap()
        .contains("simulated encoder failure"));
}

#[test]
fn mcp_sync_commands_and_zero_stdout_logging() {
    let dir = tempfile::tempdir().unwrap();
    let (server, backend, video_path) = make_test_server(dir.path(), 8.0);
    let log_file = dir.path().join("logs").join("zetacap.log");
    logging::init_log_file(&log_file, false);
    logging::info("test-log-line-must-not-hit-stdout");

    let log_contents = std::fs::read_to_string(&log_file).unwrap();
    assert!(log_contents.contains("test-log-line-must-not-hit-stdout"));

    let s1 = server
        .call_tool(
            "update_face_tracking_settings",
            Some(json!({
                "enable_dynamic_tracking": true,
                "tracking_mode": "Dynamic Punch & Reframe",
                "tracking_smoothness": 22,
                "tracking_start_sec": 1.5,
                "tracking_end_sec": 7.5
            })),
        )
        .unwrap();
    assert!(!s1.is_error);

    let s2 = server
        .call_tool(
            "set_multi_preset_choreography",
            Some(json!({
                "preset_paths": ["clean white.zeta", "green glow.zeta"]
            })),
        )
        .unwrap();
    assert!(!s2.is_error);

    // Render picks up synced face tracking & multi-preset choreography from mcp_sync.json
    let _ = server
        .call_tool(
            "render_captions_video",
            Some(json!({ "video_path": video_path, "async_mode": false })),
        )
        .unwrap();
    let s = backend.last_render_settings.lock().unwrap().clone().unwrap();
    assert!(s.enable_dynamic_tracking);
    assert_eq!(s.tracking_mode, TrackingMode::DynamicPunchReframe);
    assert_eq!(s.tracking_smoothness, 22);
    assert!((s.tracking_start_sec - 1.5).abs() < 1e-6);
    assert_eq!(s.multi_preset_pool.len(), 2);
    assert_eq!(s.multi_preset_mode, "Natural Sentence Cadence (Recommended)");

    // All remaining live sync tools execute cleanly
    assert!(!server
        .call_tool(
            "apply_alternating_styles",
            Some(json!({ "font_1": "Poppins Bold", "font_2": "Fraunces", "shadow_depth": 4 })),
        )
        .unwrap()
        .is_error);
    assert!(!server
        .call_tool(
            "update_animation_settings",
            Some(json!({ "pos_offset_y": -40, "enable_auto_zoom": true })),
        )
        .unwrap()
        .is_error);
    assert!(!server
        .call_tool(
            "update_sfx_settings",
            Some(json!({ "enable_sfx": true, "sfx_preset_choice": "Click" })),
        )
        .unwrap()
        .is_error);
    assert!(!server
        .call_tool(
            "update_color_grading_settings",
            Some(json!({ "color_grade_style": "Vibrant Pop" })),
        )
        .unwrap()
        .is_error);
    assert!(!server
        .call_tool(
            "override_word_style",
            Some(json!({ "target_word": "ZetaCap", "color_hex": "#FF7300" })),
        )
        .unwrap()
        .is_error);

    // compile_and_trim_video executes cleanly against backend
    let compile_res = server
        .call_tool(
            "compile_and_trim_video",
            Some(json!({
                "video_configs": [{ "path": video_path, "start": 0.0, "end": 5.0 }]
            })),
        )
        .unwrap();
    assert!(!compile_res.is_error);

    // Silence: ensure stdout framing via serve_streams never receives logs even when tools log internally
    let rpc_in = json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "tools/call",
        "params": {
            "name": "rectify_video_captions",
            "arguments": {
                "video_path": video_path,
                "word_replacements": { "hello": "Hi" }
            }
        }
    })
    .to_string()
        + "\n";
    let mut rpc_out = Vec::new();
    serve_streams(Cursor::new(rpc_in.as_bytes()), &mut rpc_out, &server).unwrap();
    let rpc_out_str = String::from_utf8(rpc_out).unwrap();
    assert_eq!(rpc_out_str.lines().count(), 1);
    let parsed: Value = serde_json::from_str(rpc_out_str.trim()).unwrap();
    assert_eq!(parsed["id"], 99);
    assert!(parsed["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Hi"));

    // Verify unused HashMap import doesn't warn; test direct Map parse
    let _unused: HashMap<String, String> = HashMap::new();
}
