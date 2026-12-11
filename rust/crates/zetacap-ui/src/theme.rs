//! Obsidian dark studio theme matching `project/ui/main_window.py` (`#0A0A0A`/`#111111` + `#d97706`/`#f59e0b`).

use egui::{
    epaint::{CornerRadius, Shadow},
    Color32, Context, Frame, Margin, RichText, Stroke, Ui, Vec2, Visuals,
};

pub const OBSIDIAN_BG: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0A);
pub const PANEL_BG: Color32 = Color32::from_rgb(0x0F, 0x0F, 0x0F);
pub const CARD_BG: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
pub const ELEVATED_BG: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x1E);
pub const HOVER_BG: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2A);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);

pub const AMBER_PRIMARY: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06);
pub const AMBER_HOVER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xE6);
pub const TEXT_BRIGHT: Color32 = Color32::WHITE;
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);

pub const INDIGO_BADGE: Color32 = Color32::from_rgb(0x63, 0x66, 0xF1);
pub const TEAL_BADGE_BG: Color32 = Color32::from_rgb(0x0F, 0x76, 0x6E);
pub const TEAL_BADGE_FG: Color32 = Color32::from_rgb(0x5E, 0xEA, 0xD4);
pub const EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub const DANGER_BG: Color32 = Color32::from_rgb(0xAA, 0x00, 0x00);
pub const DANGER_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
pub const BANNER_BLUE_BG: Color32 = Color32::from_rgb(0x1E, 0x3A, 0x8A);
pub const BANNER_BLUE_BORDER: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);

/// Applies the obsidian dark studio theme globally to the `egui::Context`.
pub fn apply_obsidian_theme(ctx: &Context) {
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;

    visuals.extreme_bg_color = OBSIDIAN_BG;
    visuals.panel_fill = PANEL_BG;
    visuals.window_fill = CARD_BG;
    visuals.faint_bg_color = Color32::from_rgb(0x15, 0x15, 0x15);
    visuals.code_bg_color = ELEVATED_BG;

    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(128),
    };

    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.weak_text_alpha = 0.65;
    visuals.weak_text_color = Some(TEXT_MUTED);
    visuals.hyperlink_color = AMBER_HOVER;
    visuals.warn_fg_color = AMBER_HOVER;
    visuals.error_fg_color = DANGER_RED;

    visuals.selection.bg_fill = AMBER_PRIMARY;
    visuals.selection.stroke = Stroke::new(1.0, AMBER_HOVER);

    visuals.slider_trailing_fill = true;
    visuals.striped = true;

    // Noninteractive
    visuals.widgets.noninteractive.bg_fill = CARD_BG;
    visuals.widgets.noninteractive.weak_bg_fill = CARD_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    // Inactive
    visuals.widgets.inactive.bg_fill = ELEVATED_BG;
    visuals.widgets.inactive.weak_bg_fill = ELEVATED_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    // Hovered
    visuals.widgets.hovered.bg_fill = HOVER_BG;
    visuals.widgets.hovered.weak_bg_fill = HOVER_BG;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, AMBER_PRIMARY);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, TEXT_BRIGHT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    // Active
    visuals.widgets.active.bg_fill = AMBER_PRIMARY;
    visuals.widgets.active.weak_bg_fill = AMBER_PRIMARY;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, AMBER_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, TEXT_BRIGHT);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    // Open (dropdowns)
    visuals.widgets.open.bg_fill = CARD_BG;
    visuals.widgets.open.weak_bg_fill = ELEVATED_BG;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, AMBER_PRIMARY);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT_BRIGHT);
    visuals.widgets.open.corner_radius = CornerRadius::same(4);

    ctx.set_visuals(visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.slider_rail_height = 6.0;
        style.spacing.combo_width = 180.0;
    });
}

/// Renders an obsidian studio group card matching `QGroupBox`.
pub fn studio_card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD_BG)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title).strong().color(TEXT_BRIGHT).size(13.0));
                ui.add_space(4.0);
            }
            add_contents(ui);
        });
}

/// Primary amber CTA button (`#d97706` / hover `#f59e0b`).
pub fn primary_amber_button(ui: &mut Ui, label: &str, min_size: Vec2) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().color(TEXT_BRIGHT))
        .fill(AMBER_PRIMARY)
        .stroke(Stroke::new(1.0, AMBER_HOVER))
        .corner_radius(CornerRadius::same(5))
        .min_size(min_size);
    ui.add(btn)
}

/// Secondary obsidian button (`#1E1E1E` with subtle border).
pub fn secondary_button(ui: &mut Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).color(TEXT_PRIMARY))
        .fill(ELEVATED_BG)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(4));
    ui.add(btn)
}

/// Tab selector button with active amber underline/fill.
pub fn tab_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let (fill, text_color, stroke) = if selected {
        (
            PANEL_BG,
            AMBER_HOVER,
            Stroke::new(1.5, AMBER_PRIMARY),
        )
    } else {
        (
            CARD_BG,
            TEXT_MUTED,
            Stroke::new(1.0, BORDER_SUBTLE),
        )
    };
    let btn = egui::Button::new(RichText::new(label).strong().color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(4));
    ui.add(btn)
}

/// Parses a `#RRGGBB` string into `[u8; 3]`.
pub fn parse_hex_rgb(hex: &str) -> [u8; 3] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() >= 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return [r, g, b];
        }
    }
    [255, 255, 255]
}

/// Formats `[u8; 3]` as uppercase `#RRGGBB`.
pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Interactive color swatch + hex input row (`ColorButton` parity). Returns `true` if modified.
pub fn hex_color_picker(ui: &mut Ui, id_salt: &str, label: &str, hex_val: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        let mut rgb = parse_hex_rgb(hex_val);
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            *hex_val = format_hex_rgb(rgb);
            changed = true;
        }
        let resp = ui.add(
            egui::TextEdit::singleline(hex_val)
                .id_salt(id_salt)
                .desired_width(74.0),
        );
        if resp.changed() {
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_roundtrip_and_obsidian_palette_tokens() {
        assert_eq!(parse_hex_rgb("#d97706"), [0xD9, 0x77, 0x06]);
        assert_eq!(parse_hex_rgb("F59E0B"), [0xF5, 0x9E, 0x0B]);
        assert_eq!(format_hex_rgb([217, 119, 6]), "#D97706");
        assert_eq!(OBSIDIAN_BG, Color32::from_rgb(0x0A, 0x0A, 0x0A));
        assert_eq!(CARD_BG, Color32::from_rgb(0x11, 0x11, 0x11));
        assert_eq!(AMBER_PRIMARY, Color32::from_rgb(0xD9, 0x77, 0x06));
        assert_eq!(AMBER_HOVER, Color32::from_rgb(0xF5, 0x9E, 0x0B));
    }
}
