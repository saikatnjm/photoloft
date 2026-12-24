//! Moving photos to the system Trash, and back again for Undo. Nothing is ever deleted for good.
//!
//! - Linux and BSD: the freedesktop.org Trash (what Files, Dolphin and Nemo use), so "Restore" works there too.
//! - macOS: `~/.Trash`, or Finder for photos on other drives.
//! - Windows: the Recycle Bin.

use std::path::{Path, PathBuf};

/// Where a photo went, so Undo can put it back.
pub struct Trashed {
    pub from: PathBuf,
    /// The file inside the Trash; `None` when only the system knows (Recycle Bin, Finder).
    stored: Option<PathBuf>,
    /// The freedesktop `.trashinfo` written next to it.
    info: Option<PathBuf>,
}

impl Trashed {
    pub fn can_undo(&self) -> bool {
        self.stored.is_some()
    }

    /// Puts the photo back where it was. Refuses to overwrite a file that took its place.
    pub fn restore(&self) -> Result<(), String> {
        let Some(stored) = &self.stored else { return Err("restore it from the Trash".into()) };
        if self.from.exists() {
            return Err(format!("{} already exists", self.from.display()));
        }
        if let Some(dir) = self.from.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::rename(stored, &self.from).map_err(|e| e.to_string())?;
        if let Some(info) = &self.info {
            let _ = std::fs::remove_file(info);
        }
        Ok(())
    }
}

/// Moves one file to the Trash.
pub fn trash(path: &Path) -> Result<Trashed, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    if !path.is_file() {
        return Err(format!("{} is gone", path.display()));
    }
    imp::trash(&path)
}

/// `name.jpg`, then `name 2.jpg`, `name 3.jpg`… until `taken` says no.
#[cfg_attr(windows, allow(dead_code))] // Windows names the copy itself
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} {n}{ext}")).find(|c| !taken(c)).unwrap_or_default()
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::{free_name, Trashed};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::{Path, PathBuf};

    pub fn trash(path: &Path) -> Result<Trashed, String> {
        // Where the file really is: through a linked folder, the walk up to the drive's top would
        // otherwise follow the link's parents, not the drive's.
        let real = real_path(path)?;
        let dev = fs::symlink_metadata(&real).map_err(|e| e.to_string())?.dev();
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("no home folder")?;
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
        let home_trash = data.join("Trash");
        // The home Trash if the photo is on the same drive; otherwise `.Trash-<uid>` at the top of its drive
        // (moving across drives would mean copying whole photos).
        let same_drive = |p: &Path| fs::metadata(p).is_ok_and(|m| m.dev() == dev);
        // On another drive the spec stores the path relative to that drive's top.
        let mut top_dir = None;
        let dir = if same_drive(&data) || same_drive(&home) {
            home_trash
        } else {
            let uid = fs::metadata(&home).map_err(|e| e.to_string())?.uid();
            let top = top_of(&real, same_drive)?;
            let dir = top.join(format!(".Trash-{uid}"));
            top_dir = Some(top);
            dir
        };
        let (files, infos) = (dir.join("files"), dir.join("info"));
        for d in [&dir, &files, &infos] {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(|e| format!("can't use the Trash: {e}"))?;
        }

        let name = path.file_name().ok_or("no file name")?.to_string_lossy().into_owned();
        // Claim a name by creating its .trashinfo first, as the spec asks, so two apps never collide.
        let mut claimed = None;
        for _ in 0..50 {
            let n = free_name(&name, |c| files.join(c).exists() || infos.join(format!("{c}.trashinfo")).exists());
            let info = infos.join(format!("{n}.trashinfo"));
            if let Ok(mut f) = OpenOptions::new().write(true).create_new(true).open(&info) {
                let when = crate::library::format_unix(now_local()).replacen(':', "-", 2).replacen(' ', "T", 1);
                let shown = top_dir.as_deref().and_then(|t| real.strip_prefix(t).ok()).unwrap_or(&real);
                let body = format!("[Trash Info]\nPath={}\nDeletionDate={when}\n", encode(shown));
                f.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
                claimed = Some((files.join(&n), info));
                break;
            }
        }
        let (stored, info) = claimed.ok_or("can't name the file in the Trash")?;
        if let Err(e) = fs::rename(path, &stored) {
            let _ = fs::remove_file(&info);
            return Err(e.to_string());
        }
        Ok(Trashed { from: path.to_path_buf(), stored: Some(stored), info: Some(info) })
    }

    /// The path with its folder's links followed (the file itself is what gets moved).
    fn real_path(path: &Path) -> Result<PathBuf, String> {
        let folder = fs::canonicalize(path.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        Ok(folder.join(path.file_name().ok_or("no file name")?))
    }

    /// The highest folder above `real` that is still on its drive.
    fn top_of(real: &Path, same_drive: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
        let mut top = real.parent().ok_or("no folder")?;
        while let Some(up) = top.parent().filter(|up| same_drive(up)) {
            top = up;
        }
        Ok(top.to_path_buf())
    }

    /// The spec wants local time; `date +%z` is the one dependency-free way to know the offset.
    fn now_local() -> i64 {
        let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let off = std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                let s = s.trim();
                let sign = if s.starts_with('-') { -1 } else { 1 };
                let n: i64 = s.get(1..)?.parse().ok()?;
                Some(sign * (n / 100 * 3600 + n % 100 * 60))
            })
            .unwrap_or(0);
        utc + off
    }

    /// Percent-encodes a path the way `.trashinfo` files expect.
    fn encode(path: &Path) -> String {
        use std::os::unix::ffi::OsStrExt;
        let mut out = String::new();
        for &b in path.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn encodes_paths() {
            assert_eq!(super::encode(std::path::Path::new("/a b/ছবি.jpg")), "/a%20b/%E0%A6%9B%E0%A6%AC%E0%A6%BF.jpg");
        }

        #[test]
        fn drive_top_is_found_from_the_real_folder() {
            let root = std::env::temp_dir().join(format!("photoloft-top-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("drive/pics")).unwrap();
            std::fs::create_dir_all(root.join("home")).unwrap();
            std::os::unix::fs::symlink(root.join("drive/pics"), root.join("home/link")).unwrap();
            let drive = std::fs::canonicalize(root.join("drive")).unwrap();
            let real = super::real_path(&root.join("home/link/a.jpg")).unwrap();
            assert_eq!(real, drive.join("pics/a.jpg"));
            assert_eq!(super::top_of(&real, |p| p.starts_with(&drive)).unwrap(), drive);
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{free_name, Trashed};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    pub fn trash(path: &Path) -> Result<Trashed, String> {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("no home folder")?;
        let bin = home.join(".Trash");
        let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
        if dev(path).is_some() && dev(path) == dev(&bin) {
            let name = path.file_name().ok_or("no file name")?.to_string_lossy().into_owned();
            let stored = bin.join(free_name(&name, |c| bin.join(c).exists()));
            if std::fs::rename(path, &stored).is_ok() {
                return Ok(Trashed { from: path.to_path_buf(), stored: Some(stored), info: None });
            }
        }
        // Another drive: Finder knows that drive's Trash.
        let quoted = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("tell application \"Finder\" to delete POSIX file \"{quoted}\"");
        let ok = std::process::Command::new("osascript").args(["-e", &script]).output().is_ok_and(|o| o.status.success());
        if ok { Ok(Trashed { from: path.to_path_buf(), stored: None, info: None }) } else { Err("Finder couldn't move it to the Trash".into()) }
    }
}

#[cfg(windows)]
mod imp {
    use super::Trashed;
    use std::os::windows::process::CommandExt;
    use std::path::Path;

    /// `SHFileOperationW` with FOF_ALLOWUNDO | NOCONFIRMATION | SILENT | NOERRORUI | WANTNUKEWARNING
    /// (0x4454): if a file can't go to the Recycle Bin (bin turned off, file too big), Windows asks
    /// before destroying it. The struct layout is the 64-bit one (32-bit Windows packs it).
    const SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
$p = $env:PHOTOLOFT_TRASH
if ($p.StartsWith('\\') -or ([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($p))).DriveType -ne 'Fixed') { exit 3 }
if ([IntPtr]::Size -ne 8) { exit 1 }
Add-Type -TypeDefinition '
using System;
using System.Runtime.InteropServices;
public static class PhotoloftBin {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SHFILEOPSTRUCT {
        public IntPtr hwnd;
        public uint wFunc;
        public IntPtr pFrom;
        public IntPtr pTo;
        public ushort fFlags;
        [MarshalAs(UnmanagedType.Bool)] public bool fAnyOperationsAborted;
        public IntPtr hNameMappings;
        public string lpszProgressTitle;
    }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SHFileOperationW(ref SHFILEOPSTRUCT op);
    public static bool Send(string path) {
        SHFILEOPSTRUCT op = new SHFILEOPSTRUCT();
        op.wFunc = 3;
        op.fFlags = 0x4454;
        op.pFrom = Marshal.StringToHGlobalUni(path + "\0");
        try { return SHFileOperationW(ref op) == 0 && !op.fAnyOperationsAborted; }
        finally { Marshal.FreeHGlobal(op.pFrom); }
    }
}
'
if (-not [PhotoloftBin]::Send($p)) { exit 2 }"#;

    pub fn trash(path: &Path) -> Result<Trashed, String> {
        const NO_WINDOW: u32 = 0x0800_0000;
        // Network and removable drives have no Recycle Bin: refuse outright rather than offer to destroy.
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("PHOTOLOFT_TRASH", path)
            .creation_flags(NO_WINDOW)
            .output()
            .map(|o| o.status.code());
        if let Ok(Some(3)) = status {
            return Err("this drive has no Recycle Bin, so Photoloft won't delete from it".into());
        }
        if matches!(status, Ok(Some(0))) && !path.exists() {
            Ok(Trashed { from: path.to_path_buf(), stored: None, info: None })
        } else {
            Err("Not moved to the Recycle Bin".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_names() {
        assert_eq!(free_name("a.jpg", |_| false), "a.jpg");
        assert_eq!(free_name("a.jpg", |c| c == "a.jpg" || c == "a 2.jpg"), "a 3.jpg");
        assert_eq!(free_name(".hidden", |c| c == ".hidden"), ".hidden 2");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn trash_and_restore() {
        let root = std::env::temp_dir().join(format!("photoloft-trash-{}", std::process::id()));
        let photo = root.join("pics/a b.jpg");
        std::fs::create_dir_all(photo.parent().unwrap()).unwrap();
        std::fs::write(&photo, b"jpeg").unwrap();
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        let t = trash(&photo).unwrap();
        assert!(!photo.exists() && t.can_undo());
        let info = std::fs::read_to_string(root.join("data/Trash/info/a b.jpg.trashinfo")).unwrap();
        assert!(info.contains("Path=") && info.contains("a%20b.jpg") && info.contains("DeletionDate="));
        t.restore().unwrap();
        assert_eq!(std::fs::read(&photo).unwrap(), b"jpeg");
        assert!(!root.join("data/Trash/info/a b.jpg.trashinfo").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
