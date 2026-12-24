//! The library: which folders to watch and an index of the photos in them (SQLite). Photos stay
//! where they are; scanning runs on its own thread and commits in small batches, so the window
//! never waits on it.
use crate::{edits::Edits, formats, picasa};
use rusqlite::{OptionalExtension, params, Connection};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::UNIX_EPOCH;

pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff"];

#[derive(Clone, Debug)]
pub struct Photo {
    pub id: i64,
    pub path: PathBuf,
    /// The folder the photo is in (full path).
    pub folder: String,
    pub name: String,
    pub mtime: i64,
    /// When the file was created (falls back to modified where the system does not say).
    pub ctime: i64,
    /// File size in bytes.
    pub size: i64,
    /// When it was taken, `YYYY:MM:DD HH:MM:SS` (from the camera, else the file's date): sorts as text.
    pub taken: String,
    pub star: bool,
    pub edits: Edits,
    /// 0 (not rated) to 5.
    pub rating: u8,
    /// Colour label: 0 (none) or an index into `tags::LABELS`.
    pub label: u8,
    pub caption: String,
}

pub struct Library {
    pub(crate) conn: Connection,
}

fn open_conn(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let conn = Connection::open(path)?;
    conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
    conn.execute_batch(
        "PRAGMA synchronous=NORMAL;
         PRAGMA busy_timeout=3000;
         CREATE TABLE IF NOT EXISTS roots(path TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS photos(
             id INTEGER PRIMARY KEY,
             path TEXT NOT NULL UNIQUE,
             folder TEXT NOT NULL,
             name TEXT NOT NULL,
             mtime INTEGER NOT NULL,
             size INTEGER NOT NULL,
             taken TEXT NOT NULL,
             star INTEGER NOT NULL DEFAULT 0,
             edits TEXT NOT NULL DEFAULT '');
         CREATE INDEX IF NOT EXISTS photos_folder ON photos(folder);",
    )?;
    conn.execute_batch(crate::albums::SCHEMA)?;
    conn.execute_batch(crate::smart::SCHEMA)?;
    conn.execute_batch(crate::tags::SCHEMA)?;
    for column in crate::tags::COLUMNS {
        let _ = conn.execute(column, []);
    }
    // Added in 0.1.1; older libraries get the column (filled in by the next scan).
    let _ = conn.execute("ALTER TABLE photos ADD COLUMN ctime INTEGER NOT NULL DEFAULT 0", []);
    Ok(conn)
}

/// Is `path` inside the folder `root` (or the folder itself)?
pub fn under(path: &str, root: &str) -> bool {
    Path::new(path).starts_with(root)
}

impl Library {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        Ok(Self { conn: open_conn(path)? })
    }

    pub fn roots(&self) -> Vec<String> {
        let Ok(mut st) = self.conn.prepare("SELECT path FROM roots ORDER BY path") else { return Vec::new() };
        let rows: Vec<String> = match st.query_map([], |r| r.get(0)) {
            Ok(it) => it.flatten().collect(),
            Err(_) => Vec::new(),
        };
        rows
    }

    pub fn add_root(&self, path: &str) -> rusqlite::Result<()> {
        self.conn.execute("INSERT OR IGNORE INTO roots(path) VALUES (?1)", [path])?;
        Ok(())
    }

    /// Stops watching a folder and forgets its photos (the files are not touched).
    pub fn remove_root(&self, path: &str) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM roots WHERE path = ?1", [path])?;
        let roots = self.roots();
        let mut st = self.conn.prepare("SELECT id, path FROM photos")?;
        let orphans: Vec<i64> = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .flatten()
            .filter(|(_, p)| !roots.iter().any(|r| under(p, r)))
            .map(|(id, _)| id)
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        for id in orphans {
            tx.execute("DELETE FROM photos WHERE id = ?1", [id])?;
        }
        tx.commit()
    }

    /// Every photo, by folder and then by date taken.
    /// A small saved preference (sort order and the like).
    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        let _ = self.conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)", [key, value]);
    }

    pub fn photos(&self) -> Vec<Photo> {
        let sql = "SELECT id, path, folder, name, mtime, taken, star, edits, size, ctime, rating, label, caption FROM photos ORDER BY folder, taken, name";
        let Ok(mut st) = self.conn.prepare(sql) else { return Vec::new() };
        let rows: Vec<Photo> = match st.query_map([], |r| {
            Ok(Photo {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
                folder: r.get(2)?,
                name: r.get(3)?,
                mtime: r.get(4)?,
                taken: r.get(5)?,
                star: r.get::<_, i64>(6)? != 0,
                edits: Edits::decode(&r.get::<_, String>(7)?),
                size: r.get(8)?,
                ctime: r.get(9)?,
                rating: r.get(10)?,
                label: r.get(11)?,
                caption: r.get(12)?,
            })
        }) {
            Ok(it) => it.flatten().collect(),
            Err(_) => Vec::new(),
        };
        rows
    }

    pub fn set_star(&self, id: i64, star: bool) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE photos SET star = ?1 WHERE id = ?2", params![star, id])?;
        Ok(())
    }

    /// Stars the photo at `path`; `false` if the library has not seen it yet.
    pub fn star_path(&self, path: &str) -> bool {
        self.conn.execute("UPDATE photos SET star = 1 WHERE path = ?1", [path]).is_ok_and(|n| n > 0)
    }

    /// Drops a photo from the library (after it went to the Trash).
    pub fn forget(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM photos WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Puts a forgotten photo back as it was: star, edits, rating, label and caption, and its old id unless a scan gave that id
    /// to another photo meanwhile. Returns the id it has now (Undo).
    pub fn put_back(&self, p: &Photo) -> rusqlite::Result<i64> {
        let taken: Option<String> =
            self.conn.query_row("SELECT path FROM photos WHERE id = ?1", params![p.id], |r| r.get(0)).optional()?;
        let path = p.path.to_string_lossy();
        let id = match taken {
            Some(other) if other != path => None,
            _ => Some(p.id),
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO photos(id, path, folder, name, mtime, size, taken, star, edits, ctime, rating, label, caption)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![id, path, p.folder, p.name, p.mtime, p.size, p.taken, p.star, p.edits.encode(), p.ctime, p.rating, p.label, p.caption],
        )?;
        Ok(id.unwrap_or_else(|| self.conn.last_insert_rowid()))
    }

    pub fn set_edits(&self, id: i64, edits: &Edits) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE photos SET edits = ?1 WHERE id = ?2", params![edits.encode(), id])?;
        Ok(())
    }
}

pub enum ScanMsg {
    Progress(usize),
    Done { total: usize, added: usize, removed: usize },
    Failed(String),
}

/// Scans the folders on a thread of its own; `notify` wakes the window for each message.
pub fn spawn_scan(db: PathBuf, roots: Vec<String>, tx: Sender<ScanMsg>, notify: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let progress = |n: usize| {
            let _ = tx.send(ScanMsg::Progress(n));
            notify();
        };
        let msg = match scan(&db, &roots, &progress) {
            Ok((total, added, removed)) => ScanMsg::Done { total, added, removed },
            Err(e) => ScanMsg::Failed(e.to_string()),
        };
        let _ = tx.send(msg);
        notify();
    });
}

pub fn is_photo(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        || formats::is_extra(path)
}

/// A photo found at a new path: (path, folder, name).
type Arrival = (String, String, String);

fn scan(db: &Path, roots: &[String], progress: &dyn Fn(usize)) -> rusqlite::Result<(usize, usize, usize)> {
    let conn = open_conn(db)?;
    let mut known: HashMap<String, (i64, i64)> = HashMap::new();
    let mut no_ctime: HashSet<String> = HashSet::new();
    {
        let mut st = conn.prepare("SELECT path, mtime, size, ctime FROM photos")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?;
        for (path, mtime, size, ctime) in rows.flatten() {
            if ctime == 0 {
                no_ctime.insert(path.clone());
            }
            known.insert(path, (mtime, size));
        }
    }
    let mut set_ctime = conn.prepare("UPDATE photos SET ctime = ?1 WHERE path = ?2")?;
    let mut seen: HashSet<String> = HashSet::new();
    // Folders that could not be read this time: their photos are not "gone".
    let mut unreadable: Vec<String> = Vec::new();
    // New paths by (mtime, size), to recognise a photo that was renamed or moved.
    let mut arrived: HashSet<String> = HashSet::new();
    // Every photo found, by (mtime, size): a moved photo's new row may already exist from a
    // scan that was stopped part way (rows are committed as they arrive).
    let mut seen_at: HashMap<(i64, i64), Vec<Arrival>> = HashMap::new();
    let (mut found, mut added, mut written) = (0usize, 0usize, 0usize);
    let mut upsert = conn.prepare(
        "INSERT INTO photos(path, folder, name, mtime, size, taken, star, edits, ctime) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime, size = excluded.size, taken = excluded.taken, ctime = excluded.ctime",
    )?;
    conn.execute_batch("BEGIN")?;
    for root in roots {
        let mut dirs = vec![PathBuf::from(root)];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                unreadable.push(dir.to_string_lossy().into_owned());
                continue;
            };
            let folder = dir.to_string_lossy().into_owned();
            let mut ini: Option<HashMap<String, picasa::Entry>> = None;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue; // hidden: .picasaoriginals, .thumbnails, .git ...
                }
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                if kind.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if !kind.is_file() || !is_photo(&path) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    seen.insert(path.to_string_lossy().into_owned()); // there, just unreadable now
                    continue;
                };
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let size = meta.len() as i64;
                let ctime = meta
                    .created()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(mtime, |d| d.as_secs() as i64);
                let key = path.to_string_lossy().into_owned();
                found += 1;
                if found % 250 == 0 {
                    progress(found);
                }
                let old = known.get(&key).copied();
                seen.insert(key.clone());
                seen_at.entry((mtime, size)).or_default().push((key.clone(), folder.clone(), name.clone()));
                if old == Some((mtime, size)) {
                    if no_ctime.contains(&key) {
                        set_ctime.execute(params![ctime, key])?;
                    }
                    continue;
                }
                let taken = exif_date(&path).unwrap_or_else(|| format_unix(mtime));
                // a new photo picks up what Picasa remembered about it
                let (star, edits) = if old.is_none() {
                    let ini = ini.get_or_insert_with(|| picasa::read_dir_ini(&dir));
                    picasa::lookup(ini, &name).map_or((false, String::new()), |e| (e.star, e.edits.encode()))
                } else {
                    (false, String::new())
                };
                upsert.execute(params![key, folder, name, mtime, size, taken, star, edits, ctime])?;
                if old.is_none() {
                    added += 1;
                    arrived.insert(key.clone());
                }
                written += 1;
                if written % 400 == 0 {
                    conn.execute_batch("COMMIT; BEGIN")?; // the window sees photos arrive
                }
            }
        }
    }
    // Forget photos that are gone, but only from folders that are there right now:
    // an unplugged drive keeps its photos in the library.
    let live: Vec<&String> = roots.iter().filter(|r| Path::new(r.as_str()).is_dir()).collect();
    let gone: Vec<&String> = known
        .keys()
        .filter(|p| !seen.contains(*p))
        .filter(|p| live.iter().any(|r| under(p, r)) || !roots.iter().any(|r| under(p, r)))
        .filter(|p| !unreadable.iter().any(|d| under(p, d)))
        .collect();
    // A photo that left one path and turned up at another (same time and size, and the only
    // such pair) was renamed or moved: keep its row, so its star, edits, tags and albums follow
    // it. The row at the new path is dropped only if nothing was set on it yet.
    let mut left: HashMap<(i64, i64), Vec<&String>> = HashMap::new();
    for p in &gone {
        left.entry(known[*p]).or_default().push(p);
    }
    let mut moved: HashSet<&String> = HashSet::new();
    let mut arrived_moved = 0;
    {
        let mut blank = conn.prepare(
            "SELECT 1 FROM photos WHERE path = ?1 AND star = 0 AND edits = '' AND rating = 0 AND label = 0
             AND caption = '' AND NOT EXISTS (SELECT 1 FROM photo_tags WHERE photo_id = photos.id)
             AND NOT EXISTS (SELECT 1 FROM album_photos WHERE photo_id = photos.id)",
        )?;
        let mut drop_new = conn.prepare("DELETE FROM photos WHERE path = ?1")?;
        let mut follow = conn.prepare("UPDATE photos SET path = ?1, folder = ?2, name = ?3 WHERE path = ?4")?;
        for (key, from) in &left {
            let [old] = from.as_slice() else { continue };
            let candidates: Vec<&Arrival> = seen_at
                .get(key)
                .map(|list| list.iter().filter(|(p, ..)| arrived.contains(p) || blank.exists([p]).unwrap_or(false)).collect())
                .unwrap_or_default();
            if let [(new, folder, name)] = candidates.as_slice() {
                if arrived.contains(new) {
                    arrived_moved += 1;
                }
                drop_new.execute([new])?;
                follow.execute(params![new, folder, name, old])?;
                moved.insert(old);
            }
        }
    }
    {
        let mut del = conn.prepare("DELETE FROM photos WHERE path = ?1")?;
        for p in gone.iter().filter(|p| !moved.contains(*p)) {
            // Looked at again: Undo may have brought it back from the Trash while we scanned.
            if Path::new(p.as_str()).symlink_metadata().is_err() {
                del.execute([p])?;
            }
        }
    }
    conn.execute_batch("COMMIT")?;
    Ok((found, added - arrived_moved, gone.len() - moved.len()))
}

/// The date a camera wrote into the photo. Reads only the start of the file and takes the
/// earliest EXIF-style date there (the moment it was taken, not when it was last edited).
pub fn exif_date(path: &Path) -> Option<String> {
    if formats::is_extra(path) {
        return formats::details(path).meta.date;
    }
    let mut buf = Vec::with_capacity(64 * 1024);
    fs::File::open(path).ok()?.take(128 * 1024).read_to_end(&mut buf).ok()?;
    find_date(&buf)
}

pub fn find_date(buf: &[u8]) -> Option<String> {
    let mut best: Option<&[u8]> = None;
    for w in buf.windows(19) {
        if w[4] == b':' && looks_like_date(w) && best.is_none_or(|b| w < b) {
            best = Some(w);
        }
    }
    best.map(|b| String::from_utf8_lossy(b).into_owned())
}

fn looks_like_date(w: &[u8]) -> bool {
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    if !digits.iter().all(|&i| w[i].is_ascii_digit())
        || w[7] != b':'
        || w[10] != b' '
        || w[13] != b':'
        || w[16] != b':'
    {
        return false;
    }
    let n = |a: usize, b: usize| w[a..b].iter().fold(0u32, |acc, d| acc * 10 + (d - b'0') as u32);
    (1900..=2100).contains(&n(0, 4))
        && (1..=12).contains(&n(5, 7))
        && (1..=31).contains(&n(8, 10))
        && n(11, 13) < 24
        && n(14, 16) < 60
        && n(17, 19) < 61
}

/// Seconds since 1970 (UTC) as `YYYY:MM:DD HH:MM:SS`.
pub fn format_unix(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `2024:05:01 10:00:00` as `1 May 2024`.
pub fn pretty_date(taken: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let year = taken.get(0..4);
    let month = taken.get(5..7).and_then(|m| m.parse::<usize>().ok()).filter(|m| (1..=12).contains(m));
    let day = taken.get(8..10).and_then(|d| d.parse::<u32>().ok());
    match (year, month, day) {
        (Some(y), Some(m), Some(d)) => format!("{d} {} {y}", MONTHS[m - 1]),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_from_unix_time() {
        assert_eq!(format_unix(0), "1970:01:01 00:00:00");
        assert_eq!(format_unix(951_782_400), "2000:02:29 00:00:00");
        assert_eq!(format_unix(1_714_557_600), "2024:05:01 10:00:00");
        assert_eq!(pretty_date("2024:05:01 10:00:00"), "1 May 2024");
        assert_eq!(pretty_date("junk"), "");
    }

    #[test]
    fn finds_the_earliest_camera_date() {
        let mut buf = b"Exif\0\0junk 2021:07:04 18:30:00\0more 2019:12:25 08:00:00\0".to_vec();
        buf.extend_from_slice(b"9999:99:99 99:99:99 0000:00:00 00:00:00");
        assert_eq!(find_date(&buf).as_deref(), Some("2019:12:25 08:00:00"));
        assert_eq!(find_date(b"no date here"), None);
    }

    #[test]
    fn scan_indexes_photos_and_picasa_stars() {
        let root = std::env::temp_dir().join(format!("photoloft-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let trip = root.join("Trip");
        fs::create_dir_all(trip.join(".picasaoriginals")).unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50])).save(trip.join("a.jpg")).unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([20, 100, 50])).save(trip.join("b.png")).unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([0, 0, 0])).save(trip.join(".picasaoriginals/a.jpg")).unwrap();
        fs::write(trip.join("notes.txt"), "not a photo").unwrap();
        fs::write(trip.join(".picasa.ini"), "[a.jpg]\nstar=yes\nrotate=rotate(2)\n").unwrap();

        let db = root.join("lib.sqlite3");
        let lib = Library::open(&db).unwrap();
        let r = root.to_string_lossy().into_owned();
        lib.add_root(&r).unwrap();
        let (total, added, removed) = scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
        assert_eq!((total, added, removed), (2, 2, 0));
        let photos = lib.photos();
        let a = photos.iter().find(|p| p.name == "a.jpg").unwrap();
        assert!(a.star && a.edits.rot == 2);

        fs::remove_file(trip.join("b.png")).unwrap();
        let (_, added, removed) = scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
        assert_eq!((added, removed), (0, 1));

        lib.remove_root(&r).unwrap();
        assert!(lib.photos().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_moved_photo_keeps_its_star_and_albums_and_unreadable_folders_keep_theirs() {
        let root = std::env::temp_dir().join(format!("photoloft-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (a, b, c) = (root.join("A"), root.join("B"), root.join("C"));
        for d in [&a, &b, &c] {
            fs::create_dir_all(d).unwrap();
        }
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50])).save(a.join("x.jpg")).unwrap();
        image::RgbImage::from_pixel(9, 9, image::Rgb([1, 2, 3])).save(c.join("y.jpg")).unwrap();
        let db = root.join("lib.sqlite3");
        let lib = Library::open(&db).unwrap();
        let r = root.to_string_lossy().into_owned();
        lib.add_root(&r).unwrap();
        scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
        let x = lib.photos().into_iter().find(|p| p.name == "x.jpg").unwrap();
        lib.set_star(x.id, true).unwrap();
        let album = lib.create_album("Trip").unwrap();
        lib.add_to_album(album, &[x.id]).unwrap();

        // Renamed into another folder: same row, same star, same album.
        fs::rename(a.join("x.jpg"), b.join("renamed.jpg")).unwrap();
        let (total, added, removed) = scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
        assert_eq!((total, added, removed), (2, 0, 0));
        let moved = lib.photos().into_iter().find(|p| p.name == "renamed.jpg").unwrap();
        assert_eq!(moved.id, x.id);
        assert!(moved.star);
        assert!(lib.album_members(album).contains(&x.id));

        // Moved again, but the scan that saw the new path stopped part way: its blank row is
        // already in the library. The next scan still lets the star and album follow.
        fs::rename(b.join("renamed.jpg"), a.join("again.jpg")).unwrap();
        let meta = fs::metadata(a.join("again.jpg")).unwrap();
        let mtime = meta.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
        let again = a.join("again.jpg").to_string_lossy().into_owned();
        lib.conn
            .execute(
                "INSERT INTO photos(path, folder, name, mtime, size, taken) VALUES (?1, ?2, 'again.jpg', ?3, ?4, '')",
                params![again, a.to_string_lossy(), mtime, meta.len() as i64],
            )
            .unwrap();
        let (_, _, removed) = scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
        assert_eq!(removed, 0);
        let back = lib.photos().into_iter().find(|p| p.name == "again.jpg").unwrap();
        assert_eq!(back.id, x.id);
        assert!(back.star && lib.album_members(album).contains(&x.id));

        // A folder that can't be read for a moment loses nothing.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&c, fs::Permissions::from_mode(0o000)).unwrap();
            let readable_anyway = fs::read_dir(&c).is_ok(); // running as root
            let (_, _, removed) = scan(&db, std::slice::from_ref(&r), &|_| {}).unwrap();
            fs::set_permissions(&c, fs::Permissions::from_mode(0o755)).unwrap();
            if !readable_anyway {
                assert_eq!(removed, 0);
                assert!(lib.photos().iter().any(|p| p.name == "y.jpg"));
            }
        }
        let _ = fs::remove_dir_all(&root);
    }
}
