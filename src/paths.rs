//! Where Photoloft keeps its own files. Photos are never moved or copied: only the index and
//! thumbnails live here. `PHOTOLOFT_HOME` puts everything in one folder (tests, screenshots).
use std::path::PathBuf;

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn home() -> PathBuf {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_else(|| PathBuf::from("."))
}

/// The library index (SQLite).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = env_dir("PHOTOLOFT_HOME") {
        return dir;
    }
    if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_else(home).join("Photoloft")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Photoloft")
    } else {
        env_dir("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share")).join("photoloft")
    }
}

/// Thumbnails: safe to delete, they are made again.
pub fn cache_dir() -> PathBuf {
    if let Some(dir) = env_dir("PHOTOLOFT_HOME") {
        return dir.join("cache");
    }
    if cfg!(windows) {
        env_dir("LOCALAPPDATA").unwrap_or_else(home).join("Photoloft").join("cache")
    } else if cfg!(target_os = "macos") {
        home().join("Library/Caches/Photoloft")
    } else {
        env_dir("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache")).join("photoloft")
    }
}

pub fn pictures_dir() -> PathBuf {
    home().join("Pictures")
}

/// Edited copies go here, like Picasa's "Export".
pub fn export_dir() -> PathBuf {
    pictures_dir().join("Photoloft Exports")
}
