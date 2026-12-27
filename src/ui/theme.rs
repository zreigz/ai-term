use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, Style, TextStyle};

pub const BG_TERMINAL: Color32 = Color32::from_rgb(0x13, 0x17, 0x20);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x1A, 0x1F, 0x2C);
pub const BG_CARD: Color32 = Color32::from_rgb(0x20, 0x26, 0x36);
pub const BG_BUTTON: Color32 = Color32::from_rgb(0x25, 0x2C, 0x3D);
pub const BG_BUTTON_HOVER: Color32 = Color32::from_rgb(0x2E, 0x37, 0x4D);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x2C, 0x34, 0x48);
pub const CWD: Color32 = Color32::from_rgb(0x89, 0xB9, 0xD4);
pub const BRANCH: Color32 = Color32::from_rgb(0xCE, 0x9C, 0xAD);
pub const FOREGROUND: Color32 = Color32::from_rgb(0xDC, 0xBC, 0x82);
pub const ACCENT_AI: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
pub const SUGGESTION_FILL: Color32 = Color32::from_rgb(0x1B, 0x1A, 0x2E);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE2, 0xE8, 0xF0);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x7B, 0x87, 0x9E);
pub const STATUS_OK: Color32 = Color32::from_rgb(0x3F, 0xB9, 0x50);
pub const STATUS_WARN: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const STATUS_CLI: Color32 = Color32::from_rgb(0xA8, 0x55, 0xF7);
pub const STATUS_ERR: Color32 = Color32::from_rgb(0xF8, 0x51, 0x49);

pub const CARD_RADIUS: CornerRadius = CornerRadius::same(8);
pub const BADGE_RADIUS: CornerRadius = CornerRadius::same(4);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut style = Style::default();
    style.spacing.item_spacing = egui::vec2(8., 8.);
    style.spacing.button_padding = egui::vec2(10., 6.);
    style.text_styles.extend([
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(14.)),
        (TextStyle::Button, FontId::proportional(14.)),
        (TextStyle::Heading, FontId::proportional(17.)),
        (TextStyle::Monospace, FontId::monospace(14.)),
    ]);

    let v = &mut style.visuals;
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.window_stroke = Stroke::new(1., BORDER_SUBTLE);
    v.window_corner_radius = CARD_RADIUS;
    v.window_highlight_topmost = false;
    v.extreme_bg_color = BG_TERMINAL;
    v.faint_bg_color = BG_CARD;
    v.text_edit_bg_color = Some(BG_TERMINAL);
    v.override_text_color = Some(TEXT_PRIMARY);
    v.weak_text_color = Some(TEXT_MUTED);
    v.code.bg_color = BG_TERMINAL;
    v.code.text_color = Some(TEXT_PRIMARY);
    v.warn_fg_color = STATUS_WARN;
    v.error_fg_color = STATUS_ERR;
    v.hyperlink_color = ACCENT_AI;
    v.selection.bg_fill = ACCENT_AI.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1., ACCENT_AI);
    v.text_cursor.stroke = Stroke::new(1.5, ACCENT_AI);
    v.ime_composition.active_underline_stroke = v.text_cursor.stroke;
    v.ime_composition.inactive_underline_stroke = Stroke::new(1., TEXT_MUTED);

    let widgets = &mut v.widgets;
    for (state, fill, border) in [
        (&mut widgets.noninteractive, BG_PANEL, BORDER_SUBTLE),
        (&mut widgets.inactive, BG_BUTTON, BORDER_SUBTLE),
        (&mut widgets.hovered, BG_BUTTON_HOVER, BORDER_SUBTLE),
        (&mut widgets.active, BG_BUTTON_HOVER, ACCENT_AI),
        (&mut widgets.open, BG_CARD, ACCENT_AI),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1., border);
        state.fg_stroke.color = TEXT_PRIMARY;
        state.corner_radius = CornerRadius::same(6);
    }
    ctx.set_global_style(style);
}

pub fn bold_heading(ui: &mut egui::Ui, text: egui::RichText) {
    let galley = egui::WidgetText::from(text.strong()).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        ui.available_width(),
        TextStyle::Heading,
    );
    let label = ui.label(galley.clone());
    if ui.is_rect_visible(label.rect) {
        // The bundled proportional face has one weight. Thicken its strokes in points.
        let rect = ui
            .layout()
            .align_size_within_rect(galley.size(), label.rect);
        ui.painter()
            .galley(rect.min + egui::vec2(0.65, 0.), galley, TEXT_PRIMARY);
    }
}
