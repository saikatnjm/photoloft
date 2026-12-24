//! "Photoloft 0.3.0 is available". At most once a day Photoloft asks GitHub which release is the
//! latest: one HEAD request through the system's own `curl`, so the app carries no network code.
//! Nothing about the person's photos is sent, any failure is ignored, and Settings turns it off.
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

const LATEST: &str = "https://github.com/saikatnjm/photoloft/releases/latest";
pub const INSTALL_PAGE: &str = "https://photoloft.pages.dev/install.html";
const DAY: i64 = 24 * 60 * 60;

/// "v1.2.3" or "1.2.3". Anything else, pre-releases included, is None.
fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.strip_prefix('v').unwrap_or(v);
    let mut parts = v.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse::<u64>().ok()).flatten());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Is `version` a newer release than `current`?
pub fn newer(version: &str, current: &str) -> bool {
    matches!((parse(version), parse(current)), (Some(a), Some(b)) if a > b)
}

/// The version in GitHub's answer to /releases/latest: `location: …/releases/tag/v0.3.0`.
fn version_from_headers(headers: &str) -> Option<String> {
    let location = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case("location").then(|| value.trim())
    })?;
    let tag = location.rsplit_once("/releases/tag/")?.1;
    parse(tag)?;
    Some(tag.trim_start_matches('v').to_owned())
}

/// A day has passed since the last look (or the clock was set back).
pub fn due(now: i64, last: i64) -> bool {
    now < last || now - last >= DAY
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn latest() -> Option<String> {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    c.args(["-sI", "--max-time", "10", LATEST]).stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let out = c.output().ok()?;
    version_from_headers(&String::from_utf8_lossy(&out.stdout))
}

/// Looks on a thread; `done` wakes the window once the answer (if any) is in the channel.
pub fn check(done: impl FnOnce() + Send + 'static) -> Receiver<Option<String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(latest());
        done();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.2.10", "0.2.9"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
        assert!(!newer("9.0.0-rc1", "0.2.0"));
        assert!(!newer("9.0", "0.2.0"));
        assert!(!newer("9.0.0.1", "0.2.0"));
        assert!(!newer("+9.0.0", "0.2.0"));
    }

    #[test]
    fn reads_the_latest_tag() {
        let headers = |to: &str| format!("HTTP/2 302 \r\ndate: x\r\nLocation: https://github.com/saikatnjm/photoloft/releases{to}\r\n\r\n");
        assert_eq!(version_from_headers(&headers("/tag/v0.3.0")), Some("0.3.0".into()));
        assert_eq!(version_from_headers(&headers("/tag/v0.3.0-beta.1")), None);
        assert_eq!(version_from_headers(&headers("")), None);
        assert_eq!(version_from_headers("HTTP/2 404\r\n"), None);
        assert_eq!(version_from_headers(""), None);
    }

    #[test]
    fn once_a_day() {
        assert!(due(1_000_000, 0));
        assert!(!due(1_000_000, 1_000_000 - DAY + 1));
        assert!(due(1_000_000, 1_000_000 - DAY));
        assert!(due(1_000_000, 2_000_000));
    }
}
