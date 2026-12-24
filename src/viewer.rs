//! The photo viewer with Picasa's "Basic fixes" panel. Decoding and editing run on threads;
//! the window shows the thumbnail until the full picture is ready.
use crate::edits::{clean_crop, rotate_rect, unrotate_rect, Edits, Tone};
use crate::library::{pretty_date, Photo};
use crate::icons::{self, Icon};
use crate::loupe::Loupe;
use crate::{formats, slideshow, theme};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, CursorIcon, FontId, Frame, Key, Layout, Margin,
    Pos2, Rect, RichText, Sense, Slider, Stroke, StrokeKind, TextureHandle, TextureOptions,
};
use image::{imageops::FilterType, RgbaImage};
use std::path::PathBuf;
use std::time::Instant;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Longest side of the picture kept for the screen (edits are re-run on this, not the original).
pub const PREVIEW: u32 = 2400;

/// A picture on its way: its pixels and the file's own size.
pub type Decoding = Receiver<Result<(RgbaImage, [u32; 2]), String>>;

/// Decodes on the one decoder thread: shrunk to `longest` if given, with `edits` applied.
pub fn decode(path: PathBuf, edits: Edits, longest: Option<u32>, ctx: &egui::Context) -> Decoding {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    DECODER.run(move || {
        let result = formats::open(&path).map(|img| {
            let size = [img.width(), img.height()];
            let img = match longest {
                Some(max) if img.width().max(img.height()) > max => img.resize(max, max, FilterType::Triangle),
                _ => img,
            };
            (edits.apply(img.into_rgba8()), size)
        });
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

type Job = Box<dyn FnOnce() + Send>;

/// Runs at most one job at a time on a thread; a newer job replaces the one still waiting.
/// Holds (thread running, waiting job).
struct Latest(Mutex<(bool, Option<Job>)>);

impl Latest {
    const fn new() -> Self {
        Self(Mutex::new((false, None)))
    }

    fn run(&'static self, job: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap();
        state.1 = Some(Box::new(job));
        if std::mem::replace(&mut state.0, true) {
            return;
        }
        std::thread::spawn(move || loop {
            let job = {
                let mut state = self.0.lock().unwrap();
                let job = state.1.take();
                state.0 = job.is_some();
                job
            };
            let Some(job) = job else { break };
            // A decoder that panics must not stop the ones after it.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        });
    }
}

/// Full-size decodes for the viewer: holding an arrow key must not pile them up.
static DECODER: Latest = Latest::new();

pub enum Action {
    None,
    Close,
    Prev,
    Next,
    Star,
    Export,
    /// Toggle real window fullscreen.
    Fullscreen,
    Slideshow,
    /// Move this photo to the Trash (same as the Delete key).
    Trash,
    /// New edits; `commit`: save them (false while a slider is still being dragged).
    Edit(Edits, bool),
}

struct Crop {
    start: Option<Pos2>,
    /// The chosen area on the rotated, uncropped picture (0..1).
    rect: Option<[f32; 4]>,
}

pub struct Viewer {
    pub id: i64,
    base: Option<Arc<RgbaImage>>,
    load_rx: Option<Decoding>,
    path: PathBuf,
    render_rx: Option<Receiver<(Edits, RgbaImage, ColorImage)>>,
    shown: Option<Edits>,
    tex: Option<TextureHandle>,
    error: Option<String>,
    crop: Option<Crop>,
    /// 1.0 fits the window; more is zoomed in (mouse wheel, pinch, double-click).
    zoom: f32,
    /// How far the zoomed photo is moved from the centre, in points.
    pan: egui::Vec2,
    /// When the mouse last moved (fullscreen shows its controls for a moment after).
    pub last_move: Instant,
    /// The loupe is switched on (L or the toolbar); holding Z or the middle button shows it too.
    pub loupe_on: bool,
    loupe: Loupe,
    /// The edited picture as shown, at preview size.
    preview: Option<(Edits, Arc<RgbaImage>)>,
    /// The same at full size, decoded the first time the loupe is used.
    full: Option<(Edits, Arc<RgbaImage>)>,
    full_rx: Option<(Edits, Decoding)>,
    full_failed: bool,
}

impl Viewer {
    /// Mouse wheel or pinch zooms around the pointer, dragging pans, double-click toggles fit / 100%.
    fn zoom_and_pan(&mut self, ui: &mut egui::Ui, area: Rect, fitted: egui::Vec2, fit: f32) {
        let ctx = ui.ctx().clone();
        let resp = ui.interact(area, ui.scope_id().with("zoom"), Sense::click_and_drag());
        let pointer = resp.hover_pos();
        let zoom_at = |v: &mut Viewer, new: f32, at: Option<Pos2>| {
            let new = new.clamp(1.0, 8.0);
            if let Some(p) = at {
                let rel = p - (area.center() + v.pan);
                v.pan += rel - rel * (new / v.zoom);
            }
            v.zoom = new;
        };
        if resp.hovered() {
            let (wheel, pinch) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (wheel * 0.003).exp();
            if (factor - 1.0).abs() > 1e-4 {
                zoom_at(self, self.zoom * factor, pointer);
            }
        }
        if resp.double_clicked() {
            if self.zoom > 1.01 {
                self.zoom = 1.0;
                self.pan = egui::Vec2::ZERO;
            } else {
                // 100% of the preview, or at least twice the fitted size.
                zoom_at(self, (1.0 / fit).max(2.0), pointer);
            }
        }
        if self.zoom <= 1.001 && resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::ZoomIn);
        }
        if self.zoom > 1.001 {
            if resp.dragged_by(egui::PointerButton::Primary) {
                self.pan += resp.drag_delta();
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            } else if resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
        }
        // Keep the photo covering the window: no panning off into empty space.
        let shown = fitted * self.zoom;
        let lim = ((shown - area.size()) / 2.0).max(egui::Vec2::ZERO);
        self.pan = self.pan.clamp(-lim, lim);
        if self.zoom <= 1.001 {
            self.zoom = 1.0;
            self.pan = egui::Vec2::ZERO;
        }
    }

    /// Fullscreen: previous / next / exit that appear when the mouse moves and fade after ~2 s.
    fn fullscreen_controls(&mut self, ctx: &egui::Context, pos: Option<usize>, total: usize, act: &mut Action) {
        let alpha = slideshow::overlay_alpha(ctx, self.last_move);
        if alpha == 0.0 {
            ctx.set_cursor_icon(CursorIcon::None);
            return;
        }
        let area = egui::Area::new(egui::Id::NULL.with("viewer_fs_controls"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -28.0))
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                Frame::new().fill(Color32::from_black_alpha(190)).corner_radius(theme::PILL).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::S1;
                        let prev = ui.add_enabled_ui(pos.is_some_and(|p| p > 0), |ui| icons::icon_button(ui, Icon::ChevronLeft, "Previous photo (Left arrow key)"));
                        if prev.inner.clicked() {
                            *act = Action::Prev;
                        }
                        if let Some(p) = pos {
                            ui.add_space(theme::S1);
                            ui.label(RichText::new(format!("{} of {}", p + 1, total)).size(12.5).color(theme::muted_color()));
                            ui.add_space(theme::S1);
                        }
                        let next = ui.add_enabled_ui(pos.is_some_and(|p| p + 1 < total), |ui| icons::icon_button(ui, Icon::ChevronRight, "Next photo (Right arrow key)"));
                        if next.inner.clicked() {
                            *act = Action::Next;
                        }
                        icons::toolbar_separator(ui);
                        if icons::icon_button(ui, Icon::FullscreenExit, "Exit fullscreen (Esc)").clicked() {
                            *act = Action::Fullscreen;
                        }
                    });
                });
            });
        if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| area.response.rect.contains(p)) {
            self.last_move = Instant::now(); // stays up while the mouse rests on it
        }
    }

    pub fn open(id: i64, path: PathBuf, ctx: &egui::Context) -> Self {
        let rx = decode(path.clone(), Edits::default(), Some(PREVIEW), ctx);
        Self {
            id,
            base: None,
            load_rx: Some(rx),
            path,
            render_rx: None,
            shown: None,
            tex: None,
            error: None,
            crop: None,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            last_move: Instant::now(),
            loupe_on: false,
            loupe: Loupe::default(),
            preview: None,
            full: None,
            full_rx: None,
            full_failed: false,
        }
    }

    /// The loupe, when asked for and the pointer is over the photo (drawn at `r` inside `area`).
    fn show_loupe(&mut self, ctx: &egui::Context, r: Rect, area: Rect, want: &Edits) {
        let typing = ctx.memory(|m| m.focused().is_some());
        let held = ctx.input(|i| {
            (!typing && i.key_down(Key::Z) && !i.modifiers.command && !i.modifiers.ctrl) || i.pointer.button_down(egui::PointerButton::Middle)
        });
        if !(held || self.loupe_on) || self.crop.is_some() {
            return;
        }
        let Some(at) = ctx.input(|i| i.pointer.hover_pos()).filter(|p| r.intersect(area).contains(*p)) else { return };
        // Not over the fullscreen controls or a menu.
        if ctx.layer_id_at(at).is_some_and(|l| l.order != egui::Order::Background) {
            return;
        }
        if self.full.as_ref().is_some_and(|f| &f.0 != want) {
            self.full = None;
        }
        // A preview smaller than the limit is the whole picture already.
        let shrunk = self.base.as_ref().is_some_and(|b| b.width().max(b.height()) >= PREVIEW);
        if shrunk && self.full.is_none() && self.full_rx.is_none() && !self.full_failed {
            self.full_rx = Some((want.clone(), decode(self.path.clone(), want.clone(), None, ctx)));
        }
        let preview = self.preview.as_ref().filter(|p| &p.0 == want);
        if let Some((_, img)) = self.full.as_ref().or(preview) {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            self.loupe.paint(ctx, img, r, at);
        }
    }

    /// What should be on screen: while cropping, the whole picture (with the other edits).
    fn wanted(&self, edits: &Edits) -> Edits {
        let mut e = edits.clone();
        if self.crop.is_some() {
            e.crop = None;
        }
        e
    }

    /// Takes in finished work and starts the next render if the edits changed.
    /// The full picture is on screen with its edits.
    pub fn settled(&self) -> bool {
        (self.shown.is_some() || self.error.is_some()) && self.render_rx.is_none() && self.load_rx.is_none()
    }

    pub fn poll(&mut self, ctx: &egui::Context, edits: &Edits) {
        if let Some(rx) = &self.load_rx {
            match rx.try_recv() {
                Ok(Ok((img, _))) => {
                    self.base = Some(Arc::new(img));
                    self.load_rx = None;
                }
                Ok(Err(e)) => {
                    self.error = Some(e);
                    self.load_rx = None;
                }
                Err(TryRecvError::Disconnected) => self.load_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((e, rx)) = &self.full_rx {
            match rx.try_recv() {
                Ok(Ok((img, _))) => {
                    self.full = Some((e.clone(), Arc::new(img)));
                    self.full_rx = None;
                }
                Err(TryRecvError::Empty) => {}
                _ => {
                    self.full_failed = true;
                    self.full_rx = None;
                }
            }
        }
        if let Some(rx) = &self.render_rx {
            match rx.try_recv() {
                Ok((e, pixels, img)) => {
                    self.preview = Some((e.clone(), Arc::new(pixels)));
                    self.tex = Some(ctx.load_texture("viewer", img, TextureOptions::LINEAR));
                    self.shown = Some(e);
                    self.render_rx = None;
                }
                Err(TryRecvError::Disconnected) => self.render_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let want = self.wanted(edits);
        if self.render_rx.is_none() && self.shown.as_ref() != Some(&want) {
            if let Some(base) = &self.base {
                let (tx, rx) = channel();
                let (base, ctx) = (base.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let img = want.apply((*base).clone());
                    let size = [img.width() as usize, img.height() as usize];
                    let texture = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let _ = tx.send((want, img, texture));
                    ctx.request_repaint();
                });
                self.render_rx = Some(rx);
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        photo: &Photo,
        thumb: Option<&TextureHandle>,
        pos: Option<usize>,
        total: usize,
        fullscreen: bool,
    ) -> Action {
        let mut act = Action::None;
        let ctx = ui.ctx().clone();
        if ctx.memory(|m| m.focused().is_none()) {
            let cropping = self.crop.is_some();
            let (esc, left, right, f) = ctx.input(|i| {
                (i.key_pressed(Key::Escape), i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight), i.key_pressed(Key::F) && i.modifiers.is_none())
            });
            if esc {
                if cropping {
                    self.crop = None;
                } else if fullscreen {
                    act = Action::Fullscreen; // Esc leaves fullscreen first
                } else {
                    act = Action::Close;
                }
            }
            if f && !cropping {
                act = Action::Fullscreen;
            }
            if ctx.input(|i| i.key_pressed(Key::L) && i.modifiers.is_none()) {
                self.loupe_on = !self.loupe_on;
            }
            if !cropping && left {
                act = Action::Prev;
            }
            if !cropping && right {
                act = Action::Next;
            }
        }

        if slideshow::pointer_active(&ctx) {
            self.last_move = Instant::now();
        }
        let mut e = photo.edits.clone();
        let mut changed = false;
        let mut commit = true;
        let cropping = self.crop.is_some();
        // Top bar: back and name on the left; photo actions, then previous / next on the right.
        if !fullscreen {
            egui::Panel::top("viewer_top")
                .frame(Frame::new().fill(theme::panel()).inner_margin(theme::BAR_MARGIN))
                .show(ui, |ui| {
                    let compact = ui.available_width() < 1000.0;
                    ui.horizontal(|ui| {
                        if icons::icon_button(ui, Icon::ArrowLeft, "Back to library (Esc)").clicked() {
                            act = Action::Close;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let has_next = pos.is_some_and(|p| p + 1 < total);
                            let has_prev = pos.is_some_and(|p| p > 0);
                            if ui.add_enabled_ui(has_next, |ui| icons::icon_button(ui, Icon::ChevronRight, "Next photo (Right arrow key)")).inner.clicked() {
                                act = Action::Next;
                            }
                            if let Some(p) = pos {
                                ui.label(theme::muted(format!("{} of {}", p + 1, total)));
                            }
                            if ui.add_enabled_ui(has_prev, |ui| icons::icon_button(ui, Icon::ChevronLeft, "Previous photo (Left arrow key)")).inner.clicked() {
                                act = Action::Prev;
                            }
                            icons::toolbar_separator(ui);
                            let k = icons::Kind::Secondary;
                            if icons::adaptive_button(ui, Icon::Trash, "Trash", "Move to Trash (Delete) · Undo with Ctrl+Z", compact, k).clicked() {
                                act = Action::Trash;
                            }
                            let export_tip = "Save the edited photo to Pictures/Photoloft Exports";
                            if icons::adaptive_button(ui, Icon::Export, "Export", export_tip, compact, icons::Kind::Primary).clicked() {
                                act = Action::Export;
                            }
                            if icons::adaptive_button(ui, Icon::Play, "Slideshow", "Play these photos full screen", compact, k).clicked() {
                                act = Action::Slideshow;
                            }
                            icons::toolbar_separator(ui);
                            if icons::icon_button(ui, Icon::FullscreenEnter, "Fullscreen: photo only (F)").clicked() {
                                act = Action::Fullscreen;
                            }
                            ui.add_enabled_ui(!cropping, |ui| {
                                if icons::icon_button(ui, Icon::RotateRight, "Rotate right").clicked() {
                                    e.rot = (e.rot + 1) % 4;
                                    changed = true;
                                }
                                if icons::icon_button(ui, Icon::RotateLeft, "Rotate left").clicked() {
                                    e.rot = (e.rot + 3) % 4;
                                    changed = true;
                                }
                            });
                            let tip = "Loupe: magnify under the pointer (L, or hold Z or the middle button)";
                            if icons::icon_toggle(ui, Icon::Loupe, self.loupe_on, tip).clicked() {
                                self.loupe_on = !self.loupe_on;
                            }
                            let (star_icon, star_tip) = if photo.star {
                                (Icon::StarFilled, "Starred: click to remove the star (S)")
                            } else {
                                (Icon::Star, "Star your favourites (S)")
                            };
                            if icons::icon_toggle(ui, star_icon, photo.star, star_tip).clicked() {
                                act = Action::Star;
                            }
                            // The name takes what is left, cut short with "…" if needed.
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add_space(theme::S1);
                                ui.add(egui::Label::new(RichText::new(&photo.name).size(14.0).strong()).truncate())
                                    .on_hover_text(&photo.name);
                                ui.add(egui::Label::new(theme::muted(pretty_date(&photo.taken))).truncate());
                            });
                        });
                    });
                });
        }

        if !fullscreen {
            egui::Panel::right("viewer_fixes")
                .resizable(false)
                .exact_size(236.0)
                .frame(Frame::new().fill(theme::panel()).inner_margin(Margin { left: 16, right: 16, top: 16, bottom: 16 }))
                .show(ui, |ui| {
                    ui.label(RichText::new("Basic fixes").size(17.0).strong());
                    ui.add_space(theme::S3);
                    let full = ui.available_width();
                    ui.add_enabled_ui(!cropping, |ui| {
                        let kind = if e.auto { icons::Kind::Toggled } else { icons::Kind::Secondary };
                        let lucky = icons::button_sized(ui, Some(Icon::Sparkle), "I'm Feeling Lucky", kind, full)
                            .on_hover_text("One click: fixes brightness, contrast and colour");
                        if lucky.clicked() {
                            e.auto = !e.auto;
                            changed = true;
                        }
                    });

                    ui.add_space(theme::S2);
                    let (mut start_crop, mut apply_crop, mut cancel_crop) = (false, false, false);
                    match &self.crop {
                        None => {
                            ui.horizontal(|ui| {
                                let w = if e.crop.is_some() { (full - theme::S2) / 2.0 } else { full };
                                start_crop = icons::button_sized(ui, Some(Icon::Crop), "Crop", icons::Kind::Secondary, w).clicked();
                                if e.crop.is_some()
                                    && icons::button_sized(ui, Some(Icon::Close), "Uncrop", icons::Kind::Secondary, w)
                                        .on_hover_text("Remove the crop")
                                        .clicked()
                                {
                                    e.crop = None;
                                    changed = true;
                                }
                            });
                        }
                        Some(c) => {
                            ui.label(theme::muted("Drag on the photo to pick the part to keep."));
                            ui.add_space(theme::S1);
                            ui.horizontal(|ui| {
                                let w = (full - theme::S2) / 2.0;
                                cancel_crop = icons::button_sized(ui, None, "Cancel", icons::Kind::Secondary, w).on_hover_text("Esc").clicked();
                                apply_crop = ui
                                    .add_enabled_ui(c.rect.is_some(), |ui| icons::button_sized(ui, Some(Icon::Check), "Apply", icons::Kind::Toggled, w))
                                    .inner
                                    .clicked();
                            });
                        }
                    }
                    if start_crop {
                        self.crop = Some(Crop { start: None, rect: e.crop.map(|c| rotate_rect(c, e.rot)) });
                    }
                    if apply_crop {
                        if let Some(r) = self.crop.as_ref().and_then(|c| c.rect) {
                            e.crop = Some(clean_crop(unrotate_rect(r, e.rot)));
                            changed = true;
                        }
                        self.crop = None;
                    }
                    if cancel_crop {
                        self.crop = None;
                    }

                    ui.add_space(theme::S4);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        icons::paint(ui.painter(), r, Icon::Sun, theme::muted_color());
                        ui.label(theme::section("Fill light"));
                    });
                    ui.spacing_mut().slider_width = ui.available_width();
                    ui.spacing_mut().interact_size.y = 24.0;
                    ui.visuals_mut().selection.bg_fill = theme::ACCENT_DEEP; // the slider's filled part
                    let slider = ui.add(Slider::new(&mut e.light, 0.0..=1.0).show_value(false).handle_shape(egui::style::HandleShape::Circle))
                        .on_hover_text("Brightens the shadows");
                    if slider.changed() {
                        changed = true;
                        commit = !slider.dragged();
                    }
                    if slider.drag_stopped() {
                        changed = true;
                        commit = true;
                    }

                    ui.add_space(theme::S4);
                    ui.label(theme::section("Effects"));
                    ui.add_space(theme::S1);
                    // A segmented control: three equal parts, the chosen one coral.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::S1;
                        let w = (full - theme::S1 * 2.0) / 3.0;
                        for (tone, label, tip) in [(Tone::Color, "Colour", "Colour"), (Tone::Bw, "B & W", "Black & white"), (Tone::Sepia, "Sepia", "Sepia")] {
                            let kind = if e.tone == tone { icons::Kind::Toggled } else { icons::Kind::Secondary };
                            if icons::button_sized(ui, None, label, kind, w).on_hover_text(tip).clicked() && e.tone != tone {
                                e.tone = tone;
                                changed = true;
                            }
                        }
                    });

                    ui.add_space(theme::S4);
                    let (line, _) = ui.allocate_exact_size(vec2(full, 1.0), Sense::hover());
                    ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, theme::line()));
                    ui.add_space(theme::S3);
                    let undo = ui.add_enabled_ui(!e.is_empty(), |ui| icons::button_sized(ui, Some(Icon::Undo), "Undo all edits", icons::Kind::Secondary, full));
                    if undo.inner.clicked() {
                        e = Edits::default();
                        self.crop = None;
                        changed = true;
                    }
                    ui.add_space(theme::S3);
                    ui.label(theme::muted("Edits live in Photoloft. Your original file is never changed."));
                });
        }

        let (bg, pad) = if fullscreen { (Color32::BLACK, 0.0) } else { (theme::bg(), 18.0) };
        egui::CentralPanel::default().frame(Frame::new().fill(bg)).show(ui, |ui| {
            let mut area = ui.max_rect().shrink(pad);
            // The caption, rating and label sit quietly under the photo.
            if !fullscreen && (photo.rating > 0 || photo.label > 0 || !photo.caption.is_empty()) {
                area.max.y -= marks_line(ui, area, photo);
            }
            if let Some(err) = &self.error {
                ui.painter().text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    if formats::kind(&photo.path) == formats::Kind::Heic {
                        format!("{err}\n\nPress Esc to go back.")
                    } else {
                        format!("This photo can't be opened.\n{err}\n\nPress Esc to go back.")
                    },
                    FontId::proportional(15.0),
                    theme::muted_color(),
                );
                return;
            }
            let ready = self.shown.as_ref() == Some(&self.wanted(&photo.edits));
            let Some(tex) = self.tex.clone().or_else(|| thumb.cloned()) else {
                ui.put(Rect::from_center_size(area.center(), vec2(32.0, 32.0)), egui::Spinner::new());
                return;
            };
            let size = tex.resolution_vec2();
            let fit = (area.width() / size.x).min(area.height() / size.y);
            if self.crop.is_some() {
                // Cropping works on the whole photo.
                self.zoom = 1.0;
                self.pan = egui::Vec2::ZERO;
            } else {
                self.zoom_and_pan(ui, area, size * fit, fit);
            }
            let r = Rect::from_center_size(area.center() + self.pan, size * fit * self.zoom);
            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().with_clip_rect(area.expand2(vec2(pad, 0.0))).image(tex.id(), r, full, Color32::WHITE);
            if self.zoom > 1.001 {
                let text = format!("{:.1}×  ·  double-click to fit", self.zoom);
                let at = area.right_bottom() - vec2(8.0, 8.0);
                let g = ui.painter().layout_no_wrap(text, FontId::proportional(12.0), theme::text());
                let pill = Rect::from_min_size(at - g.size() - vec2(16.0, 8.0), g.size() + vec2(16.0, 8.0));
                ui.painter().rect_filled(pill, 999.0, Color32::from_black_alpha(150));
                ui.painter().galley(pill.min + vec2(8.0, 4.0), g, theme::text());
            }
            if !ready {
                ui.put(Rect::from_min_size(area.right_top() - vec2(28.0, 0.0), vec2(20.0, 20.0)), egui::Spinner::new());
            }

            if let Some(c) = &mut self.crop {
                let resp = ui.interact(r, ui.scope_id().with("crop"), Sense::drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
                if ready {
                    if resp.drag_started() {
                        c.start = resp.interact_pointer_pos();
                    }
                    if let (true, Some(a), Some(b)) = (resp.dragged(), c.start, resp.interact_pointer_pos()) {
                        let n = |p: Pos2| {
                            let p = r.clamp(p);
                            ((p.x - r.min.x) / r.width(), (p.y - r.min.y) / r.height())
                        };
                        let ((x0, y0), (x1, y1)) = (n(a), n(b));
                        if (x1 - x0).abs() > 0.01 && (y1 - y0).abs() > 0.01 {
                            c.rect = Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]);
                        }
                    }
                }
                if let Some([l, t, rr, b]) = c.rect {
                    let sel = Rect::from_min_max(
                        r.min + vec2(l * r.width(), t * r.height()),
                        r.min + vec2(rr * r.width(), b * r.height()),
                    );
                    let shade = Color32::from_black_alpha(150);
                    let p = ui.painter();
                    p.rect_filled(Rect::from_min_max(r.min, pos2(r.max.x, sel.min.y)), 0.0, shade);
                    p.rect_filled(Rect::from_min_max(pos2(r.min.x, sel.max.y), r.max), 0.0, shade);
                    p.rect_filled(Rect::from_min_max(pos2(r.min.x, sel.min.y), pos2(sel.min.x, sel.max.y)), 0.0, shade);
                    p.rect_filled(Rect::from_min_max(pos2(sel.max.x, sel.min.y), pos2(r.max.x, sel.max.y)), 0.0, shade);
                    p.rect_stroke(sel, 0.0, Stroke::new(2.0, theme::accent()), StrokeKind::Outside);
                }
            }
            let want = self.wanted(&photo.edits);
            self.show_loupe(&ctx, r, area, &want);
        });

        if fullscreen {
            self.fullscreen_controls(&ctx, pos, total, &mut act);
        }
        if changed {
            act = Action::Edit(e, commit);
        }
        act
    }
}

/// Draws the label dot, rating and caption centred at the bottom of `area`; returns their height.
fn marks_line(ui: &egui::Ui, area: Rect, photo: &Photo) -> f32 {
    let mut job = egui::text::LayoutJob::simple(photo.caption.clone(), FontId::proportional(13.5), theme::muted_color(), area.width() - 24.0);
    job.halign = Align::Center;
    job.wrap.max_rows = 3;
    let text = (!photo.caption.is_empty()).then(|| ui.painter().layout_job(job));
    let text_h = text.as_ref().map_or(0.0, |t| t.size().y);
    let marks = photo.rating > 0 || photo.label > 0;
    let height = text_h + if marks { 18.0 } else { 0.0 } + 10.0;
    let mut y = area.bottom() - height + 10.0;
    if marks {
        let dot = if photo.label > 0 { 18.0 } else { 0.0 };
        let mut x = area.center().x - (dot + f32::from(photo.rating) * 13.0) / 2.0;
        if let Some(&c) = theme::label_colors().get(usize::from(photo.label).wrapping_sub(1)) {
            ui.painter().circle_filled(pos2(x + 6.0, y + 7.0), 5.5, c);
            x += dot;
        }
        for i in 0..photo.rating {
            icons::paint_star(ui.painter(), pos2(x + 6.5 + f32::from(i) * 13.0, y + 7.0), 6.0, theme::text());
        }
        y += 18.0;
    }
    if let Some(t) = text {
        ui.painter().galley(pos2(area.center().x, y), t, theme::muted_color());
    }
    height
}

#[cfg(test)]
mod decoder_tests {
    use super::*;

    #[test]
    fn only_the_latest_waiting_job_runs() {
        static QUEUE: Latest = Latest::new();
        let (tx, rx) = channel();
        let (started_tx, started) = channel();
        let (release, gate) = channel::<()>();
        let first = tx.clone();
        QUEUE.run(move || {
            started_tx.send(()).unwrap();
            gate.recv().unwrap();
            first.send(1).unwrap();
        });
        started.recv().unwrap();
        for n in [2, 3] {
            let tx = tx.clone();
            QUEUE.run(move || tx.send(n).unwrap());
        }
        drop(tx);
        release.send(()).unwrap();
        assert_eq!(rx.iter().collect::<Vec<_>>(), [1, 3]);
    }
}
