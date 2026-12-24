//! Photo details for the Info panel: pixel size, file size and the camera's EXIF basics.
//! Reads only the file's header (no full decode), so it is quick even for big photos.

use crate::{formats, raw};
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
    if formats::is_extra(path) {
        let d = formats::details(path);
        (info.format, info.width, info.height) = (d.format, d.width, d.height);
        fill(&mut info, d.meta);
        return info;
    }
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

/// Parses the TIFF block inside EXIF for the few tags we show.
fn fill_exif(info: &mut Info, d: &[u8]) {
    let d = d.strip_prefix(b"Exif\0\0").unwrap_or(d);
    let mut meta = raw::Meta::default();
    if raw::Src::new(std::io::Cursor::new(d)).and_then(|mut s| raw::tiff(&mut s, &mut meta)).is_ok() {
        fill(info, meta);
    }
}

fn fill(info: &mut Info, m: raw::Meta) {
    info.camera = match (m.make, m.model) {
        (Some(mk), Some(md)) if md.to_lowercase().starts_with(&mk.to_lowercase()) => Some(md),
        (Some(mk), Some(md)) => Some(format!("{mk} {md}")),
        (a, b) => a.or(b),
    };
    info.lens = m.lens;
    let value = |(n, d): (u32, u32)| f64::from(n) / f64::from(d);
    let f = m.f_number.map(|r| format!("f/{:.1}", value(r)).replace(".0", ""));
    let t = m.shutter.map(|r| {
        let s = value(r);
        if s >= 1.0 { format!("{s:.1} s").replace(".0 ", " ") } else { format!("1/{:.0} s", 1.0 / s) }
    });
    let iso = m.iso.map(|v| format!("ISO {v}"));
    let mm = m.focal.map(|r| format!("{:.0} mm", value(r)));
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
