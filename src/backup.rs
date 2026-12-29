//! Backing up the library to a drive, a network share or any folder.
//!
//! Layout: `<dest>/Photoloft Backup/<folder name>/<path inside that folder>`, plus the library
//! (stars and edits). Only new and changed photos are copied, on a thread of its own with progress
//! and Cancel. Nothing is ever deleted there: when a photo changed, the copy it replaces moves to
//! `Previous versions`, so a damaged original can't take the good copy with it. A newer file there
//! is never replaced, and originals are only read. A manifest there remembers which original (of which library) wrote each file:
//! only that one may replace it, anything else gets a " (2)" name beside it.
use crate::export::header;
use crate::icons::{self, Icon, Kind};
use crate::library::{Library, Photo};
use crate::{paths, theme};
use eframe::egui::{self, vec2, Align, Align2, Color32, Label, Layout, RichText, Sense, TextEdit};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The one folder Photoloft makes at the destination.
const FOLDER: &str = "Photoloft Backup";
/// The library snapshots of versions before 0.3 (one name for every library). Left as they are.
const LIBRARY: &str = "photoloft-library.db";
/// Copies that a changed photo replaced, under the same path. Nothing in it is ever removed.
const VERSIONS: &str = "Previous versions";
const PREVIOUS: &str = "photoloft-library-previous.db";
/// Which original wrote each file: `file in the backup \t original \t library id`.
const MANIFEST: &str = ".photoloft-manifest";
/// The manifest is also saved this often, so a cancelled or crashed run keeps its records.
const SAVE_EVERY: usize = 500;
/// FAT drives keep times to 2 seconds only.
const SLACK: Duration = Duration::from_secs(2);
const DAY: u64 = 86_400;
/// How often automatic backup looks for the drive.
const CHECK: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------- pure rules

/// The name each library folder gets in the backup. Names given before are kept (even for folders
/// no longer watched), so two folders never end up sharing one; repeats become "Pictures (2)".
fn folder_names(roots: &[String], saved: &[(String, String)]) -> Vec<(String, String)> {
    let mut names = saved.to_vec();
    let mut taken: HashSet<String> = names.iter().map(|(_, n)| n.to_lowercase()).collect();
    taken.insert(LIBRARY.to_string());
    taken.insert(PREVIOUS.to_string());
    taken.insert(VERSIONS.to_lowercase());
    taken.insert(MANIFEST.to_string());
    for root in roots {
        if names.iter().any(|(r, _)| r == root) {
            continue;
        }
        let base = Path::new(root).file_name().map_or("Drive".into(), |n| n.to_string_lossy().into_owned());
        let mut name = base.clone();
        let mut n = 2;
        while !taken.insert(name.to_lowercase()) {
            name = format!("{base} ({n})");
            n += 1;
        }
        names.push((root.clone(), name));
    }
    names
}

/// Where a file goes inside the backup folder. A folder watched inside another one counts as
/// part of the outer one.
fn relative(file: &Path, roots: &[String], names: &[(String, String)]) -> Option<PathBuf> {
    let root = roots.iter().filter(|r| file.starts_with(r)).min_by_key(|r| Path::new(r).components().count())?;
    let name = &names.iter().find(|(r, _)| r == root)?.1;
    Some(Path::new(name).join(file.strip_prefix(root).ok()?))
}

/// Copy, or leave what is there? Sizes and modified times of the original and of the backup.
fn needs_copy(source: (u64, SystemTime), backup: Option<(u64, SystemTime)>) -> bool {
    let Some((size, time)) = backup else { return true };
    if time > source.1 + SLACK {
        return false; // newer there: never replaced
    }
    let older = time + SLACK < source.1;
    older || size != source.0
}

/// A path as it really is (links followed), even if its last parts do not exist yet.
fn real(path: &Path) -> PathBuf {
    for base in path.ancestors() {
        if let Ok(found) = fs::canonicalize(base) {
            return found.join(path.strip_prefix(base).unwrap_or(Path::new("")));
        }
    }
    path.to_path_buf()
}

/// Would this destination back the library up into itself? macOS and Windows ignore letter case
/// in paths, so the check does too there.
fn inside_library(dest: &Path, roots: &[String]) -> bool {
    let fold = |p: PathBuf| if cfg!(any(target_os = "macos", windows)) { PathBuf::from(p.to_string_lossy().to_lowercase()) } else { p };
    let (dest, backup) = (fold(real(dest)), fold(real(&dest.join(FOLDER))));
    roots.iter().map(|r| fold(real(Path::new(r)))).any(|r| dest.starts_with(&r) || backup.starts_with(&r) || r.starts_with(&backup))
}

/// Which drive a folder is on (Unix); a different answer mid-backup means the drive went away.
#[cfg(unix)]
fn drive_of(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| m.dev())
}
#[cfg(not(unix))]
fn drive_of(path: &Path) -> Option<u64> {
    path.is_dir().then_some(0)
}

/// An empty mount point: a folder where drives get plugged in (`/media/you/USB`, `/mnt/nas`,
/// `/Volumes/…`) that is still on the system disk, so the drive isn't really there.
fn unplugged_mount(path: &Path) -> bool {
    let spot = ["/media/", "/run/media/", "/mnt/", "/Volumes/"].iter().any(|m| path.starts_with(m));
    spot && cfg!(unix) && drive_of(path).is_some() && drive_of(path) == drive_of(Path::new("/"))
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

/// "3 hours ago".
fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} ago", plural((secs / 60) as usize, "minute")),
        3600..=86_399 => format!("{} ago", plural((secs / 3600) as usize, "hour")),
        _ => format!("{} ago", plural((secs / DAY) as usize, "day")),
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The typed destination as a full folder path (`~` allowed).
fn folder_path(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    let path = match raw.strip_prefix('~') {
        Some(rest) => paths::home().join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(raw),
    };
    path.is_absolute().then_some(path)
}

// ---------------------------------------------------------------- who wrote what

/// A path as one manifest field: `/` between parts, tabs and line breaks escaped. Names that are
/// not Unicode keep their exact bytes, so two of them are never taken for one.
fn field(path: &Path) -> String {
    let bytes = path.as_os_str().as_encoded_bytes();
    let unicode = path.to_str().is_some();
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        let b = if cfg!(windows) && b == b'\\' { b'/' } else { b };
        if matches!(b, b'%' | b'\t' | b'\n' | b'\r') || (!unicode && !b.is_ascii()) {
            out.extend(format!("%{b:02X}").bytes());
        } else {
            out.push(b);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `name.jpg`, then `name (2).jpg`, `name (3).jpg`…
fn numbered(rel: &Path, n: usize) -> PathBuf {
    if n < 2 {
        return rel.to_path_buf();
    }
    let mut name = rel.file_stem().unwrap_or_default().to_os_string();
    name.push(format!(" ({n})"));
    if let Some(ext) = rel.extension() {
        name.push(".");
        name.push(ext);
    }
    rel.with_file_name(name)
}

/// The same file as far as a backup can tell.
fn identical(backup: &fs::Metadata, source: (u64, SystemTime)) -> bool {
    let Ok(time) = backup.modified() else { return false };
    backup.is_file() && backup.len() == source.0 && time <= source.1 + SLACK && source.1 <= time + SLACK
}

/// Where one original goes.
struct Spot {
    rel: PathBuf,
    /// Write it down as ours (once it is really there).
    record: bool,
}

#[derive(Default)]
struct Manifest {
    /// File in the backup, lower case (most drives ignore it) → (as written, original, library).
    files: HashMap<String, (String, String, String)>,
    /// This library's originals → their key in `files`.
    mine: HashMap<String, String>,
    library: String,
    changed: bool,
}

/// The manifest's lines; none if there is no manifest yet.
fn read_manifest(root: &Path) -> io::Result<Vec<(String, String, String)>> {
    let bytes = match fs::read(root.join(MANIFEST)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some((f.next()?.to_string(), f.next()?.to_string(), f.next()?.to_string()))
        })
        .collect())
}

impl Manifest {
    fn load(root: &Path, library: String) -> io::Result<Self> {
        let mut m = Manifest { library, ..Manifest::default() };
        for (file, source, lib) in read_manifest(root)? {
            m.insert(file, source, lib);
        }
        Ok(m)
    }

    /// The first record of a file stands.
    fn insert(&mut self, file: String, source: String, library: String) {
        let key = file.to_lowercase();
        if self.files.contains_key(&key) {
            return;
        }
        if library == self.library {
            self.mine.insert(source.clone(), key.clone());
        }
        self.files.insert(key, (file, source, library));
    }

    fn record(&mut self, rel: &Path, source: &Path) {
        self.insert(field(rel), field(source), self.library.clone());
        self.changed = true;
    }

    /// The name this original may write in the backup: the one it wrote before, else the first
    /// free one. A file that is there without a record counts as ours only if it is identical.
    fn spot(&self, root: &Path, rel: &Path, source: &Path) -> io::Result<Spot> {
        let meta = fs::metadata(source)?;
        let ours = (meta.len(), meta.modified()?);
        let from = field(source);
        if let Some(key) = self.mine.get(&from) {
            let found = (1..=self.files.len() + 1).map(|n| numbered(rel, n)).find(|c| field(c).to_lowercase() == *key);
            if let Some(rel) = found {
                return Ok(Spot { rel, record: false });
            }
        }
        for n in 1.. {
            let rel = numbered(rel, n);
            let there = fs::symlink_metadata(root.join(&rel));
            match self.files.get(&field(&rel).to_lowercase()) {
                // The same photo from an earlier install: nothing to copy, and not ours to change.
                Some((_, s, _)) if *s == from && there.as_ref().is_ok_and(|m| identical(m, ours)) => {
                    return Ok(Spot { rel, record: false });
                }
                Some(_) => {}
                None => match there {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Spot { rel, record: true }),
                    Err(e) => return Err(e),
                    Ok(m) if identical(&m, ours) => return Ok(Spot { rel, record: true }),
                    Ok(_) => {}
                },
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// Writes it whole or not at all. Records another computer added meanwhile are kept.
    fn save(&mut self, root: &Path) -> io::Result<()> {
        use std::io::Write;
        if !self.changed {
            return Ok(());
        }
        let mut lines: HashMap<String, (String, String, String)> = HashMap::new();
        for line in read_manifest(root)? {
            lines.entry(line.0.to_lowercase()).or_insert(line);
        }
        for (key, line) in &self.files {
            lines.entry(key.clone()).or_insert_with(|| line.clone());
        }
        let mut lines: Vec<_> = lines.into_values().collect();
        lines.sort();
        let text: String = lines.iter().map(|(f, s, l)| format!("{f}\t{s}\t{l}\n")).collect();
        let part = root.join(format!("{MANIFEST}-{}.photoloft-part", self.library));
        fs::create_dir_all(root)?;
        let written = File::create(&part).and_then(|mut f| {
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            fs::rename(&part, root.join(MANIFEST))
        });
        match written {
            Ok(()) => self.changed = false,
            Err(_) => {
                let _ = fs::remove_file(&part);
            }
        }
        written
    }
}

/// This library's own random-enough id, made on its first backup and kept in its settings.
fn library_id(db: &Path) -> rusqlite::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let conn = rusqlite::Connection::open(db)?;
    conn.execute_batch("PRAGMA busy_timeout=3000")?;
    let mut h = DefaultHasher::new();
    (SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()), std::process::id(), db).hash(&mut h);
    conn.execute("INSERT OR IGNORE INTO settings(key, value) VALUES ('library_id', ?1)", [format!("{:016x}", h.finish())])?;
    conn.query_row("SELECT value FROM settings WHERE key = 'library_id'", [], |r| r.get(0))
}

// ---------------------------------------------------------------- copying

/// Everything one backup needs.
struct Plan {
    /// (original, path inside the backup folder), photos first.
    files: Vec<(PathBuf, PathBuf)>,
    /// How many of `files` are photos (the rest are Picasa's notes).
    photos: usize,
    dest: PathBuf,
    db: PathBuf,
}

/// How a backup ended.
#[derive(Default)]
struct Summary {
    copied: usize,
    there: usize,
    failed: usize,
    first_error: Option<String>,
    /// Why it gave up early ("The drive is full").
    stopped: Option<&'static str>,
    cancelled: bool,
    library_error: Option<String>,
    dest: PathBuf,
}

impl Summary {
    /// One line for the status bar and the Backup window.
    fn message(&self) -> String {
        let done = plural(self.copied, "photo");
        if let Some(why) = self.stopped {
            return format!("{why}. Backed up {done} before stopping.");
        }
        if self.cancelled {
            return format!("Backup cancelled after {done}");
        }
        let mut m = format!("Backed up {} to {}", plural(self.copied, "new photo"), self.dest.display());
        if self.there > 0 {
            m += &format!(" ({} already there)", count(self.there));
        }
        if let Some(e) = &self.first_error {
            m += &format!(" · {} could not be copied ({e})", plural(self.failed, "file"));
        }
        if let Some(e) = &self.library_error {
            m += &format!(" · stars and edits were not saved ({e})");
        }
        m
    }

    /// Did it get far enough to count as the last backup?
    fn worked(&self) -> bool {
        self.stopped.is_none() && !self.cancelled && (self.failed == 0 || self.copied + self.there > 0)
    }
}

/// Do two files hold the same bytes?
fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    use std::io::Read;
    if fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut x, mut y) = (Vec::new(), Vec::new());
    loop {
        x.clear();
        y.clear();
        a.by_ref().take(1 << 20).read_to_end(&mut x)?;
        b.by_ref().take(1 << 20).read_to_end(&mut y)?;
        if x != y {
            return Ok(false);
        }
        if x.is_empty() {
            return Ok(true);
        }
    }
}

/// Moves a copy about to be replaced to `Previous versions`, under the first free name there.
fn keep_version(root: &Path, rel: &Path) -> io::Result<PathBuf> {
    let versions = root.join(VERSIONS);
    fs::create_dir_all(versions.join(rel).parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    for n in 1.. {
        let kept = versions.join(numbered(rel, n));
        // Taking the name first: another computer backing up here can't pick the same one.
        match File::create_new(&kept) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        if let Err(e) = fs::rename(root.join(rel), &kept) {
            let _ = fs::remove_file(&kept); // only the empty file made above
            return Err(e);
        }
        return Ok(kept);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Copies one file if the backup needs it (`Ok(true)` if it did): to a temporary name first, so a
/// half-written photo never carries the real one, with the original's modified time. A different
/// copy already there is kept in `Previous versions`.
fn copy_file(source: &Path, root: &Path, rel: &Path, cancel: &AtomicBool) -> io::Result<bool> {
    let target = &root.join(rel);
    let meta = fs::metadata(source)?;
    let time = meta.modified()?;
    let there = fs::metadata(target).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    if !needs_copy((meta.len(), time), there) {
        return Ok(false);
    }
    let dir = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".photoloft-part");
    let part = target.with_file_name(name);
    let written = (|| {
        use std::io::{Read, Write};
        let mut from = File::open(source)?;
        let mut to = File::create(&part)?;
        // In pieces, so Cancel stops a big video at once instead of after it.
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n])?;
        }
        // Some network shares refuse to set times; the copy is still good.
        let _ = to.set_modified(time);
        to.sync_all()?;
        drop(to);
        if fs::symlink_metadata(target).is_err() || same_content(&part, target)? {
            return fs::rename(&part, target);
        }
        let kept = keep_version(root, rel)?;
        fs::rename(&part, target).inspect_err(|_| {
            let _ = fs::rename(&kept, target); // put the old copy back
        })
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written.map(|()| true)
}

/// A consistent copy of the library, stars and edits included. Each library has its own name, so a
/// fresh install or a second computer never rotates yours away.
fn save_library(db: &Path, dir: &Path, id: &str) -> Result<(), rusqlite::Error> {
    let name = format!("photoloft-library-{id}.db");
    let part = dir.join(format!("{name}.photoloft-part"));
    let _ = fs::remove_file(&part);
    let quoted = part.to_string_lossy().replace('\'', "''");
    let conn = rusqlite::Connection::open(db)?;
    conn.execute_batch(&format!("PRAGMA busy_timeout=3000; VACUUM INTO '{quoted}'"))?;
    let io = |e: io::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
    // On the disk for real before it replaces anything, so pulling the drive can't leave a broken copy.
    // (Opened for writing: Windows refuses to flush a file opened only for reading.)
    drop(conn);
    fs::OpenOptions::new().write(true).open(&part).and_then(|f| f.sync_all()).map_err(io)?;
    // The one before is kept too.
    let current = dir.join(name);
    if current.is_file() {
        let _ = fs::rename(&current, dir.join(format!("photoloft-library-{id}-previous.db")));
    }
    fs::rename(&part, current).map_err(io)
}

fn disk_full(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

/// The whole backup, on the calling thread. `step` hears how many photos are done.
fn run(plan: &Plan, cancel: &AtomicBool, step: &dyn Fn(usize)) -> Summary {
    const GONE: &str = "The drive was disconnected";
    const FULL: &str = "The drive is full";
    let mut s = Summary { dest: plan.dest.clone(), ..Summary::default() };
    let root = plan.dest.join(FOLDER);
    // The drive it started on; an unplugged drive leaves its folder behind on the system disk.
    let drive = drive_of(&plan.dest);
    let gone = || drive.is_none() || drive_of(&plan.dest) != drive || unplugged_mount(&plan.dest);
    let id = match library_id(&plan.db) {
        Ok(id) => id,
        Err(e) => {
            s.stopped = Some("Photoloft couldn't read its library");
            s.library_error = Some(e.to_string());
            return s;
        }
    };
    // Unreadable: carry on as if empty (that never replaces anything); saving reads it again, so
    // it is never written over.
    let mut manifest = Manifest::load(&root, id.clone()).unwrap_or_else(|_| Manifest { library: id.clone(), ..Manifest::default() });
    for (i, (source, rel)) in plan.files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            s.cancelled = true;
            break;
        }
        // Never make folders where an unplugged drive used to be.
        if gone() {
            s.stopped = Some(GONE);
            break;
        }
        if i > 0 && i % SAVE_EVERY == 0 {
            let _ = manifest.save(&root); // tried again, and reported, at the end
        }
        let photo = i < plan.photos;
        let copied = manifest.spot(&root, rel, source).and_then(|spot| {
            let copied = copy_file(source, &root, &spot.rel, cancel)?;
            if spot.record {
                manifest.record(&spot.rel, source);
            }
            Ok(copied)
        });
        match copied {
            Ok(true) if photo => s.copied += 1,
            Ok(false) if photo => s.there += 1,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                s.cancelled = true;
                break;
            }
            Err(e) if disk_full(&e) => {
                s.stopped = Some(FULL);
                break;
            }
            Err(e) => {
                s.failed += 1;
                let name = source.file_name().unwrap_or_default().to_string_lossy();
                s.first_error.get_or_insert(format!("{name}: {e}"));
            }
        }
        if photo {
            step(i + 1);
        }
    }
    if gone() {
        s.stopped = Some(GONE);
        return s;
    }
    if let Err(e) = manifest.save(&root) {
        s.failed += 1;
        s.first_error.get_or_insert(format!("{MANIFEST}: {e}"));
    }
    if s.cancelled || s.stopped.is_some() {
        return s;
    }
    if let Err(e) = fs::create_dir_all(&root).map_err(|e| e.to_string()).and_then(|()| save_library(&plan.db, &root, &id).map_err(|e| e.to_string())) {
        if e.contains("disk is full") {
            s.stopped = Some(FULL);
        } else {
            s.library_error = Some(e);
        }
    }
    s
}

/// A backup running on its own thread.
struct Running {
    total: usize,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Summary>,
}

impl Running {
    fn start(ctx: &egui::Context, plan: Plan) -> Self {
        let total = plan.photos;
        let (done, cancel) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = channel();
        let (d, c, ctx) = (done.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let s = run(&plan, &c, &|n| {
                d.store(n, Ordering::Relaxed);
                ctx.request_repaint();
            });
            let _ = tx.send(s);
            ctx.request_repaint();
        });
        Self { total, done, cancel, rx }
    }
}

// ---------------------------------------------------------------- drives

fn subfolders(dir: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Plugged-in drives and mounted shares, as far as the system shows them as folders.
fn drives() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = if cfg!(windows) {
        ('D'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).filter(|p| p.is_dir()).collect()
    } else if cfg!(target_os = "macos") {
        // The system disk shows up as a link to "/".
        subfolders("/Volumes").into_iter().filter(|p| fs::canonicalize(p).is_ok_and(|c| c != Path::new("/"))).collect()
    } else {
        let user = std::env::var("USER").unwrap_or_default();
        let mut found = subfolders("/mnt");
        if !user.is_empty() {
            found.extend(subfolders(&format!("/media/{user}")));
            found.extend(subfolders(&format!("/run/media/{user}")));
        }
        found
    };
    found.sort();
    found
}

// ---------------------------------------------------------------- the window and its state

/// What the typed destination is good for right now.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Empty,
    NotFull,
    Missing,
    Inside,
    Ready,
}

fn place(raw: &str, roots: &[String]) -> Place {
    match folder_path(raw) {
        _ if raw.trim().is_empty() => Place::Empty,
        None => Place::NotFull,
        Some(p) if inside_library(&p, roots) => Place::Inside,
        Some(p) if !p.is_dir() || unplugged_mount(&p) => Place::Missing,
        Some(_) => Place::Ready,
    }
}

/// The last backup that worked (saved in the library settings).
#[derive(Clone)]
struct Last {
    time: u64,
    photos: usize,
    dest: String,
}

/// Backup: its window, saved choices and the run in progress.
pub struct Backup {
    pub open: bool,
    db: PathBuf,
    dest: String,
    auto: bool,
    last: Option<Last>,
    running: Option<Running>,
    /// How the last run went, shown in the window.
    result: String,
    /// The destination as last looked at: (typed text, verdict, when).
    seen: Option<(String, Place, Instant)>,
    /// An automatic backup was tried: wait a day, or for the drive to be plugged in again.
    tried: Option<Instant>,
    next_check: Instant,
}

impl Backup {
    pub fn new(lib: &Library, db: PathBuf) -> Self {
        let last = lib.setting("backup_last_time").and_then(|t| t.parse().ok()).map(|time| Last {
            time,
            photos: lib.setting("backup_last_count").and_then(|n| n.parse().ok()).unwrap_or(0),
            dest: lib.setting("backup_last_dest").unwrap_or_default(),
        });
        Self {
            open: false,
            db,
            dest: lib.setting("backup_dest").unwrap_or_default(),
            auto: lib.setting("backup_auto").is_some_and(|v| v == "1"),
            last,
            running: None,
            result: String::new(),
            seen: None,
            tried: None,
            next_check: Instant::now(),
        }
    }

    /// The last backup to the destination now chosen.
    fn last_here(&self) -> Option<&Last> {
        self.last.as_ref().filter(|l| Some(PathBuf::from(&l.dest)) == folder_path(&self.dest))
    }

    /// The photo being worked on and the total, while a backup runs.
    pub fn progress(&self) -> Option<String> {
        let r = self.running.as_ref()?;
        let at = (r.done.load(Ordering::Relaxed) + 1).min(r.total);
        Some(format!("Backing up {} of {}…", count(at), count(r.total)))
    }

    pub fn cancel(&self) {
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// "Last backup 9 days ago", once it has been more than a week.
    pub fn overdue(&self) -> Option<String> {
        let last = self.last_here().filter(|_| self.running.is_none())?;
        let secs = now().saturating_sub(last.time);
        (secs > 7 * DAY).then(|| format!("Last backup {}", ago(secs)))
    }

    /// Picks up a finished run; returns its line for the status bar.
    pub fn poll(&mut self, lib: &Library) -> Option<String> {
        let s = self.running.as_ref()?.rx.try_recv().ok()?;
        self.running = None;
        if s.worked() {
            let last = Last { time: now(), photos: s.copied + s.there, dest: s.dest.to_string_lossy().into_owned() };
            lib.set_setting("backup_last_time", &last.time.to_string());
            lib.set_setting("backup_last_count", &last.photos.to_string());
            lib.set_setting("backup_last_dest", &last.dest);
            self.last = Some(last);
        }
        self.result = s.message();
        Some(self.result.clone())
    }

    fn start(&mut self, ctx: &egui::Context, lib: &Library, photos: &[Photo]) {
        let roots = lib.roots();
        let Some(dest) = folder_path(&self.dest) else { return };
        if self.running.is_some() || place(&self.dest, &roots) != Place::Ready {
            return;
        }
        let saved: Vec<(String, String)> = lib
            .setting("backup_names")
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(name, root)| (root.to_string(), name.to_string()))
            .collect();
        let names = folder_names(&roots, &saved);
        let text: String = names.iter().map(|(root, name)| format!("{name}\t{root}\n")).collect();
        lib.set_setting("backup_names", &text);

        let inside = |p: &Path| relative(p, &roots, &names).map(|rel| (p.to_path_buf(), rel));
        let mut files: Vec<(PathBuf, PathBuf)> = photos.iter().filter_map(|p| inside(&p.path)).collect();
        let count = files.len();
        let folders: BTreeSet<&Path> = photos.iter().filter_map(|p| p.path.parent()).collect();
        for folder in folders {
            for ini in [".picasa.ini", "Picasa.ini"] {
                files.extend(Some(folder.join(ini)).filter(|p| p.is_file()).and_then(|p| inside(&p)));
            }
        }
        self.result.clear();
        self.running = Some(Running::start(ctx, Plan { files, photos: count, dest, db: self.db.clone() }));
    }

    /// Automatic backup: looks now and then (no busy loop) and starts one that is due.
    /// `ready` is false while the library is still being scanned.
    pub fn auto(&mut self, ctx: &egui::Context, lib: &Library, photos: &[Photo], ready: bool) {
        if !self.auto || self.running.is_some() || self.open || !ready || photos.is_empty() {
            return;
        }
        let wait = self.next_check.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.next_check = Instant::now() + CHECK;
        ctx.request_repaint_after(CHECK);
        if place(&self.dest, &lib.roots()) != Place::Ready {
            self.tried = None;
            return;
        }
        if self.tried.is_some_and(|t| t.elapsed() < Duration::from_secs(DAY)) {
            return;
        }
        // An empty mount point looks like a folder: a drive used before must still hold the backup.
        let unmounted = self.last_here().is_some() && !folder_path(&self.dest).is_some_and(|d| d.join(FOLDER).is_dir());
        if unmounted {
            self.tried = None;
        } else if self.last_here().is_none_or(|l| now().saturating_sub(l.time) >= DAY) {
            self.tried = Some(Instant::now());
            self.start(ctx, lib, photos);
        }
    }

    pub fn window(&mut self, ctx: &egui::Context, lib: &Library, photos: &[Photo]) {
        if !self.open {
            self.seen = None;
            return;
        }
        let stale = self.seen.as_ref().is_none_or(|(d, _, at)| *d != self.dest || at.elapsed() > Duration::from_secs(2));
        if stale {
            self.seen = Some((self.dest.clone(), place(&self.dest, &lib.roots()), Instant::now()));
        }
        ctx.request_repaint_after(Duration::from_secs(2)); // notice a drive being plugged in
        let here = self.seen.as_ref().map_or(Place::Empty, |s| s.1);
        let mut open = true;
        let mut go = false;
        let before = (self.dest.clone(), self.auto);
        egui::Window::new("Backup")
            .title_bar(false)
            .frame(theme::dialog_frame())
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.spacing_mut().item_spacing.y = theme::S2;
                if header(ui, Icon::Backup, "Backup") {
                    open = false;
                }
                ui.label("Copies your photos to this place. Never deletes anything there.");
                ui.label(theme::muted("If a photo changes, its older copy is kept in \"Previous versions\"."));
                ui.label(theme::muted("A USB drive, a network drive or a cloud folder such as Dropbox. Stars and edits are saved too."));

                ui.add_space(theme::S2);
                ui.label(theme::section("Destination"));
                ui.add_enabled_ui(self.running.is_none(), |ui| self.destination(ui));
                match here {
                    Place::Empty => note(ui, Icon::Drive, "Choose a drive, or type or paste a folder.", theme::muted_color()),
                    Place::NotFull => note(ui, Icon::Warning, "Type the full path of a folder.", theme::accent()),
                    Place::Missing => note(ui, Icon::Warning, "This drive isn't connected (or the folder doesn't exist). Plug it in or choose another.", theme::accent()),
                    Place::Inside => note(ui, Icon::Warning, "This folder is part of your library, so it would back up into itself. Choose another place.", theme::accent()),
                    Place::Ready => note(ui, Icon::FolderOpen, &format!("Saved in a folder called \"{FOLDER}\"."), theme::muted_color()),
                }

                ui.add_space(theme::S2);
                ui.label(theme::section("Status"));
                let last = match self.last_here() {
                    Some(l) => format!("Last backup: {} · {}", ago(now().saturating_sub(l.time)), plural(l.photos, "photo")),
                    None => "Never backed up".to_string(),
                };
                note(ui, Icon::Clock, &last, theme::text());
                if let Some(progress) = self.progress() {
                    let fraction = self.running.as_ref().map_or(0.0, |r| r.done.load(Ordering::Relaxed) as f32 / r.total.max(1) as f32);
                    ui.add(egui::ProgressBar::new(fraction).desired_height(8.0).corner_radius(4).fill(theme::ACCENT_DEEP));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(progress).color(theme::accent()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::button(ui, Some(Icon::Close), "Cancel", Kind::Secondary).clicked() {
                                self.cancel();
                            }
                        });
                    });
                } else if !self.result.is_empty() {
                    ui.add(Label::new(RichText::new(&self.result).color(theme::accent())).wrap());
                }

                ui.add_space(theme::S2);
                ui.checkbox(&mut self.auto, "Back up automatically when this drive is connected");
                ui.label(theme::muted("Once a day, while Photoloft is open."));

                ui.add_space(theme::S2);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    let ready = here == Place::Ready && !photos.is_empty() && self.running.is_none();
                    go = ui
                        .add_enabled_ui(ready, |ui| icons::button_sized(ui, Some(Icon::Play), "Back up now", Kind::Primary, 130.0))
                        .inner
                        .clicked();
                    if icons::button_sized(ui, Some(Icon::Close), "Close", Kind::Secondary, 130.0).clicked() {
                        open = false;
                    }
                });
            });
        self.open = open;
        if before != (self.dest.clone(), self.auto) {
            lib.set_setting("backup_dest", &self.dest);
            lib.set_setting("backup_auto", if self.auto { "1" } else { "0" });
            self.result.clear();
            self.tried = None;
            self.next_check = Instant::now();
        }
        if go {
            self.start(ctx, lib, photos);
        }
    }

    /// The destination box with the list of drives.
    fn destination(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
            let choose = icons::icon_text_button(ui, Icon::Folder, "Choose…");
            egui::Popup::menu(&choose).show(|ui| {
                ui.set_width(320.0);
                let found = drives();
                if found.is_empty() {
                    ui.label(theme::muted("No drives found. Plug one in, or type a folder."));
                }
                for drive in found {
                    let text = drive.to_string_lossy().into_owned();
                    if icons::menu_item(ui, Some(Icon::Drive), &text, "").clicked() {
                        self.dest = text;
                        ui.close();
                    }
                }
            });
            let field = TextEdit::singleline(&mut self.dest).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 7));
            ui.add(field.hint_text("Folder or drive"));
        });
    }
}

/// A line of help, state or warning with its icon.
fn note(ui: &mut egui::Ui, icon: Icon, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
        icons::paint(ui.painter(), rect, icon, color);
        ui.add(Label::new(RichText::new(text).size(12.0).color(color)).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[cfg(unix)]
    #[test]
    fn empty_mount_point_is_not_a_drive() {
        // A folder on the system disk under /mnt or /media looks like an unplugged drive.
        assert!(!unplugged_mount(Path::new("/home")));
        assert!(!unplugged_mount(Path::new("/mnt/surely-not-here-photoloft")));
    }

    #[test]
    fn repeated_folder_names_are_numbered_and_kept() {
        let roots = ["/a/Pictures".to_string(), "/b/pictures".to_string()];
        let first = folder_names(&roots, &[]);
        assert_eq!(first, pairs(&[("/a/Pictures", "Pictures"), ("/b/pictures", "pictures (2)")]));
        // A folder added later never takes over an earlier one's name, even if it sorts first.
        let later = folder_names(&["/0/Pictures".to_string()], &first);
        assert_eq!(later[2].1, "Pictures (3)");
        assert_eq!(folder_names(&roots, &first), first);
    }

    #[test]
    fn paths_inside_the_backup() {
        let roots = ["/a/Pictures".to_string(), "/a/Pictures/Trips".to_string()];
        let names = folder_names(&roots, &[]);
        let at = |p: &str| relative(Path::new(p), &roots, &names);
        assert_eq!(at("/a/Pictures/Trips/x.jpg"), Some(PathBuf::from("Pictures/Trips/x.jpg")));
        assert_eq!(at("/elsewhere/x.jpg"), None);
    }

    #[test]
    fn copies_new_and_changed_but_never_over_newer() {
        let t = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let (before, after) = (t - Duration::from_secs(60), t + Duration::from_secs(60));
        assert!(needs_copy((5, t), None));
        assert!(!needs_copy((5, t), Some((5, t))));
        assert!(!needs_copy((5, t), Some((5, t - Duration::from_secs(1)))));
        assert!(needs_copy((5, t), Some((5, before))));
        assert!(needs_copy((5, t), Some((4, t))));
        assert!(!needs_copy((5, t), Some((4, after))));
    }

    #[test]
    fn words_for_counts_and_times() {
        assert_eq!(count(3412), "3,412");
        assert_eq!(count(1_000_000), "1,000,000");
        assert_eq!(ago(3 * 3600), "3 hours ago");
        assert_eq!(ago(9 * DAY), "9 days ago");
    }

    #[test]
    fn backs_up_then_copies_only_what_changed() {
        let base = std::env::temp_dir().join(format!("photoloft-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (root, dest) = (base.join("Pictures"), base.join("it's a drive"));
        fs::create_dir_all(root.join("Trip")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(root.join("Trip/a.jpg"), "one").unwrap();
        fs::write(root.join("b.jpg"), "two").unwrap();
        fs::write(root.join("Trip/.picasa.ini"), "[a.jpg]").unwrap();
        let db = base.join("lib.sqlite3");
        Library::open(&db).unwrap();
        let id = library_id(&db).unwrap();
        assert_eq!(library_id(&db).unwrap(), id);

        let roots = vec![root.to_string_lossy().into_owned()];
        assert!(inside_library(&root.join("Trip"), &roots));
        assert!(!inside_library(&dest, &roots) && !inside_library(&base, &roots));
        let names = folder_names(&roots, &[]);
        let files = ["Trip/a.jpg", "b.jpg", "Trip/.picasa.ini"]
            .map(|f| (root.join(f), relative(&root.join(f), &roots, &names).unwrap()))
            .to_vec();
        let plan = Plan { files, photos: 2, dest: dest.clone(), db };
        let go = || run(&plan, &AtomicBool::new(false), &|_| {});

        let first = go();
        assert_eq!((first.copied, first.there, first.failed, first.library_error), (2, 0, 0, None));
        let out = dest.join(FOLDER);
        assert!(out.join("Pictures/Trip/.picasa.ini").is_file() && out.join(format!("photoloft-library-{id}.db")).is_file() && out.join(MANIFEST).is_file());

        let second = go();
        assert_eq!((second.copied, second.there, second.failed, second.library_error), (0, 2, 0, None));

        fs::write(root.join("b.jpg"), "two, edited").unwrap();
        let third = go();
        assert_eq!((third.copied, third.there), (1, 1));
        assert_eq!(fs::read_to_string(out.join("Pictures/b.jpg")).unwrap(), "two, edited");
        assert!(!out.join("Pictures/b.jpg.photoloft-part").exists());
        let _ = fs::remove_dir_all(&base);
    }

    /// A scratch folder with one destination and as many libraries as asked for.
    fn scratch(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("photoloft-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("drive")).unwrap();
        base
    }

    fn photo(path: &Path, text: &str, secs: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }

    /// Backs up `(original, path in the backup)` pairs with the library `db`.
    fn back_up(base: &Path, db: &str, files: &[(&Path, &str)]) -> Summary {
        let db = base.join(db);
        Library::open(&db).unwrap();
        let files: Vec<_> = files.iter().map(|(s, r)| (s.to_path_buf(), PathBuf::from(r))).collect();
        let plan = Plan { photos: files.len(), files, dest: base.join("drive"), db };
        let s = run(&plan, &AtomicBool::new(false), &|_| {});
        assert_eq!((s.failed, &s.first_error, &s.library_error), (0, &None, &None));
        s
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn two_libraries_never_overwrite_each_other() {
        let base = scratch("two");
        let (a, b, out) = (base.join("a/x.jpg"), base.join("b/x.jpg"), base.join("drive").join(FOLDER));
        photo(&a, "mine", 1_000_000);
        photo(&b, "theirs, newer", 2_000_000);
        back_up(&base, "one.db", &[(&a, "P/x.jpg")]);
        back_up(&base, "two.db", &[(&b, "P/x.jpg")]);
        assert_eq!(read(out.join("P/x.jpg")), "mine");
        assert_eq!(read(out.join("P/x (2).jpg")), "theirs, newer");
        // Each keeps updating its own.
        photo(&a, "mine, edited", 3_000_000);
        photo(&b, "theirs, edited", 3_000_000);
        back_up(&base, "one.db", &[(&a, "P/x.jpg")]);
        back_up(&base, "two.db", &[(&b, "P/x.jpg")]);
        assert_eq!(read(out.join("P/x.jpg")), "mine, edited");
        assert_eq!(read(out.join("P/x (2).jpg")), "theirs, edited");
        assert!(!out.join("P/x (3).jpg").exists());
        // Each has its own library snapshot, and a reinstall copies nothing that is already there.
        let again = back_up(&base, "three.db", &[(&a, "P/x.jpg")]);
        assert_eq!((again.copied, again.there), (0, 1));
        let snapshots = fs::read_dir(&out).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("photoloft-library-"));
        assert_eq!(snapshots.count(), 5); // three libraries, two of them saved twice
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn case_twins_stay_apart_after_one_is_deleted() {
        let base = scratch("case");
        let (big, small) = (base.join("a/IMG.JPG"), base.join("b/img.jpg"));
        let out = base.join("drive").join(FOLDER);
        photo(&big, "big", 1_000_000);
        photo(&small, "small one", 2_000_000);
        back_up(&base, "lib.db", &[(&big, "P/IMG.JPG"), (&small, "P/img.jpg")]);
        assert_eq!(read(out.join("P/img (2).jpg")), "small one");
        photo(&small, "small, edited", 3_000_000);
        back_up(&base, "lib.db", &[(&small, "P/img.jpg")]);
        assert_eq!(read(out.join("P/IMG.JPG")), "big");
        assert_eq!(read(out.join("P/img (2).jpg")), "small, edited");
        assert!(!out.join("P/img.jpg").exists() || read(out.join("P/img.jpg")) == "big");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn older_backups_are_adopted_only_when_identical() {
        let base = scratch("adopt");
        let (same, other) = (base.join("a/same.jpg"), base.join("a/other.jpg"));
        let out = base.join("drive").join(FOLDER);
        photo(&same, "same", 1_000_000);
        photo(&other, "new one", 2_000_000);
        photo(&out.join("P/same.jpg"), "same", 1_000_000);
        photo(&out.join("P/other.jpg"), "somebody's", 1_000);
        let s = back_up(&base, "lib.db", &[(&same, "P/same.jpg"), (&other, "P/other.jpg")]);
        assert_eq!((s.copied, s.there), (1, 1));
        assert_eq!(read(out.join("P/other.jpg")), "somebody's");
        assert_eq!(read(out.join("P/other (2).jpg")), "new one");
        photo(&same, "same, edited", 3_000_000);
        back_up(&base, "lib.db", &[(&same, "P/same.jpg")]);
        assert_eq!(read(out.join("P/same.jpg")), "same, edited");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_replaced_copy_is_kept() {
        let base = scratch("versions");
        let a = base.join("a/x.jpg");
        let out = base.join("drive").join(FOLDER);
        let kept = out.join(VERSIONS).join("P");
        photo(&a, "good", 1_000_000);
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        assert!(!out.join(VERSIONS).exists());
        // Only its date changed: nothing worth keeping twice.
        photo(&a, "good", 2_000_000);
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        assert!(!out.join(VERSIONS).exists());
        photo(&a, "damaged", 3_000_000);
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        assert_eq!((read(out.join("P/x.jpg")), read(kept.join("x.jpg"))), ("damaged".into(), "good".into()));
        photo(&a, "fixed", 4_000_000);
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        assert_eq!(read(out.join("P/x.jpg")), "fixed");
        assert_eq!((read(kept.join("x.jpg")), read(kept.join("x (2).jpg"))), ("good".into(), "damaged".into()));
        // A backup with nothing new adds no versions.
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 2);
        // A watched folder of that name gets another one in the backup.
        assert_eq!(folder_names(&["/a/Previous versions".to_string()], &[])[0].1, "Previous versions (2)");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn the_good_copy_stays_when_it_cannot_be_kept() {
        let base = scratch("blocked");
        let a = base.join("a/x.jpg");
        let out = base.join("drive").join(FOLDER);
        photo(&a, "good", 1_000_000);
        back_up(&base, "lib.db", &[(&a, "P/x.jpg")]);
        fs::write(out.join(VERSIONS), "a file in the way").unwrap();
        photo(&a, "damaged", 3_000_000);
        assert!(copy_file(&a, &out, Path::new("P/x.jpg"), &AtomicBool::new(false)).is_err());
        assert_eq!(read(out.join("P/x.jpg")), "good");
        assert!(!out.join("P/x.jpg.photoloft-part").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn manifest_fields_stay_on_one_line() {
        assert_eq!(field(Path::new("a\tb\n%.jpg")), "a%09b%0A%25.jpg");
    }
}
