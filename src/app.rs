//! The main window: folders on the left, every photo in one scrolling grid grouped by folder
//! (newest folder first, like Picasa), and the viewer on double-click.
#[path = "app_albums.rs"]
mod app_albums;
#[path = "app_rename.rs"]
mod app_rename;
#[path = "app_settings.rs"]
mod app_settings;
#[path = "app_smart.rs"]
mod app_smart;
#[path = "app_tags.rs"]
mod app_tags;
#[path = "app_timeline.rs"]
mod app_timeline;

use crate::albums::{Album, Membership};
use crate::backup::Backup;
use crate::compare::{self, Compare};
use crate::dupes_ui::{self, Dupes};
use crate::export::{self, Outcome};
use crate::library::{self, pretty_date, Library, Photo, ScanMsg};
use crate::slideshow::Slideshow;
use crate::smart::Smart;
use crate::takeout_ui::{self, Takeout};
use crate::thumbs::{Job, Thumbs};
use crate::viewer::{Action, Viewer};
use crate::icons::{self, Icon};
use crate::{formats, info, paths, theme, trash};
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
    /// Set in the Timeline, where each group is one day.
    day: Option<app_timeline::Day>,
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
    /// Group by day and month instead of by folder.
    timeline: bool,
    /// The day the timeline's "Today" was worked out for.
    today: app_timeline::Date,
    /// Row positions, made again after a rebuild or a change of size.
    rows: Option<app_timeline::Rows>,
    /// Timeline years, for the scrubber.
    years: Vec<(i32, usize)>,
    visible_months: Option<String>,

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
    /// The batch export dialog, and the batch running in the background.
    export_dialog: Option<export::Dialog>,
    exporting: Option<export::Running>,
    backup: Backup,
    dupes: Dupes,
    takeout: Takeout,
    /// An import's summary, shown again when the scan of what it brought is over.
    after_scan: Option<String>,
    /// Photos on their way to the Trash (a thread does the moving).
    trashing: Option<Receiver<TrashDone>>,
    /// A big batch waiting for "Move to Trash" in the confirm window.
    confirm_trash: Option<Vec<i64>>,
    /// The last batch moved to the Trash, for Undo (Ctrl+Z), and when it went.
    undo: Option<(Vec<Undoable>, Instant)>,
    /// Who gets the focus after a delete: the next photo, so culling flows on.
    after_trash: Option<i64>,
    slideshow: Option<Slideshow>,
    fullscreen: bool,

    search: String,
    starred_only: bool,
    /// Ratings, labels, captions and tags.
    marks: app_tags::Marks,
    albums: Vec<Album>,
    /// The album being looked at, and the photos in it.
    album: Option<i64>,
    album_ids: HashSet<i64>,
    /// The name box in the sidebar (a new album, or renaming one).
    naming: Option<app_albums::Naming>,
    /// An album waiting for "Delete album" in the confirm window.
    confirm_delete_album: Option<i64>,
    /// Saved searches, how many photos each matches, and the one being looked at.
    smarts: Vec<Smart>,
    smart_counts: Vec<usize>,
    /// Photos, marks, albums or smart albums changed since they were counted.
    counts_dirty: bool,
    smart: Option<i64>,
    smart_edit: Option<app_smart::Editing>,
    /// The rename dialog, and the last rename for Undo.
    renaming: Option<app_rename::Renaming>,
    renamed: Option<(Vec<crate::rename::Done>, Instant)>,
    /// The rename came after the last move to the Trash, so Undo takes it first.
    rename_latest: bool,
    /// Start the grid from the top (another view was chosen).
    to_top: bool,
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
    compare: Option<Compare>,
    show_folders: bool,
    show_about: bool,
    show_settings: bool,
    prefs: app_settings::Prefs,
    add_path: String,
    note: String,
    /// `PHOTOLOFT_SHOT=file.png`: save one screenshot once the window has settled, then quit
    /// (`PHOTOLOFT_SHOT_OPEN=1` opens the first photo first). For README and release checks.
    shot: Option<PathBuf>,
    shot_open: bool,
    /// `PHOTOLOFT_SHOT_DIALOG=settings|rename|compare`: open that first (rename and compare pick
    /// the first photos shown).
    shot_dialog: Option<String>,
    shot_after: u64,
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
        let timeline = lib.setting("timeline").is_some_and(|v| v == "1");
        let ctx = cc.egui_ctx.clone();
        let thumbs = Thumbs::new(paths::cache_dir().join("thumbs"), Arc::new(move || ctx.request_repaint()));
        let (export_tx, export_rx) = channel();
        let backup = Backup::new(&lib, db_path.clone());
        let takeout = Takeout::new(&lib);
        let mut app = Self {
            takeout,
            after_scan: None,
            lib,
            backup,
            dupes: Dupes::default(),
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
            timeline,
            today: app_timeline::today(),
            rows: None,
            years: Vec::new(),
            visible_months: None,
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
            export_dialog: None,
            exporting: None,
            trashing: None,
            confirm_trash: None,
            undo: None,
            after_trash: None,
            slideshow: None,
            fullscreen: false,
            search: String::new(),
            starred_only: false,
            marks: app_tags::Marks::default(),
            albums: Vec::new(),
            album: None,
            album_ids: HashSet::new(),
            naming: None,
            confirm_delete_album: None,
            smarts: Vec::new(),
            smart_counts: Vec::new(),
            counts_dirty: true,
            smart: None,
            smart_edit: None,
            renaming: None,
            renamed: None,
            rename_latest: false,
            to_top: false,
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
            compare: None,
            show_folders: false,
            show_about: false,
            show_settings: false,
            prefs: app_settings::Prefs::default(),
            add_path: paths::pictures_dir().to_string_lossy().into_owned(),
            note: String::new(),
            shot: std::env::var_os("PHOTOLOFT_SHOT").map(PathBuf::from),
            shot_open: std::env::var_os("PHOTOLOFT_SHOT_OPEN").is_some(),
            shot_dialog: std::env::var("PHOTOLOFT_SHOT_DIALOG").ok(),
            shot_after: 0,
            shot_sent: false,
        };
        app.load_prefs();
        theme::show(&cc.egui_ctx, app.prefs.theme);
        app.smarts = app.lib.smart_albums();
        app.marks.open = app.lib.setting("tags_open").is_none_or(|v| v == "1");
        app.reload();
        // For screenshots: start in this album.
        if let Some(name) = std::env::var_os("PHOTOLOFT_SHOT_ALBUM").filter(|_| app.shot.is_some()) {
            app.album = app.albums.iter().find(|a| *a.name == *name.to_string_lossy()).map(|a| a.id);
            app.refresh_albums();
        }
        app.start_scan(&cc.egui_ctx);
        app
    }

    fn reload(&mut self) {
        let before: HashMap<i64, (PathBuf, i64, i64)> =
            self.photos.iter().map(|p| (p.id, (p.path.clone(), p.mtime, p.size))).collect();
        self.photos = self.lib.photos();
        self.by_id = self.photos.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        // A photo changed on disk, gone, or a number now used by another photo: forget what was
        // drawn or read for it, so nothing stale (or someone else's picture) is shown.
        let changed: HashSet<i64> = before
            .into_iter()
            .filter(|(id, was)| {
                self.by_id.get(id).is_none_or(|&i| {
                    let p = &self.photos[i];
                    (&p.path, p.mtime, p.size) != (&was.0, was.1, was.2)
                })
            })
            .map(|(id, _)| id)
            .collect();
        if !changed.is_empty() {
            self.textures.retain(|id, _| !changed.contains(id));
            self.infos.retain(|id, _| !changed.contains(id));
            self.failed.retain(|id| !changed.contains(id));
        }
        self.refresh_albums();
        self.refresh_tags();
        self.last_reload = Instant::now();
    }

    fn rebuild_groups(&mut self) {
        self.groups_dirty = false;
        self.rows = None;
        let q = self.search.trim();
        let filter = (!q.is_empty()).then(|| self.filter_for(q));
        let saved = self.smart_album().map(|s| self.filter_for(&s.query));
        let no_tags = Vec::new();
        let mut groups: Vec<Group> = Vec::new();
        for (i, p) in self.photos.iter().enumerate() {
            if self.starred_only && !p.star {
                continue;
            }
            if filter.as_ref().is_some_and(|f| !f.matches(p, self.marks.of_photo.get(&p.id).unwrap_or(&no_tags))) {
                continue;
            }
            if saved.as_ref().is_some_and(|f| !f.matches(p, self.marks.of_photo.get(&p.id).unwrap_or(&no_tags))) {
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
                    day: None,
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
        // An album or a tag is one list, whatever folders its photos are in.
        let album = self.view_name();
        if self.album.is_some() || self.marks.view.is_some() {
            let tagged = self.tag_view_photos();
            let ids = tagged.as_ref().unwrap_or(&self.album_ids);
            for g in &mut groups {
                g.items.retain(|&i| ids.contains(&photos[i].id));
            }
            groups.retain(|g| !g.items.is_empty());
        }
        if self.timeline {
            let items = groups.iter_mut().flat_map(|g| std::mem::take(&mut g.items)).collect();
            self.today = app_timeline::today();
            groups = app_timeline::day_groups(photos, items, desc, self.today, natural);
        } else if (!self.by_folder || album.is_some()) && !groups.is_empty() {
            let items: Vec<usize> = groups.drain(..).flat_map(|g| g.items).collect();
            let newest = items.iter().map(|&i| &photos[i].taken).max().cloned().unwrap_or_default();
            let name = match album {
                Some(name) => name,
                None if self.starred_only => "Starred".into(),
                None if q.is_empty() => "All photos".into(),
                None => "Search results".into(),
            };
            groups.push(Group { folder: String::new(), name, newest, items, day: None });
        }
        // Days are in order already.
        for g in groups.iter_mut().filter(|g| g.day.is_none()) {
            g.items.sort_by(|&a, &b| cmp(&photos[a], &photos[b]));
        }
        self.years = app_timeline::year_starts(&groups);
        self.order = groups.iter().flat_map(|g| g.items.iter().map(|&i| self.photos[i].id)).collect();
        self.groups = groups;
        // A search or filter that hides the selected photos lets go of them, so Enter, Delete
        // and the Info panel never act on photos you can't see. (The open viewer keeps its own.)
        let shown: HashSet<i64> = self.order.iter().copied().collect();
        self.picked.retain(|id| shown.contains(id));
        if self.selected.is_some_and(|id| !shown.contains(&id)) {
            self.selected = None;
        }
        if self.counts_dirty {
            self.count_smarts();
        }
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

    /// Favourites from a Google Photos import wait here until a scan has indexed their files.
    fn apply_takeout_stars(&mut self) {
        let waiting = self.lib.setting("takeout_stars").unwrap_or_default();
        if waiting.is_empty() {
            return;
        }
        let left: Vec<&str> = waiting.lines().filter(|p| !self.lib.star_path(p) && Path::new(p).is_file()).collect();
        self.lib.set_setting("takeout_stars", &left.join("\n"));
    }

    /// A finished import: watch its folder, rescan and star the favourites.
    fn finish_import(&mut self, ctx: &egui::Context, note: String, dest: Option<PathBuf>, stars: Vec<PathBuf>) {
        if !stars.is_empty() {
            let mut waiting = self.lib.setting("takeout_stars").unwrap_or_default();
            for path in stars {
                waiting += &format!("\n{}", path.display());
            }
            self.lib.set_setting("takeout_stars", waiting.trim_start());
        }
        if let Some(dest) = dest {
            self.lib.queue_takeout_albums(&dest);
            self.lib.queue_takeout_meta(&dest);
            let dest = dest.to_string_lossy().into_owned();
            if !self.lib.roots().iter().any(|r| library::under(&dest, r)) {
                if let Err(e) = self.lib.add_root(&dest) {
                    self.note = format!("Could not add the folder: {e}");
                    return;
                }
            }
            self.start_scan(ctx);
            self.after_scan = Some(note.clone());
        }
        self.note = note;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        if let Some(rx) = &self.scan_rx {
            for msg in rx.try_iter() {
                match msg {
                    ScanMsg::Progress(n) => self.note = format!("Looking for photos… {n} found"),
                    ScanMsg::Done { total, added, removed } => {
                        self.note = match (added, removed) {
                            (0, 0) => format!("Up to date · {}", photos_word(total)),
                            _ => format!("{added} new, {removed} gone · {}", photos_word(total)),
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
            self.apply_takeout_stars();
            self.lib.apply_takeout_albums();
            self.lib.apply_takeout_meta();
            self.reload();
            if std::mem::take(&mut self.scan_again) {
                self.start_scan(ctx);
            } else if let Some(summary) = self.after_scan.take() {
                self.note = summary;
            }
        } else if self.scan_rx.is_some() && self.last_reload.elapsed() > Duration::from_secs(2) {
            self.reload(); // photos appear while the scan goes on
        }

        for done in self.thumbs.rx.try_iter() {
            self.pending.remove(&done.id);
            // Made before the latest rotate or edit: drop it, and the grid asks for a fresh one.
            let current = self.by_id.get(&done.id).map(|&i| self.photos[i].edits.encode());
            if current.is_some_and(|e| e != done.edits) {
                continue;
            }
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
                None if self.by_id.get(&done.id).is_some_and(|&i| self.photos[i].path != done.path) => {}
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

        if let Some(done) = self.trashing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.trashing = None;
            self.finish_trash(ctx, done);
        }

        if let Some(s) = self.exporting.as_ref().and_then(export::Running::finished) {
            self.exporting = None;
            self.note = s.message();
            if s.open_when_done && s.ok > 0 {
                open_link(&s.dir.to_string_lossy());
            }
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for path in dropped {
            if self.takeout.open || takeout_ui::looks_like_takeout(&path) {
                self.takeout.open = true;
                self.takeout.add(path);
                continue;
            }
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
            self.marks.stale = true;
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

    /// One photo goes straight to the exports folder; several open the export dialog.
    fn export_many(&mut self, ctx: &egui::Context, ids: &[i64]) {
        let ids: Vec<i64> = ids.iter().copied().filter(|id| self.by_id.contains_key(id)).collect();
        match ids.as_slice() {
            [] => {}
            [id] => self.export_one(ctx, *id),
            _ if self.exporting.is_some() => self.note = "An export is already running.".into(),
            _ => {
                let first = &self.photos[self.by_id[&ids[0]]];
                let base = Path::new(&first.folder).file_name().map_or("photo".into(), |n| n.to_string_lossy().into_owned());
                self.export_dialog = Some(export::Dialog::new(ids, base));
            }
        }
    }

    fn export_one(&mut self, ctx: &egui::Context, id: i64) {
        let Some(&i) = self.by_id.get(&id) else { return };
        let (path, edits, tx, ctx) = (self.photos[i].path.clone(), self.photos[i].edits.clone(), self.export_tx.clone(), ctx.clone());
        self.note = format!("Exporting {}…", self.photos[i].name);
        std::thread::spawn(move || {
            let _ = tx.send(export::single(&path, &edits));
            ctx.request_repaint();
        });
    }

    fn export_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.export_dialog.as_mut() else { return };
        match d.show(ctx) {
            Outcome::Keep => {}
            Outcome::Cancel => self.export_dialog = None,
            Outcome::Go => {
                let opts = d.opts();
                let jobs = d
                    .ids
                    .iter()
                    .filter_map(|id| self.by_id.get(id))
                    .map(|&i| export::Job { path: self.photos[i].path.clone(), edits: self.photos[i].edits.clone() })
                    .collect();
                self.export_dialog = None;
                self.exporting = Some(export::Running::start(ctx, jobs, opts));
            }
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    /// Plays the selection (if several photos are picked) or everything shown, from the focused photo.
    fn start_slideshow(&mut self, ctx: &egui::Context) {
        let ids = if self.picked.len() > 1 { self.targets() } else { self.order.clone() };
        if ids.is_empty() {
            return;
        }
        let start = self.selected.and_then(|f| ids.iter().position(|&i| i == f)).unwrap_or(0);
        let was = self.fullscreen;
        self.set_fullscreen(ctx, true);
        self.slideshow = Some(Slideshow::new(ids, start, was));
    }

    fn slideshow_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(show) = self.slideshow.as_mut() else { return };
        if show.ui(ui, &self.photos, &self.by_id) {
            let was = show.was_fullscreen;
            self.slideshow = None;
            self.set_fullscreen(&ctx, was);
        }
    }

    /// Delete key, right-click or the status bar. Small batches go at once (Undo is one key away);
    /// more than 10 photos ask first.
    fn request_trash(&mut self, ctx: &egui::Context, ids: Vec<i64>) {
        if ids.is_empty() || self.trashing.is_some() {
            return;
        }
        if ids.len() > 10 && self.prefs.confirm_trash {
            self.confirm_trash = Some(ids);
        } else {
            self.start_trash(ctx, ids);
        }
    }

    fn start_trash(&mut self, ctx: &egui::Context, ids: Vec<i64>) {
        self.flush_caption(); // Undo brings back what was just typed
        let photos: Vec<Photo> = ids.iter().filter_map(|id| self.by_id.get(id)).map(|&i| self.photos[i].clone()).collect();
        if photos.is_empty() {
            return;
        }
        // Focus moves to the photo after the last one going, or the one before if those were last.
        let going: HashSet<i64> = ids.iter().copied().collect();
        let last = self.order.iter().rposition(|id| going.contains(id));
        self.after_trash = last.and_then(|l| {
            let after = self.order[l + 1..].iter().find(|id| !going.contains(id));
            after.or_else(|| self.order[..l].iter().rev().find(|id| !going.contains(id))).copied()
        });
        let photos: Vec<(Photo, Vec<Membership>)> =
            photos.into_iter().map(|p| { let albums = self.lib.memberships(p.id); (p, albums) }).collect();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let done = photos.into_iter().map(|(p, albums)| { let r = trash::trash(&p.path); (p, albums, r) }).collect();
            let _ = tx.send(done);
            ctx.request_repaint();
        });
        self.trashing = Some(rx);
    }

    fn finish_trash(&mut self, ctx: &egui::Context, done: TrashDone) {
        let mut moved = Vec::new();
        let mut failed = Vec::new();
        for (p, albums, r) in done {
            match r {
                Ok(t) => {
                    if let Err(e) = self.lib.forget(p.id) {
                        self.note = format!("Could not update the library: {e}");
                    }
                    self.textures.remove(&p.id);
                    self.pending.remove(&p.id);
                    self.infos.remove(&p.id);
                    self.picked.remove(&p.id);
                    moved.push((p, t, albums));
                }
                Err(e) => failed.push(format!("{}: {e}", p.name)),
            }
        }
        let gone: HashSet<i64> = moved.iter().map(|(p, ..)| p.id).collect();
        self.reload();
        let next = self.after_trash.take().filter(|id| self.by_id.contains_key(id));
        if self.selected.is_none_or(|id| gone.contains(&id)) {
            self.selected = next;
            self.picked = next.into_iter().collect();
        }
        if self.viewer.as_ref().is_some_and(|v| gone.contains(&v.id)) {
            match next {
                Some(id) => self.open_viewer(ctx, id),
                None => {
                    self.viewer = None;
                    if self.fullscreen {
                        self.set_fullscreen(ctx, false);
                    }
                }
            }
        }
        self.note = match (moved.len(), failed.first()) {
            (0, Some(e)) => format!("Couldn't move it to the Trash ({e})"),
            (_, Some(e)) => format!("{} couldn't be moved ({e})", failed.len()),
            _ => String::new(),
        };
        if !moved.is_empty() {
            self.undo = Some((moved, Instant::now()));
            self.rename_latest = false;
        }
    }

    /// Brings the last batch back from the Trash, with stars, edits, ratings and tags.
    fn undo_trash(&mut self) {
        // A rename made since the last delete is undone first (in the grid, where paths are not held).
        let grid = self.viewer.is_none() && self.compare.is_none() && !self.dupes.open;
        // Like the button, it is on offer for a short while only.
        if self.renamed.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs() >= 20) {
            self.renamed = None;
            self.rename_latest = false;
        }
        if grid && self.renamed.is_some() && (self.rename_latest || self.undo.is_none()) {
            self.undo_rename();
            return;
        }
        let Some((batch, _)) = self.undo.take() else { return };
        let (mut back, mut first) = (0, None);
        let mut errors = Vec::new();
        let mut stuck = Vec::new();
        let mut back_ids = Vec::new();
        for (p, t, albums) in batch {
            match t.restore() {
                Ok(()) => {
                    match self.lib.put_back(&p) {
                        Ok(id) => {
                            if let Err(e) = self.lib.rejoin(id, &albums) {
                                errors.push(e.to_string());
                            }
                            back_ids.push(id);
                            first = first.or(Some(id));
                        }
                        Err(e) => errors.push(e.to_string()),
                    }
                    back += 1;
                }
                Err(e) => {
                    errors.push(format!("{}: {e}", p.name));
                    stuck.push((p, t, albums)); // kept, so Undo can try again
                }
            }
        }
        if !stuck.is_empty() {
            self.undo = Some((stuck, Instant::now()));
        }
        self.reload();
        if let Some(id) = first {
            self.selected = Some(id);
            self.picked = back_ids.into_iter().filter(|id| self.by_id.contains_key(id)).collect();
        }
        self.note = match errors.first() {
            None => format!("Restored {back} photo{}", if back == 1 { "" } else { "s" }),
            Some(e) => format!("Restored {back}; {} couldn't come back ({e})", errors.len()),
        };
    }

    fn confirm_trash_window(&mut self, ctx: &egui::Context) {
        let Some(ids) = &self.confirm_trash else { return };
        let n = ids.len();
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Move to Trash")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 20.0, theme::accent().gamma_multiply(0.16));
                    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), Icon::Trash, theme::accent());
                    ui.add_space(theme::S1);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("Move {n} photos to the Trash?")).size(17.0).strong());
                        ui.label(theme::muted("Undo (Ctrl+Z) brings them back with their tags and ratings."));
                    });
                });
                ui.add_space(theme::S4);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    go = icons::button_sized(ui, Some(Icon::Trash), "Move to Trash", icons::Kind::Primary, 140.0).on_hover_text("Enter").clicked();
                    cancel = icons::button_sized(ui, None, "Cancel", icons::Kind::Secondary, 96.0).on_hover_text("Esc").clicked();
                });
            });
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if go || enter {
            let ids = self.confirm_trash.take().unwrap_or_default();
            self.start_trash(ctx, ids);
        } else if cancel || esc {
            self.confirm_trash = None;
        }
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

    fn start_compare(&mut self) {
        let ids = self.targets();
        if !compare::can_compare(ids.len()) {
            self.note = "Select 2 to 4 photos to compare them (Ctrl + click).".into();
            return;
        }
        self.flush_caption();
        let photos = &self.photos;
        self.compare = Some(Compare::new(ids.iter().filter_map(|id| self.by_id.get(id)).map(|&i| &photos[i])));
    }

    fn compare_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.status_bar(ui);
        let Some(c) = self.compare.as_mut() else { return };
        if !c.refresh(&self.photos, &self.by_id) {
            // The last one went to the Trash.
            self.compare = None;
            ctx.request_repaint();
            return;
        }
        c.poll(&ctx, &self.photos, &self.by_id);
        let mut action = c.ui(ui, &self.photos, &self.by_id, &self.textures);
        // Leaving returns to the grid with these photos still selected.
        self.picked = c.ids().into_iter().collect();
        self.selected = c.active_id();
        let Some(id) = self.selected else { return };
        if ctx.memory(|m| m.focused().is_none()) && self.confirm_trash.is_none() {
            let (star, del, undo) = ctx.input(|i| {
                let del = i.key_pressed(Key::Delete) || (i.key_pressed(Key::Backspace) && i.modifiers.command);
                let undo = i.key_pressed(Key::Z) && i.modifiers.command && !i.modifiers.shift;
                (i.key_pressed(Key::S) && i.modifiers.is_none(), del, undo)
            });
            if star {
                action = compare::Action::Star;
            }
            if del {
                action = compare::Action::Trash;
            }
            if undo {
                self.undo_trash();
            }
            self.mark_keys(&ctx, &[id]);
        }
        match action {
            compare::Action::None => {}
            compare::Action::Close => {
                self.compare = None;
                ctx.request_repaint();
            }
            compare::Action::Star => self.toggle_star(id),
            compare::Action::Trash => self.request_trash(&ctx, vec![id]),
        }
    }

    fn open_viewer(&mut self, ctx: &egui::Context, id: i64) {
        if let Some(&i) = self.by_id.get(&id) {
            let moved = self.viewer.as_ref().map(|v| v.last_move);
            let mut v = Viewer::open(id, self.photos[i].path.clone(), ctx);
            if let Some(t) = moved {
                v.last_move = t; // arrow keys don't pop the fullscreen controls back up
            }
            v.loupe_on = self.viewer.as_ref().is_some_and(|old| old.loupe_on);
            self.viewer = Some(v);
            self.selected = Some(id);
            self.picked = HashSet::from([id]);
        }
    }

    fn evict_textures(&mut self) {
        if self.textures.len() <= KEEP_TEXTURES + 100 {
            return;
        }
        // Never what is on screen now: a huge window can show more than KEEP_TEXTURES at once,
        // and dropping those would load them again every frame.
        let mut by_age: Vec<(u64, i64)> =
            self.textures.iter().filter(|(_, (_, used))| *used != self.frame).map(|(id, (_, used))| (*used, *id)).collect();
        by_age.sort_unstable();
        let extra = self.textures.len().saturating_sub(KEEP_TEXTURES);
        for (_, id) in by_age.iter().take(extra) {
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
        let mut action = v.ui(ui, photo, thumb.as_ref(), pos, self.order.len(), self.fullscreen);
        if matches!(action, Action::None)
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input(|i| i.key_pressed(Key::S) && i.modifiers.is_none())
        {
            action = Action::Star;
        }
        let (del, undo) = ctx.input(|i| {
            let del = i.key_pressed(Key::Delete) || (i.key_pressed(Key::Backspace) && i.modifiers.command);
            (del, i.key_pressed(Key::Z) && i.modifiers.command && !i.modifiers.shift)
        });
        if ctx.memory(|m| m.focused().is_none()) && self.confirm_trash.is_none() {
            if del {
                self.request_trash(&ctx, vec![id]);
            }
            if undo {
                self.undo_trash();
            }
            self.mark_keys(&ctx, &[id]);
        }
        match action {
            Action::None => {}
            Action::Close => {
                self.viewer = None;
                if self.fullscreen {
                    self.set_fullscreen(&ctx, false);
                }
            }
            Action::Fullscreen => self.set_fullscreen(&ctx, !self.fullscreen),
            Action::Slideshow => self.start_slideshow(&ctx),
            Action::Prev | Action::Next => {
                let step = if matches!(action, Action::Prev) { -1 } else { 1 };
                if let Some(next) = pos.and_then(|p| self.order.get((p as isize + step) as usize)).copied() {
                    self.open_viewer(&ctx, next);
                }
            }
            Action::Star => self.toggle_star(id),
            Action::Export => self.export_one(&ctx, id),
            Action::Trash => self.request_trash(&ctx, vec![id]),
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
        egui::CentralPanel::default().frame(Frame::new().fill(theme::bg())).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.2).max(theme::S4));
                let (r, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 44.0, theme::accent().gamma_multiply(0.14));
                icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(40.0, 40.0)), Icon::Photos, theme::accent());
                ui.add_space(theme::S3);
                ui.label(RichText::new("Welcome to Photoloft").size(30.0).strong().color(theme::text()));
                ui.add_space(theme::S1);
                ui.label(RichText::new("Your photos, at home on your computer.").size(16.0).color(theme::muted_color()));
                ui.label(theme::muted("Fast, simple and private. Nothing is uploaded, nothing is moved.").size(13.0));
                ui.add_space(theme::S4 + theme::S2);
                let pictures = paths::pictures_dir();
                if pictures.is_dir() {
                    if icons::primary_button(ui, Some(Icon::FolderPlus), "Add my Pictures folder").on_hover_text(pictures.display().to_string()).clicked() {
                        self.add_root(&ctx, &pictures.to_string_lossy());
                    }
                    ui.add_space(theme::S1);
                    ui.label(theme::muted(pictures.display().to_string()));
                    ui.add_space(theme::S4);
                    ui.label(theme::muted("or add another folder"));
                    ui.add_space(theme::S1);
                }
                ui.horizontal(|ui| {
                    let w = 360.0_f32.min(ui.available_width() - 120.0);
                    ui.add_space(((ui.available_width() - w - 80.0) / 2.0).max(0.0));
                    let field = ui.add(
                        TextEdit::singleline(&mut self.add_path)
                            .desired_width(w)
                            .min_size(vec2(w, icons::HIT))
                            .hint_text("Folder path"),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let kind = if pictures.is_dir() { icons::Kind::Secondary } else { icons::Kind::Primary };
                    if icons::button(ui, Some(Icon::Plus), "Add", kind).clicked() || enter {
                        let path = self.add_path.clone();
                        self.add_root(&ctx, &path);
                    }
                });
                ui.add_space(theme::S3);
                if icons::icon_text_button(ui, Icon::Photos, "Import from Google Photos").clicked() {
                    self.takeout.open = true;
                }
                ui.add_space(theme::S3);
                ui.label(theme::muted("Tip: you can also drop a folder onto this window."));
                if !self.note.is_empty() {
                    ui.add_space(theme::S3);
                    ui.label(RichText::new(&self.note).color(theme::accent()));
                }
            });
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top")
            .frame(Frame::new().fill(theme::panel()).inner_margin(theme::BAR_MARGIN))
            .show(ui, |ui| {
                // Below ~1180 px the named buttons fold to icons (their words move to the tooltip).
                let compact = ui.available_width() < 1180.0;
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    // In an album its name takes the wordmark's place, with the way back.
                    if let Some(name) = self.view_name() {
                        if icons::icon_button(ui, Icon::ArrowLeft, "Back to all photos (Esc)").clicked() {
                            self.show_view(None, false);
                        }
                        let name = RichText::new(name).size(15.0).strong().color(theme::accent());
                        ui.scope(|ui| {
                            ui.set_max_width(if compact { 110.0 } else { 200.0 });
                            ui.add(egui::Label::new(name).truncate());
                        });
                    } else {
                        ui.label(RichText::new("Photoloft").size(17.0).strong().color(theme::accent()));
                    }
                    ui.add_space(theme::S3);
                    let w = (ui.available_width() * 0.24).clamp(150.0, 280.0);
                    let search = ui.add(
                        TextEdit::singleline(&mut self.search)
                            .hint_text("Search names, tags, captions")
                            .margin(Margin { left: 30, right: 8, top: 7, bottom: 7 })
                            .desired_width(w),
                    );
                    let glass = Rect::from_center_size(pos2(search.rect.left() + 16.0, search.rect.center().y), vec2(14.0, 14.0));
                    let glass_color = if search.has_focus() { theme::text() } else { theme::muted_color() };
                    icons::paint(ui.painter(), glass, Icon::Search, glass_color);
                    if search.changed() {
                        self.groups_dirty = true;
                    }
                    if search.lost_focus() {
                        // Enter or Esc closed the search box: they are not meant for the photos too.
                        ui.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, Key::Enter);
                            i.consume_key(egui::Modifiers::NONE, Key::Escape);
                        });
                    }
                    if search.has_focus() && self.search.is_empty() {
                        egui::Area::new(egui::Id::unique("search-hint"))
                            .order(egui::Order::Tooltip)
                            .fixed_pos(search.rect.left_bottom() + vec2(0.0, 6.0))
                            .show(&ctx, |ui| {
                                theme::dialog_frame().inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                                    let hint = "Try: tag:beach  rating:>=4  label:red  year:2021";
                                    ui.add(egui::Label::new(theme::muted(hint)).extend());
                                });
                            });
                    }
                    if !self.search.is_empty() && icons::icon_button(ui, Icon::Close, "Clear search").clicked() {
                        self.search.clear();
                        self.groups_dirty = true;
                    }
                    if !self.search.trim().is_empty() && icons::icon_button(ui, Icon::Funnel, "Save as smart album").clicked() {
                        self.save_search();
                    }
                    let before = (self.sort_by, self.sort_desc, self.by_folder);
                    let (down, up) = self.sort_by.directions();
                    let dir = if self.sort_desc { down } else { up };
                    // The timeline is always by date taken; only the direction can change.
                    let (dir, sort_name) = if self.timeline {
                        let d = if self.sort_desc { "Newest first" } else { "Oldest first" };
                        (d, d)
                    } else {
                        (dir, self.sort_by.label())
                    };
                    let by = if self.timeline { "date taken".into() } else { self.sort_by.label().to_lowercase() };
                    let sort_tip = format!("Sort by {by}, {}", dir.to_lowercase());
                    let sort = if compact {
                        icons::icon_button(ui, Icon::Sort, &sort_tip)
                    } else {
                        icons::button(ui, Some(Icon::Sort), sort_name, icons::Kind::Ghost).on_hover_text(&sort_tip)
                    };
                    egui::Popup::menu(&sort).show(|ui| {
                        ui.set_min_width(210.0);
                        if !self.timeline {
                            icons::menu_heading(ui, "SORT BY");
                            for by in [SortBy::Taken, SortBy::Created, SortBy::Modified, SortBy::Name, SortBy::Size] {
                                if icons::menu_check(ui, self.sort_by == by, by.label()).clicked() {
                                    self.sort_by = by;
                                }
                            }
                            icons::menu_separator(ui);
                        }
                        let (down, up) = if self.timeline { SortBy::Taken.directions() } else { self.sort_by.directions() };
                        if icons::menu_check(ui, self.sort_desc, down).clicked() {
                            self.sort_desc = true;
                        }
                        if icons::menu_check(ui, !self.sort_desc, up).clicked() {
                            self.sort_desc = false;
                        }
                        if !self.timeline {
                            icons::menu_separator(ui);
                            if icons::menu_check(ui, self.by_folder, "Group by folder").clicked() {
                                self.by_folder = !self.by_folder;
                            }
                        }
                    });
                    if before != (self.sort_by, self.sort_desc, self.by_folder) {
                        self.groups_dirty = true;
                        self.lib.set_setting("sort_by", self.sort_by.key());
                        self.lib.set_setting("sort_desc", if self.sort_desc { "1" } else { "0" });
                        self.lib.set_setting("by_folder", if self.by_folder { "1" } else { "0" });
                    }
                    self.grouping_switch(ui);
                    let star_icon = if self.starred_only { Icon::StarFilled } else { Icon::Star };
                    if icons::icon_toggle(ui, star_icon, self.starred_only, "Show starred photos only").clicked() {
                        self.starred_only = !self.starred_only;
                        self.groups_dirty = true;
                    }
                    let tip = "Play the selection, or everything shown, full screen";
                    if icons::adaptive_button(ui, Icon::Play, "Slideshow", tip, compact, icons::Kind::Primary).clicked() {
                        self.start_slideshow(&ctx);
                    }
                    ui.add_enabled_ui(compare::can_compare(self.picked.len()), |ui| {
                        let tip = "Compare 2 to 4 selected photos side by side (C)";
                        // Its label only when the right-hand side (size slider, Backup, Duplicates,
                        // Info, More) still has its room after it; otherwise the icon with a tooltip.
                        let tight = compact || ui.available_width() < 640.0;
                        let button = icons::adaptive_button(ui, Icon::Compare, "Compare", tip, tight, icons::Kind::Secondary);
                        if button.on_disabled_hover_text(tip).clicked() {
                            self.start_compare();
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let more = icons::icon_button(ui, Icon::More, "More: folders, rescan, settings, about");
                        let busy = self.scan_rx.is_some();
                        egui::Popup::menu(&more).show(|ui| {
                            ui.set_min_width(220.0);
                            if icons::menu_item(ui, Some(Icon::Folder), "Folders Photoloft watches…", "").clicked() {
                                self.show_folders = true;
                            }
                            if ui.add_enabled_ui(!busy, |ui| icons::menu_item(ui, Some(Icon::Refresh), "Look for new photos", "")).inner.clicked() {
                                self.start_scan(&ctx);
                            }
                            if icons::menu_item(ui, Some(Icon::Photos), "Import from Google Photos…", "").clicked() {
                                self.takeout.open = true;
                            }
                            icons::menu_separator(ui);
                            if icons::menu_item(ui, Some(Icon::Sun), "Settings…", "Ctrl+,").clicked() {
                                self.show_settings = true;
                            }
                            if icons::menu_item(ui, Some(Icon::Heart), "About Photoloft", "").clicked() {
                                self.show_about = true;
                            }
                        });
                        if icons::icon_toggle(ui, Icon::Info, self.show_info, "Photo details (I)").clicked() {
                            self.show_info = !self.show_info;
                        }
                        icons::toolbar_separator(ui);
                        let k = icons::Kind::Secondary;
                        if icons::adaptive_button(ui, Icon::Duplicates, "Duplicates", "Find copies and near-copies", compact, k).clicked() {
                            self.dupes.open = true;
                        }
                        if icons::adaptive_button(ui, Icon::Backup, "Backup", "Copy your photos to a drive or folder", compact, k).clicked() {
                            self.backup.open = true;
                        }
                        icons::toolbar_separator(ui);
                        // Thumbnail size: a small photo, the slider, a big photo (Ctrl + wheel too).
                        let big = ui.allocate_exact_size(vec2(18.0, icons::HIT), Sense::hover()).0;
                        icons::paint(ui.painter(), Rect::from_center_size(big.center(), vec2(16.0, 16.0)), Icon::Photo, theme::muted_color());
                        ui.spacing_mut().slider_width = if compact { 64.0 } else { 96.0 };
                        ui.spacing_mut().interact_size.y = 18.0;
                        ui.visuals_mut().selection.bg_fill = theme::ACCENT_DEEP; // the slider's filled part
                        ui.add(egui::Slider::new(&mut self.cell, 110.0..=300.0).show_value(false).handle_shape(egui::style::HandleShape::Circle))
                            .on_hover_text("Thumbnail size (Ctrl + mouse wheel)");
                        let small = ui.allocate_exact_size(vec2(12.0, icons::HIT), Sense::hover()).0;
                        icons::paint(ui.painter(), Rect::from_center_size(small.center(), vec2(11.0, 11.0)), Icon::Photo, theme::muted_color());
                        if busy {
                            ui.add_space(theme::S2);
                            ui.spinner().on_hover_text("Looking for photos…");
                        }
                    });
                });
            });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(Frame::new().fill(theme::panel()).inner_margin(Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(icons::HIT);
                    let shown: usize = self.groups.iter().map(|g| g.items.len()).sum();
                    let folders = if self.smart.is_some() {
                        "in this smart album".into()
                    } else if self.album.is_some() {
                        "in this album".into()
                    } else if self.marks.view.is_some() {
                        "with this tag".into()
                    } else {
                        format!("· {}", words(self.side_folders.len(), "folder"))
                    };
                    ui.label(theme::muted(format!("{} {folders}", photos_word(shown))));
                    if let Some(months) = self.visible_months.as_ref().filter(|_| !self.dupes.open) {
                        ui.label(theme::muted("·"));
                        ui.label(RichText::new(months).size(12.0));
                    }
                    if let Some(progress) = self.backup.progress() {
                        ui.label(theme::muted("·"));
                        ui.label(RichText::new(progress).size(12.0).color(theme::accent()));
                        if icons::icon_button(ui, Icon::Close, "Stop the backup").clicked() {
                            self.backup.cancel();
                        }
                    } else if let Some(hint) = self.backup.overdue() {
                        ui.label(theme::muted("·"));
                        if ui.add(Button::new(theme::muted(hint)).frame(false)).on_hover_text("Open Backup").clicked() {
                            self.backup.open = true;
                        }
                    }
                    if let Some(progress) = self.takeout.progress() {
                        ui.label(theme::muted("·"));
                        ui.label(RichText::new(progress).size(12.0).color(theme::accent()));
                        if icons::icon_button(ui, Icon::Close, "Stop the import").clicked() {
                            self.takeout.cancel();
                        }
                    }
                    if let Some(r) = &self.exporting {
                        let (at, total) = r.progress();
                        ui.label(theme::muted("·"));
                        ui.label(RichText::new(format!("Exporting {at} of {total}…")).size(12.0).color(theme::accent()));
                        if icons::icon_button(ui, Icon::Close, "Stop exporting").clicked() {
                            r.cancel();
                        }
                    } else if self.rename_latest && self.renamed.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs() < 20) {
                        ui.label(theme::muted("·"));
                        ui.label(RichText::new(&self.note).size(12.0));
                        if icons::button(ui, Some(Icon::Undo), "Undo rename", icons::Kind::Ghost).on_hover_text("Old names back (Ctrl+Z)").clicked() {
                            self.undo_rename();
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(20));
                    } else if let Some((batch, _)) = self.undo.as_ref().filter(|(_, at)| at.elapsed().as_secs() < 20) {
                        let n = batch.len();
                        let undoable = batch.iter().all(|(_, t, _)| t.can_undo());
                        ui.label(theme::muted("·"));
                        let what = if n == 1 { batch[0].0.name.clone() } else { format!("{n} photos") };
                        ui.label(RichText::new(format!("Moved {what} to the Trash")).size(12.0));
                        if undoable {
                            if icons::button(ui, Some(Icon::Undo), "Undo", icons::Kind::Ghost).on_hover_text("Put them back (Ctrl+Z)").clicked() {
                                self.undo_trash();
                            }
                        } else {
                            ui.label(theme::muted("(restore from the Recycle Bin)"));
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(20));
                    } else if self.trashing.is_some() {
                        ui.label(theme::muted("·"));
                        ui.spinner();
                        ui.label(theme::muted("Moving to the Trash…"));
                    } else if !self.note.is_empty() {
                        ui.label(theme::muted("·"));
                        ui.label(theme::muted(&self.note));
                    }
                    let ctx = ui.ctx().clone();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // These act on the grid, which the Duplicates screen covers.
                        if self.dupes.open || self.compare.is_some() {
                            return;
                        }
                        let n = self.picked.len();
                        if n > 1 {
                            let ids = self.targets();
                            if icons::icon_button(ui, Icon::Close, "Clear the selection (Esc)").clicked() {
                                self.clear_selection();
                            }
                            let compact = ui.available_width() < 620.0;
                            let trash = icons::adaptive_button(ui, Icon::Trash, "Move to Trash", "Delete key · Undo with Ctrl+Z", compact, icons::Kind::Secondary);
                            if trash.clicked() {
                                self.request_trash(&ctx, ids.clone());
                            }
                            if icons::adaptive_button(ui, Icon::Export, "Export", "Save copies of these photos", compact, icons::Kind::Secondary).clicked() {
                                self.export_many(&ctx, &ids);
                            }
                            icons::toolbar_separator(ui);
                            if icons::icon_button(ui, Icon::RotateRight, "Rotate right").clicked() {
                                self.rotate_many(&ids, 1);
                            }
                            if icons::icon_button(ui, Icon::RotateLeft, "Rotate left").clicked() {
                                self.rotate_many(&ids, 3);
                            }
                            if icons::icon_button(ui, Icon::Star, "Star or unstar (S)").clicked() {
                                self.star_many(&ids);
                            }
                            ui.label(RichText::new(format!("{n} selected")).size(12.5).color(theme::accent()));
                        } else {
                            if icons::icon_button(ui, Icon::SelectAll, "Select all (Ctrl+A)").clicked() {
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

    fn dupes_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let folder = self.current_group.filter(|_| self.by_folder && !self.timeline).and_then(|g| self.groups.get(g)).map(|g| {
            (g.name.clone(), g.items.iter().map(|&i| self.photos[i].id).collect())
        });
        let selection = if self.picked.len() > 1 { self.targets() } else { Vec::new() };
        let shared = dupes_ui::Shared {
            photos: &self.photos,
            by_id: &self.by_id,
            textures: &mut self.textures,
            pending: &mut self.pending,
            failed: &self.failed,
            thumbs: &self.thumbs,
            infos: &mut self.infos,
            frame: self.frame,
            trashing: self.trashing.is_some(),
            modal: self.confirm_trash.is_some() || self.show_about || self.show_settings || self.show_folders || self.backup.open || self.takeout.open,
        };
        match self.dupes.show(ui, shared, &dupes_ui::Choices { folder, selection }) {
            dupes_ui::Action::None => {}
            dupes_ui::Action::Open(id) => self.open_viewer(&ctx, id),
            dupes_ui::Action::Trash(ids) => self.request_trash(&ctx, ids),
            dupes_ui::Action::Undo => self.undo_trash(),
        }
    }

    fn folder_list(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("folders")
            .default_size(236.0)
            .min_size(170.0)
            .frame(Frame::new().fill(theme::panel()).inner_margin(Margin { left: 8, right: 8, top: 12, bottom: 8 }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let stars = self.photos.iter().filter(|p| p.star).count();
                side_heading(ui, "Library");
                let all = !self.starred_only && self.view_name().is_none();
                if side_row(ui, Icon::Photos, "All photos", self.photos.len(), all, true).clicked() {
                    self.show_view(None, false);
                }
                if side_row(ui, Icon::Star, "Starred", stars, self.starred_only, true).clicked() {
                    self.show_view(None, true);
                }
                ui.add_space(theme::S3);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.album_list(ui);
                    self.smart_list(ui);
                    ui.add_space(theme::S3);
                    self.tag_list(ui);
                    ui.add_space(theme::S3);
                    side_heading(ui, "Folders");
                    // A soft pill behind the folder in view; it glides when that changes.
                    let pill = ui.painter().add(egui::Shape::Noop);
                    let top = ui.max_rect().top();
                    let changed = self.sidebar_group != self.current_group;
                    let mut target = None;
                    let mut jump = None;
                    for (folder, fname, fcount) in &self.side_folders {
                        // The folder in view is only marked while the grid is grouped by folder.
                        let gi = (!self.timeline).then(|| self.groups.iter().position(|g| &g.folder == folder)).flatten();
                        let here = gi.is_some() && self.current_group == gi;
                        let resp = side_row(ui, Icon::Folder, fname, *fcount, here, false).on_hover_text(folder.as_str());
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
                        // In an album or one flat list, a folder click goes back to folders and glides there.
                        if !self.by_folder || self.timeline || self.view_name().is_some() {
                            self.set_timeline(false);
                            self.to_top = false;
                            self.album = None;
                            self.marks.view = None;
                            self.smart = None;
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
                            egui::Shape::rect_filled(rect, theme::RADIUS, theme::accent().gamma_multiply(0.16)),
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
            .frame(Frame::new().fill(theme::panel()).inner_margin(Margin { left: 16, right: 8, top: 8, bottom: 12 }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Info").size(16.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::icon_button(ui, Icon::Close, "Close details (I)").clicked() {
                            self.show_info = false;
                        }
                    });
                });
                ui.add_space(theme::S2);
                let n = self.picked.len();
                if n > 1 {
                    let ids = self.targets();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.label(RichText::new(format!("{n} photos selected")).size(14.5).strong());
                        ui.add_space(10.0);
                        self.info_marks(ui, &ids);
                        self.info_tags(ui, &ids);
                        ui.label(theme::muted("Click one photo to see its details."));
                    });
                    return;
                }
                let Some(i) = self.selected.and_then(|id| self.by_id.get(&id)).copied() else {
                    ui.add_space(theme::S4);
                    icons::empty_state(ui, Icon::Info, "No photo selected", "Click a photo to see its size, camera and more.");
                    return;
                };
                let p = self.photos[i].clone();
                let inf = self.infos.entry(p.id).or_insert_with(|| info::read(&p.path)).clone();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&p.name).size(14.5).strong()).wrap());
                    ui.add_space(10.0);
                    self.info_marks(ui, &[p.id]);
                    self.info_caption(ui, &p);
                    self.info_tags(ui, &[p.id]);
                    let row = |ui: &mut egui::Ui, k: &str, v: String| {
                        ui.label(theme::section(k));
                        ui.add(egui::Label::new(v).wrap());
                        ui.add_space(theme::S2);
                    };
                    row(ui, "Taken", pretty_date(&p.taken));
                    if inf.width > 0 {
                        let mp = inf.width as f64 * inf.height as f64 / 1e6;
                        row(ui, "Size", format!("{} × {} px  ·  {mp:.1} MP", inf.width, inf.height));
                    }
                    let kind = if inf.format.is_empty() { String::new() } else { format!("{}  ·  ", inf.format) };
                    row(ui, "File", format!("{kind}{}", info::pretty_bytes(inf.bytes)));
                    if formats::kind(&p.path) == formats::Kind::Raw {
                        row(ui, "Shown", "Preview from the camera".into());
                    }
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
                    ui.add_space(theme::S1);
                    ui.horizontal_wrapped(|ui| {
                        if icons::icon_text_button(ui, Icon::FolderOpen, "Show in folder").clicked() {
                            open_link(&p.folder);
                        }
                        if icons::icon_button_kind(ui, Icon::Copy, "Copy the file's path", icons::Kind::Secondary).clicked() {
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
        let mut dragged = None;
        let in_album = self.album.is_some();
        let mut rated = None;
        let mods = ctx.input(|i| i.modifiers);
        // Ctrl + mouse wheel (or a pinch) resizes the thumbnails, like the Size slider.
        let pinch = ctx.input(|i| i.zoom_delta());
        if (pinch - 1.0).abs() > 1e-4 && ctx.memory(|m| m.focused().is_none()) {
            self.cell = (self.cell * pinch).clamp(110.0, 300.0);
        }
        egui::CentralPanel::default().frame(Frame::new().fill(theme::bg())).show(ui, |ui| {
            if self.groups.is_empty() {
                self.visible_months = None;
                ui.add_space((ui.available_height() * 0.3).max(theme::S4));
                if self.scan_rx.is_some() {
                    icons::empty_state(ui, Icon::Search, "Looking for photos…", "They appear here as they are found.");
                } else if self.photos.is_empty() {
                    icons::empty_state(ui, Icon::FolderPlus, "No photos in these folders yet", "Add a folder that has photos in it, or drop one onto this window.");
                    ui.add_space(theme::S3);
                    ui.vertical_centered(|ui| {
                        if icons::icon_text_button(ui, Icon::Folder, "Choose folders…").clicked() {
                            self.show_folders = true;
                        }
                    });
                } else if in_album && self.album_ids.is_empty() {
                    icons::empty_state(ui, Icon::Album, "This album is empty", "Drag photos onto it in the sidebar, or right-click photos and choose Add to album");
                    ui.add_space(theme::S3);
                    ui.vertical_centered(|ui| {
                        if icons::icon_text_button(ui, Icon::Photos, "Show all photos").clicked() {
                            self.show_view(None, false);
                        }
                    });
                } else if self.smart.is_some() && self.search.is_empty() {
                    icons::empty_state(ui, Icon::Funnel, "No photos match this smart album", "Right-click it in the sidebar and choose Edit search.");
                    ui.add_space(theme::S3);
                    ui.vertical_centered(|ui| {
                        if icons::icon_text_button(ui, Icon::Photos, "Show all photos").clicked() {
                            self.show_view(None, false);
                        }
                    });
                } else if self.marks.view.is_some() && self.search.is_empty() {
                    icons::empty_state(ui, Icon::Tag, "No photos have this tag", "Select photos, then press Ctrl+K to tag them.");
                    ui.add_space(theme::S3);
                    ui.vertical_centered(|ui| {
                        if icons::icon_text_button(ui, Icon::Photos, "Show all photos").clicked() {
                            self.show_view(None, false);
                        }
                    });
                } else {
                    let help = if self.starred_only { "Nothing is starred here yet. Press S on a photo to star it." } else { "Try a shorter word, or clear the search." };
                    icons::empty_state(ui, Icon::Search, "No photos match", help);
                    ui.add_space(theme::S3);
                    ui.vertical_centered(|ui| {
                        if icons::icon_text_button(ui, Icon::Photos, "Show all photos").clicked() {
                            self.search.clear();
                            self.show_view(None, false);
                        }
                    });
                }
                return;
            }
            let cell = self.cell;
            let mut space = ui.available_rect_before_wrap();
            // The timeline keeps a strip free on the right for its scrubber.
            let strip = self.timeline.then(|| {
                let strip = Rect::from_min_max(pos2(space.right() - app_timeline::SCRUBBER, space.top()), space.max);
                space.max.x = strip.left();
                strip
            });
            let width = space.width() - PAD * if strip.is_some() { 1.0 } else { 2.0 };
            let cols = (((width + GAP) / (cell + GAP)).floor() as usize).max(1);
            let rows = match self.rows.take().filter(|r| r.cols == cols && r.cell == cell) {
                Some(rows) => rows,
                None => app_timeline::Rows::of(&self.groups, cols, cell),
            };
            let total = rows.total;
            let view_height = space.height();
            let mut jump = self.grid_keys(&ctx, &rows, view_height);
            let scrubber = strip.filter(|_| total > view_height).map(|strip| {
                let (scrubber, to) = app_timeline::Scrubber::interact(ui, strip, &rows, self.grid_offset);
                jump = to.or(jump);
                scrubber
            });

            let now = Instant::now();
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(to) = jump {
                area = area.vertical_scroll_offset(to.clamp(0.0, (total - view_height).max(0.0)));
                self.glide = None;
                self.arrive = None;
            }
            if self.timeline {
                // The scrubber is the scrollbar here.
                area = area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            }
            if std::mem::take(&mut self.to_top) {
                area = area.vertical_scroll_offset(0.0);
                self.glide = None;
            }
            if let Some(gi) = self.scroll_to.take() {
                if gi < rows.tops.len() {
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
                let to = rows.tops[gi].min((total - view_height).max(0.0));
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
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(space));
            let out = area.show_viewport(&mut inner, |ui, view| {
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
                for gi in rows.visible(view.min.y, view.max.y) {
                    let g = &self.groups[gi];
                    let top = rows.tops[gi];
                    let head = origin + vec2(PAD, top);
                    // Arriving here: the title settles from coral, the photos rise in one after another.
                    let arrive_t = arriving.filter(|(ag, _)| *ag == gi).map(|(_, t)| t);
                    let (title_color, title_lift) = match arrive_t {
                        Some(t) => {
                            let a = ease_out((t / 0.6).min(1.0));
                            (theme::accent().lerp_to_gamma(theme::text(), a), (1.0 - a) * 8.0)
                        }
                        None => (theme::text(), 0.0),
                    };
                    if let Some(day) = g.day {
                        if day.first_of_month {
                            let month = app_timeline::month_label(day.month);
                            painter.text(head + vec2(0.0, 26.0), Align2::LEFT_CENTER, month, FontId::proportional(22.0), theme::text());
                        }
                        let at = pos2(head.x, origin.y + rows.body[gi] - 14.0);
                        painter.text(at, Align2::LEFT_CENTER, &g.name, FontId::proportional(13.5), theme::muted_color());
                    } else {
                        painter.text(head + vec2(0.0, 16.0 + title_lift), Align2::LEFT_CENTER, &g.name, FontId::proportional(18.0), title_color);
                        let sub = format!("{}  ·  {}", pretty_date(&g.newest), photos_word(g.items.len()));
                        painter.text(head + vec2(0.0, 37.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), theme::muted_color());
                    }

                    for k in rows.items(gi, view.min.y, view.max.y) {
                        let pi = g.items[k];
                        let y0 = rows.body[gi] + (k / cols) as f32 * (cell + GAP);
                        let x0 = PAD + (k % cols) as f32 * (cell + GAP);
                        let rect = Rect::from_min_size(origin + vec2(x0, y0), vec2(cell, cell));
                        let p = &self.photos[pi];
                        let resp = ui.interact(rect, ui.scope_id().with(("thumb", p.id)), Sense::click_and_drag());
                        let hover = ctx.animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.16);
                        if hover > 0.0 {
                            painter.rect_filled(rect, theme::RADIUS, theme::hover().gamma_multiply(hover));
                        }
                        over_photo |= resp.hovered();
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
                            painter.rect_filled(img_rect, theme::RADIUS_SM, theme::card());
                            let heic = formats::kind(&p.path) == formats::Kind::Heic;
                            let (icon, label) = if heic { (Icon::Photo, "HEIC") } else { (Icon::Warning, "Can't open") };
                            icons::paint(&painter, Rect::from_center_size(img_rect.center() - vec2(0.0, 9.0), vec2(20.0, 20.0)), icon, theme::muted_color());
                            painter.text(img_rect.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, label, FontId::proportional(11.5), theme::muted_color());
                        } else {
                            painter.rect_filled(img_rect, theme::RADIUS_SM, theme::card());
                            let asked = self.pending.get(&p.id).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(4));
                            if !asked {
                                self.pending.insert(p.id, now);
                                self.thumbs.request(Job { id: p.id, path: p.path.clone(), mtime: p.mtime, edits: p.edits.clone() });
                            }
                        }
                        let picked = self.picked.contains(&p.id);
                        if picked {
                            painter.rect_filled(rect, theme::RADIUS, theme::accent().gamma_multiply(0.16));
                            let width = if self.selected == Some(p.id) { 2.5 } else { 1.5 };
                            painter.rect_stroke(img_rect.expand(3.0), 5.0, Stroke::new(width, theme::accent()), StrokeKind::Outside);
                        }
                        if p.star {
                            let c = img_rect.right_bottom() - vec2(13.0, 13.0);
                            painter.circle_filled(c, 10.0, Color32::from_black_alpha(150));
                            icons::paint_star(&painter, c, 6.0, theme::ACCENT_ON_DARK);
                        }
                        let pointer = resp.hover_pos().filter(|_| self.band.is_none());
                        app_tags::badges(&painter, img_rect, p, pointer);
                        if resp.clicked() {
                            let strip = app_tags::rating_strip(img_rect, p.star);
                            match resp.interact_pointer_pos().filter(|at| strip.contains(*at) && !mods.command && !mods.shift) {
                                Some(at) => {
                                    let n = app_tags::star_at(strip, at.x);
                                    rated = Some((p.id, if n == p.rating { 0 } else { n }));
                                }
                                None => clicked = Some(Some(p.id)),
                            }
                        }
                        if resp.drag_started_by(egui::PointerButton::Primary) {
                            dragged = Some(p.id);
                        }
                        if resp.secondary_clicked() {
                            right_clicked = Some(p.id);
                        }
                        let (id, star, marks) = (p.id, p.star, (p.rating, p.label));
                        let many = picked && n_picked > 1;
                        resp.context_menu(|ui| {
                            ui.set_min_width(230.0);
                            let what = if many { format!(" {n_picked} photos") } else { String::new() };
                            if !many && icons::menu_item(ui, Some(Icon::Photo), "Open", "Enter").clicked() {
                                menu = Some(Menu::Open(id));
                            }
                            let star_text = if many { format!("Star{what}") } else if star { "Remove star".into() } else { "Star".into() };
                            let star_icon = if star && !many { Icon::StarFilled } else { Icon::Star };
                            if icons::menu_item(ui, Some(star_icon), &star_text, "S").clicked() {
                                menu = Some(Menu::Star);
                            }
                            if icons::menu_item(ui, Some(Icon::Rename), "Rename…", "F2").clicked() {
                                menu = Some(Menu::Rename);
                            }
                            app_tags::mark_menu(ui, (!many).then_some(marks), &mut menu);
                            app_albums::add_to_menu(ui, &self.albums, &mut menu);
                            if in_album && icons::menu_item(ui, Some(Icon::Close), &format!("Remove from album{what}"), "").clicked() {
                                menu = Some(Menu::RemoveFromAlbum);
                            }
                            icons::menu_separator(ui);
                            if icons::menu_item(ui, Some(Icon::RotateLeft), &format!("Rotate left{what}"), "").clicked() {
                                menu = Some(Menu::Rotate(3));
                            }
                            if icons::menu_item(ui, Some(Icon::RotateRight), &format!("Rotate right{what}"), "").clicked() {
                                menu = Some(Menu::Rotate(1));
                            }
                            let export = format!("Export a copy{}", if many { format!("… of{what}") } else { String::new() });
                            if icons::menu_item(ui, Some(Icon::Export), &export, "").clicked() {
                                menu = Some(Menu::Export);
                            }
                            icons::menu_separator(ui);
                            if !many {
                                if icons::menu_item(ui, Some(Icon::FolderOpen), "Show in folder", "").clicked() {
                                    menu = Some(Menu::ShowFolder(id));
                                }
                                if icons::menu_item(ui, Some(Icon::Copy), "Copy path", "").clicked() {
                                    menu = Some(Menu::CopyPath(id));
                                }
                            }
                            if icons::menu_item(ui, Some(Icon::Info), "Properties", "I").clicked() {
                                menu = Some(Menu::Info);
                            }
                            if icons::menu_item(ui, Some(Icon::SelectAll), "Select all", "Ctrl+A").clicked() {
                                menu = Some(Menu::SelectAll);
                            }
                            icons::menu_separator(ui);
                            let trash = format!("Move to Trash{what}");
                            if icons::menu_item_danger(ui, Icon::Trash, &trash, "Del").on_hover_text("Undo with Ctrl+Z").clicked() {
                                menu = Some(Menu::Trash);
                            }
                            if menu.is_some() {
                                ui.close();
                            }
                        });
                        if resp.double_clicked() && rated.is_none() {
                            opened = Some(p.id);
                        }
                    }
                }

                // Drag-select: everything the box touches (plus what was selected before, with Ctrl/Shift).
                if let Some((start, keep)) = &self.band {
                    if let Some(now) = ui.ctx().pointer_latest_pos().filter(|_| back.dragged()) {
                        let boxed = Rect::from_two_pos(start.to_pos2(), (now - origin).to_pos2());
                        let mut picked = keep.clone();
                        for gi in rows.visible(boxed.min.y, boxed.max.y) {
                            for k in rows.items(gi, boxed.min.y, boxed.max.y) {
                                let pi = self.groups[gi].items[k];
                                let y0 = rows.body[gi] + (k / cols) as f32 * (cell + GAP);
                                let x0 = PAD + (k % cols) as f32 * (cell + GAP);
                                if boxed.intersects(Rect::from_min_size(pos2(x0, y0), vec2(cell, cell))) {
                                    picked.insert(self.photos[pi].id);
                                }
                            }
                        }
                        self.picked = picked;
                        let shown = boxed.translate(origin.to_vec2());
                        painter.rect(shown, 3.0, theme::accent().gamma_multiply(0.12), Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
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
            if self.timeline {
                self.current_group = None;
            } else if self.glide.is_none() {
                let at = self.grid_offset + 24.0;
                let bottom = self.grid_offset >= out.content_size.y - out.inner_rect.height() - 2.0;
                let tops = &rows.tops;
                self.current_group = if bottom { Some(tops.len() - 1) } else { tops.iter().rposition(|&t| t <= at).or(Some(0)) };
            }
            if let Some(s) = scrubber {
                s.paint(ui, &rows, &self.groups, &self.years, self.grid_offset);
            }
            self.note_months(&ctx, &rows, view_height);
            self.rows = Some(rows);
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
        if let Some(id) = dragged {
            self.start_drag(&ctx, id);
        }
        // A star clicked on a selected photo rates the whole selection.
        if let Some((id, rating)) = rated {
            if !self.picked.contains(&id) {
                self.picked = HashSet::from([id]);
            }
            self.selected = Some(id);
            self.rate(&self.targets(), rating);
        }
        match menu {
            Some(Menu::Rate(n)) => self.rate(&self.targets(), n),
            Some(Menu::Label(n)) => self.set_label(&self.targets(), n),
            Some(Menu::AddTag) => self.ask_for_tag(),
            Some(Menu::AddTo(album)) => self.add_to_album(album, &self.targets()),
            Some(Menu::NewAlbum) => self.name_new_album(self.targets()),
            Some(Menu::RemoveFromAlbum) => self.remove_from_album(),
            Some(Menu::Open(id)) => opened = Some(id),
            Some(Menu::Star) => self.star_many(&self.targets()),
            Some(Menu::Rename) => self.ask_rename(),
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
            Some(Menu::Trash) => self.request_trash(&ctx, self.targets()),
            None => {}
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        let dialog = self.confirm_trash.is_some() || self.export_dialog.is_some() || self.confirm_delete_album.is_some() || self.marks.confirm_delete.is_some() || self.renaming.is_some() || self.show_settings;
        if !typing && !dialog {
            let (del, undo) = ctx.input(|i| {
                let del = i.key_pressed(Key::Delete) || (i.key_pressed(Key::Backspace) && i.modifiers.command);
                (del, i.key_pressed(Key::Z) && i.modifiers.command && !i.modifiers.shift)
            });
            if del && self.confirm_trash.is_none() {
                self.request_trash(&ctx, self.targets());
            }
            if undo {
                self.undo_trash();
            }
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
            self.mark_keys(&ctx, &self.targets());
            if ctx.input(|i| i.key_pressed(Key::K) && i.modifiers.command) && !self.picked.is_empty() {
                self.ask_for_tag();
            }
            if ctx.input(|i| i.key_pressed(Key::F2)) {
                self.ask_rename();
            }
            if esc {
                // Esc drops the selection first, then leaves the album or tag.
                if self.picked.is_empty() && self.view_name().is_some() {
                    self.show_view(None, false);
                } else {
                    self.clear_selection();
                }
            }
            if info {
                self.show_info = !self.show_info;
            }
            if ctx.input(|i| i.key_pressed(Key::C) && i.modifiers.is_none()) {
                self.start_compare();
                ctx.request_repaint();
            }
        }
        if let Some(id) = opened {
            self.open_viewer(&ctx, id);
        }
        self.over_photo = over_photo;
    }

    /// Opens the Info panel with the keyboard in the tag box.
    fn ask_for_tag(&mut self) {
        self.show_info = true;
        self.marks.focus_input = true;
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        egui::Window::new("About Photoloft")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), Layout::right_to_left(Align::Min), |ui| {
                    if icons::icon_button(ui, Icon::Close, "Close (Esc)").clicked() {
                        open = false;
                    }
                });
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 32.0, theme::accent().gamma_multiply(0.14));
                    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(30.0, 30.0)), Icon::Photos, theme::accent());
                    ui.add_space(theme::S2);
                    ui.label(RichText::new("Photoloft").size(22.0).strong());
                    ui.label(theme::muted(format!("Version {}", env!("CARGO_PKG_VERSION"))));
                    ui.add_space(theme::S2);
                    ui.label("Your photos, at home on your computer.");
                    ui.label(theme::muted("A love letter to Picasa. Free and open source (MIT)."));
                    ui.add_space(theme::S3);
                    if icons::button_sized(ui, Some(Icon::Star), "Star on GitHub", icons::Kind::Primary, 220.0).clicked() {
                        open_link("https://github.com/saikatnjm/photoloft");
                    }
                    ui.add_space(theme::S2);
                    if icons::button_sized(ui, Some(Icon::Coffee), "Buy me a coffee", icons::Kind::Secondary, 220.0).clicked() {
                        open_link("https://buymeacoffee.com/njmsaikat");
                    }
                    ui.add_space(theme::S3);
                    self.update_toggle(ui);
                    ui.add_space(theme::S2);
                    ui.label(theme::muted("Not affiliated with Google."));
                });
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            open = false;
        }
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
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, icons::HIT), Sense::hover());
                    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), Icon::Folder, theme::accent());
                    ui.label(RichText::new("Folders Photoloft watches").size(18.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::icon_button(ui, Icon::Close, "Close (Esc)").clicked() {
                            open = false;
                        }
                    });
                });
                ui.add_space(theme::S1);
                ui.label(theme::muted("Photoloft shows the photos in these folders and all their subfolders. Files stay where they are.").size(13.0));
                ui.add_space(theme::S3);
                let roots = self.lib.roots();
                if roots.is_empty() {
                    ui.label(theme::muted("No folders yet. Add one below."));
                }
                for root in roots {
                    Frame::new().fill(theme::card()).corner_radius(theme::RADIUS).inner_margin(Margin { left: 12, right: 4, top: 4, bottom: 4 }).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, icons::HIT), Sense::hover());
                            icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(15.0, 15.0)), Icon::Folder, theme::muted_color());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icons::icon_button(ui, Icon::Close, "Stop watching this folder (files are not touched)").clicked() {
                                    remove = Some(root.clone());
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(egui::Label::new(RichText::new(&root).size(13.0)).truncate()).on_hover_text(&root);
                                });
                            });
                        });
                    });
                    ui.add_space(theme::S1);
                }
                ui.add_space(theme::S3);
                ui.label(theme::section("Add a folder"));
                ui.add_space(theme::S1);
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 132.0;
                    let field = ui.add(
                        TextEdit::singleline(&mut self.add_path)
                            .desired_width(w)
                            .min_size(vec2(w, icons::HIT))
                            .hint_text("Folder path"),
                    );
                    add = icons::button_sized(ui, Some(Icon::FolderPlus), "Add folder", icons::Kind::Primary, 120.0).clicked()
                        || (field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                });
                ui.add_space(theme::S2);
                ui.label(theme::muted("Tip: you can also drop a folder onto the window."));
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) && ctx.memory(|m| m.focused().is_none()) {
            open = false;
        }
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
    /// Also runs while the window is hidden, so a backup finishes and starts on time.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(note) = self.backup.poll(&self.lib) {
            self.note = note;
        }
        if let Some((note, dest, stars)) = self.takeout.poll() {
            self.finish_import(ctx, note, dest, stars);
        }
        let ready = self.scan_rx.is_none() && self.shot.is_none();
        self.backup.auto(ctx, &self.lib, &self.photos, ready);
        self.poll_update(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_caption();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        self.apply_theme(ui);
        self.poll(&ctx);
        self.keep_caption();
        // Waits while the viewer is open, so rating there never loses your place.
        if self.viewer.is_none() && self.compare.is_none() && std::mem::take(&mut self.marks.stale) {
            self.groups_dirty |= !self.search.trim().is_empty() || self.starred_only || self.marks.view.is_some() || self.smart.is_some();
            self.count_smarts();
        }
        // "Today" moves on at midnight.
        self.groups_dirty |= self.timeline && self.today != app_timeline::today();
        if self.groups_dirty {
            self.rebuild_groups();
        }
        if self.slideshow.is_some() {
            self.slideshow_ui(ui);
        } else if self.viewer.is_some() {
            self.viewer_ui(ui);
        } else if self.compare.is_some() {
            self.over_photo = false;
            self.compare_ui(ui);
        } else if self.photos.is_empty() && self.lib.roots().is_empty() {
            if self.takeout.running() {
                self.status_bar(ui);
            }
            self.welcome_ui(ui);
        } else if self.dupes.open {
            self.status_bar(ui);
            self.dupes_screen(ui);
        } else {
            self.top_bar(ui);
            self.status_bar(ui);
            self.folder_list(ui);
            self.info_panel(ui);
            self.update_bar(ui);
            self.grid(ui);
        }
        self.folders_window(&ctx);
        self.export_window(&ctx);
        self.backup.window(&ctx, &self.lib, &self.photos);
        self.takeout.window(&ctx, &self.lib);
        self.settings_window(&ctx);
        self.about_window(&ctx);
        self.confirm_trash_window(&ctx);
        self.delete_album_window(&ctx);
        self.rename_window(&ctx);
        self.delete_tag_window(&ctx);
        app_albums::drag_badge(&ctx);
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
        if self.scan_rx.is_none() && self.frame > 10 {
            if let Some(which) = self.shot_dialog.take() {
                let take = if which == "compare" { 3 } else { 6 };
                self.picked = self.order.iter().take(take).copied().collect();
                match which.as_str() {
                    "settings" => self.show_settings = true,
                    "rename" => self.ask_rename(),
                    "compare" => self.start_compare(),
                    _ => {}
                }
                self.shot_after = self.frame + 40; // let the window finish fading in
                return;
            }
        }
        let settled = self.scan_rx.is_none()
            && (self.pending.is_empty() || self.frame > 900)
            && self.viewer.as_ref().is_none_or(Viewer::settled);
        if self.shot_sent || self.frame < 20.max(self.shot_after) || !settled {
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

/// A small upper-case group title in the sidebar.
fn side_heading(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, text.to_uppercase(), FontId::proportional(11.0), theme::muted_color());
}

/// A sidebar row: icon, name (cut short with "…" if long), count on the right.
/// `lit` marks the current one; `fill` paints its soft coral pill (folders get a gliding one instead).
fn side_row(ui: &mut egui::Ui, icon: Icon, name: &str, count: usize, lit: bool, fill: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.16);
    let p = ui.painter();
    if lit && fill {
        p.rect_filled(rect, theme::RADIUS, theme::accent().gamma_multiply(0.16));
    } else if t > 0.0 {
        p.rect_filled(rect, theme::RADIUS, theme::hover().gamma_multiply(t));
    }
    if resp.has_focus() {
        p.rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, theme::accent()), StrokeKind::Inside);
    }
    let (fg, icon_c, count_c) = if lit { (theme::strong(), theme::accent(), theme::accent()) } else { (theme::text(), theme::muted_color(), theme::muted_color()) };
    icons::paint(p, Rect::from_min_size(pos2(rect.left() + 10.0, rect.center().y - 7.5), vec2(15.0, 15.0)), icon, icon_c);
    let count_g = p.layout_no_wrap(count.to_string(), FontId::proportional(12.0), count_c);
    let count_w = count_g.size().x;
    p.galley(pos2(rect.right() - 10.0 - count_w, rect.center().y - count_g.size().y / 2.0), count_g, count_c);
    let max_w = rect.width() - 34.0 - count_w - 18.0;
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), FontId::proportional(13.5), fg);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(10.0));
    let g = p.layout_job(job);
    p.galley(pos2(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, fg);
    resp
}

/// What a right-click menu item asked for (applied after the grid is drawn).
/// Each photo sent to the Trash, and how it went.
type TrashDone = Vec<(Photo, Vec<Membership>, Result<trash::Trashed, String>)>;
/// A photo in the Trash: where it went and the albums it was in.
type Undoable = (Photo, trash::Trashed, Vec<Membership>);

enum Menu {
    Open(i64),
    Star,
    Rename,
    Rotate(u8),
    Export,
    ShowFolder(i64),
    CopyPath(i64),
    Info,
    SelectAll,
    Trash,
    AddTo(i64),
    NewAlbum,
    RemoveFromAlbum,
    Rate(u8),
    Label(u8),
    AddTag,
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

/// "1 photo", "2 photos".
fn photos_word(n: usize) -> String {
    words(n, "photo")
}

fn words(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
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

