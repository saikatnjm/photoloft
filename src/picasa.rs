//! Reads the `.picasa.ini` files Picasa left in photo folders, so stars, rotations, crops and
//! simple fixes made years ago come back. Photoloft only reads them; it never writes them.
use crate::edits::{clean_crop, Edits, Tone};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub star: bool,
    pub edits: Edits,
}

/// The Picasa settings of one folder, by file name (empty when there are none).
pub fn read_dir_ini(dir: &Path) -> HashMap<String, Entry> {
    for name in [".picasa.ini", "Picasa.ini", "picasa.ini"] {
        if let Ok(bytes) = std::fs::read(dir.join(name)) {
            return parse(&String::from_utf8_lossy(&bytes));
        }
    }
    HashMap::new()
}

/// Finds a file's entry; Windows file names ignore case, so a second look ignores it too.
pub fn lookup<'a>(map: &'a HashMap<String, Entry>, name: &str) -> Option<&'a Entry> {
    map.get(name).or_else(|| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
}

pub fn parse(text: &str) -> HashMap<String, Entry> {
    let mut out: HashMap<String, Entry> = HashMap::new();
    let mut section: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = Some(name.to_string());
            continue;
        }
        let (Some(name), Some((key, value))) = (section.as_ref(), line.split_once('=')) else { continue };
        let entry = out.entry(name.clone()).or_default();
        match key.trim() {
            "star" => entry.star = value.trim().eq_ignore_ascii_case("yes"),
            "rotate" => {
                let turns = value.trim().strip_prefix("rotate(").and_then(|s| s.strip_suffix(')'));
                if let Some(n) = turns.and_then(|s| s.trim().parse::<u8>().ok()) {
                    entry.edits.rot = n % 4;
                }
            }
            "filters" => apply_filters(&mut entry.edits, value),
            _ => {}
        }
    }
    out.retain(|_, e| *e != Entry::default()); // folder settings and untouched files
    out
}

/// Picasa's filter list, e.g. `crop64=1,30a00000c7e0000;enhance=1;bw=1;fill=1,0.25;`.
fn apply_filters(edits: &mut Edits, value: &str) {
    for filter in value.split(';') {
        let (name, args) = filter.split_once('=').unwrap_or((filter, ""));
        let args: Vec<&str> = args.split(',').collect();
        match name.trim() {
            "crop64" => {
                if let Some(c) = args.get(1).and_then(|h| crop64(h)) {
                    edits.crop = Some(c);
                }
            }
            "enhance" | "autolight" | "autocolor" => edits.auto = true,
            "bw" => edits.tone = Tone::Bw,
            "sepia" => edits.tone = Tone::Sepia,
            "fill" => {
                if let Some(x) = args.get(1).and_then(|s| s.trim().parse::<f32>().ok()) {
                    edits.light = x.clamp(0.0, 1.0);
                }
            }
            _ => {}
        }
    }
}

/// Picasa packs a crop into 64 bits: left, top, right, bottom as 16-bit fractions.
pub fn crop64(hex: &str) -> Option<[f32; 4]> {
    let v = u64::from_str_radix(hex.trim(), 16).ok()?;
    let part = |shift: u32| ((v >> shift) & 0xffff) as f32 / 65536.0;
    let c = [part(48), part(32), part(16), part(0)];
    (c[2] > c[0] && c[3] > c[1]).then(|| clean_crop(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[Picasa]\r\nname=Holiday\r\n[beach.jpg]\r\nstar=yes\r\nrotate=rotate(1)\r\n\
filters=enhance=1;crop64=1,40008000c000e000;\r\n[old.JPG]\r\nfilters=bw=1;fill=1,0.500000;\r\n\
[plain.jpg]\r\nbackuphash=1234\r\n";

    #[test]
    fn reads_stars_rotation_and_filters() {
        let map = parse(SAMPLE);
        let beach = lookup(&map, "beach.jpg").unwrap();
        assert!(beach.star);
        assert_eq!(beach.edits.rot, 1);
        assert!(beach.edits.auto);
        let c = beach.edits.crop.unwrap();
        assert!((c[0] - 0.25).abs() < 1e-3 && (c[1] - 0.5).abs() < 1e-3);
        assert!((c[2] - 0.75).abs() < 1e-3 && (c[3] - 0.875).abs() < 1e-3);

        let old = lookup(&map, "old.jpg").unwrap(); // case ignored
        assert_eq!(old.edits.tone, Tone::Bw);
        assert!((old.edits.light - 0.5).abs() < 1e-6);
        assert!(!old.star);

        assert!(lookup(&map, "plain.jpg").is_none());
        assert!(!map.contains_key("Picasa"));
    }

    #[test]
    fn bad_crops_are_ignored() {
        assert!(crop64("zz").is_none());
        assert!(crop64("0").is_none());
    }
}
