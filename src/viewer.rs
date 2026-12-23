//! The photo viewer with Picasa's "Basic fixes" panel. Decoding and editing run on threads;
//! the window shows the thumbnail until the full picture is ready.
use crate::edits::{clean_crop, rotate_rect, unrotate_rect, Edits, Tone};
use crate::library::{pretty_date, Photo};
use crate::{paths, theme, thumbs::load_oriented};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, ColorImage, CursorIcon, FontId, Frame, Key, Layout, Margin,
    Pos2, Rect, RichText, Sense, Slider, Stroke, StrokeKind, TextureHandle, TextureOptions,
};
use image::codecs::jpeg::JpegEncoder;
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// Longest side of the picture kept for the screen (edits are re-run on this, not the original).
const PREVIEW: u32 = 2400;

pub enum Action {
    None,
    Close,
    Prev,
    Next,
    Star,
    Export,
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
    load_rx: Option<Receiver<Result<RgbaImage, String>>>,
    render_rx: Option<Receiver<(Edits, ColorImage)>>,
    shown: Option<Edits>,
    tex: Option<TextureHandle>,
    error: Option<String>,
    crop: Option<Crop>,
    /// 1.0 fits the window; more is zoomed in (mouse wheel, pinch, double-click).
    zoom: f32,
    /// How far the zoomed photo is moved from the centre, in points.
    pan: egui::Vec2,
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
            if resp.dragged() {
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

    pub fn open(id: i64, path: PathBuf, ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = load_oriented(&path).map_err(|e| e.to_string()).map(|img| {
                let img = if img.width().max(img.height()) > PREVIEW {
                    img.resize(PREVIEW, PREVIEW, FilterType::Triangle)
                } else {
                    img
                };
                img.to_rgba8()
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        Self { id, base: None, load_rx: Some(rx), render_rx: None, shown: None, tex: None, error: None, crop: None, zoom: 1.0, pan: egui::Vec2::ZERO }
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
                Ok(Ok(img)) => {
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
        if let Some(rx) = &self.render_rx {
            match rx.try_recv() {
                Ok((e, img)) => {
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
                    let _ = tx.send((want, ColorImage::from_rgba_unmultiplied(size, img.as_raw())));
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
    ) -> Action {
        let mut act = Action::None;
        let ctx = ui.ctx().clone();
        if ctx.memory(|m| m.focused().is_none()) {
            let cropping = self.crop.is_some();
            let (esc, left, right) =
                ctx.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
            if esc {
                if cropping {
                    self.crop = None;
                } else {
                    act = Action::Close;
                }
            }
            if !cropping && left {
                act = Action::Prev;
            }
            if !cropping && right {
                act = Action::Next;
            }
        }

        // top bar: back, name, star, previous / next
        egui::Panel::top("viewer_top")
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(12, 8)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Back to library").clicked() {
                        act = Action::Close;
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(&photo.name).strong());
                    ui.label(theme::muted(pretty_date(&photo.taken)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let has_next = pos.is_some_and(|p| p + 1 < total);
                        let has_prev = pos.is_some_and(|p| p > 0);
                        if ui.add_enabled(has_next, Button::new("Next")).clicked() {
                            act = Action::Next;
                        }
                        if let Some(p) = pos {
                            ui.label(theme::muted(format!("{} of {}", p + 1, total)));
                        }
                        if ui.add_enabled(has_prev, Button::new("Previous")).clicked() {
                            act = Action::Prev;
                        }
                        ui.add_space(10.0);
                        let star = if photo.star {
                            RichText::new("Starred").color(theme::ACCENT)
                        } else {
                            RichText::new("Star")
                        };
                        if ui.button(star).on_hover_text("Star your favourites (S)").clicked() {
                            act = Action::Star;
                        }
                    });
                });
            });

        let mut e = photo.edits.clone();
        let mut changed = false;
        let mut commit = true;
        egui::Panel::right("viewer_fixes")
            .resizable(false)
            .exact_size(236.0)
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::same(14)))
            .show(ui, |ui| {
                ui.label(RichText::new("Basic fixes").heading().color(theme::ACCENT));
                ui.add_space(6.0);
                let cropping = self.crop.is_some();
                ui.add_enabled_ui(!cropping, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Rotate left").clicked() {
                            e.rot = (e.rot + 3) % 4;
                            changed = true;
                        }
                        if ui.button("Rotate right").clicked() {
                            e.rot = (e.rot + 1) % 4;
                            changed = true;
                        }
                    });
                    let lucky = ui
                        .add_sized([ui.available_width(), 30.0], Button::selectable(e.auto, "I'm Feeling Lucky"))
                        .on_hover_text("One click: fixes brightness, contrast and colour");
                    if lucky.clicked() {
                        e.auto = !e.auto;
                        changed = true;
                    }
                });

                ui.add_space(4.0);
                let (mut start_crop, mut apply_crop, mut cancel_crop) = (false, false, false);
                match &self.crop {
                    None => {
                        ui.horizontal(|ui| {
                            start_crop = ui.button("Crop").clicked();
                            if e.crop.is_some() && ui.button("Remove crop").clicked() {
                                e.crop = None;
                                changed = true;
                            }
                        });
                    }
                    Some(c) => {
                        ui.label(theme::muted("Drag on the photo to pick the part to keep."));
                        ui.horizontal(|ui| {
                            apply_crop = ui.add_enabled(c.rect.is_some(), Button::new("Apply crop")).clicked();
                            cancel_crop = ui.button("Cancel").clicked();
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

                ui.add_space(10.0);
                ui.label(theme::muted("FILL LIGHT"));
                ui.spacing_mut().slider_width = ui.available_width();
                let slider = ui.add(Slider::new(&mut e.light, 0.0..=1.0).show_value(false));
                if slider.changed() {
                    changed = true;
                    commit = !slider.dragged();
                }
                if slider.drag_stopped() {
                    changed = true;
                    commit = true;
                }

                ui.add_space(10.0);
                ui.label(theme::muted("EFFECTS"));
                ui.horizontal_wrapped(|ui| {
                    for (tone, label) in [(Tone::Color, "Colour"), (Tone::Bw, "Black & white"), (Tone::Sepia, "Sepia")] {
                        if ui.add(Button::selectable(e.tone == tone, label)).clicked() && e.tone != tone {
                            e.tone = tone;
                            changed = true;
                        }
                    }
                });

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(6.0);
                if ui.add_enabled(!e.is_empty(), Button::new("Undo all edits")).clicked() {
                    e = Edits::default();
                    self.crop = None;
                    changed = true;
                }
                if ui.button("Export a copy").on_hover_text("Saves the edited photo to Pictures/Photoloft Exports").clicked() {
                    act = Action::Export;
                }
                ui.add_space(8.0);
                ui.label(theme::muted("Edits live in Photoloft. Your original file is never changed."));
            });

        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
            let area = ui.max_rect().shrink(18.0);
            if let Some(err) = &self.error {
                ui.painter().text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    format!("This photo can't be opened.\n{err}"),
                    FontId::proportional(15.0),
                    theme::MUTED,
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
            ui.painter().with_clip_rect(area.expand(18.0)).image(tex.id(), r, full, Color32::WHITE);
            if self.zoom > 1.001 {
                let text = format!("{:.1}×  ·  double-click to fit", self.zoom);
                let at = area.right_bottom() - vec2(8.0, 8.0);
                let g = ui.painter().layout_no_wrap(text, FontId::proportional(12.0), theme::TEXT);
                let pill = Rect::from_min_size(at - g.size() - vec2(16.0, 8.0), g.size() + vec2(16.0, 8.0));
                ui.painter().rect_filled(pill, 999.0, Color32::from_black_alpha(150));
                ui.painter().galley(pill.min + vec2(8.0, 4.0), g, theme::TEXT);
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
                    p.rect_stroke(sel, 0.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Outside);
                }
            } else if ui.interact(r, ui.scope_id().with("photo"), Sense::click()).double_clicked() {
                act = Action::Close;
            }
        });

        if changed {
            act = Action::Edit(e, commit);
        }
        act
    }
}

/// Saves the edited photo, full size, as a new JPEG in the exports folder.
pub fn export(path: &Path, edits: &Edits) -> Result<PathBuf, String> {
    let img = load_oriented(path).map_err(|e| e.to_string())?.to_rgba8();
    let out = DynamicImage::ImageRgba8(edits.apply(img)).to_rgb8();
    let dir = paths::export_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().map_or("photo".into(), |s| s.to_string_lossy().into_owned());
    let mut target = dir.join(format!("{stem}.jpg"));
    let mut n = 1;
    while target.exists() {
        target = dir.join(format!("{stem} ({n}).jpg"));
        n += 1;
    }
    let file = std::fs::File::create(&target).map_err(|e| e.to_string())?;
    JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92)
        .encode_image(&out)
        .map_err(|e| e.to_string())?;
    Ok(target)
}
