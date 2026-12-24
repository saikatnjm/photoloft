//! Compare: two to four photos side by side, zoomed and panned together, to pick the best shot.
use crate::icons::{self, Icon};
use crate::library::Photo;
use crate::viewer::{self, Decoding};
use crate::{info, theme};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, CursorIcon, FontId, Frame, Key, Layout, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;

/// The name, rating and size under each photo.
const STRIP: f32 = 46.0;
const GAP: f32 = 8.0;
const MAX_ZOOM: f32 = 8.0;

pub fn can_compare(picked: usize) -> bool {
    (2..=4).contains(&picked)
}

/// How a pane looks at its photo, in terms that mean the same for any photo and pane size:
/// the zoom over "fit", and which point of the picture (0..1) is in the middle of the pane.
#[derive(Clone, Copy, PartialEq, Debug)]
struct View {
    zoom: f32,
    center: Vec2,
}

const FIT: View = View { zoom: 1.0, center: vec2(0.5, 0.5) };

/// How far a picture of `shown` size can move inside `area` without leaving empty space.
fn limit(shown: Vec2, area: Vec2) -> Vec2 {
    ((shown - area) / 2.0).max(Vec2::ZERO)
}

/// The offset from the pane's centre (in points) that shows `view`; `fitted` is the size at zoom 1.
fn pan_of(view: View, fitted: Vec2, area: Vec2) -> Vec2 {
    let shown = fitted * view.zoom;
    let lim = limit(shown, area);
    ((vec2(0.5, 0.5) - view.center) * shown).clamp(-lim, lim)
}

/// The view after this pane was zoomed to `zoom` and moved to `pan`. An axis this pane cannot
/// move on keeps the old point, so a portrait pane doesn't re-centre its landscape neighbours.
fn view_at(old: View, zoom: f32, pan: Vec2, fitted: Vec2, area: Vec2) -> View {
    let zoom = zoom.clamp(1.0, MAX_ZOOM);
    if zoom <= 1.001 {
        return FIT;
    }
    let shown = fitted * zoom;
    let lim = limit(shown, area);
    let pan = pan.clamp(-lim, lim);
    let mut center = old.center;
    if lim.x > 0.0 {
        center.x = 0.5 - pan.x / shown.x;
    }
    if lim.y > 0.0 {
        center.y = 0.5 - pan.y / shown.y;
    }
    View { zoom, center }
}

/// Zooms so that the picture under `rel` (the pointer, from the pane's centre) stays there.
fn zoom_about(view: View, zoom: f32, rel: Vec2, fitted: Vec2, area: Vec2) -> View {
    let zoom = zoom.clamp(1.0, MAX_ZOOM);
    let pan = pan_of(view, fitted, area);
    let from_picture = rel - pan;
    view_at(view, zoom, pan + from_picture - from_picture * (zoom / view.zoom), fitted, area)
}

/// Equal panes for `n` photos of about this aspect (width / height): the grid that shows them largest.
/// Returns the panes (in reading order) and how many are in a row.
fn layout(area: Rect, n: usize, aspect: f32) -> (Vec<Rect>, usize) {
    let cell = |cols: usize| {
        let rows = n.div_ceil(cols);
        vec2(
            (area.width() - GAP * (cols - 1) as f32) / cols as f32,
            (area.height() - GAP * (rows - 1) as f32) / rows as f32,
        )
    };
    let height = |cols: usize| {
        let c = cell(cols);
        (c.x / aspect).min(c.y - STRIP)
    };
    // Equally large: take the grid with fewer empty places.
    let empty = |cols: usize| n.div_ceil(cols) * cols - n;
    let cols = (1..=n.max(1)).max_by(|&a, &b| height(a).total_cmp(&height(b)).then(empty(b).cmp(&empty(a)))).unwrap_or(1);
    let size = cell(cols);
    let panes = (0..n)
        .map(|i| {
            let at = vec2((i % cols) as f32 * (size.x + GAP), (i / cols) as f32 * (size.y + GAP));
            Rect::from_min_size(area.min + at, size)
        })
        .collect();
    (panes, cols)
}

pub enum Action {
    None,
    Close,
    Star,
    Trash,
}

struct Pane {
    id: i64,
    path: PathBuf,
    view: View,
    tex: Option<TextureHandle>,
    /// The photo file's own size in pixels.
    size: [u32; 2],
    error: Option<String>,
}

impl Pane {
    fn new(p: &Photo) -> Self {
        Self { id: p.id, path: p.path.clone(), view: FIT, tex: None, size: [0, 0], error: None }
    }
}

pub struct Compare {
    panes: Vec<Pane>,
    active: usize,
    sync: bool,
    cols: usize,
    /// The one picture being decoded.
    loading: Option<(i64, Decoding)>,
    /// Photos moved to the Trash from here (their place and file), so Undo brings their pane back.
    gone: Vec<(usize, PathBuf)>,
}

impl Compare {
    pub fn new<'a>(photos: impl Iterator<Item = &'a Photo>) -> Self {
        Self { panes: photos.map(Pane::new).collect(), active: 0, sync: true, cols: 1, loading: None, gone: Vec::new() }
    }

    pub fn ids(&self) -> Vec<i64> {
        self.panes.iter().map(|p| p.id).collect()
    }

    pub fn active_id(&self) -> Option<i64> {
        self.panes.get(self.active).map(|p| p.id)
    }

    /// Drops the panes of photos that left the library and brings back the restored ones.
    /// False when nothing is left to show.
    pub fn refresh(&mut self, photos: &[Photo], by_id: &HashMap<i64, usize>) -> bool {
        let mut i = 0;
        while i < self.panes.len() {
            if by_id.contains_key(&self.panes[i].id) {
                i += 1;
            } else {
                let pane = self.panes.remove(i);
                self.gone.push((i, pane.path));
                if self.active > i {
                    self.active -= 1;
                }
            }
        }
        if !self.gone.is_empty() {
            let panes = &mut self.panes;
            self.gone.retain(|(at, path)| {
                let Some(photo) = photos.iter().find(|p| &p.path == path) else { return true };
                panes.insert((*at).min(panes.len()), Pane::new(photo));
                false
            });
        }
        self.active = self.active.min(self.panes.len().saturating_sub(1));
        !self.panes.is_empty()
    }

    /// Takes in the decoded picture and starts the next one: the active pane first.
    pub fn poll(&mut self, ctx: &egui::Context, photos: &[Photo], by_id: &HashMap<i64, usize>) {
        if let Some((id, rx)) = &self.loading {
            let (id, got) = (*id, rx.try_recv());
            if !matches!(got, Err(TryRecvError::Empty)) {
                self.loading = None;
                if let Some(pane) = self.panes.iter_mut().find(|p| p.id == id) {
                    match got {
                        Ok(Ok((img, size))) => {
                            let dims = [img.width() as usize, img.height() as usize];
                            let img = ColorImage::from_rgba_unmultiplied(dims, img.as_raw());
                            pane.tex = Some(ctx.load_texture("compare", img, TextureOptions::LINEAR));
                            pane.size = size;
                        }
                        Ok(Err(e)) => pane.error = Some(e),
                        Err(_) => pane.error = Some("The decoder stopped.".into()),
                    }
                }
            }
        }
        if self.loading.is_none() {
            let waiting = |p: &&Pane| p.tex.is_none() && p.error.is_none();
            let next = self.panes.get(self.active).filter(waiting).or_else(|| self.panes.iter().find(waiting));
            if let Some((p, &i)) = next.and_then(|p| Some((p, by_id.get(&p.id)?))) {
                let rx = viewer::decode(p.path.clone(), photos[i].edits.clone(), Some(viewer::PREVIEW), ctx);
                self.loading = Some((p.id, rx));
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        photos: &[Photo],
        by_id: &HashMap<i64, usize>,
        thumbs: &HashMap<i64, (TextureHandle, u64)>,
    ) -> Action {
        let mut act = Action::None;
        let ctx = ui.ctx().clone();
        let n = self.panes.len();
        if ctx.memory(|m| m.focused().is_none()) {
            let (esc, left, right, up, down) = ctx.input(|i| {
                let k = |k| i.key_pressed(k);
                (k(Key::Escape), k(Key::ArrowLeft), k(Key::ArrowRight), k(Key::ArrowUp), k(Key::ArrowDown))
            });
            if esc {
                act = Action::Close;
            }
            if left {
                self.active = self.active.saturating_sub(1);
            }
            if right {
                self.active = (self.active + 1).min(n.saturating_sub(1));
            }
            if up && self.active >= self.cols {
                self.active -= self.cols;
            }
            if down && self.active + self.cols < n {
                self.active += self.cols;
            }
        }
        let star = self.active_id().and_then(|id| by_id.get(&id)).is_some_and(|&i| photos[i].star);
        egui::Panel::top("compare_top")
            .frame(Frame::new().fill(theme::panel()).inner_margin(theme::BAR_MARGIN))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if icons::icon_button(ui, Icon::ArrowLeft, "Back to library (Esc)").clicked() {
                        act = Action::Close;
                    }
                    ui.label(RichText::new("Compare").size(14.0).strong());
                    ui.label(theme::muted("Click a photo, then rate it (0–5), label it (6–9) or press Delete"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, Some(Icon::Trash), "Trash", icons::Kind::Secondary)
                            .on_hover_text("Move the outlined photo to the Trash (Delete) · Undo with Ctrl+Z")
                            .clicked()
                        {
                            act = Action::Trash;
                        }
                        let (icon, tip) = if star { (Icon::StarFilled, "Remove the star (S)") } else { (Icon::Star, "Star the outlined photo (S)") };
                        if icons::icon_toggle(ui, icon, star, tip).clicked() {
                            act = Action::Star;
                        }
                        icons::toolbar_separator(ui);
                        let kind = if self.sync { icons::Kind::Toggled } else { icons::Kind::Secondary };
                        let tip = "On: zoom and drag move every photo together";
                        if icons::button(ui, Some(if self.sync { Icon::Check } else { Icon::Compare }), "Sync", kind).on_hover_text(tip).clicked() {
                            self.sync = !self.sync;
                            if self.sync {
                                self.share(self.active);
                            }
                        }
                    });
                });
            });
        egui::CentralPanel::default().frame(Frame::new().fill(theme::bg()).inner_margin(GAP)).show(ui, |ui| {
            let aspects: f32 = self
                .panes
                .iter()
                .map(|p| {
                    let tex = p.tex.as_ref().or_else(|| thumbs.get(&p.id).map(|t| &t.0));
                    tex.map_or(1.5, |t| t.aspect_ratio())
                })
                .sum();
            let (rects, cols) = layout(ui.max_rect(), self.panes.len(), aspects / self.panes.len().max(1) as f32);
            self.cols = cols;
            for (i, pane_rect) in rects.into_iter().enumerate() {
                let Some(photo) = by_id.get(&self.panes[i].id).map(|&k| &photos[k]) else { continue };
                let thumb = thumbs.get(&photo.id).map(|t| &t.0);
                self.pane(ui, i, pane_rect, photo, thumb);
            }
        });
        act
    }

    /// Gives every pane the view of pane `from`.
    fn share(&mut self, from: usize) {
        if let Some(view) = self.panes.get(from).map(|p| p.view) {
            self.panes.iter_mut().for_each(|p| p.view = view);
        }
    }

    fn pane(&mut self, ui: &mut egui::Ui, i: usize, rect: Rect, photo: &Photo, thumb: Option<&TextureHandle>) {
        let ctx = ui.ctx().clone();
        let area = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.max.y - STRIP)).shrink(4.0);
        ui.painter().rect_filled(rect, theme::RADIUS, theme::panel());
        let resp = ui.interact(rect, ui.scope_id().with(("pane", i)), Sense::click_and_drag());
        if resp.clicked() || resp.drag_started() {
            self.active = i;
        }
        let pane = &mut self.panes[i];
        let tex = pane.tex.as_ref().or(thumb).cloned();
        if let Some(err) = &pane.error {
            let text = format!("This photo can't be opened.\n{err}");
            ui.painter().with_clip_rect(area).text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(13.0), theme::muted_color());
        } else if let Some(tex) = tex {
            let size = tex.resolution_vec2();
            let fit = (area.width() / size.x).min(area.height() / size.y);
            let fitted = size * fit;
            let before = pane.view;
            if resp.hovered() {
                let (wheel, pinch) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                let factor = pinch * (wheel * 0.003).exp();
                if (factor - 1.0).abs() > 1e-4 {
                    let rel = resp.hover_pos().map_or(Vec2::ZERO, |p: Pos2| p - area.center());
                    pane.view = zoom_about(pane.view, pane.view.zoom * factor, rel, fitted, area.size());
                }
                ctx.set_cursor_icon(if pane.view.zoom > 1.001 { CursorIcon::Grab } else { CursorIcon::ZoomIn });
            }
            if resp.double_clicked() {
                let rel = resp.interact_pointer_pos().map_or(Vec2::ZERO, |p| p - area.center());
                pane.view = if pane.view.zoom > 1.01 { FIT } else { zoom_about(pane.view, (1.0 / fit).max(2.0), rel, fitted, area.size()) };
            }
            if pane.view.zoom > 1.001 && resp.dragged_by(egui::PointerButton::Primary) {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let pan = pan_of(pane.view, fitted, area.size()) + resp.drag_delta();
                pane.view = view_at(pane.view, pane.view.zoom, pan, fitted, area.size());
            }
            let shown = Rect::from_center_size(area.center() + pan_of(pane.view, fitted, area.size()), fitted * pane.view.zoom);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().with_clip_rect(area).image(tex.id(), shown, uv, Color32::WHITE);
            if pane.view != before {
                if self.sync {
                    self.share(i);
                }
                ctx.request_repaint(); // the panes already drawn follow
            }
        }
        let pane = &self.panes[i];
        if pane.tex.is_none() && pane.error.is_none() {
            ui.put(Rect::from_min_size(area.right_top() - vec2(24.0, 0.0), vec2(20.0, 20.0)), egui::Spinner::new());
        }
        caption(ui, Rect::from_min_max(pos2(rect.min.x + 10.0, rect.max.y - STRIP), rect.max - vec2(10.0, 0.0)), photo, pane.size);
        if i == self.active {
            ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
        }
    }
}

/// Name on the first line; label, rating, star, size and megapixels on the second.
fn caption(ui: &egui::Ui, rect: Rect, photo: &Photo, size: [u32; 2]) {
    let p = ui.painter().with_clip_rect(rect);
    let top = rect.min.y + 13.0;
    p.text(pos2(rect.min.x, top), Align2::LEFT_CENTER, &photo.name, FontId::proportional(13.5), theme::text());
    let y = top + 19.0;
    let mut x = rect.min.x;
    if let Some(&c) = theme::label_colors().get(usize::from(photo.label).wrapping_sub(1)) {
        p.circle_filled(pos2(x + 5.0, y), 5.0, c);
        x += 18.0;
    }
    for i in 0..5u8 {
        let color = if i < photo.rating { theme::text() } else { theme::press() };
        p.circle_filled(pos2(x + 4.0, y), 3.5, color);
        x += 11.0;
    }
    if photo.star {
        icons::paint_star(&p, pos2(x + 9.0, y), 6.0, theme::accent());
        x += 18.0;
    }
    let mut details = info::pretty_bytes(photo.size.max(0) as u64);
    if size[0] > 0 {
        let mp = f64::from(size[0]) * f64::from(size[1]) / 1e6;
        details = format!("{} × {}  ·  {mp:.1} MP  ·  {details}", size[0], size[1]);
    }
    p.text(pos2(x + 8.0, y), Align2::LEFT_CENTER, details, FontId::proportional(12.0), theme::muted_color());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 0.01
    }

    fn fitted(image: Vec2, area: Vec2) -> Vec2 {
        image * (area.x / image.x).min(area.y / image.y)
    }

    #[test]
    fn two_to_four_can_be_compared() {
        assert_eq!((0..7).filter(|&n| can_compare(n)).collect::<Vec<_>>(), [2, 3, 4]);
    }

    #[test]
    fn zoom_about_a_point_keeps_it_there_and_maps_to_other_panes() {
        let area = vec2(600.0, 400.0);
        let a = fitted(vec2(6000.0, 4000.0), area);
        let rel = vec2(120.0, -60.0);
        let view = zoom_about(FIT, 4.0, rel, a, area);
        // The picture point under the pointer is the same before and after.
        let point = |v: View| (rel - pan_of(v, a, area)) / (a * v.zoom) + vec2(0.5, 0.5);
        assert!(near(point(FIT), point(view)));
        // Round trip: the pan read back gives the same view.
        assert!(near(view_at(view, view.zoom, pan_of(view, a, area), a, area).center, view.center));
        // Another size and aspect: the same relative point is in the middle.
        for image in [vec2(4000.0, 3000.0), vec2(1000.0, 1500.0)] {
            let b = fitted(image, area);
            let pan = pan_of(view, b, area);
            let lim = limit(b * view.zoom, area);
            let middle = vec2(0.5, 0.5) - pan / (b * view.zoom);
            if pan.x.abs() < lim.x {
                assert!((middle.x - view.center.x).abs() < 1e-4);
            }
            assert!((middle.y - view.center.y).abs() < 1e-4);
        }
    }

    #[test]
    fn a_pane_without_room_keeps_the_others_position_and_zooming_out_fits() {
        let area = vec2(600.0, 400.0);
        let portrait = fitted(vec2(1000.0, 1500.0), area);
        let old = View { zoom: 2.0, center: vec2(0.3, 0.5) };
        let new = view_at(old, 2.0, vec2(50.0, 40.0), portrait, area);
        assert_eq!(new.center.x, 0.3); // 533 wide inside 600: nothing to move
        assert!(new.center.y < 0.5);
        assert_eq!(zoom_about(new, 0.2, vec2(10.0, 10.0), portrait, area), FIT);
    }

    #[test]
    fn panes_are_equal_inside_and_apart() {
        for size in [vec2(1400.0, 800.0), vec2(700.0, 1000.0), vec2(900.0, 600.0)] {
            let area = Rect::from_min_size(pos2(10.0, 20.0), size);
            for n in 2..=4 {
                for aspect in [1.5, 1.0, 0.67] {
                    let (panes, cols) = layout(area, n, aspect);
                    assert_eq!(panes.len(), n);
                    assert!(cols >= 1 && cols <= n);
                    for (i, a) in panes.iter().enumerate() {
                        assert!(area.expand(0.01).contains_rect(*a));
                        assert!(near(a.size(), panes[0].size()));
                        assert!(a.height() > STRIP);
                        for b in &panes[i + 1..] {
                            assert!(!a.intersects(*b));
                        }
                    }
                }
            }
        }
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 700.0));
        assert_eq!(layout(wide, 2, 1.5).1, 2);
        assert_eq!(layout(wide, 4, 1.5).1, 2);
    }
}
