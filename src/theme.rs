//! Photoloft's look: "graphite & coral". A dark, quiet frame so the photos carry the colour.
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x15, 0x16, 0x19);
pub const PANEL: Color32 = Color32::from_rgb(0x1c, 0x1d, 0x21);
pub const CARD: Color32 = Color32::from_rgb(0x25, 0x26, 0x2b);
pub const HOVER: Color32 = Color32::from_rgb(0x2f, 0x30, 0x36);
pub const TEXT: Color32 = Color32::from_rgb(0xe9, 0xe6, 0xe2);
pub const MUTED: Color32 = Color32::from_rgb(0x96, 0x93, 0x8e);
pub const ACCENT: Color32 = Color32::from_rgb(0xf2, 0x90, 0x7a);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0xc2, 0x55, 0x3f);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT_DEEP;
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.window_stroke = Stroke::new(1.0, HOVER);
    v.slider_trailing_fill = true;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, CARD);
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DEEP);
    v.widgets.active.weak_bg_fill = ACCENT_DEEP;
    v.widgets.active.bg_fill = ACCENT_DEEP;
    ctx.set_visuals(v);

    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.button_padding = Vec2::new(10.0, 5.0);
    s.interact_size = Vec2::new(24.0, 26.0);
    s.window_margin = Margin::same(16);
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;
    ctx.set_global_style(style);
}

/// A small, quiet label (section titles, counts).
pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED).size(12.0)
}

/// A filled five-point star (drawn, so it needs no symbol font).
pub fn paint_star(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for k in 0..10 {
        let r = if k % 2 == 0 { radius } else { radius * 0.45 };
        let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
        mesh.colored_vertex(center + egui::vec2(a.cos(), a.sin()) * r, color);
    }
    for k in 0..10u32 {
        mesh.add_triangle(0, 1 + k, 1 + (k + 1) % 10);
    }
    painter.add(egui::Shape::mesh(mesh));
}
