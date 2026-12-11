//! `eframe::App` implementation (`ZetaCapApp`) coordinating layout, debounced live preview,
//! worker event polling, `mcp_sync.json` synchronization, and modal dialogs.

use crate::panels::{prep_studio, preview_panel, settings_panel, word_editor};
use crate::state::{
    write_claude_desktop_mcp_config, McpSyncEvent, ScreenMode, StudioState, PREVIEW_DEBOUNCE,
};
use crate::theme::{
    apply_obsidian_theme, primary_amber_button, secondary_button, tab_button, AMBER_PRIMARY,
    BANNER_BLUE_BG, BANNER_BLUE_BORDER, BORDER_SUBTLE, CARD_BG, DANGER_BG, DANGER_RED, EMERALD,
    OBSIDIAN_BG, TEXT_BRIGHT, TEXT_MUTED,
};
use crate::workers::{WorkerEvent, WorkerManager};
use egui::{ColorImage, Context, RichText, TextureHandle, TextureOptions, Vec2, ViewportCommand};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zetacap_core::AppConfig;

pub struct ZetaCapApp {
    pub state: StudioState,
    pub workers: WorkerManager,
    pub preview_texture: Option<TextureHandle>,
    pub last_mcp_poll: Instant,
    pub screenshot_target: Option<PathBuf>,
    pub screenshot_frames_waited: u32,
    pub screenshot_requested: bool,
    pub screenshot_done: Arc<AtomicBool>,
}

impl ZetaCapApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        app_config: AppConfig,
        screenshot_target: Option<PathBuf>,
    ) -> Self {
        apply_obsidian_theme(&cc.egui_ctx);
        let state = StudioState::new(app_config);
        Self {
            state,
            workers: WorkerManager::new(),
            preview_texture: None,
            last_mcp_poll: Instant::now(),
            screenshot_target,
            screenshot_frames_waited: 0,
            screenshot_requested: false,
            screenshot_done: Arc::new(AtomicBool::new(false)),
        }
    }

    fn poll_workers(&mut self, ctx: &Context) {
        let events = self.workers.poll();
        if events.is_empty() {
            return;
        }

        for ev in events {
            match ev {
                WorkerEvent::Progress {
                    kind,
                    fraction,
                    message,
                } => {
                    if let Some(ref mut active) = self.state.active_blocking_worker {
                        if active.kind == kind {
                            active.fraction = fraction.clamp(0.0, 1.0);
                            active.message = message;
                        }
                    }
                }
                WorkerEvent::TranscriptionDone(res) => {
                    self.state.active_blocking_worker = None;
                    self.workers.clear_cancel_handle();
                    match res {
                        Ok(words) => {
                            let count = words.len();
                            self.state.populate_words(&words);
                            self.state.set_notice(
                                false,
                                format!("Transcription complete: {count} words extracted."),
                            );
                        }
                        Err(e) => self.state.set_notice(true, e),
                    }
                }
                WorkerEvent::FaceTrackingDone(res) => {
                    self.state.active_blocking_worker = None;
                    self.workers.clear_cancel_handle();
                    match res {
                        Ok(keyframes) => {
                            let count = keyframes.len();
                            self.state.detected_face_keyframes = keyframes;
                            self.state.set_notice(
                                false,
                                format!("Face tracking complete: {count} keyframes computed."),
                            );
                        }
                        Err(e) => self.state.set_notice(true, e),
                    }
                }
                WorkerEvent::SilenceCheckDone(res) => {
                    self.state.active_blocking_worker = None;
                    self.workers.clear_cancel_handle();
                    match res {
                        Ok((is_prep, segments)) => {
                            let count = segments.len();
                            self.state.silence_segments = segments.clone();
                            if is_prep {
                                if segments.is_empty() {
                                    self.state
                                        .set_notice(true, "Video appears to be entirely silent!");
                                } else {
                                    self.state.prep.apply_silence_segments(&segments);
                                    self.state.set_notice(
                                        false,
                                        format!(
                                            "Auto-Cut detected {count} active speech segments."
                                        ),
                                    );
                                }
                            } else {
                                self.state.set_notice(
                                    false,
                                    format!("Silence check found {count} audible segments."),
                                );
                            }
                        }
                        Err(e) => self.state.set_notice(true, e),
                    }
                }
                WorkerEvent::StylePreviewDone { generation, result } => {
                    if generation == self.workers.current_preview_generation() {
                        self.state.preview_in_flight = false;
                        match result {
                            Ok(output) => {
                                let (w, h) = output.rgba.dimensions();
                                let color_image = ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    output.rgba.as_raw(),
                                );
                                self.preview_texture = Some(ctx.load_texture(
                                    "live_style_preview",
                                    color_image,
                                    TextureOptions::LINEAR,
                                ));
                                self.state.last_preview_size = Some((w, h));
                                self.state.preview_caption_summary = output.caption_summary;
                                if let Some(dur) = output.video_duration_sec {
                                    self.state.video_duration_sec = dur;
                                }
                            }
                            Err(e) => {
                                self.state
                                    .set_notice(true, format!("Style preview failed: {e}"));
                            }
                        }
                    }
                }
                WorkerEvent::RenderDone(res) => {
                    self.state.active_blocking_worker = None;
                    self.workers.clear_cancel_handle();
                    match res {
                        Ok(out_path) => {
                            self.state.last_render_output = Some(out_path.clone());
                            self.state.set_notice(
                                false,
                                format!(
                                    "Video rendered successfully! Saved to: {}",
                                    out_path.display()
                                ),
                            );
                        }
                        Err(e) => self.state.set_notice(true, e),
                    }
                }
                WorkerEvent::CompileDone(res) => {
                    self.state.active_blocking_worker = None;
                    self.workers.clear_cancel_handle();
                    match res {
                        Ok(compiled_path) => {
                            let s = compiled_path.to_string_lossy().into_owned();
                            self.state.settings.input_video = Some(s);
                            self.state.screen = ScreenMode::CaptionStudio;
                            self.state.mark_preview_dirty();
                            self.state.set_notice(
                                false,
                                format!("Compiled master video: {}", compiled_path.display()),
                            );
                        }
                        Err(e) => self.state.set_notice(true, e),
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    fn maybe_trigger_debounced_preview(&mut self, ctx: &Context) {
        if self.state.active_blocking_worker.is_some() {
            return;
        }
        if let Some(dirty_at) = self.state.preview_dirty_since {
            let elapsed = dirty_at.elapsed();
            let threshold = if self.preview_texture.is_none() {
                Duration::from_millis(50)
            } else {
                PREVIEW_DEBOUNCE
            };
            if elapsed >= threshold {
                self.state.preview_dirty_since = None;
                let (words, overrides) = self.state.export_words_and_overrides();
                let eff = self.state.effective_render_settings();
                self.state.preview_in_flight = true;
                self.workers.spawn_style_preview(
                    eff,
                    words,
                    overrides,
                    self.state.preview_timestamp_sec,
                    self.state.show_raw_video,
                    self.state.app_config.clone(),
                );
            } else {
                ctx.request_repaint_after(threshold - elapsed);
            }
        }
    }

    fn maybe_poll_mcp_sync(&mut self) {
        if self.last_mcp_poll.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_mcp_poll = Instant::now();
        let sync_path = PathBuf::from("mcp_sync.json");
        if !sync_path.is_file() {
            return;
        }
        let Ok(content) = std::fs::read_to_string(&sync_path) else {
            return;
        };
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return;
        }
        let events: Vec<McpSyncEvent> =
            if let Ok(list) = serde_json::from_str::<Vec<McpSyncEvent>>(trimmed) {
                list
            } else if let Ok(single) = serde_json::from_str::<McpSyncEvent>(trimmed) {
                vec![single]
            } else {
                return;
            };
        self.state.apply_mcp_sync_events(&events);
    }

    fn handle_screenshot_capture(&mut self, ctx: &Context) {
        let Some(ref target) = self.screenshot_target.clone() else {
            return;
        };
        if self.screenshot_done.load(Ordering::Relaxed) {
            self.screenshot_target = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if !self.screenshot_requested {
            self.screenshot_frames_waited += 1;
            if self.screenshot_frames_waited >= 6 && !self.state.preview_in_flight {
                self.screenshot_requested = true;
                let out_path = target.clone();
                let done_flag = Arc::clone(&self.screenshot_done);
                let ctx_clone = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let rgba_bytes: Vec<u8> = img
                        .pixels
                        .iter()
                        .flat_map(|c| [c.r(), c.g(), c.b(), c.a()])
                        .collect();
                    if let Some(rgba) = image::RgbaImage::from_raw(
                        img.width() as u32,
                        img.height() as u32,
                        rgba_bytes,
                    ) {
                        if let Some(parent) = out_path.parent() {
                            if !parent.as_os_str().is_empty() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                        }
                        let _ = rgba.save(&out_path);
                    }
                    done_flag.store(true, Ordering::Relaxed);
                    ctx_clone.request_repaint();
                });
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ZETACAP STUDIO")
                            .strong()
                            .size(14.0)
                            .color(AMBER_PRIMARY),
                    );
                    ui.separator();

                    if tab_button(
                        ui,
                        "Video Prep Studio",
                        self.state.screen == ScreenMode::PrepStudio,
                    )
                    .clicked()
                    {
                        self.state.screen = ScreenMode::PrepStudio;
                    }
                    if tab_button(
                        ui,
                        "Caption & VFX Studio",
                        self.state.screen == ScreenMode::CaptionStudio,
                    )
                    .clicked()
                    {
                        self.state.screen = ScreenMode::CaptionStudio;
                    }

                    ui.separator();

                    if secondary_button(ui, "Paths & Models").clicked() {
                        self.state.paths_draft = self.state.app_config.clone();
                        self.state.paths_modal_open = true;
                    }

                    if secondary_button(ui, "Connect to Claude (MCP)").clicked() {
                        match std::env::current_exe() {
                            Ok(exe) => match write_claude_desktop_mcp_config(&exe) {
                                Ok(cfg_path) => self.state.set_notice(
                                    false,
                                    format!(
                                        "Claude Desktop MCP integration written to {}",
                                        cfg_path.display()
                                    ),
                                ),
                                Err(e) => self.state.set_notice(true, e),
                            },
                            Err(e) => self
                                .state
                                .set_notice(true, format!("Failed resolving exe path: {e}")),
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(ref mut worker) = self.state.active_blocking_worker {
                            if !worker.cancel_requested && secondary_button(ui, "Cancel").clicked() {
                                worker.cancel_requested = true;
                                worker.message = "Cancelling...".to_string();
                                self.workers.request_cancel();
                            }
                            ui.add(
                                egui::ProgressBar::new(worker.fraction)
                                    .desired_width(170.0)
                                    .text(format!(
                                        "{}: {}%",
                                        worker.kind.title(),
                                        (worker.fraction * 100.0).round() as u32
                                    )),
                            );
                            ui.label(RichText::new(&worker.message).size(11.0).color(TEXT_MUTED));
                        }
                    });
                });
            });
    }

    fn render_banners(&mut self, ui: &mut egui::Ui) {
        if self.state.override_active {
            egui::Frame::new()
                .fill(DANGER_BG)
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "WORD OVERRIDE MODE: Editing selected word(s). Global font/color changes are locked. Click 'Deselect Word(s)' to return to global editing.",
                            )
                            .strong()
                            .color(TEXT_BRIGHT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, "Deselect Word(s)").clicked() {
                                self.state.clear_word_selection();
                            }
                        });
                    });
                });
        }

        if let Some(ref editing_path) = self.state.current_editing_preset.clone() {
            let name = editing_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Preset");
            egui::Frame::new()
                .fill(BANNER_BLUE_BG)
                .stroke(egui::Stroke::new(1.0, BANNER_BLUE_BORDER))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Editing Pool Preset: {name}"))
                                .strong()
                                .color(TEXT_BRIGHT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, "Close").clicked() {
                                self.state.current_editing_preset = None;
                                self.state.mark_preview_dirty();
                            }
                        });
                    });
                });
        }

        if let Some(ref notice) = self.state.notice.clone() {
            let (bg, fg) = if notice.is_error {
                (OBSIDIAN_BG, DANGER_RED)
            } else {
                (OBSIDIAN_BG, EMERALD)
            };
            egui::Frame::new()
                .fill(bg)
                .stroke(egui::Stroke::new(1.0, fg))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&notice.text).color(fg).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Dismiss").clicked() {
                                self.state.clear_notice();
                            }
                        });
                    });
                });
        }
    }

    fn render_modals(&mut self, ctx: &Context) {
        if self.state.paths_modal_open {
            let mut open = true;
            egui::Window::new("Paths & AI Models Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(540.0)
                .show(ctx, |ui| {
                    path_edit_row(
                        ui,
                        "OpenCV Models Dir:",
                        &mut self.state.paths_draft.opencv_model_dir,
                    );
                    path_edit_row(
                        ui,
                        "Whisper Models Dir:",
                        &mut self.state.paths_draft.whisper_model_dir,
                    );
                    path_edit_row(ui, "Output Dir:", &mut self.state.paths_draft.output_dir);
                    path_edit_row(
                        ui,
                        "User Fonts Dir:",
                        &mut self.state.paths_draft.user_fonts_dir,
                    );
                    path_edit_row(ui, "Presets Dir:", &mut self.state.paths_draft.presets_dir);

                    ui.separator();
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "Cancel").clicked() {
                            self.state.paths_modal_open = false;
                        }
                        if primary_amber_button(ui, "Save", Vec2::new(100.0, 28.0)).clicked() {
                            self.state.app_config = self.state.paths_draft.clone();
                            let _ = self.state.app_config.ensure_directories();
                            match self.state.app_config.save() {
                                Ok(()) => {
                                    self.state.refresh_resources();
                                    self.state.paths_modal_open = false;
                                    self.state
                                        .set_notice(false, "Saved configuration to ~/.zetacap/config.json.");
                                }
                                Err(e) => self
                                    .state
                                    .set_notice(true, format!("Failed saving config: {e}")),
                            }
                        }
                    });
                });
            if !open {
                self.state.paths_modal_open = false;
            }
        }

        if self.state.confirm_reset_open {
            let mut open = true;
            egui::Window::new("Reset Workspace")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Reset all settings, clear the caption table, and empty the preset pool?");
                    ui.separator();
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "Cancel").clicked() {
                            self.state.confirm_reset_open = false;
                        }
                        if primary_amber_button(ui, "Yes, Reset", Vec2::new(110.0, 28.0)).clicked() {
                            self.state.confirm_reset_open = false;
                            self.state.reset_workspace();
                        }
                    });
                });
            if !open {
                self.state.confirm_reset_open = false;
            }
        }
    }
}

fn path_edit_row(ui: &mut egui::Ui, label: &str, path: &mut PathBuf) {
    let mut s = path.to_string_lossy().into_owned();
    ui.horizontal(|ui| {
        ui.label(label);
        if ui
            .add(egui::TextEdit::singleline(&mut s).desired_width(290.0))
            .changed()
        {
            *path = PathBuf::from(&s);
        }
        if secondary_button(ui, "Browse...").clicked() {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&*path).pick_folder() {
                *path = dir;
            }
        }
    });
}

impl eframe::App for ZetaCapApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_workers(ctx);
        self.maybe_poll_mcp_sync();
        self.maybe_trigger_debounced_preview(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_screenshot_capture(&ctx);

        egui::Panel::top("zetacap_top_bar").show(ui, |ui| {
            self.render_top_bar(ui);
            self.render_banners(ui);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            match self.state.screen {
                ScreenMode::PrepStudio => {
                    prep_studio::render_prep_studio(
                        ui,
                        &mut self.state,
                        &mut self.workers,
                        self.preview_texture.as_ref(),
                    );
                }
                ScreenMode::CaptionStudio => {
                    let avail = ui.available_size();
                    let left_w = (avail.x * 0.48).clamp(380.0, 760.0);
                    egui::Panel::left("caption_settings_sidebar")
                        .resizable(true)
                        .default_size(left_w)
                        .min_size(360.0)
                        .max_size((avail.x * 0.65).max(400.0))
                        .show(ui, |ui| {
                            settings_panel::render_settings_panel(
                                ui,
                                &mut self.state,
                                &mut self.workers,
                            );
                        });

                    egui::CentralPanel::default().show(ui, |ui| {
                        let right_h = ui.available_height();
                        let preview_h = (right_h * 0.54).clamp(240.0, 560.0);
                        ui.allocate_ui(Vec2::new(ui.available_width(), preview_h), |ui| {
                            preview_panel::render_preview_panel(
                                ui,
                                &mut self.state,
                                &mut self.workers,
                                self.preview_texture.as_ref(),
                            );
                        });
                        ui.separator();
                        word_editor::render_word_editor(ui, &mut self.state);
                    });
                }
            }
        });

        self.render_modals(&ctx);
    }
}
