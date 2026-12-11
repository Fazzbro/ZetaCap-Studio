//! Interactive Word Editor table:
//! - Editable word cells, Whisper timestamps (`Start`, `End`), per-word overrides (`Color`, `Font`, `X`, `Y`, `Roto`)
//! - Search & filter (`Search-Only Mode`), Search & Replace (`Replace All` preserving Whisper timestamps)
//! - Add / Remove words preserving remaining Whisper timestamps
//! - Undo (`Ctrl+Z`) / Redo (`Ctrl+Shift+Z`) + Word Override Mode selection

use crate::state::StudioState;
use crate::theme::{secondary_button, AMBER_PRIMARY, TEXT_MUTED};
use egui::{Key, Modifiers, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use zetacap_core::RotoscopeWordMode;

pub fn render_word_editor(ui: &mut Ui, state: &mut StudioState) {
    // Keyboard shortcuts (Ctrl+Z / Ctrl+Shift+Z)
    let undo_pressed = ui.input_mut(|i| {
        i.consume_key(
            Modifiers {
                ctrl: true,
                shift: false,
                ..Default::default()
            },
            Key::Z,
        )
    });
    if undo_pressed {
        state.undo_word_edit();
    }
    let redo_pressed = ui.input_mut(|i| {
        i.consume_key(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::Z,
        )
    });
    if redo_pressed {
        state.redo_word_edit();
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Word Editor").strong().size(13.5));
        ui.label(
            RichText::new(format!("({} words)", state.words.len()))
                .size(11.0)
                .color(TEXT_MUTED),
        );
        ui.separator();
        ui.label("Search:");
        ui.add(
            egui::TextEdit::singleline(&mut state.word_search_query)
                .hint_text("Search & filter words...")
                .desired_width(140.0),
        );
        ui.checkbox(&mut state.search_only_mode, "Search-Only Mode");

        ui.label("Replace:");
        ui.add(
            egui::TextEdit::singleline(&mut state.word_replace_query)
                .hint_text("Replacement...")
                .desired_width(120.0),
        );
        if secondary_button(ui, "Replace All").clicked() {
            let q = state.word_search_query.clone();
            let r = state.word_replace_query.clone();
            let count = state.replace_words_search(&q, &r);
            if count > 0 {
                state.set_notice(false, format!("Replaced {count} match(es) for '{q}'."));
            } else {
                state.set_notice(true, format!("No matches found for '{q}'."));
            }
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.new_word_draft)
                .hint_text("New word...")
                .desired_width(110.0),
        );
        if secondary_button(ui, "+ Add Word").clicked() {
            let after = state.selected_rows.iter().next_back().copied();
            let draft = std::mem::take(&mut state.new_word_draft);
            if draft.trim().is_empty() {
                state.add_word(after, "word");
            } else {
                state.add_word(after, draft);
            }
        }

        let has_sel = !state.selected_rows.is_empty();
        ui.add_enabled_ui(has_sel, |ui| {
            if secondary_button(ui, "Remove Selected").clicked() {
                state.remove_selected_words();
            }
            if secondary_button(ui, "Deselect Word(s)").clicked() {
                state.clear_word_selection();
            }
            if secondary_button(ui, "Reset Override").clicked() {
                state.reset_selected_overrides();
            }
        });

        ui.separator();
        ui.add_enabled_ui(state.history.can_undo(), |ui| {
            if secondary_button(ui, "Undo").clicked() {
                state.undo_word_edit();
            }
        });
        ui.add_enabled_ui(state.history.can_redo(), |ui| {
            if secondary_button(ui, "Redo").clicked() {
                state.redo_word_edit();
            }
        });
    });

    ui.separator();

    let visible_indices = state.filtered_row_indices();
    if visible_indices.is_empty() {
        ui.centered_and_justified(|ui| {
            if state.words.is_empty() {
                ui.label(
                    RichText::new(
                        "No transcript loaded yet. Click 'Transcribe Video' or '+ Add Word' above.",
                    )
                    .color(TEXT_MUTED),
                );
            } else {
                ui.label(
                    RichText::new("No words match the current search filter.")
                        .color(TEXT_MUTED),
                );
            }
        });
        return;
    }

    let mut pending_select: Option<(usize, bool)> = None;
    let mut pending_text: Option<(usize, String)> = None;
    let mut pending_time: Option<(usize, f64, f64)> = None;
    let mut pending_override: Option<(
        usize,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        Option<RotoscopeWordMode>,
    )> = None;

    let ctrl_held = ui.input(|i| i.modifiers.ctrl);

    TableBuilder::new(ui)
        .id_salt("word_editor_table")
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(34.0)) // Sel
        .column(Column::exact(36.0)) // ID
        .column(Column::initial(110.0).at_least(70.0)) // Word
        .column(Column::exact(62.0)) // Start
        .column(Column::exact(62.0)) // End
        .column(Column::initial(90.0).at_least(65.0)) // Color
        .column(Column::initial(95.0).at_least(65.0)) // Font
        .column(Column::exact(52.0)) // X
        .column(Column::exact(52.0)) // Y
        .column(Column::remainder().at_least(90.0)) // Roto
        .header(22.0, |mut header| {
            for title in [
                "Sel", "ID", "Word", "Start", "End", "Color", "Font", "X", "Y", "Roto",
            ] {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(24.0, visible_indices.len(), |mut row_ui| {
                let vis_idx = row_ui.index();
                let real_idx = visible_indices[vis_idx];
                let row = &state.words[real_idx];
                let is_selected = state.selected_rows.contains(&real_idx);

                // Col 0: Select button / indicator
                row_ui.col(|ui| {
                    let lbl = if is_selected { "●" } else { "○" };
                    let btn = egui::Button::new(
                        RichText::new(lbl).color(if is_selected { AMBER_PRIMARY } else { TEXT_MUTED }),
                    )
                    .frame(false);
                    if ui.add(btn).clicked() {
                        pending_select = Some((real_idx, ctrl_held));
                    }
                });

                // Col 1: ID
                row_ui.col(|ui| {
                    if ui
                        .selectable_label(is_selected, format!("{}", row.id))
                        .clicked()
                    {
                        pending_select = Some((real_idx, ctrl_held));
                    }
                });

                // Col 2: Word
                row_ui.col(|ui| {
                    let mut text = row.word.clone();
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .id_salt(("word_cell", real_idx))
                            .desired_width(ui.available_width()),
                    );
                    if resp.changed() {
                        pending_text = Some((real_idx, text));
                    }
                });

                // Col 3: Start
                row_ui.col(|ui| {
                    let mut s = row.start;
                    let resp = ui.add(
                        egui::DragValue::new(&mut s)
                            .speed(0.02)
                            .range(0.0..=99999.0)
                            .fixed_decimals(2),
                    );
                    if resp.changed() {
                        pending_time = Some((real_idx, s, row.end));
                    }
                });

                // Col 4: End
                row_ui.col(|ui| {
                    let mut e = row.end;
                    let resp = ui.add(
                        egui::DragValue::new(&mut e)
                            .speed(0.02)
                            .range(0.0..=99999.0)
                            .fixed_decimals(2),
                    );
                    if resp.changed() {
                        pending_time = Some((real_idx, row.start, e));
                    }
                });

                // Col 5: Color override
                row_ui.col(|ui| {
                    let mut c = row.color.clone();
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut c)
                            .id_salt(("color_cell", real_idx))
                            .desired_width(ui.available_width()),
                    );
                    if resp.changed() {
                        pending_override = Some((real_idx, Some(c), None, None, None, None));
                    }
                });

                // Col 6: Font override
                row_ui.col(|ui| {
                    let mut f = row.font.clone();
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut f)
                            .id_salt(("font_cell", real_idx))
                            .desired_width(ui.available_width()),
                    );
                    if resp.changed() {
                        pending_override = Some((real_idx, None, Some(f), None, None, None));
                    }
                });

                // Col 7: X Nudge
                row_ui.col(|ui| {
                    let mut x = row.x_nudge;
                    let resp = ui.add(
                        egui::DragValue::new(&mut x)
                            .speed(1.0)
                            .range(-1000.0..=1000.0)
                            .fixed_decimals(1),
                    );
                    if resp.changed() {
                        pending_override = Some((real_idx, None, None, Some(x), None, None));
                    }
                });

                // Col 8: Y Nudge
                row_ui.col(|ui| {
                    let mut y = row.y_nudge;
                    let resp = ui.add(
                        egui::DragValue::new(&mut y)
                            .speed(1.0)
                            .range(-1000.0..=1000.0)
                            .fixed_decimals(1),
                    );
                    if resp.changed() {
                        pending_override = Some((real_idx, None, None, None, Some(y), None));
                    }
                });

                // Col 9: Rotoscope mode
                row_ui.col(|ui| {
                    let mut roto = row.rotoscope;
                    let prev = roto;
                    egui::ComboBox::from_id_salt(("roto_cell", real_idx))
                        .selected_text(short_roto_label(roto))
                        .width(85.0)
                        .show_ui(ui, |ui| {
                            for m in [
                                RotoscopeWordMode::Normal,
                                RotoscopeWordMode::BehindSpeaker,
                                RotoscopeWordMode::InFrontOfSpeaker,
                                RotoscopeWordMode::OutlineOverSubject,
                                RotoscopeWordMode::Deleted,
                            ] {
                                ui.selectable_value(&mut roto, m, m.as_str());
                            }
                        });
                    if roto != prev {
                        pending_override = Some((real_idx, None, None, None, None, Some(roto)));
                    }
                });
            });
        });

    if let Some((idx, multi)) = pending_select {
        state.select_word_row(idx, multi);
    }
    if let Some((idx, text)) = pending_text {
        state.edit_word_text(idx, text);
    }
    if let Some((idx, s, e)) = pending_time {
        state.edit_word_timestamps(idx, s, e);
    }
    if let Some((idx, c, f, x, y, r)) = pending_override {
        state.edit_word_cell_override(idx, c, f, x, y, r);
    }
}

fn short_roto_label(mode: RotoscopeWordMode) -> &'static str {
    match mode {
        RotoscopeWordMode::Normal => "Normal",
        RotoscopeWordMode::BehindSpeaker => "Behind",
        RotoscopeWordMode::InFrontOfSpeaker => "In Front",
        RotoscopeWordMode::OutlineOverSubject => "Outline",
        RotoscopeWordMode::Deleted => "Deleted",
    }
}
