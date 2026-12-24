//! Importing a Google Takeout export of Google Photos, from the downloaded .zip files or the
//! unzipped folder. Sources are only read; photos and videos are copied (once each) into
//! `<dest>/<year>/`, album membership is written to `<dest>/Albums/<album>.txt`, and favourites are
//! handed back to be starred.
//!
//! Descriptions, people and favourites are also kept in `<dest>/.photoloft-takeout.json` for
//! caption and people features to read later:
//! `{"version":1,"photos":{"2019/a.jpg":{"favorite":true,"description":"…","people":["…"]}}}`
use crate::library::{self, format_unix};
use crate::zip;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const INDEX: &str = ".photoloft-takeout.json";

/// Videos and the photo formats Photoloft doesn't show yet: copied all the same.
const OTHER_MEDIA: &[&str] = &[
    "avif", "raw", "jfif", "mp4", "mov", "m4v",
    "avi", "mkv", "webm", "3gp", "3g2", "mpg", "mpeg", "mts", "m2ts", "wmv", "mp", "mv",
];
const VIDEOS: &[&str] = &["mp4", "mov", "m4v", "mp", "mv"];

// ---------------------------------------------------------------- JSON (only what Takeout needs)

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        let mut p = Parser { s: text.trim_start_matches('\u{feff}'), depth: 0 };
        let v = p.value()?;
        p.space();
        p.s.is_empty().then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(t) => Some(t),
            _ => None,
        }
    }
}

struct Parser<'a> {
    s: &'a str,
    depth: u32,
}

impl Parser<'_> {
    fn space(&mut self) {
        self.s = self.s.trim_start_matches([' ', '\t', '\r', '\n']);
    }
    fn eat(&mut self, word: &str) -> bool {
        self.space();
        let rest = self.s.strip_prefix(word);
        self.s = rest.unwrap_or(self.s);
        rest.is_some()
    }
    fn value(&mut self) -> Option<Json> {
        if self.depth > 32 {
            return None;
        }
        if self.eat("\"") {
            return self.string().map(Json::Text);
        }
        for (word, value) in [("true", Json::Bool(true)), ("false", Json::Bool(false)), ("null", Json::Null)] {
            if self.eat(word) {
                return Some(value);
            }
        }
        let object = self.eat("{");
        if object || self.eat("[") {
            let close = if object { "}" } else { "]" };
            let (mut pairs, mut list) = (Vec::new(), Vec::new());
            self.depth += 1;
            while !self.eat(close) {
                if !(pairs.is_empty() && list.is_empty()) && !self.eat(",") {
                    return None;
                }
                if object {
                    if !self.eat("\"") {
                        return None;
                    }
                    let key = self.string()?;
                    if !self.eat(":") {
                        return None;
                    }
                    pairs.push((key, self.value()?));
                } else {
                    list.push(self.value()?);
                }
            }
            self.depth -= 1;
            return Some(if object { Json::Object(pairs) } else { Json::List(list) });
        }
        let end = self.s.find(|c: char| !matches!(c, '0'..='9' | '-' | '+' | '.' | 'e' | 'E')).unwrap_or(self.s.len());
        let number = self.s[..end].parse().ok()?;
        self.s = &self.s[end..];
        Some(Json::Number(number))
    }
    /// The rest of a string, after its opening quote.
    fn string(&mut self) -> Option<String> {
        let mut out = String::new();
        let mut chars = self.s.chars();
        loop {
            match chars.next()? {
                '"' => break,
                '\\' => out.push(match chars.next()? {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        let hex = |c: &mut std::str::Chars| (0..4).try_fold(0, |n, _| Some(n * 16 + c.next()?.to_digit(16)?));
                        let mut code = hex(&mut chars)?;
                        // Emoji come as two halves.
                        if (0xd800..0xdc00).contains(&code) {
                            let mut ahead = chars.clone();
                            if ahead.next() == Some('\\') && ahead.next() == Some('u') {
                                if let Some(low) = hex(&mut ahead).filter(|l| (0xdc00..0xe000).contains(l)) {
                                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                                    chars = ahead;
                                }
                            }
                        }
                        char::from_u32(code).unwrap_or('\u{fffd}')
                    }
                    other => other,
                }),
                c => out.push(c),
            }
        }
        self.s = chars.as_str();
        Some(out)
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

// ---------------------------------------------------------------- pure rules

/// What a sidecar says about one photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub title: String,
    pub description: String,
    /// When it was taken (seconds since 1970).
    pub taken: Option<i64>,
    /// Latitude and longitude (`None` for Google's 0,0).
    pub place: Option<(f64, f64)>,
    pub favorite: bool,
    pub people: Vec<String>,
    pub archived: bool,
    pub trashed: bool,
}

pub fn parse_meta(text: &str) -> Option<Meta> {
    let j = Json::parse(text)?;
    let string = |k: &str| j.get(k).and_then(Json::text).unwrap_or_default().to_string();
    let flag = |k: &str| j.get(k) == Some(&Json::Bool(true));
    let time = |k: &str| match j.get(k)?.get("timestamp")? {
        Json::Text(t) => t.trim().parse::<i64>().ok(),
        Json::Number(n) => Some(*n as i64),
        _ => None,
    };
    let coordinate = |k: &str| match j.get("geoData").and_then(|g| g.get(k)) {
        Some(Json::Number(n)) => *n,
        _ => 0.0,
    };
    let place = (coordinate("latitude"), coordinate("longitude"));
    let people = match j.get("people") {
        Some(Json::List(l)) => l.iter().filter_map(|p| p.get("name")?.text()).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    Some(Meta {
        title: string("title"),
        description: string("description"),
        // `creationTime` is the upload: better than nothing when the camera time is missing.
        taken: time("photoTakenTime").or_else(|| time("creationTime")).filter(|&t| t != 0 && t.abs() < 7_000_000_000),
        place: (place != (0.0, 0.0)).then_some(place),
        favorite: flag("favorited"),
        people,
        archived: flag("archived"),
        trashed: flag("trashed"),
    })
}

/// `IMG(2)` as (`IMG`, `(2)`); no counter gives an empty second part.
fn counter(stem: &str) -> (&str, &str) {
    if let Some(open) = stem.strip_suffix(')').and_then(|s| s.rfind('(')) {
        let digits = &stem[open + 1..stem.len() - 1];
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return (&stem[..open], &stem[open..]);
        }
    }
    (stem, "")
}

/// The sidecar of `media` among the .json files of its folder, given as (file name, `title`).
///
/// Google names it `<media>.json` or `<media>.supplemental-metadata.json`, cuts long names short,
/// moves a `(1)` from the middle of the name to the end, and gives edited copies none of their own.
pub fn sidecar<'a>(media: &str, jsons: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Option<usize> {
    const SUPPLEMENT: &str = ".supplemental-metadata";
    /// Names are cut at about this many characters, so a shorter one is never a cut one.
    const CUT: usize = 45;
    let (stem, ext) = media.rsplit_once('.').map_or((media, String::new()), |(s, e)| (s, format!(".{e}")));
    let find = |name: &str, number: &str| {
        let full = format!("{name}{SUPPLEMENT}");
        let is_cut = |base: &str| base.chars().count() >= CUT && full.starts_with(base);
        // (how good, index): 0 is `name.json`, 1 the long form, 2 and 3 a name that was cut.
        jsons
            .clone()
            .enumerate()
            .filter_map(|(i, (file, title))| {
                let base = file.strip_suffix(".json")?;
                let (base, n) = if number.is_empty() && base == name { (base, "") } else { counter(base) };
                if n != number {
                    return None;
                }
                let rank = if base == name {
                    0
                } else if base.len() > name.len() && full.starts_with(base) {
                    1
                } else if is_cut(base) {
                    if title == name { 2 } else { 3 }
                } else {
                    return None;
                };
                Some((rank, i))
            })
            .min()
            .map(|(rank, i)| {
                if rank < 3 {
                    return i;
                }
                // Another photo's title: one that names this photo wins, whatever its counter.
                let named = |(file, title): (&str, &str)| {
                    title == media && file.strip_suffix(".json").is_some_and(|b| is_cut(counter(b).0))
                };
                jsons.clone().position(named).unwrap_or(i)
            })
    };
    let numbered = |stem: &str| {
        let (plain, number) = counter(stem);
        if number.is_empty() { None } else { find(&format!("{plain}{ext}"), number) }
    };
    find(media, "").or_else(|| numbered(stem)).or_else(|| {
        let (plain, number) = counter(stem);
        let original = plain.strip_suffix("-edited")?;
        find(&format!("{original}{ext}"), number)
    })
}

/// Days since 1970-01-01 of a calendar date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// `2024:05:01 10:00:00` (a camera's date) as seconds since 1970.
fn exif_seconds(date: &str) -> Option<i64> {
    let n = |a: usize, b: usize| date.get(a..b)?.parse::<i64>().ok();
    let day = days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?);
    Some(day * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

/// The folder a photo goes into.
pub fn year_folder(taken: i64) -> String {
    let date = format_unix(taken);
    match date.get(..4) {
        Some(y) if taken != 0 => y.to_string(),
        _ => "Unknown year".into(),
    }
}

/// A name safe to create on any system.
pub fn safe_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    match clean {
        "" => "_".into(),
        c if c.starts_with('.') => format!("_{c}"),
        c => c.into(),
    }
}

/// `name` cut to what a file name can surely hold, the same way every time.
fn album_file(name: &str) -> String {
    let mut end = name.len().min(150);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}.txt", safe_name(&name[..end]))
}

/// `a.jpg`, then `a (2).jpg`, `a (3).jpg` …
pub fn numbered_name(name: &str, n: usize) -> String {
    if n < 2 {
        return name.into();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem} ({n}).{ext}"),
        None => format!("{name} ({n})"),
    }
}

/// An album's list with `add` merged in: what is there stays, nothing is listed twice.
pub fn album_list(existing: &str, add: &[String]) -> String {
    let mut seen = BTreeSet::new();
    existing
        .lines()
        .chain(add.iter().map(String::as_str))
        .filter(|l| !l.trim().is_empty() && seen.insert(l.to_string()))
        .map(|l| format!("{l}\n"))
        .collect()
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

pub fn is_media(name: &str) -> bool {
    library::is_photo(Path::new(name)) || OTHER_MEDIA.contains(&extension(name).as_str())
}

/// The folder a file belongs to, the same whichever .zip or unzipped copy it came from: what
/// follows the last `Takeout` in its path, else the whole of it.
fn virtual_dir(parts: &[String]) -> String {
    let from = parts.iter().rposition(|p| p == "Takeout").map_or(0, |i| i + 1);
    parts[from..].join("/")
}

/// The album a folder stands for (`None` for the year folders and the top ones).
fn album_of(dir: &str, title: Option<&str>) -> Option<String> {
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
        return Some(safe_name(t));
    }
    let mut parts = dir.rsplit('/');
    let (name, parent) = (parts.next()?, parts.next()?);
    let year = name.strip_prefix("Photos from ").is_some_and(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()));
    (parent == "Google Photos" && !year).then(|| safe_name(name))
}

// ---------------------------------------------------------------- reading the sources

/// Where a file's bytes are.
enum Origin {
    File(PathBuf),
    Zip(usize, zip::Entry),
}

struct Found {
    dir: String,
    name: String,
    size: u64,
    /// The file's own date: the last thing to go by.
    time: i64,
    from: Origin,
}

/// Everything in all the sources together (Takeout may put a photo and its sidecar in
/// different .zip files).
#[derive(Default)]
struct Catalogue {
    zips: Vec<PathBuf>,
    media: Vec<Found>,
    /// Folder → its sidecars (file name, contents).
    sidecars: HashMap<String, Vec<(String, Meta)>>,
    /// Folder → album title.
    titles: HashMap<String, String>,
}

impl Catalogue {
    fn open(&self, from: &Origin) -> io::Result<Box<dyn Read>> {
        Ok(match from {
            Origin::File(p) => Box::new(File::open(p)?),
            Origin::Zip(i, e) => Box::new(zip::open(&self.zips[*i], e)?),
        })
    }

    fn json(&mut self, dir: String, name: String, text: &str) {
        let Some(meta) = parse_meta(text) else { return };
        // Album folders describe themselves in `metadata.json`.
        if name.starts_with("metadata") && meta.taken.is_none() {
            if !meta.title.is_empty() {
                self.titles.insert(dir, meta.title);
            }
        } else {
            self.sidecars.entry(dir).or_default().push((name, meta));
        }
    }

    fn add_zip(&mut self, path: &Path, cancel: &AtomicBool) -> io::Result<()> {
        let index = self.zips.len();
        self.zips.push(path.to_path_buf());
        for e in zip::entries(path)? {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut parts: Vec<String> = e.name.split('/').map(str::to_string).collect();
            let name = parts.pop().unwrap_or_default();
            if name.starts_with("._") || parts.iter().any(|p| p == "__MACOSX") {
                continue;
            }
            let dir = virtual_dir(&parts);
            if extension(&name) == "json" && e.size < 1 << 20 {
                let mut text = String::new();
                if zip::open(path, &e).and_then(|mut r| r.read_to_string(&mut text)).is_ok() {
                    self.json(dir, name, &text);
                }
            } else if is_media(&name) {
                self.media.push(Found { dir, name, size: e.size, time: e.time, from: Origin::Zip(index, e) });
            }
        }
        Ok(())
    }

    /// Returns how many folders could not be read.
    fn add_folder(&mut self, root: &Path, cancel: &AtomicBool) -> usize {
        let mut failed = 0;
        let mut dirs = vec![root.to_path_buf()];
        while let Some(at) = dirs.pop() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entries) = fs::read_dir(&at) else {
                failed += 1;
                continue;
            };
            let parts: Vec<String> = at
                .components()
                .filter_map(|c| match c {
                    Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect();
            let dir = virtual_dir(&parts);
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    dirs.push(entry.path());
                } else if !kind.is_file() || name.starts_with("._") {
                    continue;
                } else if extension(&name) == "json" {
                    if let Ok(text) = fs::read_to_string(entry.path()) {
                        self.json(dir.clone(), name, &text);
                    }
                } else if is_media(&name) {
                    let Ok(meta) = entry.metadata() else {
                        failed += 1;
                        continue;
                    };
                    let time = meta.modified().ok().map_or(0, unix);
                    self.media.push(Found { dir: dir.clone(), name, size: meta.len(), time, from: Origin::File(entry.path()) });
                }
            }
        }
        failed
    }

    fn meta_of(&self, f: &Found) -> Option<&Meta> {
        let list = self.sidecars.get(&f.dir)?;
        let pairs = list.iter().map(|(n, m)| (n.as_str(), m.title.as_str()));
        sidecar(&f.name, pairs).map(|i| &list[i].1)
    }

    /// Byte-for-byte the same? (Two .zip entries: their checksums say.)
    fn same(&self, a: &Origin, b: &Origin) -> io::Result<bool> {
        if let (Origin::Zip(_, a), Origin::Zip(_, b)) = (a, b) {
            return Ok(a.crc == b.crc && a.size == b.size);
        }
        same_bytes(self.open(a)?, self.open(b)?)
    }

    /// Is the file already at `target` this very photo?
    fn is_at(&self, f: &Found, target: &Path) -> io::Result<bool> {
        let meta = fs::metadata(target)?;
        if !meta.is_file() || meta.len() != f.size {
            return Ok(false);
        }
        match &f.from {
            Origin::File(p) => same_bytes(File::open(p)?, File::open(target)?),
            Origin::Zip(_, e) => {
                let (mut file, mut buf, mut crc) = (File::open(target)?, vec![0; 1 << 16], 0);
                loop {
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        return Ok(crc == e.crc);
                    }
                    crc = zip::crc32(crc, &buf[..n]);
                }
            }
        }
    }
}

fn same_bytes(mut a: impl Read, mut b: impl Read) -> io::Result<bool> {
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    let fill = |r: &mut dyn Read, buf: &mut [u8]| -> io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            match r.read(&mut buf[n..])? {
                0 => break,
                got => n += got,
            }
        }
        Ok(n)
    };
    loop {
        let (n, m) = (fill(&mut a, &mut x)?, fill(&mut b, &mut y)?);
        if x[..n] != y[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn unix(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn system_time(secs: i64) -> SystemTime {
    let d = Duration::from_secs(secs.unsigned_abs());
    if secs < 0 { UNIX_EPOCH - d } else { UNIX_EPOCH + d }
}

// ---------------------------------------------------------------- the import

/// How an import ended.
#[derive(Default, Debug)]
pub struct Summary {
    pub copied: usize,
    pub there: usize,
    pub failed: usize,
    pub binned: usize,
    pub first_error: Option<String>,
    /// A source that could not be opened at all, or a list that could not be written.
    pub problems: Vec<String>,
    /// Why it gave up early.
    pub stopped: Option<&'static str>,
    pub cancelled: bool,
    /// Imported photos that are favourites in Google Photos.
    pub stars: Vec<PathBuf>,
    pub dest: PathBuf,
}

impl Summary {
    fn fail(&mut self, what: &str, e: &io::Error) {
        self.failed += 1;
        self.first_error.get_or_insert_with(|| format!("{what}: {e}"));
    }
}

/// What one unique photo brings with it.
struct Item {
    /// Index into the catalogue's media: the copy to read.
    at: usize,
    meta: Option<Meta>,
    albums: BTreeSet<String>,
}

/// The same photo sits in its year folder and in every album: one item for each.
fn unique_items(cat: &Catalogue, sum: &mut Summary) -> Vec<Item> {
    let mut by_key: BTreeMap<(&str, u64), Vec<usize>> = BTreeMap::new();
    for (i, f) in cat.media.iter().enumerate() {
        by_key.entry((&f.name, f.size)).or_default().push(i);
    }
    // Live photos: the video has no sidecar of its own, the still beside it does.
    let mut stills: HashMap<(&str, &str), &Meta> = HashMap::new();
    for f in &cat.media {
        if !VIDEOS.contains(&extension(&f.name).as_str()) {
            if let (Some(m), Some((stem, _))) = (cat.meta_of(f), f.name.rsplit_once('.')) {
                stills.insert((&f.dir, stem), m);
            }
        }
    }
    let mut items = Vec::new();
    for copies in by_key.values() {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for &i in copies {
            // Same name and size is not proof: two different photos must both arrive.
            let found = groups.iter_mut().find(|g| cat.same(&cat.media[g[0]].from, &cat.media[i].from).unwrap_or(false));
            match found {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        for group in groups {
            let mut albums = BTreeSet::new();
            let mut meta: Option<Meta> = None;
            for &i in &group {
                let f = &cat.media[i];
                albums.extend(album_of(&f.dir, cat.titles.get(&f.dir).map(String::as_str)));
                let own = cat.meta_of(f).or_else(|| {
                    let (stem, ext) = f.name.rsplit_once('.')?;
                    let still = |s: &str| stills.get(&(f.dir.as_str(), s)).copied();
                    // A Pixel motion video `x.MP` sits beside `x.MP.jpg`.
                    VIDEOS.contains(&ext.to_ascii_lowercase().as_str()).then(|| still(&f.name).or_else(|| still(stem)))?
                });
                if let Some(own) = own {
                    match &mut meta {
                        None => meta = Some(own.clone()),
                        Some(m) => {
                            m.favorite |= own.favorite;
                            m.trashed &= own.trashed; // kept if any copy is not in the bin
                        }
                    }
                }
            }
            if meta.as_ref().is_some_and(|m| m.trashed) {
                sum.binned += 1;
                continue;
            }
            items.push(Item { at: group[0], meta, albums });
        }
    }
    items
}

/// When it was taken: the sidecar, else the camera's date, else the file's.
fn taken_time(cat: &Catalogue, item: &Item) -> i64 {
    let f = &cat.media[item.at];
    item.meta.as_ref().and_then(|m| m.taken).unwrap_or_else(|| {
        let mut head = Vec::new();
        let read = cat.open(&f.from).and_then(|r| r.take(128 * 1024).read_to_end(&mut head));
        read.ok().and_then(|_| library::find_date(&head)).and_then(|d| exif_seconds(&d)).unwrap_or(f.time)
    })
}

/// Copies to a temporary name first, so a half-written photo never carries the real one.
fn write_new(mut from: Box<dyn Read>, target: &Path, time: i64, cancel: &AtomicBool) -> io::Result<()> {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".photoloft-part");
    let part = target.with_file_name(name);
    let written = (|| {
        let mut to = File::create(&part)?;
        let mut buf = vec![0u8; 1 << 18];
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
        if time != 0 {
            let _ = to.set_modified(system_time(time)); // some network shares refuse
        }
        to.sync_all()?;
        fs::rename(&part, target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Puts one photo in its year folder, never over another: (path inside `dest`, was it new?).
fn place(cat: &Catalogue, item: &Item, dest: &Path, cancel: &AtomicBool) -> io::Result<(String, bool)> {
    let f = &cat.media[item.at];
    let time = taken_time(cat, item);
    let year = year_folder(time);
    let dir = dest.join(&year);
    fs::create_dir_all(&dir)?;
    let base = safe_name(&f.name);
    for n in 1.. {
        let name = numbered_name(&base, n);
        let target = dir.join(&name);
        let rel = format!("{year}/{name}");
        if target.symlink_metadata().is_err() {
            write_new(cat.open(&f.from)?, &target, time, cancel)?;
            return Ok((rel, true));
        }
        if cat.is_at(f, &target)? {
            return Ok((rel, false));
        }
    }
    unreachable!("there is always a free number")
}

fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    let part = path.with_extension("photoloft-part");
    let written = File::create(&part).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()));
    let done = written.and_then(|()| fs::rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

fn write_albums(dest: &Path, albums: &BTreeMap<String, Vec<String>>) -> io::Result<()> {
    if albums.is_empty() {
        return Ok(());
    }
    let dir = dest.join("Albums");
    fs::create_dir_all(&dir)?;
    let mut first = Ok(());
    for (name, files) in albums {
        let path = dir.join(album_file(name));
        let done = match fs::read_to_string(&path) {
            Ok(old) => replace_file(&path, &album_list(&old, files)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => replace_file(&path, &album_list("", files)),
            Err(e) => Err(e), // never replace a list that could not be read
        };
        first = first.and(done);
    }
    first
}

/// Adds these photos' entries to the index, keeping what earlier imports wrote.
fn write_index(dest: &Path, add: &BTreeMap<String, String>) -> io::Result<()> {
    if add.is_empty() {
        return Ok(());
    }
    let path = dest.join(INDEX);
    let mut all = BTreeMap::new();
    // Never replace an index that could not be read or understood.
    match fs::read_to_string(&path) {
        Ok(old) => {
            let json = Json::parse(&old);
            let Some(Json::Object(photos)) = json.as_ref().and_then(|j| j.get("photos")) else {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{INDEX} is damaged")));
            };
            all.extend(photos.iter().map(|(k, v)| (k.clone(), index_entry(v))));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    all.extend(add.clone());
    let body: Vec<String> = all.iter().map(|(k, v)| format!("{}:{v}", quoted(k))).collect();
    replace_file(&path, &format!("{{\"version\":1,\"photos\":{{\n{}\n}}}}\n", body.join(",\n")))
}

fn entry_text(favorite: bool, description: &str, people: &[String]) -> String {
    let people: Vec<String> = people.iter().map(|p| quoted(p)).collect();
    format!("{{\"favorite\":{favorite},\"description\":{},\"people\":[{}]}}", quoted(description), people.join(","))
}

fn index_entry(v: &Json) -> String {
    let people: Vec<String> = match v.get("people") {
        Some(Json::List(l)) => l.iter().filter_map(Json::text).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    let description = v.get("description").and_then(Json::text).unwrap_or_default();
    entry_text(v.get("favorite") == Some(&Json::Bool(true)), description, &people)
}

/// Where the import has got to.
#[derive(Clone, Copy)]
pub enum Step {
    Reading,
    Copying { done: usize, total: usize },
}

/// The whole import, on the calling thread. Running it again copies only what is missing.
pub fn run(sources: &[PathBuf], dest: &Path, cancel: &AtomicBool, step: &dyn Fn(Step)) -> Summary {
    let mut sum = Summary { dest: dest.to_path_buf(), ..Summary::default() };
    let mut cat = Catalogue::default();
    step(Step::Reading);
    for source in sources {
        if source.is_dir() {
            let failed = cat.add_folder(source, cancel);
            if failed > 0 {
                sum.failed += failed;
                sum.first_error.get_or_insert_with(|| format!("parts of {} are unreadable", source.display()));
            }
        } else if let Err(e) = cat.add_zip(source, cancel) {
            let name = source.file_name().unwrap_or_default().to_string_lossy();
            sum.problems.push(format!("Couldn't open {name}: {e}"));
        }
    }
    // Without its sidecars photos would be filed by the wrong date, and copied again once repaired.
    if let Some(problem) = sum.problems.first_mut() {
        problem.push_str(". Nothing was copied; fix or remove that file and try again");
        return sum;
    }
    let items = if cancel.load(Ordering::Relaxed) { Vec::new() } else { unique_items(&cat, &mut sum) };

    let mut albums: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut index = BTreeMap::new();
    for (done, item) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        step(Step::Copying { done, total: items.len() });
        match place(&cat, item, dest, cancel) {
            Ok((rel, new)) => {
                if new {
                    sum.copied += 1;
                } else {
                    sum.there += 1;
                }
                for album in &item.albums {
                    albums.entry(album.clone()).or_default().push(rel.clone());
                }
                if let Some(m) = &item.meta {
                    if m.favorite && library::is_photo(Path::new(&rel)) {
                        sum.stars.push(dest.join(&rel));
                    }
                    if m.favorite || !m.description.is_empty() || !m.people.is_empty() {
                        index.insert(rel, entry_text(m.favorite, &m.description, &m.people));
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
            Err(e) if matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => {
                sum.stopped = Some("The drive is full");
                break;
            }
            Err(e) => sum.fail(&cat.media[item.at].name, &e),
        }
    }
    sum.cancelled = cancel.load(Ordering::Relaxed);
    // Written even after a cancel or a full disk, for the photos that did arrive.
    if let Err(e) = write_albums(dest, &albums) {
        sum.problems.push(format!("Album lists were not saved ({e})"));
    }
    if let Err(e) = write_index(dest, &index) {
        sum.problems.push(format!("Captions and people were not saved ({e})"));
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick<'a>(media: &str, jsons: &[&'a str]) -> Option<&'a str> {
        sidecar(media, jsons.iter().map(|j| (*j, ""))).map(|i| jsons[i])
    }

    #[test]
    fn sidecar_names() {
        for json in ["IMG_1.jpg.json", "IMG_1.jpg.supplemental-metadata.json", "IMG_1.jpg.suppl.json", "IMG_1.jpg..json"] {
            assert_eq!(pick("IMG_1.jpg", &["IMG_2.jpg.json", json]), Some(json), "{json}");
        }
        // The counter moves to the end, and each copy keeps its own.
        let both = ["IMG_1.jpg.json", "IMG_1.jpg(1).json"];
        assert_eq!(pick("IMG_1.jpg", &both), Some(both[0]));
        assert_eq!(pick("IMG_1(1).jpg", &both), Some(both[1]));
        assert_eq!(pick("IMG_1(2).jpg", &both), None);
        assert_eq!(pick("IMG_1(1).jpg", &["IMG_1.jpg.supplemental-metadata(1).json"]), Some("IMG_1.jpg.supplemental-metadata(1).json"));
        assert_eq!(pick("trip (1).jpg", &["trip (1).jpg.json"]), Some("trip (1).jpg.json"));
        // Edited copies share the original's.
        assert_eq!(pick("IMG_1-edited.jpg", &both), Some(both[0]));
        assert_eq!(pick("IMG_1-edited(1).jpg", &both), Some(both[1]));
        // Long names are cut at 46 characters.
        let long = "Screenshot_20190919-052142_Samsung Internet Browser.jpg";
        let cut = format!("{}.json", &long[..46]);
        assert_eq!(pick(long, &[&cut]), Some(cut.as_str()));
        let jsons = [(cut.as_str(), "Screenshot_other"), (cut.as_str(), long)];
        assert_eq!(sidecar(long, jsons.into_iter()), Some(1));
        let media = "PXL_20201231_235959999.PORTRAIT-01.COVER.jpg";
        let cut = format!("{}.json", &format!("{media}.supplemental-metadata")[..46]);
        assert_eq!(pick(media, &[&cut]), Some(cut.as_str()));
        assert_eq!(pick("IMG_1234.jpg", &["IMG_12.json", "IMG.json"]), None);
    }

    #[test]
    fn sidecar_fields() {
        let m = parse_meta(
            r#"{"title":"a.jpg","description":"Caf\u00e9 \ud83d\ude00 \"yes\"\n","photoTakenTime":{"timestamp":"1556712000","formatted":"x"},
               "creationTime":{"timestamp":"1600000000"},"geoData":{"latitude":23.5,"longitude":-90.0,"altitude":0.0},
               "favorited":true,"people":[{"name":"Ana"},{"name":"Bo"}],"archived":false,"trashed":true,"url":null}"#,
        )
        .unwrap();
        assert_eq!(m.description, "Café 😀 \"yes\"\n");
        assert_eq!((m.title.as_str(), m.taken, m.place), ("a.jpg", Some(1_556_712_000), Some((23.5, -90.0))));
        assert!(m.favorite && m.trashed && !m.archived);
        assert_eq!(m.people, ["Ana", "Bo"]);
        let bare = parse_meta(r#"{"creationTime":{"timestamp":"7"},"geoData":{"latitude":0.0,"longitude":0.0}}"#).unwrap();
        assert_eq!((bare.taken, bare.place, bare.favorite), (Some(7), None, false));
        assert_eq!(parse_meta("{\"title\":"), None);
        assert_eq!(parse_meta(&"[".repeat(10_000)), None);
        assert_eq!(Json::parse(&quoted("a\"b\\c\n\u{1}")).unwrap().text(), Some("a\"b\\c\n\u{1}"));
    }

    #[test]
    fn folders_names_and_lists() {
        assert_eq!(year_folder(1_556_712_000), "2019");
        assert_eq!(year_folder(-86_400), "1969");
        assert_eq!(year_folder(0), "Unknown year");
        assert_eq!(exif_seconds("2024:05:01 10:00:00"), Some(1_714_557_600));
        assert_eq!(numbered_name("a.jpg", 1), "a.jpg");
        assert_eq!(numbered_name("a.jpg", 2), "a (2).jpg");
        assert_eq!(numbered_name("a", 3), "a (3)");
        assert_eq!(safe_name("../a:b?"), "_.._a_b_");
        assert_eq!(safe_name(".."), "_");
        assert_eq!(album_list("2019/a.jpg\n", &["2019/b.jpg".into(), "2019/a.jpg".into()]), "2019/a.jpg\n2019/b.jpg\n");
        assert_eq!(album_of("Google Photos/Goa", None).as_deref(), Some("Goa"));
        assert_eq!(album_of("Google Photos/Photos from 2019", None), None);
        assert_eq!(album_of("Google Photos", None), None);
        assert_eq!(album_of("x/y", Some("Goa: day 1")).as_deref(), Some("Goa_ day 1"));
    }

    fn take(tmp: &Path) -> [(&'static str, Vec<u8>); 7] {
        let photo = |shade: u8| {
            let path = tmp.join("p.jpg");
            image::RgbImage::from_pixel(8, 8, image::Rgb([shade, 100, 50])).save(&path).unwrap();
            fs::read(path).unwrap()
        };
        let json = |title: &str, fav: bool| {
            format!(r#"{{"title":"{title}","description":"sea","photoTakenTime":{{"timestamp":"1556712000"}},"favorited":{fav}}}"#).into_bytes()
        };
        [
            ("Takeout/Google Photos/Photos from 2019/a.jpg", photo(200)),
            ("Takeout/Google Photos/Photos from 2019/a.jpg.json", json("a.jpg", true)),
            ("Takeout/Google Photos/Photos from 2019/b.jpg", photo(20)),
            ("Takeout/Google Photos/Photos from 2019/b.jpg.supplemental-metadata.json", json("b.jpg", false)),
            ("Takeout/Google Photos/Goa/b.jpg", photo(20)),
            ("Takeout/Google Photos/Goa/metadata.json", br#"{"title":"Goa trip"}"#.to_vec()),
            ("Takeout/Google Photos/Photos from 2019/c.jpg", photo(90)),
        ]
    }

    fn check(sources: &[PathBuf], dest: &Path) {
        let go = || run(sources, dest, &AtomicBool::new(false), &|_| {});
        let first = go();
        assert_eq!((first.copied, first.there, first.failed, &first.problems), (3, 0, 0, &Vec::new()), "{first:?}");
        assert_eq!(first.stars, [dest.join("2019/a.jpg")]);
        assert_eq!(unix(fs::metadata(dest.join("2019/a.jpg")).unwrap().modified().unwrap()), 1_556_712_000);
        // c.jpg has no sidecar and no camera date: its file date decides.
        assert_eq!(fs::read_dir(dest).unwrap().count(), 4, "2019, c's year, Albums and the index");
        assert_eq!(fs::read_to_string(dest.join("Albums/Goa trip.txt")).unwrap(), "2019/b.jpg\n");
        let index = Json::parse(&fs::read_to_string(dest.join(INDEX)).unwrap()).unwrap();
        assert_eq!(index.get("photos").unwrap().get("2019/a.jpg").unwrap().get("description").unwrap().text(), Some("sea"));
        let second = go();
        assert_eq!((second.copied, second.there, second.failed), (0, 3, 0), "{second:?}");
        assert_eq!(fs::read_to_string(dest.join("Albums/Goa trip.txt")).unwrap(), "2019/b.jpg\n");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-takeout-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_damaged_or_unreadable_index_is_left_alone() {
        let dest = scratch("index");
        let add = BTreeMap::from([("2019/b.jpg".to_string(), entry_text(true, "", &[]))]);
        for bad in [&b"{\"photos\":"[..], b"{}", b"\xff"] {
            fs::write(dest.join(INDEX), bad).unwrap();
            assert!(write_index(&dest, &add).is_err());
            assert_eq!(fs::read(dest.join(INDEX)).unwrap(), bad);
        }
        fs::remove_file(dest.join(INDEX)).unwrap();
        write_index(&dest, &add).unwrap();
        assert!(dest.join(INDEX).is_file());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn a_motion_video_takes_its_stills_metadata() {
        let found = |name: &str| Found {
            dir: "d".into(),
            name: name.into(),
            size: 1,
            time: 0,
            from: Origin::File(name.into()),
        };
        let mut cat = Catalogue { media: vec![found("PXL_1.MP"), found("PXL_1.MP.jpg")], ..Catalogue::default() };
        cat.json("d".into(), "PXL_1.MP.jpg.json".into(), r#"{"title":"PXL_1.MP.jpg","description":"sea"}"#);
        let items = unique_items(&cat, &mut Summary::default());
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.meta.as_ref().is_some_and(|m| m.description == "sea")));
    }

    #[test]
    fn a_cut_sidecar_goes_to_the_photo_it_names() {
        let stem = "x".repeat(46);
        let (a, b) = (format!("{stem}A.jpg"), format!("{stem}B.jpg"));
        let (first, second) = (format!("{stem}.json"), format!("{stem}(1).json"));
        let jsons = [(first.as_str(), a.as_str()), (second.as_str(), b.as_str())];
        assert_eq!(sidecar(&a, jsons.into_iter()), Some(0));
        assert_eq!(sidecar(&b, jsons.into_iter()), Some(1));
    }

    #[test]
    fn one_bad_album_list_does_not_stop_the_rest() {
        let dest = scratch("albums");
        fs::create_dir_all(dest.join("Albums/Bad.txt")).unwrap();
        let long = "é".repeat(300);
        let albums: BTreeMap<String, Vec<String>> =
            ["Bad", "Goa", long.as_str()].iter().map(|n| (n.to_string(), vec!["2019/a.jpg".to_string()])).collect();
        for _ in 0..2 {
            assert!(write_albums(&dest, &albums).is_err());
        }
        for name in ["Goa".to_string(), "é".repeat(75)] {
            assert_eq!(fs::read_to_string(dest.join(format!("Albums/{name}.txt"))).unwrap(), "2019/a.jpg\n");
        }
        assert_eq!(fs::read_dir(dest.join("Albums")).unwrap().count(), 3);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn a_broken_zip_means_nothing_is_copied() {
        let base = scratch("broken");
        let good = base.join("takeout-001.zip");
        fs::write(&good, zip::tests::build(&[("Takeout/Google Photos/Photos from 2019/a.jpg", 0, b"a", b"a")], false)).unwrap();
        let bad = base.join("takeout-002.zip");
        fs::write(&bad, "half a download").unwrap();
        let dest = base.join("dest");
        let sum = run(&[good, bad], &dest, &AtomicBool::new(false), &|_| {});
        assert_eq!(sum.copied, 0);
        assert!(!dest.exists());
        assert!(sum.problems[0].contains("takeout-002.zip") && sum.problems[0].contains("Nothing was copied"), "{sum:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn imports_a_folder_and_a_zip_once() {
        let base = std::env::temp_dir().join(format!("photoloft-takeout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let files = take(&base);
        let folder = base.join("unzipped");
        for (name, data) in &files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        // c.jpg gets a date from 2001, so the year folders are known.
        File::options().write(true).open(folder.join(files[6].0)).unwrap().set_modified(system_time(1_000_000_000)).unwrap();
        check(std::slice::from_ref(&folder), &base.join("from folder"));
        assert!(base.join("from folder/2001/c.jpg").is_file());
        assert!(folder.join(files[0].0).is_file(), "sources stay");

        // The same export as two .zip files, a photo and its sidecar apart.
        let zips = [base.join("takeout-001.zip"), base.join("takeout-002.zip")];
        for (z, path) in zips.iter().enumerate() {
            let part: Vec<_> = files.iter().enumerate().filter(|(i, _)| i % 2 == z).map(|(_, (n, d))| (*n, 0, d.as_slice(), d.as_slice())).collect();
            fs::write(path, zip::tests::build(&part, false)).unwrap();
        }
        check(&zips, &base.join("from zips"));

        // A different photo with a taken name is numbered, never written over.
        let dest = base.join("from folder");
        fs::write(dest.join("2019/a.jpg"), "mine").unwrap();
        let again = run(std::slice::from_ref(&folder), &dest, &AtomicBool::new(false), &|_| {});
        assert_eq!((again.copied, again.there), (1, 2));
        assert!(dest.join("2019/a (2).jpg").is_file());
        assert_eq!(fs::read(dest.join("2019/a.jpg")).unwrap(), b"mine");
        let _ = fs::remove_dir_all(&base);
    }
}
