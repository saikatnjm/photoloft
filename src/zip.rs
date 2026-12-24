//! Just enough of the ZIP format to read Google Takeout archives: the central directory (with
//! ZIP64, for archives over 4 GB) and stored or deflated entries, checked against their CRC.
use miniz_oxide::inflate::stream::{inflate, InflateState};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub crc: u32,
    /// When it was modified (seconds since 1970; ZIP keeps no time zone).
    pub time: i64,
    packed: u64,
    method: u16,
    flags: u16,
    /// Where its local header starts.
    offset: u64,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from(u32_at(b, i)) | u64::from(u32_at(b, i + 4)) << 32
}

fn read_at(file: &mut File, at: u64, len: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut buf = vec![0; len];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

/// Every entry in the archive (folders left out).
pub fn entries(path: &Path) -> io::Result<Vec<Entry>> {
    const BROKEN: &str = "not a complete .zip file (was the download cut short?)";
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    // The end record sits in the last 22 bytes, or earlier if the archive has a comment.
    let tail_len = len.min(22 + 65_535);
    let tail = read_at(&mut file, len - tail_len, tail_len as usize)?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..i + 4] == *b"PK\x05\x06")
        .ok_or_else(|| bad(BROKEN))?;
    let mut count = u64::from(u16_at(&tail, end + 10));
    let mut size = u64::from(u32_at(&tail, end + 12));
    let mut start = u64::from(u32_at(&tail, end + 16));
    // ZIP64: a locator just before the end record points at the real numbers.
    let end_at = len - tail_len + end as u64;
    if end_at >= 20 {
        let locator = read_at(&mut file, end_at - 20, 20)?;
        if locator[..4] == *b"PK\x06\x07" {
            let record = read_at(&mut file, u64_at(&locator, 8), 56)?;
            if record[..4] != *b"PK\x06\x06" {
                return Err(bad(BROKEN));
            }
            (count, size, start) = (u64_at(&record, 32), u64_at(&record, 40), u64_at(&record, 48));
        }
    }
    if start.checked_add(size).is_none_or(|e| e > len) {
        return Err(bad(BROKEN));
    }
    let dir = read_at(&mut file, start, size as usize)?;
    let mut out = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        if at + 46 > dir.len() || dir[at..at + 4] != *b"PK\x01\x02" {
            return Err(bad(BROKEN));
        }
        let h = &dir[at..];
        let (name_len, extra_len, note_len) = (u16_at(h, 28) as usize, u16_at(h, 30) as usize, u16_at(h, 32) as usize);
        if 46 + name_len + extra_len + note_len > h.len() {
            return Err(bad(BROKEN));
        }
        let name = String::from_utf8_lossy(&h[46..46 + name_len]).into_owned();
        let mut e = Entry {
            name,
            flags: u16_at(h, 8),
            method: u16_at(h, 10),
            time: dos_time(u16_at(h, 14), u16_at(h, 12)),
            crc: u32_at(h, 16),
            packed: u64::from(u32_at(h, 20)),
            size: u64::from(u32_at(h, 24)),
            offset: u64::from(u32_at(h, 42)),
        };
        zip64_fields(&h[46 + name_len..46 + name_len + extra_len], &mut e);
        at += 46 + name_len + extra_len + note_len;
        if !e.name.ends_with('/') {
            out.push(e);
        }
    }
    Ok(out)
}

/// The ZIP64 extra field holds, in this order, only the numbers that did not fit in 32 bits.
fn zip64_fields(mut extra: &[u8], e: &mut Entry) {
    while extra.len() >= 4 {
        let (id, n) = (u16_at(extra, 0), u16_at(extra, 2) as usize);
        let Some(mut data) = extra.get(4..4 + n) else { return };
        if id == 1 {
            for field in [&mut e.size, &mut e.packed, &mut e.offset] {
                if *field == u64::from(u32::MAX) && data.len() >= 8 {
                    *field = u64_at(data, 0);
                    data = &data[8..];
                }
            }
            return;
        }
        extra = &extra[4 + n..];
    }
}

fn dos_time(date: u16, time: u16) -> i64 {
    let (y, m, d) = (1980 + i64::from(date >> 9), i64::from((date >> 5) & 15), i64::from(date & 31));
    if m == 0 || d == 0 {
        return 0;
    }
    let secs = i64::from(time >> 11) * 3600 + i64::from((time >> 5) & 63) * 60 + i64::from(time & 31) * 2;
    crate::takeout::days_from_civil(y, m, d) * 86_400 + secs
}

/// CRC-32 (the ZIP one), fed in pieces: start with 0.
pub fn crc32(crc: u32, data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }))
    });
    !data.iter().fold(!crc, |c, &b| table[((c ^ u32::from(b)) & 255) as usize] ^ (c >> 8))
}

/// One entry's contents as a stream. Reading to the end checks the size and CRC.
pub struct EntryReader {
    from: io::Take<File>,
    /// `None` for a stored entry.
    state: Option<Box<InflateState>>,
    buf: Vec<u8>,
    at: usize,
    filled: usize,
    ended: bool,
    crc: u32,
    seen: u64,
    want_crc: u32,
    want_size: u64,
}

pub fn open(path: &Path, e: &Entry) -> io::Result<EntryReader> {
    if e.flags & 1 != 0 {
        return Err(bad("this file is password protected"));
    }
    let state = match e.method {
        0 => None,
        8 => Some(InflateState::new_boxed(DataFormat::Raw)),
        _ => return Err(bad("this file is compressed in a way Photoloft can't read")),
    };
    let mut file = File::open(path)?;
    let local = read_at(&mut file, e.offset, 30)?;
    if local[..4] != *b"PK\x03\x04" {
        return Err(bad("the .zip file is damaged"));
    }
    file.seek(SeekFrom::Current(i64::from(u16_at(&local, 26)) + i64::from(u16_at(&local, 28))))?;
    Ok(EntryReader {
        from: file.take(e.packed),
        buf: if state.is_some() { vec![0; 1 << 16] } else { Vec::new() },
        state,
        at: 0,
        filled: 0,
        ended: false,
        crc: 0,
        seen: 0,
        want_crc: e.crc,
        want_size: e.size,
    })
}

impl EntryReader {
    fn inflate_into(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let Some(state) = self.state.as_mut() else { return self.from.read(out) };
        while !self.ended {
            if self.at == self.filled {
                self.filled = self.from.read(&mut self.buf)?;
                self.at = 0;
            }
            let r = inflate(state, &self.buf[self.at..self.filled], out, MZFlush::None);
            self.at += r.bytes_consumed;
            match r.status {
                Ok(MZStatus::StreamEnd) => self.ended = true,
                // No progress is only fine while there is more input to fetch.
                Ok(_) if r.bytes_consumed > 0 || r.bytes_written > 0 => {}
                _ => return Err(bad("the .zip file is damaged")),
            }
            if r.bytes_written > 0 {
                return Ok(r.bytes_written);
            }
        }
        Ok(0)
    }
}

impl Read for EntryReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let n = self.inflate_into(out)?;
        self.crc = crc32(self.crc, &out[..n]);
        self.seen += n as u64;
        if self.seen > self.want_size || (n == 0 && (self.seen != self.want_size || self.crc != self.want_crc)) {
            return Err(bad("the .zip file is damaged"));
        }
        Ok(n)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// (name, method, packed bytes, unpacked bytes) as a ZIP file; `zip64` moves the sizes and
    /// offsets into ZIP64 records, as in an archive over 4 GB.
    pub fn build(files: &[(&str, u16, &[u8], &[u8])], zip64: bool) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        let le16 = |v: &mut Vec<u8>, n: u16| v.extend(n.to_le_bytes());
        let le32 = |v: &mut Vec<u8>, n: u32| v.extend(n.to_le_bytes());
        for &(name, method, packed, plain) in files {
            let offset = out.len() as u32;
            out.extend(b"PK\x03\x04");
            for n in [20, 0, method, 0, 0x21] {
                le16(&mut out, n);
            }
            for n in [crc32(0, plain), packed.len() as u32, plain.len() as u32] {
                le32(&mut out, n);
            }
            le16(&mut out, name.len() as u16);
            le16(&mut out, 0);
            out.extend(name.as_bytes());
            out.extend(packed);

            dir.extend(b"PK\x01\x02");
            for n in [45, 20, 0, method, 0, 0x21] {
                le16(&mut dir, n);
            }
            let fit = |n: u32| if zip64 { u32::MAX } else { n };
            for n in [crc32(0, plain), fit(packed.len() as u32), fit(plain.len() as u32)] {
                le32(&mut dir, n);
            }
            for n in [name.len() as u16, if zip64 { 28 } else { 0 }, 0, 0, 0] {
                le16(&mut dir, n);
            }
            le32(&mut dir, 0);
            le32(&mut dir, fit(offset));
            dir.extend(name.as_bytes());
            if zip64 {
                le16(&mut dir, 1);
                le16(&mut dir, 24);
                for n in [plain.len() as u64, packed.len() as u64, u64::from(offset)] {
                    dir.extend(n.to_le_bytes());
                }
            }
        }
        let (start, size, count) = (out.len(), dir.len(), files.len());
        out.extend(dir);
        if zip64 {
            let record = out.len() as u64;
            out.extend(b"PK\x06\x06");
            out.extend(44u64.to_le_bytes());
            le16(&mut out, 45);
            le16(&mut out, 45);
            le32(&mut out, 0);
            le32(&mut out, 0);
            for n in [count as u64, count as u64, size as u64, start as u64] {
                out.extend(n.to_le_bytes());
            }
            out.extend(b"PK\x06\x07");
            le32(&mut out, 0);
            out.extend(record.to_le_bytes());
            le32(&mut out, 1);
        }
        out.extend(b"PK\x05\x06");
        le32(&mut out, 0);
        le16(&mut out, if zip64 { u16::MAX } else { count as u16 });
        le16(&mut out, if zip64 { u16::MAX } else { count as u16 });
        le32(&mut out, if zip64 { u32::MAX } else { size as u32 });
        le32(&mut out, if zip64 { u32::MAX } else { start as u32 });
        le16(&mut out, 0);
        out
    }

    #[test]
    fn reads_stored_and_deflated_entries_and_notices_damage() {
        assert_eq!(crc32(0, b"123456789"), 0xcbf4_3926);
        // "hello hello hello" as a raw deflate stream.
        let packed = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00];
        let path = std::env::temp_dir().join(format!("photoloft-zip-{}.zip", std::process::id()));
        for zip64 in [false, true] {
            let files: [(&str, u16, &[u8], &[u8]); 2] = [("d/a.txt", 0, b"stored", b"stored"), ("d/b.txt", 8, &packed, b"hello hello hello")];
            let mut bytes = build(&files, zip64);
            std::fs::write(&path, &bytes).unwrap();
            let list = entries(&path).unwrap();
            assert_eq!(list.len(), 2);
            for (e, f) in list.iter().zip(files) {
                let mut got = Vec::new();
                open(&path, e).unwrap().read_to_end(&mut got).unwrap();
                assert_eq!((e.name.as_str(), got.as_slice()), (f.0, f.3));
            }
            bytes[30 + 7] ^= 1; // first byte of the first entry's data
            std::fs::write(&path, &bytes).unwrap();
            assert!(open(&path, &list[0]).unwrap().read_to_end(&mut Vec::new()).is_err());
            std::fs::write(&path, &bytes[..bytes.len() - 30]).unwrap();
            assert!(entries(&path).is_err());
        }
        let _ = std::fs::remove_file(path);
    }
}
