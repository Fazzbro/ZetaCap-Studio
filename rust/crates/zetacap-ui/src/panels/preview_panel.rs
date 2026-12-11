//! Live Style Preview canvas panel:
//! - Displays rendered preview texture from `zetacap-vfx` + video frame 0 via `zetacap-media`
//! - Toggle Raw Video vs Styled Preview
//! - Timeline timestamp scrubber (`0.0s .. duration`) and Refresh trigger

use crate::state::StudioState;
use crate::theme::{secondary_button, BORDER_SUBTLE, OBSIDIAN_BG, TEXT_MUTED};
use crate::workers::WorkerManager;
use egui::{CornerRadius, RichText, Stroke, TextureHandle, Ui, Vec2};
use zetacap_core::format_timestamp;

pub fn render_preview_panel(
    ui: &mut Ui,
    state: &mut StudioState,
    workers: &mut WorkerManager,
    preview_texture: Option<&TextureHandle>,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Live Style Preview").strong().size(13.5));
        if !state.preview_caption_summary.is_empty() {
            ui.label(
                RichText::new(format!("— \"{}\"", state.preview_caption_summary))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((w, h)) = state.last_preview_size {
                ui.label(RichText::new(format!("{w}x{h}")).size(11.0).color(TEXT_MUTED));
            }
            if state.preview_in_flight {
                ui.spinner();
            }
        });
    });

    // Canvas viewport
    let avail = ui.available_size();
    let canvas_h = (avail.y - 38.0).max(160.0);

    egui::Frame::new()
        .fill(OBSIDIAN_BG)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(ui.available_width(), canvas_h));
            ui.set_max_size(Vec2::new(ui.available_width(), canvas_h));
            ui.centered_and_justified(|ui| {
                if let Some(tex) = preview_texture {
                    let tex_size = tex.size_vec2();
                    let box_size = ui.available_size() - Vec2::splat(8.0);
                    let scale = (box_size.x / tex_size.x.max(1.0))
                        .min(box_size.y / tex_size.y.max(1.0))
                        .max(0.05);
                    let fit = tex_size * scale;
                    ui.image((tex.id(), fit));
                } else {
                    ui.label(
                        RichText::new("Rendering live style preview...")
                            .size(14.0)
                            .color(TEXT_MUTED),
                    );
                }
            });
        });

    ui.add_space(4.0);

    // Controls bar
    ui.horizontal(|ui| {
        let toggle_lbl = if state.show_raw_video {
            "Show Styled Preview"
        } else {
            "Show Raw Video"
        };
        if secondary_button(ui, toggle_lbl).clicked() {
            state.show_raw_video = !state.show_raw_video;
            state.mark_preview_dirty();
        }

        if secondary_button(ui, "Refresh").clicked() {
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

        let max_t = state.video_duration_sec.max(1.0);
        let slider_w = (ui.available_width() - 90.0).max(100.0);
        ui.spacing_mut().slider_width = slider_w;
        if ui
            .add(
                egui::Slider::new(&mut state.preview_timestamp_sec, 0.0..=max_t)
                    .show_value(false),
            )
            .changed()
        {
            state.mark_preview_dirty();
        }

        ui.monospace(format_timestamp(state.preview_timestamp_sec));
    });
}
