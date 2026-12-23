//! The main window: folders on the left, every photo in one scrolling grid grouped by folder
//! (newest folder first, like Picasa), and the viewer on double-click.
use crate::library::{self, pretty_date, Library, Photo, ScanMsg};
use crate::thumbs::{Job, Thumbs};
use crate::viewer::{self, Action, Viewer};
use crate::{info, paths, theme};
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

/// How the library is ordered (saved between runs).
#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Taken,
    Name,
    Size,
    Created,
    Modified,
}

impl SortBy {
    fn key(self) -> &'static str {
        match self {
            SortBy::Taken => "taken",
            SortBy::Name => "name",
            SortBy::Size => "size",
            SortBy::Created => "created",
            SortBy::Modified => "modified",
        }
    }
    fn from_key(k: &str) -> Self {
        match k {
            "name" => SortBy::Name,
            "size" => SortBy::Size,
            "created" => SortBy::Created,
            "modified" => SortBy::Modified,
            _ => SortBy::Taken,
        }
    }
    fn label(self) -> &'static str {
        match self {
            SortBy::Taken => "Date taken",
            SortBy::Name => "Name",
            SortBy::Size => "File size",
            SortBy::Created => "Date created",
            SortBy::Modified => "Date modified",
        }
    }
    /// Words for the two directions: (descending, ascending).
    fn directions(self) -> (&'static str, &'static str) {
        match self {
            SortBy::Taken | SortBy::Created | SortBy::Modified => ("Newest first", "Oldest first"),
            SortBy::Name => ("Z to A", "A to Z"),
            SortBy::Size => ("Largest first", "Smallest first"),
        }
    }
}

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
    /// The sidebar's folder list: (folder, name, photo count), whatever the grouping.
    side_folders: Vec<(String, String, usize)>,
    sort_by: SortBy,
    sort_desc: bool,
    by_folder: bool,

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
    /// The focused photo (Enter opens it, the Info panel shows it) and the anchor for Shift-click.
    selected: Option<i64>,
    /// Every selected photo (the focused one included).
    picked: HashSet<i64>,
    /// Drag-select: where the drag started (in grid space) and what was selected before it.
    band: Option<(egui::Vec2, HashSet<i64>)>,
    show_info: bool,
    /// The pointer is over a photo in the grid: it keeps the arrow, like a file manager.
    over_photo: bool,
    infos: HashMap<i64, info::Info>,
    scroll_to: Option<usize>,
    /// Gliding to a folder: (folder, start offset, when it started).
    glide: Option<(usize, f32, Instant)>,
    /// Just arrived at a folder: its title settles and its photos rise in.
    arrive: Option<(usize, Instant)>,
    grid_offset: f32,
    /// The folder in view, marked in the sidebar.
    current_group: Option<usize>,
    sidebar_group: Option<usize>,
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
        let sort_by = SortBy::from_key(&lib.setting("sort_by").unwrap_or_default());
        let sort_desc = lib.setting("sort_desc").is_none_or(|v| v == "1");
        let by_folder = lib.setting("by_folder").is_none_or(|v| v == "1");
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
            side_folders: Vec::new(),
            sort_by,
            sort_desc,
            by_folder,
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
            picked: HashSet::new(),
            band: None,
            show_info: false,
            over_photo: false,
            infos: HashMap::new(),
            scroll_to: None,
            glide: None,
            arrive: None,
            grid_offset: 0.0,
            current_group: None,
            sidebar_group: None,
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
        // Photos inside each folder, then the folders themselves, in the chosen order.
        let photos = &self.photos;
        let (by, desc) = (self.sort_by, self.sort_desc);
        let cmp = |a: &Photo, b: &Photo| {
            let o = match by {
                SortBy::Taken => a.taken.cmp(&b.taken),
                SortBy::Name => natural(&a.name, &b.name),
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Created => a.ctime.cmp(&b.ctime),
                SortBy::Modified => a.mtime.cmp(&b.mtime),
            }
            .then_with(|| natural(&a.name, &b.name));
            if desc { o.reverse() } else { o }
        };
        let rank = |g: &Group| -> (String, i64) {
            match by {
                SortBy::Taken => (g.newest.clone(), 0),
                SortBy::Name => (g.name.to_lowercase(), 0),
                SortBy::Size => (String::new(), g.items.iter().map(|&i| photos[i].size).sum()),
                SortBy::Created => (String::new(), g.items.iter().map(|&i| photos[i].ctime).max().unwrap_or(0)),
                SortBy::Modified => (String::new(), g.items.iter().map(|&i| photos[i].mtime).max().unwrap_or(0)),
            }
        };
        groups.sort_by(|a, b| {
            let o = rank(a).cmp(&rank(b)).then_with(|| natural(&a.name, &b.name));
            if desc { o.reverse() } else { o }
        });
        // The sidebar lists folders in the same order, whatever the grouping.
        self.side_folders = groups.iter().map(|g| (g.folder.clone(), g.name.clone(), g.items.len())).collect();
        if !self.by_folder && !groups.is_empty() {
            let items: Vec<usize> = groups.drain(..).flat_map(|g| g.items).collect();
            let newest = items.iter().map(|&i| &photos[i].taken).max().cloned().unwrap_or_default();
            let name = if self.starred_only { "Starred" } else if q.is_empty() { "All photos" } else { "Search results" };
            groups.push(Group { folder: String::new(), name: name.into(), newest, items });
        }
        for g in &mut groups {
            g.items.sort_by(|&a, &b| cmp(&photos[a], &photos[b]));
        }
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

    /// The photos an action works on: the selection, in library order.
    fn targets(&self) -> Vec<i64> {
        self.order.iter().copied().filter(|id| self.picked.contains(id)).collect()
    }

    /// Stars all of them, or unstars all if every one is starred already.
    fn star_many(&mut self, ids: &[i64]) {
        let on = ids.iter().any(|id| self.by_id.get(id).is_some_and(|&i| !self.photos[i].star));
        for &id in ids {
            if let Some(&i) = self.by_id.get(&id) {
                if self.photos[i].star != on {
                    self.toggle_star(id);
                }
            }
        }
    }

    fn rotate_many(&mut self, ids: &[i64], quarter_turns: u8) {
        for &id in ids {
            if let Some(&i) = self.by_id.get(&id) {
                let e = &mut self.photos[i].edits;
                e.rot = (e.rot + quarter_turns) % 4;
                if let Err(err) = self.lib.set_edits(id, e) {
                    self.note = format!("Could not save the edit: {err}");
                }
                self.refresh_thumb(id);
                self.infos.remove(&id);
            }
        }
    }

    fn export_many(&mut self, ctx: &egui::Context, ids: &[i64]) {
        let jobs: Vec<(PathBuf, crate::edits::Edits)> =
            ids.iter().filter_map(|id| self.by_id.get(id)).map(|&i| (self.photos[i].path.clone(), self.photos[i].edits.clone())).collect();
        if jobs.is_empty() {
            return;
        }
        self.note = format!("Exporting {} photo{}…", jobs.len(), if jobs.len() == 1 { "" } else { "s" });
        let (tx, ctx) = (self.export_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            for (path, edits) in jobs {
                let _ = tx.send(viewer::export(&path, &edits));
                ctx.request_repaint();
            }
        });
    }

    fn select_all(&mut self) {
        self.picked = self.order.iter().copied().collect();
        if self.selected.is_none() {
            self.selected = self.order.first().copied();
        }
    }

    fn clear_selection(&mut self) {
        self.picked.clear();
        self.selected = None;
    }

    fn open_viewer(&mut self, ctx: &egui::Context, id: i64) {
        if let Some(&i) = self.by_id.get(&id) {
            self.viewer = Some(Viewer::open(id, self.photos[i].path.clone(), ctx));
            self.selected = Some(id);
            self.picked = HashSet::from([id]);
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
                    let before = (self.sort_by, self.sort_desc, self.by_folder);
                    ui.menu_button(format!("Sort: {}", self.sort_by.label()), |ui| {
                        ui.set_min_width(180.0);
                        ui.label(theme::muted("SORT BY"));
                        for by in [SortBy::Taken, SortBy::Created, SortBy::Modified, SortBy::Name, SortBy::Size] {
                            ui.radio_value(&mut self.sort_by, by, by.label());
                        }
                        ui.separator();
                        let (down, up) = self.sort_by.directions();
                        ui.radio_value(&mut self.sort_desc, true, down);
                        ui.radio_value(&mut self.sort_desc, false, up);
                        ui.separator();
                        ui.checkbox(&mut self.by_folder, "Group by folder");
                    });
                    if before != (self.sort_by, self.sort_desc, self.by_folder) {
                        self.groups_dirty = true;
                        self.lib.set_setting("sort_by", self.sort_by.key());
                        self.lib.set_setting("sort_desc", if self.sort_desc { "1" } else { "0" });
                        self.lib.set_setting("by_folder", if self.by_folder { "1" } else { "0" });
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
                        if ui.add(Button::selectable(self.show_info, "Info")).on_hover_text("Photo details (I)").clicked() {
                            self.show_info = !self.show_info;
                        }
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
                    ui.label(theme::muted(format!("{shown} photos · {} folders", self.side_folders.len())));
                    if !self.note.is_empty() {
                        ui.label(theme::muted("·"));
                        ui.label(theme::muted(&self.note));
                    }
                    let ctx = ui.ctx().clone();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let n = self.picked.len();
                        if n > 1 {
                            let ids = self.targets();
                            if ui.small_button("Clear").clicked() {
                                self.clear_selection();
                            }
                            if ui.small_button("Export").clicked() {
                                self.export_many(&ctx, &ids);
                            }
                            if ui.small_button("Rotate right").clicked() {
                                self.rotate_many(&ids, 1);
                            }
                            if ui.small_button("Rotate left").clicked() {
                                self.rotate_many(&ids, 3);
                            }
                            if ui.small_button("Star").clicked() {
                                self.star_many(&ids);
                            }
                            ui.label(RichText::new(format!("{n} selected")).size(12.5).color(theme::ACCENT));
                        } else {
                            if ui.small_button("Select all").on_hover_text("Ctrl+A").clicked() {
                                self.select_all();
                            }
                            if let Some(p) = self.selected.and_then(|id| self.by_id.get(&id)).map(|&i| &self.photos[i]) {
                                ui.label(theme::muted(pretty_date(&p.taken)));
                                ui.label(RichText::new(&p.name).size(12.5));
                            }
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
                    // A soft pill behind the folder in view; it glides when that changes.
                    let pill = ui.painter().add(egui::Shape::Noop);
                    let top = ui.max_rect().top();
                    let changed = self.sidebar_group != self.current_group;
                    let mut target = None;
                    let mut jump = None;
                    for (folder, fname, fcount) in &self.side_folders {
                        let gi = self.groups.iter().position(|g| &g.folder == folder);
                        let here = gi.is_some() && self.current_group == gi;
                        let name = RichText::new(fname).color(if here { Color32::WHITE } else { theme::TEXT });
                        let count = RichText::new(format!("   {fcount}")).color(if here { theme::ACCENT } else { theme::MUTED });
                        let mut job = egui::text::LayoutJob::default();
                        name.append_to(&mut job, ui.style(), egui::FontSelection::Default, Align::Center);
                        count.append_to(&mut job, ui.style(), egui::FontSelection::Default, Align::Center);
                        let resp = ui
                            .add(Button::selectable(false, job).truncate())
                            .on_hover_text(folder.as_str());
                        if here {
                            target = Some(resp.rect);
                            if changed {
                                resp.scroll_to_me(None);
                            }
                        }
                        if resp.clicked() {
                            jump = Some(folder.clone());
                        }
                    }
                    if let Some(folder) = jump {
                        // In one flat list, a folder click goes back to folders and glides there.
                        if !self.by_folder {
                            self.by_folder = true;
                            self.lib.set_setting("by_folder", "1");
                            self.rebuild_groups();
                        }
                        self.scroll_to = self.groups.iter().position(|g| g.folder == folder);
                    }
                    self.sidebar_group = self.current_group;
                    if let Some(r) = target {
                        let ctx = ui.ctx();
                        let y = ctx.animate_value_with_time(ui.scope_id().with("folder-pill-y"), r.top() - top, 0.32);
                        let h = ctx.animate_value_with_time(ui.scope_id().with("folder-pill-h"), r.height(), 0.32);
                        let rect = Rect::from_min_size(pos2(r.left(), top + y), vec2(r.width(), h));
                        ui.painter().set(
                            pill,
                            egui::Shape::rect_filled(rect, 6.0, theme::ACCENT.gamma_multiply(0.16)),
                        );
                    }
                });
            });
    }

    fn info_panel(&mut self, ui: &mut egui::Ui) {
        if !self.show_info {
            return;
        }
        egui::Panel::right("info")
            .default_size(260.0)
            .min_size(220.0)
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(16, 14)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Info").size(16.0).color(theme::ACCENT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            self.show_info = false;
                        }
                    });
                });
                ui.add_space(8.0);
                let n = self.picked.len();
                if n > 1 {
                    ui.label(format!("{n} photos selected"));
                    ui.add_space(4.0);
                    ui.label(theme::muted("Click one photo to see its details."));
                    return;
                }
                let Some(i) = self.selected.and_then(|id| self.by_id.get(&id)).copied() else {
                    ui.label(theme::muted("Select a photo to see its size, camera and more."));
                    return;
                };
                let p = &self.photos[i];
                let inf = self.infos.entry(p.id).or_insert_with(|| info::read(&p.path)).clone();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&p.name).size(14.5).strong()).wrap());
                    ui.add_space(10.0);
                    let row = |ui: &mut egui::Ui, k: &str, v: String| {
                        ui.label(theme::muted(k.to_uppercase()).size(10.5));
                        ui.add(egui::Label::new(v).wrap());
                        ui.add_space(6.0);
                    };
                    row(ui, "Taken", pretty_date(&p.taken));
                    if inf.width > 0 {
                        let mp = inf.width as f64 * inf.height as f64 / 1e6;
                        row(ui, "Size", format!("{} × {} px  ·  {mp:.1} MP", inf.width, inf.height));
                    }
                    let kind = if inf.format.is_empty() { String::new() } else { format!("{}  ·  ", inf.format) };
                    row(ui, "File", format!("{kind}{}", info::pretty_bytes(inf.bytes)));
                    if let Some(c) = &inf.camera {
                        row(ui, "Camera", c.clone());
                    }
                    if let Some(l) = &inf.lens {
                        row(ui, "Lens", l.clone());
                    }
                    if let Some(e) = &inf.exposure {
                        row(ui, "Exposure", e.clone());
                    }
                    if p.ctime > 0 {
                        row(ui, "File created", pretty_date(&library::format_unix(p.ctime)));
                    }
                    row(ui, "File modified", pretty_date(&library::format_unix(p.mtime)));
                    row(ui, "Folder", p.folder.clone());
                    let mut changes = Vec::new();
                    if p.edits.rot != 0 {
                        changes.push("rotated");
                    }
                    if p.edits.crop.is_some() {
                        changes.push("cropped");
                    }
                    if p.edits.auto {
                        changes.push("I'm Feeling Lucky");
                    }
                    if p.edits.light > 0.0 {
                        changes.push("fill light");
                    }
                    if p.edits.tone != crate::edits::Tone::Color {
                        changes.push("effect");
                    }
                    if !changes.is_empty() {
                        row(ui, "Edits", changes.join(", "));
                    }
                    if p.star {
                        row(ui, "Star", "Starred".into());
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("Show in folder").clicked() {
                            open_link(&p.folder);
                        }
                        if ui.button("Copy path").clicked() {
                            ui.ctx().copy_text(p.path.to_string_lossy().into_owned());
                        }
                    });
                });
            });
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut clicked = None;
        let mut opened = None;
        let mut menu: Option<Menu> = None;
        let mut right_clicked = None;
        let mut over_photo = false;
        let mods = ctx.input(|i| i.modifiers);
        // Ctrl + mouse wheel (or a pinch) resizes the thumbnails, like the Size slider.
        let pinch = ctx.input(|i| i.zoom_delta());
        if (pinch - 1.0).abs() > 1e-4 && ctx.memory(|m| m.focused().is_none()) {
            self.cell = (self.cell * pinch).clamp(110.0, 300.0);
        }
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

            let now = Instant::now();
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(gi) = self.scroll_to.take() {
                if gi < tops.len() {
                    self.glide = Some((gi, self.grid_offset, now));
                    self.current_group = Some(gi);
                    self.arrive = None;
                }
            }
            // A wheel or trackpad scroll takes over from a glide.
            if ctx.input(|i| i.raw.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))) {
                self.glide = None;
            }
            if let Some((gi, from, t0)) = self.glide {
                let to = tops[gi].min((total - ui.available_height()).max(0.0));
                let secs = (0.42 + (to - from).abs() * 0.00012).min(0.76);
                let t = (now.duration_since(t0).as_secs_f32() / secs).min(1.0);
                area = area.vertical_scroll_offset(from + (to - from) * ease_in_out(t));
                if t >= 1.0 {
                    self.glide = None;
                    self.arrive = Some((gi, now));
                }
                ctx.request_repaint();
            }
            let arriving = self.arrive.map(|(g, t)| (g, now.duration_since(t).as_secs_f32()));
            if let Some((_, t)) = arriving {
                if t > 1.1 {
                    self.arrive = None;
                } else {
                    ctx.request_repaint();
                }
            }
            let out = area.show_viewport(ui, |ui, view| {
                ui.set_min_height(total);
                ui.set_min_width(ui.available_width());
                let origin = ui.max_rect().min;
                let painter = ui.painter().clone();
                // The empty space behind the photos: click clears the selection, drag draws a box.
                let back = ui.interact(Rect::from_min_size(origin, vec2(ui.available_width(), total)), ui.scope_id().with("back"), Sense::click_and_drag());
                if back.clicked() && !mods.command && !mods.shift {
                    clicked = Some(None);
                }
                if back.drag_started() {
                    if let Some(at) = back.interact_pointer_pos() {
                        let keep = if mods.command || mods.shift { self.picked.clone() } else { HashSet::new() };
                        self.band = Some((at - origin, keep));
                    }
                }
                let n_picked = self.picked.len();
                for (gi, g) in self.groups.iter().enumerate() {
                    let top = tops[gi];
                    let bottom = top + HEADER + g.items.len().div_ceil(cols) as f32 * (cell + GAP);
                    if bottom < view.min.y || top > view.max.y {
                        continue;
                    }
                    let head = origin + vec2(PAD, top);
                    // Arriving here: the title settles from coral, the photos rise in one after another.
                    let arrive_t = arriving.filter(|(ag, _)| *ag == gi).map(|(_, t)| t);
                    let (title_color, title_lift) = match arrive_t {
                        Some(t) => {
                            let a = ease_out((t / 0.6).min(1.0));
                            (theme::ACCENT.lerp_to_gamma(theme::TEXT, a), (1.0 - a) * 8.0)
                        }
                        None => (theme::TEXT, 0.0),
                    };
                    painter.text(head + vec2(0.0, 16.0 + title_lift), Align2::LEFT_CENTER, &g.name, FontId::proportional(17.0), title_color);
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
                            over_photo = true;
                        }
                        let mut img_rect = rect.shrink(6.0);
                        let rise = arrive_t.map(|t| ease_out(((t - k.min(14) as f32 * 0.026) / 0.45).clamp(0.0, 1.0))).unwrap_or(1.0);
                        if let Some((tex, used)) = self.textures.get_mut(&p.id) {
                            *used = self.frame;
                            let size = tex.resolution_vec2();
                            let scale = (img_rect.width() / size.x).min(img_rect.height() / size.y);
                            img_rect = Rect::from_center_size(img_rect.center(), size * scale);
                            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            let shown = img_rect.translate(vec2(0.0, (1.0 - rise) * 14.0)).shrink(img_rect.width() * (1.0 - rise) * 0.017);
                            painter.image(tex.id(), shown, full, Color32::WHITE.gamma_multiply(rise));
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
                        let picked = self.picked.contains(&p.id);
                        if picked {
                            painter.rect_filled(rect, 8.0, theme::ACCENT.gamma_multiply(0.16));
                            let width = if self.selected == Some(p.id) { 2.5 } else { 1.5 };
                            painter.rect_stroke(img_rect.expand(3.0), 5.0, Stroke::new(width, theme::ACCENT), StrokeKind::Outside);
                        }
                        if p.star {
                            let c = img_rect.right_bottom() - vec2(13.0, 13.0);
                            painter.circle_filled(c, 10.0, Color32::from_black_alpha(140));
                            theme::paint_star(&painter, c, 6.5, theme::ACCENT);
                        }
                        if resp.clicked() {
                            clicked = Some(Some(p.id));
                        }
                        if resp.secondary_clicked() {
                            right_clicked = Some(p.id);
                        }
                        let (id, star) = (p.id, p.star);
                        let many = picked && n_picked > 1;
                        resp.context_menu(|ui| {
                            ui.set_min_width(190.0);
                            let what = if many { format!(" {n_picked} photos") } else { String::new() };
                            if !many && ui.button("Open").clicked() {
                                menu = Some(Menu::Open(id));
                            }
                            let star_text = if many { format!("Star{what}") } else if star { "Remove star".into() } else { "Star".into() };
                            if ui.button(star_text).clicked() {
                                menu = Some(Menu::Star);
                            }
                            ui.separator();
                            if ui.button(format!("Rotate left{what}")).clicked() {
                                menu = Some(Menu::Rotate(3));
                            }
                            if ui.button(format!("Rotate right{what}")).clicked() {
                                menu = Some(Menu::Rotate(1));
                            }
                            if ui.button(format!("Export a copy{}", if many { format!(" of{what}") } else { String::new() })).clicked() {
                                menu = Some(Menu::Export);
                            }
                            ui.separator();
                            if !many {
                                if ui.button("Show in folder").clicked() {
                                    menu = Some(Menu::ShowFolder(id));
                                }
                                if ui.button("Copy path").clicked() {
                                    menu = Some(Menu::CopyPath(id));
                                }
                            }
                            if ui.button("Properties").clicked() {
                                menu = Some(Menu::Info);
                            }
                            if ui.button("Select all").clicked() {
                                menu = Some(Menu::SelectAll);
                            }
                            if menu.is_some() {
                                ui.close();
                            }
                        });
                        if resp.double_clicked() {
                            opened = Some(p.id);
                        }
                    }
                }

                // Drag-select: everything the box touches (plus what was selected before, with Ctrl/Shift).
                if let Some((start, keep)) = &self.band {
                    if let Some(now) = ui.ctx().pointer_latest_pos().filter(|_| back.dragged()) {
                        let boxed = Rect::from_two_pos(start.to_pos2(), (now - origin).to_pos2());
                        let mut picked = keep.clone();
                        for (gi, g) in self.groups.iter().enumerate() {
                            for (k, &pi) in g.items.iter().enumerate() {
                                let y0 = tops[gi] + HEADER + (k / cols) as f32 * (cell + GAP);
                                let x0 = PAD + (k % cols) as f32 * (cell + GAP);
                                if boxed.intersects(Rect::from_min_size(pos2(x0, y0), vec2(cell, cell))) {
                                    picked.insert(self.photos[pi].id);
                                }
                            }
                        }
                        self.picked = picked;
                        let shown = boxed.translate(origin.to_vec2());
                        painter.rect(shown, 3.0, theme::ACCENT.gamma_multiply(0.12), Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
                        // Keep scrolling while the pointer sits at the top or bottom edge.
                        let edge = if now.y < view.min.y + origin.y + 24.0 { -12.0 } else if now.y > view.max.y + origin.y - 24.0 { 12.0 } else { 0.0 };
                        if edge != 0.0 {
                            ui.scroll_with_delta(vec2(0.0, -edge));
                        }
                    } else {
                        self.band = None;
                        if let Some(first) = self.targets().first() {
                            self.selected = Some(*first);
                        }
                    }
                }
            });
            // Which folder is in view (the last one whose title has scrolled past the top).
            self.grid_offset = out.state.clamped_offset().y;
            if self.glide.is_none() {
                let at = self.grid_offset + 24.0;
                let bottom = self.grid_offset >= out.content_size.y - out.inner_rect.height() - 2.0;
                self.current_group = if bottom { Some(tops.len() - 1) } else { tops.iter().rposition(|&t| t <= at).or(Some(0)) };
            }
        });

        if let Some(id) = right_clicked {
            // Right-clicking outside the selection selects just that photo, like a file manager.
            if !self.picked.contains(&id) {
                self.picked = HashSet::from([id]);
            }
            self.selected = Some(id);
        }
        match clicked {
            Some(None) => self.clear_selection(),
            Some(Some(id)) if mods.shift => {
                // A range in library order from the focused photo to this one.
                let a = self.selected.and_then(|s| self.order.iter().position(|&i| i == s));
                let b = self.order.iter().position(|&i| i == id);
                if let (Some(a), Some(b)) = (a, b) {
                    if !mods.command {
                        self.picked.clear();
                    }
                    self.picked.extend(&self.order[a.min(b)..=a.max(b)]);
                } else {
                    self.picked = HashSet::from([id]);
                    self.selected = Some(id);
                }
            }
            Some(Some(id)) if mods.command => {
                if !self.picked.remove(&id) {
                    self.picked.insert(id);
                }
                self.selected = Some(id);
            }
            Some(Some(id)) => {
                self.picked = HashSet::from([id]);
                self.selected = Some(id);
            }
            None => {}
        }
        match menu {
            Some(Menu::Open(id)) => opened = Some(id),
            Some(Menu::Star) => self.star_many(&self.targets()),
            Some(Menu::Rotate(q)) => self.rotate_many(&self.targets(), q),
            Some(Menu::Export) => self.export_many(&ctx, &self.targets()),
            Some(Menu::ShowFolder(id)) => {
                if let Some(&i) = self.by_id.get(&id) {
                    open_link(&self.photos[i].folder);
                }
            }
            Some(Menu::CopyPath(id)) => {
                if let Some(&i) = self.by_id.get(&id) {
                    ctx.copy_text(self.photos[i].path.to_string_lossy().into_owned());
                    self.note = "Path copied".into();
                }
            }
            Some(Menu::Info) => self.show_info = true,
            Some(Menu::SelectAll) => self.select_all(),
            None => {}
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing {
            let (enter, star, all, esc, info) = ctx.input(|i| {
                (
                    i.key_pressed(Key::Enter),
                    i.key_pressed(Key::S) && i.modifiers.is_none(),
                    i.key_pressed(Key::A) && i.modifiers.command,
                    i.key_pressed(Key::Escape),
                    i.key_pressed(Key::I) && i.modifiers.is_none(),
                )
            });
            if enter {
                opened = opened.or(self.selected);
            }
            if star {
                self.star_many(&self.targets());
            }
            if all {
                self.select_all();
            }
            if esc {
                self.clear_selection();
            }
            if info {
                self.show_info = !self.show_info;
            }
        }
        if let Some(id) = opened {
            self.open_viewer(&ctx, id);
        }
        self.over_photo = over_photo;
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
            self.info_panel(ui);
            self.grid(ui);
        }
        self.folders_window(&ctx);
        self.about_window(&ctx);
        if !(self.over_photo && self.viewer.is_none()) {
            hand_over_clickable(&ctx);
        }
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

/// What a right-click menu item asked for (applied after the grid is drawn).
enum Menu {
    Open(i64),
    Star,
    Rotate(u8),
    Export,
    ShowFolder(i64),
    CopyPath(i64),
    Info,
    SelectAll,
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Compares names the way people expect: "IMG_2" before "IMG_10", case ignored.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        n.push(c);
                        it.next();
                    }
                    n
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o.is_ne() {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// The pointer says what a click will do: a hand over buttons, links, menu items and folders.
/// Text boxes (I-beam), sliders, the zoomed photo (grab) and crop (crosshair) set their own;
/// the big grid background and photos keep the arrow.
fn hand_over_clickable(ctx: &egui::Context) {
    if ctx.output(|o| o.cursor_icon) != egui::CursorIcon::Default {
        return;
    }
    let screen = ctx.content_rect();
    let hovered: Vec<egui::Id> = ctx.interaction_snapshot(|s| s.hovered.iter().copied().collect());
    let clickable = hovered.into_iter().any(|id| {
        ctx.read_response(id).is_some_and(|r| {
            r.enabled() && r.sense.senses_click() && r.rect.width() < screen.width() * 0.6 && r.rect.height() < screen.height() * 0.6
        })
    });
    if clickable {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use super::natural;
    use std::cmp::Ordering::*;

    #[test]
    fn natural_order() {
        assert_eq!(natural("IMG_2.jpg", "IMG_10.jpg"), Less);
        assert_eq!(natural("b.jpg", "A.jpg"), Greater);
        assert_ne!(natural("photo007", "photo7"), Equal);
    }
}
