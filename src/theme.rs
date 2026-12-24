//! Photoloft's look: "graphite & coral" (dark) or "paper & coral" (light). A quiet frame so the
//! photos carry the colour; the viewer, slideshow and compare are always dark.
//!
//! Design rules used everywhere: an 8 px spacing grid (4 px when tight), 8 px corners on cards
//! and buttons (6 in menus, 999 for pills), 32 px hit targets, one coral primary action per
//! screen, and text that passes WCAG AA (MUTED is ≥ 4.8:1 even on a hovered row).
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// The colours that differ between the dark and the light look.
pub struct Palette {
    /// Behind the photos.
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub hover: Color32,
    /// A control held down.
    pub press: Color32,
    /// Hairlines between areas.
    pub line: Color32,
    pub text: Color32,
    /// Secondary text: WCAG AA for small text on every surface down to `hover`.
    pub muted: Color32,
    /// Text that stands out on a lit row or a bubble.
    pub strong: Color32,
    pub accent: Color32,
    /// A chosen option or selected text: a surface tinted with coral.
    pub selected: Color32,
    /// Colour labels (red, yellow, green, blue, purple).
    pub labels: [Color32; 5],
}

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x15, 0x16, 0x19),
    panel: Color32::from_rgb(0x1c, 0x1d, 0x21),
    card: Color32::from_rgb(0x25, 0x26, 0x2b),
    hover: Color32::from_rgb(0x2f, 0x30, 0x36),
    press: Color32::from_rgb(0x38, 0x39, 0x40),
    line: Color32::from_rgb(0x2a, 0x2b, 0x30),
    text: Color32::from_rgb(0xe9, 0xe6, 0xe2),
    muted: Color32::from_rgb(0xa0, 0x9d, 0x98),
    strong: Color32::WHITE,
    accent: ACCENT_ON_DARK,
    selected: Color32::from_rgb(0x4a, 0x33, 0x30),
    labels: [
        Color32::from_rgb(0xe0, 0x5f, 0x62),
        Color32::from_rgb(0xdd, 0xbb, 0x4e),
        Color32::from_rgb(0x66, 0xb8, 0x78),
        Color32::from_rgb(0x5a, 0x98, 0xde),
        Color32::from_rgb(0xa5, 0x85, 0xd8),
    ],
};

/// Warm paper.
pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xf5, 0xf2, 0xed),
    panel: Color32::from_rgb(0xfd, 0xfb, 0xf8),
    card: Color32::from_rgb(0xec, 0xe8, 0xe1),
    hover: Color32::from_rgb(0xe2, 0xdd, 0xd5),
    press: Color32::from_rgb(0xd7, 0xd1, 0xc7),
    line: Color32::from_rgb(0xe0, 0xdb, 0xd3),
    text: Color32::from_rgb(0x25, 0x23, 0x2a),
    muted: Color32::from_rgb(0x59, 0x55, 0x50),
    strong: Color32::from_rgb(0x12, 0x11, 0x16),
    accent: Color32::from_rgb(0x9d, 0x3b, 0x28),
    selected: Color32::from_rgb(0xf6, 0xda, 0xd2),
    labels: [
        Color32::from_rgb(0xc2, 0x35, 0x3a),
        Color32::from_rgb(0x9a, 0x70, 0x00),
        Color32::from_rgb(0x2c, 0x7a, 0x43),
        Color32::from_rgb(0x2a, 0x6a, 0xb4),
        Color32::from_rgb(0x74, 0x4f, 0xb0),
    ],
};

/// Which palette the getters below hand out; set once per frame by `show`.
static IS_LIGHT: AtomicBool = AtomicBool::new(false);

fn palette() -> &'static Palette {
    if IS_LIGHT.load(Ordering::Relaxed) {
        &LIGHT
    } else {
        &DARK
    }
}

pub fn bg() -> Color32 {
    palette().bg
}
pub fn panel() -> Color32 {
    palette().panel
}
pub fn card() -> Color32 {
    palette().card
}
pub fn hover() -> Color32 {
    palette().hover
}
pub fn press() -> Color32 {
    palette().press
}
pub fn line() -> Color32 {
    palette().line
}
pub fn text() -> Color32 {
    palette().text
}
pub fn muted_color() -> Color32 {
    palette().muted
}
pub fn strong() -> Color32 {
    palette().strong
}
pub fn accent() -> Color32 {
    palette().accent
}
pub fn selected() -> Color32 {
    palette().selected
}
pub fn label_colors() -> [Color32; 5] {
    palette().labels
}

/// Coral on top of photos and dark strips, whatever the theme.
pub const ACCENT_ON_DARK: Color32 = Color32::from_rgb(0xf2, 0x90, 0x7a);
/// Primary buttons and selection: white text on it is 5.0:1.
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0xb9, 0x4e, 0x39);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xc8, 0x58, 0x42);
pub const ACCENT_PRESS: Color32 = Color32::from_rgb(0xa2, 0x43, 0x30);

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

/// The Settings choice: follow the system, or always light or dark.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Choice {
    System,
    Light,
    #[default]
    Dark,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::System, Choice::Light, Choice::Dark];

    pub fn key(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Light => "light",
            Choice::Dark => "dark",
        }
    }
    pub fn from_key(k: &str) -> Self {
        Self::ALL.into_iter().find(|c| c.key() == k).unwrap_or_default()
    }
    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "System",
            Choice::Light => "Light",
            Choice::Dark => "Dark",
        }
    }
    fn preference(self) -> egui::ThemePreference {
        match self {
            Choice::System => egui::ThemePreference::System,
            Choice::Light => egui::ThemePreference::Light,
            Choice::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// Puts `choice` on screen. True when the look changed (the caller then restyles and repaints).
pub fn show(ctx: &egui::Context, choice: Choice) -> bool {
    let pref = match choice {
        // The window system often doesn't say (Linux): ask the desktop once.
        Choice::System if ctx.system_theme().is_none() => match desktop_theme() {
            Some(egui::Theme::Light) => egui::ThemePreference::Light,
            Some(egui::Theme::Dark) => egui::ThemePreference::Dark,
            None => choice.preference(),
        },
        _ => choice.preference(),
    };
    ctx.set_theme(pref);
    let light = ctx.theme() == egui::Theme::Light;
    IS_LIGHT.swap(light, Ordering::Relaxed) != light
}

/// GNOME and most GTK desktops: the "Style" switch (`color-scheme`), else a dark GTK theme name.
/// Read once per run; `None` where there's no `gsettings` or no answer.
#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_theme() -> Option<egui::Theme> {
    static ANSWER: std::sync::OnceLock<Option<egui::Theme>> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| {
        let get = |key: &str| {
            let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", key]).output().ok()?;
            out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_lowercase())
        };
        theme_from_gsettings(get("color-scheme").as_deref(), get("gtk-theme").as_deref())
    })
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn desktop_theme() -> Option<egui::Theme> {
    None
}

#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn theme_from_gsettings(scheme: Option<&str>, gtk_theme: Option<&str>) -> Option<egui::Theme> {
    match scheme {
        Some("prefer-dark") => Some(egui::Theme::Dark),
        Some("prefer-light") => Some(egui::Theme::Light),
        _ => match gtk_theme {
            Some(t) if t.contains("dark") => Some(egui::Theme::Dark),
            Some(t) if !t.is_empty() => Some(egui::Theme::Light),
            _ if scheme == Some("default") => Some(egui::Theme::Light),
            _ => None,
        },
    }
}

fn visuals(p: &Palette, mut v: Visuals) -> Visuals {
    let shade = |alpha: u8| Color32::from_black_alpha(if v.dark_mode { alpha } else { alpha / 3 });
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.bg;
    v.faint_bg_color = p.card;
    v.text_edit_bg_color = Some(p.bg);
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    // Selected (not primary): a soft coral tint with coral text, so only the primary button is solid coral.
    v.selection.bg_fill = p.selected;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_stroke = Stroke::new(1.0, p.hover);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: shade(110) };
    v.menu_corner_radius = CornerRadius::same(10);
    v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: shade(100) };
    v.slider_trailing_fill = true;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(RADIUS);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.inactive.weak_bg_fill = p.card;
    v.widgets.inactive.bg_fill = p.card;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = p.hover;
    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.hover);
    v.widgets.active.weak_bg_fill = p.press;
    v.widgets.active.bg_fill = ACCENT_DEEP;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.open.weak_bg_fill = p.hover;
    v
}

/// Builds both looks; `show` picks one.
pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, Visuals::dark()));
    ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, Visuals::light()));
    ctx.all_styles_mut(text_and_spacing);
}

fn text_and_spacing(style: &mut egui::Style) {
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
}

/// A small, quiet label (section titles, counts).
pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(muted_color()).size(12.0)
}

/// A small upper-case section label (sidebar groups, panel sections).
pub fn section(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase()).color(muted_color()).size(11.0)
}

/// The frame of a dialog window: rounded, padded, softly shadowed.
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::window(&egui::Style::default())
        .fill(panel())
        .stroke(Stroke::new(1.0, hover()))
        .corner_radius(12)
        .inner_margin(Margin::same(20))
        .shadow(Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(if IS_LIGHT.load(Ordering::Relaxed) { 36 } else { 110 }) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_style_is_read() {
        use egui::Theme::{Dark, Light};
        assert_eq!(theme_from_gsettings(Some("prefer-dark"), Some("adwaita")), Some(Dark));
        assert_eq!(theme_from_gsettings(Some("prefer-light"), Some("yaru-dark")), Some(Light));
        assert_eq!(theme_from_gsettings(Some("default"), Some("yaru-dark")), Some(Dark));
        assert_eq!(theme_from_gsettings(Some("default"), Some("adwaita")), Some(Light));
        assert_eq!(theme_from_gsettings(Some("default"), None), Some(Light));
        assert_eq!(theme_from_gsettings(None, None), None);
    }

    /// WCAG 2 contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let part = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn light_text_is_readable() {
        let p = &LIGHT;
        for surface in [p.bg, p.panel, p.card, p.hover] {
            for text in [p.text, p.muted, p.strong, p.accent] {
                assert!(contrast(text, surface) >= 4.5, "{text:?} on {surface:?}: {}", contrast(text, surface));
            }
        }
        assert!(contrast(p.accent, p.selected) >= 4.5);
        assert!(contrast(Color32::WHITE, ACCENT_DEEP) >= 4.5);
        for label in p.labels {
            assert!(contrast(label, p.card) >= 3.0, "{label:?}: {}", contrast(label, p.card));
        }
    }

    #[test]
    fn choice_round_trips() {
        for c in Choice::ALL {
            assert_eq!(Choice::from_key(c.key()), c);
        }
        assert_eq!(Choice::from_key(""), Choice::Dark);
        assert_eq!(Choice::from_key("purple"), Choice::Dark);
    }
}
