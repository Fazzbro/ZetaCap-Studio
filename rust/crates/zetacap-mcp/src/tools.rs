//! MCP tool schema definitions (`tools/list`) matching `project/mcp_server.py`.

use crate::protocol::McpToolDefinition;
use serde_json::{json, Value};

fn prop_str(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn prop_bool(desc: &str, default: bool) -> Value {
    json!({ "type": "boolean", "description": desc, "default": default })
}

fn prop_int(desc: &str, default: i64) -> Value {
    json!({ "type": "integer", "description": desc, "default": default })
}

fn prop_num(desc: &str, default: f64) -> Value {
    json!({ "type": "number", "description": desc, "default": default })
}

fn render_captions_schema() -> Value {
    let mut props = serde_json::Map::new();
    let entries: Vec<(&str, Value)> = vec![
        ("video_path", prop_str("Absolute path to the video file to be captioned.")),
        ("output_mode", json!({
            "type": "string",
            "description": "Output format: 'Burn directly into Video (Hardsubs)', 'Export as Transparent MOV (Captions Only)', or 'Export as Greenscreen MP4 (Captions Only)'.",
            "default": "Burn directly into Video (Hardsubs)"
        })),
        ("preset_path", prop_str("Optional preset name, filename, or path (.zeta or .json).")),
        ("motion_cues", json!({
            "type": "array",
            "description": "Optional /cinetic + haute-motion-director timed motion-graphic overlay cues. Presets: 'editorial_lower_third', 'odometer_metric', 'ui_terminal_card', 'kinetic_callout', 'fluted_glass_card'.",
            "items": {
                "type": "object",
                "properties": {
                    "id": prop_str("Unique cue ID."),
                    "preset": prop_str("One of: editorial_lower_third, odometer_metric, ui_terminal_card, kinetic_callout, fluted_glass_card."),
                    "start_sec": prop_num("Start time in seconds.", 0.5),
                    "duration_sec": prop_num("Duration in seconds.", 3.0),
                    "x_offset": prop_num("Horizontal pixel offset from center.", 0.0),
                    "y_offset": prop_num("Vertical pixel offset from center (e.g. -730 for headroom above speaker).", 0.0),
                    "scale": prop_num("Scale multiplier.", 1.0),
                    "motion_blur": prop_bool("Enable shutter-angle trail motion blur.", true),
                    "props": {
                        "type": "object",
                        "description": "Template props: title, subtitle, metricValue, metricPrefix, metricSuffix, commandText, statusLabel, accentWord, accent, surface, textColor."
                    }
                }
            }
        })),
        ("use_cached_transcript", prop_bool("If true, checks transcript cache first to bypass Whisper.", true)),
        ("word_replacements", json!({
            "type": "object",
            "additionalProperties": { "type": "string" },
            "description": "Optional phrase/word replacements to apply before rendering."
        })),
        ("async_mode", json!({
            "type": "boolean",
            "description": "If true, runs in background and returns job_id immediately. If omitted, auto-enables background mode for videos > 45s."
        })),
        ("transcription_model", json!({
            "type": "string",
            "description": "Whisper model size ('tiny', 'base', 'small').",
            "default": "tiny"
        })),
        ("audio_aspect_ratio", json!({
            "type": "string",
            "description": "Canvas aspect ratio ('16:9 Landscape (YouTube)', '9:16 (TikTok/Reels)', '1:1 (Square)').",
            "default": "16:9 Landscape (YouTube)"
        })),
        ("font_preset_choice", prop_str("Primary font preset name.")),
        ("font_file", prop_str("Custom primary font file path (.ttf/.otf).")),
        ("multi_font_mode", json!({
            "description": "Enable alternating/multi-font mode (boolean or mode string).",
            "oneOf": [{ "type": "boolean" }, { "type": "string" }]
        })),
        ("font_preset_choice_2", prop_str("Secondary font preset name.")),
        ("font_file_2", prop_str("Custom secondary font file path (.ttf/.otf).")),
        ("font_size", prop_int("Top line font size in pixels.", 75)),
        ("bottom_font_size", prop_int("Bottom line font size in pixels.", 75)),
        ("show_shadow", prop_bool("Enable 3D extruded shadow.", true)),
        ("shadow_depth", prop_int("3D extrusion stack depth.", 3)),
        ("shadow_step_x", prop_int("3D shadow X offset per layer.", 5)),
        ("shadow_step_y", prop_int("3D shadow Y offset per layer.", 5)),
        ("sheen_3d_scope", prop_str("3D sheen scope ('Both Lines', 'Top Line Only', 'Bottom Line Only', 'Disabled').")),
        ("gloss_intensity", prop_num("Specular gloss intensity (0.0 to 2.5).", 0.5)),
        ("t1_top_hex", prop_str("Top word gradient top hex color.")),
        ("t1_mid_hex", prop_str("Top word gradient middle hex color.")),
        ("t1_bot_hex", prop_str("Top word gradient bottom hex color.")),
        ("t1_shadow_hex", prop_str("Top word shadow hex color.")),
        ("t2_top_hex", prop_str("Bottom word gradient top hex color.")),
        ("t2_mid_hex", prop_str("Bottom word gradient middle hex color.")),
        ("t2_bot_hex", prop_str("Bottom word gradient bottom hex color.")),
        ("t2_shadow_hex", prop_str("Bottom word shadow hex color.")),
        ("show_glow", prop_bool("Enable outer text glow.", false)),
        ("t1_glow_hex", prop_str("Top word glow hex color.")),
        ("t2_glow_hex", prop_str("Bottom word glow hex color.")),
        ("glow_strength", prop_num("Glow blur intensity.", 0.5)),
        ("bg_box_enable", prop_bool("Enable background box behind captions.", false)),
        ("bg_box_color", prop_str("Background box hex color.")),
        ("max_words_per_chunk", prop_int("Maximum words per caption chunk.", 3)),
        ("max_chars_per_line", prop_int("Maximum characters per caption line.", 15)),
        ("lines_per_caption", json!({
            "description": "Lines per caption (1, 2, or mode string).",
            "oneOf": [{ "type": "integer" }, { "type": "string" }]
        })),
        ("line_spacing_scale", prop_num("Line spacing multiplier.", 1.0)),
        ("vertical_alignment", prop_str("Vertical anchor ('Center', 'Top', 'Upper Third', 'Bottom', 'Bottom-Third', 'Bottom Edge').")),
        ("pos_offset_x", prop_int("Horizontal offset in pixels.", 0)),
        ("pos_offset_y", prop_int("Vertical offset in pixels.", 0)),
        ("random_brush_highlights", prop_bool("Enable random brush stroke highlights.", false)),
        ("text_animation_style", prop_str("Text animation preset ('Classic Wipe (Default)', 'Fade-in Blur', 'Slide').")),
        ("color_grade_style", prop_str("Color grading LUT preset ('None', 'Auto-Correct', 'Cinematic Teal & Orange', 'Vibrant Pop', 'Moody B&W', 'Custom Upload (.cube)').")),
        ("custom_lut_path", prop_str("Path to custom .cube 3D LUT file.")),
        ("enable_auto_zoom", prop_bool("Enable AI auto-zoom camera punches.", false)),
        ("zoom_factor", prop_num("Zoom magnification factor.", 1.2)),
        ("zoom_frequency", json!({
            "description": "Zoom frequency cadence.",
            "oneOf": [{ "type": "number" }, { "type": "string" }]
        })),
        ("zoom_transition_style", prop_str("Zoom easing curve style.")),
        ("face_detector_model", prop_str("Face detection model choice.")),
        ("min_cooldown_slider", prop_num("Minimum cooldown between zoom punches in seconds.", 3.0)),
        ("zoom_hold_slider", prop_num("Zoom hold duration in seconds.", 2.0)),
        ("enable_dynamic_tracking", prop_bool("Enable continuous smoothed face tracking.", false)),
        ("tracking_mode", prop_str("Face tracking mode.")),
        ("tracking_smoothness", prop_int("Tracking smoothing factor.", 15)),
        ("tracking_start_sec", prop_num("Tracking start timestamp in seconds.", 0.0)),
        ("tracking_end_sec", prop_num("Tracking end timestamp in seconds (0 for end of video).", 0.0)),
        ("enable_sfx", prop_bool("Enable caption pop-up sound effects.", true)),
        ("sfx_preset_choice", prop_str("Built-in SFX preset name or audio path.")),
        ("sfx_upload_file", prop_str("Custom SFX audio file path (.wav/.mp3).")),
        ("sfx_volume", prop_num("SFX volume (0.0 to 1.0).", 0.30)),
        ("sfx_trigger_mode", prop_str("SFX trigger cadence.")),
        ("sfx_cooldown", prop_num("Minimum cooldown between SFX triggers in seconds.", 0.35)),
        ("rotoscope_enable", prop_bool("Enable subject rotoscope text layering.", false)),
        ("rotoscope_style", prop_str("Rotoscope layering style.")),
        ("rotoscope_outline_width", prop_int("Rotoscope outline stroke width.", 3)),
        ("custom_roto_text", prop_str("Custom background rotoscope text.")),
        ("custom_roto_font", prop_str("Custom rotoscope font name.")),
        ("custom_roto_font_file", prop_str("Custom rotoscope font path.")),
        ("custom_roto_font_size", prop_int("Custom rotoscope font size.", 150)),
        ("custom_roto_color", prop_str("Custom rotoscope text hex color.")),
        ("custom_roto_show_glow", prop_bool("Enable glow on custom rotoscope text.", false)),
        ("custom_roto_glow_color", prop_str("Custom rotoscope glow hex color.")),
        ("custom_roto_glow_strength", prop_num("Custom rotoscope glow intensity.", 1.0)),
        ("custom_roto_pos_x", prop_int("Custom rotoscope X offset.", 0)),
        ("custom_roto_pos_y", prop_int("Custom rotoscope Y offset.", 0)),
        ("rotoscope_start_sec", prop_num("Rotoscope active window start in seconds.", 0.0)),
        ("rotoscope_end_sec", prop_num("Rotoscope active window end in seconds.", 3.0)),
        ("rotoscope_downsample", prop_str("Rotoscope segmentation downsample setting.")),
        ("multi_preset_mode", prop_str("Multi-preset choreography cadence mode.")),
        ("multi_preset_pool", json!({
            "type": "array",
            "items": { "type": "string" },
            "description": "List of preset names or paths (.zeta/.json) to alternate between."
        })),
        ("multi_preset_lock_alignment", prop_bool("Lock vertical alignment across rotating presets.", true)),
        ("multi_preset_unified_zoom", prop_bool("Harmonize auto-zoom across pool presets.", true)),
    ];
    for (k, v) in entries {
        props.insert(k.to_string(), v);
    }
    json!({
        "type": "object",
        "properties": Value::Object(props),
        "required": ["video_path"]
    })
}

/// Returns all ZetaCap MCP tool definitions exposed in `tools/list`.
pub fn all_tool_definitions() -> Vec<McpToolDefinition> {
    vec![
        McpToolDefinition {
            name: "get_video_captions".to_string(),
            description: "Transcribes the video audio using Whisper with word-level timestamps, caches the transcript, and returns a structured, numbered caption list that can be reviewed and rectified directly in chat.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "video_path": prop_str("Absolute path to the video file to transcribe."),
                    "transcription_model": {
                        "type": "string",
                        "description": "Whisper model to use ('tiny', 'base', 'small', default 'tiny').",
                        "default": "tiny"
                    },
                    "force_retranscribe": prop_bool("If true, ignores any cached transcript and re-transcribes with Whisper.", false)
                },
                "required": ["video_path"]
            }),
        },
        McpToolDefinition {
            name: "rectify_video_captions".to_string(),
            description: "Applies text/phrase or word-index rectifications to the cached video caption transcript while preserving micro-timestamps.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "video_path": prop_str("Absolute path to the video file whose cached transcript to edit."),
                    "word_replacements": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Dictionary of phrase/word replacements (e.g. {\"zetta cap\": \"ZetaCap\"})."
                    },
                    "word_index_replacements": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Dictionary mapping specific word index (as string key, e.g. \"12\") to new text."
                    }
                },
                "required": ["video_path"]
            }),
        },
        McpToolDefinition {
            name: "render_captions_video".to_string(),
            description: "Automatically transcribes (or reuses cached/rectified transcript), applies animated 3D typography styles, AI face tracking/auto-zoom, color grading, SFX, and renders the final captioned video with full preset and multi-preset choreography support.".to_string(),
            input_schema: render_captions_schema(),
        },
        McpToolDefinition {
            name: "get_render_status".to_string(),
            description: "Checks the real-time status and progress of a background video rendering job. If job_id is omitted, returns the most recently submitted render job.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "job_id": prop_str("The job ID returned by render_captions_video (e.g. 'render_a1b2c3d4').")
                }
            }),
        },
        McpToolDefinition {
            name: "list_presets".to_string(),
            description: "Lists all available ZetaCap presets installed in the system (.zeta and .json), returning name, filename, path, and format.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpToolDefinition {
            name: "compile_and_trim_video".to_string(),
            description: "Compiles and trims video segments with optional screen-blend transitions and background music using FFmpeg filtergraphs.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "video_configs": {
                        "type": "array",
                        "description": "List of segment dicts with 'path', 'start', and 'end' (0 for end of clip).",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": prop_str("Absolute path to the source video file."),
                                "start": prop_num("Start time in seconds.", 0.0),
                                "end": prop_num("End time in seconds (0 for clip end).", 0.0)
                            },
                            "required": ["path", "start"]
                        }
                    },
                    "music_path": prop_str("Optional absolute path to background music audio file."),
                    "music_volume": prop_num("Background music volume (0.0 to 1.0).", 0.5)
                },
                "required": ["video_configs"]
            }),
        },
        McpToolDefinition {
            name: "auto_cut_silences_video".to_string(),
            description: "Automatically detects and removes silent pauses from a video using FFmpeg silencedetect and recompiles active segments.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "video_path": prop_str("Absolute path to the source video file."),
                    "noise_db": prop_int("Threshold in decibels to treat as silence (default -35).", -35),
                    "min_dur": prop_num("Minimum silence duration in seconds (default 0.5).", 0.5)
                },
                "required": ["video_path"]
            }),
        },
        McpToolDefinition {
            name: "apply_alternating_styles".to_string(),
            description: "Applies alternating fonts and colors to the first and second line of text in the live ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "font_1": prop_str("Primary line font name."),
                    "font_2": prop_str("Secondary line font name."),
                    "color_1": prop_str("Optional hex color for line 1."),
                    "color_2": prop_str("Optional hex color for line 2."),
                    "shadow_depth": prop_int("3D shadow extrusion depth.", 0)
                },
                "required": ["font_1", "font_2"]
            }),
        },
        McpToolDefinition {
            name: "update_animation_settings".to_string(),
            description: "Updates live animation, vertical offset, and auto-zoom settings in the ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pos_offset_y": prop_int("Vertical caption offset in pixels.", 0),
                    "enable_auto_zoom": prop_bool("Enable auto-zoom punches.", false),
                    "zoom_transition_style": {
                        "type": "string",
                        "description": "Zoom transition easing style.",
                        "default": "🌊 Lush S-Curve Cinematic Glide"
                    },
                    "enable_dynamic_tracking": prop_bool("Toggle continuous smoothed face tracking.", false),
                    "tracking_mode": prop_str("Tracking mode option.")
                }
            }),
        },
        McpToolDefinition {
            name: "update_face_tracking_settings".to_string(),
            description: "Updates live continuous dynamic face tracking settings in the ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "enable_dynamic_tracking": prop_bool("Enable dynamic face tracking.", true),
                    "tracking_mode": {
                        "type": "string",
                        "description": "Tracking strategy.",
                        "default": "Auto-Zoom to Fill Voids (Method B)"
                    },
                    "tracking_smoothness": prop_int("Smoothing factor.", 15),
                    "tracking_start_sec": prop_num("Tracking start time in seconds.", 0.0),
                    "tracking_end_sec": prop_num("Tracking end time in seconds (0 for full video).", 0.0)
                }
            }),
        },
        McpToolDefinition {
            name: "update_sfx_settings".to_string(),
            description: "Updates live SFX settings in the ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "enable_sfx": prop_bool("Enable or disable SFX.", true),
                    "sfx_preset_choice": prop_str("Built-in SFX preset name or audio path."),
                    "sfx_upload_file": prop_str("Absolute path to a custom .wav/.mp3 sound effect.")
                },
                "required": ["enable_sfx"]
            }),
        },
        McpToolDefinition {
            name: "update_color_grading_settings".to_string(),
            description: "Updates live color grading LUT settings in the ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "color_grade_style": {
                        "type": "string",
                        "description": "Color grade style preset.",
                        "default": "None"
                    },
                    "custom_lut_path": prop_str("Path to custom .cube LUT file.")
                }
            }),
        },
        McpToolDefinition {
            name: "override_word_style".to_string(),
            description: "Overrides the font or hex color for a specific word in the live ZetaCap UI via mcp_sync.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target_word": prop_str("Word text to match and style."),
                    "font": prop_str("Optional font override."),
                    "color_hex": prop_str("Optional hex color starting with #.")
                },
                "required": ["target_word"]
            }),
        },
        McpToolDefinition {
            name: "set_multi_preset_choreography".to_string(),
            description: "Configures multi-preset rotation choreography pool for ZetaCap live UI and rendering.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "cadence_mode": {
                        "type": "string",
                        "description": "Cadence mode ('Natural Sentence Cadence (Recommended)', 'Alternating (Every Chunk)', 'Alternating (Every 2 Chunks)', 'Single Preset (Disabled)').",
                        "default": "Natural Sentence Cadence (Recommended)"
                    },
                    "preset_paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "List of preset names, filenames, or absolute paths."
                    },
                    "lock_alignment": prop_bool("Keep baseline alignment locked across alternating presets.", true),
                    "unified_zoom": prop_bool("Harmonize auto-zoom across pool presets.", true)
                }
            }),
        },
    ]
}
