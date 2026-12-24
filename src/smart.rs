//! Smart albums: saved searches. Only the query is stored, never photos, so deleting one touches
//! nothing else.
use crate::library::Library;
use rusqlite::params;

/// Run on every open, like the album tables.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS smart_albums(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        query TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0);";

#[derive(Clone, Debug, PartialEq)]
pub struct Smart {
    pub id: i64,
    pub name: String,
    pub query: String,
}

/// Name and query, trimmed; neither may be empty.
fn checked<'a>(name: &'a str, query: &'a str) -> Result<(&'a str, &'a str), String> {
    let (name, query) = (name.trim(), query.trim());
    match (name.is_empty(), query.is_empty()) {
        (true, _) => Err("A smart album needs a name.".into()),
        (_, true) => Err("A smart album needs something to search for.".into()),
        _ => Ok((name, query)),
    }
}

impl Library {
    pub fn smart_albums(&self) -> Vec<Smart> {
        let Ok(mut st) = self.conn.prepare("SELECT id, name, query FROM smart_albums ORDER BY position, id") else {
            return Vec::new();
        };
        let rows = st.query_map([], |r| Ok(Smart { id: r.get(0)?, name: r.get(1)?, query: r.get(2)? }));
        rows.map(|it| it.flatten().collect()).unwrap_or_default()
    }

    pub fn create_smart(&self, name: &str, query: &str) -> Result<i64, String> {
        let (name, query) = checked(name, query)?;
        self.conn
            .execute(
                "INSERT INTO smart_albums(name, query, position)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM smart_albums))",
                params![name, query],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    /// A new name and search for one.
    pub fn update_smart(&self, id: i64, name: &str, query: &str) -> Result<(), String> {
        let (name, query) = checked(name, query)?;
        self.conn
            .execute("UPDATE smart_albums SET name = ?1, query = ?2 WHERE id = ?3", params![name, query, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_smart(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM smart_albums WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Filter;
    use std::path::Path;

    #[test]
    fn create_change_delete_and_match() {
        let lib = Library::open(Path::new(":memory:")).unwrap();
        lib.conn
            .execute("INSERT INTO photos(path, folder, name, mtime, size, taken) VALUES ('/p/sea.jpg', '/p', 'sea.jpg', 0, 0, '2021:01:01 00:00:00')", [])
            .unwrap();
        assert!(lib.create_smart(" ", "sea").is_err());
        assert!(lib.create_smart("x", "  ").is_err());
        let a = lib.create_smart(" Sea ", "sea year:2021").unwrap();
        let b = lib.create_smart("Best", "rating:>=4").unwrap();
        let count = |id| {
            let smart = lib.smart_albums().into_iter().find(|s| s.id == id).unwrap();
            let f = Filter::new(&smart.query, &[], |_| Default::default());
            lib.photos().iter().filter(|p| f.matches(p, &[])).count()
        };
        assert_eq!((count(a), count(b)), (1, 0));
        lib.update_smart(a, "Old", "year:1999").unwrap();
        assert_eq!(lib.smart_albums()[0], Smart { id: a, name: "Old".into(), query: "year:1999".into() });
        assert_eq!(count(a), 0);
        lib.delete_smart(a).unwrap();
        assert_eq!(lib.smart_albums().len(), 1);
        assert_eq!(lib.photos().len(), 1);
    }
}
