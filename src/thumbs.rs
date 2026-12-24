//! Thumbnails: a few worker threads make them, newest request first (what is on screen now),
//! and keep a small JPEG of each in the cache, so the second visit is instant.
use crate::edits::Edits;
use image::codecs::jpeg::JpegEncoder;
use image::RgbaImage;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Longest side of a cached thumbnail, in pixels (sharp up to ~280-point cells on HiDPI).
pub const THUMB: u32 = 320;
/// Requests scrolled past long ago are dropped; the grid asks again if they come back.
const MAX_QUEUE: usize = 600;
/// Most disk the two caches may take before the oldest files go.
const THUMBS_BUDGET: u64 = 1 << 30;
const HEIC_BUDGET: u64 = 2 << 30;
const DAY: u64 = 24 * 60 * 60;
/// In the cache dir: when it was last pruned (seconds since 1970).
const PRUNED: &str = "last-prune";

pub struct Job {
    pub id: i64,
    pub path: PathBuf,
    pub mtime: i64,
    pub edits: Edits,
}

pub struct Done {
    pub id: i64,
    /// The file the job read: a failure for a name the photo no longer has means nothing.
    pub path: PathBuf,
    /// [`Edits::encode`] of the job: a result made for other edits than the photo has now is stale.
    pub edits: String,
    /// `None`: the file could not be read as a picture.
    pub image: Option<RgbaImage>,
}

type Queue = Arc<(Mutex<VecDeque<Job>>, Condvar)>;

pub struct Thumbs {
    queue: Queue,
    pub rx: Receiver<Done>,
}

impl Thumbs {
    pub fn new(cache: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let queue: Queue = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let (tx, rx) = channel();
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 6);
        for _ in 0..workers {
            let (queue, tx, cache, notify) = (queue.clone(), tx.clone(), cache.clone(), notify.clone());
            std::thread::spawn(move || worker(queue, tx, cache, notify));
        }
        std::thread::spawn(|| prune_daily(&crate::paths::cache_dir(), SystemTime::now()));
        Self { queue, rx }
    }

    pub fn request(&self, job: Job) {
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(job);
        while q.len() > MAX_QUEUE {
            q.pop_front();
        }
        wake.notify_one();
    }
}

fn worker(queue: Queue, tx: Sender<Done>, cache: PathBuf, notify: Arc<dyn Fn() + Send + Sync>) {
    loop {
        let job = {
            let (lock, wake) = &*queue;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = q.pop_back() {
                    break job;
                }
                q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let image = thumbnail(&cache, &job).ok().map(|img| job.edits.apply(img));
        if tx.send(Done { id: job.id, edits: job.edits.encode(), path: job.path, image }).is_err() {
            return; // the window has closed
        }
        notify();
    }
}

/// FNV-1a: a stable name for a cached thumbnail (the path, the date in the library, and the file's
/// size and exact date on disk, so a file swapped for another never keeps the old picture).
fn cache_key(path: &Path, mtime: i64) -> String {
    key_of(path, path, mtime)
}

/// The key of the name `path`, with size and date read from `file`.
fn key_of(path: &Path, file: &Path, mtime: i64) -> String {
    let (size, exact) = std::fs::metadata(file).map_or((0, 0), |m| {
        let exact = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        (m.len(), exact.map_or(0, |d| d.as_nanos()))
    });
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let name = path.to_string_lossy();
    for b in name.bytes().chain(mtime.to_le_bytes()).chain(size.to_le_bytes()).chain(exact.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The thumbnail already made for this photo, if any: a 320 px JPEG that is far quicker to read
/// than the photo itself (the duplicate finder compares these).
pub fn cached(path: &Path, mtime: i64) -> Option<image::DynamicImage> {
    let key = cache_key(path, mtime);
    image::open(crate::paths::cache_dir().join("thumbs").join(&key[..2]).join(format!("{key}.jpg"))).ok()
}

/// A photo was renamed: its cached thumbnail takes the new name's key, so it is not made again.
/// (The path stays in the key: two files can share their size and date.)
pub fn renamed(cache: &Path, old: &Path, new: &Path, mtime: i64) {
    let file = |key: String| cache.join(&key[..2]).join(format!("{key}.jpg"));
    let (from, to) = (file(key_of(old, new, mtime)), file(key_of(new, new, mtime)));
    if let Some(dir) = to.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::rename(from, to);
}

fn thumbnail(cache: &Path, job: &Job) -> Result<RgbaImage, String> {
    let key = cache_key(&job.path, job.mtime);
    let file = cache.join(&key[..2]).join(format!("{key}.jpg"));
    if let Ok(img) = image::open(&file) {
        return Ok(img.to_rgba8());
    }
    let img = crate::formats::open(&job.path)?.thumbnail(THUMB, THUMB);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
        // write then rename: a half-written thumbnail is never read back
        let tmp = dir.join(format!("{key}.{}.tmp", std::process::id()));
        let saved = std::fs::File::create(&tmp).map_err(image::ImageError::IoError).and_then(|f| {
            JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 85).encode_image(&img.to_rgb8())
        });
        if saved.is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Ok(img.to_rgba8())
}

/// Keeps both caches within budget, at most once a day. `root` is the cache dir.
fn prune_daily(root: &Path, now: SystemTime) {
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let marker = root.join(PRUNED);
    let last = std::fs::read_to_string(&marker).ok().and_then(|s| s.trim().parse::<u64>().ok());
    if last.is_some_and(|t| t <= now && now - t < DAY) {
        return;
    }
    let _ = std::fs::create_dir_all(root);
    let _ = std::fs::write(&marker, now.to_string());
    // Thumbnails sit one folder down (`thumbs/ab/…`), converted HEIC photos directly in `heic`.
    let shards: Vec<PathBuf> = std::fs::read_dir(root.join("thumbs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    prune(&shards, &["jpg", "tmp"], THUMBS_BUDGET);
    prune(&[root.join("heic")], &["jpg"], HEIC_BUDGET);
}

/// If the files with these extensions in `dirs` take more than `budget` bytes, deletes the least
/// recently modified until they take 80% of it. Folders and links are never touched.
fn prune(dirs: &[PathBuf], extensions: &[&str], budget: u64) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let path = entry.path();
        let wanted = path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e));
        // `DirEntry::metadata` does not follow links.
        let Ok(meta) = entry.metadata() else { continue };
        if wanted && meta.is_file() {
            files.push((meta.modified().unwrap_or(UNIX_EPOCH), meta.len(), path));
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= budget {
        return;
    }
    files.sort();
    for (n, (_, size, path)) in files.into_iter().enumerate() {
        if total <= budget / 5 * 4 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
        // Easy on the disk while the first thumbnails are being read.
        if n % 256 == 255 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_and_caches_a_thumbnail() {
        let dir = std::env::temp_dir().join(format!("photoloft-thumb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("big.png");
        image::RgbImage::from_pixel(1000, 500, image::Rgb([90, 120, 200])).save(&photo).unwrap();
        let job = Job { id: 1, path: photo, mtime: 7, edits: Edits::default() };
        let cache = dir.join("cache");
        let first = thumbnail(&cache, &job).unwrap();
        assert_eq!(first.dimensions(), (THUMB, THUMB / 2));
        let key = cache_key(&job.path, 7);
        assert!(cache.join(&key[..2]).join(format!("{key}.jpg")).is_file());
        assert_eq!(thumbnail(&cache, &job).unwrap().dimensions(), (THUMB, THUMB / 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("photoloft-thumb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes `size` bytes dated `secs` after 1970.
    fn aged(path: &Path, size: usize, secs: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0; size]).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    }

    #[test]
    fn results_say_which_edits_they_were_made_for() {
        let dir = temp("edits");
        let thumbs_cache = dir.join("thumbs");
        let (queue, (tx, rx)): (Queue, _) = (Arc::default(), channel());
        let edits = Edits { rot: 1, ..Edits::default() };
        let job = Job { id: 3, path: dir.join("gone.png"), mtime: 0, edits: edits.clone() };
        queue.0.lock().unwrap().push_back(job);
        std::thread::spawn(move || worker(queue, tx, thumbs_cache, Arc::new(|| {})));
        let done = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((done.id, done.edits), (3, edits.encode()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_replaced_file_with_the_same_date_gets_a_new_key() {
        let dir = temp("key");
        let photo = dir.join("a.jpg");
        aged(&photo, 10, 1000);
        let first = cache_key(&photo, 1000);
        aged(&photo, 11, 1000);
        let bigger = cache_key(&photo, 1000);
        assert_ne!(first, bigger);
        let file = std::fs::File::options().write(true).open(&photo).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::new(1000, 500_000_000)).unwrap();
        assert_ne!(bigger, cache_key(&photo, 1000), "same second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_renamed_photo_keeps_its_cached_thumbnail() {
        let dir = temp("renamed");
        let (old, new, cache) = (dir.join("a.jpg"), dir.join("b.jpg"), dir.join("cache"));
        aged(&old, 10, 1000);
        let was = cache_key(&old, 1000);
        aged(&cache.join(&was[..2]).join(format!("{was}.jpg")), 3, 1);
        std::fs::rename(&old, &new).unwrap();
        renamed(&cache, &old, &new, 1000);
        let is = cache_key(&new, 1000);
        assert!(cache.join(&is[..2]).join(format!("{is}.jpg")).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_drops_the_oldest_cache_files_only() {
        let dir = temp("prune");
        let shard = dir.join("thumbs").join("ab");
        let (old, mid, new, other) =
            (shard.join("old.jpg"), shard.join("mid.jpg"), shard.join("new.jpg"), shard.join("keep.txt"));
        for (path, secs) in [(&old, 1), (&mid, 2), (&new, 3), (&other, 0)] {
            aged(path, 40, secs);
        }
        prune(std::slice::from_ref(&shard), &["jpg"], 120);
        assert!(old.is_file(), "within budget");
        prune(std::slice::from_ref(&shard), &["jpg"], 110); // down to 88 bytes
        assert!(!old.exists() && mid.is_file() && new.is_file() && other.is_file());

        // at most once a day
        let now = UNIX_EPOCH + Duration::from_secs(10 * DAY);
        prune_daily(&dir, now);
        assert_eq!(std::fs::read_to_string(dir.join(PRUNED)).unwrap(), (10 * DAY).to_string());
        prune_daily(&dir, now + Duration::from_secs(60));
        assert_eq!(std::fs::read_to_string(dir.join(PRUNED)).unwrap(), (10 * DAY).to_string());
        assert!(mid.is_file() && new.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
