//! Small office logic ported from shared Kotlin (round 2 of the Rust migration, see docs/RUST_MIGRATION.md):
//! picture header parsing, format detection decisions, text decoding, mail-merge field logic and
//! search snippets. The Kotlin classes keep their exact API and delegate here.

use std::collections::{HashMap, HashSet};

// ------------------------------------------------------------------ Picture

pub fn picture_type(b: &[u8]) -> Option<&'static str> {
    if b.len() >= 8 && b[0] == 0x89 && &b[1..4] == b"PNG" {
        Some("png")
    } else if b.len() >= 3 && b[0] == 0xFF && b[1] == 0xD8 {
        Some("jpeg")
    } else if b.len() >= 6 && &b[0..3] == b"GIF" {
        Some("gif")
    } else if b.len() >= 2 && &b[0..2] == b"BM" {
        Some("bmp")
    } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("webp")
    } else if tiff_size(b).is_some() {
        Some("tiff")
    } else {
        crate::metafile::type_of(b)
    }
}

/// Width and height of a TIFF picture from its first directory.
pub fn tiff_size(b: &[u8]) -> Option<(i32, i32)> {
    let little = match b.get(..4)? {
        [b'I', b'I', 42, 0] => true,
        [b'M', b'M', 0, 42] => false,
        _ => return None,
    };
    let num = |at: usize, n: usize| -> Option<usize> {
        let s = b.get(at..at.checked_add(n)?)?;
        let add = |v: usize, x: &u8| v << 8 | *x as usize;
        Some(if little { s.iter().rev().fold(0, add) } else { s.iter().fold(0, add) })
    };
    let dir = num(4, 4)?;
    let tag = |want: usize| -> Option<i32> {
        (0..num(dir, 2)?).map(|i| dir + 2 + i * 12).find(|e| num(*e, 2) == Some(want)).and_then(|e| num(e + 8, if num(e + 2, 2)? == 3 { 2 } else { 4 })).and_then(|v| i32::try_from(v).ok())
    };
    Some((tag(256)?, tag(257)?)).filter(|s| s.0 > 0 && s.1 > 0)
}

/// The size of a picture in points as the file means it: from its pixels for each inch, 96 where it does not say.
pub fn picture_points(b: &[u8]) -> Option<(f32, f32)> {
    if let Some(s) = crate::metafile::size_of(&crate::metafile::unzipped(b)) {
        return Some(s);
    }
    let (w, h) = picture_size(b)?;
    let be = |i: usize, n: usize| b.get(i..i + n).map(|s| s.iter().fold(0u32, |a, v| a << 8 | u32::from(*v)));
    let dpi = match picture_type(b)? {
        "png" => {
            let mut at = 8usize;
            loop {
                let Some(len) = be(at, 4) else { break None };
                match b.get(at + 4..at + 8) {
                    // Pixels for each metre.
                    Some(b"pHYs") if b.get(at + 16) == Some(&1) => break Some((be(at + 8, 4)? as f32 * 0.0254, be(at + 12, 4)? as f32 * 0.0254)),
                    None | Some(b"IDAT" | b"IEND" | b"pHYs") => break None,
                    _ => at = at.saturating_add(len as usize).saturating_add(12),
                }
            }
        }
        "jpeg" => b.windows(5).take(64).position(|w| w == b"JFIF\0").and_then(|i| {
            let (x, y) = (be(i + 8, 2)? as f32, be(i + 10, 2)? as f32);
            match b.get(i + 7)? { 1 => Some((x, y)), 2 => Some((x * 2.54, y * 2.54)), _ => None }
        }),
        "bmp" => {
            let le = |i: usize| b.get(i..i + 4).map(|s| s.iter().rev().fold(0u32, |a, v| a << 8 | u32::from(*v)) as f32 * 0.0254);
            Some((le(38)?, le(42)?))
        }
        _ => None,
    };
    let (dx, dy) = dpi.filter(|d| (5.0..10_000.0).contains(&d.0) && (5.0..10_000.0).contains(&d.1)).unwrap_or((96.0, 96.0));
    Some((w as f32 * 72.0 / dx, h as f32 * 72.0 / dy))
}

/// Width and height in pixels from the header, or None when unknown/damaged.
pub fn picture_size(b: &[u8]) -> Option<(i32, i32)> {
    let u8at = |i: usize| -> Option<i32> { b.get(i).map(|x| *x as i32) };
    let be16 = |i: usize| -> Option<i32> { Some((u8at(i)? << 8) | u8at(i + 1)?) };
    let le16 = |i: usize| -> Option<i32> { Some(u8at(i)? | (u8at(i + 1)? << 8)) };
    let be32 = |i: usize| -> Option<i32> { Some((be16(i)? << 16) | be16(i + 2)?) };
    let le32 = |i: usize| -> Option<i32> { Some(le16(i)? | (le16(i + 2)? << 16)) };
    let size = match picture_type(b)? {
        "png" => (be32(16)?, be32(20)?),
        "gif" => (le16(6)?, le16(8)?),
        "emf" | "wmf" => crate::metafile::pixels_of(b)?,
        "tiff" => tiff_size(b)?,
        "bmp" => (le32(18)?, le32(22)?.abs()),
        "webp" => match b.get(12..16)? {
            b"VP8 " => (le16(26)? & 0x3FFF, le16(28)? & 0x3FFF),
            b"VP8L" => {
                let v = le32(21)?;
                ((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1)
            }
            b"VP8X" => (
                (u8at(24)? | (u8at(25)? << 8) | (u8at(26)? << 16)) + 1,
                (u8at(27)? | (u8at(28)? << 8) | (u8at(29)? << 16)) + 1,
            ),
            _ => return None,
        },
        "jpeg" => {
            // Walk the markers to the first start-of-frame (SOF0..SOF15 except DHT C4, JPG C8, DAC CC).
            let mut i = 2usize;
            let mut found = None;
            while i + 9 < b.len() {
                if b[i] != 0xFF {
                    i += 1;
                    continue;
                }
                let m = b[i + 1] as i32;
                if m == 0xFF {
                    i += 1;
                    continue;
                }
                if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                    i += 2;
                    continue;
                }
                if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                    found = Some((be16(i + 7)?, be16(i + 5)?));
                    break;
                }
                i += 2 + be16(i + 2)? as usize;
            }
            found?
        }
        _ => return None,
    };
    if size.0 > 0 && size.1 > 0 {
        Some(size)
    } else {
        None
    }
}

// ------------------------------------------------------------------ Formats

pub fn format_ext(name: &str) -> String {
    match name.rfind('.') {
        Some(i) => name[i + 1..].to_lowercase(),
        None => String::new(),
    }
}

/// Extensions that are the same package as a format we read, but that our writers cannot keep.
pub fn format_variant(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "docm" | "dotx" | "dotm" => "docx",
        "pptm" | "ppsx" | "ppsm" | "potx" | "potm" => "pptx",
        "xlsm" | "xltx" | "xltm" | "xlsb" => "xlsx",
        "ott" | "fodt" | "sxw" | "stw" => "odt",
        "otp" | "fodp" | "sxi" | "sti" => "odp",
        "ots" | "fods" | "sxc" | "stc" => "ods",
        "dot" | "wps" => "doc",
        "pps" | "pot" => "ppt",
        "xlt" => "xls",
        "markdown" => "md",
        "text" => "txt",
        "tsv" => "csv",
        "htm" | "xhtml" | "mht" | "mhtml" => "html",
        _ => return None,
    })
}

pub fn format_opens_as_copy(name: &str, format: &str) -> bool {
    let ext = format_ext(name);
    // A file with macros keeps its own format, so a save goes back into it with the macros. A table with tabs stays one too.
    if matches!((ext.as_str(), format), ("docm", "docx") | ("xlsm", "xlsx") | ("pptm", "pptx") | ("tsv", "csv")) {
        return false;
    }
    // An EPUB opens as a copy: Save asks for a new name, so the book itself is never written over with a plainer one.
    matches!(format, "doc" | "xls" | "ppt" | "epub")
        || format_variant(&ext).is_some()
        || (ext != format && !matches!(ext.as_str(), "md" | "txt" | "csv") && !ext.is_empty())
}

/// Windows-1252 byte to char (undefined bytes become U+FFFD, as Java's decoder does).
pub(crate) fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
        '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Text from another program: UTF-8 (BOM optional), UTF-16 with BOM, else Windows-1252 when not valid UTF-8.
pub fn decode_text(b: &[u8]) -> String {
    let at = |i: usize| b.get(i).copied();
    if at(0) == Some(0xEF) && at(1) == Some(0xBB) && at(2) == Some(0xBF) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    let utf16 = |bytes: &[u8], be: bool| -> String {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        let mut s: String = char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect();
        if bytes.len() % 2 == 1 {
            s.push('\u{FFFD}');
        }
        s
    };
    if at(0) == Some(0xFF) && at(1) == Some(0xFE) {
        return utf16(&b[2..], false);
    }
    if at(0) == Some(0xFE) && at(1) == Some(0xFF) {
        return utf16(&b[2..], true);
    }
    if let Some(be) = utf16_without_bom(b) {
        return utf16(b, be);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // Mostly UTF-8 with a few bad bytes (a cut download, one pasted Windows character): keep the UTF-8
        // letters and mark only the bad bytes. Windows-1252 is only for text with no valid UTF-8 sequences.
        Err(_) if mostly_utf8(b) => String::from_utf8_lossy(b).into_owned(),
        Err(_) => match legacy_encoding(b) {
            0 => b.iter().map(|x| cp1252(*x)).collect(),
            id => LEGACY[id].decode_without_bom_handling(b).0.into_owned(),
        },
    }
}

/// The legacy code pages a text file can be written in, by the id that [text_form] keeps (0 is Windows-1252).
static LEGACY: [&encoding_rs::Encoding; 22] = [
    encoding_rs::WINDOWS_1252, encoding_rs::WINDOWS_1251, encoding_rs::SHIFT_JIS, encoding_rs::GBK, encoding_rs::BIG5,
    encoding_rs::EUC_KR, encoding_rs::EUC_JP, encoding_rs::WINDOWS_1250, encoding_rs::WINDOWS_1253, encoding_rs::WINDOWS_1254,
    encoding_rs::WINDOWS_1255, encoding_rs::WINDOWS_1256, encoding_rs::WINDOWS_1257, encoding_rs::WINDOWS_1258,
    encoding_rs::WINDOWS_874, encoding_rs::KOI8_R, encoding_rs::KOI8_U, encoding_rs::ISO_8859_2, encoding_rs::ISO_8859_5,
    encoding_rs::ISO_8859_7, encoding_rs::GB18030, encoding_rs::ISO_2022_JP,
];

/// The id in [LEGACY] of the code page of [b] (text that is not UTF-8 or UTF-16), found by Firefox's detector.
/// A code page the list does not hold is read as Windows-1252, as before.
fn legacy_encoding(b: &[u8]) -> usize {
    let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    d.feed(&b[..b.len().min(1 << 20)], true);
    let e = d.guess(None, chardetng::Utf8Detection::Deny);
    LEGACY.iter().position(|&x| x == e).unwrap_or(0)
}

/// The id in [LEGACY] of an encoding label ("windows-1251", "shift_jis", "gb2312"...), if it is one of them.
fn legacy_label(label: &str) -> Option<usize> {
    let e = encoding_rs::Encoding::for_label(label.trim().as_bytes())?;
    LEGACY.iter().position(|&x| x == e)
}

/// HTML as a string: a byte-order mark first, then the charset the page names in its first 1,024 bytes
/// (<meta charset="..."> or content="text/html; charset=..."), then the same guesses as [decode_text].
pub fn decode_html(b: &[u8]) -> String {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) || b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        return decode_text(b);
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_ascii_lowercase();
    if let Some(i) = head.find("charset=") {
        let rest = head[i + 8..].trim_start_matches(['"', '\'', ' ']);
        let label: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')).collect();
        if matches!(label.as_str(), "utf-8" | "utf8") {
            return String::from_utf8_lossy(b).into_owned();
        }
        if let Some(id) = legacy_label(&label) {
            return if id == 0 { b.iter().map(|x| cp1252(*x)).collect() } else { LEGACY[id].decode_without_bom_handling(b).0.into_owned() };
        }
    }
    decode_text(b)
}

/// UTF-16 text written without a byte-order mark (some Windows tools do this): `Some(true)` for big-endian,
/// `Some(false)` for little-endian. Mostly-Latin text has a zero byte in every other position; text in other
/// scripts is rarely written this way, and it is never guessed from fewer than 8 bytes.
pub(crate) fn utf16_without_bom(b: &[u8]) -> Option<bool> {
    let head = &b[..b.len().min(4096) & !1];
    if head.len() < 8 {
        return None;
    }
    let pairs = head.len() / 2;
    let even_zero = head.iter().step_by(2).filter(|&&x| x == 0).count();
    let odd_zero = head.iter().skip(1).step_by(2).filter(|&&x| x == 0).count();
    // Little-endian Latin text: the high byte (odd position) is zero, the low byte almost never is.
    if odd_zero * 10 >= pairs * 6 && even_zero * 50 <= pairs {
        return Some(false);
    }
    if even_zero * 10 >= pairs * 6 && odd_zero * 50 <= pairs {
        return Some(true);
    }
    None
}

/// True when [b] holds valid multi-byte UTF-8 sequences and at most as many bad bytes as good sequences.
fn mostly_utf8(b: &[u8]) -> bool {
    let (mut good, mut bad) = (0usize, 0usize);
    let mut rest = b;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                good += s.bytes().filter(|&c| c >= 0xC0).count();
                break;
            }
            Err(e) => {
                let ok = &rest[..e.valid_up_to()];
                good += ok.iter().filter(|&&c| c >= 0xC0).count();
                match e.error_len() {
                    Some(n) => {
                        bad += n;
                        rest = &rest[e.valid_up_to() + n..];
                    }
                    None => {
                        // Cut in the middle of a character at the end of the file.
                        bad += 1;
                        break;
                    }
                }
            }
        }
    }
    good > 0 && bad <= good
}

/// How a text file was written, so that Save writes it back the same way: bits 0-1 the encoding (0 UTF-8,
/// 1 UTF-16 LE, 2 UTF-16 BE, 3 a legacy code page, with its id in [LEGACY] in bits 8-15: 0 Windows-1252,
/// 1 Windows-1251, 2 Shift_JIS ...), bit 2 a byte-order mark, bits 3-4 the line end (0 LF, 1 CRLF, 2 CR). 0 is UTF-8 with LF and no mark, what Voffice writes for a new file.
pub fn text_form(b: &[u8]) -> i32 {
    let (enc, bom) = if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (0, true)
    } else if b.starts_with(&[0xFF, 0xFE]) {
        (1, true)
    } else if b.starts_with(&[0xFE, 0xFF]) {
        (2, true)
    } else if let Some(be) = utf16_without_bom(b) {
        (if be { 2 } else { 1 }, false)
    } else if std::str::from_utf8(b).is_ok() || mostly_utf8(b) {
        (0, false)
    } else {
        (3 | (legacy_encoding(b) as i32) << 8, false)
    };
    let text = decode_text(&b[..b.len().min(1 << 20)]);
    let end = match text.find(['\r', '\n']) {
        Some(i) if text[i..].starts_with("\r\n") => 1,
        Some(i) if text[i..].starts_with('\r') => 2,
        _ => 0,
    };
    enc | (bom as i32) << 2 | end << 3
}

/// [text] (lines ended by LF, as the editor writes them) in the [form] of [text_form]. Text that Windows-1252
/// cannot hold (a letter added in another script) is written as UTF-8, so no letter is lost. UTF-16 always
/// gets a byte-order mark, so the saved file is always read back as UTF-16.
pub fn encode_text(text: &str, form: i32) -> Vec<u8> {
    let text = match (form >> 3) & 3 {
        1 => std::borrow::Cow::Owned(text.replace('\n', "\r\n")),
        2 => std::borrow::Cow::Owned(text.replace('\n', "\r")),
        _ => std::borrow::Cow::Borrowed(text),
    };
    let bom = form & 4 != 0;
    let mut out = Vec::with_capacity(text.len() + 3);
    match form & 3 {
        1 | 2 => {
            let be = form & 3 == 2;
            // UTF-16 is always written with its mark: without it, text in other scripts can no longer be told
            // from binary data when the file is opened again.
            {
                out.extend_from_slice(if be { &[0xFE, 0xFF] } else { &[0xFF, 0xFE] });
            }
            for u in text.encode_utf16() {
                out.extend_from_slice(&if be { u.to_be_bytes() } else { u.to_le_bytes() });
            }
        }
        3 => match (form >> 8) & 0xFF {
            0 => match text.chars().map(cp1252_byte).collect::<Option<Vec<u8>>>() {
                Some(bytes) => out = bytes,
                None => out.extend_from_slice(text.as_bytes()),
            },
            id => match LEGACY.get(id as usize) {
                Some(e) => {
                    let (bytes, _, lost) = e.encode(&text);
                    // A letter that the code page cannot hold: UTF-8, so no letter is lost.
                    if lost { out.extend_from_slice(text.as_bytes()) } else { out.extend_from_slice(&bytes) }
                }
                None => out.extend_from_slice(text.as_bytes()),
            },
        },
        _ => {
            if bom {
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            out.extend_from_slice(text.as_bytes());
        }
    }
    out
}

/// The Windows-1252 byte of [c], if it has one.
fn cp1252_byte(c: char) -> Option<u8> {
    let u = c as u32;
    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
        return Some(u as u8);
    }
    (0x80u8..=0x9F).find(|&b| cp1252(b) == c && c != '\u{FFFD}')
}

/// True when the first bytes are an HTML document (BOM and leading whitespace allowed), or one with all its parts in the form of a mail.
pub fn is_html_head(b: &[u8]) -> bool {
    let s = decode_text(&b[..b.len().min(1024)]);
    let s = s.trim_start_matches(['\u{FEFF}', ' ', '\t', '\r', '\n']).to_lowercase();
    s.starts_with("<!doctype html") || s.starts_with("<html") || s.starts_with("<head") || s.starts_with("<body") || crate::mht::is_mail(b)
}

/// NUL bytes or many control characters in the first 4 KB (UTF-16 text with a BOM is text). Empty is not binary.
pub fn looks_binary(b: &[u8]) -> bool {
    let b = &b[..b.len().min(4096)];
    if b.is_empty() {
        return false;
    }
    if (b[0] == 0xFF && b.get(1) == Some(&0xFE)) || (b[0] == 0xFE && b.get(1) == Some(&0xFF)) {
        return false;
    }
    if utf16_without_bom(b).is_some() && !looks_binary_utf16(b) {
        return false;
    }
    let mut control = 0usize;
    for c in b {
        if *c == 0 {
            return true;
        }
        if *c < 32 && !matches!(c, 9 | 10 | 13 | 12 | 27) {
            control += 1;
        }
    }
    control * 20 > b.len()
}

/// For UTF-16 text without a BOM: true when the decoded characters are still mostly control characters.
fn looks_binary_utf16(b: &[u8]) -> bool {
    let Some(be) = utf16_without_bom(b) else { return true };
    let units: Vec<u16> = b.chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    let control = units.iter().filter(|&&u| u < 32 && !matches!(u, 9 | 10 | 13 | 12 | 27)).count();
    control * 20 > units.len()
}

/// "odt"/"odp"/"ods" when [bytes] starts a flat OpenDocument file, else None. Only the start is looked at.
/// "docx" when the bytes are a Word document written as one XML file: Word 2007 flat XML (a pkg:package with the parts in
/// it) or Word 2003 XML (w:wordDocument). Such files are often named .xml, and some .doc. Only the start is looked at.
pub fn flat_word_kind(bytes: &[u8]) -> Option<&'static str> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(65_536)]);
    let word_package = head.contains("<pkg:package") && (head.contains("Word.Document") || head.contains("wordprocessingml"));
    let word_2003 = head.contains("<w:wordDocument") || (head.contains("wordDocument") && head.contains("schemas.microsoft.com/office/word/2003/wordml"));
    (word_package || word_2003).then_some("docx")
}

pub fn flat_odf_kind(bytes: &[u8]) -> Option<&'static str> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(65_536)]);
    if !head.contains("office:document") {
        return None;
    }
    // office:mimetype\s*=\s*["']application/vnd.oasis.opendocument.(text|presentation|spreadsheet)
    let mut from = 0;
    while let Some(rel) = head[from..].find("office:mimetype") {
        let rest = &head[from + rel + "office:mimetype".len()..];
        let rest = rest.trim_start();
        if let Some(rest) = rest.strip_prefix('=') {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\'')) {
                if let Some(rest) = rest.strip_prefix("application/vnd.oasis.opendocument.") {
                    if rest.starts_with("text") {
                        return Some("odt");
                    }
                    if rest.starts_with("presentation") {
                        return Some("odp");
                    }
                    if rest.starts_with("spreadsheet") {
                        return Some("ods");
                    }
                }
            }
        }
        from += rel + "office:mimetype".len();
    }
    None
}

/// The detection decision. Kotlin gathers the probes (zip/ole/flat/html/binary) with its stream
/// opener; every rule about what they mean lives here.
#[allow(clippy::too_many_arguments)]
pub fn detect_format(
    name: &str,
    head: &[u8],
    html: bool,
    zip_kind: Option<&str>,
    ole_kind: Option<&str>,
    flat_kind: Option<&str>,
    binary: bool,
) -> String {
    let ext = format_ext(name);
    let hint: &str = format_variant(&ext).unwrap_or(&ext);
    let starts = |pat: &[u8]| head.len() >= pat.len() && &head[..pat.len()] == pat;
    if starts(&[0x25, 0x50, 0x44, 0x46]) {
        return "pdf".into();
    }
    if starts(&[0x7B, 0x5C, 0x72, 0x74, 0x66]) {
        return "rtf".into();
    }
    if html {
        return "html".into();
    }
    if is_image_head(head, hint) {
        return "image".into();
    }
    if is_other_binary_head(head) {
        return "unsupported".into();
    }
    let office = matches!(hint, "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "doc" | "xls" | "ppt");
    if starts(&[0x50, 0x4B, 0x03, 0x04]) {
        // A zip that names no Office or ODF kind: a damaged Office file keeps its name's kind (the reader then
        // explains); an EPUB, an APK or a plain .zip cannot be opened here.
        return match zip_kind {
            Some(k) => k.into(),
            // An EPUB whose first entry is not its "mimetype" (some tools write it later).
            None if hint == "epub" => "epub".into(),
            None if office => hint.into(),
            None => "unsupported".into(),
        };
    }
    if starts(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return match ole_kind {
            Some(k) => k.into(),
            None if office => hint.into(),
            None => "unsupported".into(), // an Outlook .msg, a Visio .vsd, a Thumbs.db
        };
    }
    if let Some(f) = flat_kind {
        return f.into();
    }
    // An empty spreadsheet, presentation or PDF (a file manager's "new file") goes to its own viewer, which
    // explains; it does not open in the document editor. An empty document still opens as a blank text.
    if head.is_empty() && matches!(hint, "xlsx" | "xls" | "ods" | "pptx" | "ppt" | "odp" | "pdf") {
        return hint.into();
    }
    if matches!(hint, "csv" | "md" | "txt") {
        return hint.into();
    }
    if binary && office {
        return hint.into();
    }
    // Text with an .xls name: web exports write tab-separated text or XML Spreadsheet 2003 so. The sheet reader
    // opens it as a sheet.
    if matches!(hint, "xls" | "xlsx" | "slk" | "sylk" | "dif") {
        return "xls".into();
    }
    if hint == "html" {
        return "html".into();
    }
    // Binary data with no known name (no extension, .bin, .dat, .exe ...) is not text: it used to open as
    // garbage letters in the document editor.
    if binary {
        return "unsupported".into();
    }
    "txt".into()
}

/// A picture the viewer can show: JPEG, PNG, GIF, WebP, BMP and HEIF / AVIF (ISO "ftyp" boxes with an image
/// brand). Audio and video in the same containers (RIFF WAVE / AVI, MP4, MOV, 3GP) are not pictures.
pub fn is_image_head(head: &[u8], hint: &str) -> bool {
    let starts = |pat: &[u8]| head.len() >= pat.len() && &head[..pat.len()] == pat;
    if starts(&[0xFF, 0xD8, 0xFF]) || starts(&[0x89, 0x50, 0x4E, 0x47]) || starts(b"GIF87a") || starts(b"GIF89a") {
        return true;
    }
    if starts(b"RIFF") {
        // Kotlin sends the first 16 bytes; with fewer, a RIFF file is a picture only when its name says so.
        return if head.len() >= 12 { &head[8..12] == b"WEBP" } else { hint == "webp" };
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        if head.len() < 12 {
            return matches!(hint, "heic" | "heif" | "avif");
        }
        const IMAGE_BRANDS: [&[u8]; 10] = [b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1", b"avif", b"avis"];
        return IMAGE_BRANDS.contains(&&head[8..12]);
    }
    // "BM" is also the start of ordinary words, so a bitmap needs its name or a valid header size.
    if starts(b"BM") && head.len() >= 14 {
        let size = u32::from_le_bytes([head[2], head[3], head[4], head[5]]);
        let reserved = head[6..10].iter().all(|&b| b == 0);
        return reserved && (hint == "bmp" || size > 26);
    }
    false
}

/// Files that are certainly not documents or pictures: archives, audio, video, programs, databases.
/// They get a clear "can't open this type of file" message, not a PDF error or garbage letters.
pub fn is_other_binary_head(head: &[u8]) -> bool {
    let starts = |pat: &[u8]| head.len() >= pat.len() && &head[..pat.len()] == pat;
    starts(b"RIFF")                       // WAVE, AVI (WebP is found before this)
        || (head.len() >= 8 && &head[4..8] == b"ftyp") // MP4, MOV, 3GP, M4A (HEIF / AVIF found before)
        || starts(&[0x1F, 0x8B])          // gzip
        || starts(b"7z\xBC\xAF\x27\x1C")    // 7-Zip
        || starts(b"Rar!\x1A\x07")         // RAR
        || starts(b"OggS") || starts(b"fLaC") || starts(b"ID3") // audio
        || starts(&[0x1A, 0x45, 0xDF, 0xA3]) // Matroska / WebM
        || starts(&[0x7F, b'E', b'L', b'F']) // Linux / Android program
        || starts(b"MZ\x90\x00")            // Windows program
        || starts(b"SQLite format 3")
        || starts(b"dex\n")                   // Android code
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ------------------------------------------------------------------ Mail merge

/// Spans (start, end-exclusive, name) of «Field» placeholders: 1-64 chars, no nested «, no newline.
fn merge_fields(text: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1 != '«' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut name = String::new();
        let mut ok = false;
        while j < chars.len() {
            let c = chars[j].1;
            if c == '»' {
                ok = !name.is_empty() && name.chars().count() <= 64;
                break;
            }
            if c == '«' || c == '\n' || name.chars().count() >= 64 {
                break;
            }
            name.push(c);
            j += 1;
        }
        if ok {
            out.push((chars[i].0, chars[j].0 + '»'.len_utf8(), name));
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Field names used across [texts], trimmed, in order of first use.
pub fn merge_field_names(texts: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in texts {
        for (_, _, name) in merge_fields(t) {
            let name = name.trim().to_string();
            if seen.insert(name.clone()) {
                out.push(name);
            }
        }
    }
    out
}

/// [text] with each «Field» replaced by the record's value (names match ignoring case and end spaces);
/// unknown fields stay.
pub fn merge_fill(text: &str, keys: &[String], values: &[String]) -> String {
    if !text.contains('«') {
        return text.to_string();
    }
    let low: HashMap<String, &String> = keys
        .iter()
        .zip(values)
        .map(|(k, v)| (k.trim().to_lowercase(), v))
        .collect();
    let mut out = String::new();
    let mut pos = 0;
    for (start, end, name) in merge_fields(text) {
        out.push_str(&text[pos..start]);
        match low.get(&name.trim().to_lowercase()) {
            Some(v) => out.push_str(v),
            None => out.push_str(&text[start..end]),
        }
        pos = end;
    }
    out.push_str(&text[pos..]);
    out
}

/// Records from a grid whose first row names the fields: (field names, one value row per record,
/// aligned to the names). Repeated names get " (2)" etc.; blank rows are skipped.
pub fn merge_records(grid: &[Vec<String>]) -> (Vec<String>, Vec<Vec<String>>) {
    let cols = grid.iter().map(|r| r.len()).max().unwrap_or(0);
    if grid.is_empty() || cols == 0 {
        return (Vec::new(), Vec::new());
    }
    let cell = |r: usize, c: usize| grid[r].get(c).cloned().unwrap_or_default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let names: Vec<String> = (0..cols)
        .map(|c| cell(0, c).trim().to_string())
        .map(|n| {
            if n.is_empty() {
                n
            } else {
                let k = n.to_lowercase();
                let i = seen.get(&k).copied().unwrap_or(0) + 1;
                seen.insert(k, i);
                if i == 1 {
                    n
                } else {
                    format!("{n} ({i})")
                }
            }
        })
        .collect();
    let keep: Vec<usize> = (0..cols).filter(|c| !names[*c].is_empty()).collect();
    let recs: Vec<Vec<String>> = (1..grid.len())
        .filter_map(|r| {
            let vals: Vec<String> = (0..cols).map(|c| cell(r, c)).collect();
            if vals.iter().all(|v| v.trim().is_empty()) {
                None
            } else {
                Some(keep.iter().map(|c| vals[*c].clone()).collect())
            }
        })
        .collect();
    (keep.iter().map(|c| names[*c].clone()).collect(), recs)
}

// ------------------------------------------------------------------ Plain text

/// The line of [text] around the first case-insensitive match of [q], trimmed to about [width]
/// characters; None without one.
pub fn plain_snippet(text: &str, q: &str, width: usize) -> Option<String> {
    let t: Vec<char> = text.chars().collect();
    let needle: Vec<char> = q.chars().flat_map(|c| c.to_lowercase()).collect();
    if needle.is_empty() {
        return None;
    }
    let lower: Vec<char> = t.iter().flat_map(|c| c.to_lowercase()).collect();
    // Map each lowercased char back to its source char index (lowercasing can expand a char).
    let mut src: Vec<usize> = Vec::with_capacity(lower.len());
    for (i, c) in t.iter().enumerate() {
        for _ in c.to_lowercase() {
            src.push(i);
        }
    }
    let at_lower = lower.windows(needle.len()).position(|w| w == needle.as_slice())?;
    let at = src[at_lower];
    let ls = t[..at].iter().rposition(|c| *c == '\n').map(|i| i + 1).unwrap_or(0);
    let le = t[at..].iter().position(|c| *c == '\n').map(|i| at + i).unwrap_or(t.len());
    let line: Vec<char> = t[ls..le].iter().map(|c| if *c == '\t' { ' ' } else { *c }).collect();
    let pos = at - ls;
    let trim = |v: &[char]| -> String {
        let s: String = v.iter().collect();
        s.trim().to_string()
    };
    if line.len() <= width {
        return Some(trim(&line));
    }
    let start = (pos as i64 - (width / 3) as i64).clamp(0, (line.len() - width) as i64) as usize;
    Some(format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        trim(&line[start..start + width]),
        if start + width < line.len() { "…" } else { "" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_headers() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        png.extend_from_slice(&640i32.to_be_bytes());
        png.extend_from_slice(&480i32.to_be_bytes());
        assert_eq!(picture_type(&png), Some("png"));
        assert_eq!(picture_size(&png), Some((640, 480)));
        assert_eq!(picture_size(b"GIF89a\x40\x01\xC8\x00"), Some((320, 200)));
        assert_eq!(picture_type(b"hello"), None);
        assert_eq!(picture_size(b"BM"), None);
        // JPEG: SOI, APP0 segment, SOF0 with height 16 width 32.
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xC0, 0, 17, 8, 0, 16, 0, 32, 3, 1, 0x22, 0];
        assert_eq!(picture_size(&jpg), Some((32, 16)));
    }

    #[test]
    fn formats_and_decode() {
        assert_eq!(format_ext("Report.DOCX"), "docx");
        assert_eq!(format_ext("noext"), "");
        assert_eq!(format_variant("docm"), Some("docx"));
        assert_eq!(format_variant("wps"), Some("doc"));
        assert!(!format_opens_as_copy("a.docm", "docx"), "a save goes back into a file with macros");
        assert!(format_opens_as_copy("a.dotm", "docx") && format_opens_as_copy("a.docm", "doc"));
        assert!(format_opens_as_copy("a.doc", "doc"));
        assert!(!format_opens_as_copy("a.md", "txt"));
        assert!(!format_opens_as_copy("a.docx", "docx"));
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode_text(&[0xFE, 0xFF, 0, b'h', 0, b'i']), "hi");
        assert_eq!(decode_text("café".as_bytes()), "café");
        assert_eq!(decode_text(&[b'c', b'a', b'f', 0xE9]), "café"); // windows-1252
        assert_eq!(decode_text(&[0x93, b'x', 0x94]), "\u{201C}x\u{201D}");
        assert!(is_html_head(b"  <!DOCTYPE html><html>"));
        assert!(!is_html_head(b"plain text"));
        assert!(looks_binary(&[1, 2, 0, 3]));
        assert!(!looks_binary(b"hello\nworld"));
        assert!(!looks_binary(&[]));
        assert_eq!(
            flat_odf_kind(b"<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\">"),
            Some("odt")
        );
        assert_eq!(flat_odf_kind(b"<html>"), None);
    }

    #[test]
    fn detect_decisions() {
        let d = |name, head: &[u8], html, zip, ole, flat, bin| detect_format(name, head, html, zip, ole, flat, bin);
        assert_eq!(d("x.bin", b"%PDF-1.7", false, None, None, None, true), "pdf");
        assert_eq!(d("x.doc", b"{\\rtf1", false, None, None, None, false), "rtf");
        assert_eq!(d("x.txt", b"<html", true, None, None, None, false), "html");
        assert_eq!(d("attachment", b"PK\x03\x04", false, Some("docx"), None, None, true), "docx");
        assert_eq!(d("a.docx", b"PK\x03\x04", false, None, None, None, true), "docx");
        assert_eq!(d("a.bin", &[0xD0, 0xCF, 0x11, 0xE0], false, None, Some("xls"), None, true), "xls");
        assert_eq!(d("a.fodt", b"<?xml", false, None, None, Some("odt"), false), "odt");
        assert_eq!(d("a.csv", b"a,b", false, None, None, None, false), "csv");
        assert_eq!(d("a.docx", &[0, 1, 2], false, None, None, None, true), "docx"); // damaged binary keeps its reader
        assert_eq!(d("a.docx", b"hello", false, None, None, None, false), "txt");
        assert_eq!(d("photo", &[0xFF, 0xD8, 0xFF, 0xE0], false, None, None, None, true), "image");
    }

    #[test]
    fn mail_merge_logic() {
        let texts = vec!["Dear «First Name»,".to_string(), "«City» / «First Name» / «Unknown»".to_string()];
        assert_eq!(merge_field_names(&texts), ["First Name", "City", "Unknown"]);
        assert_eq!(
            merge_fill("Dear «First Name» of «City» «Nope»", &["first name".into(), "City ".into()], &["Asha".into(), "Pune".into()]),
            "Dear Asha of Pune «Nope»"
        );
        assert_eq!(merge_fill("no fields", &[], &[]), "no fields");
        let grid = vec![
            vec!["Name".into(), "".into(), "City".into(), "city".into()],
            vec!["Asha".into(), "x".into(), "Pune".into(), "Goa".into()],
            vec!["".into(), "".into(), "".into(), "".into()],
            vec!["Ravi".into(), "".into(), "Delhi".into(), "".into()],
        ];
        let (names, recs) = merge_records(&grid);
        assert_eq!(names, ["Name", "City", "city (2)"]);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0], ["Asha", "Pune", "Goa"]);
        assert_eq!(merge_records(&[]), (Vec::<String>::new(), Vec::<Vec<String>>::new()));
    }

    #[test]
    fn snippet_logic() {
        let text = "first line\nsecond LINE here\nthird";
        assert_eq!(plain_snippet(text, "line here", 90).as_deref(), Some("second LINE here"));
        assert_eq!(plain_snippet(text, "missing", 90), None);
        let long = format!("{} needle {}", "x".repeat(100), "y".repeat(100));
        let s = plain_snippet(&long, "needle", 30).unwrap();
        assert!(s.contains("needle") && s.starts_with('…') && s.ends_with('…'), "{s}");
    }
}
