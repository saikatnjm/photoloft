//! The "Import from Google Photos" window, and the import running on a thread of its own.
use crate::export::header;
use crate::icons::{self, Icon, Kind};
use crate::library::Library;
use crate::takeout::{self, Step, Summary};
use crate::{paths, theme};
use eframe::egui::{self, vec2, Align, Align2, Label, Layout, RichText, TextEdit};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

struct Running {
    /// Photos done and to do; both 0 while the sources are being read.
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Summary>,
}

#[derive(Default)]
pub struct Takeout {
    pub open: bool,
    /// The .zip files and folders picked.
    sources: Vec<PathBuf>,
    /// The path being typed.
    typed: String,
    dest: String,
    running: Option<Running>,
    /// What was wrong with the typed path, or how the last run went.
    note: String,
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

/// A path with the home folder written `~`.
fn short(path: &Path) -> String {
    match path.strip_prefix(paths::home()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// A typed or pasted path (`~` and quotes allowed); `None` if it is not a full path.
fn full_path(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim().trim_matches(['"', '\'']);
    let path = match raw.strip_prefix('~') {
        Some(rest) => paths::home().join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(raw),
    };
    // Rebuilt from its parts: no trailing slash, so it matches what the scan writes.
    path.is_absolute().then(|| path.components().collect())
}

fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Would a file dropped on the main window be a Takeout download?
pub fn looks_like_takeout(path: &Path) -> bool {
    is_zip(path) && path.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("takeout"))
}

/// Takeout downloads and unzipped folders lying in Downloads.
fn found_in_downloads() -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(paths::home().join("Downloads")) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| looks_like_takeout(p) || (p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("takeout"))))
        .collect();
    found.sort();
    found
}

impl Summary {
    /// One line for the status bar and the window.
    fn message(&self) -> String {
        let plural = |n: usize, one: &str, many: &str| format!("{} {}", count(n), if n == 1 { one } else { many });
        let done = plural(self.copied, "photo or video", "photos and videos");
        let mut m = match self.stopped {
            Some(why) => format!("{why}. Imported {done} before stopping; free some space and import again to finish."),
            None if self.cancelled => format!("Import cancelled after {done}. Import again to finish."),
            None if self.copied + self.there == 0 && self.problems.is_empty() && self.failed == 0 => {
                return "No photos or videos found there.".into();
            }
            None if self.copied + self.there == 0 && !self.problems.is_empty() => return self.problems.join(" · "),
            None => format!("Imported {done} into {}", short(&self.dest)),
        };
        if self.there > 0 {
            m += &format!(" · {} already there", plural(self.there, "was", "were"));
        }
        if let Some(e) = &self.first_error {
            m += &format!(" · {} couldn't be read ({e})", count(self.failed));
        }
        if self.binned > 0 {
            m += &format!(" · {} in Google's bin, left out", count(self.binned));
        }
        for p in &self.problems {
            m += &format!(" · {p}");
        }
        m
    }
}

impl Takeout {
    pub fn new(lib: &Library) -> Self {
        let dest = lib.setting("takeout_dest").unwrap_or_else(|| paths::pictures_dir().join("Google Photos").to_string_lossy().into_owned());
        Self { dest, ..Self::default() }
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    pub fn progress(&self) -> Option<String> {
        let r = self.running.as_ref()?;
        let total = r.total.load(Ordering::Relaxed);
        Some(if total == 0 {
            "Reading your Takeout…".into()
        } else {
            format!("Importing {} of {}…", count((r.done.load(Ordering::Relaxed) + 1).min(total)), count(total))
        })
    }

    pub fn cancel(&self) {
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Adds a .zip or a folder to the list.
    pub fn add(&mut self, path: PathBuf) -> bool {
        if !(path.is_dir() || is_zip(&path) && path.is_file()) {
            self.note = format!("“{}” isn't a folder or a .zip file. (Unzip .tgz downloads first.)", short(&path));
            return false;
        }
        if !self.sources.contains(&path) {
            self.sources.push(path);
        }
        self.note.clear();
        true
    }

    /// A finished run: its line for the status bar, the folder to watch and the photos to star.
    pub fn poll(&mut self) -> Option<(String, Option<PathBuf>, Vec<PathBuf>)> {
        let s = match self.running.as_ref()?.rx.try_recv() {
            Ok(s) => s,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                self.note = "The import stopped unexpectedly. Import again to finish.".into();
                return Some((self.note.clone(), None, Vec::new()));
            }
        };
        self.running = None;
        self.note = s.message();
        if s.stopped.is_none() && !s.cancelled && s.failed == 0 && s.problems.is_empty() {
            self.sources.clear();
        }
        let dest = (s.copied + s.there > 0).then_some(s.dest);
        Some((self.note.clone(), dest, s.stars))
    }

    /// Why Import can't start yet (`Ok` with the destination when it can).
    fn ready(&self) -> Result<PathBuf, &'static str> {
        let dest = full_path(&self.dest).ok_or("Type the full path of the folder to import into.")?;
        if self.sources.iter().any(|s| s.is_dir() && (dest.starts_with(s) || s.starts_with(&dest))) {
            return Err("Choose a destination outside the Takeout folder.");
        }
        Ok(dest)
    }

    fn start(&mut self, ctx: &egui::Context, lib: &Library, dest: PathBuf) {
        lib.set_setting("takeout_dest", &dest.to_string_lossy());
        let sources = self.sources.clone();
        let (done, total, cancel) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = channel();
        let (d, t, c, ctx) = (done.clone(), total.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let summary = takeout::run(&sources, &dest, &c, &|step| {
                if let Step::Copying { done, total } = step {
                    d.store(done, Ordering::Relaxed);
                    t.store(total, Ordering::Relaxed);
                }
                ctx.request_repaint();
            });
            let _ = tx.send(summary);
            ctx.request_repaint();
        });
        self.note.clear();
        self.running = Some(Running { done, total, cancel, rx });
    }

    pub fn window(&mut self, ctx: &egui::Context, lib: &Library) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut go = None;
        egui::Window::new("Import from Google Photos")
            .title_bar(false)
            .frame(theme::dialog_frame())
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.spacing_mut().item_spacing.y = theme::S2;
                if header(ui, Icon::Photos, "Import from Google Photos") {
                    open = false;
                }
                ui.add(Label::new("Bring your Google Photos home: choose the Takeout .zip files or the unzipped Takeout folder.").wrap());
                ui.label(theme::muted("Your photos are copied and sorted by year. The Takeout files are not changed."));
                let idle = self.running.is_none();
                ui.add_space(theme::S2);
                ui.label(theme::section("Takeout files"));
                ui.add_enabled_ui(idle, |ui| self.picker(ui));

                ui.add_space(theme::S2);
                ui.label(theme::section("Import into"));
                ui.add_enabled(
                    idle,
                    TextEdit::singleline(&mut self.dest).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 7)),
                );

                if let Some(progress) = self.progress() {
                    let r = self.running.as_ref();
                    let fraction = r.map_or(0.0, |r| r.done.load(Ordering::Relaxed) as f32 / r.total.load(Ordering::Relaxed).max(1) as f32);
                    ui.add(egui::ProgressBar::new(fraction).desired_height(8.0).corner_radius(4).fill(theme::ACCENT_DEEP));
                    ui.label(RichText::new(progress).color(theme::accent()));
                } else if !self.note.is_empty() {
                    ui.add(Label::new(RichText::new(&self.note).color(theme::accent())).wrap());
                } else if let (Err(why), false) = (self.ready(), self.sources.is_empty()) {
                    ui.label(RichText::new(why).color(theme::accent()));
                }

                ui.add_space(theme::S2);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    let dest = self.ready().ok().filter(|_| idle && !self.sources.is_empty());
                    let clicked = ui
                        .add_enabled_ui(dest.is_some(), |ui| icons::button_sized(ui, Some(Icon::Play), "Import", Kind::Primary, 130.0))
                        .inner
                        .clicked();
                    go = dest.filter(|_| clicked);
                    if !idle {
                        if icons::button_sized(ui, Some(Icon::Close), "Cancel import", Kind::Secondary, 130.0).clicked() {
                            self.cancel();
                        }
                    } else if icons::button_sized(ui, Some(Icon::Close), "Close", Kind::Secondary, 130.0).clicked() {
                        open = false;
                    }
                });
            });
        self.open = open;
        if let Some(dest) = go {
            self.start(ctx, lib, dest);
        }
    }

    /// The path box, what was found in Downloads, and the list of picked files.
    fn picker(&mut self, ui: &mut egui::Ui) {
        let mut add = false;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
            let choose = icons::icon_text_button(ui, Icon::Folder, "Downloads");
            egui::Popup::menu(&choose).show(|ui| {
                ui.set_width(360.0);
                let found = found_in_downloads();
                if found.is_empty() {
                    ui.label(theme::muted("No Takeout files in Downloads. Paste a path, or drop files here."));
                } else if found.len() > 1 && icons::menu_item(ui, Some(Icon::Plus), &format!("Add all {}", found.len()), "").clicked() {
                    for path in &found {
                        self.add(path.clone());
                    }
                    ui.close();
                }
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for path in found {
                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        let icon = if path.is_dir() { Icon::Folder } else { Icon::Copy };
                        if icons::menu_item(ui, Some(icon), &name, "").clicked() {
                            self.add(path);
                            ui.close();
                        }
                    }
                });
            });
            add = icons::icon_text_button(ui, Icon::Plus, "Add").clicked();
            let field = TextEdit::singleline(&mut self.typed).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 7));
            let field = ui.add(field.hint_text("Paste a path, or drop files here"));
            add |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if add && !self.typed.trim().is_empty() {
            match full_path(&self.typed) {
                Some(path) => {
                    if self.add(path) {
                        self.typed.clear();
                    }
                }
                None => self.note = "Type the full path of a .zip file or folder.".into(),
            }
        }
        let mut remove = None;
        egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
            for (i, path) in self.sources.iter().enumerate() {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::Close, "Remove from the list").clicked() {
                        remove = Some(i);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(RichText::new(short(path)).size(12.5)).truncate());
                    });
                });
            }
        });
        if let Some(i) = remove {
            self.sources.remove(i);
        }
    }
}
