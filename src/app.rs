//! The main window: folders on the left, every photo in one scrolling grid grouped by folder
//! (newest folder first, like Picasa), and the viewer on double-click.
use crate::library::{self, pretty_date, Library, Photo, ScanMsg};
use crate::thumbs::{Job, Thumbs};
use crate::viewer::{self, Action, Viewer};
use crate::{paths, theme};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, ColorImage, FontId, Frame, Key, Layout, Margin, Rect, RichText,
    Sense, Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Thumbnails kept on the GPU; the least recently drawn go first.
const KEEP_TEXTURES: usize = 600;
const HEADER: f32 = 52.0;
const GAP: f32 = 8.0;
const PAD: f32 = 18.0;

struct Group {
    folder: String,
    name: String,
    newest: String,
    /// Indexes into `App::photos`.
    items: Vec<usize>,
}

pub struct App {
    lib: Library,
    db_path: PathBuf,
    photos: Vec<Photo>,
    by_id: HashMap<i64, usize>,
    groups: Vec<Group>,
    /// Photo ids in grid order (for previous / next in the viewer).
    order: Vec<i64>,
    groups_dirty: bool,

    thumbs: Thumbs,
    textures: HashMap<i64, (TextureHandle, u64)>,
    pending: HashMap<i64, Instant>,
    failed: HashSet<i64>,
    frame: u64,

    scan_rx: Option<Receiver<ScanMsg>>,
    scan_again: bool,
    last_reload: Instant,
    export_tx: Sender<Result<PathBuf, String>>,
    export_rx: Receiver<Result<PathBuf, String>>,

    search: String,
    starred_only: bool,
    cell: f32,
    selected: Option<i64>,
    scroll_to: Option<usize>,
    viewer: Option<Viewer>,
    show_folders: bool,
    show_about: bool,
    add_path: String,
    note: String,
    /// `PHOTOLOFT_SHOT=file.png`: save one screenshot once the window has settled, then quit
    /// (`PHOTOLOFT_SHOT_OPEN=1` opens the first photo first). For README and release checks.
    shot: Option<PathBuf>,
    shot_open: bool,
    shot_sent: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let db_path = paths::data_dir().join("library.sqlite3");
        let lib = Library::open(&db_path)
            .or_else(|_| Library::open(Path::new(":memory:")))
            .expect("Photoloft could not open its library");
        let ctx = cc.egui_ctx.clone();
        let thumbs = Thumbs::new(paths::cache_dir().join("thumbs"), Arc::new(move || ctx.request_repaint()));
        let (export_tx, export_rx) = channel();
        let mut app = Self {
            lib,
            db_path,
            photos: Vec::new(),
            by_id: HashMap::new(),
            groups: Vec::new(),
            order: Vec::new(),
            groups_dirty: true,
            thumbs,
            textures: HashMap::new(),
            pending: HashMap::new(),
            failed: HashSet::new(),
            frame: 0,
            scan_rx: None,
            scan_again: false,
            last_reload: Instant::now(),
            export_tx,
            export_rx,
            search: String::new(),
            starred_only: false,
            cell: 168.0,
            selected: None,
            scroll_to: None,
            viewer: None,
            show_folders: false,
            show_about: false,
            add_path: paths::pictures_dir().to_string_lossy().into_owned(),
            note: String::new(),
            shot: std::env::var_os("PHOTOLOFT_SHOT").map(PathBuf::from),
            shot_open: std::env::var_os("PHOTOLOFT_SHOT_OPEN").is_some(),
            shot_sent: false,
        };
        app.reload();
        app.start_scan(&cc.egui_ctx);
        app
    }

    fn reload(&mut self) {
        self.photos = self.lib.photos();
        self.by_id = self.photos.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        self.groups_dirty = true;
        self.last_reload = Instant::now();
    }

    fn rebuild_groups(&mut self) {
        self.groups_dirty = false;
        let q = self.search.trim().to_lowercase();
        let mut groups: Vec<Group> = Vec::new();
        for (i, p) in self.photos.iter().enumerate() {
            if self.starred_only && !p.star {
                continue;
            }
            if !q.is_empty() && !p.name.to_lowercase().contains(&q) && !p.folder.to_lowercase().contains(&q) {
                continue;
            }
            match groups.last_mut() {
                Some(g) if g.folder == p.folder => {
                    if p.taken > g.newest {
                        g.newest = p.taken.clone();
                    }
                    g.items.push(i);
                }
                _ => groups.push(Group {
                    folder: p.folder.clone(),
                    name: Path::new(&p.folder)
                        .file_name()
                        .map_or_else(|| p.folder.clone(), |n| n.to_string_lossy().into_owned()),
                    newest: p.taken.clone(),
                    items: vec![i],
                }),
            }
        }
        groups.sort_by(|a, b| b.newest.cmp(&a.newest).then_with(|| a.name.cmp(&b.name)));
        self.order = groups.iter().flat_map(|g| g.items.iter().map(|&i| self.photos[i].id)).collect();
        self.groups = groups;
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scan_rx.is_some() {
            self.scan_again = true;
            return;
        }
        let roots = self.lib.roots();
        if roots.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        library::spawn_scan(self.db_path.clone(), roots, tx, move || ctx.request_repaint());
        self.scan_rx = Some(rx);
        self.note = "Looking for photos…".into();
    }

    fn add_root(&mut self, ctx: &egui::Context, raw: &str) {
        let raw = raw.trim();
        let path = match raw.strip_prefix("~") {
            Some(rest) => paths::home().join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(raw),
        };
        if raw.is_empty() || !path.is_dir() {
            self.note = format!("“{raw}” is not a folder on this computer.");
            return;
        }
        let path = if path.is_absolute() { path } else { std::env::current_dir().unwrap_or_default().join(path) };
        match self.lib.add_root(&path.to_string_lossy()) {
            Ok(()) => self.start_scan(ctx),
            Err(e) => self.note = format!("Could not add the folder: {e}"),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        if let Some(rx) = &self.scan_rx {
            for msg in rx.try_iter() {
                match msg {
                    ScanMsg::Progress(n) => self.note = format!("Looking for photos… {n} found"),
                    ScanMsg::Done { total, added, removed } => {
                        self.note = match (added, removed) {
                            (0, 0) => format!("Up to date · {total} photos"),
                            _ => format!("{added} new, {removed} gone · {total} photos"),
                        };
                        finished = true;
                    }
                    ScanMsg::Failed(e) => {
                        self.note = format!("Scan stopped: {e}");
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.scan_rx = None;
            self.reload();
            if std::mem::take(&mut self.scan_again) {
                self.start_scan(ctx);
            }
        } else if self.scan_rx.is_some() && self.last_reload.elapsed() > Duration::from_secs(2) {
            self.reload(); // photos appear while the scan goes on
        }

        for done in self.thumbs.rx.try_iter() {
            self.pending.remove(&done.id);
            match done.image {
                Some(img) => {
                    let size = [img.width() as usize, img.height() as usize];
                    let tex = ctx.load_texture(
                        format!("thumb{}", done.id),
                        ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
                        TextureOptions::LINEAR,
                    );
                    self.textures.insert(done.id, (tex, self.frame));
                }
                None => {
                    self.failed.insert(done.id);
                }
            }
        }

        for result in self.export_rx.try_iter() {
            self.note = match result {
                Ok(path) => format!("Exported to {}", path.display()),
                Err(e) => format!("Export failed: {e}"),
            };
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for path in dropped {
            let dir = if path.is_dir() { path } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
            self.add_root(ctx, &dir.to_string_lossy());
        }
    }

    /// Forget a thumbnail so it is made again (after an edit).
    fn refresh_thumb(&mut self, id: i64) {
        self.textures.remove(&id);
        self.pending.remove(&id);
        self.failed.remove(&id);
    }

    fn toggle_star(&mut self, id: i64) {
        if let Some(&i) = self.by_id.get(&id) {
            let p = &mut self.photos[i];
            p.star = !p.star;
            if let Err(e) = self.lib.set_star(id, p.star) {
                self.note = format!("Could not save the star: {e}");
            }
            if self.starred_only {
                self.groups_dirty = true;
            }
        }
    }

    fn open_viewer(&mut self, ctx: &egui::Context, id: i64) {
        if let Some(&i) = self.by_id.get(&id) {
            self.viewer = Some(Viewer::open(id, self.photos[i].path.clone(), ctx));
            self.selected = Some(id);
        }
    }

    fn evict_textures(&mut self) {
        if self.textures.len() <= KEEP_TEXTURES + 100 {
            return;
        }
        let mut by_age: Vec<(u64, i64)> = self.textures.iter().map(|(id, (_, used))| (*used, *id)).collect();
        by_age.sort_unstable();
        for (_, id) in by_age.iter().take(self.textures.len() - KEEP_TEXTURES) {
            self.textures.remove(id);
        }
    }

    // ---------------------------------------------------------------- viewer

    fn viewer_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(v) = self.viewer.as_mut() else { return };
        let id = v.id;
        let Some(&idx) = self.by_id.get(&id) else {
            self.viewer = None;
            return;
        };
        let photo = &self.photos[idx];
        let thumb = self.textures.get(&id).map(|(t, _)| t.clone());
        let pos = self.order.iter().position(|&i| i == id);
        v.poll(&ctx, &photo.edits);
        let mut action = v.ui(ui, photo, thumb.as_ref(), pos, self.order.len());
        if matches!(action, Action::None)
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input(|i| i.key_pressed(Key::S) && i.modifiers.is_none())
        {
            action = Action::Star;
        }
        match action {
            Action::None => {}
            Action::Close => self.viewer = None,
            Action::Prev | Action::Next => {
                let step = if matches!(action, Action::Prev) { -1 } else { 1 };
                if let Some(next) = pos.and_then(|p| self.order.get((p as isize + step) as usize)).copied() {
                    self.open_viewer(&ctx, next);
                }
            }
            Action::Star => self.toggle_star(id),
            Action::Export => {
                let (path, edits, tx) = (photo.path.clone(), photo.edits.clone(), self.export_tx.clone());
                self.note = format!("Exporting {}…", photo.name);
                std::thread::spawn(move || {
                    let _ = tx.send(viewer::export(&path, &edits));
                    ctx.request_repaint();
                });
            }
            Action::Edit(edits, commit) => {
                self.photos[idx].edits = edits;
                if commit {
                    if let Err(e) = self.lib.set_edits(id, &self.photos[idx].edits) {
                        self.note = format!("Could not save the edit: {e}");
                    }
                    self.refresh_thumb(id);
                }
            }
        }
    }

    // ---------------------------------------------------------------- library

    fn welcome_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.22).max(24.0));
                ui.label(RichText::new("Photoloft").size(44.0).strong().color(theme::ACCENT));
                ui.add_space(4.0);
                ui.label(RichText::new("Your photos, at home on your computer.").size(17.0));
                ui.label(theme::muted("Fast, simple and private. Nothing is uploaded, nothing is moved."));
                ui.add_space(28.0);
                let pictures = paths::pictures_dir();
                if pictures.is_dir() {
                    let label = format!("Add my Pictures folder  ({})", pictures.display());
                    if ui.add(Button::new(RichText::new(label).size(15.0)).fill(theme::ACCENT_DEEP)).clicked() {
                        self.add_root(&ctx, &pictures.to_string_lossy());
                    }
                    ui.add_space(14.0);
                    ui.label(theme::muted("or another folder"));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let w = 360.0_f32.min(ui.available_width() - 80.0);
                    ui.add_space(((ui.available_width() - w - 70.0) / 2.0).max(0.0));
                    let field = ui.add(TextEdit::singleline(&mut self.add_path).desired_width(w).hint_text("Folder path"));
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.button("Add").clicked() || enter {
                        let path = self.add_path.clone();
                        self.add_root(&ctx, &path);
                    }
                });
                ui.add_space(10.0);
                ui.label(theme::muted("Tip: you can also drop a folder onto this window."));
                if !self.note.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new(&self.note).color(theme::ACCENT));
                }
            });
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top")
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(14, 9)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Photoloft").size(17.0).strong().color(theme::ACCENT));
                    ui.add_space(14.0);
                    let search = ui.add(
                        TextEdit::singleline(&mut self.search)
                            .hint_text("Search names and folders")
                            .desired_width(260.0),
                    );
                    if search.changed() {
                        self.groups_dirty = true;
                    }
                    if ui.add(Button::selectable(self.starred_only, "Starred")).clicked() {
                        self.starred_only = !self.starred_only;
                        self.groups_dirty = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(egui::Slider::new(&mut self.cell, 110.0..=300.0).show_value(false))
                            .on_hover_text("Thumbnail size");
                        ui.label(theme::muted("Size"));
                        ui.add_space(10.0);
                        if ui.button("About").clicked() {
                            self.show_about = true;
                        }
                        if ui.button("Folders…").clicked() {
                            self.show_folders = true;
                        }
                        let busy = self.scan_rx.is_some();
                        if ui.add_enabled(!busy, Button::new("Rescan")).clicked() {
                            self.start_scan(&ctx);
                        }
                        if busy {
                            ui.spinner();
                        }
                    });
                });
            });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(14, 6)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let shown: usize = self.groups.iter().map(|g| g.items.len()).sum();
                    ui.label(theme::muted(format!("{shown} photos · {} folders", self.groups.len())));
                    if !self.note.is_empty() {
                        ui.label(theme::muted("·"));
                        ui.label(theme::muted(&self.note));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(p) = self.selected.and_then(|id| self.by_id.get(&id)).map(|&i| &self.photos[i]) {
                            ui.label(theme::muted(pretty_date(&p.taken)));
                            ui.label(RichText::new(&p.name).size(12.5));
                        }
                    });
                });
            });
    }

    fn folder_list(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("folders")
            .default_size(236.0)
            .min_size(170.0)
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(10, 12)))
            .show(ui, |ui| {
                let stars = self.photos.iter().filter(|p| p.star).count();
                ui.label(theme::muted("LIBRARY"));
                if ui.add(Button::selectable(!self.starred_only, format!("All photos   {}", self.photos.len()))).clicked() {
                    self.starred_only = false;
                    self.groups_dirty = true;
                }
                if ui.add(Button::selectable(self.starred_only, format!("Starred   {stars}"))).clicked() {
                    self.starred_only = true;
                    self.groups_dirty = true;
                }
                ui.add_space(12.0);
                ui.label(theme::muted("FOLDERS"));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for (gi, g) in self.groups.iter().enumerate() {
                        let text = format!("{}   {}", g.name, g.items.len());
                        let resp = ui
                            .add(Button::selectable(false, text).truncate())
                            .on_hover_text(format!("{}\n{}", g.folder, pretty_date(&g.newest)));
                        if resp.clicked() {
                            self.scroll_to = Some(gi);
                        }
                    }
                });
            });
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        let mut opened = None;
        egui::CentralPanel::default().frame(Frame::new().fill(theme::BG)).show(ui, |ui| {
            if self.groups.is_empty() {
                let text = if self.scan_rx.is_some() {
                    "Looking for photos…"
                } else if self.photos.is_empty() {
                    "No photos in these folders yet."
                } else {
                    "No photos match."
                };
                ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), theme::MUTED);
                return;
            }
            let cell = self.cell;
            let width = ui.available_width() - PAD * 2.0;
            let cols = (((width + GAP) / (cell + GAP)).floor() as usize).max(1);
            let mut tops = Vec::with_capacity(self.groups.len());
            let mut y = 6.0;
            for g in &self.groups {
                tops.push(y);
                y += HEADER + g.items.len().div_ceil(cols) as f32 * (cell + GAP) + 16.0;
            }
            let total = y;

            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(gi) = self.scroll_to.take() {
                if let Some(&top) = tops.get(gi) {
                    area = area.vertical_scroll_offset(top);
                }
            }
            let now = Instant::now();
            area.show_viewport(ui, |ui, view| {
                ui.set_min_height(total);
                ui.set_min_width(ui.available_width());
                let origin = ui.max_rect().min;
                let painter = ui.painter().clone();
                for (gi, g) in self.groups.iter().enumerate() {
                    let top = tops[gi];
                    let bottom = top + HEADER + g.items.len().div_ceil(cols) as f32 * (cell + GAP);
                    if bottom < view.min.y || top > view.max.y {
                        continue;
                    }
                    let head = origin + vec2(PAD, top);
                    painter.text(head + vec2(0.0, 16.0), Align2::LEFT_CENTER, &g.name, FontId::proportional(17.0), theme::TEXT);
                    let sub = format!("{}  ·  {} photos", pretty_date(&g.newest), g.items.len());
                    painter.text(head + vec2(0.0, 36.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.5), theme::MUTED);

                    for (k, &pi) in g.items.iter().enumerate() {
                        let y0 = top + HEADER + (k / cols) as f32 * (cell + GAP);
                        if y0 + cell < view.min.y || y0 > view.max.y {
                            continue;
                        }
                        let x0 = PAD + (k % cols) as f32 * (cell + GAP);
                        let rect = Rect::from_min_size(origin + vec2(x0, y0), vec2(cell, cell));
                        let p = &self.photos[pi];
                        let resp = ui.interact(rect, ui.scope_id().with(("thumb", p.id)), Sense::click());
                        if resp.hovered() {
                            painter.rect_filled(rect, 8.0, theme::HOVER);
                        }
                        let mut img_rect = rect.shrink(6.0);
                        if let Some((tex, used)) = self.textures.get_mut(&p.id) {
                            *used = self.frame;
                            let size = tex.resolution_vec2();
                            let scale = (img_rect.width() / size.x).min(img_rect.height() / size.y);
                            img_rect = Rect::from_center_size(img_rect.center(), size * scale);
                            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            painter.image(tex.id(), img_rect, full, Color32::WHITE);
                        } else if self.failed.contains(&p.id) {
                            painter.rect_filled(img_rect, 6.0, theme::CARD);
                            painter.text(img_rect.center(), Align2::CENTER_CENTER, "can't open", FontId::proportional(11.0), theme::MUTED);
                        } else {
                            painter.rect_filled(img_rect, 6.0, theme::CARD);
                            let asked = self.pending.get(&p.id).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(4));
                            if !asked {
                                self.pending.insert(p.id, now);
                                self.thumbs.request(Job { id: p.id, path: p.path.clone(), mtime: p.mtime, edits: p.edits.clone() });
                            }
                        }
                        if self.selected == Some(p.id) {
                            painter.rect_stroke(img_rect.expand(3.0), 5.0, Stroke::new(2.5, theme::ACCENT), StrokeKind::Outside);
                        }
                        if p.star {
                            let c = img_rect.right_bottom() - vec2(13.0, 13.0);
                            painter.circle_filled(c, 10.0, Color32::from_black_alpha(140));
                            theme::paint_star(&painter, c, 6.5, theme::ACCENT);
                        }
                        if resp.clicked() {
                            clicked = Some(p.id);
                        }
                        if resp.double_clicked() {
                            opened = Some(p.id);
                        }
                        resp.on_hover_text_at_pointer(format!("{}\n{}", p.name, pretty_date(&p.taken)));
                    }
                }
            });
        });

        if let Some(id) = clicked {
            self.selected = Some(id);
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing {
            let (enter, star) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::S) && i.modifiers.is_none()));
            if enter {
                opened = opened.or(self.selected);
            }
            if star {
                if let Some(id) = self.selected {
                    self.toggle_star(id);
                }
            }
        }
        if let Some(id) = opened {
            self.open_viewer(&ctx, id);
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        egui::Window::new("About Photoloft")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Photoloft").size(22.0).color(theme::ACCENT));
                    ui.label(theme::muted(format!("Version {}", env!("CARGO_PKG_VERSION"))));
                    ui.add_space(8.0);
                    ui.label("Your photos, at home on your computer.");
                    ui.label(theme::muted("A love letter to Picasa. Free and open source (MIT)."));
                    ui.add_space(14.0);
                    if ui.add(Button::new("Star on GitHub").min_size(egui::vec2(200.0, 30.0))).clicked() {
                        open_link("https://github.com/saikatnjm/photoloft");
                    }
                    ui.add_space(6.0);
                    if ui.add(Button::new("Buy me a coffee").min_size(egui::vec2(200.0, 30.0))).clicked() {
                        open_link("https://buymeacoffee.com/njmsaikat");
                    }
                    ui.add_space(10.0);
                    ui.label(theme::muted("Not affiliated with Google."));
                });
            });
        if !open {
            self.show_about = false;
        }
    }

    fn folders_window(&mut self, ctx: &egui::Context) {
        if !self.show_folders {
            return;
        }
        let mut open = true;
        let mut remove = None;
        let mut add = false;
        egui::Window::new("Folders Photoloft watches")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("Photoloft shows the photos in these folders and all their subfolders. Files stay where they are.");
                ui.add_space(8.0);
                for root in self.lib.roots() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&root).monospace());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Remove").clicked() {
                                remove = Some(root.clone());
                            }
                        });
                    });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let field = ui.add(TextEdit::singleline(&mut self.add_path).desired_width(340.0).hint_text("Folder path"));
                    add = ui.button("Add folder").clicked() || (field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                });
                ui.label(theme::muted("Tip: you can also drop a folder onto the window."));
            });
        self.show_folders = open;
        if add {
            let path = self.add_path.clone();
            self.add_root(ctx, &path);
        }
        if let Some(root) = remove {
            match self.lib.remove_root(&root) {
                Ok(()) => {
                    self.reload();
                    self.note = format!("Stopped watching {root}");
                }
                Err(e) => self.note = format!("Could not remove the folder: {e}"),
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        self.poll(&ctx);
        if self.groups_dirty {
            self.rebuild_groups();
        }
        if self.viewer.is_some() {
            self.viewer_ui(ui);
        } else if self.photos.is_empty() && self.lib.roots().is_empty() {
            self.welcome_ui(ui);
        } else {
            self.top_bar(ui);
            self.status_bar(ui);
            self.folder_list(ui);
            self.grid(ui);
        }
        self.folders_window(&ctx);
        self.about_window(&ctx);
        self.evict_textures();
        self.screenshot(&ctx);
    }
}

impl App {
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.shot_open && self.viewer.is_none() && self.scan_rx.is_none() {
            self.shot_open = false;
            if let Some(&first) = self.order.first() {
                self.open_viewer(ctx, first);
            }
            return;
        }
        let settled = self.scan_rx.is_none()
            && (self.pending.is_empty() || self.frame > 900)
            && self.viewer.as_ref().is_none_or(Viewer::settled);
        if self.shot_sent || self.frame < 20 || !settled {
            return;
        }
        self.shot_sent = true;
        let ctx2 = ctx.clone();
        let callback = egui::ScreenshotCallback::new(move |img| {
            let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
            if let Some(out) = image::RgbaImage::from_raw(img.resolution()[0] as u32, img.resolution()[1] as u32, raw) {
                match image::DynamicImage::ImageRgba8(out).to_rgb8().save(&path) {
                    Ok(()) => println!("screenshot saved to {}", path.display()),
                    Err(e) => eprintln!("screenshot failed: {e}"),
                }
            }
            ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
            ctx2.request_repaint();
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
    }
}

/// Opens a link in the system browser with the OS's own opener (no extra crate).
fn open_link(url: &str) {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = r {
        eprintln!("photoloft: could not open {url}: {e}");
    }
}
