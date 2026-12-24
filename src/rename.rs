//! Batch rename: the pattern, the checks and the moving itself. A file is never overwritten, and a
//! renamed photo keeps its row in the library (so stars, ratings, tags, albums and edits stay).
use crate::library::Library;
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SIDECARS: [&str; 2] = ["xmp", "aae"];

/// A photo to be renamed.
#[derive(Clone)]
pub struct Item {
    pub id: i64,
    pub path: PathBuf,
    /// `YYYY:MM:DD HH:MM:SS`.
    pub taken: String,
    pub mtime: i64,
}

#[derive(Clone, PartialEq)]
pub struct Rule {
    pub pattern: String,
    /// The first `{n}`.
    pub start: u32,
    pub lower_ext: bool,
    /// The pattern is simply the new name (renaming one photo): braces mean nothing.
    pub literal: bool,
}

/// What happens to one photo.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: i64,
    pub from: PathBuf,
    /// The new file name, extension included.
    pub to: String,
    /// Sidecar files going with it, and their new names.
    pub sidecars: Vec<(PathBuf, String)>,
    pub problem: Option<String>,
}

impl Row {
    pub fn old_name(&self) -> String {
        file_name(&self.from)
    }
    pub fn changes(&self) -> bool {
        self.old_name() != self.to
    }
}

/// A photo that was renamed: the files moved (from, to), the photo first.
pub struct Done {
    pub id: i64,
    pub moves: Vec<(PathBuf, PathBuf)>,
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or(name, |(s, _)| s)
}

/// The new stem: `{name}`, `{date}`, `{time}`, `{n}`, `{n:3}` and `{folder}` filled in.
pub fn expand(pattern: &str, name: &str, taken: &str, folder: &str, n: u64) -> Result<String, String> {
    let (mut out, mut rest) = (String::new(), pattern);
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(len) = rest[open..].find('}') else { return Err("A “{” is not closed".into()) };
        let token = &rest[open + 1..open + len];
        let digits = |r: std::ops::Range<usize>| taken.get(r).filter(|s| s.bytes().all(|b| b.is_ascii_digit())).unwrap_or("");
        match token {
            "name" => out.push_str(name),
            "folder" => out.push_str(folder),
            "date" => out.push_str(&[digits(0..4), digits(5..7), digits(8..10)].join("-")),
            "time" => out.push_str(&[digits(11..13), digits(14..16), digits(17..19)].concat()),
            "n" => out.push_str(&n.to_string()),
            _ => match token.strip_prefix("n:").and_then(|w| w.parse::<usize>().ok()).filter(|w| *w <= 12) {
                Some(width) => out.push_str(&format!("{n:0width$}")),
                None => return Err(format!("{{{token}}} is not a token")),
            },
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A device name on Windows, whatever its extension.
fn is_reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || base.strip_prefix("COM").or_else(|| base.strip_prefix("LPT")).is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

/// Why this new name will not do, if it will not.
fn check_name(stem: &str, full: &str) -> Option<String> {
    if stem.trim().is_empty() {
        Some("The name is empty".into())
    } else if let Some(c) = stem.chars().find(|c| r#"/\:*?"<>|"#.contains(*c) || c.is_control()) {
        Some(if c.is_control() { "Contains a control character".into() } else { format!("“{c}” is not allowed") })
    } else if stem.starts_with('.') {
        Some("A name starting with “.” would be hidden".into())
    } else if is_reserved(full) {
        Some("Windows keeps that name for itself".into())
    } else if full.ends_with(['.', ' ']) {
        Some("A name cannot end with a dot or a space".into())
    } else if full.len() > 250 {
        Some("The name is too long".into())
    } else {
        None
    }
}

/// Lower-case name → the names in the folder that read like it.
type Listing = HashMap<String, Vec<String>>;

fn listing(dir: &Path) -> Listing {
    let mut out = Listing::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        out.entry(name.to_lowercase()).or_default().push(name);
    }
    out
}

/// Works out every new name and what is wrong with it. Reads the folders, changes nothing.
pub fn plan(items: &[Item], rule: &Rule) -> Vec<Row> {
    let mut dirs: HashMap<PathBuf, Listing> = HashMap::new();
    let mut rows: Vec<Row> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let dir = item.path.parent().unwrap_or(Path::new("")).to_path_buf();
            let folder = file_name(&dir);
            let listed = dirs.entry(dir.clone()).or_insert_with(|| listing(&dir));
            let old = file_name(&item.path);
            let old_stem = stem(&old);
            let ext = &old[old_stem.len()..];
            let ext = if rule.lower_ext { ext.to_lowercase() } else { ext.to_string() };
            let taken = if item.taken.len() >= 19 { item.taken.clone() } else { crate::library::format_unix(item.mtime) };
            let new_stem = if rule.literal {
                Ok(rule.pattern.clone())
            } else {
                expand(&rule.pattern, old_stem, &taken, &folder, u64::from(rule.start) + i as u64)
            };
            let (to, mut problem) = match new_stem {
                Ok(s) => {
                    let to = format!("{s}{ext}");
                    let why = if to == old { None } else { check_name(&s, &to) };
                    (to, why)
                }
                Err(why) => (old.clone(), Some(why)),
            };
            if !listed.get(&old.to_lowercase()).is_some_and(|names| names.contains(&old)) {
                problem = Some("The file is gone".into());
            }
            Row { id: item.id, from: item.path.clone(), to, sidecars: Vec::new(), problem }
        })
        .collect();

    add_sidecars(&mut rows, &dirs);

    // The same new name twice (whatever the letter case), or a name a file already has.
    let dir_of = |p: &Path| p.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut wanted: HashMap<(PathBuf, String), usize> = HashMap::new();
    for r in &rows {
        let dir = dir_of(&r.from);
        for to in std::iter::once(&r.to).chain(r.sidecars.iter().map(|s| &s.1)) {
            *wanted.entry((dir.clone(), to.to_lowercase())).or_default() += 1;
        }
    }
    for r in &mut rows {
        if r.problem.is_some() || !r.changes() {
            continue;
        }
        let dir = dir_of(&r.from);
        let moves = std::iter::once((r.old_name(), r.to.clone()))
            .chain(r.sidecars.iter().map(|(from, to)| (file_name(from), to.clone())));
        for (old, new) in moves {
            let low = new.to_lowercase();
            if wanted[&(dir.clone(), low.clone())] > 1 {
                r.problem = Some("Another photo gets the same name".into());
            } else if dirs[&dir].get(&low).is_some_and(|names| names.iter().any(|n| *n != old)) {
                r.problem = Some(format!("A file called “{new}” already exists"));
            }
            if r.problem.is_some() {
                break;
            }
        }
    }
    rows
}

/// `IMG.jpg.xmp` goes with its photo. `IMG.xmp` / `IMG.aae` may serve several photos (RAW + JPEG),
/// so it moves only when all of them get the same new name.
fn add_sidecars(rows: &mut [Row], dirs: &HashMap<PathBuf, Listing>) {
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let by_path: HashMap<PathBuf, String> =
        rows.iter().filter(|r| r.problem.is_none()).map(|r| (r.from.clone(), r.to.clone())).collect();
    for r in rows.iter_mut().filter(|r| r.problem.is_none() && r.changes()) {
        let Some(dir) = r.from.parent().map(Path::to_path_buf) else { continue };
        let listed = &dirs[&dir];
        let old = r.old_name();
        let (old_stem, new_stem) = (stem(&old).to_string(), stem(&r.to).to_string());
        // Every file of that name may own the sidecar: a video or a raw format we do not show, too.
        let is_sidecar = |n: &str| n.rsplit_once('.').is_some_and(|(_, e)| SIDECARS.iter().any(|s| e.eq_ignore_ascii_case(s)));
        let shared_move = listed
            .values()
            .flatten()
            .filter(|n| !is_sidecar(n) && stem(n).to_lowercase() == old_stem.to_lowercase() && !dir.join(n).is_dir())
            .all(|n| by_path.get(&dir.join(n)).is_some_and(|to| stem(to) == new_stem));
        for ext in SIDECARS {
            let full = format!("{old}.{ext}").to_lowercase();
            let short = format!("{old_stem}.{ext}").to_lowercase();
            for (key, whole) in [(full, true), (short, false)] {
                for name in listed.get(&key).into_iter().flatten() {
                    let from = dir.join(name);
                    let new = if whole {
                        format!("{}{}", r.to, &name[name.len() - ext.len() - 1..])
                    } else {
                        format!("{new_stem}{}", &name[name.len() - ext.len() - 1..])
                    };
                    if (whole || shared_move) && new != *name && taken.insert(from.clone()) {
                        r.sidecars.push((from, new));
                    }
                }
            }
        }
    }
}

/// Renames one file, refusing to replace anything.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    from.symlink_metadata().map_err(|_| "the file is gone".to_string())?;
    let case_only = from.parent() == to.parent() && file_name(from).to_lowercase() == file_name(to).to_lowercase();
    let moved = if case_only {
        // Where letter case is ignored, `to` "exists" as `from` itself: look at the real names.
        let dir = to.parent().unwrap_or(Path::new(""));
        if listing(dir).get(&file_name(to).to_lowercase()).is_some_and(|names| names.contains(&file_name(to))) {
            Err(io::ErrorKind::AlreadyExists.into())
        } else {
            fs::rename(from, to)
        }
    } else {
        rename_new(from, to)
    };
    moved.map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { exists_message(to) } else { e.to_string() })
}

fn exists_message(to: &Path) -> String {
    let name = file_name(to);
    let dir = to.parent().unwrap_or(Path::new(""));
    // macOS treats the two Unicode spellings of an accent as one name, which the preview cannot see.
    if !name.is_ascii() && !listing(dir).contains_key(&name.to_lowercase()) {
        format!("“{name}” already exists (the same name, with its accents encoded differently)")
    } else {
        format!("“{name}” already exists")
    }
}

/// For where the system has no rename that refuses to replace.
#[cfg(not(windows))]
fn rename_checked(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// A hard link never replaces; where there are none (FAT, some shares), check and rename.
#[cfg(not(windows))]
fn link_then_remove(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from).inspect_err(|_| {
            let _ = fs::remove_file(to);
        }),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => rename_checked(from, to),
    }
}

/// Renames in one step that fails with `AlreadyExists` rather than replace `to`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::{c_char, c_int, c_uint, CString};
    use std::os::unix::ffi::OsStrExt;
    let old = CString::new(from.as_os_str().as_bytes())?;
    let new = CString::new(to.as_os_str().as_bytes())?;

    #[cfg(target_os = "linux")]
    let (status, unsupported) = {
        extern "C" {
            fn renameat2(olddirfd: c_int, oldpath: *const c_char, newdirfd: c_int, newpath: *const c_char, flags: c_uint) -> c_int;
        }
        const AT_FDCWD: c_int = -100;
        const RENAME_NOREPLACE: c_uint = 1;
        // SAFETY: both are NUL-terminated strings that live through the call.
        let status = unsafe { renameat2(AT_FDCWD, old.as_ptr(), AT_FDCWD, new.as_ptr(), RENAME_NOREPLACE) };
        (status, [22, 38]) // EINVAL, ENOSYS
    };
    #[cfg(target_os = "macos")]
    let (status, unsupported) = {
        extern "C" {
            fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
        }
        const RENAME_EXCL: c_uint = 0x4;
        // SAFETY: both are NUL-terminated strings that live through the call.
        let status = unsafe { renamex_np(old.as_ptr(), new.as_ptr(), RENAME_EXCL) };
        (status, [22, 45]) // EINVAL, ENOTSUP
    };

    if status == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error().is_some_and(|n| unsupported.contains(&n)) {
        link_then_remove(from, to)
    } else {
        Err(e)
    }
}

#[cfg(all(not(windows), not(any(target_os = "linux", target_os = "macos"))))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    link_then_remove(from, to)
}

/// Renames in one step that fails with `AlreadyExists` rather than replace `to`.
#[cfg(windows)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    /// NUL-terminated, and in the `\\?\` form when too long for the old 260 limit.
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
        if w.len() >= 248 {
            let full = std::path::absolute(path)?;
            w = full.as_os_str().encode_wide().collect();
            let text = full.to_string_lossy();
            if !text.starts_with(r"\\?\") {
                let (skip, prefix) = if text.starts_with(r"\\") { (2, r"\\?\UNC\") } else { (0, r"\\?\") };
                w = prefix.encode_utf16().chain(w.into_iter().skip(skip)).collect();
            }
        }
        if w.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        w.push(0);
        Ok(w)
    }
    let (old, new) = (wide(from)?, wide(to)?);
    // SAFETY: both are NUL-terminated strings that live through the call. No flags: never replaces.
    if unsafe { MoveFileExW(old.as_ptr(), new.as_ptr(), 0) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

impl Library {
    /// Points a photo's row at its new path, leaving everything else on it alone.
    fn set_path(&self, id: i64, from: &Path, to: &Path) -> Result<(), String> {
        let n = self
            .conn
            .execute(
                "UPDATE photos SET path = ?1, name = ?2 WHERE id = ?3 AND path = ?4",
                params![to.to_string_lossy(), file_name(to), id, from.to_string_lossy()],
            )
            .map_err(|e| e.to_string())?;
        if n == 1 { Ok(()) } else { Err("the library no longer lists it there".into()) }
    }

    /// The photo and then its row; if the library will not take it, the file goes back.
    fn move_photo(&self, id: i64, from: &Path, to: &Path) -> Result<(), String> {
        move_file(from, to)?;
        self.set_path(id, from, to).map_err(|why| match move_file(to, from) {
            Ok(()) => why,
            Err(e) => format!("{why}; the file is now {} ({e})", to.display()),
        })
    }

    /// Carries out a plan. Returns what was renamed and what went wrong.
    pub fn apply_rename(&self, rows: &[Row]) -> (Vec<Done>, Vec<String>) {
        let (mut done, mut errors) = (Vec::new(), Vec::new());
        // One commit for the batch, not one for each photo.
        let tx = match self.conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(e) => return (done, vec![e.to_string()]),
        };
        for r in rows.iter().filter(|r| r.changes() && r.problem.is_none()) {
            let to = r.from.with_file_name(&r.to);
            if let Err(e) = self.move_photo(r.id, &r.from, &to) {
                errors.push(format!("{}: {e}", r.old_name()));
                continue;
            }
            let mut moves = vec![(r.from.clone(), to)];
            for (from, name) in &r.sidecars {
                let to = from.with_file_name(name);
                match move_file(from, &to) {
                    Ok(()) => moves.push((from.clone(), to)),
                    Err(e) => errors.push(format!("{} (sidecar): {e}", file_name(from))),
                }
            }
            done.push(Done { id: r.id, moves });
        }
        if let Err(e) = tx.commit() {
            // The library kept the old paths: so must the files.
            errors.push(format!("the library could not be saved ({e})"));
            for (from, to) in done.drain(..).rev().flat_map(|d| d.moves) {
                if let Err(e) = move_file(&to, &from) {
                    errors.push(format!("{}: {e}", file_name(&to)));
                }
            }
        }
        (done, errors)
    }

    /// Gives the old names back. Returns how many photos, what is still renamed, and why.
    pub fn undo_rename(&self, done: Vec<Done>) -> (usize, Vec<Done>, Vec<String>) {
        let (mut back, mut stuck, mut errors) = (0, Vec::new(), Vec::new());
        let tx = match self.conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(e) => return (0, done, vec![e.to_string()]),
        };
        let mut undone = Vec::new();
        for d in done.into_iter().rev() {
            let Some((from, to)) = d.moves.first() else { continue };
            if let Err(e) = self.move_photo(d.id, to, from) {
                errors.push(format!("{}: {e}", file_name(to)));
                stuck.push(d);
                continue;
            }
            back += 1;
            for (from, to) in d.moves.iter().skip(1) {
                if let Err(e) = move_file(to, from) {
                    errors.push(format!("{} (sidecar): {e}", file_name(to)));
                }
            }
            undone.push(d);
        }
        if let Err(e) = tx.commit() {
            errors.push(format!("the library could not be saved ({e})"));
            for (from, to) in undone.iter().flat_map(|d| &d.moves) {
                // A sidecar that never went back has nothing to move here.
                if from.symlink_metadata().is_ok() {
                    if let Err(e) = move_file(from, to) {
                        errors.push(format!("{}: {e}", file_name(from)));
                    }
                }
            }
            back = 0;
            stuck.append(&mut undone);
        }
        stuck.reverse();
        (back, stuck, errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of small files, removed when dropped.
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str, files: &[&str]) -> Self {
            let dir = std::env::temp_dir().join(format!("photoloft-rename-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            for f in files {
                fs::write(dir.join(f), f).unwrap();
            }
            Temp(dir)
        }
        fn items(&self, names: &[&str]) -> Vec<Item> {
            let item = |(i, n): (usize, &&str)| Item { id: i as i64 + 1, path: self.0.join(n), taken: "2024:05:01 10:20:30".into(), mtime: 0 };
            names.iter().enumerate().map(item).collect()
        }
        fn names(&self) -> Vec<String> {
            let mut all: Vec<String> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            all.sort();
            all
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rule(pattern: &str) -> Rule {
        Rule { pattern: pattern.into(), start: 1, lower_ext: false, literal: false }
    }

    #[test]
    fn expands_tokens_and_pads_the_counter() {
        let e = |p| expand(p, "IMG_{n}", "2024:05:01 10:20:30", "Trip", 7);
        assert_eq!(e("{date}_{time} {folder} {name}").unwrap(), "2024-05-01_102030 Trip IMG_{n}");
        assert_eq!(e("{n}-{n:3}-{n:1}").unwrap(), "7-007-7");
        assert!(e("{nope}").is_err() && e("{n:x}").is_err() && e("{n:99}").is_err() && e("a{n").is_err());

        let t = Temp::new("start", &["a.JPG", "b.jpg"]);
        let rows = plan(&t.items(&["a.JPG", "b.jpg"]), &Rule { start: 9, lower_ext: true, ..rule("p{n:2}") });
        assert_eq!(rows.iter().map(|r| r.to.as_str()).collect::<Vec<_>>(), ["p09.jpg", "p10.jpg"]);
        // One photo: the name is taken as typed, and the extension stays.
        let rows = plan(&t.items(&["a.JPG"]), &Rule { literal: true, ..rule("{n}") });
        assert_eq!((rows[0].to.as_str(), rows[0].problem.as_ref()), ("{n}.JPG", None));
    }

    #[test]
    fn refuses_bad_names_and_collisions() {
        let t = Temp::new("bad", &["a.jpg", "b.jpg", "Taken.jpg"]);
        let problem = |names: &[&str], pattern: &str| plan(&t.items(names), &rule(pattern))[0].problem.is_some();
        for bad in ["", "  ", "a/b", r"a\b", "a:b", "a*", "a?", "a\"", "a<", "a>", "a|", ".hidden"] {
            assert!(problem(&["a.jpg"], bad), "{bad:?}");
        }
        assert!(problem(&["a.jpg"], "taken")); // another file, different case
        assert!(problem(&["a.jpg"], "B"));
        assert!(problem(&["a.jpg", "b.jpg"], "same"));
        assert!(!problem(&["a.jpg"], "A")); // only its own letter case
        assert!(!problem(&["a.jpg"], "a")); // unchanged
        // Swaps (a→b, b→a) and chains are refused, so nothing can be lost half way.
        let mut rows = plan(&t.items(&["a.jpg"]), &rule("b"));
        rows.extend(plan(&t.items(&["b.jpg"]), &rule("a")));
        assert!(rows.iter().all(|r| r.problem.is_some()));
        assert!(!problem(&["a.jpg", "b.jpg"], "{n}{name}"));
        assert!(plan(&t.items(&["gone.jpg"]), &rule("x"))[0].problem.is_some());
    }

    #[test]
    fn never_overwrites_even_if_a_file_appears_after_the_check() {
        let t = Temp::new("late", &["a.jpg", "b.jpg"]);
        let lib = Library::open(Path::new(":memory:")).unwrap();
        let rows = plan(&t.items(&["a.jpg"]), &rule("new"));
        fs::write(t.0.join("new.jpg"), "someone else's").unwrap();
        let (done, errors) = lib.apply_rename(&rows);
        assert!(done.is_empty() && errors.len() == 1);
        assert_eq!(fs::read_to_string(t.0.join("new.jpg")).unwrap(), "someone else's");
        // A file the library does not know goes back to its name.
        let (done, errors) = lib.apply_rename(&plan(&t.items(&["b.jpg"]), &rule("c")));
        assert!(done.is_empty() && errors.len() == 1);
        assert_eq!(t.names(), ["a.jpg", "b.jpg", "new.jpg"]);
    }

    #[test]
    fn renaming_onto_a_file_leaves_both() {
        let t = Temp::new("onto", &["a.jpg", "b.jpg"]);
        let (a, b) = (t.0.join("a.jpg"), t.0.join("b.jpg"));
        assert_eq!(rename_new(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        #[cfg(not(windows))]
        assert_eq!(link_then_remove(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(move_file(&a, &b).unwrap_err().contains("already exists"));
        assert_eq!((fs::read_to_string(&a).unwrap(), fs::read_to_string(&b).unwrap()), ("a.jpg".into(), "b.jpg".into()));
        #[cfg(not(windows))]
        link_then_remove(&a, &t.0.join("c.jpg")).unwrap();
        #[cfg(not(windows))]
        assert_eq!(t.names(), ["b.jpg", "c.jpg"]);
    }

    #[test]
    fn refuses_names_windows_cannot_hold() {
        let t = Temp::new("reserved", &["a.jpg", "noext"]);
        let problem = |file: &str, pattern: &str| plan(&t.items(&[file]), &rule(pattern))[0].problem.is_some();
        for bad in ["CON", "prn", "Aux", "nul", "com1", "LPT9", "con.old", "nul "] {
            assert!(problem("a.jpg", bad), "{bad:?}");
        }
        assert!(problem("noext", "x.") && problem("noext", "x "));
        for fine in ["console", "com0", "com10", "lpt"] {
            assert!(!problem("a.jpg", fine), "{fine:?}");
        }
    }

    #[test]
    fn a_shared_sidecar_stays_while_any_companion_does() {
        let t = Temp::new("companion", &["a.jpg", "a.mov", "a.xmp"]);
        assert!(plan(&t.items(&["a.jpg"]), &rule("new"))[0].sidecars.is_empty());
    }

    #[test]
    fn keeps_the_row_moves_sidecars_and_undoes() {
        let files = ["a.jpg", "a.XMP", "a.aae", "a.jpg.xmp", "pair.jpg", "pair.png", "pair.xmp"];
        let t = Temp::new("apply", &files);
        let lib = Library::open(Path::new(":memory:")).unwrap();
        for (i, name) in ["a.jpg", "pair.jpg"].iter().enumerate() {
            lib.conn
                .execute(
                    "INSERT INTO photos(id, path, folder, name, mtime, size, taken) VALUES (?1, ?2, ?3, ?4, 0, 0, '')",
                    params![i as i64 + 1, t.0.join(name).to_string_lossy(), t.0.to_string_lossy(), name],
                )
                .unwrap();
        }
        lib.set_star(1, true).unwrap();
        lib.set_rating(&[1], 4).unwrap();
        lib.tag_photos("Beach", &[1]).unwrap();
        let album = lib.create_album("Trip").unwrap();
        lib.add_to_album(album, &[1]).unwrap();

        let rows = plan(&t.items(&["a.jpg", "pair.jpg"]), &rule("new {n}"));
        assert!(rows.iter().all(|r| r.problem.is_none()));
        let (done, errors) = lib.apply_rename(&rows);
        assert_eq!((done.len(), errors.len()), (2, 0));
        // `pair.xmp` stays: `pair.png`, which was not renamed, shares it.
        assert_eq!(t.names(), ["new 1.XMP", "new 1.aae", "new 1.jpg", "new 1.jpg.xmp", "new 2.jpg", "pair.png", "pair.xmp"]);
        let p = lib.photos().into_iter().find(|p| p.id == 1).unwrap();
        assert_eq!((p.name.as_str(), &p.path, p.star, p.rating), ("new 1.jpg", &t.0.join("new 1.jpg"), true, 4));
        assert!(lib.album_members(album).contains(&1));
        assert_eq!(lib.photo_tags()[&1].len(), 1);

        let (back, stuck, errors) = lib.undo_rename(done);
        assert_eq!((back, stuck.len(), errors.len()), (2, 0, 0));
        let mut all = files.to_vec();
        all.sort();
        assert_eq!(t.names(), all);
    }
}
