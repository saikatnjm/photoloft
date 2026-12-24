//! Finding duplicate photos. Only reads files; what to remove is a suggestion, nothing is touched here.
//!
//! - Exact: same size, then same 64-bit content hash, then a byte-for-byte compare.
//! - Similar (resized, re-saved or lightly edited): a 64-bit difference hash of a small grayscale copy.

use crate::library::Photo;
use crate::{formats, info};
use image::imageops::{self, FilterType};
use image::{GrayImage, ImageReader};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Most hash bits that may differ between two "similar" photos.
const MAX_DISTANCE: u32 = 6;
/// Pictures with less contrast than this (blank wall, black frame) all hash alike: never "similar".
const MIN_CONTRAST: u8 = 8;
/// Longest side of the small copy the hash and the blur score are computed from.
const SMALL: u32 = 256;
const BUF: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Byte-for-byte the same file.
    Exact,
    /// Looks like the same shot.
    Similar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    /// Every photo in the group, the keeper included.
    pub ids: Vec<i64>,
    /// The one suggested to keep; the rest are the suggested removals.
    pub keep: i64,
    /// Bytes freed by removing all but the keeper.
    pub wasted_bytes: u64,
}

/// A file's size and modification time: enough to tell that it was changed or replaced.
pub type Stamp = (u64, SystemTime);

/// The file's [`Stamp`] now; `None` if it is not a readable file.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((meta.len(), meta.modified().ok()?))
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Biggest saving first. A [`Kind::Similar`] group holds at most the keeper of an exact group,
    /// never its spare copies, so no photo is suggested for removal twice.
    pub groups: Vec<Group>,
    /// Sharpness (higher is sharper) of the photos in `groups`, where it could be measured.
    pub sharpness: HashMap<i64, f32>,
    /// Each photo in `groups` as its file was before the scan read it. Nothing may be trashed
    /// on the strength of this report unless the files still match.
    pub stamps: HashMap<i64, Stamp>,
}

/// Looks for duplicates among `photos`. Slow: call it on its own thread. `progress` gets
/// (steps done, steps in all) from worker threads. Returns an empty report if cancelled.
/// `organised` holds the ids of photos with tags or albums (see [`keeper`]).
// TODO: keep hashes between runs (keyed by path, size, mtime) in the library.
pub fn scan(
    photos: Vec<Photo>,
    organised: &HashSet<i64>,
    cancel: Arc<AtomicBool>,
    progress: impl Fn(usize, usize) + Send,
) -> Report {
    let cancelled = || cancel.load(Ordering::Relaxed);

    // Sizes come from the disk, not the index, which may be stale. Two names for one file
    // (a symlinked folder) are one photo: removing "the other copy" would lose it.
    let mut links: Vec<bool> = Vec::with_capacity(photos.len());
    for p in &photos {
        links.push(fs::symlink_metadata(&p.path).is_ok_and(|m| m.is_symlink()));
    }
    let mut order: Vec<usize> = (0..photos.len()).collect();
    order.sort_by_key(|&i| links[i]); // real files win over links to them
    let mut seen = HashSet::new();
    let mut files: Vec<(&Photo, u64)> = Vec::new(); // photo, size on disk
    let mut stamps: HashMap<i64, Stamp> = HashMap::new();
    for i in order {
        if cancelled() {
            return Report::default();
        }
        let p = &photos[i];
        let (Ok(real), Ok(meta)) = (fs::canonicalize(&p.path), fs::metadata(&p.path)) else { continue };
        if meta.is_file() && seen.insert(real) {
            files.push((p, meta.len()));
            if let Ok(modified) = meta.modified() {
                stamps.insert(p.id, (meta.len(), modified));
            }
        }
    }

    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        by_size.entry(f.1).or_default().push(i);
    }
    let shared: Vec<usize> = (0..files.len()).filter(|&i| by_size[&files[i].1].len() > 1).collect();

    let total = shared.len() + files.len();
    let done = Mutex::new((0usize, progress));
    let tick = || {
        let mut d = done.lock().unwrap_or_else(|e| e.into_inner());
        d.0 += 1;
        (d.1)(d.0, total);
    };

    // Exact duplicates.
    let hashes = parallel(&shared, &cancel, |&i| {
        let h = hash_file(&files[i].0.path).ok();
        tick();
        h
    });
    let mut by_hash: BTreeMap<(u64, u64), Vec<usize>> = BTreeMap::new();
    for (&i, h) in shared.iter().zip(&hashes) {
        if let Some(Some(h)) = h {
            by_hash.entry((files[i].1, *h)).or_default().push(i);
        }
    }
    let mut exact: Vec<Vec<usize>> = Vec::new();
    for same_hash in by_hash.into_values().filter(|g| g.len() > 1) {
        if cancelled() {
            return Report::default();
        }
        exact.extend(identical(&same_hash, |i| &files[i].0.path).into_iter().filter(|g| g.len() > 1));
    }

    let pixels: Vec<OnceLock<u64>> = files.iter().map(|_| OnceLock::new()).collect();
    let pixels_of = |i: usize| *pixels[i].get_or_init(|| pixel_count(&files[i].0.path));
    let make_group = |kind: Kind, members: &[usize]| {
        let candidates: Vec<(&Photo, u64)> = members.iter().map(|&i| (files[i].0, pixels_of(i))).collect();
        let keep = keeper(&candidates, organised)?;
        let wasted_bytes = members.iter().filter(|&&i| files[i].0.id != keep).map(|&i| files[i].1).sum();
        Some(Group { kind, ids: members.iter().map(|&i| files[i].0.id).collect(), keep, wasted_bytes })
    };

    let mut groups = Vec::new();
    let mut spare = HashSet::new(); // exact copies other than the keeper: left out of "similar"
    let mut twins: HashMap<i64, Vec<i64>> = HashMap::new(); // keeper -> its copies
    for members in &exact {
        if let Some(g) = make_group(Kind::Exact, members) {
            spare.extend(members.iter().copied().filter(|&i| files[i].0.id != g.keep));
            twins.insert(g.keep, g.ids.clone());
            groups.push(g);
        }
    }

    // Similar photos.
    // RAW files are left out: a camera's RAW + JPEG pair looks alike, and neither is a spare.
    let looked: Vec<usize> = (0..files.len())
        .filter(|&i| !spare.contains(&i) && formats::kind(&files[i].0.path) != formats::Kind::Raw)
        .collect();
    (looked.len()..files.len()).for_each(|_| tick());
    let prints = parallel(&looked, &cancel, |&i| {
        let print = fingerprint(&files[i].0.path, files[i].0.mtime);
        tick();
        print
    });
    if cancelled() {
        return Report::default();
    }
    let prints: Vec<(usize, Print)> =
        looked.iter().zip(prints).filter_map(|(&i, p)| Some((i, p??))).collect();

    let comparable: Vec<(usize, u64)> = prints.iter().filter_map(|(i, p)| Some((*i, p.hash?))).collect();
    let bits: Vec<u64> = comparable.iter().map(|c| c.1).collect();
    let Some(clusters) = cluster(&bits, MAX_DISTANCE, &cancel) else { return Report::default() };
    let hash_of: HashMap<usize, u64> = comparable.iter().copied().collect();
    for c in clusters {
        let mut members: Vec<usize> = c.iter().map(|&n| comparable[n].0).collect();
        // A~B~C chains: only photos that look like the keeper itself belong with it. Dropping some
        // can change the keeper, so repeat until everyone left is close to the final one.
        while members.len() >= 2 {
            let Some(g) = make_group(Kind::Similar, &members) else { break };
            let keep = members.iter().copied().find(|&i| files[i].0.id == g.keep);
            let Some(close) = keep.map(|k| near(&members, k, &hash_of)) else { break };
            if close.len() == members.len() {
                groups.push(g);
                break;
            }
            members = close;
        }
    }

    let grouped: HashSet<i64> = groups.iter().flat_map(|g| g.ids.iter().copied()).collect();
    let mut sharpness = HashMap::new();
    for (i, p) in &prints {
        let id = files[*i].0.id;
        for &id in twins.get(&id).map_or(std::slice::from_ref(&id), Vec::as_slice) {
            if grouped.contains(&id) {
                sharpness.insert(id, p.sharpness);
            }
        }
    }

    groups.sort_by_key(|g| (std::cmp::Reverse(g.wasted_bytes), g.keep));
    stamps.retain(|id, _| grouped.contains(id));
    Report { groups, sharpness, stamps }
}

/// The members whose hash is within [`MAX_DISTANCE`] of the keeper's.
fn near(members: &[usize], keep: usize, hashes: &HashMap<usize, u64>) -> Vec<usize> {
    let close = |i: &usize| {
        hashes.get(&keep).zip(hashes.get(i)).is_some_and(|(k, h)| (k ^ h).count_ones() <= MAX_DISTANCE)
    };
    members.iter().copied().filter(close).collect()
}

/// Which photo of a group to keep, given each one's pixel count: starred, then edited, then one the
/// user has organised (rated, labelled, captioned, or in `organised`: tagged or in an album), then
/// most pixels, biggest file, taken first, shortest path. `None` only for an empty group.
pub fn keeper(group: &[(&Photo, u64)], organised: &HashSet<i64>) -> Option<i64> {
    // Files within 2% of the biggest count as equally big: a re-save a few bytes larger is no
    // reason to keep a copy over the original.
    let biggest = group.iter().map(|(p, _)| p.size.max(0)).max().unwrap_or(0);
    group
        .iter()
        .min_by_key(|(p, pixels)| {
            (
                !p.star,
                p.edits.is_empty(),
                p.rating == 0 && p.label == 0 && p.caption.trim().is_empty() && !organised.contains(&p.id),
                std::cmp::Reverse(*pixels),
                p.size.max(0) * 100 < biggest * 98,
                (p.taken.is_empty(), p.taken.as_str()),
                p.path.as_os_str().len(),
                p.id,
            )
        })
        .map(|(p, _)| p.id)
}

/// Runs `f` over `items` on at most four threads; items not reached before a cancel stay `None`.
fn parallel<T: Sync, R: Send + Sync>(items: &[T], cancel: &AtomicBool, f: impl Fn(&T) -> R + Sync) -> Vec<Option<R>> {
    let out: Vec<OnceLock<R>> = items.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(4).min(items.len());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while !cancel.load(Ordering::Relaxed) {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(n) else { break };
                    let _ = out[n].set(f(item));
                }
            });
        }
    });
    out.into_iter().map(OnceLock::into_inner).collect()
}

/// Fills `buf` as far as the file allows.
fn fill(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match file.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(got) => n += got,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// FNV-1a 64 of the whole file, read in pieces.
fn hash_file(path: &Path) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; BUF];
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    loop {
        let n = fill(&mut file, &mut buf)?;
        if n == 0 {
            return Ok(h);
        }
        for &b in &buf[..n] {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut x, mut y) = (vec![0; BUF], vec![0; BUF]);
    loop {
        let n = fill(&mut a, &mut x)?;
        let m = fill(&mut b, &mut y)?;
        if x[..n] != y[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

/// Splits files with one hash into sets that are truly identical. Unreadable files match nothing.
fn identical<'a>(items: &[usize], path: impl Fn(usize) -> &'a Path) -> Vec<Vec<usize>> {
    let mut sets: Vec<Vec<usize>> = Vec::new();
    for &i in items {
        match sets.iter_mut().find(|s| same_bytes(path(s[0]), path(i)).unwrap_or(false)) {
            Some(set) => set.push(i),
            None => sets.push(vec![i]),
        }
    }
    sets
}

/// Width times height from the file's header, without decoding (0 if unreadable).
fn pixel_count(path: &Path) -> u64 {
    if formats::is_extra(path) {
        let i = info::read(path);
        return u64::from(i.width) * u64::from(i.height);
    }
    ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .map_or(0, |(w, h)| u64::from(w) * u64::from(h))
}

struct Print {
    /// `None` for pictures too flat to compare.
    hash: Option<u64>,
    sharpness: f32,
}

/// From the cached thumbnail when there is one (a small JPEG: fast and cool on the CPU); otherwise the
/// photo is decoded in full and shrunk, as thumbnails are.
fn fingerprint(path: &Path, mtime: i64) -> Option<Print> {
    let img = match crate::thumbs::cached(path, mtime) {
        Some(t) => t,
        None => formats::open(path).ok()?,
    };
    let gray = img.thumbnail(SMALL, SMALL).to_luma8();
    Some(Print { hash: dhash(&gray), sharpness: sharpness(&gray) })
}

/// Difference hash: one bit for each pixel of a 9x8 copy that is brighter than its right neighbour.
fn dhash(gray: &GrayImage) -> Option<u64> {
    let tiny = imageops::resize(gray, 9, 8, FilterType::Triangle);
    let (lo, hi) = tiny.pixels().fold((255, 0), |(lo, hi), p| (p.0[0].min(lo), p.0[0].max(hi)));
    if hi.saturating_sub(lo) < MIN_CONTRAST {
        return None;
    }
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = (h << 1) | u64::from(tiny.get_pixel(x, y).0[0] > tiny.get_pixel(x + 1, y).0[0]);
        }
    }
    Some(h)
}

/// Blur score: variance of the Laplacian. Blurred pictures have few hard edges, so it is low.
fn sharpness(gray: &GrayImage) -> f32 {
    let (w, h) = gray.dimensions();
    if w < 3 || h < 3 {
        return 0.0;
    }
    let at = |x, y| f64::from(gray.get_pixel(x, y).0[0]);
    let (mut sum, mut squares) = (0.0, 0.0);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let l = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y);
            sum += l;
            squares += l * l;
        }
    }
    let n = f64::from((w - 2) * (h - 2));
    (squares / n - (sum / n).powi(2)) as f32
}

/// Union-find over hashes no more than `max` bits apart; returns the sets of two or more (as
/// indexes), or `None` if cancelled.
fn cluster(hashes: &[u64], max: u32, cancel: &AtomicBool) -> Option<Vec<Vec<usize>>> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<usize> = (0..hashes.len()).collect();
    for i in 0..hashes.len() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for j in i + 1..hashes.len() {
            if (hashes[i] ^ hashes[j]).count_ones() <= max {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[b] = a;
            }
        }
    }
    let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..hashes.len() {
        sets.entry(root(&mut parent, i)).or_default().push(i);
    }
    Some(sets.into_values().filter(|s| s.len() > 1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::Edits;
    use image::{Rgb, RgbImage};
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-dupes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn photo(id: i64, path: PathBuf) -> Photo {
        Photo {
            id,
            size: fs::metadata(&path).map_or(0, |m| m.len() as i64),
            name: path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            folder: String::new(),
            path,
            mtime: 0,
            ctime: 0,
            taken: String::new(),
            star: false,
            edits: Edits::default(),
            rating: 0,
            label: 0,
            caption: String::new(),
        }
    }

    /// Soft blobs of light; `seed` moves them about.
    fn picture(seed: u32) -> RgbImage {
        RgbImage::from_fn(400, 300, |x, y| {
            let (u, v) = (x as f32 / 400.0, y as f32 / 300.0);
            let s = seed as f32;
            let a = ((u * (7.0 + s * 4.0) + s).sin() * (v * (5.0 + s * 3.0)).cos() + 1.0) * 127.0;
            Rgb([a as u8, a as u8, (a * 0.8) as u8])
        })
    }

    #[test]
    fn hash_and_compare_tell_copies_from_same_size_files() {
        let dir = temp("bytes");
        let data: Vec<u8> = (0..BUF * 2 + 100).map(|i| (i % 251) as u8).collect();
        let mut other = data.clone();
        *other.last_mut().unwrap() ^= 1;
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        fs::write(&a, &data).unwrap();
        fs::write(&b, &data).unwrap();
        fs::write(&c, &other).unwrap();
        assert_eq!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
        assert_ne!(hash_file(&a).unwrap(), hash_file(&c).unwrap());
        assert!(same_bytes(&a, &b).unwrap());
        assert!(!same_bytes(&a, &c).unwrap());
        let paths = [a, b, c];
        // even if their hashes collided, the compare separates them
        assert_eq!(identical(&[0, 1, 2], |i| &paths[i]), [vec![0, 1], vec![2]]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_resized_copy_is_close_and_another_picture_is_far() {
        let dir = temp("dhash");
        let (big, small, other) = (dir.join("big.png"), dir.join("small.jpg"), dir.join("other.png"));
        let img = picture(0);
        img.save(&big).unwrap();
        imageops::resize(&img, 200, 150, FilterType::Triangle).save(&small).unwrap();
        picture(2).save(&other).unwrap();
        let hash = |p: &Path| fingerprint(p, 0).unwrap().hash.unwrap();
        assert!((hash(&big) ^ hash(&small)).count_ones() <= MAX_DISTANCE);
        assert!((hash(&big) ^ hash(&other)).count_ones() > MAX_DISTANCE * 2);
        assert!(dhash(&GrayImage::from_pixel(50, 50, image::Luma([9]))).is_none());
        let checks = GrayImage::from_fn(64, 64, |x, y| image::Luma([if (x / 8 + y / 8) % 2 == 0 { 40 } else { 210 }]));
        assert!(sharpness(&checks) > sharpness(&imageops::blur(&checks, 3.0)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeper_rules_apply_in_order() {
        let base = |id| {
            let mut p = photo(id, PathBuf::from("/a/long-name.jpg"));
            p.taken = "2020:01:01 00:00:00".into();
            p.size = 10;
            p
        };
        let (a, mut b) = (base(1), base(2));
        let none = HashSet::new();
        let pick = |a: &Photo, pa, b: &Photo, pb| keeper(&[(a, pa), (b, pb)], &none).unwrap();
        b.path = PathBuf::from("/a/b.jpg");
        assert_eq!(pick(&a, 100, &b, 100), 2, "shortest path");
        let mut a = a;
        a.taken = "2019:01:01 00:00:00".into();
        assert_eq!(pick(&a, 100, &b, 100), 1, "oldest");
        b.size = 11;
        assert_eq!(pick(&a, 100, &b, 100), 2, "biggest file");
        assert_eq!(pick(&a, 101, &b, 100), 1, "most pixels");
        b.edits.auto = true;
        assert_eq!(pick(&a, 101, &b, 100), 2, "edited");
        a.star = true;
        assert_eq!(pick(&a, 101, &b, 100), 1, "starred");
        assert_eq!(keeper(&[], &none), None);
    }

    #[test]
    fn keeper_prefers_an_organised_photo() {
        let plain = photo(1, PathBuf::from("/a/a.jpg"));
        let other = photo(2, PathBuf::from("/a/longer-name.jpg"));
        let pick = |b: &Photo, organised: &HashSet<i64>| keeper(&[(&plain, 100), (b, 1)], organised).unwrap();
        let none = HashSet::new();
        assert_eq!(pick(&other, &none), 1);
        let (mut rated, mut labelled, mut captioned) = (other.clone(), other.clone(), other.clone());
        (rated.rating, labelled.label, captioned.caption) = (1, 1, "Nana".into());
        assert!([rated, labelled, captioned].iter().all(|b| pick(b, &none) == 2));
        assert_eq!(pick(&other, &HashSet::from([2])), 2, "tagged or in an album");
    }

    #[test]
    fn only_photos_close_to_the_keeper_stay() {
        // 0 and 2 join through 1 but are 12 bits apart
        let hashes = HashMap::from([(0, 0u64), (1, 0b11_1111), (2, 0b1111_1111_1111)]);
        assert_eq!(near(&[0, 1, 2], 0, &hashes), [0, 1]);
        assert_eq!(near(&[0, 1, 2], 1, &hashes), [0, 1, 2]);
        assert_eq!(near(&[0, 1, 2], 2, &hashes), [1, 2]);
    }

    #[test]
    fn union_find_joins_chains() {
        let go = AtomicBool::new(false);
        // 0-1 and 1-3 are close (so 0 and 3 join through 1); 2 is far from all
        let hashes = [0, 0b111111, u64::MAX, 0b1111_1111_1111];
        assert_eq!(cluster(&hashes, 6, &go).unwrap(), [vec![0, 1, 3]]);
        assert!(cluster(&hashes, 6, &AtomicBool::new(true)).is_none());
    }

    #[test]
    fn scan_reports_exact_then_similar() {
        let dir = temp("scan");
        let (a, b, c) = (dir.join("a.png"), dir.join("copy.png"), dir.join("c.jpg"));
        let img = picture(0);
        img.save(&a).unwrap();
        fs::copy(&a, &b).unwrap();
        imageops::resize(&img, 200, 150, FilterType::Triangle).save(&c).unwrap();
        let photos = vec![photo(1, a.clone()), photo(2, b), photo(3, c), photo(4, a), photo(5, dir.join("gone"))];
        let last = Arc::new(Mutex::new((0, 0)));
        let seen = last.clone();
        let report = scan(photos.clone(), &HashSet::new(), Arc::default(), move |d, t| *seen.lock().unwrap() = (d, t));
        let (done, total) = *last.lock().unwrap();
        assert_eq!(done, total);
        assert_eq!(report.groups.len(), 2);
        let exact = report.groups.iter().find(|g| g.kind == Kind::Exact).unwrap();
        assert_eq!((exact.ids.len(), exact.keep), (2, 1));
        assert_eq!(exact.wasted_bytes, photos[1].size as u64);
        let similar = report.groups.iter().find(|g| g.kind == Kind::Similar).unwrap();
        assert_eq!((similar.ids.as_slice(), similar.keep), ([1, 3].as_slice(), 1));
        assert!([1, 2, 3].iter().all(|id| report.sharpness.contains_key(id)));
        assert_eq!(report.stamps.len(), 3);
        assert_eq!(report.stamps.get(&1), stamp(&photos[0].path).as_ref());
        assert!(scan(photos, &HashSet::new(), Arc::new(AtomicBool::new(true)), |_, _| {}).groups.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
