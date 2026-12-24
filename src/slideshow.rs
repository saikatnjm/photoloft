//! Full-screen slideshow: crossfades between photos, preloads the next one on a thread so no
//! spinner ever shows between slides, and sleeps (no repaints) while paused or between slides.
use crate::icons::{self, Icon};
use crate::library::Photo;
use crate::{formats, theme};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CursorIcon, FontId, Frame, Key, Margin, Rect, RichText, TextureHandle,
    TextureOptions,
};
use image::imageops::FilterType;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Seconds the controls stay up after the mouse last moved, and how long they take to fade.
const OVERLAY_SHOW: f32 = 2.0;
const OVERLAY_FADE: f32 = 0.4;
/// Crossfade length in seconds.
const FADE: f32 = 0.6;

/// 1.0 while the mouse has moved recently, fading to 0.0; schedules the repaints it needs.
pub fn overlay_alpha(ctx: &egui::Context, last_move: Instant) -> f32 {
    let idle = last_move.elapsed().as_secs_f32();
    if idle < OVERLAY_SHOW {
        ctx.request_repaint_after(Duration::from_secs_f32(OVERLAY_SHOW - idle));
        1.0
    } else if idle < OVERLAY_SHOW + OVERLAY_FADE {
        ctx.request_repaint();
        1.0 - (idle - OVERLAY_SHOW) / OVERLAY_FADE
    } else {
        0.0
    }
}

/// True when the pointer moved or clicked this frame.
pub fn pointer_active(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed())
}

/// Draws `tex` centred and fitted inside `rect`.
fn draw_fit(painter: &egui::Painter, rect: Rect, tex: &TextureHandle, alpha: f32) {
    let size = tex.resolution_vec2();
    let fit = (rect.width() / size.x).min(rect.height() / size.y);
    let r = Rect::from_center_size(rect.center(), size * fit);
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), r, full, Color32::WHITE.gamma_multiply(alpha));
}

/// One loaded slide; `tex` is `None` when the file could not be read (it is skipped quickly).
struct Slide {
    tex: Option<TextureHandle>,
}

pub struct Slideshow {
    ids: Vec<i64>,
    /// The slide on screen, and the one we are heading for (they differ while loading / fading).
    shown: usize,
    target: usize,
    secs: f32,
    paused: bool,
    cur: Option<Slide>,
    prev: Option<Slide>,
    ready: Option<(usize, Slide)>,
    loading: Option<(usize, Receiver<Option<ColorImage>>)>,
    /// When the next slide is due (None while paused) and how long was left when paused.
    deadline: Option<Instant>,
    remaining: Duration,
    fade: Option<Instant>,
    last_move: Instant,
    /// Whether the window was already fullscreen when the show began.
    pub was_fullscreen: bool,
}

impl Slideshow {
    pub fn new(ids: Vec<i64>, start: usize, was_fullscreen: bool) -> Self {
        let start = start.min(ids.len().saturating_sub(1));
        Self {
            ids,
            shown: start,
            target: start,
            secs: 4.0,
            paused: false,
            cur: None,
            prev: None,
            ready: None,
            loading: None,
            deadline: None,
            remaining: Duration::from_secs(4),
            fade: None,
            last_move: Instant::now(),
            was_fullscreen,
        }
    }

    fn step(&mut self, d: isize, now: Instant) {
        let n = self.ids.len() as isize;
        self.target = (self.target as isize + d).rem_euclid(n) as usize;
        // The old timer is void. It restarts when the new slide shows, or now if we are back
        // on the slide already showing.
        self.remaining = Duration::from_secs_f32(self.secs);
        let back = self.cur.is_some() && self.target == self.shown;
        self.deadline = (back && !self.paused && n > 1).then(|| now + self.remaining);
    }

    fn set_secs(&mut self, secs: f32, now: Instant) {
        self.secs = secs;
        self.remaining = Duration::from_secs_f32(secs);
        if self.deadline.is_some() {
            self.deadline = Some(now + self.remaining);
        }
    }

    fn toggle_pause(&mut self, now: Instant) {
        if self.paused {
            self.paused = false;
            self.deadline = (self.ids.len() > 1).then(|| now + self.remaining);
        } else {
            self.paused = true;
            self.remaining = self.deadline.map_or(Duration::from_secs_f32(self.secs), |d| d.saturating_duration_since(now));
            self.deadline = None;
        }
    }

    /// Reads and edits photo `idx` on a thread, scaled down to the screen.
    fn load(&mut self, ctx: &egui::Context, idx: usize, photos: &[Photo], by_id: &HashMap<i64, usize>) {
        let photo = by_id.get(&self.ids[idx]).map(|&i| (photos[i].path.clone(), photos[i].edits.clone()));
        let screen = ctx.content_rect().size() * ctx.pixels_per_point();
        let (w, h) = (screen.x.max(1.0) as u32, screen.y.max(1.0) as u32);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let image = photo.and_then(|(path, edits)| {
                let img = formats::open(&path).ok()?;
                let img = if img.width() > w || img.height() > h { img.resize(w, h, FilterType::Triangle) } else { img };
                let img = edits.apply(img.to_rgba8());
                let size = [img.width() as usize, img.height() as usize];
                Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
            });
            let _ = tx.send(image);
            ctx.request_repaint();
        });
        self.loading = Some((idx, rx));
    }

    /// Runs one frame of the show. Returns true when it should stop.
    pub fn ui(&mut self, ui: &mut egui::Ui, photos: &[Photo], by_id: &HashMap<i64, usize>) -> bool {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let mut stop = false;
        if pointer_active(&ctx) {
            self.last_move = now;
        }
        let (esc, space, left, right) = ctx.input(|i| {
            (i.key_pressed(Key::Escape), i.key_pressed(Key::Space), i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight))
        });
        stop |= esc;
        if space {
            self.toggle_pause(now);
        }
        if left {
            self.step(-1, now);
        }
        if right {
            self.step(1, now);
        }

        // Take in a finished preload.
        if let Some((idx, rx)) = self.loading.take() {
            match rx.try_recv() {
                Ok(img) => {
                    let tex = img.map(|i| ctx.load_texture("slide", i, TextureOptions::LINEAR));
                    self.ready = Some((idx, Slide { tex }));
                }
                Err(TryRecvError::Empty) => self.loading = Some((idx, rx)),
                Err(TryRecvError::Disconnected) => self.ready = Some((idx, Slide { tex: None })),
            }
        }

        // Switch to the target as soon as it is ready; otherwise move on when the timer is up.
        if self.cur.is_none() || self.target != self.shown {
            if self.ready.as_ref().is_some_and(|(i, _)| *i == self.target) {
                if let Some((_, slide)) = self.ready.take() {
                    let secs = if slide.tex.is_some() { self.secs } else { 0.4 };
                    self.prev = self.cur.take();
                    self.fade = self.prev.is_some().then_some(now);
                    self.cur = Some(slide);
                    self.shown = self.target;
                    self.remaining = Duration::from_secs_f32(secs);
                    self.deadline = (!self.paused && self.ids.len() > 1).then(|| now + self.remaining);
                }
            }
        } else if self.ids.len() > 1 && self.deadline.is_some_and(|d| now >= d) {
            self.step(1, now);
            ctx.request_repaint(); // the next slide may be ready already: show it now, not on the next input
        }

        // Keep the slide we need next on its way. One decode at a time: while one runs, further
        // steps only move the target, and the latest one is loaded when it finishes.
        let want = if self.cur.is_none() || self.target != self.shown { self.target } else { (self.shown + 1) % self.ids.len() };
        let have = self.ready.as_ref().is_some_and(|(i, _)| *i == want);
        if !have && self.loading.is_none() && !(want == self.shown && self.cur.is_some()) {
            self.load(&ctx, want, photos, by_id);
        }

        // Draw.
        let mut alpha_in = 1.0;
        if let Some(t0) = self.fade {
            let t = (now.duration_since(t0).as_secs_f32() / FADE).min(1.0);
            alpha_in = t * t * (3.0 - 2.0 * t);
            if t >= 1.0 {
                self.fade = None;
                self.prev = None;
            } else {
                ctx.request_repaint();
            }
        }
        let overlay = overlay_alpha(&ctx, self.last_move);
        egui::CentralPanel::default().frame(Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter();
            if let Some(tex) = self.prev.as_ref().and_then(|s| s.tex.as_ref()) {
                draw_fit(painter, rect, tex, 1.0 - alpha_in);
            }
            match self.cur.as_ref().and_then(|s| s.tex.as_ref()) {
                Some(tex) => draw_fit(painter, rect, tex, alpha_in),
                None if self.cur.is_none() => {
                    painter.text(rect.center(), Align2::CENTER_CENTER, "Loading…", FontId::proportional(15.0), theme::muted_color());
                }
                None => {
                    painter.text(rect.center(), Align2::CENTER_CENTER, "This photo can't be opened.", FontId::proportional(15.0), theme::muted_color());
                }
            }
            if self.paused && overlay == 0.0 {
                painter.text(rect.right_top() + vec2(-16.0, 16.0), Align2::RIGHT_TOP, "Paused", FontId::proportional(13.0), theme::muted_color());
            }
        });
        if overlay > 0.0 {
            stop |= self.controls(&ctx, overlay, now);
        } else {
            ctx.set_cursor_icon(CursorIcon::None);
        }
        // Sleep until the next slide is due (nothing is scheduled while paused, or while a slide
        // is loading: its thread wakes us).
        if let Some(d) = self.deadline.filter(|_| self.fade.is_none() && self.target == self.shown) {
            ctx.request_repaint_after(d.saturating_duration_since(now));
        }
        stop
    }

    /// The auto-hiding control strip. Returns true for "Exit".
    fn controls(&mut self, ctx: &egui::Context, alpha: f32, now: Instant) -> bool {
        let mut exit = false;
        let (mut prev, mut next, mut pause) = (false, false, false);
        let mut secs = self.secs;
        let area = egui::Area::new(egui::Id::NULL.with("slideshow_controls"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -28.0))
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                Frame::new().fill(Color32::from_black_alpha(190)).corner_radius(theme::PILL).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::S1;
                        prev = icons::icon_button(ui, Icon::ChevronLeft, "Previous (Left arrow key)").clicked();
                        let (icon, tip) = if self.paused { (Icon::Play, "Play (Space)") } else { (Icon::Pause, "Pause (Space)") };
                        pause = icons::icon_button(ui, icon, tip).clicked();
                        next = icons::icon_button(ui, Icon::ChevronRight, "Next (Right arrow key)").clicked();
                        ui.add_space(theme::S1);
                        ui.label(RichText::new(format!("{} of {}", self.shown + 1, self.ids.len())).size(12.5).color(theme::muted_color()));
                        ui.add_space(theme::S1);
                        icons::toolbar_separator(ui);
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, icons::HIT), egui::Sense::hover());
                        icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(15.0, 15.0)), Icon::Timer, theme::muted_color());
                        for s in [3.0, 5.0, 8.0] {
                            let kind = if self.secs == s { icons::Kind::Toggled } else { icons::Kind::Ghost };
                            if icons::button(ui, None, &format!("{s} s"), kind).on_hover_text(format!("{s} seconds per photo")).clicked() {
                                secs = s;
                            }
                        }
                        icons::toolbar_separator(ui);
                        exit = icons::icon_button(ui, Icon::Close, "Exit slideshow (Esc)").clicked();
                    });
                });
            });
        if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| area.response.rect.contains(p)) {
            self.last_move = now; // keep the strip up while the mouse rests on it
        }
        if prev {
            self.step(-1, now);
        }
        if next {
            self.step(1, now);
        }
        if prev || next {
            ctx.request_repaint(); // the load starts on the next frame
        }
        if pause {
            self.toggle_pause(now);
        }
        if secs != self.secs {
            self.set_secs(secs, now);
        }
        exit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manual_step_drops_the_old_timer() {
        let now = Instant::now();
        let mut s = Slideshow::new(vec![1, 2, 3], 0, false);
        s.cur = Some(Slide { tex: None });
        s.deadline = Some(now);
        s.step(1, now);
        assert_eq!((s.target, s.deadline), (1, None));
        s.step(-1, now); // back before it loaded: the show must not stall
        assert_eq!(s.deadline, Some(now + Duration::from_secs(4)));
    }

    #[test]
    fn a_single_photo_has_no_timer() {
        let now = Instant::now();
        let mut s = Slideshow::new(vec![1], 0, false);
        s.toggle_pause(now);
        s.toggle_pause(now);
        assert_eq!(s.deadline, None);
    }
}
