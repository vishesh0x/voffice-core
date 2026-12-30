//! One colour that stands in for a small picture, where only plain colours can be drawn.

/// The mean colour of a PNG file on white paper. None: another kind of picture, or a damaged one.
pub(crate) fn of(b: &[u8]) -> Option<u32> {
    if b.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (mut at, mut head, mut colors, mut clear, mut data) = (8usize, None, &[][..], &[][..], Vec::new());
    while let Some(len) = b.get(at..at + 4).map(|l| l.iter().fold(0usize, |a, v| a << 8 | usize::from(*v))) {
        let part = b.get(at + 8..at.checked_add(8)?.checked_add(len)?)?;
        match &b[at + 4..at + 8] {
            b"IHDR" => head = Some(part),
            b"PLTE" => colors = part,
            b"tRNS" => clear = part,
            b"IDAT" => data.extend_from_slice(part),
            b"IEND" => break,
            _ => {}
        }
        at += len + 12;
    }
    let head = head.filter(|h| h.len() == 13)?;
    let size = |i: usize| head[i..i + 4].iter().fold(0usize, |a, v| a << 8 | usize::from(*v));
    let (w, h, bits, kind) = (size(0), size(4), usize::from(head[8]), head[9]);
    let parts = match kind { 0 | 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => return None };
    if w == 0 || h == 0 || w > 4096 || h > 4096 || !matches!(bits, 1 | 2 | 4 | 8 | 16) || head[12] != 0 {
        return None;
    }
    let row = (w * parts * bits).div_ceil(8);
    let near = (parts * bits).div_ceil(8);
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, (row + 1) * h).ok()?;
    let (mut before, mut sum, mut n) = (vec![0u8; row], [0u64; 3], 0u64);
    for line in raw.chunks_exact(row + 1).take(h) {
        let mut now = line[1..].to_vec();
        for i in 0..row {
            let (a, c) = if i >= near { (now[i - near], before[i - near]) } else { (0, 0) };
            let up = before[i];
            let add = match line[0] {
                1 => a,
                2 => up,
                3 => ((u16::from(a) + u16::from(up)) / 2) as u8,
                4 => {
                    let p = i32::from(a) + i32::from(up) - i32::from(c);
                    let far = |v: u8| (p - i32::from(v)).abs();
                    if far(a) <= far(up) && far(a) <= far(c) { a } else if far(up) <= far(c) { up } else { c }
                }
                _ => 0,
            };
            now[i] = now[i].wrapping_add(add);
        }
        let get = |x: usize, k: usize| -> u8 {
            let i = x * parts + k;
            match bits {
                8 => now[i],
                16 => now[i * 2],
                _ => (now[i * bits / 8] >> (8 - bits - i * bits % 8)) & ((1 << bits) - 1),
            }
        };
        for x in 0..w {
            let (c, a) = match kind {
                3 => {
                    let i = usize::from(get(x, 0));
                    (colors.get(i * 3..i * 3 + 3).map_or([0; 3], |c| [c[0], c[1], c[2]]), clear.get(i).copied().unwrap_or(255))
                }
                0 | 4 => {
                    let v = if bits < 8 { (u16::from(get(x, 0)) * 255 / ((1 << bits) - 1)) as u8 } else { get(x, 0) };
                    ([v; 3], if kind == 4 { get(x, 1) } else { 255 })
                }
                _ => ([get(x, 0), get(x, 1), get(x, 2)], if kind == 6 { get(x, 3) } else { 255 }),
            };
            for (s, c) in sum.iter_mut().zip(c) {
                *s += (u64::from(c) * u64::from(a) + 255 * (255 - u64::from(a))) / 255;
            }
            n += 1;
        }
        before = now;
    }
    (n > 0).then(|| sum.iter().fold(0xFF, |o, s| o << 8 | ((s + n / 2) / n) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(kind: u8, bits: u8, w: u32, h: u32, more: &[(&[u8; 4], &[u8])], rows: &[u8]) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut put = |t: &[u8], d: &[u8]| {
            b.extend((d.len() as u32).to_be_bytes());
            b.extend(t);
            b.extend(d);
            b.extend([0; 4]);
        };
        let mut head = [w.to_be_bytes(), h.to_be_bytes()].concat();
        head.extend([bits, kind, 0, 0, 0]);
        put(b"IHDR", &head);
        more.iter().for_each(|(t, d)| put(*t, d));
        put(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(rows, 6));
        put(b"IEND", &[]);
        b
    }

    #[test]
    fn a_small_picture_has_a_mean_colour() {
        // Two rows of black and white points in one bit each.
        let p = png(3, 1, 2, 2, &[(b"PLTE", &[0, 0, 0, 255, 255, 255])], &[0, 0b0100_0000, 0, 0b1000_0000]);
        assert_eq!(of(&p), Some(0xFF80_8080));
        // Colours, the second row as a difference from the first one.
        let p = png(2, 8, 1, 2, &[], &[0, 200, 0, 0, 2, 0, 100, 0]);
        assert_eq!(of(&p), Some(0xFFC8_3200));
        // Half of the light goes through.
        assert_eq!(of(&png(6, 8, 1, 1, &[], &[0, 0, 0, 0, 0])), Some(0xFFFF_FFFF));
        assert_eq!((of(b"\x89PNG\r\n\x1a\n\0\0\0\x05IHDR"), of(b"GIF89a")), (None, None));
    }
}
