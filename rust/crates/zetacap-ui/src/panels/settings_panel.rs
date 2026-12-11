//! Left-hand Studio Settings Panel:
//! - Single Project Workspace actions (`.zeta`/`.json` save/load, built-in presets, reset)
//! - Multi-Preset Alternating Choreography pool
//! - All 5 Settings Tabs (`Media`, `Typography`, `3D & Color`, `AI FX`, `Audio SFX`)

use crate::state::{OverrideField, SettingsTab, StudioState};
use crate::theme::{
    hex_color_picker, primary_amber_button, secondary_button, studio_card, tab_button,
    BORDER_SUBTLE, DANGER_RED, EMERALD, INDIGO_BADGE, OBSIDIAN_BG, TEAL_BADGE_BG, TEAL_BADGE_FG,
    TEXT_BRIGHT, TEXT_MUTED,
};
use crate::workers::WorkerManager;
use egui::{ComboBox, RichText, ScrollArea, Stroke, Ui, Vec2};
use std::path::Path;
use zetacap_core::{
    AudioAspectRatio, ColorGradeStyle, LinesMode, MultiFontMode, OutputMode,
    PresetChoreographyMode, SfxTriggerMode, Sheen3dScope, TextAnimationStyle, TrackingMode,
    VerticalAlignment,
};

const ACCURACY_LEVELS: &[&str] = &[
    "Fast (Default)",
    "High Accuracy (Requires Background Download)",
];

const ZOOM_TRANSITION_STYLES: &[&str] = &[
    "\u{1F30A} Lush S-Curve Cinematic Glide",
    "\u{26A1} Fast Snappy CapCut Punch",
];

const FACE_DETECTORS: &[&str] = &[
    "YuNet Deep Neural Network",
    "OpenCV Haar Cascade (Fallback CPU)",
];

const SFX_PRESETS: &[&str] = &[
    "Mixkit Modern Technology Select (Default - 0.5s Clean Click)",
    "Motion Design AfterEffects Pop (0.4s Punchy Pop)",
    "UI Caption Accent (Subtle Soft Bubble Pop)",
];

pub fn render_settings_panel(ui: &mut Ui, state: &mut StudioState, workers: &mut WorkerManager) {
    // 1. Single Project Workspace Actions
    studio_card(ui, "Single Project Workspace", |ui| {
        ui.horizontal_wrapped(|ui| {
            if secondary_button(ui, "Save Workspace (.zeta)").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Save ZetaCap Workspace")
                    .add_filter("Zeta Project", &["zeta"])
                    .add_filter("JSON Preset", &["json"])
                    .set_file_name("workspace.zeta")
                    .save_file()
                {
                    match state.save_preset_to_path(&path) {
                        Ok(()) => state.set_notice(
                            false,
                            format!("Project saved successfully to {}", path.display()),
                        ),
                        Err(e) => state.set_notice(true, e),
                    }
                }
            }

            if secondary_button(ui, "Open Workspace (.zeta/.json)").clicked() {
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Load ZetaCap Workspace / Preset")
                    .add_filter("ZetaCap Presets", &["zeta", "json"]);
                if state.app_config.presets_dir.is_dir() {
                    dialog = dialog.set_directory(&state.app_config.presets_dir);
                }
                if let Some(path) = dialog.pick_file() {
                    match state.apply_preset_file(&path, true, false) {
                        Ok(name) => state.set_notice(
                            false,
                            format!("Preset '{name}' loaded into editor."),
                        ),
                        Err(e) => state.set_notice(true, e),
                    }
                }
            }

            ui.menu_button("Built-in Presets v", |ui| {
                if state.installed_presets.is_empty() {
                    ui.label("No presets found.");
                } else {
                    let presets = state.installed_presets.clone();
                    for p in presets {
                        if ui.button(&p.name).clicked() {
                            match state.apply_preset_file(&p.path, true, false) {
                                Ok(name) => {
                                    state.set_notice(false, format!("Applied preset '{name}'."))
                                }
                                Err(e) => state.set_notice(true, e),
                            }
                            ui.close();
                        }
                    }
                }
            });

            if secondary_button(ui, "New / Reset").clicked() {
                state.confirm_reset_open = true;
            }
        });
        ui.label(
            RichText::new("Save or load your entire workspace configuration & bundled assets")
                .size(10.5)
                .color(TEXT_MUTED),
        );
    });

    ui.add_space(6.0);

    // 2. Multi-Preset Alternating Choreography Engine
    render_preset_pool_card(ui, state);

    ui.add_space(6.0);

    // 3. 5-Tab Bar
    ui.horizontal_wrapped(|ui| {
        for tab in SettingsTab::ALL {
            if tab_button(ui, tab.label(), state.active_tab == tab).clicked() {
                state.active_tab = tab;
            }
        }
    });

    ui.separator();

    // 4. Scrollable Active Tab Content
    let mut param_changed = false;
    ScrollArea::vertical()
        .id_salt("settings_tab_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match state.active_tab {
            SettingsTab::Media => param_changed |= render_tab_media(ui, state, workers),
            SettingsTab::Typography => param_changed |= render_tab_typography(ui, state),
            SettingsTab::ThreeDColor => param_changed |= render_tab_3d_color(ui, state),
            SettingsTab::AiFx => param_changed |= render_tab_ai_fx(ui, state, workers),
            SettingsTab::AudioSfx => param_changed |= render_tab_audio_sfx(ui, state),
        });

    if param_changed {
        state.mark_preview_dirty();
    }
}

fn render_preset_pool_card(ui: &mut Ui, state: &mut StudioState) {
    studio_card(ui, "Multi-Preset Alternating Choreography", |ui| {
        let pool_count = state.settings.multi_preset_pool.len();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Alternating Pool:").strong().size(11.5));
            if pool_count == 0 {
                ui.label(
                    RichText::new("(0 presets — Single Preset Mode)")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            } else if pool_count == 1 {
                ui.label(
                    RichText::new("● 1 Preset Active (Single Rotation)")
                        .size(11.0)
                        .color(EMERALD)
                        .strong(),
                );
            } else {
                ui.label(
                    RichText::new(format!("● {pool_count} Presets in Active Rotation"))
                        .size(11.0)
                        .color(EMERALD)
                        .strong(),
                );
            }
        });

        ui.horizontal(|ui| {
            ui.label("Cadence:");
            let modes = [
                PresetChoreographyMode::SinglePreset.as_str(),
                PresetChoreographyMode::AlternatingEveryChunk.as_str(),
                PresetChoreographyMode::AlternatingEveryTwoChunks.as_str(),
                PresetChoreographyMode::NaturalSentenceCadence.as_str(),
            ];
            let mut changed = false;
            ComboBox::from_id_salt("multi_preset_mode_combo")
                .selected_text(&state.settings.multi_preset_mode)
                .width(240.0)
                .show_ui(ui, |ui| {
                    for mode in modes {
                        if ui
                            .selectable_value(
                                &mut state.settings.multi_preset_mode,
                                mode.to_string(),
                                mode,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
            if changed {
                state.mark_preview_dirty();
            }
        });

        ui.horizontal_wrapped(|ui| {
            if secondary_button(ui, "+ Add Presets...").clicked() {
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Select Presets for Alternating Pool")
                    .add_filter("ZetaCap Presets", &["zeta", "json"]);
                if state.app_config.presets_dir.is_dir() {
                    dialog = dialog.set_directory(&state.app_config.presets_dir);
                }
                if let Some(files) = dialog.pick_files() {
                    for f in files {
                        state.add_to_preset_pool(&f);
                    }
                }
            }

            ui.menu_button("Built-in Presets v", |ui| {
                let presets = state.installed_presets.clone();
                for p in presets {
                    if ui.button(format!("+ {}", p.name)).clicked() {
                        state.add_to_preset_pool(&p.path);
                        ui.close();
                    }
                }
            });

            if secondary_button(ui, "Clear Pool").clicked() {
                state.clear_preset_pool();
            }
        });

        if state.settings.multi_preset_pool.is_empty() {
            egui::Frame::new()
                .fill(OBSIDIAN_BG)
                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                .corner_radius(4)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "No alternating presets added yet. Click '+ Add Presets' or 'Built-in Presets' to add 2+ presets.",
                        )
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                });
        } else {
            let mut remove_idx: Option<usize> = None;
            let mut edit_path: Option<std::path::PathBuf> = None;
            ScrollArea::vertical()
                .id_salt("preset_pool_list_scroll")
                .max_height(120.0)
                .show(ui, |ui| {
                    for (idx, p_str) in state.settings.multi_preset_pool.iter().enumerate() {
                        let p = Path::new(p_str);
                        let fname = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(p_str.as_str());
                        let is_zeta = p
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("zeta"));

                        egui::Frame::new()
                            .fill(OBSIDIAN_BG)
                            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                            .corner_radius(4)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    egui::Frame::new()
                                        .fill(INDIGO_BADGE)
                                        .corner_radius(3)
                                        .inner_margin(egui::Margin::symmetric(5, 1))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!("#{}", idx + 1))
                                                    .size(10.0)
                                                    .strong()
                                                    .color(TEXT_BRIGHT),
                                            );
                                        });
                                    ui.label(RichText::new(fname).size(11.5).strong());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button(RichText::new("x").color(DANGER_RED))
                                                .on_hover_text("Remove from pool")
                                                .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                            if ui
                                                .small_button("Edit")
                                                .on_hover_text("Load preset into editor tabs")
                                                .clicked()
                                            {
                                                edit_path = Some(p.to_path_buf());
                                            }
                                            let (bg, fg, tag) = if is_zeta {
                                                (TEAL_BADGE_BG, TEAL_BADGE_FG, ".zeta")
                                            } else {
                                                (BORDER_SUBTLE, TEXT_MUTED, ".json")
                                            };
                                            egui::Frame::new()
                                                .fill(bg)
                                                .corner_radius(3)
                                                .inner_margin(egui::Margin::symmetric(4, 1))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(tag).size(9.5).color(fg));
                                                });
                                        },
                                    );
                                });
                            });
                    }
                });
            if let Some(i) = remove_idx {
                state.remove_from_preset_pool(i);
            }
            if let Some(ep) = edit_path {
                if let Err(e) = state.apply_preset_file(&ep, false, true) {
                    state.set_notice(true, e);
                }
            }
        }

        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(
                    &mut state.settings.multi_preset_lock_alignment,
                    "Lock Baseline Alignment",
                )
                .changed()
            {
                state.mark_preview_dirty();
            }
            if ui
                .checkbox(
                    &mut state.settings.multi_preset_unified_zoom,
                    "Smart Auto-Zoom Harmony",
                )
                .changed()
            {
                state.mark_preview_dirty();
            }
        });
    });
}

fn render_tab_media(ui: &mut Ui, state: &mut StudioState, workers: &mut WorkerManager) -> bool {
    let mut changed = false;

    studio_card(ui, "Video / Audio Sources", |ui| {
        let mut video_str = state.settings.input_video.clone().unwrap_or_default();
        ui.label("Source Video (semicolon-separated for batch):");
        ui.horizontal(|ui| {
            if ui
                .add(egui::TextEdit::singleline(&mut video_str).desired_width(260.0))
                .changed()
            {
                state.settings.input_video = if video_str.trim().is_empty() {
                    None
                } else {
                    Some(video_str)
                };
                changed = true;
            }
            if secondary_button(ui, "Browse Video...").clicked() {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Select Source Video(s)")
                    .add_filter("Video Files", &["mp4", "mov", "avi", "mkv"])
                    .pick_files()
                {
                    let joined = files
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(";");
                    if !joined.is_empty() {
                        state.settings.input_video = Some(joined);
                        if let Some(first) = files.first() {
                            if let Some(dur) = crate::services::probe_video_duration(first) {
                                state.video_duration_sec = dur;
                            }
                        }
                        changed = true;
                    }
                }
            }
        });

        let mut audio_str = state.settings.input_audio.clone().unwrap_or_default();
        ui.label("Source Audio (optional):");
        ui.horizontal(|ui| {
            if ui
                .add(egui::TextEdit::singleline(&mut audio_str).desired_width(260.0))
                .changed()
            {
                state.settings.input_audio = if audio_str.trim().is_empty() {
                    None
                } else {
                    Some(audio_str)
                };
                changed = true;
            }
            if secondary_button(ui, "Browse Audio...").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Select Source Audio")
                    .add_filter("Audio Files", &["mp3", "wav", "aac", "m4a"])
                    .pick_file()
                {
                    state.settings.input_audio = Some(file.to_string_lossy().into_owned());
                    changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label("Audio-only Aspect:");
            ComboBox::from_id_salt("audio_aspect_combo")
                .selected_text(state.settings.audio_aspect.as_str())
                .show_ui(ui, |ui| {
                    for opt in [
                        AudioAspectRatio::Portrait9x16,
                        AudioAspectRatio::Landscape16x9,
                        AudioAspectRatio::Square1x1,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.audio_aspect, opt, opt.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Accuracy Level:");
            ComboBox::from_id_salt("accuracy_level_combo")
                .selected_text(&state.settings.accuracy_level)
                .show_ui(ui, |ui| {
                    for opt in ACCURACY_LEVELS {
                        if ui
                            .selectable_value(
                                &mut state.settings.accuracy_level,
                                (*opt).to_string(),
                                *opt,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Output Mode:");
            ComboBox::from_id_salt("output_mode_combo")
                .selected_text(state.settings.output_mode.as_str())
                .show_ui(ui, |ui| {
                    for opt in [
                        OutputMode::BurnIn,
                        OutputMode::GreenScreenMatte,
                        OutputMode::TransparentMov,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.output_mode, opt, opt.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });
    });

    ui.add_space(6.0);

    studio_card(ui, "Actions", |ui| {
        let busy = state.active_blocking_worker.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 30.0),
                    egui::Button::new("Transcribe Video (Whisper)"),
                )
                .clicked()
            {
                if let Some(first_vid) = state.input_video_paths().into_iter().next() {
                    let model_size = state.settings.whisper_model_size().to_string();
                    state.active_blocking_worker = Some(crate::state::WorkerProgressState {
                        kind: crate::state::WorkerKind::Transcription,
                        fraction: 0.05,
                        message: "Starting Whisper transcription...".to_string(),
                        cancel_requested: false,
                    });
                    workers.spawn_transcription(first_vid, model_size, state.app_config.clone());
                } else {
                    state.set_notice(true, "Please select a video file first.");
                }
            }

            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 30.0),
                    egui::Button::new("Live Style Preview"),
                )
                .clicked()
            {
                let (words, overrides) = state.export_words_and_overrides();
                let eff = state.effective_render_settings();
                state.preview_in_flight = true;
                workers.spawn_style_preview(
                    eff,
                    words,
                    overrides,
                    state.preview_timestamp_sec,
                    state.show_raw_video,
                    state.app_config.clone(),
                );
            }

            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 30.0),
                    egui::Button::new("Check Silences (FFmpeg)"),
                )
                .clicked()
            {
                if let Some(first_vid) = state.input_video_paths().into_iter().next() {
                    state.active_blocking_worker = Some(crate::state::WorkerProgressState {
                        kind: crate::state::WorkerKind::SilenceCheck,
                        fraction: 0.1,
                        message: "Checking audio silences...".to_string(),
                        cancel_requested: false,
                    });
                    workers.spawn_silence_check(
                        first_vid,
                        false,
                        state.prep.silence_aggression_db,
                        false,
                        state.app_config.clone(),
                    );
                } else {
                    state.set_notice(true, "Please select a video file first.");
                }
            }

            if primary_amber_button(
                ui,
                "Render Final Video",
                Vec2::new(ui.available_width(), 36.0),
            )
            .clicked()
            {
                let (words, overrides) = state.export_words_and_overrides();
                let eff = state.effective_render_settings();
                state.active_blocking_worker = Some(crate::state::WorkerProgressState {
                    kind: crate::state::WorkerKind::VideoRender,
                    fraction: 0.02,
                    message: "Starting final video render...".to_string(),
                    cancel_requested: false,
                });
                workers.spawn_render(eff, words, overrides, state.app_config.clone());
            }
        });

        if !state.silence_segments.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Last silence check: {} audible speech segments detected.",
                    state.silence_segments.len()
                ))
                .size(11.0)
                .color(EMERALD),
            );
        }
        if let Some(ref out) = state.last_render_output {
            ui.label(
                RichText::new(format!("Last render output: {}", out.display()))
                    .size(11.0)
                    .color(EMERALD),
            );
        }
    });

    changed
}

fn render_tab_typography(ui: &mut Ui, state: &mut StudioState) -> bool {
    let mut changed = false;

    studio_card(ui, "Font & Spacing", |ui| {
        let fonts = state.available_fonts.clone();

        ui.horizontal(|ui| {
            ui.label("Font Preset:");
            let mut font_changed = false;
            ComboBox::from_id_salt("font_preset_combo")
                .selected_text(&state.settings.font_preset)
                .show_ui(ui, |ui| {
                    for f in &fonts {
                        if ui
                            .selectable_value(&mut state.settings.font_preset, f.clone(), f)
                            .changed()
                        {
                            font_changed = true;
                        }
                    }
                });
            if font_changed {
                state.sync_override_from_settings(OverrideField::Font1);
                changed = true;
            }
            if secondary_button(ui, "Install Custom Font...").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Install Custom Font (.ttf / .otf)")
                    .add_filter("Font Files", &["ttf", "otf", "woff"])
                    .pick_file()
                {
                    match state.install_custom_font(&file) {
                        Ok(name) => state.set_notice(false, format!("Installed font '{name}'.")),
                        Err(e) => state.set_notice(true, e),
                    }
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label("Multi-Font Mode:");
            ComboBox::from_id_salt("multi_font_mode_combo")
                .selected_text(state.settings.multi_font_mode.as_str())
                .show_ui(ui, |ui| {
                    for m in [
                        MultiFontMode::SinglePrimary,
                        MultiFontMode::DualAlternating,
                        MultiFontMode::DualRandom,
                        MultiFontMode::ChunkWiseAlternation,
                        MultiFontMode::LineWiseContrast,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.multi_font_mode, m, m.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Font 2 Preset:");
            let mut font2_changed = false;
            ComboBox::from_id_salt("font_preset_2_combo")
                .selected_text(&state.settings.font_preset_choice_2)
                .show_ui(ui, |ui| {
                    for f in &fonts {
                        if ui
                            .selectable_value(
                                &mut state.settings.font_preset_choice_2,
                                f.clone(),
                                f,
                            )
                            .changed()
                        {
                            font2_changed = true;
                        }
                    }
                });
            if font2_changed {
                state.sync_override_from_settings(OverrideField::Font2);
                changed = true;
            }
        });

        changed |= ui
            .add(egui::Slider::new(&mut state.settings.font_size, 10..=200).text("Top Font Size"))
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.bottom_font_size, 10..=200)
                    .text("Bottom Font Size"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.max_words_per_chunk, 1..=8)
                    .text("Max Words / Chunk"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.max_chars_per_line, 15..=60)
                    .text("Max Chars / Line"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Lines Mode:");
            ComboBox::from_id_salt("lines_mode_combo")
                .selected_text(state.settings.lines_mode.as_str())
                .show_ui(ui, |ui| {
                    for m in [LinesMode::Auto, LinesMode::SingleLine, LinesMode::TwoLines] {
                        if ui
                            .selectable_value(&mut state.settings.lines_mode, m, m.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.line_spacing_scale, 0.5..=1.5)
                    .step_by(0.02)
                    .text("Line Spacing"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Vertical Alignment:");
            ComboBox::from_id_salt("vertical_align_combo")
                .selected_text(state.settings.vertical_alignment.as_str())
                .show_ui(ui, |ui| {
                    for a in [
                        VerticalAlignment::Center,
                        VerticalAlignment::Bottom,
                        VerticalAlignment::Top,
                        VerticalAlignment::UpperThird,
                        VerticalAlignment::BottomThird,
                        VerticalAlignment::BottomEdge,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.vertical_alignment, a, a.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Text Animation:");
            ComboBox::from_id_salt("text_anim_combo")
                .selected_text(state.settings.text_animation_style.as_str())
                .show_ui(ui, |ui| {
                    for a in [
                        TextAnimationStyle::ClassicWipe,
                        TextAnimationStyle::FadeInBlur,
                        TextAnimationStyle::Slide,
                    ] {
                        if ui
                            .selectable_value(
                                &mut state.settings.text_animation_style,
                                a,
                                a.as_str(),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        if ui
            .add(egui::Slider::new(&mut state.settings.pos_offset_x, -500..=500).text("X Offset"))
            .changed()
        {
            state.sync_override_from_settings(OverrideField::OffsetX);
            changed = true;
        }

        if ui
            .add(egui::Slider::new(&mut state.settings.pos_offset_y, -500..=500).text("Y Offset"))
            .changed()
        {
            state.sync_override_from_settings(OverrideField::OffsetY);
            changed = true;
        }

        changed |= ui
            .checkbox(
                &mut state.settings.random_brush_highlights,
                "Enable Random Green Brush Highlights",
            )
            .changed();
    });

    changed
}

fn render_tab_3d_color(ui: &mut Ui, state: &mut StudioState) -> bool {
    let mut changed = false;

    studio_card(ui, "Sheen & Shadows", |ui| {
        changed |= ui
            .checkbox(&mut state.settings.show_shadow, "Show Drop Shadow")
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut state.settings.shadow_depth, 0..=50).text("Shadow Depth"))
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.shadow_step_x, -20..=20)
                    .text("Shadow Step X"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.shadow_step_y, -20..=20)
                    .text("Shadow Step Y"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Sheen Scope:");
            ComboBox::from_id_salt("sheen_scope_combo")
                .selected_text(state.settings.sheen_3d_scope.as_str())
                .show_ui(ui, |ui| {
                    for s in [
                        Sheen3dScope::BothLines,
                        Sheen3dScope::TopLineOnly,
                        Sheen3dScope::BottomLineOnly,
                        Sheen3dScope::Disabled,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.sheen_3d_scope, s, s.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.gloss_intensity, 0.0..=2.5)
                    .step_by(0.1)
                    .text("Gloss Intensity"),
            )
            .changed();

        ui.separator();
        ui.label(RichText::new("Top Line Gradient (T1)").strong());
        let mut t1_changed = false;
        t1_changed |= hex_color_picker(ui, "t1_top", "T1 Top:", &mut state.settings.t1_top);
        t1_changed |= hex_color_picker(ui, "t1_mid", "T1 Mid:", &mut state.settings.t1_mid);
        t1_changed |= hex_color_picker(ui, "t1_bot", "T1 Bot:", &mut state.settings.t1_bot);
        if t1_changed {
            state.sync_override_from_settings(OverrideField::ColorT1);
            changed = true;
        }
        changed |= hex_color_picker(ui, "t1_shadow", "T1 Shadow:", &mut state.settings.t1_shadow);

        ui.separator();
        ui.label(RichText::new("Bottom Line Gradient (T2)").strong());
        let mut t2_changed = false;
        t2_changed |= hex_color_picker(ui, "t2_top", "T2 Top:", &mut state.settings.t2_top);
        t2_changed |= hex_color_picker(ui, "t2_mid", "T2 Mid:", &mut state.settings.t2_mid);
        t2_changed |= hex_color_picker(ui, "t2_bot", "T2 Bot:", &mut state.settings.t2_bot);
        if t2_changed {
            state.sync_override_from_settings(OverrideField::ColorT2);
            changed = true;
        }
        changed |= hex_color_picker(ui, "t2_shadow", "T2 Shadow:", &mut state.settings.t2_shadow);

        ui.separator();
        changed |= ui
            .checkbox(&mut state.settings.show_glow, "Enable Glow")
            .changed();
        changed |= hex_color_picker(ui, "t1_glow", "T1 Glow:", &mut state.settings.t1_glow);
        changed |= hex_color_picker(ui, "t2_glow", "T2 Glow:", &mut state.settings.t2_glow);
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.glow_strength, 0.1..=5.0)
                    .step_by(0.1)
                    .text("Glow Strength"),
            )
            .changed();

        ui.separator();
        changed |= ui
            .checkbox(&mut state.settings.bg_box_enable, "Enable Solid Background Box")
            .changed();
        changed |= hex_color_picker(ui, "bg_box_color", "BG Box Color:", &mut state.settings.bg_box_color);
    });

    changed
}

fn render_tab_ai_fx(ui: &mut Ui, state: &mut StudioState, workers: &mut WorkerManager) -> bool {
    let mut changed = false;

    studio_card(ui, "Professional 3D LUT Color Grading", |ui| {
        ui.horizontal(|ui| {
            ui.label("LUT Preset:");
            ComboBox::from_id_salt("color_grade_combo")
                .selected_text(state.settings.color_grade_style.as_str())
                .show_ui(ui, |ui| {
                    for s in [
                        ColorGradeStyle::None,
                        ColorGradeStyle::AutoCorrect,
                        ColorGradeStyle::CinematicTealOrange,
                        ColorGradeStyle::VibrantPop,
                        ColorGradeStyle::MoodyBw,
                        ColorGradeStyle::CustomUpload,
                    ] {
                        if ui
                            .selectable_value(
                                &mut state.settings.color_grade_style,
                                s,
                                s.as_str(),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        let mut lut_str = state.settings.custom_lut_path.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Custom .cube:");
            if ui
                .add(egui::TextEdit::singleline(&mut lut_str).desired_width(180.0))
                .changed()
            {
                state.settings.custom_lut_path = if lut_str.trim().is_empty() {
                    None
                } else {
                    Some(lut_str)
                };
                changed = true;
            }
            if secondary_button(ui, "Browse .cube...").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Select 3D LUT (.cube)")
                    .add_filter("Cube LUT", &["cube"])
                    .pick_file()
                {
                    state.settings.custom_lut_path = Some(file.to_string_lossy().into_owned());
                    state.settings.color_grade_style = ColorGradeStyle::CustomUpload;
                    changed = true;
                }
            }
        });
    });

    ui.add_space(6.0);

    studio_card(ui, "AI Face Zoom", |ui| {
        changed |= ui
            .checkbox(&mut state.settings.enable_auto_zoom, "Enable Auto-Zoom")
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.zoom_factor, 1.0..=2.0)
                    .step_by(0.05)
                    .text("Zoom Factor"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.zoom_frequency, 1..=10)
                    .text("Zoom Frequency"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Transition Style:");
            ComboBox::from_id_salt("zoom_transition_combo")
                .selected_text(&state.settings.zoom_transition_style)
                .show_ui(ui, |ui| {
                    for s in ZOOM_TRANSITION_STYLES {
                        if ui
                            .selectable_value(
                                &mut state.settings.zoom_transition_style,
                                (*s).to_string(),
                                *s,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Face Detector:");
            ComboBox::from_id_salt("face_detector_combo")
                .selected_text(&state.settings.face_detector_model)
                .show_ui(ui, |ui| {
                    for s in FACE_DETECTORS {
                        if ui
                            .selectable_value(
                                &mut state.settings.face_detector_model,
                                (*s).to_string(),
                                *s,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.min_cooldown, 2.0..=20.0)
                    .step_by(0.5)
                    .text("Zoom Cooldown (s)"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.zoom_hold, 1.5..=15.0)
                    .step_by(0.5)
                    .text("Zoom Hold (s)"),
            )
            .changed();
    });

    ui.add_space(6.0);

    studio_card(ui, "Dynamic Face Tracking (Auto-Frame)", |ui| {
        changed |= ui
            .checkbox(
                &mut state.settings.enable_dynamic_tracking,
                "Enable Continuous Face Tracking",
            )
            .changed();
        ui.horizontal(|ui| {
            ui.label("Tracking Mode:");
            ComboBox::from_id_salt("tracking_mode_combo")
                .selected_text(state.settings.tracking_mode.as_str())
                .show_ui(ui, |ui| {
                    for m in [
                        TrackingMode::CinematicFluidGimbal,
                        TrackingMode::DynamicPunchReframe,
                        TrackingMode::AutoZoomFillVoids,
                        TrackingMode::EdgeClamping,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.tracking_mode, m, m.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.tracking_smoothness, 1..=30)
                    .text("Smoothness (Frames)"),
            )
            .changed();
        ui.horizontal(|ui| {
            ui.label("Start (s):");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut state.settings.tracking_start_sec)
                        .speed(0.1)
                        .range(0.0..=9999.0),
                )
                .changed();
            ui.label("End (s):");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut state.settings.tracking_end_sec)
                        .speed(0.1)
                        .range(0.0..=9999.0),
                )
                .changed();
        });

        let busy = state.active_blocking_worker.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            if secondary_button(ui, "Analyze Face Tracking Keyframes").clicked() {
                if let Some(first_vid) = state.input_video_paths().into_iter().next() {
                    let eff = state.effective_render_settings();
                    state.active_blocking_worker = Some(crate::state::WorkerProgressState {
                        kind: crate::state::WorkerKind::FaceTracking,
                        fraction: 0.05,
                        message: "Running face detection...".to_string(),
                        cancel_requested: false,
                    });
                    workers.spawn_face_tracking(first_vid, eff, state.app_config.clone());
                } else {
                    state.set_notice(true, "Please select a video file first.");
                }
            }
        });
        if !state.detected_face_keyframes.is_empty() {
            ui.label(
                RichText::new(format!(
                    "Detected {} camera zoom/tracking keyframes.",
                    state.detected_face_keyframes.len()
                ))
                .size(11.0)
                .color(EMERALD),
            );
        }
    });

    ui.add_space(6.0);

    studio_card(ui, "Custom Rotoscope Text", |ui| {
        changed |= ui
            .checkbox(
                &mut state.settings.rotoscope_enable,
                "Enable Custom Rotoscope Text",
            )
            .changed();
        changed |= ui
            .checkbox(
                &mut state.settings.enable_3d_parallax,
                "Enable 3D Parallax (Artificial Camera Move)",
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Text:");
            changed |= ui
                .text_edit_singleline(&mut state.settings.custom_roto_text)
                .changed();
        });

        let fonts = state.available_fonts.clone();
        ui.horizontal(|ui| {
            ui.label("Font Preset:");
            ComboBox::from_id_salt("roto_font_combo")
                .selected_text(&state.settings.custom_roto_font)
                .show_ui(ui, |ui| {
                    for f in &fonts {
                        if ui
                            .selectable_value(
                                &mut state.settings.custom_roto_font,
                                f.clone(),
                                f,
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        let mut roto_font_file = state
            .settings
            .custom_roto_font_file
            .clone()
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Upload Font:");
            if ui
                .add(egui::TextEdit::singleline(&mut roto_font_file).desired_width(180.0))
                .changed()
            {
                state.settings.custom_roto_font_file = if roto_font_file.trim().is_empty() {
                    None
                } else {
                    Some(roto_font_file)
                };
                changed = true;
            }
            if secondary_button(ui, "Browse...").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Select Rotoscope Font")
                    .add_filter("Font Files", &["ttf", "otf", "woff"])
                    .pick_file()
                {
                    state.settings.custom_roto_font_file =
                        Some(file.to_string_lossy().into_owned());
                    changed = true;
                }
            }
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.custom_roto_font_size, 10..=300)
                    .text("Font Size"),
            )
            .changed();
        changed |= hex_color_picker(
            ui,
            "roto_color",
            "Color:",
            &mut state.settings.custom_roto_color,
        );
        changed |= ui
            .checkbox(&mut state.settings.custom_roto_show_glow, "Enable Glow")
            .changed();
        changed |= hex_color_picker(
            ui,
            "roto_glow_color",
            "Glow Color:",
            &mut state.settings.custom_roto_glow_color,
        );
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.custom_roto_glow_strength, 0.1..=5.0)
                    .step_by(0.1)
                    .text("Glow Strength"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.custom_roto_pos_x, -1000..=1000)
                    .text("Pos X Nudge"),
            )
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.custom_roto_pos_y, -1000..=1000)
                    .text("Pos Y Nudge"),
            )
            .changed();
        ui.horizontal(|ui| {
            ui.label("Start Sec:");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut state.settings.rotoscope_start_sec)
                        .speed(0.1)
                        .range(0.0..=999.0),
                )
                .changed();
            ui.label("End Sec:");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut state.settings.rotoscope_end_sec)
                        .speed(0.1)
                        .range(0.0..=999.0),
                )
                .changed();
        });
    });

    changed
}

fn render_tab_audio_sfx(ui: &mut Ui, state: &mut StudioState) -> bool {
    let mut changed = false;

    studio_card(ui, "Sound Effects", |ui| {
        changed |= ui
            .checkbox(&mut state.settings.sfx.enabled, "Enable SFX")
            .changed();

        ui.horizontal(|ui| {
            ui.label("Preset:");
            ComboBox::from_id_salt("sfx_preset_combo")
                .selected_text(&state.settings.sfx.preset)
                .show_ui(ui, |ui| {
                    for s in SFX_PRESETS {
                        if ui
                            .selectable_value(&mut state.settings.sfx.preset, (*s).to_string(), *s)
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        let mut custom_sfx = state.settings.sfx.upload_file.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Custom SFX:");
            if ui
                .add(egui::TextEdit::singleline(&mut custom_sfx).desired_width(180.0))
                .changed()
            {
                state.settings.sfx.upload_file = if custom_sfx.trim().is_empty() {
                    None
                } else {
                    Some(custom_sfx)
                };
                changed = true;
            }
            if secondary_button(ui, "Browse...").clicked() {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Select Custom SFX Audio")
                    .add_filter("Audio Files", &["mp3", "wav", "aac"])
                    .pick_file()
                {
                    state.settings.sfx.upload_file = Some(file.to_string_lossy().into_owned());
                    changed = true;
                }
            }
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.sfx.volume, 0.05..=1.0)
                    .step_by(0.05)
                    .text("Volume"),
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Trigger:");
            ComboBox::from_id_salt("sfx_trigger_combo")
                .selected_text(state.settings.sfx.trigger_mode.as_str())
                .show_ui(ui, |ui| {
                    for m in [
                        SfxTriggerMode::EveryChunk,
                        SfxTriggerMode::EverySecondChunk,
                        SfxTriggerMode::EveryWord,
                    ] {
                        if ui
                            .selectable_value(&mut state.settings.sfx.trigger_mode, m, m.as_str())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        changed |= ui
            .add(
                egui::Slider::new(&mut state.settings.sfx.cooldown, 0.10..=2.0)
                    .step_by(0.05)
                    .text("Cooldown (s)"),
            )
            .changed();
    });

    changed
}
