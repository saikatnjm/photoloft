//! Photoloft's icons and the few small widgets built on them.
//!
//! egui's built-in fonts lack most symbols (they show as empty boxes), so every icon is drawn
//! with the painter: 1.6 px strokes with round caps and joins on a 16 px grid, scaled crisply
//! to any size and coloured like the widget's text (so hover / active / disabled just work).
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, WidgetInfo, WidgetText, Role,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    ArrowLeft,
    ChevronLeft,
    ChevronRight,
    Star,
    StarFilled,
    RotateLeft,
    RotateRight,
    Trash,
    Export,
    Info,
    FullscreenEnter,
    FullscreenExit,
    Play,
    Pause,
    Backup,
    Duplicates,
    Copy,
    Folder,
    FolderOpen,
    FolderPlus,
    Search,
    Sort,
    Close,
    Check,
    Crop,
    Undo,
    SelectAll,
    More,
    Plus,
    Refresh,
    Sparkle,
    Sun,
    Photo,
    Photos,
    Clock,
    Warning,
    Heart,
    Coffee,
    Drive,
    Timer,
    Album,
    Tag,
    Timeline,
    Compare,
    Loupe,
    Funnel,
    Rename,
}

/// Draws `icon` centred in `rect` (it uses the largest square that fits) in `color`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let pen = Pen::new(painter, Rect::from_center_size(rect.center(), Vec2::splat(side)), color);
    pen.draw(icon);
}

/// The size icons are drawn at in buttons and menus.
pub const SIZE: f32 = 16.0;
/// Every clickable control is at least this tall and wide.
pub const HIT: f32 = 32.0;

/// A filled five-point star (the grid's "starred" badge, the star buttons).
pub fn paint_star(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    let pts = star_points(center, radius);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for p in &pts {
        mesh.colored_vertex(*p, color);
    }
    for k in 0..10u32 {
        mesh.add_triangle(0, 1 + k, 1 + (k + 1) % 10);
    }
    painter.add(Shape::mesh(mesh));
    // A thin outline softens the points, like the round joins of the stroked icons.
    let w = (radius * 0.18).clamp(0.8, 1.6);
    painter.add(Shape::closed_line(pts.clone(), Stroke::new(w, color)));
    for p in pts.iter().step_by(2) {
        painter.circle_filled(*p, w * 0.5, color);
    }
}

fn star_points(center: Pos2, radius: f32) -> Vec<Pos2> {
    (0..10)
        .map(|k| {
            let r = if k % 2 == 0 { radius } else { radius * 0.47 };
            let a = -FRAC_PI_2 + k as f32 * PI / 5.0;
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Drops points that sit on top of the one before (where two arcs meet): a zero-length
/// segment would make the line's mitred join shoot off to infinity.
fn dedupe(pts: Vec<Pos2>) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_none_or(|q| q.distance(p) > 0.3) {
            out.push(p);
        }
    }
    if out.len() > 2 && out[0].distance(out[out.len() - 1]) <= 0.3 {
        out.pop();
    }
    out
}

/// Draws on the 16 × 16 icon grid inside a square.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    s: f32,
    color: Color32,
    width: f32,
}

impl<'a> Pen<'a> {
    fn new(painter: &'a Painter, square: Rect, color: Color32) -> Self {
        let s = square.width() / 16.0;
        Self { painter, origin: square.min, s, color, width: (1.6 * s).clamp(1.3, 2.6) }
    }
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.s
    }
    fn stroke(&self) -> Stroke {
        Stroke::new(self.width, self.color)
    }
    /// Round caps and joins: a dot under every point of the line.
    fn dots(&self, pts: &[Pos2]) {
        for p in pts {
            self.painter.circle_filled(*p, self.width * 0.5, self.color);
        }
    }
    fn line(&self, pts: &[(f32, f32)]) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.polyline(pts);
    }
    fn polyline(&self, pts: Vec<Pos2>) {
        let pts = dedupe(pts);
        self.dots(&[pts[0], pts[pts.len() - 1]]);
        if pts.len() > 2 {
            self.dots(&pts[1..pts.len() - 1]);
        }
        self.painter.add(Shape::line(pts, self.stroke()));
    }
    fn closed(&self, pts: &[(f32, f32)]) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.closed_pts(pts);
    }
    fn closed_pts(&self, pts: Vec<Pos2>) {
        let pts = dedupe(pts);
        self.dots(&pts);
        self.painter.add(Shape::closed_line(pts, self.stroke()));
    }
    fn fill(&self, pts: &[(f32, f32)]) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.dots(&pts);
        self.painter.add(Shape::convex_polygon(pts.clone(), self.color, Stroke::NONE));
        self.painter.add(Shape::closed_line(pts, self.stroke()));
    }
    /// Points along an arc (angles in degrees, y pointing down: 0 = right, 90 = down).
    fn arc(&self, cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Vec<Pos2> {
        let n = (((to - from).abs() / 360.0 * TAU * r * self.s) / 1.5).ceil().max(6.0) as usize;
        (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32).to_radians();
                self.p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    }
    fn circle(&self, cx: f32, cy: f32, r: f32) {
        self.painter.circle_stroke(self.p(cx, cy), r * self.s, self.stroke());
    }
    fn dot(&self, cx: f32, cy: f32, r: f32) {
        self.painter.circle_filled(self.p(cx, cy), r * self.s, self.color);
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let rect = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_stroke(rect, CornerRadius::same((r * self.s).round() as u8), self.stroke(), StrokeKind::Middle);
    }
    fn rect_filled(&self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let rect = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_filled(rect, CornerRadius::same((r * self.s).round() as u8), self.color);
    }
    /// An open arrowhead at `tip`, pointing along `dir` (grid units).
    fn head(&self, tip: Pos2, dir: Vec2, size: f32) {
        let d = dir.normalized() * size * self.s;
        let n = d.rot90();
        self.polyline(vec![tip - d + n, tip, tip - d - n]);
    }
    /// A circular arrow: an arc and a head at its end.
    fn turn(&self, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
        let pts = self.arc(cx, cy, r, from, to);
        let tip = *pts.last().unwrap_or(&self.p(cx, cy));
        let a = to.to_radians();
        let sign = if to > from { 1.0 } else { -1.0 };
        let dir = vec2(-a.sin(), a.cos()) * sign;
        self.polyline(pts);
        self.head(tip, dir, 2.6);
    }

    fn draw(&self, icon: Icon) {
        match icon {
            Icon::ArrowLeft => {
                self.line(&[(13.0, 8.0), (3.0, 8.0)]);
                self.line(&[(7.5, 3.5), (3.0, 8.0), (7.5, 12.5)]);
            }
            Icon::ChevronLeft => self.line(&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]),
            Icon::ChevronRight => self.line(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]),
            Icon::Star => {
                let pts = star_points(self.p(8.0, 8.6), 6.4 * self.s);
                self.closed_pts(pts);
            }
            Icon::StarFilled => paint_star(self.painter, self.p(8.0, 8.6), 6.6 * self.s, self.color),
            Icon::RotateLeft => self.turn(8.0, 8.8, 5.0, 180.0, -80.0),
            Icon::RotateRight => self.turn(8.0, 8.8, 5.0, 0.0, 260.0),
            Icon::Refresh => {
                self.turn(8.0, 8.0, 5.3, 205.0, 335.0);
                self.turn(8.0, 8.0, 5.3, 25.0, 155.0);
            }
            Icon::Undo => {
                let mut pts = vec![self.p(3.5, 6.0), self.p(10.0, 6.0)];
                pts.extend(self.arc(10.0, 9.5, 3.5, -90.0, 90.0));
                pts.push(self.p(5.5, 13.0));
                self.polyline(pts);
                self.line(&[(6.0, 3.5), (3.5, 6.0), (6.0, 8.5)]);
            }
            Icon::Trash => {
                self.line(&[(2.8, 4.5), (13.2, 4.5)]);
                self.line(&[(6.2, 4.5), (6.2, 2.7), (9.8, 2.7), (9.8, 4.5)]);
                self.line(&[(4.3, 4.5), (5.0, 13.3), (11.0, 13.3), (11.7, 4.5)]);
                self.line(&[(6.9, 7.2), (6.9, 10.8)]);
                self.line(&[(9.1, 7.2), (9.1, 10.8)]);
            }
            Icon::Export => {
                self.line(&[(5.5, 6.5), (3.5, 6.5), (3.5, 13.5), (12.5, 13.5), (12.5, 6.5), (10.5, 6.5)]);
                self.line(&[(8.0, 10.0), (8.0, 2.5)]);
                self.line(&[(5.5, 5.0), (8.0, 2.5), (10.5, 5.0)]);
            }
            Icon::Info => {
                self.circle(8.0, 8.0, 6.2);
                self.dot(8.0, 5.1, 0.95);
                self.line(&[(8.0, 7.6), (8.0, 11.2)]);
            }
            Icon::Warning => {
                self.closed(&[(8.0, 2.3), (14.0, 13.0), (2.0, 13.0)]);
                self.line(&[(8.0, 6.3), (8.0, 9.2)]);
                self.dot(8.0, 11.2, 0.9);
            }
            Icon::FullscreenEnter => {
                self.line(&[(2.8, 6.2), (2.8, 2.8), (6.2, 2.8)]);
                self.line(&[(9.8, 2.8), (13.2, 2.8), (13.2, 6.2)]);
                self.line(&[(13.2, 9.8), (13.2, 13.2), (9.8, 13.2)]);
                self.line(&[(6.2, 13.2), (2.8, 13.2), (2.8, 9.8)]);
            }
            Icon::FullscreenExit => {
                self.line(&[(6.2, 2.8), (6.2, 6.2), (2.8, 6.2)]);
                self.line(&[(9.8, 2.8), (9.8, 6.2), (13.2, 6.2)]);
                self.line(&[(13.2, 9.8), (9.8, 9.8), (9.8, 13.2)]);
                self.line(&[(2.8, 9.8), (6.2, 9.8), (6.2, 13.2)]);
            }
            Icon::Play => self.fill(&[(5.2, 3.3), (12.8, 8.0), (5.2, 12.7)]),
            Icon::Pause => {
                self.rect_filled(4.4, 3.2, 6.9, 12.8, 1.0);
                self.rect_filled(9.1, 3.2, 11.6, 12.8, 1.0);
            }
            Icon::Backup => {
                // A cloud with an arrow going up into it.
                let mut pts = vec![self.p(4.5, 12.5), self.p(11.5, 12.5)];
                pts.extend(self.arc(11.5, 9.75, 2.75, 90.0, -90.0));
                pts.extend(self.arc(7.8, 7.6, 3.75, -9.0, -180.0));
                pts.extend(self.arc(4.5, 10.0, 2.5, 259.0, 90.0));
                self.closed_pts(pts);
                self.line(&[(8.0, 12.5), (8.0, 8.4)]);
                self.line(&[(6.3, 10.1), (8.0, 8.4), (9.7, 10.1)]);
            }
            Icon::Drive => {
                self.rect(2.3, 8.5, 13.7, 13.2, 1.8);
                self.line(&[(2.6, 9.2), (4.6, 3.4), (11.4, 3.4), (13.4, 9.2)]);
                self.dot(11.0, 10.85, 0.8);
            }
            Icon::Duplicates | Icon::Copy => {
                self.line(&[(5.6, 10.4), (2.6, 10.4), (2.6, 2.6), (10.4, 2.6), (10.4, 5.6)]);
                self.rect(5.6, 5.6, 13.4, 13.4, 1.6);
            }
            Icon::Folder => {
                self.closed(&[(2.3, 3.7), (6.3, 3.7), (7.9, 5.5), (13.7, 5.5), (13.7, 12.8), (2.3, 12.8)]);
            }
            Icon::FolderOpen => {
                self.line(&[(12.2, 6.6), (12.2, 5.5), (7.9, 5.5), (6.3, 3.7), (2.3, 3.7), (2.3, 12.8)]);
                self.closed(&[(2.3, 12.8), (4.4, 7.4), (14.2, 7.4), (12.1, 12.8)]);
            }
            Icon::FolderPlus => {
                self.closed(&[(2.3, 3.7), (6.3, 3.7), (7.9, 5.5), (13.7, 5.5), (13.7, 12.8), (2.3, 12.8)]);
                self.line(&[(8.0, 7.3), (8.0, 11.1)]);
                self.line(&[(6.1, 9.2), (9.9, 9.2)]);
            }
            Icon::Search => {
                self.circle(7.0, 7.0, 4.4);
                self.line(&[(10.3, 10.3), (13.5, 13.5)]);
            }
            Icon::Sort => {
                self.line(&[(2.8, 4.5), (13.2, 4.5)]);
                self.line(&[(2.8, 8.0), (10.2, 8.0)]);
                self.line(&[(2.8, 11.5), (7.2, 11.5)]);
            }
            Icon::Close => {
                self.line(&[(4.0, 4.0), (12.0, 12.0)]);
                self.line(&[(12.0, 4.0), (4.0, 12.0)]);
            }
            Icon::Check => self.line(&[(3.3, 8.4), (6.5, 11.6), (12.7, 4.6)]),
            Icon::Crop => {
                self.line(&[(4.5, 1.8), (4.5, 11.5), (14.2, 11.5)]);
                self.line(&[(1.8, 4.5), (11.5, 4.5), (11.5, 14.2)]);
            }
            Icon::SelectAll => {
                self.rect(2.6, 2.6, 13.4, 13.4, 2.4);
                self.line(&[(5.4, 8.2), (7.3, 10.1), (10.8, 6.0)]);
            }
            Icon::More => {
                for x in [3.4, 8.0, 12.6] {
                    self.dot(x, 8.0, 1.2);
                }
            }
            Icon::Plus => {
                self.line(&[(8.0, 3.0), (8.0, 13.0)]);
                self.line(&[(3.0, 8.0), (13.0, 8.0)]);
            }
            Icon::Sparkle => {
                self.closed(&[(7.0, 2.2), (8.3, 6.4), (12.4, 7.7), (8.3, 9.0), (7.0, 13.2), (5.7, 9.0), (1.6, 7.7), (5.7, 6.4)]);
                self.line(&[(12.5, 1.8), (12.5, 4.6)]);
                self.line(&[(11.1, 3.2), (13.9, 3.2)]);
            }
            Icon::Sun => {
                self.circle(8.0, 8.0, 2.7);
                for k in 0..8 {
                    let a = k as f32 * TAU / 8.0;
                    let (c, s) = (a.cos(), a.sin());
                    self.line(&[(8.0 + 4.8 * c, 8.0 + 4.8 * s), (8.0 + 6.1 * c, 8.0 + 6.1 * s)]);
                }
            }
            Icon::Photo => {
                self.rect(2.3, 3.0, 13.7, 13.0, 2.0);
                self.line(&[(2.6, 11.6), (6.0, 8.2), (8.8, 11.0), (10.3, 9.5), (13.4, 12.6)]);
                self.dot(10.3, 6.0, 1.1);
            }
            Icon::Photos => {
                self.rect(4.6, 2.2, 14.0, 10.6, 1.8);
                self.line(&[(2.2, 5.4), (2.2, 13.8), (10.8, 13.8)]);
                self.line(&[(4.9, 9.4), (7.6, 6.7), (10.0, 9.1), (11.2, 7.9), (13.7, 10.4)]);
            }
            Icon::Clock => {
                self.circle(8.0, 8.0, 6.0);
                self.line(&[(8.0, 4.6), (8.0, 8.0), (10.6, 9.6)]);
            }
            Icon::Timer => {
                self.circle(8.0, 9.0, 5.2);
                self.line(&[(8.0, 6.3), (8.0, 9.0)]);
                self.line(&[(6.3, 1.9), (9.7, 1.9)]);
            }
            Icon::Album => {
                // A book with a ribbon.
                self.rect(2.8, 2.2, 13.2, 13.8, 2.0);
                self.line(&[(7.6, 2.4), (7.6, 8.0), (9.3, 6.6), (11.0, 8.0), (11.0, 2.4)]);
            }
            Icon::Funnel => {
                // A saved search: what gets through the filter.
                self.closed(&[(2.2, 3.0), (13.8, 3.0), (9.6, 8.2), (9.6, 13.4), (6.4, 11.6), (6.4, 8.2)]);
            }
            Icon::Rename => {
                // A name box with the text cursor in it.
                self.rect(1.8, 4.4, 14.2, 11.6, 2.0);
                self.line(&[(10.0, 2.4), (10.0, 13.6)]);
                self.line(&[(4.4, 8.0), (7.4, 8.0)]);
            }
            Icon::Tag => {
                // A luggage label with its hole.
                self.closed(&[(2.4, 2.4), (8.0, 2.4), (13.8, 8.2), (8.2, 13.8), (2.4, 8.0)]);
                self.dot(5.4, 5.4, 1.1);
            }
            Icon::Timeline => {
                // A line through time, with a moment and its photos beside it.
                self.line(&[(3.6, 2.2), (3.6, 13.8)]);
                for y in [4.4, 11.0] {
                    self.dot(3.6, y, 1.9);
                    self.rect(7.6, y - 2.2, 14.0, y + 2.2, 1.4);
                }
            }
            Icon::Compare => {
                self.rect(2.0, 3.0, 7.0, 13.0, 1.4);
                self.rect(9.0, 3.0, 14.0, 13.0, 1.4);
            }
            Icon::Loupe => {
                self.circle(7.0, 7.0, 5.0);
                self.line(&[(10.6, 10.6), (13.8, 13.8)]);
                self.line(&[(7.0, 4.8), (7.0, 9.2)]);
                self.line(&[(4.8, 7.0), (9.2, 7.0)]);
            }
            Icon::Heart => {
                let mut pts = self.arc(5.4, 6.2, 2.9, 135.0, 315.0);
                pts.extend(self.arc(10.6, 6.2, 2.9, 225.0, 405.0));
                pts.push(self.p(8.0, 13.2));
                self.closed_pts(pts);
            }
            Icon::Coffee => {
                self.line(&[(2.8, 6.4), (11.2, 6.4), (10.6, 11.6), (9.6, 13.2), (4.4, 13.2), (3.4, 11.6), (2.8, 6.4)]);
                let pts = self.arc(11.0, 8.9, 1.9, -90.0, 90.0);
                self.polyline(pts);
                self.line(&[(5.6, 2.4), (5.6, 4.0)]);
                self.line(&[(8.4, 2.4), (8.4, 4.0)]);
            }
        }
    }
}

// ------------------------------------------------------------------------------- widgets

/// How far along a hover / press is (0..1), eased over ~160 ms; only animates while changing.
fn hover_t(ui: &Ui, resp: &Response) -> f32 {
    ui.ctx().animate_bool_with_time_and_easing(
        resp.id.with("hover"),
        resp.hovered() && ui.is_enabled(),
        0.16,
        egui::emath::easing::cubic_in_out,
    )
}

/// The background, outline and content colour for a control in its current state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// No fill until hovered (toolbars, overlays).
    Ghost,
    /// A soft card fill (most buttons).
    Secondary,
    /// The one coral action on a screen.
    Primary,
    /// A ghost button that is switched on (Info, Starred).
    Toggled,
}

struct Look {
    bg: Color32,
    fg: Color32,
}

fn look(ui: &Ui, resp: &Response, kind: Kind) -> Look {
    let t = hover_t(ui, resp);
    let pressed = resp.is_pointer_button_down_on();
    let enabled = ui.is_enabled();
    let text = ui.visuals().override_text_color.unwrap_or(theme::text());
    let mut l = match kind {
        Kind::Ghost => Look {
            bg: Color32::TRANSPARENT.lerp_to_gamma(theme::hover(), t),
            fg: text.gamma_multiply(0.82).lerp_to_gamma(text, t),
        },
        Kind::Secondary => Look { bg: theme::card().lerp_to_gamma(theme::hover(), t), fg: text },
        Kind::Toggled => Look { bg: theme::accent().gamma_multiply(0.16 + 0.08 * t), fg: theme::accent() },
        Kind::Primary => Look { bg: theme::ACCENT_DEEP.lerp_to_gamma(theme::ACCENT_HOVER, t), fg: Color32::WHITE },
    };
    if pressed && enabled {
        l.bg = match kind {
            Kind::Primary => theme::ACCENT_PRESS,
            Kind::Toggled => theme::accent().gamma_multiply(0.30),
            _ => theme::press(),
        };
    }
    if !enabled {
        l.fg = theme::muted_color().gamma_multiply(0.55);
        if kind != Kind::Ghost {
            l.bg = theme::card().gamma_multiply(0.6);
        }
    }
    l
}

/// The keyboard-focus ring every control draws.
fn focus_ring(ui: &Ui, resp: &Response, rect: Rect, radius: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.5), radius + 2, Stroke::new(1.5, theme::accent()), StrokeKind::Outside);
    }
}

fn tip(resp: Response, tooltip: &str) -> Response {
    if tooltip.is_empty() {
        return resp;
    }
    resp.on_hover_text(tooltip).on_disabled_hover_text(tooltip)
}

/// An icon-only button (32 × 32, rounded hover background). The tooltip names it and its shortcut.
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    icon_button_kind(ui, icon, tooltip, Kind::Ghost)
}

/// An icon-only on / off button (Info, Starred only): coral when on.
pub fn icon_toggle(ui: &mut Ui, icon: Icon, on: bool, tooltip: &str) -> Response {
    icon_button_kind(ui, icon, tooltip, if on { Kind::Toggled } else { Kind::Ghost })
}

pub fn icon_button_kind(ui: &mut Ui, icon: Icon, tooltip: &str, kind: Kind) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(HIT), Sense::click());
    let label = tooltip.split(" (").next().unwrap_or(tooltip).to_owned();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if ui.is_rect_visible(rect) {
        let l = look(ui, &resp, kind);
        ui.painter().rect_filled(rect, theme::RADIUS, l.bg);
        paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(SIZE)), icon, l.fg);
        focus_ring(ui, &resp, rect, theme::RADIUS);
    }
    tip(resp, tooltip)
}

/// An icon and a short word (the actions people look for by name).
pub fn icon_text_button(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    button(ui, Some(icon), text, Kind::Secondary)
}

/// The one coral action on a screen or dialog.
pub fn primary_button(ui: &mut Ui, icon: Option<Icon>, text: &str) -> Response {
    button(ui, icon, text, Kind::Primary)
}

/// A button with an optional icon, a word, and the given emphasis (32 px tall).
pub fn button(ui: &mut Ui, icon: Option<Icon>, text: &str, kind: Kind) -> Response {
    button_sized(ui, icon, text, kind, 0.0)
}

/// Like [`button`], at least `min_width` wide (dialog buttons in a row).
pub fn button_sized(ui: &mut Ui, icon: Option<Icon>, text: &str, kind: Kind, min_width: f32) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let galley = WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, font);
    let pad = 12.0;
    let icon_w = if icon.is_some() { SIZE + 6.0 } else { 0.0 };
    let content = icon_w + galley.size().x;
    let w = (content + pad * 2.0 - if icon.is_some() { 2.0 } else { 0.0 }).max(min_width).max(HIT);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HIT), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), galley.text()));
    if ui.is_rect_visible(rect) {
        let l = look(ui, &resp, kind);
        ui.painter().rect_filled(rect, theme::RADIUS, l.bg);
        let x0 = rect.center().x - content / 2.0;
        if let Some(icon) = icon {
            paint(ui.painter(), Rect::from_min_size(pos2(x0, rect.center().y - SIZE / 2.0), Vec2::splat(SIZE)), icon, l.fg);
        }
        let at = pos2(x0 + icon_w, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, l.fg);
        focus_ring(ui, &resp, rect, theme::RADIUS);
    }
    resp
}

/// A button that is icon + word when there is room and icon-only (word in the tooltip) when narrow.
pub fn adaptive_button(ui: &mut Ui, icon: Icon, text: &str, tooltip: &str, compact: bool, kind: Kind) -> Response {
    if compact {
        let tip_text = if tooltip.is_empty() { text.to_owned() } else { format!("{text}: {tooltip}") };
        icon_button_kind(ui, icon, &tip_text, kind)
    } else {
        tip(button(ui, Some(icon), text, kind), tooltip)
    }
}

/// A macOS-style menu row: icon, label, optional shortcut on the right; coral highlight on hover.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, text: &str, shortcut: &str) -> Response {
    menu_row(ui, icon, text, shortcut, false)
}

/// A menu row for the destructive action (coral text).
pub fn menu_item_danger(ui: &mut Ui, icon: Icon, text: &str, shortcut: &str) -> Response {
    menu_row(ui, Some(icon), text, shortcut, true)
}

/// A menu row with a check mark in the icon column when `on`.
pub fn menu_check(ui: &mut Ui, on: bool, text: &str) -> Response {
    menu_row(ui, if on { Some(Icon::Check) } else { None }, text, "", false)
}

fn menu_row(ui: &mut Ui, icon: Option<Icon>, text: &str, shortcut: &str, danger: bool) -> Response {
    let font = FontId::proportional(13.5);
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        let hot = (resp.hovered() || resp.has_focus()) && enabled;
        let p = ui.painter();
        if hot {
            p.rect_filled(rect, theme::RADIUS_SM, theme::ACCENT_DEEP);
        }
        let fg = if !enabled {
            theme::muted_color().gamma_multiply(0.55)
        } else if hot {
            Color32::WHITE
        } else if danger {
            theme::accent()
        } else {
            theme::text()
        };
        if let Some(icon) = icon {
            let r = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 7.5), Vec2::splat(15.0));
            paint(p, r, icon, if hot || danger || !enabled { fg } else { theme::text().gamma_multiply(0.85) });
        }
        p.text(pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, text, font, fg);
        if !shortcut.is_empty() {
            let c = if hot { Color32::WHITE.gamma_multiply(0.8) } else { theme::muted_color() };
            p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, shortcut, FontId::proportional(12.0), c);
        }
    }
    resp
}

/// A thin divider between groups in a menu.
pub fn menu_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(8.0), rect.center().y, Stroke::new(1.0, theme::hover()));
}

/// A small upper-case heading inside a menu.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y + 2.0),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.0),
        theme::muted_color(),
    );
}

/// A thin vertical divider between groups of toolbar buttons.
pub fn toolbar_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme::hover()));
}

/// A friendly empty / error state: a large soft icon, a title, a line of help.
/// The caller adds the next-step button below it.
pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, help: &str) {
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 32.0, theme::card());
        paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(28.0)), icon, theme::muted_color());
        ui.add_space(16.0);
        ui.label(egui::RichText::new(title).size(17.0).color(theme::text()));
        if !help.is_empty() {
            ui.add_space(4.0);
            ui.label(theme::muted(help).size(13.0));
        }
    });
}
