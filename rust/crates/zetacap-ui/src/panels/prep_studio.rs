//! Screen 0: Video Prep Studio (multi-clip trimming, splitting, background music, and Auto-Cut Silences).

use crate::services::probe_video_duration;
use crate::state::{ScreenMode, StudioState, WorkerKind, WorkerProgressState};
use crate::theme::{
    primary_amber_button, secondary_button, studio_card, AMBER_HOVER, BORDER_SUBTLE, OBSIDIAN_BG,
    TEXT_MUTED,
};
use crate::workers::WorkerManager;
use egui::{CornerRadius, RichText, ScrollArea, Stroke, TextureHandle, Ui, Vec2};
use zetacap_core::format_timestamp;

pub fn render_prep_studio(
    ui: &mut Ui,
    state: &mut StudioState,
    workers: &mut WorkerManager,
    preview_texture: Option<&TextureHandle>,
) {
    ui.columns(2, |cols| {
        // Left column: Clip & Segment Controls
        cols[0].vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                if secondary_button(ui, "+ Add Videos").clicked() {
                    if let Some(files) = rfd::FileDialog::new()
                        .set_title("Add Video Clips")
                        .add_filter("Video Files", &["mp4", "mov", "avi", "mkv"])
                        .pick_files()
                    {
                        for f in files {
                            let dur = probe_video_duration(&f).unwrap_or(10.0);
                            state.prep.add_video(f, dur);
                        }
                        if let Some(active) = state.prep.active_video() {
                            state.video_duration_sec = active.duration_sec;
                            state.settings.input_video =
                                Some(active.path.to_string_lossy().into_owned());
                            state.mark_preview_dirty();
                        }
                    }
                }
                if secondary_button(ui, "Start Over").clicked() {
                    state.prep.reset();
                }
                if secondary_button(ui, "-> Skip to Captions").clicked() {
                    state.screen = ScreenMode::CaptionStudio;
                }
            });

            ui.add_space(6.0);

            studio_card(ui, "Video Clips & Trim Segments", |ui| {
                if state.prep.videos.is_empty() {
                    ui.label(
                        RichText::new("No videos added yet. Click '+ Add Videos' to begin.")
                            .color(TEXT_MUTED),
                    );
                } else {
                    let mut select_video: Option<usize> = None;
                    let mut remove_video: Option<usize> = None;
                    let mut select_seg: Option<(usize, usize, f64)> = None;

                    ScrollArea::vertical()
                        .id_salt("prep_videos_scroll")
                        .max_height(360.0)
                        .show(ui, |ui| {
                            for (v_idx, item) in state.prep.videos.iter().enumerate() {
                                let is_active = state.prep.selected_video_idx == Some(v_idx);
                                let border = if is_active {
                                    Stroke::new(1.5, AMBER_HOVER)
                                } else {
                                    Stroke::new(1.0, BORDER_SUBTLE)
                                };
                                egui::Frame::new()
                                    .fill(OBSIDIAN_BG)
                                    .stroke(border)
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(8)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(item.filename());
                                            ui.label(
                                                RichText::new(format!(
                                                    "({:.2}s)",
                                                    item.duration_sec
                                                ))
                                                .size(11.0)
                                                .color(TEXT_MUTED),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Remove").clicked() {
                                                        remove_video = Some(v_idx);
                                                    }
                                                    if ui.small_button("Preview").clicked() {
                                                        select_video = Some(v_idx);
                                                    }
                                                },
                                            );
                                        });

                                        for (s_idx, (s, e)) in item.segments.iter().enumerate() {
                                            let seg_sel = is_active
                                                && state.prep.selected_segment_idx == Some(s_idx);
                                            if ui
                                                .selectable_label(
                                                    seg_sel,
                                                    format!(
                                                        "Clip {}: {:.2}s to {:.2}s",
                                                        s_idx + 1,
                                                        s,
                                                        e
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                select_seg = Some((v_idx, s_idx, *s));
                                            }
                                        }
                                    });
                                ui.add_space(4.0);
                            }
                        });

                    if let Some(v_idx) = select_video {
                        state.prep.selected_video_idx = Some(v_idx);
                        state.prep.selected_segment_idx = Some(0);
                        if let Some(v) = state.prep.videos.get(v_idx) {
                            state.video_duration_sec = v.duration_sec;
                            state.settings.input_video =
                                Some(v.path.to_string_lossy().into_owned());
                            state.mark_preview_dirty();
                        }
                    }
                    if let Some((v_idx, s_idx, start_t)) = select_seg {
                        state.prep.selected_video_idx = Some(v_idx);
                        state.prep.selected_segment_idx = Some(s_idx);
                        state.prep.playhead_sec = start_t;
                        state.preview_timestamp_sec = start_t;
                        if let Some(v) = state.prep.videos.get(v_idx) {
                            state.video_duration_sec = v.duration_sec;
                            state.settings.input_video =
                                Some(v.path.to_string_lossy().into_owned());
                        }
                        state.mark_preview_dirty();
                    }
                    if let Some(r_idx) = remove_video {
                        state.prep.videos.remove(r_idx);
                        if state.prep.videos.is_empty() {
                            state.prep.selected_video_idx = None;
                            state.prep.selected_segment_idx = None;
                        } else {
                            state.prep.selected_video_idx = Some(0);
                            state.prep.selected_segment_idx = Some(0);
                        }
                    }

                    if secondary_button(ui, "Delete Selected Segment").clicked() {
                        if let Err(e) = state.prep.delete_selected_segment() {
                            state.set_notice(true, e);
                        }
                    }
                }
            });

            ui.add_space(6.0);

            studio_card(ui, "Background Music", |ui| {
                let music_label = state
                    .prep
                    .music_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("No music selected");
                ui.label(music_label);
                ui.horizontal(|ui| {
                    if secondary_button(ui, "Select Music").clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .set_title("Select Background Music")
                            .add_filter("Audio Files", &["mp3", "wav", "aac"])
                            .pick_file()
                        {
                            state.prep.music_path = Some(f);
                        }
                    }
                    ui.add(
                        egui::Slider::new(&mut state.prep.music_volume, 0.0..=1.0)
                            .text("Volume"),
                    );
                });
            });

            ui.add_space(8.0);

            let busy = state.active_blocking_worker.is_some();
            ui.add_enabled_ui(!busy, |ui| {
                if primary_amber_button(
                    ui,
                    "Compile & Proceed to Captions",
                    Vec2::new(ui.available_width(), 44.0),
                )
                .clicked()
                {
                    let mut clips = Vec::new();
                    for item in &state.prep.videos {
                        for &(s, e) in &item.segments {
                            clips.push((item.path.clone(), s, e));
                        }
                    }
                    if clips.is_empty() {
                        state.set_notice(true, "Please add at least one video to compile.");
                    } else {
                        state.active_blocking_worker = Some(WorkerProgressState {
                            kind: WorkerKind::PrepCompile,
                            fraction: 0.05,
                            message: "Compiling master video...".to_string(),
                            cancel_requested: false,
                        });
                        workers.spawn_prep_compile(
                            clips,
                            state.prep.music_path.clone(),
                            state.prep.music_volume,
                            state.app_config.clone(),
                        );
                    }
                }
            });
        });

        // Right column: Preview + Split + Auto-Cut Silences
        cols[1].vertical(|ui| {
            let max_dur = state
                .prep
                .active_video()
                .map(|v| v.duration_sec)
                .unwrap_or(10.0)
                .max(1.0);
            let avail_h = (ui.available_height() - 140.0).max(200.0);

            egui::Frame::new()
                .fill(OBSIDIAN_BG)
                .stroke(Stroke::new(1.0, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), avail_h));
                    ui.set_max_size(Vec2::new(ui.available_width(), avail_h));
                    ui.centered_and_justified(|ui| {
                        if let Some(tex) = preview_texture {
                            let ts = tex.size_vec2();
                            let bs = ui.available_size() - Vec2::splat(8.0);
                            let sc = (bs.x / ts.x.max(1.0))
                                .min(bs.y / ts.y.max(1.0))
                                .max(0.05);
                            ui.image((tex.id(), ts * sc));
                        } else {
                            ui.label(
                                RichText::new("Select or add a video to preview").color(TEXT_MUTED),
                            );
                        }
                    });
                });

            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Playhead:");
                let slider_w = (ui.available_width() - 150.0).max(100.0);
                ui.spacing_mut().slider_width = slider_w;
                if ui
                    .add(
                        egui::Slider::new(&mut state.prep.playhead_sec, 0.0..=max_dur)
                            .show_value(false),
                    )
                    .changed()
                {
                    state.preview_timestamp_sec = state.prep.playhead_sec;
                    state.mark_preview_dirty();
                }
                ui.monospace(format_timestamp(state.prep.playhead_sec));
            });

            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 36.0),
                    egui::Button::new("Split at Playhead"),
                )
                .clicked()
            {
                if let Err(e) = state.prep.split_active_at_playhead() {
                    state.set_notice(true, e);
                }
            }

            if ui
                .add_sized(
                    Vec2::new(ui.available_width(), 36.0),
                    egui::Button::new("Auto-Cut Silences"),
                )
                .clicked()
            {
                if state.prep.active_video().is_none() {
                    state.set_notice(true, "Select a video to preview first!");
                } else {
                    state.prep.silence_dialog_open = true;
                }
            }
        });
    });

    // Silence Auto-Cut modal
    if state.prep.silence_dialog_open {
        let mut open = true;
        egui::Window::new("Auto-Cut Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(
                    "Automatically remove dead air and silences from your video.\nThe cuts will be added to your segments list non-destructively.",
                );
                ui.separator();
                ui.radio_value(
                    &mut state.prep.silence_mode_podcast,
                    false,
                    "Vlog Mode (Volume-Based, Safe for Unboxings)",
                );
                ui.radio_value(
                    &mut state.prep.silence_mode_podcast,
                    true,
                    "Podcast Mode (AI Word-Based, Aggressive)",
                );

                ui.add_enabled_ui(!state.prep.silence_mode_podcast, |ui| {
                    ui.add(
                        egui::Slider::new(&mut state.prep.silence_aggression_db, -50..=-10)
                            .suffix(" dB")
                            .text("Aggression"),
                    );
                });

                ui.separator();
                ui.horizontal(|ui| {
                    if secondary_button(ui, "Cancel").clicked() {
                        state.prep.silence_dialog_open = false;
                    }
                    if primary_amber_button(ui, "Cut Silences", Vec2::new(120.0, 28.0)).clicked() {
                        if let Some(active) = state.prep.active_video() {
                            let path = active.path.clone();
                            state.prep.silence_dialog_open = false;
                            state.active_blocking_worker = Some(WorkerProgressState {
                                kind: WorkerKind::SilenceCheck,
                                fraction: 0.15,
                                message: "Analyzing video silences...".to_string(),
                                cancel_requested: false,
                            });
                            workers.spawn_silence_check(
                                path,
                                state.prep.silence_mode_podcast,
                                state.prep.silence_aggression_db,
                                true,
                                state.app_config.clone(),
                            );
                        }
                    }
                });
            });
        if !open {
            state.prep.silence_dialog_open = false;
        }
    }
}
