//! Albums: named lists of photos kept in the library. They never move or copy a file; a photo can
//! be in any number of them. A trigger (see `SCHEMA`) drops a photo's memberships with its row.
use crate::library::{is_photo, Library};
use rusqlite::params;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Run on every open, so older libraries simply gain the tables. Photo ids can be given out again
/// after a row goes, so memberships must go with it (the trigger); album ids are never reused.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS albums(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        created INTEGER NOT NULL,
        cover_photo_id INTEGER NULL,
        sort_order INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS album_photos(
        album_id INTEGER NOT NULL,
        photo_id INTEGER NOT NULL,
        added INTEGER NOT NULL,
        position INTEGER NOT NULL,
        PRIMARY KEY(album_id, photo_id));
    CREATE INDEX IF NOT EXISTS album_photos_photo ON album_photos(photo_id);
    CREATE INDEX IF NOT EXISTS album_photos_order ON album_photos(album_id, position);
    CREATE TRIGGER IF NOT EXISTS album_photo_gone AFTER DELETE ON photos BEGIN
        DELETE FROM album_photos WHERE photo_id = old.id;
        UPDATE albums SET cover_photo_id = NULL WHERE cover_photo_id = old.id;
    END;";

/// Imported album entries still waiting for a scan to index their file: `name<TAB>path` lines.
const WAITING: &str = "takeout_albums";

#[derive(Clone, Debug, PartialEq)]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub count: usize,
}

/// A photo's place in one album, or one of its tags (kept while it is in the Trash, for Undo).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Membership {
    Album { album: i64, added: i64, position: i64 },
    Tag(i64),
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Library {
    /// Every album, in the order they were made, with how many photos each holds.
    pub fn albums(&self) -> Vec<Album> {
        let sql = "SELECT a.id, a.name, COUNT(p.id) FROM albums a
             LEFT JOIN album_photos m ON m.album_id = a.id LEFT JOIN photos p ON p.id = m.photo_id
             GROUP BY a.id ORDER BY a.sort_order, a.id";
        let Ok(mut st) = self.conn.prepare(sql) else { return Vec::new() };
        let rows = st.query_map([], |r| Ok(Album { id: r.get(0)?, name: r.get(1)?, count: r.get::<_, i64>(2)? as usize }));
        rows.map(|it| it.flatten().collect()).unwrap_or_default()
    }

    /// The album with this name, whatever its letter case.
    fn album_named(&self, name: &str) -> Option<i64> {
        let name = name.to_lowercase();
        self.albums().into_iter().find(|a| a.name.to_lowercase() == name).map(|a| a.id)
    }

    /// A name for a new album or a new name for `id`, or why it will not do.
    fn check_name<'a>(&self, name: &'a str, id: Option<i64>) -> Result<&'a str, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("An album needs a name.".into());
        }
        if self.album_named(name).is_some_and(|other| Some(other) != id) {
            return Err(format!("There is already an album called “{name}”."));
        }
        Ok(name)
    }

    pub fn create_album(&self, name: &str) -> Result<i64, String> {
        let name = self.check_name(name, None)?;
        self.conn
            .execute(
                "INSERT INTO albums(name, created, sort_order)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(sort_order), 0) + 1 FROM albums))",
                params![name, now()],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_album(&self, id: i64, name: &str) -> Result<(), String> {
        let name = self.check_name(name, Some(id))?;
        self.conn.execute("UPDATE albums SET name = ?1 WHERE id = ?2", params![name, id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Deletes the list only; the photos stay in the library and on disk.
    pub fn delete_album(&self, id: i64) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM album_photos WHERE album_id = ?1", [id])?;
        tx.execute("DELETE FROM albums WHERE id = ?1", [id])?;
        tx.commit()
    }

    /// Adds these photos at the end, skipping those already there. Returns how many were new.
    pub fn add_to_album(&self, album: i64, photos: &[i64]) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut position: i64 =
            tx.query_row("SELECT COALESCE(MAX(position), 0) FROM album_photos WHERE album_id = ?1", [album], |r| r.get(0))?;
        let mut added = 0;
        {
            let mut st = tx.prepare(
                "INSERT OR IGNORE INTO album_photos(album_id, photo_id, added, position)
                 SELECT a.id, p.id, ?3, ?4 FROM albums a, photos p WHERE a.id = ?1 AND p.id = ?2",
            )?;
            for &photo in photos {
                position += 1;
                added += st.execute(params![album, photo, now(), position])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn remove_from_album(&self, album: i64, photos: &[i64]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for &photo in photos {
            tx.execute("DELETE FROM album_photos WHERE album_id = ?1 AND photo_id = ?2", [album, photo])?;
        }
        tx.commit()
    }

    pub fn album_members(&self, album: i64) -> HashSet<i64> {
        let Ok(mut st) = self.conn.prepare("SELECT photo_id FROM album_photos WHERE album_id = ?1") else {
            return HashSet::new();
        };
        st.query_map([album], |r| r.get(0)).map(|it| it.flatten().collect()).unwrap_or_default()
    }

    pub fn memberships(&self, photo: i64) -> Vec<Membership> {
        let sql = "SELECT album_id, added, position FROM album_photos WHERE photo_id = ?1 ORDER BY album_id";
        let Ok(mut st) = self.conn.prepare(sql) else { return Vec::new() };
        let rows = st.query_map([photo], |r| Ok(Membership::Album { album: r.get(0)?, added: r.get(1)?, position: r.get(2)? }));
        let mut all: Vec<Membership> = rows.map(|it| it.flatten().collect()).unwrap_or_default();
        let Ok(mut st) = self.conn.prepare("SELECT tag_id FROM photo_tags WHERE photo_id = ?1 ORDER BY tag_id") else { return all };
        if let Ok(rows) = st.query_map([photo], |r| r.get(0).map(Membership::Tag)) {
            all.extend(rows.flatten());
        }
        all
    }

    /// Puts a restored photo back into the albums it was in and gives it its tags again (those
    /// that still exist).
    pub fn rejoin(&self, photo: i64, was_in: &[Membership]) -> rusqlite::Result<()> {
        for &m in was_in {
            match m {
                Membership::Album { album, added, position } => self.conn.execute(
                    "INSERT OR IGNORE INTO album_photos(album_id, photo_id, added, position)
                     SELECT id, ?2, ?3, ?4 FROM albums WHERE id = ?1",
                    params![album, photo, added, position],
                )?,
                Membership::Tag(tag) => self.conn.execute(
                    "INSERT OR IGNORE INTO photo_tags(tag_id, photo_id) SELECT id, ?2 FROM tags WHERE id = ?1",
                    params![tag, photo],
                )?,
            };
        }
        Ok(())
    }

    /// Notes what a Google Takeout import listed in `<dest>/Albums/*.txt`, to be filled in once
    /// the scan has seen the files.
    pub fn queue_takeout_albums(&self, dest: &Path) {
        let Ok(lists) = fs::read_dir(dest.join("Albums")) else { return };
        let mut lines: Vec<String> = self.setting(WAITING).unwrap_or_default().lines().map(str::to_string).collect();
        let mut seen: HashSet<String> = lines.iter().cloned().collect();
        let mut files: Vec<_> = lists.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect();
        files.sort();
        for file in files {
            let (Some(name), Ok(list)) = (file.file_stem().and_then(|n| n.to_str()), fs::read_to_string(&file)) else { continue };
            for rel in list.lines().filter(|l| !l.trim().is_empty()) {
                let path = rel.split('/').fold(dest.to_path_buf(), |p, part| p.join(part));
                let line = format!("{name}\t{}", path.display());
                if is_photo(&path) && seen.insert(line.clone()) {
                    lines.push(line);
                }
            }
        }
        self.set_setting(WAITING, &lines.join("\n"));
    }

    /// Fills albums with the queued photos the library knows by now; the rest wait for a later
    /// scan (unless their file is gone from a destination that is there). Albums of the same name
    /// are merged.
    pub fn apply_takeout_albums(&self) {
        let waiting = self.setting(WAITING).unwrap_or_default();
        if waiting.is_empty() {
            return;
        }
        let mut left = Vec::new();
        let mut ready: Vec<(&str, Vec<i64>)> = Vec::new();
        for line in waiting.lines() {
            let Some((name, path)) = line.split_once('\t') else { continue };
            let id: Option<i64> =
                self.conn.query_row("SELECT id FROM photos WHERE path = ?1", [path], |r| r.get(0)).ok();
            match id {
                Some(id) => match ready.last_mut() {
                    Some((last, ids)) if *last == name => ids.push(id),
                    _ => ready.push((name, vec![id])),
                },
                // The list holds `<dest>/<year>/<file>`; `<dest>/Albums` is missing while the drive is.
                None if Path::new(path).is_file()
                    || Path::new(path).ancestors().nth(2).is_some_and(|dest| !dest.join("Albums").is_dir()) =>
                {
                    left.push(line)
                }
                None => {}
            }
        }
        for (name, ids) in ready {
            if let Some(album) = self.album_named(name).or_else(|| self.create_album(name).ok()) {
                let _ = self.add_to_album(album, &ids);
            }
        }
        self.set_setting(WAITING, &left.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-albums-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn add_photo(lib: &Library, path: &Path) -> i64 {
        lib.conn
            .execute(
                "INSERT INTO photos(path, folder, name, mtime, size, taken) VALUES (?1, 'f', 'n', 1, 1, 't')",
                [path.to_string_lossy()],
            )
            .unwrap();
        lib.conn.last_insert_rowid()
    }

    fn counts(lib: &Library) -> Vec<(String, usize)> {
        lib.albums().into_iter().map(|a| (a.name, a.count)).collect()
    }

    #[test]
    fn create_rename_delete_and_fill() {
        let dir = temp("basic");
        let lib = Library::open(&dir.join("lib.sqlite3")).unwrap();
        let (a, b) = (add_photo(&lib, Path::new("/p/a.jpg")), add_photo(&lib, Path::new("/p/b.jpg")));
        let beach = lib.create_album("  Beach ").unwrap();
        assert!(lib.create_album("beach").is_err() && lib.create_album("  ").is_err());
        let goa = lib.create_album("Goa").unwrap();
        assert!(lib.rename_album(goa, "BEACH").is_err());
        lib.rename_album(beach, "beach").unwrap(); // only the letter case changes
        assert_eq!(lib.add_to_album(beach, &[a, b, a, 999]).unwrap(), 2);
        assert_eq!(lib.add_to_album(beach, &[a]).unwrap(), 0);
        lib.add_to_album(goa, &[a]).unwrap();
        assert_eq!(counts(&lib), [("beach".into(), 2), ("Goa".into(), 1)]);
        lib.remove_from_album(beach, &[b]).unwrap();
        assert_eq!(lib.album_members(beach), HashSet::from([a]));
        lib.delete_album(beach).unwrap();
        assert_eq!(counts(&lib), [("Goa".into(), 1)]);
        assert_eq!(lib.photos().len(), 2, "deleting an album never touches photos");
        assert_eq!(lib.memberships(a).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trash_and_undo_keep_memberships() {
        let dir = temp("undo");
        let lib = Library::open(&dir.join("lib.sqlite3")).unwrap();
        let a = add_photo(&lib, Path::new("/p/a.jpg"));
        let album = lib.create_album("Beach").unwrap();
        let gone = lib.create_album("Gone").unwrap();
        lib.add_to_album(album, &[a]).unwrap();
        lib.add_to_album(gone, &[a]).unwrap();
        let photo = lib.photos().remove(0);
        let was_in = lib.memberships(a);
        lib.forget(a).unwrap();
        assert!(lib.memberships(a).is_empty());
        // another photo gets the old id and must not inherit the albums
        let other = add_photo(&lib, Path::new("/p/other.jpg"));
        assert_eq!(other, a);
        assert!(lib.memberships(other).is_empty());
        lib.delete_album(gone).unwrap();
        let back = lib.put_back(&photo).unwrap();
        lib.rejoin(back, &was_in).unwrap();
        assert_eq!(lib.album_members(album), HashSet::from([back]));
        assert_eq!(lib.memberships(back).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_older_library_gains_albums() {
        let dir = temp("migrate");
        let db = dir.join("lib.sqlite3");
        let old = rusqlite::Connection::open(&db).unwrap();
        old.execute_batch(
            "CREATE TABLE roots(path TEXT PRIMARY KEY);
             CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE photos(id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, folder TEXT NOT NULL,
                 name TEXT NOT NULL, mtime INTEGER NOT NULL, size INTEGER NOT NULL, taken TEXT NOT NULL,
                 star INTEGER NOT NULL DEFAULT 0, edits TEXT NOT NULL DEFAULT '');
             INSERT INTO photos(path, folder, name, mtime, size, taken, star) VALUES ('/p/a.jpg','/p','a.jpg',1,1,'t',1);",
        )
        .unwrap();
        drop(old);
        let lib = Library::open(&db).unwrap();
        let photo = lib.photos().remove(0);
        assert!(photo.star);
        let album = lib.create_album("Old friends").unwrap();
        assert_eq!(lib.add_to_album(album, &[photo.id]).unwrap(), 1);
        drop(lib);
        assert_eq!(counts(&Library::open(&db).unwrap()), [("Old friends".into(), 1)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn takeout_entries_wait_for_an_unplugged_destination() {
        let dir = temp("unplugged");
        let (dest, away) = (dir.join("drive"), dir.join("away"));
        fs::create_dir_all(dest.join("Albums")).unwrap();
        fs::write(dest.join("Albums/Goa.txt"), "2019/a.jpg\n").unwrap();
        let lib = Library::open(&dir.join("lib.sqlite3")).unwrap();
        lib.queue_takeout_albums(&dest);
        fs::rename(&dest, &away).unwrap();
        lib.apply_takeout_albums();
        fs::create_dir_all(&dest).unwrap(); // an empty mount point
        lib.apply_takeout_albums();
        assert!(lib.setting(WAITING).is_some_and(|w| w.starts_with("Goa\t")));
        fs::remove_dir(&dest).unwrap();
        fs::rename(&away, &dest).unwrap();
        lib.apply_takeout_albums(); // back, and the file is truly gone
        assert_eq!(lib.setting(WAITING).as_deref(), Some(""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn takeout_lists_fill_albums_once() {
        let dest = temp("takeout");
        fs::create_dir_all(dest.join("Albums")).unwrap();
        fs::create_dir_all(dest.join("2019")).unwrap();
        fs::write(dest.join("2019/a.jpg"), "a").unwrap();
        fs::write(dest.join("2019/late.jpg"), "l").unwrap();
        fs::write(dest.join("Albums/Goa trip.txt"), "2019/a.jpg\n2019/late.jpg\n2019/clip.mp4\n2019/missing.jpg\n").unwrap();
        let lib = Library::open(&dest.join("lib.sqlite3")).unwrap();
        lib.create_album("goa TRIP").unwrap();
        add_photo(&lib, &dest.join("2019").join("a.jpg"));
        lib.queue_takeout_albums(&dest);
        lib.apply_takeout_albums();
        assert_eq!(counts(&lib), [("goa TRIP".into(), 1)], "merged by name; the rest waits");
        add_photo(&lib, &dest.join("2019").join("late.jpg"));
        lib.apply_takeout_albums();
        assert_eq!(counts(&lib), [("goa TRIP".into(), 2)]);
        assert_eq!(lib.setting(WAITING).as_deref(), Some(""));
        lib.queue_takeout_albums(&dest); // imported again
        lib.apply_takeout_albums();
        assert_eq!(counts(&lib), [("goa TRIP".into(), 2)]);
        let _ = fs::remove_dir_all(&dest);
    }
}
