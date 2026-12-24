//! The Duplicates screen: start, progress, and the groups found. Nothing is deleted here; the app's
//! own Move to Trash (with its confirmation and Undo) does that.
use crate::dupes::{self, Group, Kind, Report};
use crate::icons::{self, Icon};
use crate::info::{self, pretty_bytes, Info};
use crate::library::{pretty_date, Photo};
use crate::theme;
use crate::thumbs::{Job, Thumbs};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense,
    Stroke, StrokeKind, TextureHandle,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CARD_W: f32 = 180.0;
const THUMB_H: f32 = 128.0;
const CARD_H: f32 = 252.0;
/// Width of the "where to look" card on the start screen.
const CHOICE_W: f32 = 360.0;
/// One group: title, cards, padding. Every row is this tall, so only visible ones are drawn.
const ROW_H: f32 = CARD_H + 52.0;

/// The app's photos and thumbnail cache, borrowed while the screen is drawn.
pub struct Shared<'a> {
    pub photos: &'a [Photo],
    pub by_id: &'a HashMap<i64, usize>,
    pub textures: &'a mut HashMap<i64, (TextureHandle, u64)>,
    pub pending: &'a mut HashMap<i64, Instant>,
    pub failed: &'a HashSet<i64>,
    pub thumbs: &'a Thumbs,
    pub infos: &'a mut HashMap<i64, Info>,
    pub frame: u64,
    /// A trash move is under way.
    pub trashing: bool,
    /// Another window is waiting for an answer: keys are its business.
    pub modal: bool,
}

pub enum Action {
    None,
    Open(i64),
    Trash(Vec<i64>),
    Undo,
}

/// What can be searched besides the whole library.
pub struct Choices {
    /// (folder name, photo ids) of the folder in view.
    pub folder: Option<(String, Vec<i64>)>,
    pub selection: Vec<i64>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Scope {
    #[default]
    Library,
    Folder,
    Selection,
}

struct Running {
    rx: Receiver<Report>,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    /// Ids can be given to other photos later, so each is remembered with its file.
    paths: HashMap<i64, PathBuf>,
}

struct Results {
    groups: Vec<Group>,
    sharpness: HashMap<i64, f32>,
    paths: HashMap<i64, PathBuf>,
    /// Ticked to go to the Trash.
    ticked: HashSet<i64>,
    /// Why some groups were left alone on the last Trash click.
    note: String,
}

#[derive(Default)]
pub struct Dupes {
    pub open: bool,
    scope: Scope,
    running: Option<Running>,
    results: Option<Results>,
    /// The photo under the pointer, for Space.
    hovered: Option<i64>,
    error: bool,
}

/// Every photo but each group's keeper, never leaving a group with nothing.
fn suggested(groups: &[Group]) -> HashSet<i64> {
    let mut ticked: HashSet<i64> =
        groups.iter().flat_map(|g| g.ids.iter().copied().filter(|&id| id != g.keep)).collect();
    // A photo can be the keeper of its exact copies and a spare among similar shots.
    for g in groups {
        if g.ids.iter().all(|id| ticked.contains(id)) {
            ticked.remove(&g.keep);
        }
    }
    ticked
}

/// `3412` as `3,412`.
fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: usize, one: &str) -> String {
    format!("{} {one}{}", count(n), if n == 1 { "" } else { "s" })
}

impl Dupes {
    pub fn start(&mut self, ctx: &egui::Context, photos: Vec<Photo>) {
        let (tx, rx) = channel();
        let paths = photos.iter().map(|p| (p.id, p.path.clone())).collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let (done, total) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (c, d, t, ctx) = (cancel.clone(), done.clone(), total.clone(), ctx.clone());
        std::thread::spawn(move || {
            let repaint = ctx.clone();
            let report = dupes::scan(photos, c, move |at, of| {
                d.store(at, Ordering::Relaxed);
                t.store(of, Ordering::Relaxed);
                repaint.request_repaint();
            });
            let _ = tx.send(report);
            ctx.request_repaint();
        });
        self.results = None;
        self.error = false;
        self.running = Some(Running { rx, cancel, done, total, paths });
    }

    fn poll(&mut self) {
        let Some(r) = &self.running else { return };
        match r.rx.try_recv() {
            Ok(report) => {
                let paths = self.running.take().map(|r| r.paths).unwrap_or_default();
                let ticked = suggested(&report.groups);
                self.results = Some(Results { groups: report.groups, sharpness: report.sharpness, paths, ticked, note: String::new() });
            }
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                self.error = true;
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Draws the whole screen (everything above the status bar).
    pub fn show(&mut self, ui: &mut egui::Ui, mut shared: Shared<'_>, choices: &Choices) -> Action {
        let ctx = ui.ctx().clone();
        self.poll();
        let mut action = Action::None;
        if !shared.modal {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.open = false;
            }
            // Taken before the widgets see it, so a focused checkbox doesn't toggle as well.
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space)) {
                if let (Some(id), Some(r)) = (self.hovered, self.results.as_mut()) {
                    if !r.ticked.remove(&id) {
                        r.ticked.insert(id);
                    }
                }
            }
            if ctx.input(|i| i.key_pressed(Key::Z) && i.modifiers.command && !i.modifiers.shift) {
                action = Action::Undo;
            }
        }
        self.hovered = None;

        let mut again = false;
        egui::Panel::top("dupes-top").frame(Frame::new().fill(theme::PANEL).inner_margin(theme::BAR_MARGIN)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(icons::HIT);
                if icons::icon_button(ui, Icon::ArrowLeft, "Back to library (Esc)").clicked() {
                    self.open = false;
                }
                ui.add_space(theme::S2);
                let (mark, _) = ui.allocate_exact_size(vec2(18.0, icons::HIT), Sense::hover());
                icons::paint(ui.painter(), mark, Icon::Duplicates, theme::ACCENT);
                ui.label(RichText::new("Duplicates").size(17.0).strong());
                if self.results.is_some() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        again = icons::icon_text_button(ui, Icon::Refresh, "New search").clicked();
                    });
                }
            });
        });
        if again {
            self.results = None;
        }

        if self.results.is_some() {
            if let Some(a) = self.results_ui(ui, &mut shared) {
                action = a;
            }
        } else {
            egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.18).max(theme::S4));
                    if self.running.is_some() {
                        self.progress_ui(ui);
                    } else {
                        self.start_ui(ui, &shared, choices);
                    }
                });
            });
        }
        action
    }

    fn start_ui(&mut self, ui: &mut egui::Ui, shared: &Shared<'_>, choices: &Choices) {
        if self.error {
            icons::empty_state(ui, Icon::Warning, "The search stopped unexpectedly", "Please try again.");
        } else {
            let help = "Finds exact copies and near-copies of the same shot. Nothing is deleted without you.";
            icons::empty_state(ui, Icon::Duplicates, "Find duplicates", help);
        }
        ui.add_space(theme::S4);
        // A choice that has gone away falls back to everything.
        if (self.scope == Scope::Folder && choices.folder.is_none())
            || (self.scope == Scope::Selection && choices.selection.is_empty())
        {
            self.scope = Scope::Library;
        }
        // A fixed width, so the choices line up on the left while the card stays centred.
        ui.allocate_ui_with_layout(vec2(CHOICE_W, 0.0), Layout::top_down(Align::Min), |ui| {
            Frame::new().fill(theme::PANEL).corner_radius(theme::RADIUS).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_width(CHOICE_W - 32.0);
                ui.label(theme::section("Where to look"));
                ui.add_space(theme::S1);
                let all = format!("Whole library ({})", plural(shared.photos.len(), "photo"));
                ui.radio_value(&mut self.scope, Scope::Library, all);
                if let Some((name, ids)) = &choices.folder {
                    let text = format!("Folder “{name}” ({})", plural(ids.len(), "photo"));
                    ui.radio_value(&mut self.scope, Scope::Folder, text);
                }
                if !choices.selection.is_empty() {
                    let text = format!("Selected photos ({})", count(choices.selection.len()));
                    ui.radio_value(&mut self.scope, Scope::Selection, text);
                }
            });
        });
        ui.add_space(theme::S4);
        if icons::primary_button(ui, Some(Icon::Search), "Find duplicates").clicked() {
            let pick = |ids: &[i64]| ids.iter().filter_map(|id| shared.by_id.get(id)).map(|&i| shared.photos[i].clone()).collect();
            let photos: Vec<Photo> = match (self.scope, &choices.folder) {
                (Scope::Folder, Some((_, ids))) => pick(ids),
                (Scope::Selection, _) => pick(&choices.selection),
                _ => shared.photos.to_vec(),
            };
            self.start(ui.ctx(), photos);
        }
    }

    fn progress_ui(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.running else { return };
        // A slow wake-up as a safety net: the scan also repaints on every step.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        let (done, total) = (r.done.load(Ordering::Relaxed), r.total.load(Ordering::Relaxed));
        let text = match total {
            0 => "Getting ready…".to_string(),
            _ if done >= total => "Comparing…".to_string(),
            _ => format!("Checking {} of {}…", count(done), count(total)),
        };
        icons::empty_state(ui, Icon::Duplicates, "Looking for duplicates", &text);
        ui.add_space(theme::S3);
        let part = if total == 0 { 0.0 } else { done as f32 / total as f32 };
        ui.add(egui::ProgressBar::new(part).desired_width(CHOICE_W).desired_height(8.0).fill(theme::ACCENT));
        ui.add_space(theme::S4);
        if icons::icon_text_button(ui, Icon::Close, "Cancel").clicked() {
            r.cancel.store(true, Ordering::Relaxed);
            self.running = None;
        }
    }

    fn results_ui(&mut self, ui: &mut egui::Ui, shared: &mut Shared<'_>) -> Option<Action> {
        let r = self.results.as_mut()?;
        let (photos, by_id) = (shared.photos, shared.by_id);
        let find = |paths: &HashMap<i64, PathBuf>, id: i64| {
            by_id.get(&id).map(|&i| &photos[i]).filter(|p| paths.get(&id) == Some(&p.path))
        };

        // Groups that still have two or more photos; what was trashed drops out (Undo brings it back).
        let mut rows: Vec<(usize, Vec<i64>)> = Vec::new();
        let mut emptied = 0usize;
        let (mut spares, mut keepers): (HashMap<i64, u64>, HashSet<i64>) = (HashMap::new(), HashSet::new());
        let mut going: HashMap<i64, u64> = HashMap::new();
        for (gi, g) in r.groups.iter_mut().enumerate() {
            let alive: Vec<i64> = g.ids.iter().copied().filter(|&id| find(&r.paths, id).is_some()).collect();
            if alive.len() < 2 {
                continue;
            }
            // The suggested keeper was removed some other way: keep another one instead.
            if !alive.contains(&g.keep) {
                g.keep = alive[0];
                r.ticked.remove(&g.keep);
            }
            let size = |id| find(&r.paths, id).map_or(0, |p| p.size.max(0) as u64);
            spares.extend(alive.iter().filter(|&&id| id != g.keep).map(|&id| (id, size(id))));
            keepers.insert(g.keep);
            if alive.iter().all(|id| r.ticked.contains(id)) {
                emptied += 1;
            }
            going.extend(alive.iter().filter(|id| r.ticked.contains(id)).map(|&id| (id, size(id))));
            rows.push((gi, alive));
        }

        // A photo kept in one group is never counted as freed by another.
        let free: u64 = spares.iter().filter(|(id, _)| !keepers.contains(id)).map(|(_, b)| b).sum();
        if rows.is_empty() {
            let (title, text) = if r.groups.is_empty() {
                ("No duplicates found", "Your library is tidy.")
            } else {
                ("All clean", "No duplicates left.")
            };
            egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.28).max(theme::S4));
                    icons::empty_state(ui, Icon::Check, title, text);
                    ui.add_space(theme::S4);
                    if icons::primary_button(ui, Some(Icon::Photos), "Back to library").clicked() {
                        self.open = false;
                    }
                });
            });
            return None;
        }

        let mut action = None;
        egui::Panel::bottom("dupes-actions")
            .frame(Frame::new().fill(theme::PANEL).inner_margin(theme::BAR_MARGIN))
            .show(ui, |ui| {
                // Warnings get their own lines, so they never squeeze the buttons.
                if emptied > 0 {
                    let warn = format!("Every photo is ticked in {}: none would be kept.", plural(emptied, "group"));
                    ui.label(RichText::new(warn).size(12.0).color(theme::ACCENT));
                }
                if !r.note.is_empty() {
                    ui.label(RichText::new(&r.note).size(12.0).color(theme::ACCENT));
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(icons::HIT);
                    if icons::icon_button(ui, Icon::Sparkle, "Select suggested").clicked() {
                        r.ticked = suggested(&r.groups);
                    }
                    if icons::icon_button(ui, Icon::Close, "Select none").clicked() {
                        r.ticked.clear();
                    }
                    icons::toolbar_separator(ui);
                    let text = match going.len() {
                        0 => "Nothing ticked".to_string(),
                        n => format!("{} ticked · {}", plural(n, "photo"), pretty_bytes(going.values().sum())),
                    };
                    ui.label(theme::muted(text));
                    let can = !going.is_empty() && !shared.trashing;
                    let trash = ui
                        .with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled_ui(can, |ui| icons::primary_button(ui, Some(Icon::Trash), "Move to Trash")).inner
                        })
                        .inner;
                    if trash.clicked() {
                        // The photo each group keeps must still be there, unchanged since the scan:
                        // never trash the "copies" of something that was deleted or edited meanwhile.
                        let safe = |id: i64| {
                            find(&r.paths, id).is_some_and(|p| {
                                std::fs::metadata(&p.path).is_ok_and(|m| m.is_file() && m.len() as i64 == p.size)
                            })
                        };
                        let unsafe_groups: Vec<&Vec<i64>> =
                            rows.iter().map(|(_, alive)| alive).filter(|alive| !alive.iter().any(|&id| !r.ticked.contains(&id) && safe(id))).collect();
                        let blocked: HashSet<i64> = unsafe_groups.iter().flat_map(|a| a.iter().copied()).collect();
                        let mut ids: Vec<i64> = going.keys().copied().filter(|id| !blocked.contains(id)).collect();
                        ids.sort_unstable();
                        if !blocked.is_empty() {
                            r.note = format!(
                                "Skipped {}: the photo kept there changed or is gone. Search again to be sure.",
                                plural(unsafe_groups.len(), "group")
                            );
                        }
                        if !ids.is_empty() {
                            action = Some(Action::Trash(ids));
                        }
                    }
                });
            });

        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG).inner_margin(Margin::same(16))).show(ui, |ui| {
            let found = format!("Found {} · {} can be freed", plural(rows.len(), "group"), pretty_bytes(free));
            ui.label(RichText::new(found).size(19.0).strong());
            ui.label(theme::muted("Click a photo (or press Space) to tick it, double-click to look closer."));
            ui.add_space(theme::S2);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, rows.len(), |ui, range| {
                for (gi, alive) in &rows[range] {
                    let g = &r.groups[*gi];
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
                    let card = row.shrink2(vec2(0.0, 5.0));
                    ui.painter().rect_filled(card, theme::RADIUS, theme::PANEL);
                    let kind = match g.kind {
                        Kind::Exact => "Exact copies",
                        Kind::Similar => "Similar shots",
                    };
                    let title = format!("{kind}  ·  {}", plural(alive.len(), "photo"));
                    ui.painter().text(card.min + vec2(12.0, 17.0), Align2::LEFT_CENTER, title, FontId::proportional(14.5), theme::TEXT);

                    // Sharpness only tells similar shots apart.
                    let sharpest = (g.kind == Kind::Similar)
                        .then(|| {
                            let score = |id: &&i64| r.sharpness.get(*id).copied().unwrap_or(0.0);
                            alive.iter().max_by(|a, b| score(a).total_cmp(&score(b))).copied()
                        })
                        .flatten();

                    let inner = Rect::from_min_max(card.min + vec2(8.0, 34.0), card.max - vec2(8.0, 4.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("dupes-row", *gi)));
                    child.set_clip_rect(inner.intersect(ui.clip_rect()));
                    egui::ScrollArea::horizontal().id_salt(("dupes-cards", *gi)).show_viewport(&mut child, |ui, view| {
                        let step = CARD_W + 10.0;
                        ui.set_min_size(vec2(alive.len() as f32 * step, CARD_H));
                        let origin = ui.max_rect().min;
                        let first = (view.min.x / step).floor().max(0.0) as usize;
                        let last = ((view.max.x / step).ceil().max(0.0) as usize).min(alive.len());
                        for (k, &id) in alive.iter().enumerate().take(last).skip(first) {
                            let Some(p) = find(&r.paths, id) else { continue };
                            let at = Rect::from_min_size(origin + vec2(k as f32 * step, 0.0), vec2(CARD_W, CARD_H));
                            let mut on = r.ticked.contains(&id);
                            let mut badges = Vec::new();
                            if id == g.keep {
                                badges.push(("Keep", theme::ACCENT_DEEP));
                            }
                            if sharpest == Some(id) {
                                badges.push(("Sharpest", theme::HOVER));
                            }
                            if p.star {
                                // No word: a drawn star, so four badges still fit a card.
                                badges.push(("", theme::HOVER));
                            }
                            if !p.edits.is_empty() {
                                badges.push(("Edited", theme::HOVER));
                            }

                            let pic = Rect::from_min_size(at.min, vec2(CARD_W, THUMB_H));
                            let resp = ui.interact(pic, ui.scope_id().with(("dupe", id)), Sense::click());
                            ui.painter().rect_filled(pic, theme::RADIUS, if resp.hovered() { theme::HOVER } else { theme::CARD });
                            thumbnail(ui, shared, p, pic.shrink(4.0), if on { 0.5 } else { 1.0 });
                            if on {
                                ui.painter().rect_stroke(pic, theme::RADIUS, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
                            }
                            if resp.clicked() {
                                on = !on;
                            }
                            if resp.double_clicked() {
                                action = Some(Action::Open(id));
                            }

                            let inf = shared.infos.entry(id).or_insert_with(|| info::read(&p.path));
                            let size = pretty_bytes(p.size.max(0) as u64);
                            let detail = match inf.width {
                                0 => size,
                                w => format!("{w} × {}  ·  {size}", inf.height),
                            };
                            let folder = Path::new(&p.folder).file_name().map_or_else(|| p.folder.clone(), |n| n.to_string_lossy().into_owned());
                            let mut y = pic.bottom() + 4.0;
                            let mut line = |ui: &mut egui::Ui, text: RichText| {
                                let rect = Rect::from_min_size(pos2(at.left() + 2.0, y), vec2(CARD_W - 4.0, 17.0));
                                y += 17.0;
                                let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                                row.add(egui::Label::new(text).truncate().selectable(false))
                            };
                            line(ui, RichText::new(&p.name).size(12.5));
                            line(ui, theme::muted(detail).size(11.5));
                            line(ui, theme::muted(pretty_date(&p.taken)).size(11.5));
                            line(ui, theme::muted(folder).size(11.5)).on_hover_text(&p.folder);

                            let mut x = at.left() + 2.0;
                            for (text, fill) in badges {
                                let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(10.5), Color32::WHITE);
                                let width = if text.is_empty() { 17.0 } else { galley.size().x + 10.0 };
                                let pill = Rect::from_min_size(pos2(x, y + 2.0), vec2(width, galley.size().y + 4.0));
                                ui.painter().rect_filled(pill, theme::RADIUS_SM, fill);
                                if text.is_empty() {
                                    icons::paint_star(ui.painter(), pill.center(), 5.5, theme::ACCENT);
                                } else {
                                    ui.painter().galley(pill.min + vec2(5.0, 2.0), galley, Color32::WHITE);
                                }
                                x = pill.right() + 4.0;
                            }

                            let tools = Rect::from_min_size(pos2(at.left(), y + 20.0), vec2(CARD_W, icons::HIT));
                            let builder = egui::UiBuilder::new().id_salt(("dupe-tools", id)).max_rect(tools);
                            let mut row = ui.new_child(builder.layout(Layout::left_to_right(Align::Center)));
                            let tip = if on { "Keep this photo (Space)" } else { "Move to Trash (Space)" };
                            let tick = icons::icon_toggle(&mut row, Icon::Trash, on, tip);
                            if tick.clicked() {
                                on = !on;
                            }
                            let look = icons::icon_button(&mut row, Icon::FullscreenEnter, "Look closer (double-click)");
                            if look.clicked() {
                                action = Some(Action::Open(id));
                            }
                            if on {
                                row.label(RichText::new("To Trash").size(12.0).color(theme::ACCENT));
                            }
                            if resp.hovered() || tick.hovered() || look.hovered() {
                                self.hovered = Some(id);
                            }
                            if on {
                                r.ticked.insert(id);
                            } else {
                                r.ticked.remove(&id);
                            }
                        }
                    });
                }
            });
        });
        action
    }
}

/// The photo from the app's thumbnail cache, asking for it if it isn't there yet.
fn thumbnail(ui: &egui::Ui, shared: &mut Shared<'_>, p: &Photo, area: Rect, light: f32) {
    let painter = ui.painter();
    if let Some((tex, used)) = shared.textures.get_mut(&p.id) {
        *used = shared.frame;
        let size = tex.resolution_vec2();
        let scale = (area.width() / size.x).min(area.height() / size.y);
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(tex.id(), Rect::from_center_size(area.center(), size * scale), full, Color32::WHITE.gamma_multiply(light));
    } else if shared.failed.contains(&p.id) {
        let mark = Rect::from_center_size(area.center() - vec2(0.0, 10.0), vec2(20.0, 20.0));
        icons::paint(painter, mark, Icon::Warning, theme::MUTED);
        let at = area.center() + vec2(0.0, 12.0);
        painter.text(at, Align2::CENTER_CENTER, "Can't open", FontId::proportional(12.0), theme::MUTED);
    } else {
        let now = Instant::now();
        if shared.pending.get(&p.id).is_none_or(|t| now.duration_since(*t) >= Duration::from_secs(4)) {
            shared.pending.insert(p.id, now);
            shared.thumbs.request(Job { id: p.id, path: p.path.clone(), mtime: p.mtime, edits: p.edits.clone() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_never_empties_a_group() {
        let group = |kind, ids: &[i64], keep| Group { kind, ids: ids.to_vec(), keep, wasted_bytes: 0 };
        // 1 is kept among its copies but is the spare next to the better shot 3
        let groups = [group(Kind::Exact, &[1, 2], 1), group(Kind::Similar, &[1, 3], 3)];
        assert_eq!(suggested(&groups), HashSet::from([2]));
        assert_eq!(suggested(&groups[..1]), HashSet::from([2]));
        assert_eq!(count(1_234_567), "1,234,567");
    }
}
