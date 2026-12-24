//! What people write about their photos: ratings, colour labels, captions and tags. Everything
//! lives in Photoloft's database (so the library snapshot in a backup carries it) and never in the
//! photo files. Writing XMP sidecars, so Lightroom can read it, is a later step.
//!
//! Ratings, labels and captions are columns of the photo's row; tags are their own tables, and a
//! trigger drops a photo's tag links with its row (Undo puts them back, see `albums::Membership`).
use crate::library::{is_photo, Library};
use crate::takeout::{Json, INDEX};
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Run on every open, after the `photos` table exists.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS tags(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE);
    CREATE TABLE IF NOT EXISTS photo_tags(
        tag_id INTEGER NOT NULL,
        photo_id INTEGER NOT NULL,
        PRIMARY KEY(tag_id, photo_id));
    CREATE INDEX IF NOT EXISTS photo_tags_photo ON photo_tags(photo_id);
    CREATE TRIGGER IF NOT EXISTS photo_tag_gone AFTER DELETE ON photos BEGIN
        DELETE FROM photo_tags WHERE photo_id = old.id;
    END;";

/// Columns older libraries gain (an error only means the column is already there).
pub const COLUMNS: [&str; 3] = [
    "ALTER TABLE photos ADD COLUMN rating INTEGER NOT NULL DEFAULT 0",
    "ALTER TABLE photos ADD COLUMN label INTEGER NOT NULL DEFAULT 0",
    "ALTER TABLE photos ADD COLUMN caption TEXT NOT NULL DEFAULT ''",
];

/// Colour labels by number; 0 is none. Keys 6 to 9 set the first four, as in Lightroom.
pub const LABELS: [&str; 6] = ["None", "Red", "Yellow", "Green", "Blue", "Purple"];

/// Imported captions and people still waiting for a scan: `dest<TAB>relative path` lines.
const WAITING: &str = "takeout_meta";

#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub count: usize,
}

/// One line of the sidebar's tag list.
#[derive(Clone, Debug, PartialEq)]
pub struct TagRow {
    /// `None` for a group heading that is not a tag itself ("Places" above "Places/Dhaka").
    pub tag: Option<i64>,
    /// What clicking it shows: this tag and everything nested under it.
    pub path: String,
    pub label: String,
    pub nested: bool,
    pub count: usize,
}

/// A tag name as it is stored: parts trimmed, empty parts dropped, joined with "/".
pub fn clean_name(name: &str) -> String {
    let parts: Vec<String> = name
        .split('/')
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("/").chars().take(80).collect::<String>().trim_end_matches(['/', ' ']).to_string()
}

/// Is `name` the tag `path`, or nested under it? Both in lower case.
pub fn within(name: &str, path: &str) -> bool {
    name.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The sidebar list: tags by name, grouped by their first segment.
pub fn rows(tags: &[Tag], of_photo: &HashMap<i64, Vec<i64>>) -> Vec<TagRow> {
    let mut sorted: Vec<(String, String, &Tag)> = tags
        .iter()
        .map(|t| {
            let low = t.name.to_lowercase();
            (low.split('/').next().unwrap_or_default().to_string(), low, t)
        })
        .collect();
    sorted.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    // A photo counts once per group, however many of its tags are in it (one pass over the photos).
    let group_of: HashMap<i64, usize> = sorted
        .chunk_by(|a, b| a.0 == b.0)
        .enumerate()
        .flat_map(|(i, group)| group.iter().map(move |g| (g.2.id, i)))
        .collect();
    let mut totals: HashMap<usize, usize> = HashMap::new();
    let mut seen = Vec::new();
    for ids in of_photo.values() {
        seen.clear();
        seen.extend(ids.iter().filter_map(|id| group_of.get(id)));
        seen.sort_unstable();
        seen.dedup();
        for &group in &seen {
            *totals.entry(group).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    for (at, group) in sorted.chunk_by(|a, b| a.0 == b.0).enumerate() {
        let (head, low, first) = &group[0];
        let own = (low == head).then_some(*first);
        let children = &group[own.is_some() as usize..];
        let label = first.name.split('/').next().unwrap_or_default().to_string();
        let count = totals.get(&at).copied().unwrap_or(0);
        out.push(TagRow { tag: own.map(|t| t.id), path: label.clone(), label, nested: false, count });
        for (_, _, t) in children {
            let label = t.name.split_once('/').map_or(t.name.as_str(), |x| x.1).to_string();
            out.push(TagRow { tag: Some(t.id), path: t.name.clone(), label, nested: true, count: t.count });
        }
    }
    out
}

/// Type-ahead: tags matching what was typed, best first (exact, start of the name, start of a
/// segment, anywhere), then the most used.
pub fn suggest<'a>(tags: &'a [Tag], typed: &str, skip: &HashSet<i64>) -> Vec<&'a Tag> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, &Tag)> = tags
        .iter()
        .filter(|t| !skip.contains(&t.id))
        .filter_map(|t| {
            let name = t.name.to_lowercase();
            let rank = if name == typed {
                0
            } else if name.starts_with(&typed) {
                1
            } else if name.split(['/', ' ']).any(|p| p.starts_with(&typed)) {
                2
            } else if name.contains(&typed) {
                3
            } else {
                return None;
            };
            Some((rank, t))
        })
        .collect();
    found.sort_by(|a, b| (a.0, std::cmp::Reverse(a.1.count), &a.1.name).cmp(&(b.0, std::cmp::Reverse(b.1.count), &b.1.name)));
    found.into_iter().take(6).map(|f| f.1).collect()
}

impl Library {
    /// Every tag by name, with how many photos carry it.
    pub fn tags(&self) -> Vec<Tag> {
        let sql = "SELECT t.id, t.name, COUNT(p.id) FROM tags t
             LEFT JOIN photo_tags m ON m.tag_id = t.id LEFT JOIN photos p ON p.id = m.photo_id
             GROUP BY t.id ORDER BY t.name";
        let Ok(mut st) = self.conn.prepare(sql) else { return Vec::new() };
        let rows = st.query_map([], |r| Ok(Tag { id: r.get(0)?, name: r.get(1)?, count: r.get::<_, i64>(2)? as usize }));
        rows.map(|it| it.flatten().collect()).unwrap_or_default()
    }

    /// Each photo's tag ids, for searching and drawing without asking the database again.
    pub fn photo_tags(&self) -> HashMap<i64, Vec<i64>> {
        let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
        let Ok(mut st) = self.conn.prepare("SELECT photo_id, tag_id FROM photo_tags") else { return map };
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
            for (photo, tag) in rows.flatten() {
                map.entry(photo).or_default().push(tag);
            }
        }
        map
    }

    /// The tag with this name, whatever its letter case: (id, name as stored).
    fn tag_named(&self, name: &str) -> Option<(i64, String)> {
        // Compared here: SQLite's NOCASE only knows ASCII.
        let name = name.to_lowercase();
        let mut st = self.conn.prepare("SELECT id, name FROM tags").ok()?;
        let all: Vec<(i64, String)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).ok()?.flatten().collect();
        all.into_iter().find(|t| t.1.to_lowercase() == name)
    }

    /// The tag with this name, made if it is new: (id, name as stored).
    fn tag_for(&self, name: &str) -> Result<(i64, String), String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err("A tag needs a name.".into());
        }
        if let Some(found) = self.tag_named(&name) {
            return Ok(found);
        }
        self.conn.execute("INSERT INTO tags(name) VALUES (?1)", [&name]).map_err(|e| e.to_string())?;
        Ok((self.conn.last_insert_rowid(), name))
    }

    /// Puts a tag on these photos. Returns the tag's name and how many did not have it yet.
    pub fn tag_photos(&self, name: &str, photos: &[i64]) -> Result<(String, usize), String> {
        let (tag, name) = self.tag_for(name)?;
        let added = self.link(tag, photos).map_err(|e| e.to_string())?;
        Ok((name, added))
    }

    fn link(&self, tag: i64, photos: &[i64]) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut added = 0;
        {
            let mut st = tx.prepare("INSERT OR IGNORE INTO photo_tags(tag_id, photo_id) SELECT ?1, id FROM photos WHERE id = ?2")?;
            for &photo in photos {
                added += st.execute([tag, photo])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn untag_photos(&self, tag: i64, photos: &[i64]) -> rusqlite::Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut removed = 0;
        for &photo in photos {
            removed += tx.execute("DELETE FROM photo_tags WHERE tag_id = ?1 AND photo_id = ?2", [tag, photo])?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Renames a tag; if another tag has the new name, the two become one. Returns the name it has now.
    pub fn rename_tag(&self, id: i64, name: &str) -> Result<String, String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err("A tag needs a name.".into());
        }
        let err = |e: rusqlite::Error| e.to_string();
        match self.tag_named(&name) {
            Some((other, kept)) if other != id => {
                let tx = self.conn.unchecked_transaction().map_err(err)?;
                tx.execute(
                    "INSERT OR IGNORE INTO photo_tags(tag_id, photo_id) SELECT ?1, photo_id FROM photo_tags WHERE tag_id = ?2",
                    [other, id],
                )
                .map_err(err)?;
                tx.execute("DELETE FROM photo_tags WHERE tag_id = ?1", [id]).map_err(err)?;
                tx.execute("DELETE FROM tags WHERE id = ?1", [id]).map_err(err)?;
                tx.commit().map_err(err)?;
                Ok(kept)
            }
            _ => {
                self.conn.execute("UPDATE tags SET name = ?1 WHERE id = ?2", params![name, id]).map_err(err)?;
                Ok(name)
            }
        }
    }

    /// Deletes the tag only; the photos stay as they are.
    pub fn delete_tag(&self, id: i64) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM photo_tags WHERE tag_id = ?1", [id])?;
        tx.execute("DELETE FROM tags WHERE id = ?1", [id])?;
        tx.commit()
    }

    /// One statement per photo inside one transaction.
    fn set_column(&self, sql: &str, value: u8, photos: &[i64]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare(sql)?;
            for &photo in photos {
                st.execute(params![value, photo])?;
            }
        }
        tx.commit()
    }

    pub fn set_rating(&self, photos: &[i64], rating: u8) -> rusqlite::Result<()> {
        self.set_column("UPDATE photos SET rating = ?1 WHERE id = ?2", rating.min(5), photos)
    }

    pub fn set_label(&self, photos: &[i64], label: u8) -> rusqlite::Result<()> {
        self.set_column("UPDATE photos SET label = ?1 WHERE id = ?2", label.min(5), photos)
    }

    pub fn set_caption(&self, photo: i64, caption: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE photos SET caption = ?1 WHERE id = ?2", params![caption, photo])?;
        Ok(())
    }

    /// Notes which photos of a Google Takeout import have a description or people, to be filled
    /// in once the scan has seen the files.
    pub fn queue_takeout_meta(&self, dest: &Path) {
        let Some(photos) = read_index(dest) else { return };
        let mut lines: Vec<String> = self.setting(WAITING).unwrap_or_default().lines().map(str::to_string).collect();
        let mut seen: HashSet<String> = lines.iter().cloned().collect();
        for (rel, (caption, people)) in photos {
            let line = format!("{}\t{rel}", dest.display());
            if (!caption.is_empty() || !people.is_empty()) && is_photo(Path::new(&rel)) && seen.insert(line.clone()) {
                lines.push(line);
            }
        }
        self.set_setting(WAITING, &lines.join("\n"));
    }

    /// Descriptions become captions (never over one already there) and people become tags, for the
    /// queued photos the library knows by now; the rest wait (unless their file is gone).
    pub fn apply_takeout_meta(&self) {
        let waiting = self.setting(WAITING).unwrap_or_default();
        if waiting.is_empty() {
            return;
        }
        let mut indexes = HashMap::new();
        let mut left = Vec::new();
        let mut people_of: HashMap<String, Vec<i64>> = HashMap::new();
        let Ok(tx) = self.conn.unchecked_transaction() else { return };
        for line in waiting.lines() {
            let Some((dest, rel)) = line.split_once('\t') else { continue };
            let index = indexes.entry(dest).or_insert_with(|| read_index(Path::new(dest)));
            // The index can't be read now (an unplugged drive): wait.
            let Some(index) = index else {
                left.push(line);
                continue;
            };
            let Some((caption, people)) = index.get(rel) else { continue };
            let path = rel.split('/').fold(Path::new(dest).to_path_buf(), |p, part| p.join(part));
            let id: Option<i64> =
                tx.query_row("SELECT id FROM photos WHERE path = ?1", [path.to_string_lossy()], |r| r.get(0)).ok();
            match id {
                Some(id) => {
                    if !caption.is_empty() {
                        let _ = tx.execute("UPDATE photos SET caption = ?1 WHERE id = ?2 AND caption = ''", params![caption, id]);
                    }
                    for person in people {
                        people_of.entry(person.clone()).or_default().push(id);
                    }
                }
                None if path.is_file() => left.push(line),
                None => {}
            }
        }
        if tx.commit().is_err() {
            return;
        }
        for (person, photos) in people_of {
            let _ = self.tag_photos(&person, &photos);
        }
        self.set_setting(WAITING, &left.join("\n"));
    }
}

/// Caption and people by relative path, from the index an import wrote.
type Index = HashMap<String, (String, Vec<String>)>;

fn read_index(dest: &Path) -> Option<Index> {
    let text = fs::read_to_string(dest.join(INDEX)).ok()?;
    let json = Json::parse(&text)?;
    let Some(Json::Object(photos)) = json.get("photos") else { return None };
    let entries = photos.iter().map(|(rel, v)| {
        let caption = v.get("description").and_then(Json::text).unwrap_or_default().trim().to_string();
        let people = match v.get("people") {
            Some(Json::List(l)) => l.iter().filter_map(Json::text).map(str::to_string).collect(),
            _ => Vec::new(),
        };
        (rel.clone(), (caption, people))
    });
    Some(entries.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-tags-{name}-{}", std::process::id()));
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
        lib.tags().into_iter().map(|t| (t.name, t.count)).collect()
    }

    fn id_of(lib: &Library, name: &str) -> i64 {
        lib.tag_named(name).unwrap().0
    }

    #[test]
    fn add_remove_rename_merge_delete() {
        let dir = temp("basic");
        let lib = Library::open(&dir.join("lib.sqlite3")).unwrap();
        let (a, b) = (add_photo(&lib, Path::new("/p/a.jpg")), add_photo(&lib, Path::new("/p/b.jpg")));
        assert_eq!(lib.tag_photos("  Beach ", &[a, b, a, 999]).unwrap(), ("Beach".into(), 2));
        assert_eq!(lib.tag_photos("BEACH", &[a]).unwrap(), ("Beach".into(), 0), "one tag, whatever the case");
        assert_eq!(lib.tag_photos(" Places / Dhaka /", &[a]).unwrap().0, "Places/Dhaka");
        assert_eq!(lib.tag_photos("Été", &[a]).unwrap().1, 1);
        assert_eq!(lib.tag_photos("ÉTÉ", &[b]).unwrap(), ("Été".into(), 1), "beyond ASCII too");
        assert!(lib.tag_photos(" / ", &[a]).is_err());
        assert_eq!(counts(&lib), [("Beach".into(), 2), ("Places/Dhaka".into(), 1), ("Été".into(), 2)]);
        assert_eq!(lib.untag_photos(id_of(&lib, "beach"), &[b]).unwrap(), 1);
        lib.rename_tag(id_of(&lib, "beach"), "beach").unwrap(); // only the letter case changes
        assert_eq!(lib.rename_tag(id_of(&lib, "Été"), "Beach").unwrap(), "beach", "merged into the other");
        assert_eq!(counts(&lib), [("beach".into(), 2), ("Places/Dhaka".into(), 1)]);
        lib.delete_tag(id_of(&lib, "beach")).unwrap();
        assert_eq!(counts(&lib), [("Places/Dhaka".into(), 1)]);
        assert_eq!(lib.photos().len(), 2, "deleting a tag never touches photos");
        assert_eq!(lib.photo_tags().get(&a).map(Vec::len), Some(1));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_rows_and_suggestions() {
        let dir = temp("nest");
        let lib = Library::open(&dir.join("lib.sqlite3")).unwrap();
        let (a, b) = (add_photo(&lib, Path::new("/p/a.jpg")), add_photo(&lib, Path::new("/p/b.jpg")));
        lib.tag_photos("Places/Dhaka", &[a, b]).unwrap();
        lib.tag_photos("Places/Sylhet", &[a]).unwrap();
        lib.tag_photos("Pets", &[a]).unwrap();
        let rows = rows(&lib.tags(), &lib.photo_tags());
        let seen: Vec<(&str, bool, usize, bool)> = rows.iter().map(|r| (r.label.as_str(), r.nested, r.count, r.tag.is_some())).collect();
        assert_eq!(
            seen,
            [("Pets", false, 1, true), ("Places", false, 2, false), ("Dhaka", true, 2, true), ("Sylhet", true, 1, true)]
        );
        assert!(within("places/dhaka", "places") && !within("places2", "places"));
        let tags = lib.tags();
        let names = |typed: &str| suggest(&tags, typed, &HashSet::new()).iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("p"), ["Places/Dhaka", "Pets", "Places/Sylhet"]);
        assert_eq!(names("syl"), ["Places/Sylhet"]);
        assert!(names("  ").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_and_trash_undo_keep_everything() {
        let dir = temp("undo");
        let db = dir.join("lib.sqlite3");
        let lib = Library::open(&db).unwrap();
        let a = add_photo(&lib, Path::new("/p/a.jpg"));
        lib.set_rating(&[a], 9).unwrap();
        lib.set_label(&[a], 3).unwrap();
        lib.set_caption(a, "Sea\nand \"sky\"").unwrap();
        lib.tag_photos("Beach", &[a]).unwrap();
        drop(lib);
        let lib = Library::open(&db).unwrap();
        let photo = lib.photos().remove(0);
        assert_eq!((photo.rating, photo.label, photo.caption.as_str()), (5, 3, "Sea\nand \"sky\""));
        let was = lib.memberships(a);
        lib.forget(a).unwrap();
        assert!(lib.photo_tags().is_empty());
        let other = add_photo(&lib, Path::new("/p/other.jpg"));
        assert_eq!(other, a);
        assert!(lib.memberships(other).is_empty(), "a reused id inherits nothing");
        let back = lib.put_back(&photo).unwrap();
        lib.rejoin(back, &was).unwrap();
        let p = lib.photos().into_iter().find(|p| p.id == back).unwrap();
        assert_eq!((p.rating, p.label, p.caption), (5, 3, photo.caption));
        assert_eq!(lib.photo_tags()[&back], [id_of(&lib, "Beach")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_older_library_upgrades() {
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
        let p = lib.photos().remove(0);
        assert!(p.star);
        assert_eq!((p.rating, p.label, p.caption.as_str()), (0, 0, ""));
        lib.tag_photos("Old", &[p.id]).unwrap();
        lib.set_rating(&[p.id], 4).unwrap();
        drop(lib);
        let lib = Library::open(&db).unwrap();
        assert_eq!(counts(&lib), [("Old".into(), 1)]);
        assert_eq!(lib.photos()[0].rating, 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn takeout_captions_and_people_fill_once() {
        let dest = temp("takeout");
        fs::create_dir_all(dest.join("2019")).unwrap();
        fs::write(dest.join("2019/a.jpg"), "a").unwrap();
        fs::write(dest.join("2019/late.jpg"), "l").unwrap();
        fs::write(
            dest.join(INDEX),
            r#"{"version":1,"photos":{
            "2019/a.jpg":{"favorite":false,"description":"Sea","people":["Ana","Bo"]},
            "2019/late.jpg":{"favorite":false,"description":"Late","people":["ana"]},
            "2019/missing.jpg":{"favorite":false,"description":"x","people":[]}}}"#,
        )
        .unwrap();
        let lib = Library::open(&dest.join("lib.sqlite3")).unwrap();
        let a = add_photo(&lib, &dest.join("2019").join("a.jpg"));
        lib.queue_takeout_meta(&dest);
        lib.apply_takeout_meta();
        assert_eq!(counts(&lib), [("Ana".into(), 1), ("Bo".into(), 1)]);
        lib.set_caption(a, "Mine now").unwrap();
        let late = add_photo(&lib, &dest.join("2019").join("late.jpg"));
        lib.apply_takeout_meta();
        assert_eq!(lib.setting(WAITING).as_deref(), Some(""));
        lib.queue_takeout_meta(&dest); // imported again
        lib.apply_takeout_meta();
        assert_eq!(counts(&lib), [("Ana".into(), 2), ("Bo".into(), 1)]);
        let caption = |id| lib.photos().into_iter().find(|p| p.id == id).unwrap().caption;
        assert_eq!((caption(a), caption(late)), ("Mine now".into(), "Late".into()));
        let _ = fs::remove_dir_all(&dest);
    }
}
