//! Exporting edited copies as JPEG: one photo from the viewer, or a batch with resize and rename
//! (a small dialog, then a background thread with progress and Cancel). Originals are never
//! touched and no existing file is ever overwritten.
use crate::edits::Edits;
use crate::icons::{self, Icon, Kind};
use crate::{formats, paths, theme};
use eframe::egui::{self, vec2, Align, Align2, FontId, Label, Layout, RichText, Sense, TextEdit};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Longest side of an exported photo.
#[derive(Clone, Copy, PartialEq)]
pub enum Size {
    Original,
    Large,
    Medium,
    Small,
}

impl Size {
    const ALL: [Size; 4] = [Size::Original, Size::Large, Size::Medium, Size::Small];
    fn edge(self) -> Option<u32> {
        match self {
            Size::Original => None,
            Size::Large => Some(2048),
            Size::Medium => Some(1280),
            Size::Small => Some(800),
        }
    }
    fn label(self) -> &'static str {
        match self {
            Size::Original => "Original",
            Size::Large => "Large 2048 px",
            Size::Medium => "Medium 1280 px",
            Size::Small => "Small 800 px",
        }
    }
}

/// JPEG quality.
#[derive(Clone, Copy, PartialEq)]
pub enum Quality {
    Best,
    Good,
    Small,
}

impl Quality {
    const ALL: [Quality; 3] = [Quality::Best, Quality::Good, Quality::Small];
    fn value(self) -> u8 {
        match self {
            Quality::Best => 92,
            Quality::Good => 85,
            Quality::Small => 75,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Quality::Best => "Best 92",
            Quality::Good => "Good 85",
            Quality::Small => "Small 75",
        }
    }
}

/// What a batch export does, chosen in the dialog.
pub struct Opts {
    pub size: Size,
    pub quality: Quality,
    /// `Some(base)`: name the files `base-001`, `base-002`…; `None`: keep the original names.
    pub rename: Option<String>,
    pub dir: PathBuf,
    pub open_when_done: bool,
}

pub struct Job {
    pub path: PathBuf,
    pub edits: Edits,
}

/// Applies the edits, resizes to `max_edge` (long side, never enlarging) and writes `<name>.jpg` into `dir`,
/// or `<name> (2).jpg`… The name is claimed atomically, so two exports at once never overwrite each other.
pub fn render(path: &Path, edits: &Edits, max_edge: Option<u32>, quality: u8, dir: &Path, name: &str) -> Result<PathBuf, String> {
    let img = formats::open(path)?.to_rgba8();
    let mut out = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(edits.apply(img)).to_rgb8());
    if let Some(edge) = max_edge.filter(|&e| out.width().max(out.height()) > e) {
        out = out.resize(edge, edge, FilterType::Lanczos3);
    }
    let (target, file) = claim(dir, name)?;
    let written = write_jpeg(std::io::BufWriter::new(&file), &out, quality).and_then(|()| file.sync_all().map_err(|e| e.to_string()));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&target);
        return Err(e);
    }
    Ok(target)
}

/// Encodes and flushes, so an error on the last write is reported instead of lost on drop.
fn write_jpeg(mut writer: impl Write, img: &DynamicImage, quality: u8) -> Result<(), String> {
    JpegEncoder::new_with_quality(&mut writer, quality).encode_image(img).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

/// The file name (without extension) for photo number `index` of `total`.
pub fn base_name(stem: &str, index: usize, total: usize, rename: Option<&str>) -> String {
    match rename {
        None => stem.to_string(),
        Some(base) => {
            let clean: String = base.trim().chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
            let clean = if clean.is_empty() { "photo".to_string() } else { clean };
            let width = total.to_string().len().max(3);
            format!("{clean}-{:0width$}", index + 1)
        }
    }
}

/// How many names `claim` tries before giving up.
const MAX_NAMES: u32 = 10_000;

/// Creates `name.jpg`, or `name (2).jpg`, `name (3).jpg`… the first one that is free. Anything
/// at a name, even a dangling symlink, counts as taken.
fn claim(dir: &Path, name: &str) -> Result<(PathBuf, File), String> {
    for n in 1..=MAX_NAMES {
        let target = dir.join(if n == 1 { format!("{name}.jpg") } else { format!("{name} ({n}).jpg") });
        if target.symlink_metadata().is_ok() {
            continue;
        }
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(f) => return Ok((target, f)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("No free file name for {name}.jpg"))
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map_or("photo".into(), |s| s.to_string_lossy().into_owned())
}

/// One photo, full size, best quality, into the default exports folder.
pub fn single(path: &Path, edits: &Edits) -> Result<PathBuf, String> {
    let dir = paths::export_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    render(path, edits, None, Quality::Best.value(), &dir, &stem_of(path))
}

/// How a batch ended.
pub struct Summary {
    pub ok: usize,
    pub failed: usize,
    pub total: usize,
    pub first_error: Option<String>,
    pub cancelled: bool,
    pub dir: PathBuf,
    pub open_when_done: bool,
}

/// A batch export running on its own thread.
pub struct Running {
    pub total: usize,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Summary>,
}

impl Running {
    pub fn start(ctx: &egui::Context, jobs: Vec<Job>, opts: Opts) -> Self {
        let total = jobs.len();
        let (done, cancel) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = channel();
        let (d, c, ctx) = (done.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut s = Summary { ok: 0, failed: 0, total, first_error: None, cancelled: false, dir: opts.dir.clone(), open_when_done: opts.open_when_done };
            if let Err(e) = std::fs::create_dir_all(&opts.dir) {
                s.failed = total;
                s.first_error = Some(e.to_string());
            } else {
                for (i, job) in jobs.iter().enumerate() {
                    if c.load(Ordering::Relaxed) {
                        s.cancelled = true;
                        break;
                    }
                    let name = base_name(&stem_of(&job.path), i, total, opts.rename.as_deref());
                    match render(&job.path, &job.edits, opts.size.edge(), opts.quality.value(), &opts.dir, &name) {
                        Ok(_) => s.ok += 1,
                        Err(e) => {
                            s.failed += 1;
                            s.first_error.get_or_insert(e);
                        }
                    }
                    d.store(i + 1, Ordering::Relaxed);
                    ctx.request_repaint();
                }
            }
            let _ = tx.send(s);
            ctx.request_repaint();
        });
        Self { total, done, cancel, rx }
    }

    /// The photo being worked on (1-based) and the total, for "Exporting 12 of 40…".
    pub fn progress(&self) -> (usize, usize) {
        ((self.done.load(Ordering::Relaxed) + 1).min(self.total), self.total)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> Option<Summary> {
        self.rx.try_recv().ok()
    }
}

impl Summary {
    /// One line for the status bar.
    pub fn message(&self) -> String {
        let photos = |n: usize| format!("{n} photo{}", if n == 1 { "" } else { "s" });
        let mut m = if self.cancelled {
            format!("Export cancelled after {} of {}", self.ok + self.failed, self.total)
        } else if self.ok == 0 && self.failed > 0 {
            "Export failed".to_string()
        } else {
            format!("Exported {} to {}", photos(self.ok), self.dir.display())
        };
        if self.failed > 0 {
            m += &format!(" · {} could not be exported", photos(self.failed));
            if let Some(e) = &self.first_error {
                m += &format!(" ({e})");
            }
        }
        m
    }
}

/// What the dialog wants after this frame.
pub enum Outcome {
    Keep,
    Cancel,
    Go,
}

/// The "Export photos" window: size, quality, name and destination.
pub struct Dialog {
    pub ids: Vec<i64>,
    size: Size,
    quality: Quality,
    rename: bool,
    base: String,
    dest: String,
    open_when_done: bool,
}

impl Dialog {
    /// `base`: the default rename text (the first photo's folder name).
    pub fn new(ids: Vec<i64>, base: String) -> Self {
        Self {
            ids,
            size: Size::Original,
            quality: Quality::Best,
            rename: false,
            base,
            dest: paths::export_dir().to_string_lossy().into_owned(),
            open_when_done: false,
        }
    }

    pub fn opts(&self) -> Opts {
        let raw = self.dest.trim();
        let dir = match raw.strip_prefix('~') {
            Some(rest) => paths::home().join(rest.trim_start_matches(['/', '\\'])),
            None if raw.is_empty() => paths::export_dir(),
            None => PathBuf::from(raw),
        };
        Opts { size: self.size, quality: self.quality, rename: self.rename.then(|| self.base.clone()), dir, open_when_done: self.open_when_done }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut out = Outcome::Keep;
        egui::Window::new("Export photos")
            .title_bar(false)
            .frame(theme::dialog_frame())
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.spacing_mut().item_spacing.y = theme::S2;
                if header(ui, Icon::Export, "Export photos") {
                    out = Outcome::Cancel;
                }
                let n = self.ids.len();
                ui.label(theme::muted(format!("{n} photo{}, with their edits, as JPEG copies.", if n == 1 { "" } else { "s" })));

                ui.add_space(theme::S2);
                ui.label(theme::section("Image"));
                row(ui, "Long edge", |ui| {
                    ui.spacing_mut().item_spacing.x = theme::S1;
                    for s in Size::ALL {
                        ui.selectable_value(&mut self.size, s, s.label());
                    }
                });
                row(ui, "Quality", |ui| {
                    ui.spacing_mut().item_spacing.x = theme::S1;
                    for q in Quality::ALL {
                        ui.selectable_value(&mut self.quality, q, q.label());
                    }
                });

                ui.add_space(theme::S2);
                ui.label(theme::section("Destination"));
                row(ui, "Name", |ui| {
                    ui.radio_value(&mut self.rename, false, "Keep original names");
                    ui.radio_value(&mut self.rename, true, "Rename");
                });
                if self.rename {
                    row(ui, "", |ui| {
                        ui.add(TextEdit::singleline(&mut self.base).desired_width(200.0).margin(egui::Margin::symmetric(8, 7)));
                        let example = base_name("", 0, self.ids.len(), Some(&self.base));
                        ui.add(Label::new(theme::muted(format!("{example}.jpg, … (numbered)"))).truncate());
                    });
                }
                row(ui, "Save in", |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::HIT), Sense::hover());
                    let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(icons::SIZE));
                    icons::paint(ui.painter(), square, Icon::Folder, theme::muted_color());
                    ui.add(TextEdit::singleline(&mut self.dest).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 7)));
                });
                row(ui, "", |ui| {
                    ui.checkbox(&mut self.open_when_done, "Open folder when done");
                });

                ui.add_space(theme::S2);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    if icons::button_sized(ui, Some(Icon::Export), "Export", Kind::Primary, 110.0).clicked() {
                        out = Outcome::Go;
                    }
                    if icons::button_sized(ui, Some(Icon::Close), "Cancel", Kind::Secondary, 110.0).clicked() {
                        out = Outcome::Cancel;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(theme::muted("Existing files are never replaced."));
                    });
                });
            });
        out
    }
}

/// A dialog's top line: icon and title, with a close button at the right. `true`: close it.
pub(crate) fn header(ui: &mut egui::Ui, icon: Icon, title: &str) -> bool {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        icons::paint(ui.painter(), rect, icon, theme::accent());
        ui.label(RichText::new(title).size(18.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| icons::icon_button(ui, Icon::Close, "Close").clicked()).inner
    })
    .inner
}

/// One line of the form: the label in its own column, then the controls.
fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(72.0, icons::HIT), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(13.5), theme::muted_color());
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_or_number() {
        assert_eq!(base_name("IMG_1", 0, 40, None), "IMG_1");
        assert_eq!(base_name("IMG_1", 0, 40, Some("Trip")), "Trip-001");
        assert_eq!(base_name("x", 11, 40, Some(" Trip ")), "Trip-012");
        assert_eq!(base_name("x", 0, 1500, Some("a")), "a-0001");
        assert_eq!(base_name("x", 0, 3, Some("a/b:c")), "a-b-c-001");
        assert_eq!(base_name("x", 0, 3, Some("  ")), "photo-001");
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn never_overwrites() {
        let dir = temp("claim");
        std::fs::write(dir.join("a.jpg"), "keep").unwrap();
        assert_eq!(claim(&dir, "a").unwrap().0, dir.join("a (2).jpg"));
        assert_eq!(claim(&dir, "a").unwrap().0, dir.join("a (3).jpg"));
        assert_eq!(claim(&dir, "b").unwrap().0, dir.join("b.jpg"));
        assert_eq!(std::fs::read(dir.join("a.jpg")).unwrap(), b"keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_taken() {
        let dir = temp("link");
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("a.jpg")).unwrap();
        assert_eq!(claim(&dir, "a").unwrap().0, dir.join("a (2).jpg"));
        assert!(!dir.join("gone").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_flush_is_an_error() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::other("disk full"))
            }
        }
        let img = DynamicImage::new_rgb8(4, 4);
        assert_eq!(write_jpeg(std::io::BufWriter::new(Full), &img, 90), Err("disk full".to_string()));
    }
}
