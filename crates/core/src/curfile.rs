//! Reading and writing the native `.cur` and `.ani` formats.
//!
//! Windows decodes the pixels. The parser exists to reject malformed or oversized input before it
//! reaches the system loader, and the writer turns designs into files that Windows understands.

use crate::raster::CursorImage;

pub const MAX_CURSOR_BYTES: usize = 16 * 1024 * 1024;
const MAX_FRAMES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Static,
    Animated,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Static => "cur",
            Kind::Animated => "ani",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub kind: Kind,
    /// Edge length of the largest image.
    pub size: u32,
    pub frames: usize,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Validates a cursor file and reports what it contains.
pub fn inspect(bytes: &[u8]) -> Result<Info, &'static str> {
    if bytes.len() > MAX_CURSOR_BYTES {
        return Err("The cursor file is too large");
    }
    if bytes.starts_with(b"RIFF") {
        inspect_ani(bytes)
    } else {
        let size = inspect_cur(bytes).ok_or("This is not a valid .cur or .ani file")?;
        Ok(Info { kind: Kind::Static, size, frames: 1 })
    }
}

fn inspect_cur(b: &[u8]) -> Option<u32> {
    let kind = u16_at(b, 2)?;
    let count = u16_at(b, 4)? as usize;
    // Icons (1) are accepted because animated cursors in the wild contain them as frames.
    if u16_at(b, 0)? != 0 || !(kind == 1 || kind == 2) || count == 0 || count > 256 {
        return None;
    }
    let mut largest = 0;
    for i in 0..count {
        let entry = 6 + i * 16;
        let edge = |v: u8| if v == 0 { 256 } else { v as u32 };
        let (length, offset) = (u32_at(b, entry + 8)? as usize, u32_at(b, entry + 12)? as usize);
        let data = b.get(offset..offset.checked_add(length)?)?;
        if !data.starts_with(b"\x89PNG") && !(12..=124).contains(&u32_at(data, 0)?) {
            return None;
        }
        largest = largest.max(edge(b[entry]).max(edge(b[entry + 1])));
    }
    Some(largest)
}

fn inspect_ani(b: &[u8]) -> Result<Info, &'static str> {
    const BAD: &str = "This animated cursor is damaged";
    if b.get(8..12) != Some(b"ACON") {
        return Err(BAD);
    }
    let (mut frames, mut size, mut header) = (0, 0, false);
    let mut stack = vec![(12, b.len())];
    while let Some((mut at, end)) = stack.pop() {
        while at + 8 <= end {
            let id = &b[at..at + 4];
            let length = u32_at(b, at + 4).ok_or(BAD)? as usize;
            let body = at + 8;
            let next = body.checked_add(length).ok_or(BAD)?;
            if next > end {
                // Some tools write a wrong final length, which Windows tolerates for metadata only.
                if id == b"icon" || id == b"anih" {
                    return Err(BAD);
                }
                break;
            }
            match id {
                b"LIST" if b.get(body..body + 4) == Some(b"fram") => stack.push((body + 4, next)),
                b"anih" => header = length >= 36,
                b"icon" => {
                    frames += 1;
                    size = size.max(inspect_cur(&b[body..next]).ok_or(BAD)?);
                }
                _ => {}
            }
            at = next + (length & 1);
        }
    }
    if !header || frames == 0 || frames > MAX_FRAMES {
        return Err(BAD);
    }
    Ok(Info { kind: Kind::Animated, size, frames })
}

/// Encodes one image per size into a `.cur` file, or an `.ico` file when `icon` is set.
pub fn write_cur(images: &[CursorImage], icon: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(if icon { 1u16 } else { 2 }).to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    let blobs: Vec<_> = images.iter().map(encode_dib).collect();
    for (cursor, blob) in images.iter().zip(&blobs) {
        // 256 is stored as 0.
        out.extend_from_slice(&[cursor.image.width as u8, cursor.image.height as u8, 0, 0]);
        let (a, b) = if icon { (1, 32) } else { (cursor.hotspot.0 as u16, cursor.hotspot.1 as u16) };
        out.extend_from_slice(&a.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
        out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += blob.len();
    }
    blobs.iter().for_each(|b| out.extend_from_slice(b));
    out
}

fn encode_dib(cursor: &CursorImage) -> Vec<u8> {
    let image = &cursor.image;
    let (w, h) = (image.width as usize, image.height as usize);
    let mask_stride = w.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + w * h * 4 + mask_stride * h);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32 * 2).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for row in image.pixels.chunks_exact(w * 4).rev() {
        out.extend_from_slice(row);
    }
    for y in (0..h).rev() {
        let mut row = vec![0u8; mask_stride];
        for x in (0..w).filter(|&x| image.alpha(x as u32, y as u32) == 0) {
            row[x / 8] |= 0x80 >> (x % 8);
        }
        out.extend_from_slice(&row);
    }
    out
}

/// Encodes frames into an `.ani` file. `jiffies` is the display time per frame in 1/60 s.
pub fn write_ani(frames: &[CursorImage], jiffies: u32) -> Vec<u8> {
    let mut header = Vec::new();
    for value in [36, frames.len() as u32, frames.len() as u32, 0, 0, 0, 0, jiffies, 1] {
        header.extend_from_slice(&value.to_le_bytes());
    }
    let mut list = b"fram".to_vec();
    for frame in frames {
        chunk(&mut list, b"icon", &write_cur(std::slice::from_ref(frame), false));
    }
    let mut body = b"ACON".to_vec();
    chunk(&mut body, b"anih", &header);
    chunk(&mut body, b"LIST", &list);
    let mut out = Vec::new();
    chunk(&mut out, b"RIFF", &body);
    out
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Image;

    fn cursor(size: u32) -> CursorImage {
        CursorImage { image: Image::new(size, size), hotspot: (3, 2) }
    }

    #[test]
    fn written_files_pass_inspection() {
        let cur = write_cur(&[cursor(32), cursor(48)], false);
        assert_eq!(inspect(&cur), Ok(Info { kind: Kind::Static, size: 48, frames: 1 }));
        let ani = write_ani(&[cursor(33), cursor(33), cursor(33)], 2);
        assert_eq!(inspect(&ani), Ok(Info { kind: Kind::Animated, size: 33, frames: 3 }));
    }

    #[test]
    fn truncated_input_never_panics() {
        for file in [write_cur(&[cursor(32)], false), write_ani(&[cursor(16), cursor(16)], 2)] {
            for end in (0..file.len()).step_by(7) {
                let _ = inspect(&file[..end]);
            }
            for at in 0..200.min(file.len()) {
                let mut damaged = file.clone();
                damaged[at] = 0xFF;
                let _ = inspect(&damaged);
            }
        }
        assert!(inspect(b"MZ not a cursor").is_err());
        assert!(inspect(b"").is_err());
    }
}
