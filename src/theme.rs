//! Photoloft's look: "graphite & coral". A dark, quiet frame so the photos carry the colour.
//!
//! Design rules used everywhere: an 8 px spacing grid (4 px when tight), 8 px corners on cards
//! and buttons (6 in menus, 999 for pills), 32 px hit targets, one coral primary action per
//! screen, and text that passes WCAG AA (MUTED is ≥ 4.8:1 even on a hovered row).
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals,
};

pub const BG: Color32 = Color32::from_rgb(0x15, 0x16, 0x19);
pub const PANEL: Color32 = Color32::from_rgb(0x1c, 0x1d, 0x21);
pub const CARD: Color32 = Color32::from_rgb(0x25, 0x26, 0x2b);
pub const HOVER: Color32 = Color32::from_rgb(0x2f, 0x30, 0x36);
/// A control held down.
pub const PRESS: Color32 = Color32::from_rgb(0x38, 0x39, 0x40);
/// Hairlines between areas.
pub const LINE: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x30);
pub const TEXT: Color32 = Color32::from_rgb(0xe9, 0xe6, 0xe2);
/// Secondary text: 6.7:1 on BG, 5.6:1 on CARD, 4.9:1 on HOVER (WCAG AA for small text).
pub const MUTED: Color32 = Color32::from_rgb(0xa0, 0x9d, 0x98);
pub const ACCENT: Color32 = Color32::from_rgb(0xf2, 0x90, 0x7a);
/// Primary buttons and selection: white text on it is 5.0:1.
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0xb9, 0x4e, 0x39);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xc8, 0x58, 0x42);
/// A chosen option or selected text: CARD tinted with coral (ACCENT on it is 5.0:1).
pub const SELECTED: Color32 = Color32::from_rgb(0x4a, 0x33, 0x30);
pub const ACCENT_PRESS: Color32 = Color32::from_rgb(0xa2, 0x43, 0x30);

/// Colour labels (red, yellow, green, blue, purple): each at least 3:1 against the grid's tiles.
pub const LABEL_COLORS: [Color32; 5] = [
    Color32::from_rgb(0xe0, 0x5f, 0x62),
    Color32::from_rgb(0xdd, 0xbb, 0x4e),
    Color32::from_rgb(0x66, 0xb8, 0x78),
    Color32::from_rgb(0x5a, 0x98, 0xde),
    Color32::from_rgb(0xa5, 0x85, 0xd8),
];

/// Corner radius for buttons, cards and fields.
pub const RADIUS: u8 = 8;
/// Corner radius inside menus and for small badges.
pub const RADIUS_SM: u8 = 6;
/// Fully round ends (pills, overlay strips).
pub const PILL: u8 = 255;
/// Spacing grid.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 16.0;
pub const S4: f32 = 24.0;
/// Height of the top bars (32 px controls + 8 px above and below).
pub const BAR_MARGIN: Margin = Margin { left: 12, right: 12, top: 8, bottom: 8 };

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.text_edit_bg_color = Some(BG);
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    // Selected (not primary): a soft coral tint with coral text, so only the primary button is solid coral.
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.window_stroke = Stroke::new(1.0, HOVER);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(110) };
    v.menu_corner_radius = CornerRadius::same(10);
    v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(100) };
    v.slider_trailing_fill = true;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(RADIUS);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, HOVER);
    v.widgets.active.weak_bg_fill = PRESS;
    v.widgets.active.bg_fill = ACCENT_DEEP;
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.open.weak_bg_fill = HOVER;
    ctx.set_visuals(v);

    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(S2, 6.0);
    s.button_padding = Vec2::new(12.0, 6.0);
    s.interact_size = Vec2::new(24.0, 32.0);
    s.window_margin = Margin::same(20);
    s.menu_margin = Margin::same(6);
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;
    ctx.set_global_style(style);
}

/// A small, quiet label (section titles, counts).
pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED).size(12.0)
}

/// A small upper-case section label (sidebar groups, panel sections).
pub fn section(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase()).color(MUTED).size(11.0)
}

/// The frame of a dialog window: rounded, padded, softly shadowed.
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::window(&egui::Style::default())
        .fill(PANEL)
        .stroke(Stroke::new(1.0, HOVER))
        .corner_radius(12)
        .inner_margin(Margin::same(20))
        .shadow(Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(110) })
}
