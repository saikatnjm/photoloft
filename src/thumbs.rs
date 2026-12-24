//! Thumbnails: a few worker threads make them, newest request first (what is on screen now),
//! and keep a small JPEG of each in the cache, so the second visit is instant.
use crate::edits::Edits;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// Longest side of a cached thumbnail, in pixels (sharp up to ~280-point cells on HiDPI).
pub const THUMB: u32 = 320;
/// Requests scrolled past long ago are dropped; the grid asks again if they come back.
const MAX_QUEUE: usize = 600;

pub struct Job {
    pub id: i64,
    pub path: PathBuf,
    pub mtime: i64,
    pub edits: Edits,
}

pub struct Done {
    pub id: i64,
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
        if tx.send(Done { id: job.id, image }).is_err() {
            return; // the window has closed
        }
        notify();
    }
}

/// FNV-1a: a stable name for a cached thumbnail (the path and the file's date).
fn cache_key(path: &Path, mtime: i64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes().iter().chain(mtime.to_le_bytes().iter()) {
        h ^= *b as u64;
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

fn thumbnail(cache: &Path, job: &Job) -> image::ImageResult<RgbaImage> {
    let key = cache_key(&job.path, job.mtime);
    let file = cache.join(&key[..2]).join(format!("{key}.jpg"));
    if let Ok(img) = image::open(&file) {
        return Ok(img.to_rgba8());
    }
    let img = load_oriented(&job.path)?.thumbnail(THUMB, THUMB);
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

/// Decodes a picture the right way up (cameras store "rotate me" in EXIF).
pub fn load_oriented(path: &Path) -> image::ImageResult<DynamicImage> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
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
}
