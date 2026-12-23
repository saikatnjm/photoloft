//! Photo details for the Info panel: pixel size, file size and the camera's EXIF basics.
//! Reads only the file's header (no full decode), so it is quick even for big photos.

use image::{ImageDecoder, ImageReader};
use std::path::Path;

#[derive(Clone, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub format: String,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// "f/2.8 · 1/250 s · ISO 200 · 35 mm", whatever the camera wrote.
    pub exposure: Option<String>,
}

pub fn read(path: &Path) -> Info {
    let mut info = Info { bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0), ..Default::default() };
    let Ok(reader) = ImageReader::open(path).and_then(|r| r.with_guessed_format()) else { return info };
    info.format = reader.format().map(|f| format!("{f:?}").to_uppercase()).unwrap_or_default();
    if let Ok(mut dec) = reader.into_decoder() {
        (info.width, info.height) = dec.dimensions();
        if let Ok(Some(exif)) = dec.exif_metadata() {
            fill_exif(&mut info, &exif);
        }
        // Some orientations turn the photo on its side.
        use image::metadata::Orientation as O;
        if dec.orientation().is_ok_and(|o| matches!(o, O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH)) {
            std::mem::swap(&mut info.width, &mut info.height);
        }
    }
    info
}

/// Human file size: "3.4 MB".
pub fn pretty_bytes(n: u64) -> String {
    match n {
        0..1_000 => format!("{n} B"),
        1_000..1_000_000 => format!("{:.0} KB", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}

/// Parses the TIFF block inside EXIF (IFD0 and the Exif sub-IFD) for the few tags we show.
fn fill_exif(info: &mut Info, d: &[u8]) {
    let d = d.strip_prefix(b"Exif\0\0").unwrap_or(d);
    if d.len() < 8 {
        return;
    }
    let le = &d[..2] == b"II";
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |o: usize| {
        d.get(o..o + 4).map(|b| {
            let a = [b[0], b[1], b[2], b[3]];
            if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
        })
    };
    // (tag, type, count, value-or-offset position)
    let entries = |ifd: usize| -> Vec<(u16, u16, u32, usize)> {
        let n = u16_at(ifd).unwrap_or(0) as usize;
        (0..n.min(200))
            .filter_map(|i| {
                let e = ifd + 2 + i * 12;
                Some((u16_at(e)?, u16_at(e + 2)?, u32_at(e + 4)?, e + 8))
            })
            .collect()
    };
    let size_of = |ty: u16| match ty {
        3 => 2,
        4 | 9 => 4,
        5 | 10 => 8,
        _ => 1,
    };
    let data_at = |ty: u16, count: u32, pos: usize| -> Option<usize> {
        if size_of(ty) * count as usize <= 4 { Some(pos) } else { u32_at(pos).map(|o| o as usize) }
    };
    let text = |ty: u16, count: u32, pos: usize| -> Option<String> {
        let o = data_at(ty, count, pos)?;
        let s = String::from_utf8_lossy(d.get(o..o + count as usize)?).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
        (!s.is_empty()).then_some(s)
    };
    let ratio = |ty: u16, count: u32, pos: usize| -> Option<(u32, u32)> {
        let o = data_at(ty, count, pos)?;
        let (n, dd) = (u32_at(o)?, u32_at(o + 4)?);
        (dd != 0).then_some((n, dd))
    };
    let short = |ty: u16, pos: usize| -> Option<u32> { if ty == 3 { u16_at(pos).map(u32::from) } else { u32_at(pos) } };

    let Some(ifd0) = u32_at(4).map(|o| o as usize) else { return };
    let (mut make, mut model, mut sub) = (None, None, None);
    for (tag, ty, count, pos) in entries(ifd0) {
        match tag {
            0x010f => make = text(ty, count, pos),
            0x0110 => model = text(ty, count, pos),
            0x8769 => sub = u32_at(pos).map(|o| o as usize),
            _ => {}
        }
    }
    info.camera = match (make, model) {
        (Some(mk), Some(md)) if md.to_lowercase().starts_with(&mk.to_lowercase()) => Some(md),
        (Some(mk), Some(md)) => Some(format!("{mk} {md}")),
        (a, b) => a.or(b),
    };
    let Some(sub) = sub else { return };
    let (mut f, mut t, mut iso, mut mm) = (None, None, None, None);
    for (tag, ty, count, pos) in entries(sub) {
        match tag {
            0x829d => f = ratio(ty, count, pos).map(|(n, d)| format!("f/{:.1}", n as f64 / d as f64).replace(".0", "")),
            0x829a => {
                t = ratio(ty, count, pos).map(|(n, d)| {
                    let s = n as f64 / d as f64;
                    if s >= 1.0 { format!("{s:.1} s").replace(".0 ", " ") } else { format!("1/{:.0} s", 1.0 / s) }
                })
            }
            0x8827 => iso = short(ty, pos).map(|v| format!("ISO {v}")),
            0x920a => mm = ratio(ty, count, pos).map(|(n, d)| format!("{:.0} mm", n as f64 / d as f64)),
            0xa434 => info.lens = text(ty, count, pos),
            _ => {}
        }
    }
    let parts: Vec<String> = [f, t, iso, mm].into_iter().flatten().collect();
    info.exposure = (!parts.is_empty()).then(|| parts.join(" · "));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_camera_and_exposure() {
        // Little-endian TIFF: IFD0 has Make, Model and the Exif pointer; the sub-IFD has f-number and ISO.
        let mut d = b"II*\0".to_vec();
        d.extend(8u32.to_le_bytes());
        let ifd0 = |d: &mut Vec<u8>, tag: u16, ty: u16, count: u32, val: u32| {
            d.extend(tag.to_le_bytes());
            d.extend(ty.to_le_bytes());
            d.extend(count.to_le_bytes());
            d.extend(val.to_le_bytes());
        };
        d.extend(3u16.to_le_bytes());
        // strings live after IFD0 (8 + 2 + 36 + 4 = 50) and the sub-IFD at 70
        ifd0(&mut d, 0x010f, 2, 6, 50);
        ifd0(&mut d, 0x0110, 2, 8, 56);
        ifd0(&mut d, 0x8769, 4, 1, 70);
        d.extend(0u32.to_le_bytes());
        d.extend(b"Canon\0");
        d.extend(b"EOS R6\0\0");
        d.resize(70, 0);
        d.extend(2u16.to_le_bytes());
        ifd0(&mut d, 0x829d, 5, 1, 100);
        ifd0(&mut d, 0x8827, 3, 1, 400);
        d.extend(0u32.to_le_bytes());
        d.resize(100, 0);
        d.extend(28u32.to_le_bytes());
        d.extend(10u32.to_le_bytes());
        let mut info = Info::default();
        fill_exif(&mut info, &d);
        assert_eq!(info.camera.as_deref(), Some("Canon EOS R6"));
        assert_eq!(info.exposure.as_deref(), Some("f/2.8 · ISO 400"));
        assert_eq!(pretty_bytes(3_400_000), "3.4 MB");
    }
}
