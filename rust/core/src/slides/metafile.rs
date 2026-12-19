//! The bitmap inside an EMF or WMF picture. Office files from Windows often hold pictures as EMF or WMF (pasted
//! screenshots, scans, pictures from other programs); most of them are one bitmap wrapped in drawing records. The
//! screens draw PNG, JPEG, GIF, BMP and WebP only, so the largest bitmap of the metafile is taken out as a BMP (or as
//! the JPEG or PNG that the record holds). Lines, shapes and text drawn by the metafile itself are not drawn.

/// The largest bitmap in an EMF or WMF file, as a file the screens can draw; None when there is none.
pub fn embedded_bitmap(b: &[u8]) -> Option<Vec<u8>> {
    if is_emf(b) {
        emf_bitmap(b)
    } else {
        wmf_bitmap(b)
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn i32_at(b: &[u8], i: usize) -> Option<i32> {
    u32_at(b, i).map(|v| v as i32)
}

fn is_emf(b: &[u8]) -> bool {
    u32_at(b, 0) == Some(1) && b.get(40..44) == Some(b" EMF")
}

/// The pixel area of a device-independent bitmap header (0 when it cannot be read).
fn area(bmi: &[u8]) -> u64 {
    let w = i32_at(bmi, 4).unwrap_or(0).unsigned_abs() as u64;
    let h = i32_at(bmi, 8).unwrap_or(0).unsigned_abs() as u64;
    w * h
}

/// A drawable file from a bitmap header plus colours (`bmi`) and its pixels (`bits`).
fn to_file(bmi: &[u8], bits: &[u8]) -> Option<Vec<u8>> {
    let header = u32_at(bmi, 0)? as usize;
    if !(12..=124).contains(&header) || bmi.len() < header || area(bmi) == 0 || area(bmi) > 100_000_000 {
        return None;
    }
    // BI_JPEG and BI_PNG: the pixels are a whole JPEG or PNG file.
    if header >= 40 && matches!(u32_at(bmi, 16)?, 4 | 5) {
        return Some(bits.to_vec());
    }
    let size = 14 + bmi.len() + bits.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&((14 + bmi.len()) as u32).to_le_bytes());
    out.extend_from_slice(bmi);
    out.extend_from_slice(bits);
    Some(out)
}

fn emf_bitmap(b: &[u8]) -> Option<Vec<u8>> {
    let mut best: Option<(u64, Vec<u8>)> = None;
    let mut at = 0usize;
    // At most 1,000,000 records: a crafted file cannot loop.
    for _ in 0..1_000_000 {
        let (Some(kind), Some(size)) = (u32_at(b, at), u32_at(b, at + 4)) else { break };
        let size = size as usize;
        if size < 8 || at + size > b.len() {
            break;
        }
        let rec = &b[at..at + size];
        // Where the bitmap's header and pixels are, for the records that carry a bitmap.
        let offs = match kind {
            80 | 81 => Some(48), // EMR_SETDIBITSTODEVICE, EMR_STRETCHDIBITS
            76 | 77 => Some(84), // EMR_BITBLT, EMR_STRETCHBLT
            _ => None,
        };
        if let Some(o) = offs {
            let field = |i: usize| u32_at(rec, o + i).map(|v| v as usize);
            if let (Some(ob), Some(cb), Some(obits), Some(cbits)) = (field(0), field(4), field(8), field(12)) {
                if cb > 0 && ob.checked_add(cb).is_some_and(|e| e <= size) && obits.checked_add(cbits).is_some_and(|e| e <= size) {
                    let bmi = &rec[ob..ob + cb];
                    let a = area(bmi);
                    if best.as_ref().is_none_or(|(ba, _)| a > *ba) {
                        if let Some(f) = to_file(bmi, &rec[obits..obits + cbits]) {
                            best = Some((a, f));
                        }
                    }
                }
            }
        }
        if kind == 14 {
            break; // EMR_EOF
        }
        at += size;
    }
    best.map(|(_, f)| f)
}

fn wmf_bitmap(b: &[u8]) -> Option<Vec<u8>> {
    // An optional 22-byte placeable header, then the 18-byte header whose size field is in 16-bit words.
    let start = if u32_at(b, 0) == Some(0x9AC6_CDD7) { 22 } else { 0 };
    let kind = u16_at(b, start)?;
    let header_words = u16_at(b, start + 2)? as usize;
    if !matches!(kind, 1 | 2) || header_words != 9 {
        return None;
    }
    let mut at = start + 18;
    let mut best: Option<(u64, Vec<u8>)> = None;
    for _ in 0..1_000_000 {
        let (Some(words), Some(func)) = (u32_at(b, at), u16_at(b, at + 4)) else { break };
        let size = (words as usize).saturating_mul(2);
        if size < 6 || at + size > b.len() {
            break;
        }
        let rec = &b[at..at + size];
        // Where the packed bitmap (header, colours and pixels) starts in each record that carries one.
        let dib_at = match func {
            0x0F43 => Some(28), // META_STRETCHDIB
            0x0B41 => Some(26), // META_DIBSTRETCHBLT
            0x0940 => Some(22), // META_DIBBITBLT
            0x0D33 => Some(24), // META_SETDIBTODEV
            _ => None,
        };
        if let Some(d) = dib_at.filter(|d| *d + 40 <= size) {
            let dib = &rec[d..];
            if let Some(split) = packed_split(dib) {
                let a = area(dib);
                if best.as_ref().is_none_or(|(ba, _)| a > *ba) {
                    if let Some(f) = to_file(&dib[..split], &dib[split..]) {
                        best = Some((a, f));
                    }
                }
            }
        }
        if func == 0 {
            break; // META_EOF
        }
        at += size;
    }
    best.map(|(_, f)| f)
}

/// Where the pixels start in a packed bitmap: after the header, the colour masks and the colour table.
fn packed_split(dib: &[u8]) -> Option<usize> {
    let header = u32_at(dib, 0)? as usize;
    if !(40..=124).contains(&header) {
        return None;
    }
    let bits = u16_at(dib, 14)? as usize;
    let compression = u32_at(dib, 16)?;
    let used = u32_at(dib, 32)? as usize;
    let colours = if bits <= 8 { if used > 0 { used.min(256) } else { 1 << bits } } else { used.min(256) };
    let masks = if header == 40 && compression == 3 { 12 } else { 0 };
    let split = header + masks + colours * 4;
    (split <= dib.len()).then_some(split)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 2, 24-bit bitmap header and its pixels (rows of 8 bytes: 6 bytes of colour, 2 of padding).
    fn dib() -> (Vec<u8>, Vec<u8>) {
        let mut h = Vec::new();
        for v in [40u32, 2, 2] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&24u16.to_le_bytes());
        h.extend_from_slice(&[0; 24]);
        (h, vec![0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0])
    }

    pub fn emf_with_bitmap() -> Vec<u8> {
        let (bmi, bits) = dib();
        let mut head = vec![0u8; 88];
        head[0..4].copy_from_slice(&1u32.to_le_bytes());
        head[4..8].copy_from_slice(&88u32.to_le_bytes());
        head[40..44].copy_from_slice(b" EMF");
        let mut rec = vec![0u8; 80];
        let size = 80 + bmi.len() + bits.len();
        rec[0..4].copy_from_slice(&81u32.to_le_bytes());
        rec[4..8].copy_from_slice(&(size as u32).to_le_bytes());
        for (i, v) in [80u32, bmi.len() as u32, (80 + bmi.len()) as u32, bits.len() as u32].iter().enumerate() {
            rec[48 + i * 4..52 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        rec.extend_from_slice(&bmi);
        rec.extend_from_slice(&bits);
        let mut eof = vec![0u8; 20];
        eof[0..4].copy_from_slice(&14u32.to_le_bytes());
        eof[4..8].copy_from_slice(&20u32.to_le_bytes());
        [head, rec, eof].concat()
    }

    #[test]
    fn emf_bitmap_becomes_a_bmp() {
        let f = embedded_bitmap(&emf_with_bitmap()).unwrap();
        assert_eq!(crate::office_logic::picture_size(&f), Some((2, 2)));
        assert_eq!(&f[..2], b"BM");
    }

    #[test]
    fn wmf_bitmap_becomes_a_bmp() {
        let (bmi, bits) = dib();
        let mut w = vec![0u8; 18];
        w[0..2].copy_from_slice(&1u16.to_le_bytes());
        w[2..4].copy_from_slice(&9u16.to_le_bytes());
        let body = [vec![0u8; 22], bmi, bits].concat();
        let words = ((6 + body.len()) / 2) as u32;
        let mut rec = Vec::new();
        rec.extend_from_slice(&words.to_le_bytes());
        rec.extend_from_slice(&0x0F43u16.to_le_bytes());
        rec.extend_from_slice(&body);
        let eof = [3u32.to_le_bytes().to_vec(), vec![0, 0]].concat();
        let f = embedded_bitmap(&[w, rec, eof].concat()).unwrap();
        assert_eq!(crate::office_logic::picture_size(&f), Some((2, 2)));
    }

    /// Damaged metafiles: no bitmap, no panic, no endless loop.
    #[test]
    fn damaged_metafiles_give_nothing() {
        let good = emf_with_bitmap();
        assert!(embedded_bitmap(&[]).is_none());
        assert!(embedded_bitmap(&good[..100]).is_none());
        let mut zero = good.clone();
        zero[92..96].copy_from_slice(&0u32.to_le_bytes()); // record size 0
        assert!(embedded_bitmap(&zero).is_none());
        let mut far = good.clone();
        far[88 + 48..88 + 52].copy_from_slice(&u32::MAX.to_le_bytes()); // header offset past the record
        assert!(embedded_bitmap(&far).is_none());
        for i in 0..good.len() {
            let mut m = good.clone();
            m[i] ^= 0xFF;
            let _ = embedded_bitmap(&m);
        }
    }
}
