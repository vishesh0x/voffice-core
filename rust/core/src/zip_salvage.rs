//! Reading a zip package whose list of parts is damaged.
//!
//! A zip package names its parts in a list at its end (the central directory). A cut or changed download damages that list,
//! and the zip reader then refuses the whole file. Each part also starts with a header of its own, so the parts can still be
//! read one after another from the start, as Java's `ZipInputStream` (the old Kotlin readers) did.

use std::io::{Cursor, Read};

/// The most parts, the largest part and the most bytes in all that a salvaged package may hold (as the normal readers).
const MAX_ENTRIES: usize = 20_000;
const MAX_ENTRY: u64 = 64_000_000;
const MAX_TOTAL: u64 = 256_000_000;

/// True when the list of parts is broken, or when the bytes of an XML part are: then only a part of the file was read, and a
/// save over it would throw the rest away.
pub fn is_damaged(data: &[u8]) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(data)) else { return true };
    let xml: Vec<usize> = (0..zip.len()).filter(|i| zip.name_for_index(*i).and_then(Result::ok).is_some_and(|n| n.ends_with(".xml") || n.ends_with(".rels"))).collect();
    xml.into_iter().any(|i| match zip.by_index(i) {
        // The reader compares the checksum at the end of the part.
        Ok(e) => std::io::copy(&mut e.take(MAX_ENTRY), &mut std::io::sink()).is_err(),
        Err(_) => true,
    })
}

/// The parts of a package read from their own headers, in order (a later part with the same name replaces the earlier).
/// A part whose bytes are damaged is left out; reading stops at the limits. Empty when nothing could be read.
pub fn salvage(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let le16 = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let le32 = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
    let find = |from: usize, sig: &[u8]| data.get(from..).and_then(|d| d.windows(4).position(|w| w == sig)).map(|p| p + from);
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total: u64 = 0;
    let mut pos = 0;
    while let Some(at) = find(pos, b"PK\x03\x04") {
        pos = at + 4;
        if data.len() < at + 30 {
            break;
        }
        let h = &data[at..];
        let start = at + 30 + le16(h, 26) + le16(h, 28);
        // A part written as a stream (LibreOffice does this) gives its size after its bytes, in a record that starts
        // "PK\x07\x08" and repeats the size: the first such record whose size fits marks the end of the part.
        let found = if le16(h, 6) & 8 == 0 {
            Some((le32(h, 18), le32(h, 22), le32(h, 14)))
        } else {
            let mut p = start;
            loop {
                match find(p, b"PK\x07\x08") {
                    Some(d) if data.len() >= d + 16 && le32(data, d + 8) == d - start => break Some((d - start, le32(data, d + 12), le32(data, d + 4))),
                    Some(d) => p = d + 1,
                    None => break None,
                }
            }
        };
        let Some((size, full, crc)) = found else { continue };
        let options = zip::ZipReadOptions::new()
            .override_compressed_size(size as u64)
            .override_uncompressed_size(full as u64)
            .override_crc(crc as u32);
        let mut cur = Cursor::new(&data[at..]);
        if let Ok(Some(mut entry)) = zip::read::read_zipfile_from_stream_with_options(&mut cur, options) {
            if !entry.is_dir() {
                let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
                let mut bytes = Vec::new();
                if entry.by_ref().take(MAX_ENTRY + 1).read_to_end(&mut bytes).is_ok() && bytes.len() as u64 <= MAX_ENTRY {
                    total += bytes.len() as u64;
                    if total > MAX_TOTAL {
                        break;
                    }
                    match out.iter().position(|(n, _)| *n == name) {
                        // The same part twice: the later copy wins, unless it is XML that cannot be read and the
                        // earlier copy can (slides::model::keep_later).
                        Some(k) => {
                            if crate::slides::model::keep_later(&name, &out[k].1, &bytes) {
                                out[k].1 = bytes
                            }
                        }
                        None if out.len() < MAX_ENTRIES => out.push((name, bytes)),
                        None => break,
                    }
                }
            }
        }
        pos = pos.max(start.saturating_add(size));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A package of `parts`, written with sizes before (`stream` false) or after (true, as LibreOffice writes) each part.
    pub(crate) fn package(parts: &[(&str, &[u8])], stream: bool) -> Vec<u8> {
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        if stream {
            let mut v = Vec::new();
            let mut w = zip::ZipWriter::new_stream(&mut v);
            for (n, b) in parts {
                w.start_file(*n, opt).unwrap();
                w.write_all(b).unwrap();
            }
            w.finish().unwrap();
            v
        } else {
            let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (n, b) in parts {
                w.start_file(*n, opt).unwrap();
                w.write_all(b).unwrap();
            }
            w.finish().unwrap().into_inner()
        }
    }

    /// The same package with the list of parts at its end damaged.
    pub(crate) fn damaged(mut b: Vec<u8>) -> Vec<u8> {
        let cd = b.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        b[cd + 1] = b'X';
        b
    }

    #[test]
    fn parts_are_read_from_their_own_headers() {
        for stream in [false, true] {
            let b = damaged(package(&[("a.xml", b"<a/>"), ("b/c.xml", &[7u8; 5000])], stream));
            assert!(zip::ZipArchive::new(Cursor::new(&b)).is_err() || stream);
            let got = salvage(&b);
            assert_eq!(got.len(), 2, "stream {stream}");
            assert_eq!(got[0], ("a.xml".to_string(), b"<a/>".to_vec()));
            assert_eq!(got[1].1, vec![7u8; 5000]);
        }
        assert!(salvage(b"not a zip").is_empty());
    }

    /// Each format's reader opens its file with the list of parts damaged; they said "not a package" before.
    #[test]
    fn every_format_opens_with_a_damaged_list() {
        use crate::sheet::Sheet;
        use crate::xlsx::Workbook;
        let mut sh = Sheet::named("Data");
        sh.set(0, 0, "Still here");
        let wb = Workbook { sheets: vec![sh] };
        let x = damaged(crate::xlsx::write(&wb).unwrap());
        assert_eq!(crate::xlsx::read(&x).unwrap().sheets[0].raw(0, 0), "Still here");
        let o = damaged(crate::ods::write(&wb).unwrap());
        assert_eq!(crate::ods::read(&o).unwrap().sheets[0].raw(0, 0), "Still here");

        let para = crate::doc::Para::new(crate::doc::PStyle::Body, vec![crate::doc::Run { text: "Still here".into(), ..Default::default() }]);
        let doc = crate::doc::Doc::new(vec![para], crate::doc::Looks::default_looks());
        let t = damaged(crate::doc::odt::write(&doc));
        let back = crate::doc::odt::read(&t, false).unwrap();
        assert_eq!(back.paras.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect::<String>(), "Still here");

        let deck = crate::slides::model::Deck { slides: vec![crate::slides::model::SlideM { notes: "Still here".into(), ..Default::default() }], ..Default::default() };
        let p = damaged(crate::slides::pptx::write_deck(&deck));
        assert_eq!(crate::slides::pptx::read(&p).unwrap().slides[0].notes, "Still here");
        // The damaged file reads as the whole one does.
        let good = crate::slides::odp::write_deck(&deck);
        assert_eq!(crate::slides::odp::read(&damaged(good.clone())).unwrap(), crate::slides::odp::read(&good).unwrap());
    }
}
