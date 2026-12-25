//! What a file says about its maker, removed before it leaves the machine:
//! the place a photo was taken (EXIF GPS), the camera, names, comments,
//! dates. The pictures themselves are not re-encoded.
//!
//! Every function keeps what is needed to draw the file and drops the rest.
//! A file it cannot walk to its end gives `None` and is not uploaded.

/// `bytes` of the type `extension` (`sniff`'s) without their metadata.
pub fn strip(extension: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    match extension {
        "jpg" => jpeg(bytes),
        "png" => png(bytes),
        "gif" => gif(bytes),
        "webp" => webp(bytes),
        "bmp" => bmp(bytes),
        "mp4" => mp4(bytes),
        "webm" => webm(bytes),
        _ => None,
    }
}

/// Segments kept: JFIF, the color profile, Adobe's color transform and the
/// tables and scans. EXIF, XMP, IPTC, comments and whatever follows the end
/// of the picture (a motion photo's video, a second image) go. The EXIF
/// orientation alone is written back, or phone photos would turn.
fn jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.get(..2)?.to_vec();
    let mut orientation = None;
    let mut body = Vec::with_capacity(b.len());
    let mut at = 2;
    loop {
        if *b.get(at)? != 0xFF {
            return None;
        }
        let marker = *b.get(at + 1)?;
        match marker {
            0xFF => at += 1,
            0xD9 => {
                body.extend_from_slice(&[0xFF, 0xD9]);
                break;
            }
            0x01 | 0xD0..=0xD7 => {
                body.extend_from_slice(&[0xFF, marker]);
                at += 2;
            }
            _ => {
                let len = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
                if len < 2 {
                    return None;
                }
                let segment = b.get(at..at + 2 + len)?;
                let data = &segment[4..];
                let keep = match marker {
                    0xE0 => data.starts_with(b"JFIF\0"),
                    0xE1 => {
                        orientation = orientation.or_else(|| exif_orientation(data));
                        false
                    }
                    0xE2 => data.starts_with(b"ICC_PROFILE\0"),
                    0xEE => data.starts_with(b"Adobe"),
                    0xE3..=0xEF | 0xFE => false,
                    _ => true,
                };
                if keep {
                    body.extend_from_slice(segment);
                }
                at += 2 + len;
                if marker == 0xDA {
                    // the scan's data, up to the next marker that is not one
                    // of its own (a stuffed 0xFF, a restart)
                    let start = at;
                    while !(*b.get(at)? == 0xFF && !matches!(*b.get(at + 1)?, 0x00 | 0xD0..=0xD7 | 0xFF)) {
                        at += 1;
                    }
                    body.extend_from_slice(&b[start..at]);
                }
            }
        }
    }
    if let Some(o) = orientation.filter(|o| (2..=8).contains(o)) {
        // APP1 with one IFD entry: Orientation (0x0112), SHORT
        out.extend_from_slice(b"\xFF\xE1\x00\x22Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
        out.extend_from_slice(&[0, o as u8, 0, 0, 0, 0, 0, 0]);
    }
    out.extend_from_slice(&body);
    Some(out)
}

fn exif_orientation(data: &[u8]) -> Option<u16> {
    let tiff = data.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let v: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if big { u16::from_be_bytes(v) } else { u16::from_le_bytes(v) })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let v: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) })
    };
    let ifd = u32_at(4)? as usize;
    let entries = u16_at(ifd)? as usize;
    (0..entries)
        .map(|i| ifd + 2 + 12 * i)
        .find(|&e| u16_at(e) == Some(0x0112))
        .and_then(|e| u16_at(e + 8))
}

/// Chunks that draw the picture and its colors; text, EXIF and time go.
fn png(b: &[u8]) -> Option<Vec<u8>> {
    const KEEP: [&[u8; 4]; 16] = [
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT", b"bKGD", b"pHYs", b"cICP", b"acTL",
        b"fcTL", b"fdAT",
    ];
    let mut out = b.get(..8)?.to_vec();
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
        let name: &[u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
        let chunk = b.get(at..at.checked_add(len)?.checked_add(12)?)?;
        if KEEP.contains(&name) {
            out.extend_from_slice(chunk);
        }
        if name == b"IEND" {
            return Some(out);
        }
        at += chunk.len();
    }
}

/// Comments and application blocks (XMP) go; the loop count and the color
/// profile stay.
fn gif(b: &[u8]) -> Option<Vec<u8>> {
    // past a chain of data sub-blocks and its terminator
    let blocks = |mut at: usize| -> Option<usize> {
        loop {
            let len = *b.get(at)? as usize;
            at += 1 + len;
            if len == 0 {
                return Some(at);
            }
        }
    };
    let table = |packed: u8| if packed & 0x80 != 0 { 3 * (2usize << (packed & 7)) } else { 0 };
    let mut at = 13 + table(*b.get(10)?);
    let mut out = b.get(..at)?.to_vec();
    loop {
        match *b.get(at)? {
            0x3B => {
                out.push(0x3B);
                return Some(out);
            }
            0x2C => {
                // descriptor, local color table, LZW code size, data
                let data = at + 10 + table(*b.get(at + 9)?) + 1;
                let end = blocks(data)?;
                out.extend_from_slice(b.get(at..end)?);
                at = end;
            }
            0x21 => {
                let label = *b.get(at + 1)?;
                let end = blocks(at + 2)?;
                let block = b.get(at..end)?;
                let keep = match label {
                    0xF9 | 0x01 => true,
                    0xFF => [&b"NETSCAPE2.0"[..], b"ANIMEXTS1.0", b"ICCRGBG1012"]
                        .iter()
                        .any(|app| block.get(3..14) == Some(*app)),
                    _ => false,
                };
                if keep {
                    out.extend_from_slice(block);
                }
                at = end;
            }
            _ => return None,
        }
    }
}

fn webp(b: &[u8]) -> Option<Vec<u8>> {
    let size = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
    let file = b.get(..size.checked_add(8)?)?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut at = 12;
    while at < file.len() {
        let name = file.get(at..at + 4)?;
        let len = u32::from_le_bytes(file.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let chunk = file.get(at..(at + 8).checked_add(len)?.checked_add(len & 1)?)?;
        if matches!(name, b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP") {
            let start = out.len();
            out.extend_from_slice(chunk);
            if name == b"VP8X" {
                // no EXIF (0x08) nor XMP (0x04) any more
                *out.get_mut(start + 8)? &= !0x0C;
            }
        }
        at += chunk.len();
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// A BMP has no metadata; what follows the size it declares goes.
fn bmp(b: &[u8]) -> Option<Vec<u8>> {
    let size = u32::from_le_bytes(b.get(2..6)?.try_into().ok()?) as usize;
    Some(b.get(..size).filter(|_| size >= 26).unwrap_or(b).to_vec())
}

/// Metadata boxes become empty `free` boxes and the dates zero, so that no
/// byte moves and the sample offsets stay right. A track of timed metadata
/// (the path an action camera records) lies among the pictures and cannot be
/// cleared this way: such a file is refused.
fn mp4(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.to_vec();
    mp4_boxes(&mut out, 0)?;
    Some(out)
}

fn mp4_boxes(b: &mut [u8], depth: u8) -> Option<()> {
    let mut at = 0;
    while at < b.len() {
        let short = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as u64;
        let (header, size) = match short {
            0 => (8, (b.len() - at) as u64),
            1 => (16, u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?)),
            n => (8, n),
        };
        let size = usize::try_from(size).ok().filter(|&s| s >= header)?;
        let end = at.checked_add(size).filter(|&e| e <= b.len())?;
        let name: [u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
        match &name {
            b"udta" | b"meta" | b"uuid" => {
                b[at + 4..at + 8].copy_from_slice(b"free");
                b[at + header..end].fill(0);
            }
            b"moov" | b"trak" | b"mdia" | b"moof" | b"traf" if depth < 8 => {
                mp4_boxes(&mut b[at + header..end], depth + 1)?;
            }
            b"mvhd" | b"tkhd" | b"mdhd" => {
                // creation and modification times, after version and flags
                let data = &mut b[at + header..end];
                let width = if *data.first()? == 1 { 16 } else { 8 };
                data.get_mut(4..4 + width)?.fill(0);
            }
            b"hdlr" => {
                let kind = b.get(at + header + 8..at + header + 12)?;
                if kind == b"meta" {
                    return None;
                }
            }
            _ => {}
        }
        at = end;
    }
    Some(())
}

/// Tags, attachments, the title and the date become EBML `Void` of the same
/// size.
fn webm(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.to_vec();
    let mut at = 0;
    while at < b.len() {
        let (id, id_len) = vint(b, at, false)?;
        let (size, size_len) = vint(b, at + id_len, true)?;
        let data = at + id_len + size_len;
        let unknown = size == (1u64 << (7 * size_len)) - 1;
        // Segment, Cluster and Info are walked into: their sizes may be
        // unknown in a recording, and Info holds the title and date
        if matches!(id, 0x1853_8067 | 0x1F43_B675 | 0x1549_A966) {
            at = data;
            continue;
        }
        if unknown {
            return None;
        }
        let end = data.checked_add(usize::try_from(size).ok()?).filter(|&e| e <= b.len())?;
        // Tags, Attachments, Title, DateUTC
        if matches!(id, 0x1254_C367 | 0x1941_A469 | 0x7BA9 | 0x4461) {
            void(&mut out[at..end])?;
        }
        at = end;
    }
    Some(out)
}

/// An EBML variable integer at `at`: its value (an ID keeps its marker bit)
/// and its length.
fn vint(b: &[u8], at: usize, strip_marker: bool) -> Option<(u64, usize)> {
    let first = *b.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut value = u64::from(first);
    if strip_marker {
        value &= (0xFF >> len) as u64;
    }
    for &byte in b.get(at + 1..at + len)? {
        value = (value << 8) | u64::from(byte);
    }
    Some((value, len))
}

/// Overwrites a whole element with a `Void` (0xEC) of the same length.
fn void(element: &mut [u8]) -> Option<()> {
    let total = element.len();
    element.fill(0);
    let first = element.first_mut()?;
    *first = 0xEC;
    // the size written on as many bytes as leave the sum right
    let size_len = if total >= 9 { 8 } else { 1 };
    let size = total.checked_sub(1 + size_len)? as u64;
    let marked = size | (1u64 << (7 * size_len));
    element
        .get_mut(1..1 + size_len)?
        .copy_from_slice(&marked.to_be_bytes()[8 - size_len..]);
    Some(())
}

#[cfg(test)]
#[path = "metadata_tests.rs"]
mod tests;
