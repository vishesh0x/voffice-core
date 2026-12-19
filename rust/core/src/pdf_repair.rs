//! Help for damaged PDF files.
//!
//! - [`fix_numbers`]: lopdf drops a whole object when its dictionary holds a number that PDF does not allow but other
//!   readers accept, such as `1.5e2`, `--792` or an integer with more than 19 digits. A page or annotation then
//!   disappears from every tool, while PDFium (the page renderer on Android) still shows it. The fix rewrites each such
//!   number in place with a number of the same length, so all byte offsets (the xref table) stay correct.
//! - [`repair`]: a clean copy of a file that PDFium refuses: the page tree is made again from the pages that really
//!   exist (no loops, no repeated pages, no kids that are not pages) and every page gets a usable MediaBox.

use lopdf::{dictionary, Document, Object, ObjectId};
use std::collections::BTreeSet;

fn is_white(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

fn is_delim(c: u8) -> bool {
    matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// True when lopdf reads `t` as one number: `[+-]?digits` that fits an i64, or `[+-]?(digits.digits*|.digits)` followed
/// only by digits and minus signs.
fn lopdf_number(t: &[u8]) -> bool {
    let s = match t.first() {
        Some(b'+') | Some(b'-') => &t[1..],
        _ => t,
    };
    if s.is_empty() {
        return false;
    }
    if s.iter().all(u8::is_ascii_digit) {
        let digits = s.iter().skip_while(|&&c| c == b'0').count();
        return digits < 19 || (digits == 19 && std::str::from_utf8(s).ok().and_then(|v| v.parse::<i64>().ok()).is_some());
    }
    let Some(dot) = s.iter().position(|&c| c == b'.') else { return false };
    let (int, rest) = (&s[..dot], &s[dot + 1..]);
    int.iter().all(u8::is_ascii_digit) && (!int.is_empty() || rest.first().is_some_and(u8::is_ascii_digit)) && rest.iter().all(|&c| c.is_ascii_digit() || c == b'-')
}

/// The value other readers give a number-like token: extra signs are dropped, an exponent is used, junk after the
/// number is ignored.
fn lenient_value(t: &[u8]) -> f64 {
    let mut neg = false;
    let mut i = 0;
    while i < t.len() && (t[i] == b'+' || t[i] == b'-') {
        neg ^= t[i] == b'-';
        i += 1;
    }
    let mut j = i;
    while j < t.len() && (t[j].is_ascii_digit() || t[j] == b'.') {
        j += 1;
    }
    let mut end = j;
    if j < t.len() && (t[j] == b'e' || t[j] == b'E') {
        let mut k = j + 1;
        if k < t.len() && (t[k] == b'+' || t[k] == b'-') {
            k += 1;
        }
        let start = k;
        while k < t.len() && t[k].is_ascii_digit() {
            k += 1;
        }
        if k > start {
            end = k;
        }
    }
    let v: f64 = std::str::from_utf8(&t[i..end]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let v = if v.is_finite() { v } else { f64::MAX };
    if neg { -v } else { v }
}

/// `v` written in at most `width` characters (clamped to the largest number that fits), padded with spaces.
fn fit_number(v: f64, width: usize) -> Vec<u8> {
    let neg = v < 0.0;
    let room = width - usize::from(neg);
    let max = if room >= 10 { 2_147_483_647.0 } else { 10f64.powi(room as i32) - 1.0 };
    let a = v.abs().min(max);
    let mut s = if a.fract() == 0.0 || room < 3 {
        format!("{}", a.round() as i64)
    } else {
        let int = format!("{}", a.trunc() as i64);
        let places = room.saturating_sub(int.len() + 1).min(6);
        if places == 0 { int } else { format!("{a:.places$}") }
    };
    if s.len() > room {
        s.truncate(room);
    }
    if neg && s.trim_start_matches(['0', '.']).is_empty() {
        // "-0" is fine, but keep it simple.
    }
    let mut out = Vec::with_capacity(width);
    if neg {
        out.push(b'-');
    }
    out.extend_from_slice(s.as_bytes());
    out.resize(width, b' ');
    out
}

/// How deep arrays may nest before they are opened up (lopdf's own limit is 100 for arrays and dictionaries together).
const MAX_DEPTH: usize = 64;

/// Rewrites, in place and with the same length, each number that lopdf cannot read, and opens up arrays nested deeper
/// than [`MAX_DEPTH`] (their brackets become spaces), outside strings, names, comments and stream data. Without this,
/// lopdf drops the whole object. Returns None when nothing had to change.
pub fn fix_numbers(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;
    // For each open array or dictionary: true for an array that is opened up (too deep for lopdf).
    let mut stack: Vec<bool> = Vec::new();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        if is_white(c) {
            i += 1;
        } else if c == b'%' {
            while i < n && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
        } else if c == b'(' {
            let mut depth = 0usize;
            while i < n {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        } else if c == b'<' && bytes.get(i + 1) == Some(&b'<') {
            stack.push(false);
            i += 2;
        } else if c == b'>' && bytes.get(i + 1) == Some(&b'>') {
            stack.pop();
            i += 2;
        } else if c == b'[' || c == b']' {
            // lopdf gives up on an object nested deeper than 100 levels (arrays and dictionaries together), and the
            // whole object is lost. Arrays below level MAX_DEPTH are opened up into the array that holds them.
            let blank = if c == b'[' {
                let deep = stack.len() >= MAX_DEPTH;
                stack.push(deep);
                deep
            } else {
                stack.pop().unwrap_or(false)
            };
            if blank {
                out.get_or_insert_with(|| bytes.to_vec())[i] = b' ';
            }
            i += 1;
        } else if c == b'<' {
            while i < n && bytes[i] != b'>' {
                i += 1;
            }
            i += 1;
        } else if is_delim(c) && c != b'/' {
            i += 1;
        } else {
            // A name or a regular token.
            let name = c == b'/';
            let start = if name { i + 1 } else { i };
            let mut j = start;
            while j < n && !is_white(bytes[j]) && !is_delim(bytes[j]) {
                j += 1;
            }
            let t = &bytes[start..j];
            if !name {
                if t == b"endobj" || t == b"obj" {
                    stack.clear();
                }
                if t == b"stream" {
                    // Skip the stream data up to its endstream keyword.
                    match bytes[j..].windows(9).position(|w| w == b"endstream") {
                        Some(p) => j += p + 9,
                        None => j = n,
                    }
                } else if !t.is_empty() && (t[0].is_ascii_digit() || matches!(t[0], b'+' | b'-' | b'.')) && t.iter().any(u8::is_ascii_digit) && !lopdf_number(t) {
                    let fixed = fit_number(lenient_value(t), t.len());
                    out.get_or_insert_with(|| bytes.to_vec())[start..j].copy_from_slice(&fixed);
                }
            }
            i = j.max(i + 1);
        }
    }
    out
}

/// Object numbers of the `N G obj` headers in the raw file (top level only; objects in object streams are not seen).
fn header_ids(bytes: &[u8]) -> BTreeSet<ObjectId> {
    let mut ids = BTreeSet::new();
    let mut from = 0;
    while let Some(p) = bytes[from..].windows(4).position(|w| w == b" obj") {
        let at = from + p;
        from = at + 4;
        // Read "num gen" before " obj".
        let mut k = at;
        let mut nums = [0u64; 2];
        let mut ok = true;
        for slot in (0..2).rev() {
            let end = k;
            while k > 0 && bytes[k - 1].is_ascii_digit() {
                k -= 1;
            }
            if k == end || end - k > 10 {
                ok = false;
                break;
            }
            nums[slot] = std::str::from_utf8(&bytes[k..end]).ok().and_then(|s| s.parse().ok()).unwrap_or(u64::MAX);
            if slot == 1 {
                if k == 0 || bytes[k - 1] != b' ' {
                    ok = false;
                    break;
                }
                k -= 1;
            }
        }
        if ok && nums[0] <= u32::MAX as u64 && nums[1] <= u16::MAX as u64 {
            ids.insert((nums[0] as u32, nums[1] as u16));
        }
    }
    ids
}

/// True when the file has object headers that lopdf did not load (it could not read them).
pub(crate) fn lost_objects(bytes: &[u8], doc: &Document) -> bool {
    let have: BTreeSet<u32> = doc.objects.keys().map(|id| id.0).collect();
    header_ids(bytes).iter().any(|id| !have.contains(&id.0))
}

/// True when /Encrypt is set but does not point at an encryption dictionary (a broken entry, not real protection).
pub(crate) fn broken_encrypt(doc: &Document) -> bool {
    match doc.trailer.get(b"Encrypt") {
        Ok(Object::Reference(id)) => !matches!(doc.objects.get(id), Some(Object::Dictionary(d)) if d.has(b"Filter")),
        Ok(Object::Dictionary(d)) => !d.has(b"Filter"),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The bytes with every `/Encrypt` key renamed, for a file whose /Encrypt entry is broken.
pub(crate) fn drop_encrypt(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let mut from = 0;
    while let Some(p) = out[from..].windows(8).position(|w| w == b"/Encrypt") {
        let at = from + p;
        let next = out.get(at + 8).copied().unwrap_or(b' ');
        if is_white(next) || is_delim(next) {
            out[at + 7] = b'_';
        }
        from = at + 8;
    }
    out
}

fn is_page(doc: &Document, id: ObjectId) -> bool {
    matches!(doc.objects.get(&id), Some(Object::Dictionary(d)) if d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Page"))
}

/// The pages in reading order: the page tree walked once (no loops, each page once, only real page dictionaries); when
/// that finds none, every page dictionary in the file in object order.
pub(crate) fn real_pages(doc: &Document) -> Vec<ObjectId> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let root = doc.trailer.get(b"Root").ok().and_then(|o| o.as_reference().ok());
    let pages = root.and_then(|r| doc.get_dictionary(r).ok()).and_then(|c| c.get(b"Pages").ok()).and_then(|p| p.as_reference().ok());
    let mut stack: Vec<ObjectId> = pages.into_iter().collect();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) || seen.len() > 1_000_000 {
            continue;
        }
        let Some(Object::Dictionary(d)) = doc.objects.get(&id) else { continue };
        let kind = d.get(b"Type").ok().and_then(|t| t.as_name().ok());
        if kind == Some(b"Page") || (kind.is_none() && !d.has(b"Kids") && d.has(b"Contents")) {
            out.push(id);
            continue;
        }
        let kids: Vec<ObjectId> = match d.get(b"Kids") {
            Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            Ok(Object::Reference(r)) => match doc.objects.get(r) {
                Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
                _ => vec![*r],
            },
            _ => vec![],
        };
        stack.extend(kids.into_iter().rev());
    }
    if out.is_empty() {
        out = doc.objects.keys().copied().filter(|id| is_page(doc, *id)).collect();
    }
    out
}

fn valid_box(o: Option<&Object>, doc: &Document) -> Option<Vec<f32>> {
    let a = match o.map(|o| crate::pdf::deref(doc, o)) {
        Some(Object::Array(a)) => a,
        _ => return None,
    };
    let v: Vec<f32> = a.iter().filter_map(|o| match crate::pdf::deref(doc, o) {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    }).collect();
    if v.len() != 4 || v.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let (w, h) = ((v[2] - v[0]).abs(), (v[3] - v[1]).abs());
    (w >= 1.0 && h >= 1.0 && w <= 200_000.0 && h <= 200_000.0).then(|| vec![v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

/// True when lopdf's page list is not a clean list of pages: empty while page objects exist, a page listed twice (a
/// loop in the tree), or an entry that is missing or is not a dictionary.
pub(crate) fn page_tree_broken(doc: &Document) -> bool {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut seen = BTreeSet::new();
    if pages.is_empty() {
        return doc.objects.keys().any(|id| is_page(doc, *id));
    }
    pages.iter().any(|id| !seen.insert(*id) || !matches!(doc.objects.get(id), Some(Object::Dictionary(_))))
}

/// Makes the page tree again from [`real_pages`]: one /Pages node, each page once, inherited entries copied into each
/// page, a usable MediaBox (Letter when it has none), a CropBox that stays on the page and a /Rotate of 0, 90, 180 or
/// 270. A catalog is added when /Root is missing or is not a dictionary. Returns the number of pages.
pub(crate) fn rebuild_page_tree(doc: &mut Document) -> usize {
    let pages = real_pages(doc);
    if pages.is_empty() {
        return 0;
    }
    let pages_id = doc.new_object_id();
    let mut kids: Vec<ObjectId> = Vec::with_capacity(pages.len());
    for id in &pages {
        let mut page = crate::pdf::flat_page(doc, *id).unwrap_or_default();
        let media = valid_box(page.get(b"MediaBox").ok(), doc).unwrap_or_else(|| vec![0.0, 0.0, 612.0, 792.0]);
        page.set("MediaBox", Object::Array(media.iter().map(|&v| Object::Real(v as f64)).collect()));
        match valid_box(page.get(b"CropBox").ok(), doc) {
            Some(c) if c[0] < media[2] && c[2] > media[0] && c[1] < media[3] && c[3] > media[1] => {
                let c = [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])];
                page.set("CropBox", Object::Array(c.iter().map(|&v| Object::Real(v as f64)).collect()));
            }
            _ => {
                page.remove(b"CropBox");
            }
        }
        let rot = crate::pdf::rotation_of(doc, &page).rem_euclid(360) / 90 * 90;
        page.set("Rotate", Object::Integer(rot));
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(pages_id));
        // A page listed twice gets its own copy, so the tree never holds one object twice.
        let target = if kids.contains(id) {
            doc.add_object(Object::Dictionary(page))
        } else {
            doc.objects.insert(*id, Object::Dictionary(page));
            *id
        };
        kids.push(target);
    }
    let count = kids.len();
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids.iter().map(|k| Object::Reference(*k)).collect::<Vec<_>>(), "Count" => count as i64 }));
    let root = doc.trailer.get(b"Root").ok().and_then(|o| o.as_reference().ok()).filter(|r| matches!(doc.objects.get(r), Some(Object::Dictionary(_))));
    let root = match root {
        Some(r) => r,
        None => {
            let r = doc.add_object(dictionary! { "Type" => "Catalog" });
            doc.trailer.set("Root", Object::Reference(r));
            r
        }
    };
    if let Some(Object::Dictionary(cat)) = doc.objects.get_mut(&root) {
        cat.set("Type", Object::Name(b"Catalog".to_vec()));
        cat.set("Pages", Object::Reference(pages_id));
    }
    count
}

/// A clean copy that PDFium can open (see [`rebuild_page_tree`]). The app opens it when Android's renderer refuses a
/// file or its first page.
pub fn repair(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = crate::pdf::load(bytes)?;
    if rebuild_page_tree(&mut doc) == 0 {
        return Err("Voffice found no pages in this damaged file".into());
    }
    crate::pdf::save(doc)
}

/// PDFDocEncoding bytes 0x80 to 0xA0 (the other bytes from 0x20 are Latin-1; 0x9F and 0xAD are not used).
const PDFDOC_HIGH: [u32; 33] = [
    0x2022, 0x2020, 0x2021, 0x2026, 0x2014, 0x2013, 0x0192, 0x2044, 0x2039, 0x203A, 0x2212, 0x2030, 0x201E, 0x201C, 0x201D, 0x2018,
    0x2019, 0x201A, 0x2122, 0xFB01, 0xFB02, 0x0141, 0x0152, 0x0160, 0x0178, 0x017D, 0x0131, 0x0142, 0x0153, 0x0161, 0x017E, 0, 0x20AC,
];

/// The text whose PDFDocEncoding is exactly `bytes`, so that a password given as raw bytes can pass through an API that
/// takes text. None when a byte has no PDFDocEncoding character.
pub(crate) fn pdfdoc_twin(bytes: &[u8]) -> Option<String> {
    bytes.iter().map(|&b| match b {
        b'\t' | b'\n' | b'\r' | 0x20..=0x7E => Some(b as char),
        0x80..=0xA0 => char::from_u32(PDFDOC_HIGH[(b - 0x80) as usize]).filter(|&c| c != '\0'),
        0xAD => None,
        0xA1..=0xFF => Some(b as char),
        _ => None,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lopdf_reads_stay() {
        for t in [&b"0"[..], b"-12", b"+3", b"1.5", b".5", b"-.25", b"4.", b"0.00-4142502", b"9223372036854775807"] {
            assert!(lopdf_number(t), "{}", String::from_utf8_lossy(t));
        }
        for t in [&b"1e39"[..], b"1.5e2", b"--792", b"99999999999999999999999", b"1E-4", b"9223372036854775808"] {
            assert!(!lopdf_number(t), "{}", String::from_utf8_lossy(t));
        }
    }

    #[test]
    fn fixed_numbers_keep_their_length_and_value() {
        assert_eq!(fit_number(lenient_value(b"1.5e2"), 5), b"150  ");
        assert_eq!(fit_number(lenient_value(b"--792"), 5), b"792  ");
        assert_eq!(fit_number(lenient_value(b"1e39"), 4), b"9999");
        assert_eq!(fit_number(lenient_value(b"-1e400"), 6), b"-99999");
        assert_eq!(fit_number(lenient_value(b"1.0E-4"), 6), b"0.0001");
        assert_eq!(fit_number(lenient_value(b"99999999999999999999999"), 23), b"2147483647             ");
    }

    #[test]
    fn only_bad_numbers_change() {
        let src = b"1 0 obj << /Rect [0 0 1.5e2 100] /T (1e5 in a string) /N1e5 <1e5> % 1e5 comment\n>> stream\n1e5 junk\nendstream endobj";
        let out = fix_numbers(src).unwrap();
        assert_eq!(out.len(), src.len());
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("[0 0 150   100]"), "{s}");
        assert!(s.contains("(1e5 in a string)") && s.contains("/N1e5") && s.contains("<1e5>") && s.contains("% 1e5 comment") && s.contains("\n1e5 junk\n"), "{s}");
        assert!(fix_numbers(b"1 0 obj << /A [1 2.5 -3] >> endobj").is_none());
    }

    #[test]
    fn pdfdoc_twin_of_utf8() {
        // "€" is E2 82 AC in UTF-8: a-circumflex, double dagger, not sign.
        assert_eq!(pdfdoc_twin("€".as_bytes()).unwrap(), "\u{e2}\u{2021}\u{ac}");
        assert_eq!(pdfdoc_twin(b"abc").unwrap(), "abc");
        assert!(pdfdoc_twin(&[0x9F]).is_none() && pdfdoc_twin(&[0xAD]).is_none() && pdfdoc_twin(&[1]).is_none());
    }

    #[test]
    fn deep_arrays_are_opened_up() {
        let src = format!("1 0 obj << /A {}1{} /B [2] >> endobj", "[".repeat(200), "]".repeat(200));
        let out = String::from_utf8(fix_numbers(src.as_bytes()).unwrap()).unwrap();
        assert_eq!(out.len(), src.len());
        // The dictionary is level 1, so 63 arrays of /A stay; with the one of /B that makes 64.
        assert_eq!(out.matches('[').count(), MAX_DEPTH);
        assert_eq!(out.matches(']').count(), MAX_DEPTH);
        assert!(out.contains("/B [2]"));
        assert!(fix_numbers(b"1 0 obj << /A [[1] [2]] >> endobj").is_none());
    }

    #[test]
    fn header_ids_found() {
        let ids = header_ids(b"%PDF\n1 0 obj\n<<>>\nendobj\n12 3 obj 5 endobj x10 0 obj");
        assert!(ids.contains(&(1, 0)) && ids.contains(&(12, 3)));
    }
}
