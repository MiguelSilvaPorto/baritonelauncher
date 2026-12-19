//! Visual identity tokens from `docs/SPEC.md` ("Identidade visual") and small
//! egui styling helpers. Colors have meaning: amber = action/planned, teal =
//! current state/progress, green = done, red = danger.

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Response, RichText,
    Stroke, TextStyle, Ui,
};

pub const BG_BASE: Color32 = Color32::from_rgb(0x0a, 0x0c, 0x0f);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x10, 0x13, 0x17);
pub const BG_PANEL2: Color32 = Color32::from_rgb(0x14, 0x18, 0x1d);
pub const BORDER: Color32 = Color32::from_rgb(0x1f, 0x24, 0x2b);
pub const BORDER2: Color32 = Color32::from_rgb(0x26, 0x2c, 0x34);
pub const TEXT: Color32 = Color32::from_rgb(0xe7, 0xea, 0xee);
pub const TEXT2: Color32 = Color32::from_rgb(0x9a, 0xa2, 0xad);
pub const TEXT3: Color32 = Color32::from_rgb(0x7c, 0x85, 0x92);
pub const AMBER: Color32 = Color32::from_rgb(0xf2, 0xb1, 0x55);
pub const TEAL: Color32 = Color32::from_rgb(0x5e, 0xea, 0xd4);
pub const SUCCESS: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
pub const DANGER: Color32 = Color32::from_rgb(0xf2, 0x55, 0x5f);

/// `rgba(242, 177, 85, 0.16)`
pub const AMBER_DIM: Color32 = Color32::from_rgba_premultiplied(39, 28, 14, 41);
/// `rgba(94, 234, 212, 0.16)`
pub const TEAL_DIM: Color32 = Color32::from_rgba_premultiplied(15, 38, 34, 41);

pub const RAIL_W: f32 = 56.0;
pub const TITLEBAR_H: f32 = 34.0;
pub const SIDE_W: f32 = 340.0;

pub fn install(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_BASE;
    visuals.faint_bg_color = BG_PANEL2;
    visuals.code_bg_color = BG_BASE;
    visuals.error_fg_color = DANGER;
    visuals.warn_fg_color = AMBER;
    visuals.hyperlink_color = TEAL;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = CornerRadius::same(0);
    visuals.selection = egui::style::Selection {
        bg_fill: Color32::from_rgba_unmultiplied(0x5e, 0xea, 0xd4, 60),
        stroke: Stroke::new(1.0_f32, TEAL),
    };

    let panel_widget = egui::style::WidgetVisuals {
        bg_fill: BG_PANEL,
        weak_bg_fill: BG_PANEL,
        bg_stroke: Stroke::new(1.0_f32, BORDER),
        fg_stroke: Stroke::new(1.0_f32, TEXT2),
        corner_radius: CornerRadius::same(6),
        expansion: 0.0,
    };
    let button_widget = egui::style::WidgetVisuals {
        bg_fill: BG_PANEL2,
        weak_bg_fill: BG_PANEL2,
        bg_stroke: Stroke::new(1.0_f32, BORDER2),
        fg_stroke: Stroke::new(1.0_f32, TEXT),
        corner_radius: CornerRadius::same(6),
        expansion: 0.0,
    };
    let hovered_widget = egui::style::WidgetVisuals {
        bg_fill: Color32::from_rgb(0x1a, 0x20, 0x27),
        weak_bg_fill: Color32::from_rgb(0x1a, 0x20, 0x27),
        bg_stroke: Stroke::new(1.0_f32, TEAL),
        fg_stroke: Stroke::new(1.0_f32, TEXT),
        corner_radius: CornerRadius::same(6),
        expansion: 0.0,
    };
    let active_widget = egui::style::WidgetVisuals {
        bg_fill: TEAL_DIM,
        weak_bg_fill: TEAL_DIM,
        bg_stroke: Stroke::new(1.0_f32, TEAL),
        fg_stroke: Stroke::new(1.0_f32, TEAL),
        corner_radius: CornerRadius::same(6),
        expansion: 0.0,
    };
    let open_widget = egui::style::WidgetVisuals {
        bg_fill: BG_PANEL2,
        weak_bg_fill: BG_PANEL2,
        bg_stroke: Stroke::new(1.0_f32, AMBER),
        fg_stroke: Stroke::new(1.0_f32, TEXT),
        corner_radius: CornerRadius::same(6),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = panel_widget;
    visuals.widgets.inactive = button_widget;
    visuals.widgets.hovered = hovered_widget;
    visuals.widgets.active = active_widget;
    visuals.widgets.open = open_widget;
    style.visuals = visuals;

    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.scroll.bar_width = 6.0;
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(18.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL2)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(8))
}

pub fn mono(text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .font(FontId::new(12.0, FontFamily::Monospace))
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(TEXT3).size(12.0)
}

pub fn secondary(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(TEXT2).size(12.0)
}

pub fn heading(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(TEXT).size(18.0).strong()
}

pub fn button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        Button::new(RichText::new(label).color(TEXT).size(13.0))
            .fill(BG_PANEL2)
            .stroke(Stroke::new(1.0_f32, BORDER2))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn ghost_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        Button::new(RichText::new(label).color(TEXT2).size(13.0))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, BORDER2))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn flat_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        Button::new(RichText::new(label).color(TEXT2).size(12.0))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn tool_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    if active {
        ui.add(
            Button::new(RichText::new(label).color(TEAL).size(13.0).strong())
                .fill(TEAL_DIM)
                .stroke(Stroke::new(1.0_f32, TEAL))
                .corner_radius(CornerRadius::same(6)),
        )
    } else {
        ui.add(
            Button::new(RichText::new(label).color(TEXT2).size(13.0))
                .fill(BG_PANEL2)
                .stroke(Stroke::new(1.0_f32, BORDER2))
                .corner_radius(CornerRadius::same(6)),
        )
    }
}

pub fn text_input(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(hint).color(TEXT3).size(12.0))
            .font(FontId::new(12.0, FontFamily::Monospace))
            .text_color(TEXT)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5)),
    )
}

/// Horizontal thin rule using the border token.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER);
}

pub fn right_aligned(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(egui::Layout::right_to_left(Align::Center), add);
}
