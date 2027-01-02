//! Word 97 to 2003 documents (.doc) as the parts of a .docx file: text, styles, lists, tables, pages, headers, notes,
//! comments, fields, pictures and drawings. The reader of .docx files reads them.

use crate::escher::{self, i32_at, records, u16_at, Rec};
use crate::xml::esc;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

/// The settings of one kind: the last value of each, by the number that the file has for it.
type Props = BTreeMap<u16, Vec<u8>>;

/// Where a piece of the text is in the main stream.
struct Piece {
    cp: usize,
    end: usize,
    at: usize,
    wide: bool,
    props: Vec<u8>,
}

/// Settings for a range of bytes of the main stream.
struct Range {
    from: usize,
    to: usize,
    style: u16,
    data: Vec<u8>,
}

struct Style {
    kind: u8,
    /// The number of a style that the program has: 0 the usual one, 1 to 9 headings.
    usual: u16,
    base: usize,
    next: usize,
    name: String,
    para: Props,
    text: Props,
}

/// The names of the parts with text beside the main text.
#[derive(Clone, Copy, PartialEq)]
enum Story {
    Main,
    Other,
}

struct Ww8<'a> {
    /// Word 6 or 95, or one before it: one stream, letters of one byte, and shorter settings.
    old: bool,
    /// Word 1 or 2, with the same order of things in other forms; 0 for all after it.
    early: u8,
    main: &'a [u8],
    table: &'a [u8],
    data: &'a [u8],
    text: Vec<u16>,
    pieces: Vec<Piece>,
    chars: Vec<Range>,
    paras: Vec<Range>,
    styles: Vec<Option<Style>>,
    ids_of: Vec<String>,
    fonts: Vec<String>,
    /// The character sets of the fonts, for letters of one byte.
    sets: Vec<u8>,
    authors: Vec<String>,
    /// First letters of the notes, comments, boxes and headers in the whole text.
    starts: [usize; 9],
    /// The end of each section and its settings.
    sections: Vec<(usize, Props)>,
    /// The headers and footers of each section: even, usual, even foot, usual foot, first, first foot.
    headers: Vec<[Option<(usize, usize)>; 6]>,
    /// The numbered paragraphs of Word 6 and 95, each kind once.
    old_lists: Vec<Vec<u8>>,
    /// The places of footnotes, endnotes and comments in the main text.
    notes: [Vec<usize>; 3],
    marks: BTreeMap<usize, Vec<String>>,
    /// Drawings by their place: main text, then headers.
    drawings: [HashMap<usize, Anchor>; 2],
    /// The shapes by number, each with the place of its record in the table stream.
    /// Where the drawings of Word 6 and 95 are in the stream, by the place of their mark.
    old_drawings: [HashMap<usize, usize>; 2],
    /// How many of their text boxes have their text now.
    old_boxes: [usize; 2],
    shapes: HashMap<i32, (Rec, bool)>,
    /// What the shapes have when they do not say.
    usual: escher::Props,
    store: Vec<Option<Blip>>,
    /// Files of the package: pictures.
    media: Vec<Blip>,
    /// Shapes that are being written, against a loop.
    deep: usize,
    ids: usize,
    boxes: [Vec<usize>; 2],
    lists: usize,
    left: usize,
}

type Blip = (Vec<u8>, String);

#[derive(Clone)]
struct Anchor {
    shape: i32,
    edges: [i32; 4],
    flags: u16,
}

/// One paragraph of a story.
struct Para {
    from: usize,
    /// The letter that ends it.
    end: usize,
    mark: u16,
    level: usize,
    style: u16,
    props: Props,
    /// It ends a row; it ends a cell.
    row: bool,
    cell: bool,
}

fn word(v: &[u8]) -> i32 {
    i32::from(v.first().copied().unwrap_or(0)) | i32::from(v.get(1).copied().unwrap_or(0)) << 8
}

fn short(v: &[u8]) -> i32 {
    i32::from(word(v) as u16 as i16)
}

fn wide(b: &[u8]) -> String {
    char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

/// Texts with their length in one byte, one after the other.
fn short_strings(b: &[u8]) -> Vec<String> {
    let (mut out, mut q) = (Vec::new(), 0);
    while let Some(n) = b.get(q).map(|n| usize::from(*n)) {
        let Some(t) = b.get(q + 1..q + 1 + n) else { break };
        out.push(t.iter().map(|c| crate::office_logic::cp1252(*c)).collect());
        q += 1 + n;
    }
    out
}

/// A border of Word 6 as one of Word 97: the width, the kind, the colour, the space.
fn new_border(v: &[u8]) -> [u8; 4] {
    let w = word(v);
    let (width, kind) = match w & 7 {
        6 => (6, 6),
        7 => (6, 7),
        n => (n as u8 * 6, (w >> 3 & 3) as u8),
    };
    [width, if w & 0x1F == 0 { 0 } else { kind }, (w >> 6 & 31) as u8, (w >> 11 & 31) as u8]
}

/// Writes one setting of Word 97.
fn put(out: &mut Vec<u8>, op: u16, v: &[u8]) {
    out.extend(op.to_le_bytes());
    if op >> 13 == 6 {
        if op == 0xD608 {
            out.extend((v.len() as u16 + 1).to_le_bytes());
        } else {
            out.push(v.len().min(255) as u8);
        }
    }
    out.extend_from_slice(v);
}

/// The cells of a row with the shorter borders of older files, as Word 97 has them.
fn cells(v: &[u8], border: fn(&[u8]) -> [u8; 4]) -> Vec<u8> {
    let n = usize::from(v.first().copied().unwrap_or(0));
    let head = 1 + (n + 1) * 2;
    let mut t = v.get(..head).unwrap_or(v).to_vec();
    for k in 0..n {
        let c = v.get(head + k * 10..head + k * 10 + 10).unwrap_or(&[0; 10]);
        t.extend([c[0] & 3, 0, 0, 0]);
        t.extend(c[2..].chunks_exact(2).flat_map(border));
    }
    t
}

/// The settings of Word 1 and 2 as Word 97 has them. Those without a counterpart go away.
fn early(b: &[u8]) -> Vec<u8> {
    /// Old number, bytes, new number (0: none).
    const SAME: &[(u8, u8, u16)] = &[
        (0, 0, 0), (2, 1, 0), (4, 1, 0), (5, 1, 0x2403), (6, 1, 0), (7, 1, 0x2405), (8, 1, 0x2406), (9, 1, 0x2407), (10, 1, 0), (11, 1, 0), (12, 1, 0), (13, 1, 0), (14, 1, 0x240C), (16, 2, 0x840E), (17, 2, 0x840F),
        (18, 2, 0), (19, 2, 0x8411), (20, 2, 0), (21, 2, 0xA413), (22, 2, 0xA414), (24, 1, 0x2416), (25, 1, 0x2417), (26, 2, 0x8418), (27, 2, 0x8419), (28, 2, 0x841A), (29, 1, 0x261B), (30, 2, 0), (31, 2, 0),
        (32, 2, 0), (33, 2, 0), (34, 2, 0), (35, 2, 0), (36, 2, 0x842F), (37, 1, 0x2423), (38, 2, 0), (39, 2, 0), (40, 2, 0), (41, 2, 0), (42, 2, 0), (43, 2, 0), (44, 1, 0), (45, 2, 0x442B), (46, 2, 0x442C),
        (47, 2, 0x442D), (48, 2, 0x842E), (49, 2, 0x842F), (50, 1, 0), (51, 1, 0x2431), (52, 0, 0), (53, 1, 0x0800), (54, 1, 0x0801), (55, 1, 0), (58, 0, 0x2A33), (60, 1, 0x0835), (61, 1, 0x0836), (62, 1, 0x0837),
        (63, 1, 0x0838), (64, 1, 0x0839), (65, 1, 0x083A), (66, 1, 0x083B), (67, 1, 0x083C), (68, 2, 0x4A4F), (69, 1, 0x2A3E), (70, 3, 0), (71, 2, 0x8840), (72, 2, 0), (73, 1, 0x2A42), (74, 1, 0), (75, 1, 0),
        (76, 1, 0), (77, 1, 0), (80, 1, 0), (81, 1, 0), (82, 2, 0), (83, 2, 0), (84, 1, 0), (85, 1, 0), (86, 1, 0), (87, 1, 0), (94, 1, 0), (96, 2, 0), (97, 2, 0), (98, 2, 0), (99, 2, 0), (112, 1, 0),
        (114, 1, 0), (115, 2, 0), (116, 2, 0), (117, 1, 0x3009), (118, 1, 0x300A), (119, 2, 0x500B), (120, 2, 0x900C), (121, 1, 0), (122, 1, 0x300E), (123, 2, 0), (124, 2, 0), (125, 1, 0x3011), (126, 1, 0),
        (127, 1, 0), (128, 1, 0x31FF), (129, 2, 0), (130, 2, 0), (131, 2, 0xB017), (132, 2, 0xB018), (133, 1, 0x3019), (134, 1, 0x301A), (135, 2, 0), (136, 2, 0x501C), (137, 1, 0x301D), (138, 1, 0),
        (139, 2, 0xB01F), (140, 2, 0xB020), (141, 2, 0xB021), (142, 2, 0xB022), (143, 2, 0x9023), (144, 2, 0x9024), (145, 2, 0xB025), (146, 2, 0x5400), (147, 2, 0), (148, 2, 0x9602), (149, 1, 0),
        (153, 2, 0x9407), (157, 5, 0), (158, 4, 0), (159, 2, 0), (160, 4, 0), (161, 2, 0), (162, 2, 0), (163, 5, 0), (164, 4, 0),
    ];
    let mut out = Vec::new();
    let mut q = 0;
    while let Some(op) = b.get(q) {
        q += 1;
        let (n, new) = match SAME.binary_search_by_key(op, |s| s.0) {
            Ok(k) => (usize::from(SAME[k].1), SAME[k].2),
            Err(_) => match op {
                3 | 15 | 23 | 57 | 78 | 95 | 155 => {
                    let Some(n) = b.get(q) else { break };
                    q += 1;
                    (usize::from(*n), 0)
                }
                152 | 154 => {
                    let Some(n) = u16_at(b, q) else { break };
                    q += 2;
                    (usize::from(n).saturating_sub(1), 0)
                }
                _ => break,
            },
        };
        let Some(v) = b.get(q..q + n) else { break };
        q += n;
        if new != 0 {
            put(&mut out, new, if n == 0 { &[0] } else { v });
        }
        match op {
            2 => put(&mut out, 0x4600, &[v[0], 0]),
            15 => put(&mut out, 0xC60D, v),
            23 => put(&mut out, 0xC615, v),
            // Below 0: that high; above: at least that high.
            20 if word(v) != 0 => put(&mut out, 0x6412, &[v[0], v[1], 0, 0]),
            30..=34 => put(&mut out, 0x6424 + u16::from(op - 30), &first_border(v)),
            38..=42 => put(&mut out, 0x6424 + u16::from(op - 38), &new_border(v)),
            68 => put(&mut out, 0x4A51, v),
            70 => {
                put(&mut out, 0x4A43, &[v[0], 0]);
                put(&mut out, 0x2A48, &[raised(v[2])]);
            }
            74 => put(&mut out, 0x4A43, &[v[0], 0]),
            76 => put(&mut out, 0x2A48, &[raised(v[0])]),
            152 | 154 => {
                let t = cells(v, if *op == 152 { first_border } else { new_border });
                put(&mut out, 0xD608, &t);
            }
            155 => put(&mut out, 0xD609, v),
            157 | 163 => {
                let mut t = v[..3].to_vec();
                t.extend(if *op == 163 { first_border(&v[3..]) } else { new_border(&v[3..]) });
                put(&mut out, 0xD620, &t);
            }
            _ => {}
        }
    }
    out
}

/// Letters over the line (1) or under it (2). Word 1 and 2 have no other way to say that they are an exponent or an index.
fn raised(v: u8) -> u8 {
    match v as i8 {
        0 => 0,
        1.. => 1,
        _ => 2,
    }
}

/// A border of Word 1, which can be two lines with a space between them, as one of Word 97.
fn first_border(v: &[u8]) -> [u8; 4] {
    let w = word(v);
    let (inner, outer) = ((w & 7) as u8, (w >> 6 & 7) as u8);
    match inner.max(outer) {
        0 => [0; 4],
        n => [n * 6, if inner > 0 && outer > 0 { 3 } else { 1 }, 0, (w >> 9 & 31) as u8],
    }
}

/// The looks of letters in Word 1 and 2, which are the start of a list of all looks, as settings. What a file says of bold letters
/// and the like turns what the style says.
fn early_letters(b: &[u8], version: u8) -> Vec<u8> {
    let at = |k: usize| b.get(k).copied().unwrap_or(0);
    let mut out = Vec::new();
    // Where things are: the flags, what the file tells, font, size, space between letters, colour and underline, place, picture.
    let (flags, told, colors, place, picture) = if version == 1 {
        // (flags of the first byte; the third is a line through the letters)
        let w = word(&[at(6), at(7)]);
        ([0x0835, 0x0836, 0x0837, 0x0838, 0, 0x083A, 0x083B, 0x083C, 0x0801, 0x0855, 0, 0], at(1) >> 2, (w >> 8 & 15, w >> 12 & 7), 5, 8)
    } else {
        ([0x0835, 0x0836, 0x0800, 0x0838, 0, 0x083A, 0x083B, 0x083C, 0x0801, 0x0855, 0x0837, 0], at(2), (i32::from(at(9) & 31), i32::from(at(9) >> 5)), 10, 14)
    };
    for (k, op) in flags.into_iter().enumerate().filter(|(_, op)| *op != 0) {
        if at(k / 8) >> (k % 8) & 1 != 0 {
            put(&mut out, op, &[if matches!(op, 0x0800 | 0x0801 | 0x0855) { 1 } else { 0x81 }]);
        }
    }
    let (font, size, space) = if version == 1 { (2, 4, at(6)) } else { (4, 6, at(8)) };
    let has = |k: u8| told >> k & 1 != 0;
    if has(0) {
        put(&mut out, 0x2A42, &[colors.0 as u8]);
    }
    if has(1) {
        put(&mut out, 0x4A4F, &[at(font), at(font + 1)]);
        put(&mut out, 0x4A51, &[at(font), at(font + 1)]);
    }
    if has(2) && at(size) != 0 {
        put(&mut out, 0x4A43, &[at(size), 0]);
    }
    if has(3) {
        put(&mut out, 0x2A3E, &[colors.1 as u8]);
    }
    if has(4) {
        put(&mut out, 0x2A48, &[raised(at(place))]);
    }
    if has(5) {
        // In quarters of a point; from 57 on, closer together.
        let q = i16::from(space & 63);
        put(&mut out, 0x8840, &((if q > 56 { q - 64 } else { q }) * 5).to_le_bytes());
    }
    if let Some(v) = b.get(picture..picture + 4).filter(|v| at(1) & 2 != 0 && **v != [0; 4]) {
        put(&mut out, 0x6A03, v);
    }
    out
}

/// The styles of Word 1 and 2, by the number that paragraphs have for them: 0 the usual one, from 222 on those of the program.
fn early_styles(b: &[u8], version: u8) -> Vec<Option<Style>> {
    const NAMES: [&str; 34] = [
        "", "annotation reference", "annotation text", "toc 8", "toc 7", "toc 6", "toc 5", "toc 4", "toc 3", "toc 2", "toc 1", "index 7", "index 6", "index 5", "index 4", "index 3", "index 2", "index 1", "line number",
        "index heading", "footer", "header", "footnote reference", "footnote text", "heading 9", "heading 8", "heading 7", "heading 6", "heading 5", "heading 4", "heading 3", "heading 2", "heading 1", "Normal Indent",
    ];
    let mut out: Vec<Option<Style>> = (0..256).map(|_| None).collect();
    let first = usize::from(u16_at(b, 0).unwrap_or(0));
    let code = |k: usize| k.wrapping_sub(first) & 255;
    // Three lists of entries, each with its length in front; then the next style and the one below for each.
    let mut q = 2;
    for list in 0..3 {
        let size = usize::from(u16_at(b, q).unwrap_or(2)).max(2);
        let all = b.get(q + 2..(q + size).min(b.len())).unwrap_or(&[]);
        q += size;
        let mut at = 0;
        for k in 0..256 {
            let Some(n) = all.get(at) else { break };
            at += 1;
            if *n == 255 {
                continue;
            }
            let v = all.get(at..(at + usize::from(*n)).min(all.len())).unwrap_or(&[]);
            at += usize::from(*n);
            let c = code(k);
            if list == 0 {
                let name = if !v.is_empty() {
                    v.iter().map(|c| crate::office_logic::cp1252(*c)).collect()
                } else if c == 0 {
                    "Normal".to_string()
                } else {
                    NAMES.get(c.wrapping_sub(222)).filter(|n| !n.is_empty()).map_or_else(|| format!("Style {c}"), |n| n.to_string())
                };
                let usual = if (246..=254).contains(&c) { 255 - c as u16 } else if c == 0 { 0 } else { 0xFFE };
                out[c] = Some(Style { kind: 1, usual, base: 222, next: c, name, para: Props::new(), text: Props::new() });
            } else if let Some(s) = &mut out[c] {
                if list == 1 {
                    settings(&early_letters(v, version), &mut s.text);
                } else {
                    settings(&early(v.get(7..).unwrap_or(&[])), &mut s.para);
                }
            }
        }
    }
    let n = usize::from(u16_at(b, q).unwrap_or(0)).min(256);
    for k in 0..n {
        let (Some(next), Some(base)) = (b.get(q + 2 + k * 2), b.get(q + 3 + k * 2)) else { break };
        if let Some(s) = &mut out[code(k)] {
            (s.next, s.base) = (usize::from(*next), if *base == 222 { 0xFFF } else { usize::from(*base) });
        }
    }
    // A style turns what the one below says, so the whole row below counts.
    for op in [0x0835, 0x0836, 0x0837, 0x0838, 0x083A, 0x083B, 0x083C] {
        let own: Vec<bool> = out.iter().map(|s| s.as_ref().is_some_and(|s| s.text.contains_key(&op))).collect();
        for k in (0..256).filter(|k| own[*k]) {
            let (mut at, mut on) = (k, false);
            for _ in 0..12 {
                on ^= own[at];
                match out[at].as_ref().map(|s| s.base).filter(|b| *b < 256) {
                    Some(b) => at = b,
                    None => break,
                }
            }
            if let Some(s) = &mut out[k] {
                s.text.insert(op, vec![u8::from(on)]);
            }
        }
    }
    out
}

/// The settings of Word 6 and 95 as Word 97 has them. Those without a counterpart go away.
fn newer(b: &[u8]) -> Vec<u8> {
    /// Old number, bytes, new number (0: none).
    const SAME: &[(u8, u8, u16)] = &[
        (2, 2, 0x4600), (4, 1, 0), (5, 1, 0x2403), (6, 1, 0), (7, 1, 0x2405), (8, 1, 0x2406), (9, 1, 0x2407), (10, 1, 0), (11, 1, 0), (13, 1, 0x25FF), (14, 1, 0x240C), (16, 2, 0x840E),
        (17, 2, 0x840F), (18, 2, 0), (19, 2, 0x8411), (20, 4, 0x6412), (21, 2, 0xA413), (22, 2, 0xA414), (24, 1, 0x2416), (25, 1, 0x2417), (26, 2, 0x8418), (27, 2, 0x8419), (28, 2, 0x841A), (29, 1, 0x261B),
        (30, 2, 0), (31, 2, 0), (32, 2, 0), (33, 2, 0), (34, 2, 0), (35, 2, 0), (36, 2, 0), (37, 1, 0x2423), (44, 1, 0), (45, 2, 0x442B), (46, 2, 0x442C), (47, 2, 0x442D), (48, 2, 0x842E), (49, 2, 0x842F),
        (50, 1, 0), (51, 1, 0x2431), (64, 1, 0), (65, 1, 0x0800), (66, 1, 0x0801), (67, 1, 0), (69, 2, 0x4804), (70, 4, 0x6805), (71, 1, 0x0806), (72, 2, 0), (73, 3, 0), (75, 1, 0x080A), (80, 2, 0x4A30), (82, 0, 0),
        (83, 0, 0x2A33), (85, 1, 0x0835), (86, 1, 0x0836), (87, 1, 0x0837), (88, 1, 0x0838), (89, 1, 0x0839), (90, 1, 0x083A), (91, 1, 0x083B), (92, 1, 0x083C), (94, 1, 0x2A3E), (96, 2, 0x8840), (97, 2, 0),
        (98, 1, 0x2A42), (99, 2, 0x4A43), (100, 1, 0), (101, 2, 0x4845), (102, 1, 0), (104, 1, 0x2A48), (107, 2, 0x484B), (109, 2, 0), (110, 2, 0), (117, 1, 0x0855), (118, 1, 0x0856), (119, 1, 0), (121, 2, 0),
        (122, 2, 0), (123, 2, 0), (124, 2, 0), (131, 1, 0), (132, 1, 0), (136, 3, 0), (137, 3, 0), (138, 1, 0), (139, 1, 0), (140, 2, 0), (141, 2, 0), (142, 1, 0x3009), (143, 1, 0x300A), (144, 2, 0x500B),
        (145, 2, 0x900C), (146, 1, 0), (147, 1, 0x300E), (148, 2, 0), (149, 2, 0), (150, 1, 0x3011), (151, 1, 0), (152, 1, 0), (153, 1, 0x31FF), (154, 2, 0), (155, 2, 0), (156, 2, 0xB017), (157, 2, 0xB018),
        (158, 1, 0x3019), (159, 1, 0x301A), (160, 2, 0), (161, 2, 0x501C), (162, 1, 0x301D), (163, 1, 0), (164, 2, 0xB01F), (165, 2, 0xB020), (166, 2, 0xB021), (167, 2, 0xB022), (168, 2, 0x9023), (169, 2, 0x9024),
        (170, 2, 0xB025), (171, 2, 0), (182, 2, 0x5400), (183, 2, 0), (184, 2, 0x9602), (185, 1, 0x3403), (186, 1, 0x3404), (189, 2, 0x9407), (192, 4, 0), (194, 4, 0), (195, 2, 0), (196, 4, 0), (197, 2, 0), (198, 2, 0),
        (199, 5, 0), (200, 4, 0),
    ];
    let mut out = Vec::new();
    let mut q = 0;
    while let Some(op) = b.get(q) {
        q += 1;
        if let Ok(k) = SAME.binary_search_by_key(op, |s| s.0) {
            let n = usize::from(SAME[k].1);
            let Some(v) = b.get(q..q + n) else { break };
            if SAME[k].2 != 0 {
                put(&mut out, SAME[k].2, if n == 0 { &[0] } else { v });
            }
            q += n;
            continue;
        }
        let n = match op {
            38..=43 => 2,
            93 => 2,
            95 => 3,
            187 => 12,
            193 => 5,
            188 | 190 => {
                let Some(n) = u16_at(b, q) else { break };
                q += 2;
                usize::from(n).saturating_sub(1)
            }
            3 | 12 | 15 | 23 | 52 | 68 | 74 | 81 | 103 | 105 | 106 | 108 | 120 | 133 | 191 => {
                let Some(n) = b.get(q) else { break };
                q += 1;
                usize::from(*n)
            }
            _ => break,
        };
        let Some(v) = b.get(q..q + n) else { break };
        q += n;
        match op {
            12 => put(&mut out, 0xC63E, v),
            15 => put(&mut out, 0xC60D, v),
            23 => put(&mut out, 0xC615, v),
            38..=42 => put(&mut out, 0x6424 + u16::from(op - 38), &new_border(v)),
            68 if n >= 4 => {
                put(&mut out, 0x6A03, &v[..4]);
                put(&mut out, 0x0855, &[1]);
            }
            74 if n >= 3 => {
                put(&mut out, 0x6A09, &[v[0], v[1], v[2], 0xF0]);
                put(&mut out, 0x0855, &[1]);
            }
            93 => {
                put(&mut out, 0x4A4F, v);
                put(&mut out, 0x4A51, v);
            }
            95 => {
                if v[0] != 0 {
                    put(&mut out, 0x4A43, &[v[0], 0]);
                }
                if v[2] != 128 {
                    put(&mut out, 0x4845, &i16::from(v[2] as i8).to_le_bytes());
                }
            }
            187 => put(&mut out, 0xD605, &v.chunks_exact(2).flat_map(new_border).collect::<Vec<u8>>()),
            190 => {
                let t = cells(v, new_border);
                put(&mut out, 0xD608, &t);
            }
            191 => put(&mut out, 0xD609, v),
            193 => {
                let mut t = v[..3].to_vec();
                t.extend(new_border(&v[3..]));
                put(&mut out, 0xD620, &t);
            }
            _ => {}
        }
    }
    out
}

/// Reads the settings in `b` into `p`.
fn settings(b: &[u8], p: &mut Props) {
    let mut q = 0;
    while q + 2 < b.len() + 1 {
        let Some(op) = u16_at(b, q) else { break };
        q += 2;
        let (skip, size) = match op >> 13 {
            0 | 1 => (0, 1),
            2 | 4 | 5 => (0, 2),
            3 => (0, 4),
            7 => (0, 3),
            _ if matches!(op, 0xD608 | 0xD606) => match u16_at(b, q) {
                Some(n) => (2, usize::from(n).saturating_sub(1)),
                None => break,
            },
            _ => match b.get(q) {
                // The changed tabs of a paragraph can be longer than the length says.
                Some(255) if op == 0xC615 => {
                    let gone = usize::from(b.get(q + 1).copied().unwrap_or(0));
                    let new = usize::from(b.get(q + 2 + gone * 4).copied().unwrap_or(0));
                    (1, 2 + gone * 4 + new * 3)
                }
                Some(n) => (1, usize::from(*n)),
                None => break,
            },
        };
        let Some(v) = b.get(q + skip..q + skip + size) else { break };
        q += skip + size;
        match op {
            // Back to the settings of the style.
            0x2A33 => p.retain(|k, _| matches!(k, 0x4A30 | 0x0855 | 0x6A03)),
            // The steps to the tabs come one after the other.
            0xC60D | 0xC615 | 0xD620 | 0xD62F | 0xD612 | 0xD632 | 0xD634 | 0xD62B | 0xD62C | 0x7623 | 0x5624 => {
                let l = p.entry(op).or_default();
                if op == 0xD612 {
                    l.clear();
                }
                if l.len() < 4_000 {
                    l.push(size as u8);
                    l.extend_from_slice(v);
                }
            }
            _ => {
                p.insert(op, v.to_vec());
            }
        }
    }
}

/// The values that were put one after the other.
fn each(v: Option<&Vec<u8>>) -> Vec<&[u8]> {
    let (mut out, mut q) = (Vec::new(), 0);
    let Some(v) = v else { return out };
    while let Some(n) = v.get(q) {
        let Some(x) = v.get(q + 1..q + 1 + usize::from(*n)) else { break };
        out.push(x);
        q += 1 + usize::from(*n);
    }
    out
}

const COLORS: [&str; 17] = ["auto", "000000", "0000FF", "00FFFF", "00FF00", "FF00FF", "FF0000", "FFFF00", "FFFFFF", "000080", "008080", "008000", "800080", "800000", "808000", "808080", "C0C0C0"];
const HIGHLIGHTS: [&str; 17] = ["none", "black", "blue", "cyan", "green", "magenta", "red", "yellow", "white", "darkBlue", "darkCyan", "darkGreen", "darkMagenta", "darkRed", "darkYellow", "darkGray", "lightGray"];

fn color(v: &[u8]) -> String {
    match v {
        [r, g, b, 0, ..] => format!("{r:02X}{g:02X}{b:02X}"),
        _ => "auto".into(),
    }
}

/// The kinds of lines of borders.
fn line_kind(k: u8) -> &'static str {
    const KINDS: [&str; 28] = [
        "nil", "single", "thick", "double", "single", "single", "dotted", "dashed", "dotDash", "dotDotDash", "triple", "thinThickSmallGap", "thickThinSmallGap", "thinThickThinSmallGap", "thinThickMediumGap",
        "thickThinMediumGap", "thinThickThinMediumGap", "thinThickLargeGap", "thickThinLargeGap", "thinThickThinLargeGap", "wave", "doubleWave", "dashSmallGap", "dashDotStroked", "threeDEmboss",
        "threeDEngrave", "outset", "inset",
    ];
    KINDS.get(usize::from(k)).copied().unwrap_or("nil")
}

/// A border of four bytes (before Word 2000) or eight, as an element; None: the file says nothing.
fn border(tag: &str, v: &[u8]) -> Option<String> {
    let (width, kind, color, space) = match v {
        [255, 255, ..] => return Some(format!("<w:{tag} w:val=\"nil\"/>")),
        [w, k, c, s] => (*w, *k, COLORS.get(usize::from(*c)).copied().unwrap_or("auto").to_string(), s & 31),
        [_, _, _, _, w, k, s, _] => (*w, *k, color(&v[..4]), s & 31),
        _ => return None,
    };
    if kind == 0 {
        return None;
    }
    if kind == 255 {
        return Some(format!("<w:{tag} w:val=\"nil\"/>"));
    }
    Some(format!("<w:{tag} w:val=\"{}\" w:sz=\"{}\" w:space=\"{space}\" w:color=\"{color}\"/>", line_kind(kind), width.max(2)))
}

/// The background: two colours and a pattern.
fn shading(v: &[u8]) -> Option<String> {
    let (front, back, kind) = match v.len() {
        2 => {
            let w = word(v) as usize;
            (COLORS.get(w & 31)?.to_string(), COLORS.get(w >> 5 & 31)?.to_string(), w >> 10)
        }
        10 => (color(&v[..4]), color(&v[4..8]), word(&v[8..]) as usize),
        _ => return None,
    };
    let name = match kind {
        0 if back == "auto" => return None,
        0 => "clear",
        1 => "solid",
        2..=13 => ["pct5", "pct10", "pct20", "pct25", "pct30", "pct40", "pct50", "pct60", "pct70", "pct75", "pct80", "pct90"][kind - 2],
        14..=25 => {
            ["horzStripe", "vertStripe", "reverseDiagStripe", "diagStripe", "horzCross", "diagCross", "thinHorzStripe", "thinVertStripe", "thinReverseDiagStripe", "thinDiagStripe", "thinHorzCross", "thinDiagCross"][kind - 14]
        }
        35 | 36 => "pct12",
        37 | 38 => "pct15",
        _ => "pct25",
    };
    (kind != 0xFFFF).then(|| format!("<w:shd w:val=\"{name}\" w:color=\"{front}\" w:fill=\"{back}\"/>"))
}

fn number_kind(n: u8) -> &'static str {
    match n {
        0 => "decimal",
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        6 => "cardinalText",
        7 => "ordinalText",
        22 => "decimalZero",
        23 => "bullet",
        12 => "aiueo",
        13 => "iroha",
        18 => "decimalEnclosedCircle",
        30 => "ideographTraditional",
        39 => "chineseCountingThousand",
        45 => "hebrew1",
        46 => "arabicAlpha",
        58 => "russianLower",
        59 => "russianUpper",
        255 => "none",
        _ => "decimal",
    }
}

/// Stands for the second byte of a letter of two bytes.
const NOTHING: u16 = 0xFFFF;

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The .docx package for a .doc file. None when the text cannot be found; then the simple reader tries.
pub(crate) fn package(main: &[u8], table: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let old = u16_at(main, 0)? != 0xA5EC;
    let mut w = if old { Ww8::new(main, main, main, true)? } else { Ww8::new(main, table, data, false)? };
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut rels = String::new();
    let mut types = String::new();
    let mut part = |parts: &mut Vec<(String, Vec<u8>)>, id: &str, kind: &str, name: &str, body: String, mime: &str| {
        let _ = write!(rels, "<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{name}\"/>");
        let _ = write!(types, "<Override PartName=\"/word/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{mime}+xml\"/>");
        parts.push((format!("word/{name}"), body.into_bytes()));
    };
    let styles = w.styles_xml();
    part(&mut parts, "rSt", "styles", "styles.xml", styles, "styles");
    if let Some(n) = w.numbering() {
        part(&mut parts, "rNu", "numbering", "numbering.xml", n, "numbering");
    }
    let mut settings = format!("<w:settings {W}>");
    let dop = w.pointer(31).unwrap_or(&[]);
    if dop.first().is_some_and(|b| b & 1 != 0) {
        settings += "<w:evenAndOddHeaders/>";
    }
    let _ = write!(settings, "<w:defaultTabStop w:val=\"{}\"/></w:settings>", u16_at(dop, if w.early == 1 { 24 } else { 10 }).filter(|t| (100..=20_000).contains(t)).unwrap_or(720));
    part(&mut parts, "rSe", "settings", "settings.xml", settings, "settings");
    for (k, (name, tag, mime)) in [("footnotes", "footnote", "footnotes"), ("endnotes", "endnote", "endnotes"), ("comments", "comment", "comments")].into_iter().enumerate() {
        if let Some(x) = w.notes_xml(k, name, tag) {
            part(&mut parts, &format!("rN{k}"), name, &format!("{name}.xml"), x, mime);
        }
    }
    let mut heads: Vec<(String, bool, String)> = Vec::new();
    let body = w.body(&mut heads);
    if old && !w.old_lists.is_empty() {
        let n = w.old_numbering();
        part(&mut parts, "rNu", "numbering", "numbering.xml", n, "numbering");
    }
    for (id, foot, xml) in heads {
        let kind = if foot { "footer" } else { "header" };
        part(&mut parts, &id, kind, &format!("{id}.xml"), xml, kind);
    }
    parts.push(("word/document.xml".into(), body.into_bytes()));
    // Each part can show each picture.
    let mut pictures = String::new();
    for (k, (d, ext)) in std::mem::take(&mut w.media).into_iter().enumerate() {
        let _ = write!(pictures, "<Relationship Id=\"rP{k}\" Type=\"{REL}/image\" Target=\"media/p{k}.{ext}\"/>");
        parts.push((format!("word/media/p{k}.{ext}"), d));
    }
    let all = |r: &str| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{r}{pictures}</Relationships>").into_bytes();
    let names: Vec<String> = parts.iter().filter_map(|p| p.0.strip_prefix("word/").filter(|n| ["header", "footer", "footnotes", "endnotes", "comments"].iter().any(|k| n.starts_with(k)) || n.starts_with('h') || n.starts_with('f')).map(str::to_string)).collect();
    for n in names {
        parts.push((format!("word/_rels/{n}.rels"), all("")));
    }
    parts.push(("word/_rels/document.xml.rels".into(), all(&rels)));
    parts.push(("_rels/.rels".into(), format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"r1\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/></Relationships>").into_bytes()));
    let kinds: String = ["png", "jpeg", "bmp", "tiff"].iter().map(|e| format!("<Default Extension=\"{e}\" ContentType=\"image/{e}\"/>")).collect();
    parts.push((
        "[Content_Types].xml".into(),
        format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{kinds}<Default Extension=\"emf\" ContentType=\"image/x-emf\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>{types}</Types>").into_bytes(),
    ));
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, d) in parts {
        z.start_file(n, how).ok()?;
        std::io::Write::write_all(&mut z, &d).ok()?;
    }
    Some(z.finish().ok()?.into_inner())
}

/// A list of places with the entries of `size` bytes after them.
fn places(b: &[u8], size: usize) -> (Vec<usize>, &[u8]) {
    let n = (b.len().saturating_sub(4)) / (4 + size);
    let cps = (0..=n).map_while(|k| usize::try_from(i32_at(b, k * 4)?).ok()).collect();
    (cps, b.get((n + 1) * 4..).unwrap_or(&[]))
}

/// The texts of a table of strings.
fn strings(b: &[u8]) -> Vec<String> {
    if b.len() < 6 || b[..2] != [255, 255] {
        return Vec::new();
    }
    let (n, extra) = (usize::from(u16_at(b, 2).unwrap_or(0)), usize::from(u16_at(b, 4).unwrap_or(0)));
    let (mut out, mut q) = (Vec::new(), 6);
    for _ in 0..n {
        let Some(len) = u16_at(b, q) else { break };
        let end = q + 2 + usize::from(len) * 2;
        out.push(b.get(q + 2..end).map(wide).unwrap_or_default());
        q = end + extra;
    }
    out
}

impl<'a> Ww8<'a> {
    fn new(main: &'a [u8], table: &'a [u8], data: &'a [u8], old: bool) -> Option<Ww8<'a>> {
        let mut w = Ww8 {
            old,
            early: match u16_at(main, 0)? {
                0xA59B => 1,
                0xA5DB => 2,
                _ => 0,
            },
            main,
            table,
            data,
            text: Vec::new(),
            pieces: Vec::new(),
            chars: Vec::new(),
            paras: Vec::new(),
            styles: Vec::new(),
            ids_of: Vec::new(),
            fonts: Vec::new(),
            sets: Vec::new(),
            authors: Vec::new(),
            starts: [0; 9],
            sections: Vec::new(),
            headers: Vec::new(),
            old_lists: Vec::new(),
            notes: Default::default(),
            marks: BTreeMap::new(),
            drawings: Default::default(),
            old_drawings: Default::default(),
            old_boxes: [0; 2],
            shapes: HashMap::new(),
            usual: escher::Props::default(),
            store: Vec::new(),
            media: Vec::new(),
            deep: 0,
            ids: 0,
            boxes: Default::default(),
            lists: 0,
            left: 4_000_000,
        };
        w.read_text()?;
        // Main, footnotes, headers, macros, comments, endnotes, boxes, boxes of headers.
        let mut at = 0;
        for k in 0..8 {
            w.starts[k] = at;
            at += usize::try_from(i32_at(main, if old { 0x34 } else { 0x4C } + k * 4)?.max(0)).ok()?;
        }
        w.starts[8] = at;
        w.chars = w.ranges(12, false);
        w.paras = w.ranges(13, true);
        if w.early > 0 && w.paras.is_empty() {
            return None;
        }
        w.read_styles();
        w.ids_of = w.style_ids();
        w.read_fonts();
        w.authors = w.pointer(51).map(strings).unwrap_or_default();
        w.read_sections();
        w.read_headers();
        if old {
            w.read_letters();
        }
        if w.early > 0 {
            // A paragraph ends with two signs. The second one is the end now, as later files have only one.
            for i in 1..w.text.len() {
                if w.text[i - 1] == 13 && w.text[i] == 10 {
                    (w.text[i - 1], w.text[i]) = (NOTHING, 13);
                }
            }
        }
        let atom = w.comment_size();
        for (k, (i, size)) in [(2, 2), (46, 2), (4, atom)].into_iter().enumerate() {
            if let Some(b) = w.pointer(i) {
                let mut l = places(b, size).0;
                l.pop();
                w.notes[k] = l;
            }
        }
        w.read_marks();
        w.read_drawings();
        Some(w)
    }

    /// How many bytes the list of comments has for each one, after its place.
    fn comment_size(&self) -> usize {
        match self.early {
            0 if self.old => 20,
            0 => 30,
            _ => {
                let n = (self.pointer(5).map_or(0, <[u8]>::len) / 4).saturating_sub(2).max(1);
                (self.pointer(4).map_or(0, <[u8]>::len).saturating_sub(4) / n).saturating_sub(4)
            }
        }
    }

    /// The bytes of the table stream that entry `i` of the header speaks of.
    fn pointer(&self, i: usize) -> Option<&'a [u8]> {
        if self.early > 0 {
            // The name of the printer and its settings for wide pages are not in Word 1.
            let i = match i {
                27 | 29 if self.early == 1 => return None,
                0..=36 if self.early == 1 => i - usize::from(i > 27) - usize::from(i > 29),
                0..=36 => i,
                _ => return None,
            };
            let at = |i: usize| i32_at(self.main, 0x58 + i * 6).and_then(|v| usize::try_from(v).ok());
            let (from, mut len) = (at(i)?, usize::from(u16_at(self.main, 0x5C + i * 6)?));
            if i == 15 && len == 0 {
                // Some programs write the fonts and not how long their list is.
                len = at(16)?.saturating_sub(from).min(0xFFFF);
            }
            return self.main.get(from..from.checked_add(len)?).filter(|b| !b.is_empty());
        }
        if self.old {
            // The same list with fewer entries.
            let o = match i {
                0..=36 => 0x58 + i * 8,
                38..=58 => 0x192 + (i - 38) * 8,
                _ => return None,
            };
            let (from, len) = (usize::try_from(i32_at(self.main, o)?).ok()?, usize::try_from(i32_at(self.main, o + 4)?).ok()?);
            return self.main.get(from..from.checked_add(len)?).filter(|b| !b.is_empty());
        }
        let from = usize::try_from(i32_at(self.main, 0x9A + i * 8)?).ok()?;
        let len = usize::try_from(i32_at(self.main, 0x9E + i * 8)?).ok()?;
        self.table.get(from..from.checked_add(len)?).filter(|b| !b.is_empty())
    }

    /// The settings as the newer files have them.
    fn new_form(&self, b: &[u8]) -> Vec<u8> {
        if self.early > 0 {
            early(b)
        } else if self.old {
            newer(b)
        } else {
            b.to_vec()
        }
    }

    fn read_text(&mut self) -> Option<()> {
        // Word 95 of the Far East has letters of two bytes.
        let long = self.old && self.early == 0 && u16_at(self.main, 0x0A)? & 0x1000 != 0;
        if self.old && self.pointer(33).is_none_or(|c| c.first() != Some(&1) && c.first() != Some(&2)) {
            // Not saved in pieces: the text is in one row.
            let at = usize::try_from(i32_at(self.main, 0x18)?).ok()?;
            let count = |k: usize| i32_at(self.main, 0x34 + k * 4).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
            let all: usize = (0..8).map(count).sum::<usize>().min(self.main.len());
            let b = self.main.get(at..)?;
            let b = &b[..b.len().min((all + 1) * if long { 2 } else { 1 })];
            self.text = if long { b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect() } else { b.iter().map(|c| u16::from(*c)).collect() };
            self.pieces.push(Piece { cp: 0, end: self.text.len(), at, wide: long, props: Vec::new() });
            return (!b.is_empty()).then_some(());
        }
        let clx = self.pointer(33)?;
        let mut groups: Vec<&[u8]> = Vec::new();
        let mut q = 0;
        while clx.get(q) == Some(&1) {
            let n = usize::from(u16_at(clx, q + 1)?);
            groups.push(clx.get(q + 3..q + 3 + n)?);
            q += 3 + n;
        }
        if clx.get(q) != Some(&2) {
            return None;
        }
        let (head, size) = if self.early > 0 { (3, usize::from(u16_at(clx, q + 1)?)) } else { (5, usize::try_from(i32_at(clx, q + 1)?).ok()?) };
        let list = clx.get(q + head..)?;
        let list = &list[..list.len().min(size)];
        let (cps, rest) = places(list, 8);
        const MOST: usize = 10_000_000;
        for (k, c) in cps.windows(2).enumerate() {
            let e = rest.get(k * 8..k * 8 + 8)?;
            let raw = i32_at(e, 2)? as u32;
            let narrow = if self.old { !long } else { raw & 0x4000_0000 != 0 };
            let at = (raw & 0x3FFF_FFFF) as usize / if narrow && !self.old { 2 } else { 1 };
            if c[0] != self.text.len() || c[1] < c[0] || c[1] > MOST {
                return None;
            }
            let n = c[1] - c[0];
            let b = self.main.get(at..at.checked_add(if narrow { n } else { n * 2 })?)?;
            if self.old && narrow {
                self.text.extend(b.iter().map(|c| u16::from(*c)));
            } else if narrow {
                self.text.extend(b.iter().map(|c| if (0x80..0xA0).contains(c) { u32::from(crate::office_logic::cp1252(*c)) as u16 } else { u16::from(*c) }));
            } else {
                self.text.extend(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
            }
            // A piece can have settings of its own: a group, or one short setting.
            let prm = u16_at(e, 6)?;
            let props = if prm & 1 != 0 {
                groups.get(usize::from(prm >> 1)).map(|g| self.new_form(g)).unwrap_or_default()
            } else if self.old {
                self.new_form(&[(prm >> 1 & 0x7F) as u8, (prm >> 8) as u8])
            } else {
                let v = (prm >> 8) as u8;
                match prm >> 1 & 0x7F {
                    0x55 => vec![0x35, 0x08, v],
                    0x56 => vec![0x36, 0x08, v],
                    0x57 => vec![0x37, 0x08, v],
                    0x5A => vec![0x3A, 0x08, v],
                    0x5B => vec![0x3B, 0x08, v],
                    0x5C => vec![0x3C, 0x08, v],
                    0x5E => vec![0x3E, 0x2A, v],
                    0x62 => vec![0x42, 0x2A, v],
                    0x05 => vec![0x03, 0x24, v],
                    0x07 => vec![0x05, 0x24, v],
                    0x08 => vec![0x06, 0x24, v],
                    0x09 => vec![0x07, 0x24, v],
                    _ => Vec::new(),
                }
            };
            self.pieces.push(Piece { cp: c[0], end: c[1], at, wide: !narrow, props });
        }
        (!self.text.is_empty()).then_some(())
    }

    /// The settings of letters or paragraphs, in the order of the stream.
    fn ranges(&self, entry: usize, paragraphs: bool) -> Vec<Range> {
        let Some(b) = self.pointer(entry) else { return Vec::new() };
        let size = if self.old { 2 } else { 4 };
        let (_, pages) = places(b, size);
        let mut out = Vec::new();
        for p in pages.chunks_exact(size) {
            let at = if self.old { usize::from(u16_at(p, 0).unwrap_or(0)) } else { (i32_at(p, 0).unwrap_or(0) & 0x3F_FFFF) as usize } * 512;
            let Some(page) = self.main.get(at..at + 512) else { continue };
            let n = usize::from(page[511]);
            for k in 0..n {
                let (Some(from), Some(to)) = (i32_at(page, k * 4), i32_at(page, k * 4 + 4)) else { break };
                let step = if !paragraphs || self.early > 0 { 1 } else if self.old { 7 } else { 13 };
                let o = usize::from(page.get((n + 1) * 4 + k * step).copied().unwrap_or(0)) * 2;
                let mut r = Range { from: from.max(0) as usize, to: to.max(0) as usize, style: 0, data: Vec::new() };
                if o != 0 {
                    let size = usize::from(page[o.min(511)]);
                    if paragraphs {
                        // Odd lengths count words after this byte; 0 means that the next byte has the length.
                        let (from, len) = if self.old { (o + 1, size * 2) } else if size == 0 { (o + 2, usize::from(page.get(o + 1).copied().unwrap_or(0)) * 2) } else { (o + 1, size * 2 - 1) };
                        let g = page.get(from..(from + len).min(511)).unwrap_or(&[]);
                        if self.early > 0 {
                            // The style in one byte, then how high the paragraph was.
                            r.style = g.first().map_or(0, |s| u16::from(*s));
                            r.data = early(g.get(7..).unwrap_or(&[]));
                        } else {
                            r.style = u16_at(g, 0).unwrap_or(0);
                            r.data = self.new_form(g.get(2..).unwrap_or(&[]));
                        }
                    } else {
                        let g = page.get(o + 1..(o + 1 + size).min(511)).unwrap_or(&[]);
                        r.data = if self.early > 0 { early_letters(g, self.early) } else { self.new_form(g) };
                    }
                }
                out.push(r);
            }
        }
        out.sort_by_key(|r| r.from);
        out
    }

    fn read_styles(&mut self) {
        let Some(b) = self.pointer(1) else { return };
        if self.early > 0 {
            self.styles = early_styles(b, self.early);
            return;
        }
        let head = usize::from(u16_at(b, 0).unwrap_or(0));
        let (count, base_size) = (usize::from(u16_at(b, 2).unwrap_or(0)), usize::from(u16_at(b, 4).unwrap_or(10)));
        let mut q = 2 + head;
        for _ in 0..count.min(4_095) {
            let Some(n) = u16_at(b, q).map(usize::from) else { break };
            let s = b.get(q + 2..(q + 2 + n).min(b.len())).unwrap_or(&[]);
            q += 2 + n + (n & 1);
            self.styles.push(self.style(s, base_size));
        }
    }

    fn style(&self, s: &[u8], base_size: usize) -> Option<Style> {
        let v = |k: usize| u16_at(s, k * 2);
        let (kind, base) = ((v(1)? & 15) as u8, usize::from(v(1)? >> 4));
        let (sets, next) = (usize::from(v(2)? & 15), usize::from(v(2)? >> 4));
        let (name, mut q) = if self.old {
            let n = usize::from(*s.get(base_size)?);
            (s.get(base_size + 1..base_size + 1 + n)?.iter().map(|c| crate::office_logic::cp1252(*c)).collect(), base_size + 2 + n)
        } else {
            let n = usize::from(u16_at(s, base_size)?);
            (wide(s.get(base_size + 2..base_size + 2 + n * 2)?), base_size + 4 + n * 2)
        };
        let mut upx: Vec<&[u8]> = Vec::new();
        for _ in 0..sets {
            q += q & 1;
            let Some(n) = u16_at(s, q).map(usize::from) else { break };
            upx.push(s.get(q + 2..(q + 2 + n).min(s.len())).unwrap_or(&[]));
            q += 2 + n;
        }
        let mut st = Style { kind, usual: v(0)? & 0xFFF, base, next, name, para: Props::new(), text: Props::new() };
        let get = |k: usize| upx.get(k).copied().unwrap_or(&[]);
        match kind {
            1 => {
                settings(&self.new_form(upx.first().and_then(|u| u.get(2..)).unwrap_or(&[])), &mut st.para);
                settings(&self.new_form(get(1)), &mut st.text);
            }
            2 => settings(&self.new_form(get(0)), &mut st.text),
            3 => {
                settings(get(0), &mut st.para);
                settings(get(1).get(2..).unwrap_or(&[]), &mut st.para);
                settings(get(2), &mut st.text);
            }
            _ => {}
        }
        Some(st)
    }

    fn read_fonts(&mut self) {
        let Some(b) = self.pointer(15) else { return };
        if self.old {
            let mut q = 2;
            while let Some(n) = b.get(q).map(|n| usize::from(*n) + 1) {
                let f = b.get(q..q + n).unwrap_or(&[]);
                // Where the name is, and the character set.
                let (name, set) = match self.early {
                    1 => (2, None),
                    2 => (3, f.get(2)),
                    _ => (6, f.get(4)),
                };
                self.fonts.push(f.get(name..).unwrap_or(&[]).iter().take_while(|c| **c != 0).map(|c| crate::office_logic::cp1252(*c)).collect());
                self.sets.push(set.copied().unwrap_or(0));
                q += n;
            }
            return;
        }
        let (n, extra) = (usize::from(u16_at(b, 0).unwrap_or(0)), usize::from(u16_at(b, 2).unwrap_or(0)));
        let mut q = 4;
        for _ in 0..n {
            let Some(len) = b.get(q).map(|l| usize::from(*l)) else { break };
            let f = b.get(q + 1..q + 1 + len).unwrap_or(&[]);
            self.fonts.push(wide(f.get(39..).unwrap_or(&[])).split('\0').next().unwrap_or("").to_string());
            q += 1 + len + extra;
        }
    }

    fn read_sections(&mut self) {
        let list = self.pointer(6).unwrap_or(&[]);
        let size = if self.early > 0 { 6 } else { 12 };
        let (cps, rest) = places(list, size);
        for (k, c) in cps.iter().skip(1).enumerate() {
            let mut p = self.early_page();
            if let Some(at) = i32_at(rest, k * size + 2).and_then(|v| usize::try_from(v).ok()) {
                let (head, n) = if self.early > 0 { (1, self.main.get(at).map_or(0, |n| usize::from(*n))) } else { (2, usize::from(u16_at(self.main, at).unwrap_or(0))) };
                settings(&self.new_form(self.main.get(at + head..at + head + n).unwrap_or(&[])), &mut p);
            }
            self.sections.push((*c, p));
        }
        if self.sections.is_empty() && self.early == 1 {
            self.sections.push((self.starts[1], self.early_page()));
        }
    }

    /// In Word 1 the page is a setting of the document: its height and width, and the space over, left, under and right of the text.
    fn early_page(&self) -> Props {
        let mut p = Props::new();
        let d = self.pointer(31).unwrap_or(&[]);
        let v = |k: usize| u16_at(d, 10 + k * 2).unwrap_or(0);
        if self.early == 1 && (1_000..32_000).contains(&v(0)) && (1_000..32_000).contains(&v(1)) {
            for (k, op) in [0xB020, 0xB01F, 0x9023, 0xB021, 0x9024, 0xB022, 0xB025].into_iter().enumerate() {
                p.insert(op, v(k).to_le_bytes().to_vec());
            }
        }
        p
    }

    fn read_headers(&mut self) {
        let Some(ends) = self.pointer(11).map(|b| places(b, 0).0) else { return };
        // Those over the notes come first: six, or in older files only those that the document has.
        let mut next = if self.old { self.pointer(31).and_then(|d| d.get(1)).map_or(0, |b| b.count_ones() as usize) } else { 6 };
        for (_, p) in &self.sections {
            let there = p.get(&0x31FF).and_then(|v| v.first()).copied().unwrap_or(0);
            let mut l = [None; 6];
            for (n, one) in l.iter_mut().enumerate() {
                if self.old && there >> n & 1 == 0 {
                    continue;
                }
                if let (Some(a), Some(b)) = (ends.get(next), ends.get(next + 1)) {
                    *one = Some((*a, *b)).filter(|(a, b)| b > a);
                }
                next += 1;
            }
            self.headers.push(l);
        }
    }

    /// The letters of Word 6 and 95 are bytes in the code page of their font.
    fn read_letters(&mut self) {
        if self.pieces.iter().any(|p| p.wide) {
            return;
        }
        let usual = crate::legacy::usual_page(self.main);
        let page = |f: Option<&Vec<u8>>| f.and_then(|v| self.sets.get(word(v) as usize)).filter(|s| !matches!(s, 0 | 1)).and_then(|s| crate::doc::codepage::of_charset(i32::from(*s)));
        let mut out = self.text.clone();
        let mut cp = 0;
        let (mut para_end, mut own) = (0, None);
        while cp < self.text.len() {
            if cp >= para_end {
                para_end = self.text[cp..].iter().position(|c| matches!(c, 7 | 12 | 13)).map_or(self.text.len(), |n| cp + n + 1);
                // The font of the style, when the letters say none.
                let mut style = usize::from(self.paragraph(para_end - 1).0);
                own = None;
                for _ in 0..12 {
                    let Some(Some(s)) = self.styles.get(style) else { break };
                    if let Some(f) = s.text.get(&0x4A4F) {
                        own = page(Some(f));
                        break;
                    }
                    style = s.base;
                }
            }
            let (p, end) = self.letter(cp);
            let end = end.min(para_end);
            let set = match p.get(&0x4A4F) {
                Some(f) => page(Some(f)),
                None => own,
            }
            .unwrap_or(usual);
            let mut i = cp;
            while i < end {
                let b = self.text[i] as u8;
                if b >= 0x80 {
                    if let Some(two) = self.text.get(i + 1).filter(|_| crate::doc::codepage::is_lead(set, b)).and_then(|n| crate::doc::codepage::decode2(set, b, *n as u8)) {
                        out[i] = two.encode_utf16(&mut [0; 2])[0];
                        out[i + 1] = NOTHING;
                        i += 2;
                        continue;
                    }
                    out[i] = crate::doc::codepage::decode(set, b).unwrap_or_else(|| crate::office_logic::cp1252(b)).encode_utf16(&mut [0; 2])[0];
                }
                i += 1;
            }
            cp = end.max(cp + 1);
        }
        self.text = out;
    }

    fn read_marks(&mut self) {
        let old = self.old;
        let names = self.pointer(21).map(|b| if old { short_strings(b.get(2..).unwrap_or(&[])) } else { strings(b) }).unwrap_or_default();
        let (Some(first), Some(last)) = (self.pointer(22), self.pointer(23)) else { return };
        let (from, rest) = places(first, 4);
        let (to, _) = places(last, 0);
        for (k, name) in names.iter().enumerate().take(5_000) {
            let (Some(a), Some(i)) = (from.get(k), u16_at(rest, k * 4)) else { break };
            let b = to.get(usize::from(i)).copied().unwrap_or(*a);
            self.marks.entry(*a).or_default().push(format!("<w:bookmarkStart w:id=\"{k}\" w:name=\"{}\"/>", esc(name)));
            self.marks.entry(b).or_default().push(format!("<w:bookmarkEnd w:id=\"{k}\"/>"));
        }
    }

    fn read_drawings(&mut self) {
        if self.old {
            for (k, entry) in [38, 39].into_iter().enumerate() {
                let Some(b) = self.pointer(entry) else { continue };
                let (cps, rest) = places(b, 6);
                for (i, cp) in cps.iter().enumerate().take(cps.len().saturating_sub(1)) {
                    if let Some(at) = i32_at(rest, i * 6).and_then(|v| usize::try_from(v).ok()) {
                        self.old_drawings[k].insert(*cp, at);
                    }
                }
            }
            for (k, entry) in [56, 58].into_iter().enumerate() {
                self.boxes[k] = self.pointer(entry).map(|b| places(b, 0).0).unwrap_or_default();
            }
            return;
        }
        for (k, entry) in [40, 41].into_iter().enumerate() {
            let Some(b) = self.pointer(entry) else { continue };
            let (cps, rest) = places(b, 26);
            for (i, cp) in cps.iter().enumerate().take(cps.len().saturating_sub(1)) {
                let v = |n: usize| i32_at(rest, i * 26 + n * 4);
                if let (Some(shape), Some(a), Some(b), Some(c), Some(d), Some(flags)) = (v(0), v(1), v(2), v(3), v(4), u16_at(rest, i * 26 + 20)) {
                    self.drawings[k].insert(*cp, Anchor { shape, edges: [a, b, c, d], flags });
                }
            }
        }
        for (k, entry) in [56, 58].into_iter().enumerate() {
            self.boxes[k] = self.pointer(entry).map(|b| places(b, 22).0).unwrap_or_default();
        }
        let Some(b) = self.pointer(50) else { return };
        let Some(top) = records(b, 0, b.len()).first().copied() else { return };
        records(b, top.body, top.end).iter().filter(|r| r.kind == 0xF00B).for_each(|r| self.usual.read(b, r));
        if let Some(store) = records(b, top.body, top.end).into_iter().find(|r| r.kind == 0xF001) {
            for r in records(b, store.body, store.end) {
                // The picture is in the main stream; the entry says where.
                let one = i32_at(b, r.body + 28).and_then(|o| usize::try_from(o).ok()).filter(|_| r.kind == 0xF007);
                self.store.push(one.and_then(|o| escher::blip_at(self.main, o)).or_else(|| escher::blip_in(b, &r)));
            }
        }
        // One byte says whether the drawing is in the main text (0) or in the headers.
        let mut q = top.end;
        while q + 9 < b.len() {
            let Some(d) = records(b, q + 1, b.len()).first().copied() else { break };
            for g in records(b, d.body, d.end).into_iter().filter(|r| r.kind == 0xF003) {
                self.collect(b, &g, 0);
            }
            q = d.end.max(q + 9);
        }
    }

    /// Notes the shapes of a group by their numbers.
    fn collect(&mut self, b: &[u8], g: &Rec, deep: usize) {
        for r in records(b, g.body, g.end) {
            let head = match r.kind {
                0xF004 => Some(r),
                0xF003 if deep < 4 => {
                    if deep > 0 {
                        self.collect(b, &r, deep + 1);
                    }
                    records(b, r.body, r.end).into_iter().find(|k| k.kind == 0xF004)
                }
                _ => None,
            };
            if let Some(id) = head.and_then(|h| records(b, h.body, h.end).into_iter().find(|k| k.kind == 0xF00A)).and_then(|f| i32_at(b, f.body)) {
                self.shapes.entry(id).or_insert((r, r.kind == 0xF003));
            }
        }
    }

    // ------------------------------------------------------------ settings of a place

    fn place(&self, cp: usize) -> Option<(usize, &Piece)> {
        let k = self.pieces.partition_point(|p| p.end <= cp);
        let p = self.pieces.get(k).filter(|p| p.cp <= cp)?;
        Some((p.at + (cp - p.cp) * if p.wide { 2 } else { 1 }, p))
    }

    fn find(list: &[Range], at: usize) -> Option<&Range> {
        let k = list.partition_point(|r| r.from <= at).checked_sub(1)?;
        list.get(k).filter(|r| at < r.to)
    }

    /// The settings of a letter, and the first letter after it that can have others.
    fn letter(&self, cp: usize) -> (Props, usize) {
        let mut p = Props::new();
        let Some((at, piece)) = self.place(cp) else { return (p, cp + 1) };
        let step = if piece.wide { 2 } else { 1 };
        let mut end = piece.end;
        if let Some(r) = Self::find(&self.chars, at) {
            settings(&r.data, &mut p);
            end = end.min(cp + (r.to - at).div_ceil(step));
        } else if let Some(r) = self.chars.get(self.chars.partition_point(|r| r.from <= at)) {
            end = end.min(cp + (r.from - at).div_ceil(step));
        }
        if !piece.props.is_empty() {
            settings(&piece.props, &mut p);
        }
        (p, end.max(cp + 1))
    }

    fn paragraph(&self, cp: usize) -> (u16, Props) {
        let mut p = Props::new();
        let Some((at, piece)) = self.place(cp) else { return (0, p) };
        let mut style = 0;
        if let Some(r) = Self::find(&self.paras, at) {
            style = r.style;
            settings(&r.data, &mut p);
            // Long settings are in the data stream.
            if let Some(o) = p.get(&0x6646).or(p.get(&0x6645)).and_then(|v| i32_at(v, 0)).and_then(|v| usize::try_from(v).ok()) {
                if let Some(n) = u16_at(self.data, o) {
                    settings(self.data.get(o + 2..o + 2 + usize::from(n)).unwrap_or(&[]), &mut p);
                }
            }
        }
        if !piece.props.is_empty() {
            settings(&piece.props, &mut p);
        }
        if let Some(v) = p.get(&0x4600) {
            style = word(v) as u16;
        }
        (style, p)
    }

    /// Whether a style has a yes-or-no setting on.
    fn style_has(&self, mut style: usize, op: u16) -> bool {
        for _ in 0..12 {
            let Some(Some(s)) = self.styles.get(style) else { return false };
            if let Some(v) = s.text.get(&op).and_then(|v| v.first()) {
                return v & 1 != 0;
            }
            style = s.base;
        }
        false
    }

    // ------------------------------------------------------------ settings as elements

    fn font(&self, v: Option<&Vec<u8>>) -> Option<&str> {
        self.fonts.get(word(v?) as usize).map(String::as_str).filter(|f| !f.is_empty())
    }

    /// The content of an rPr element. `style`: the style of the paragraph.
    fn letters(&self, p: &Props, style: usize) -> String {
        let mut x = String::new();
        let byte = |op: u16| p.get(&op).and_then(|v| v.first()).copied();
        if let Some(s) = p.get(&0x4A30).map(|v| word(v) as usize).filter(|s| *s != 10 && matches!(self.styles.get(*s), Some(Some(_)))) {
            let _ = write!(x, "<w:rStyle w:val=\"{}\"/>", self.style_id(s));
        }
        let mut f = String::new();
        for (op, name) in [(0x4A4F, "ascii"), (0x4A51, "hAnsi"), (0x4A50, "eastAsia"), (0x4A5E, "cs")] {
            if let Some(n) = self.font(p.get(&op)) {
                let _ = write!(f, " w:{name}=\"{}\"", esc(n));
            }
        }
        if !f.is_empty() {
            let _ = write!(x, "<w:rFonts{f}/>");
        }
        for (op, name) in [
            (0x0835, "b"), (0x085C, "bCs"), (0x0836, "i"), (0x085D, "iCs"), (0x083B, "caps"), (0x083A, "smallCaps"), (0x0837, "strike"), (0x2A53, "dstrike"), (0x0838, "outline"), (0x0839, "shadow"),
            (0x0858, "emboss"), (0x0854, "imprint"), (0x0875, "noProof"), (0x083C, "vanish"),
        ] {
            let on = match byte(op) {
                Some(0) => false,
                Some(1) => true,
                // The same as the style, and the other way round.
                Some(0x81) => !self.style_has(p.get(&0x4A30).map_or(style, |v| word(v) as usize), op) && !self.style_has(style, op),
                _ => continue,
            };
            let _ = write!(x, "<w:{name}{}/>", if on { "" } else { " w:val=\"0\"" });
        }
        if let Some(v) = p.get(&0x6870) {
            let _ = write!(x, "<w:color w:val=\"{}\"/>", color(v));
        } else if let Some(c) = byte(0x2A42).and_then(|c| COLORS.get(usize::from(c))) {
            let _ = write!(x, "<w:color w:val=\"{c}\"/>");
        }
        for (op, name) in [(0x8840, "spacing"), (0x4852, "w"), (0x484B, "kern"), (0x4845, "position"), (0x4A43, "sz"), (0x4A61, "szCs")] {
            if let Some(v) = p.get(&op) {
                let _ = write!(x, "<w:{name} w:val=\"{}\"/>", short(v));
            }
        }
        if let Some(h) = byte(0x2A0C).and_then(|c| HIGHLIGHTS.get(usize::from(c))) {
            let _ = write!(x, "<w:highlight w:val=\"{h}\"/>");
        }
        if let Some(u) = byte(0x2A3E) {
            let kind = match u {
                0 => "none",
                2 => "words",
                3 => "double",
                4 => "dotted",
                6 => "thick",
                7 => "dash",
                9 => "dotDash",
                10 => "dotDotDash",
                11 => "wave",
                20 => "dottedHeavy",
                23 => "dashedHeavy",
                25 => "dashDotHeavy",
                26 => "dashDotDotHeavy",
                27 => "wavyHeavy",
                39 => "dashLong",
                43 => "wavyDouble",
                55 => "dashLongHeavy",
                _ => "single",
            };
            let _ = write!(x, "<w:u w:val=\"{kind}\"");
            if let Some(c) = p.get(&0x6877) {
                let _ = write!(x, " w:color=\"{}\"", color(c));
            }
            x += "/>";
        }
        if let Some(b) = p.get(&0xCA72).or(p.get(&0x6865)).and_then(|v| border("bdr", v)) {
            x += &b;
        }
        if let Some(s) = p.get(&0xCA71).or(p.get(&0x4866)).and_then(|v| shading(v)) {
            x += &s;
        }
        match byte(0x2A48) {
            Some(1) => x += "<w:vertAlign w:val=\"superscript\"/>",
            Some(2) => x += "<w:vertAlign w:val=\"subscript\"/>",
            _ => {}
        }
        if byte(0x085A) == Some(1) {
            x += "<w:rtl/>";
        }
        x
    }

    /// The content of a pPr element. `own`: the style, for a paragraph and not a style.
    fn lines(&self, p: &Props, own: Option<u16>) -> String {
        let mut x = String::new();
        let byte = |op: u16| p.get(&op).and_then(|v| v.first()).copied();
        let num = |op: u16| p.get(&op).map(|v| short(v));
        if let Some(s) = own.filter(|s| *s != 0) {
            let _ = write!(x, "<w:pStyle w:val=\"{}\"/>", self.style_id(usize::from(s)));
        }
        for (op, name) in [(0x2406, "keepNext"), (0x2405, "keepLines"), (0x2407, "pageBreakBefore"), (0x2431, "widowControl")] {
            if let Some(v) = byte(op) {
                let _ = write!(x, "<w:{name}{}/>", if v != 0 { "" } else { " w:val=\"0\"" });
            }
        }
        if let Some(l) = p.get(&0x460B).map(|v| short(v)) {
            // Numbers from 0xF801 on keep a list off.
            if (0..=0x7FE).contains(&l) {
                let _ = write!(x, "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{l}\"/></w:numPr>", byte(0x260A).unwrap_or(0).min(8));
            }
        } else if let Some(l) = byte(0x260A).filter(|l| *l < 9 && own.is_none()) {
            let _ = write!(x, "<w:numPr><w:ilvl w:val=\"{l}\"/></w:numPr>");
        }
        if byte(0x240C) == Some(1) {
            x += "<w:suppressLineNumbers/>";
        }
        let mut b = String::new();
        for (new, old, name) in [(0xC64E, 0x6424, "top"), (0xC64F, 0x6425, "left"), (0xC650, 0x6426, "bottom"), (0xC651, 0x6427, "right"), (0xC652, 0x6428, "between")] {
            b += &p.get(&new).or(p.get(&old)).and_then(|v| border(name, v)).unwrap_or_default();
        }
        if !b.is_empty() {
            let _ = write!(x, "<w:pBdr>{b}</w:pBdr>");
        }
        x += &p.get(&0xC64D).or(p.get(&0x442D)).and_then(|v| shading(v)).unwrap_or_default();
        x += &self.tabs(p);
        if let Some(v) = byte(0x2441) {
            let _ = write!(x, "<w:bidi{}/>", if v != 0 { "" } else { " w:val=\"0\"" });
        }
        let mut s = String::new();
        for (op, name) in [(0xA413, "before"), (0xA414, "after")] {
            if let Some(v) = num(op) {
                let _ = write!(s, " w:{name}=\"{}\"", v.max(0));
            }
        }
        for (op, name) in [(0x245B, "beforeAutospacing"), (0x245C, "afterAutospacing")] {
            if let Some(v) = byte(op) {
                let _ = write!(s, " w:{name}=\"{v}\"");
            }
        }
        if let Some(v) = p.get(&0x6412) {
            let (h, many) = (short(v), word(&v[2.min(v.len())..]) != 0);
            let _ = write!(s, " w:line=\"{}\" w:lineRule=\"{}\"", h.abs(), if many { "auto" } else if h < 0 { "exact" } else { "atLeast" });
        }
        if !s.is_empty() {
            let _ = write!(x, "<w:spacing{s}/>");
        }
        let mut i = String::new();
        for (new, old, name) in [(0x845E, 0x840F, "left"), (0x845D, 0x840E, "right")] {
            if let Some(v) = num(new).or(num(old)) {
                let _ = write!(i, " w:{name}=\"{v}\"");
            }
        }
        if let Some(v) = num(0x8460).or(num(0x8411)) {
            let _ = if v < 0 { write!(i, " w:hanging=\"{}\"", -v) } else { write!(i, " w:firstLine=\"{v}\"") };
        }
        if !i.is_empty() {
            let _ = write!(x, "<w:ind{i}/>");
        }
        if let Some(v) = byte(0x246D) {
            let _ = write!(x, "<w:contextualSpacing{}/>", if v != 0 { "" } else { " w:val=\"0\"" });
        }
        // The older setting counts from the left; the newer one from the start of the line.
        let turned = byte(0x2441) == Some(1);
        if let Some(j) = byte(0x2461).or(byte(0x2403).map(|j| if turned && j == 0 { 2 } else if turned && j == 2 { 0 } else { j })) {
            let _ = write!(x, "<w:jc w:val=\"{}\"/>", ["left", "center", "right", "both", "distribute", "both", "both"].get(usize::from(j)).unwrap_or(&"both"));
        }
        if let Some(l) = byte(0x2640).filter(|l| *l < 9) {
            let _ = write!(x, "<w:outlineLvl w:val=\"{l}\"/>");
        }
        x
    }

    fn tabs(&self, p: &Props) -> String {
        let mut x = String::new();
        for (op, wide) in [(0xC60D, 0), (0xC615, 2)] {
            for v in each(p.get(&op)) {
                let gone = usize::from(v.first().copied().unwrap_or(0));
                for k in 0..gone {
                    if let Some(t) = v.get(1 + k * 2..3 + k * 2) {
                        let _ = write!(x, "<w:tab w:val=\"clear\" w:pos=\"{}\"/>", short(t));
                    }
                }
                let o = 1 + gone * (2 + wide);
                let n = usize::from(v.get(o).copied().unwrap_or(0));
                for k in 0..n {
                    let (Some(t), Some(kind)) = (v.get(o + 1 + k * 2..o + 3 + k * 2), v.get(o + 1 + n * 2 + k)) else { break };
                    let side = ["left", "center", "right", "decimal", "bar", "left", "num"][usize::from(kind & 7).min(6)];
                    let lead = ["none", "dot", "hyphen", "underscore", "heavy", "middleDot", "none", "none"][usize::from(kind >> 3 & 7)];
                    let _ = write!(x, "<w:tab w:val=\"{side}\" w:leader=\"{lead}\" w:pos=\"{}\"/>", short(t));
                }
            }
        }
        if x.is_empty() { x } else { format!("<w:tabs>{x}</w:tabs>") }
    }

    /// The ids of the styles: their names without spaces, as Word makes them.
    fn style_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (k, s) in self.styles.iter().enumerate() {
            let own = s.as_ref().map(|s| if (1..=9).contains(&s.usual) { format!("Heading{}", s.usual) } else { s.name.split(',').next().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect() });
            out.push(own.filter(|n| n.len() > 1 && !out.contains(n)).unwrap_or_else(|| format!("s{k}")));
        }
        out
    }

    fn style_id(&self, k: usize) -> &str {
        self.ids_of.get(k).map_or("", String::as_str)
    }

    fn styles_xml(&self) -> String {
        let mut x = format!("<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr>");
        let head = self.pointer(1).unwrap_or(&[]);
        let font = |k: usize| if self.early > 0 { Some(0) } else { u16_at(head, 2 + k) }.and_then(|f| self.fonts.get(usize::from(f))).filter(|f| !f.is_empty()).map_or("Times New Roman", |f| f.as_str());
        let _ = write!(x, "<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{1}\" w:eastAsia=\"{2}\" w:cs=\"{0}\"/><w:sz w:val=\"20\"/>", esc(font(12)), esc(font(16)), esc(font(14)));
        x += "</w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults>";
        for (k, s) in self.styles.iter().enumerate().filter_map(|(k, s)| Some((k, s.as_ref()?))) {
            let kind = match s.kind {
                1 => "paragraph",
                2 => "character",
                3 => "table",
                _ => continue,
            };
            // Styles that the program has get their usual names again; other names can follow a comma.
            let name = s.name.split(',').next().unwrap_or("");
            let _ = write!(x, "<w:style w:type=\"{kind}\" w:styleId=\"{}\"{}><w:name w:val=\"{}\"/>", self.style_id(k), if k == 0 || self.early == 0 && matches!(k, 10 | 11) { " w:default=\"1\"" } else { "" }, esc(&if k == 0 { "Normal".into() } else if (1..=9).contains(&s.usual) { format!("heading {}", s.usual) } else { name.to_string() }));
            if s.base < 0xFFF && s.base != k && matches!(self.styles.get(s.base), Some(Some(_))) {
                let _ = write!(x, "<w:basedOn w:val=\"{}\"/>", self.style_id(s.base));
            }
            if s.kind == 1 && s.next != k && matches!(self.styles.get(s.next), Some(Some(_))) {
                let _ = write!(x, "<w:next w:val=\"{}\"/>", self.style_id(s.next));
            }
            if s.kind == 1 {
                let _ = write!(x, "<w:pPr>{}</w:pPr>", self.lines(&s.para, None));
            }
            let _ = write!(x, "<w:rPr>{}</w:rPr>", self.letters(&s.text, s.base));
            if s.kind == 3 {
                let _ = write!(x, "<w:tblPr>{}</w:tblPr>", table_borders(&s.para));
            }
            x += "</w:style>";
        }
        x + "</w:styles>"
    }

    /// The lists; each list of the text (LFO) is a "num".
    fn numbering(&mut self) -> Option<String> {
        let at = usize::try_from(i32_at(self.main, 0x9A + 73 * 8)?).ok()?;
        self.pointer(73)?;
        let b = self.table.get(at..)?;
        let count = usize::from(u16_at(b, 0)?);
        let mut q = 2 + count * 28;
        let mut x = format!("<w:numbering {W}>");
        let mut known = Vec::new();
        for k in 0..count {
            let head = b.get(2 + k * 28..30 + k * 28)?;
            known.push(i32_at(head, 0)?);
            let levels = if head[26] & 1 != 0 { 1 } else { 9 };
            let _ = write!(x, "<w:abstractNum w:abstractNumId=\"{k}\"><w:multiLevelType w:val=\"{}\"/>", if levels == 1 { "singleLevel" } else { "multilevel" });
            for l in 0..levels {
                let Some(t) = self.level(b, &mut q, l) else { break };
                x += &t;
            }
            x += "</w:abstractNum>";
        }
        let b = self.pointer(74)?;
        let n = usize::try_from(i32_at(b, 0)?).ok()?.min(4_000);
        let mut q = 4 + n * 16;
        for k in 0..n {
            let (Some(id), Some(own)) = (i32_at(b, 4 + k * 16), b.get(4 + k * 16 + 12)) else { break };
            let Some(list) = known.iter().position(|i| *i == id) else { continue };
            self.lists += 1;
            let _ = write!(x, "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{list}\"/>", k + 1);
            q += 4;
            for _ in 0..*own {
                let (Some(start), Some(flags)) = (i32_at(b, q), i32_at(b, q + 4)) else { break };
                q += 8;
                let l = flags & 15;
                let _ = write!(x, "<w:lvlOverride w:ilvl=\"{l}\">");
                if flags & 0x10 != 0 && flags & 0x20 == 0 {
                    let _ = write!(x, "<w:startOverride w:val=\"{start}\"/>");
                }
                if flags & 0x20 != 0 {
                    x += &self.level(b, &mut q, l as usize).unwrap_or_default();
                }
                x += "</w:lvlOverride>";
            }
            x += "</w:num>";
        }
        Some(x + "</w:numbering>")
    }

    /// The number of a paragraph of Word 6 or 95, which has the look of the number itself.
    fn old_list(&mut self, p: &Props, style: u16) -> Option<String> {
        if !self.old {
            return None;
        }
        let of = self.styles.get(usize::from(style)).and_then(Option::as_ref);
        let get = |op: u16| p.get(&op).or_else(|| of?.para.get(&op)).cloned();
        let level = *get(0x25FF)?.first()?;
        let look = get(0xC63E)?;
        if level == 0 || look.len() < 20 {
            return None;
        }
        let k = self.old_lists.iter().position(|l| *l == look).unwrap_or_else(|| {
            self.old_lists.push(look);
            self.old_lists.len() - 1
        });
        Some(format!("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{}\"/></w:numPr>", k + 1))
    }

    fn old_numbering(&self) -> String {
        let mut x = format!("<w:numbering {W}>");
        for (k, l) in self.old_lists.iter().enumerate() {
            let (before, after) = (usize::from(l[1]), usize::from(l[2]));
            let text: Vec<char> = l.get(20..).unwrap_or(&[]).iter().map(|c| crate::office_logic::cp1252(*c)).collect();
            let part = |a: usize, b: usize| esc(&text.get(a.min(text.len())..b.min(text.len())).unwrap_or(&[]).iter().collect::<String>());
            let kind = number_kind(l[0]);
            // A bullet, or the number with the text around it.
            let label = if kind == "bullet" || l[0] == 11 { part(0, before.max(1)) } else { format!("{}%1{}", part(0, before), part(before, before + after)) };
            let kind = if l[0] == 11 { "bullet" } else { kind };
            let font = self.fonts.get(word(&l[6..]) as usize).filter(|f| kind == "bullet" && !f.is_empty()).map(|f| format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\"/>", esc(f))).unwrap_or_default();
            let _ = write!(
                x,
                "<w:abstractNum w:abstractNumId=\"{k}\"><w:multiLevelType w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"{}\"/><w:numFmt w:val=\"{kind}\"/><w:lvlText w:val=\"{label}\"/><w:lvlJc w:val=\"left\"/><w:rPr>{font}</w:rPr></w:lvl></w:abstractNum>",
                word(&l[10..]).max(if kind == "bullet" { 1 } else { 0 })
            );
        }
        for k in 0..self.old_lists.len() {
            let _ = write!(x, "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{k}\"/></w:num>", k + 1);
        }
        x + "</w:numbering>"
    }

    fn level(&self, b: &[u8], q: &mut usize, number: usize) -> Option<String> {
        let h = b.get(*q..*q + 28)?;
        let (texts, paras) = (usize::from(h[24]), usize::from(h[25]));
        *q += 28;
        let (mut pp, mut cp) = (Props::new(), Props::new());
        settings(b.get(*q..*q + paras)?, &mut pp);
        settings(b.get(*q + paras..*q + paras + texts)?, &mut cp);
        *q += paras + texts;
        let n = usize::from(u16_at(b, *q)?);
        let words = wide(b.get(*q + 2..*q + 2 + n * 2)?);
        *q += 2 + n * 2;
        let kind = number_kind(h[4]);
        let mut label = String::new();
        for c in words.chars() {
            match c {
                '\0'..='\u{8}' if kind != "bullet" => label += &format!("%{}", c as u32 + 1),
                c if c < ' ' => {}
                c => label.push(c),
            }
        }
        let legal = if h[5] & 4 != 0 { "<w:isLgl/>" } else { "" };
        let again = if h[5] & 8 != 0 { "<w:lvlRestart w:val=\"0\"/>" } else { "" };
        Some(format!(
            "<w:lvl w:ilvl=\"{number}\"><w:start w:val=\"{}\"/><w:numFmt w:val=\"{kind}\"/>{again}{legal}<w:suff w:val=\"{}\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"{}\"/><w:pPr>{}</w:pPr><w:rPr>{}</w:rPr></w:lvl>",
            i32_at(h, 0)?.clamp(0, 32_767),
            ["tab", "space", "nothing"].get(usize::from(h[15])).unwrap_or(&"tab"),
            esc(&label),
            ["left", "center", "right", "left"][usize::from(h[5] & 3)],
            self.lines(&pp, None),
            self.letters(&cp, usize::MAX)
        ))
    }

    // ------------------------------------------------------------ text

    /// The paragraphs of the letters `from..to`.
    fn split(&self, from: usize, to: usize, story: Story) -> Vec<Para> {
        let mut out = Vec::new();
        let ends: HashSet<usize> = if story == Story::Main { self.sections.iter().map(|s| s.0).collect() } else { HashSet::new() };
        let to = to.min(self.text.len());
        let mut start = from;
        // Cells of this row and of the row before, for a cut file that has lost the settings.
        let (mut now, mut before) = (0, 0);
        for i in from..to {
            let c = self.text[i];
            let last = i + 1 == to;
            if !(matches!(c, 7 | 13) || c == 12 && ends.contains(&(i + 1)) || last) {
                continue;
            }
            let (style, props) = self.paragraph(i);
            let on = |op: u16| props.get(&op).and_then(|v| v.first()).is_some_and(|v| *v != 0);
            let level = props.get(&0x6649).and_then(|v| i32_at(v, 0)).map_or(usize::from(on(0x2416)), |v| v.clamp(0, 20) as usize).max(usize::from(on(0x2416)));
            let lost = c == 7 && level == 0;
            let level = if lost { 1 } else { level };
            let row = if lost { now > 0 && now == before && start == i } else if level > 1 { on(0x244C) } else { level == 1 && on(0x2417) };
            let cell = !row && level > 0 && (c == 7 || on(0x244B));
            if level == 1 && row {
                (before, now) = (now, 0);
            } else if level == 1 && cell {
                now += 1;
            }
            out.push(Para { from: start, end: i, mark: c, level, style, props, row, cell });
            start = i + 1;
        }
        out
    }

    /// The elements of a list of paragraphs that are at `level` or deeper in tables.
    fn blocks(&mut self, list: &[Para], level: usize, story: Story, heads: &mut Vec<(String, bool, String)>) -> String {
        let mut x = String::new();
        let mut k = 0;
        while k < list.len() {
            if list[k].level > level && self.deep < 30 {
                let end = (k..list.len()).find(|i| list[*i].level <= level).unwrap_or(list.len());
                self.deep += 1;
                x += &self.table(&list[k..end], level + 1, story, heads);
                self.deep -= 1;
                k = end;
                // A table is followed by a paragraph in a cell and at the end.
                if k == list.len() && level > 0 {
                    x += "<w:p/>";
                }
            } else {
                x += &self.para(&list[k], story, heads);
                k += 1;
            }
        }
        x
    }

    fn table(&mut self, list: &[Para], level: usize, story: Story, heads: &mut Vec<(String, bool, String)>) -> String {
        // Rows of cells: each cell is a range of paragraphs.
        let mut rows: Vec<(Vec<std::ops::Range<usize>>, Option<usize>)> = Vec::new();
        let (mut cells, mut start) = (Vec::new(), 0);
        for (k, p) in list.iter().enumerate() {
            if p.level != level {
                continue;
            }
            if p.row {
                rows.push((std::mem::take(&mut cells), Some(k)));
                start = k + 1;
            } else if p.cell {
                cells.push(start..k + 1);
                start = k + 1;
            }
        }
        if start < list.len() {
            cells.push(start..list.len());
        }
        if !cells.is_empty() {
            rows.push((cells, None));
        }
        let looks: Vec<Row> = rows.iter().map(|r| r.1.map(|k| Row::read(&list[k].props)).unwrap_or_default()).collect();
        // The edges of all rows make the columns.
        let mut edges: Vec<i32> = looks.iter().flat_map(|r| r.edges.iter().copied()).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut grid: Vec<i32> = Vec::new();
        for e in edges {
            if grid.last().is_none_or(|g| e - g > 8) {
                grid.push(e);
            }
        }
        let column = |e: i32| grid.partition_point(|g| *g < e - 8);
        let first = looks.iter().find(|r| !r.edges.is_empty());
        let mut x = String::from("<w:tbl><w:tblPr>");
        if let Some(k) = rows.iter().find_map(|r| r.1) {
            let p = &list[k].props;
            if let Some(s) = p.get(&0x563A).map(|v| word(v) as usize).filter(|s| matches!(self.styles.get(*s), Some(Some(s)) if s.kind == 3)) {
                let _ = write!(x, "<w:tblStyle w:val=\"{}\"/>", self.style_id(s));
            }
            x += &floating(p);
            if p.get(&0x560B).is_some_and(|v| word(v) != 0) {
                x += "<w:bidiVisual/>";
            }
            let total = grid.last().zip(grid.first()).map_or(0, |(a, b)| a - b);
            let _ = write!(x, "<w:tblW w:w=\"{total}\" w:type=\"dxa\"/>");
            if let Some(j) = p.get(&0x548A).or(p.get(&0x5400)).map(|v| word(v)).filter(|j| (1..=2).contains(j)) {
                let _ = write!(x, "<w:jc w:val=\"{}\"/>", ["", "center", "right"][j as usize]);
            }
            let gap = p.get(&0x9602).map_or(0, |v| short(v)).clamp(0, 2_000);
            // The left edge of the row is where the text starts, less half of the space between cells.
            let left = grid.first().copied().unwrap_or(0) + gap;
            let _ = write!(x, "<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", left);
            x += &table_borders(p);
            x += "<w:tblLayout w:type=\"fixed\"/>";
            let mut side = [0, gap, 0, gap];
            for v in each(p.get(&0xD634)) {
                if let [_, _, which, 3, a, b] = v {
                    for (k, s) in side.iter_mut().enumerate().filter(|(k, _)| which >> k & 1 != 0) {
                        let _ = k;
                        *s = word(&[*a, *b]);
                    }
                }
            }
            let _ = write!(x, "<w:tblCellMar><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:tblCellMar>", side[0], side[1], side[2], side[3]);
        }
        x += "</w:tblPr><w:tblGrid>";
        for g in grid.windows(2) {
            let _ = write!(x, "<w:gridCol w:w=\"{}\"/>", g[1] - g[0]);
        }
        x += "</w:tblGrid>";
        for ((cells, end), look) in rows.iter().zip(&looks) {
            let own = if look.edges.is_empty() { first.unwrap_or(look) } else { look };
            x += "<w:tr><w:trPr>";
            if let Some(p) = end.map(|k| &list[k].props) {
                let on = |a: u16| p.get(&a).and_then(|v| v.first()).is_some_and(|v| *v != 0);
                if on(0x3466) || on(0x3403) {
                    x += "<w:cantSplit/>";
                }
                if on(0x3404) {
                    x += "<w:tblHeader/>";
                }
                if let Some(h) = p.get(&0x9407).map(|v| short(v)).filter(|h| *h != 0) {
                    let _ = write!(x, "<w:trHeight w:val=\"{}\" w:hRule=\"{}\"/>", h.abs(), if h < 0 { "exact" } else { "atLeast" });
                }
            }
            let before = own.edges.first().map_or(0, |e| column(*e));
            if before > 0 {
                let _ = write!(x, "<w:gridBefore w:val=\"{before}\"/>");
            }
            x += "</w:trPr>";
            for (k, range) in cells.iter().enumerate() {
                let c = own.cells.get(k);
                // Cells that are joined to the one on the left have nothing in them.
                if c.is_some_and(|c| c.flags & 2 != 0) && k > 0 {
                    continue;
                }
                let mut to = k + 1;
                while own.cells.get(to).is_some_and(|c| c.flags & 2 != 0) {
                    to += 1;
                }
                let (a, b) = (own.edges.get(k).copied().unwrap_or(0), own.edges.get(to).copied().unwrap_or(0));
                let span = column(b).saturating_sub(column(a)).clamp(1, 63);
                let _ = write!(x, "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>", (b - a).max(0));
                if span > 1 {
                    let _ = write!(x, "<w:gridSpan w:val=\"{span}\"/>");
                }
                if let Some(c) = c {
                    x += &c.element();
                }
                x += "</w:tcPr>";
                let inner = self.blocks(&list[range.clone()], level, story, heads);
                x += if inner.is_empty() { "<w:p/>" } else { &inner };
                x += "</w:tc>";
            }
            if cells.is_empty() {
                x += "<w:tc><w:p/></w:tc>";
            }
            x += "</w:tr>";
        }
        x + "</w:tbl>"
    }

    fn para(&mut self, p: &Para, story: Story, heads: &mut Vec<(String, bool, String)>) -> String {
        let mut x = String::from("<w:p><w:pPr>");
        x += &self.lines(&p.props, Some(p.style));
        // A frame says all of itself, so one that changes a part of its style's frame has the rest from there.
        const FRAME: [u16; 9] = [0x8418, 0x8419, 0x841A, 0x442B, 0x442C, 0x842E, 0x842F, 0x2423, 0x261B];
        if FRAME.iter().any(|k| p.props.contains_key(k)) {
            let mut all: Props = p.props.iter().filter(|(k, _)| FRAME.contains(k)).map(|(k, v)| (*k, v.clone())).collect();
            let mut style = usize::from(p.style);
            for _ in 0..12 {
                let Some(Some(s)) = self.styles.get(style) else { break };
                for k in FRAME {
                    if let (None, Some(v)) = (all.get(&k), s.para.get(&k)) {
                        all.insert(k, v.clone());
                    }
                }
                style = s.base;
            }
            x += &frame(&all);
        }
        if let Some(n) = self.old_list(&p.props, p.style) {
            x += &n;
        }
        let (mark, _) = self.letter(p.end);
        let _ = write!(x, "<w:rPr>{}</w:rPr>", self.letters(&mark, usize::from(p.style)));
        // The last section is at the end of the body.
        if story == Story::Main {
            if let Some(k) = self.sections.iter().position(|s| s.0 == p.end + 1).filter(|k| k + 1 < self.sections.len()) {
                x += &self.section(k, heads);
            }
        }
        x += "</w:pPr>";
        let end = if matches!(p.mark, 7 | 12 | 13) { p.end } else { p.end + 1 };
        x += &self.runs(p.from, end, usize::from(p.style), story);
        x + "</w:p>"
    }

    /// The runs of the letters `from..to` in one paragraph.
    fn runs(&mut self, from: usize, to: usize, style: usize, story: Story) -> String {
        let mut x = String::new();
        let mut cp = from;
        while cp < to {
            let (p, end) = self.letter(cp);
            let mut end = end.min(to);
            if let Some((next, _)) = self.marks.range(cp + 1..end).next().filter(|_| story == Story::Main) {
                end = *next;
            }
            if story == Story::Main {
                for m in self.marks.get(&cp).into_iter().flatten() {
                    x += m;
                }
            }
            let look = self.letters(&p, style);
            let byte = |op: u16| p.get(&op).and_then(|v| v.first()).copied().unwrap_or(0);
            let special = byte(0x0855) == 1;
            // Tracked changes.
            let who = |a: u16, d: u16| {
                let name = p.get(&a).and_then(|v| self.authors.get(word(v) as usize)).cloned().unwrap_or_default();
                format!("w:id=\"{cp}\" w:author=\"{}\"{}", esc(&name), p.get(&d).and_then(|v| date(i32_at(v, 0)?)).map(|d| format!(" w:date=\"{d}\"")).unwrap_or_default())
            };
            let (new, gone) = (byte(0x0801) == 1, byte(0x0800) == 1);
            if new {
                let _ = write!(x, "<w:ins {}>", who(0x4804, 0x6805));
            }
            if gone {
                let _ = write!(x, "<w:del {}>", who(0x4863, 0x6864));
            }
            let open = format!("<w:r><w:rPr>{look}</w:rPr>");
            x += &open;
            let mut words: Vec<u16> = Vec::new();
            let field = self.fields(from, cp);
            let mut inside = field;
            for i in cp..end {
                let c = self.text[i];
                let other: Option<String> = match c {
                    0x13 => {
                        inside = true;
                        Some(match self.form(i) {
                            Some(f) => format!("<w:fldChar w:fldCharType=\"begin\">{f}</w:fldChar>"),
                            None => "<w:fldChar w:fldCharType=\"begin\"/>".into(),
                        })
                    }
                    0x14 => {
                        inside = false;
                        Some("<w:fldChar w:fldCharType=\"separate\"/>".into())
                    }
                    0x15 => {
                        inside = self.fields(from, i + 1);
                        Some("<w:fldChar w:fldCharType=\"end\"/>".into())
                    }
                    0x09 => Some("<w:tab/>".into()),
                    0x0B => Some("<w:br/>".into()),
                    0x0C => Some("<w:br w:type=\"page\"/>".into()),
                    0x0E => Some("<w:br w:type=\"column\"/>".into()),
                    0x1E => Some("<w:noBreakHyphen/>".into()),
                    0x1F => Some("<w:softHyphen/>".into()),
                    0x01 if special => Some(self.picture(&p).unwrap_or_default()),
                    0x02 if special => Some(self.note(i, story)),
                    0x05 if special => Some(self.notes[2].iter().position(|n| *n == i).filter(|_| story == Story::Main).map(|n| format!("<w:commentReference w:id=\"{n}\"/>")).unwrap_or_default()),
                    0x08 if special => {
                        let head = usize::from(story != Story::Main);
                        let at = i - if head == 1 { self.starts[2] } else { 0 };
                        // In a field that holds a shape in the line, the picture of it comes next.
                        let inline = self.text.get(i + 1) == Some(&1) && i > 0 && self.text[i - 1] == 0x14;
                        if let Some(o) = self.old_drawings[head].get(&at) {
                            Some(self.old_drawing(*o, head))
                        } else {
                            self.drawings[head].get(&at).cloned().and_then(|a| self.drawing(&a, head, inline)).or(Some(String::new()))
                        }
                    }
                    0x28 if special && p.contains_key(&0x6A09) => {
                        let v = &p[&0x6A09];
                        self.fonts.get(word(v) as usize).map(|f| format!("<w:sym w:font=\"{}\" w:char=\"{:04X}\"/>", esc(f), word(&v[2..])))
                    }
                    0x03 | 0x04 if special => Some(String::new()),
                    NOTHING => None,
                    c if c < 0x20 => {
                        // A note with a mark of its own has the mark as text.
                        Some(String::new())
                    }
                    _ => {
                        // A note with a sign that a person typed.
                        if story == Story::Main && !special {
                            for (k, tag) in [(0, "footnote"), (1, "endnote")] {
                                if let Some(n) = self.notes[k].iter().position(|n| *n == i) {
                                    flush(&mut words, inside, gone, &mut x);
                                    let _ = write!(x, "<w:{tag}Reference w:id=\"{}\" w:customMarkFollows=\"1\"/>", n + 1);
                                }
                            }
                        }
                        words.push(c);
                        None
                    }
                };
                if let Some(o) = other {
                    let was = if matches!(c, 0x13..=0x15) { matches!(c, 0x14) || (c == 0x13 && self.fields(from, i)) || (c == 0x15 && self.fields(from, i)) } else { inside };
                    flush(&mut words, was, gone, &mut x);
                    if matches!(c, 0x13..=0x15) {
                        // A mark of a field stands in a run of its own.
                        let _ = write!(x, "</w:r>{open}{o}</w:r>{open}");
                    } else {
                        x += &o;
                    }
                }
            }
            flush(&mut words, inside, gone, &mut x);
            x += "</w:r>";
            if gone {
                x += "</w:del>";
            }
            if new {
                x += "</w:ins>";
            }
            cp = end;
        }
        if story == Story::Main {
            for m in self.marks.get(&to).into_iter().flatten().filter(|m| m.contains("End")) {
                x += m;
            }
        }
        x
    }

    /// Whether the letter at `cp` is in the instruction of a field that began in this paragraph.
    fn fields(&self, from: usize, cp: usize) -> bool {
        let mut open: Vec<bool> = Vec::new();
        for c in &self.text[from.min(cp)..cp] {
            match c {
                0x13 => open.push(true),
                0x14 => {
                    if let Some(o) = open.last_mut() {
                        *o = false;
                    }
                }
                0x15 => {
                    open.pop();
                }
                _ => {}
            }
        }
        open.last().copied().unwrap_or(false)
    }

    /// What a form field that starts at `cp` holds: whether its box is ticked, its lines, its usual text.
    fn form(&self, cp: usize) -> Option<String> {
        let len = self.text[cp + 1..].iter().take(400).position(|c| matches!(c, 0x13..=0x15 | 0x0D))?;
        let at = (cp + 1..cp + 1 + len).find(|i| self.text[*i] == 1)?;
        let (p, _) = self.letter(at);
        if p.get(&0x0806).and_then(|v| v.first()) != Some(&1) {
            return None;
        }
        let from = usize::try_from(i32_at(p.get(&0x6A03)?, 0)?).ok()?;
        let b = self.data.get(from..)?;
        let b = b.get(usize::from(u16_at(b, 4)?)..usize::try_from(i32_at(b, 0)?).ok()?.min(b.len()))?;
        if i32_at(b, 0)? != -1 {
            return None;
        }
        let bits = u16_at(b, 4)?;
        let mut q = 10;
        // A text: its length, its letters, a zero.
        let text = |q: &mut usize| {
            let n = usize::from(u16_at(b, *q)?);
            let t = wide(b.get(*q + 2..*q + 2 + n * 2)?);
            *q += 4 + n * 2;
            Some(t)
        };
        let name = esc(&text(&mut q)?);
        let (kind, now) = (bits & 3, bits >> 2 & 31);
        let usual = if kind == 0 {
            esc(&text(&mut q)?)
        } else {
            q += 2;
            u16_at(b, q - 2)?.to_string()
        };
        let body = match kind {
            0 => format!("<w:textInput><w:default w:val=\"{usual}\"/></w:textInput>"),
            1 => {
                let set = if now < 25 { format!("<w:checked w:val=\"{}\"/>", now & 1) } else { String::new() };
                format!("<w:checkBox><w:sizeAuto/><w:default w:val=\"{usual}\"/>{set}</w:checkBox>")
            }
            _ => {
                for _ in 0..5 {
                    text(&mut q)?;
                }
                // The lines: a mark, their count, no data beside each.
                let count = i32_at(b, q + 2)?.clamp(0, 100);
                q += 8;
                let mut lines = String::new();
                for _ in 0..count {
                    let n = usize::from(u16_at(b, q)?);
                    let _ = write!(lines, "<w:listEntry w:val=\"{}\"/>", esc(&wide(b.get(q + 2..q + 2 + n * 2)?)));
                    q += 2 + n * 2;
                }
                let set = if now < 25 { format!("<w:result w:val=\"{now}\"/>") } else { String::new() };
                format!("<w:ddList>{set}<w:default w:val=\"{usual}\"/>{lines}</w:ddList>")
            }
        };
        Some(format!("<w:ffData><w:name w:val=\"{name}\"/><w:enabled/><w:calcOnExit w:val=\"0\"/>{body}</w:ffData>"))
    }

    fn note(&self, cp: usize, story: Story) -> String {
        if story != Story::Main {
            // The number at the start of the note itself.
            let end = cp >= self.starts[5] && cp < self.starts[6];
            return if end { "<w:endnoteRef/>".into() } else if cp >= self.starts[1] && cp < self.starts[2] { "<w:footnoteRef/>".into() } else { String::new() };
        }
        for (k, tag) in [(0, "footnote"), (1, "endnote")] {
            if let Some(n) = self.notes[k].iter().position(|n| *n == cp) {
                return format!("<w:{tag}Reference w:id=\"{}\"/>", n + 1);
            }
        }
        String::new()
    }

    /// Notes and comments: `k` 0 footnotes, 1 endnotes, 2 comments.
    fn notes_xml(&mut self, k: usize, all: &str, one: &str) -> Option<String> {
        let start = self.starts[[1, 5, 4][k]];
        let ends = places(self.pointer([3, 47, 5][k])?, 0).0;
        let atom = self.comment_size();
        let (initials, who) = if k == 2 { (self.pointer(4).map(|b| places(b, atom).1).unwrap_or(&[]), self.pointer(36).unwrap_or(&[])) } else { (&[][..], &[][..]) };
        let mut names = Vec::new();
        let mut q = 0;
        if self.old {
            names = short_strings(who);
        }
        while let Some(n) = u16_at(who, q).map(usize::from).filter(|_| !self.old) {
            names.push(who.get(q + 2..q + 2 + n * 2).map(wide).unwrap_or_default());
            q += 2 + n * 2;
        }
        let mut x = format!("<w:{all} {W}>");
        for n in 0..self.notes[k].len().min(20_000) {
            let (Some(a), Some(b)) = (ends.get(n), ends.get(n + 1)) else { break };
            if k == 2 {
                let e = initials.get(n * atom..(n + 1) * atom).unwrap_or(&[]);
                let short = if self.old { short_strings(e.get(..10).unwrap_or(&[])).into_iter().next().unwrap_or_default() } else { wide(e.get(2..2 + usize::from(u16_at(e, 0).unwrap_or(0)).min(9) * 2).unwrap_or(&[])) };
                let name = u16_at(e, if self.old { 10 } else { 20 }).and_then(|i| names.get(usize::from(i))).cloned().unwrap_or_else(|| short.clone());
                let _ = write!(x, "<w:comment w:id=\"{n}\" w:author=\"{}\" w:initials=\"{}\">", esc(&name), esc(&short));
            } else {
                let _ = write!(x, "<w:{one} w:id=\"{}\">", n + 1);
            }
            let list = self.split(start + a, start + b, Story::Other);
            x += &self.blocks(&list, 0, Story::Other, &mut Vec::new());
            let _ = write!(x, "</w:{one}>");
        }
        Some(x + &format!("</w:{all}>"))
    }

    // ------------------------------------------------------------ pages

    fn body(&mut self, heads: &mut Vec<(String, bool, String)>) -> String {
        let end = self.starts[1].min(self.text.len());
        let list = self.split(0, end, Story::Main);
        let mut x = format!("<w:document {W}><w:body>");
        x += &self.blocks(&list, 0, Story::Main, heads);
        if let Some(k) = self.sections.len().checked_sub(1) {
            x += &self.section(k, heads);
        }
        x + "</w:body></w:document>"
    }

    fn section(&mut self, k: usize, heads: &mut Vec<(String, bool, String)>) -> String {
        let p = self.sections[k].1.clone();
        let num = |op: u16| p.get(&op).map(|v| short(v));
        let size = |op: u16, usual: i32| p.get(&op).map_or(usual, |v| word(v));
        let byte = |op: u16| p.get(&op).and_then(|v| v.first()).copied();
        let mut x = String::from("<w:sectPr>");
        // Six stories for each section, after the six of the lines over notes.
        let own = self.headers.get(k).copied().unwrap_or_default();
        for (n, (foot, kind)) in [(false, "even"), (false, "default"), (true, "even"), (true, "default"), (false, "first"), (true, "first")].into_iter().enumerate() {
            let Some((a, b)) = own[n] else { continue };
            // The last paragraph mark is only a guard. Word 1 and 2 have it only after an empty paragraph.
            let (from, mut to) = (self.starts[2] + a, self.starts[2] + b);
            if self.early == 0 {
                to -= 1;
            } else if to > from + 2 && self.text.get(to - 4..to) == Some(&[NOTHING, 13, NOTHING, 13]) {
                to -= 2;
            }
            let list = self.split(from, to, Story::Other);
            let tag = if foot { "ftr" } else { "hdr" };
            let inner = self.blocks(&list, 0, Story::Other, &mut Vec::new());
            let id = format!("{}{}", if foot { "footer" } else { "header" }, heads.len() + 1);
            let _ = write!(x, "<w:{}Reference w:type=\"{kind}\" r:id=\"{id}\"/>", if foot { "footer" } else { "header" });
            heads.push((id, foot, format!("<w:{tag} {W}>{inner}</w:{tag}>")));
        }
        let kind = ["continuous", "nextColumn", "nextPage", "evenPage", "oddPage"].get(usize::from(byte(0x3009).unwrap_or(2))).unwrap_or(&"nextPage");
        let _ = write!(x, "<w:type w:val=\"{kind}\"/>");
        let (w, h) = (size(0xB01F, 12_240), size(0xB020, 15_840));
        let _ = write!(x, "<w:pgSz w:w=\"{w}\" w:h=\"{h}\"{}/>", if byte(0x301D) == Some(2) { " w:orient=\"landscape\"" } else { "" });
        let _ = write!(
            x,
            "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"{}\"/>",
            num(0x9023).unwrap_or(1_440),
            size(0xB022, 1_800),
            num(0x9024).unwrap_or(1_440),
            size(0xB021, 1_800),
            size(0xB017, 720),
            size(0xB018, 720),
            size(0xB025, 0)
        );
        let mut b = String::new();
        for (new, old, name) in [(0xD234, 0x702B, "top"), (0xD235, 0x702C, "left"), (0xD236, 0x702D, "bottom"), (0xD237, 0x702E, "right")] {
            b += &p.get(&new).or(p.get(&old)).and_then(|v| border(name, v)).unwrap_or_default();
        }
        if !b.is_empty() {
            let _ = write!(x, "<w:pgBorders w:offsetFrom=\"{}\">{b}</w:pgBorders>", if num(0x522F).unwrap_or(0) >> 5 & 7 == 1 { "page" } else { "text" });
        }
        if byte(0x3011) == Some(1) || p.contains_key(&0x300E) {
            let _ = write!(x, "<w:pgNumType w:fmt=\"{}\"", number_kind(byte(0x300E).unwrap_or(0)));
            if byte(0x3011) == Some(1) {
                let _ = write!(x, " w:start=\"{}\"", size(0x501C, 1));
            }
            x += "/>";
        }
        let columns = size(0x500B, 0) + 1;
        if columns > 1 {
            let _ = write!(x, "<w:cols w:num=\"{}\" w:space=\"{}\"{}/>", columns.min(45), size(0x900C, 720), if byte(0x3019) == Some(1) { " w:sep=\"1\"" } else { "" });
        }
        if let Some(v) = byte(0x301A).filter(|v| (1..4).contains(v)) {
            let _ = write!(x, "<w:vAlign w:val=\"{}\"/>", ["", "center", "both", "bottom"][usize::from(v)]);
        }
        if byte(0x300A) == Some(1) {
            x += "<w:titlePg/>";
        }
        x + "</w:sectPr>"
    }

    // ------------------------------------------------------------ pictures and drawings

    fn keep(&mut self, b: Blip) -> usize {
        self.media.push(b);
        self.media.len() - 1
    }

    /// A picture in the line of text; its data has a head with its size.
    fn picture(&mut self, p: &Props) -> Option<String> {
        if p.get(&0x0806).or(p.get(&0x080A)).and_then(|v| v.first()) == Some(&1) {
            return None;
        }
        let at = usize::try_from(i32_at(p.get(&0x6A03)?, 0)?).ok()?;
        let b = self.data.get(at..)?;
        let (size, head) = (usize::try_from(i32_at(b, 0)?).ok()?, usize::from(u16_at(b, 4)?));
        let b = b.get(..size.min(b.len()))?;
        let v = |o: usize| u16_at(b, o).map_or(0.0, |v| f64::from(v as i16));
        let kind = u16_at(b, 6)?;
        let (w, h) = (v(0x1C) * v(0x20) / 1000.0, v(0x1E) * v(0x22) / 1000.0);
        let mut o = head;
        if kind == 0x66 {
            o += 1 + usize::from(*b.get(o)?);
        }
        let mut crop = String::new();
        let mut blip = None;
        let (mut shape, mut line) = (None, None);
        for r in records(b, o, b.len()) {
            if r.kind == 0xF004 {
                let mut q = escher::Props::default();
                records(b, r.body, r.end).iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(b, k));
                crop = escher::crop(&q);
                line = Some((r, q.clone()));
                shape = Some(q);
            } else if let Some(k) = escher::blip_in(b, &r) {
                blip = Some(k);
            }
        }
        if blip.is_none() && matches!(kind, 1..=8) {
            // An old drawing without a head of its own.
            let d = b.get(head..)?;
            let mut f = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0];
            for n in [v(0x1C) as i16, v(0x1E) as i16, 1440, 0, 0] {
                f.extend_from_slice(&n.to_le_bytes());
            }
            let sum = f.chunks_exact(2).fold(0u16, |a, c| a ^ u16::from_le_bytes([c[0], c[1]]));
            f.extend_from_slice(&sum.to_le_bytes());
            f.extend_from_slice(d);
            blip = Some((f, "wmf".into()));
        }
        if let Some((r, q)) = line.filter(|(_, q)| blip.is_none() && q.flag(0x3BF, 11) == Some(true)) {
            // A line over the page, as a page of the web has it.
            let (w, h) = (w * 635.0, q.get(0x395).map_or(h, f64::from).max(5.0) * 635.0);
            let content = self.shape(b, &r, w, h, None, 0)?;
            self.ids += 1;
            return Some(format!(
                "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w:.0}\" cy=\"{h:.0}\"/><wp:docPr id=\"{0}\" name=\"Line {0}\" descr=\"\"/><a:graphic>{content}</a:graphic></wp:inline></w:drawing>",
                self.ids
            ));
        }
        // The size is that of the whole picture; what is cut off goes away from it.
        let cut = |a: u16, b: u16| {
            let q = shape.as_ref();
            1.0 - [a, b].iter().filter_map(|k| q?.get(*k)).map(|v| f64::from(v) / 65536.0).sum::<f64>()
        };
        let (w, h) = ((w * cut(0x102, 0x103) * 635.0).max(1.0), (h * cut(0x100, 0x101) * 635.0).max(1.0));
        let id = self.keep(blip?);
        self.ids += 1;
        let words = shape.as_ref().and_then(|q| q.text(0x381)).unwrap_or_default();
        Some(format!(
            "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w:.0}\" cy=\"{h:.0}\"/><wp:docPr id=\"{0}\" name=\"Picture {0}\" descr=\"{1}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">{2}</a:graphicData></a:graphic></wp:inline></w:drawing>",
            self.ids,
            esc(&words),
            picture_element(id, &crop, w, h, "")
        ))
    }

    /// A drawing on the page.
    fn drawing(&mut self, a: &Anchor, head: usize, inline: bool) -> Option<String> {
        self.left = self.left.checked_sub(100)?;
        let (r, group) = *self.shapes.get(&a.shape)?;
        if self.deep > 20 {
            return None;
        }
        let [l, t, rr, b] = a.edges.map(|v| f64::from(v) * 635.0);
        let (w, h) = ((rr - l).max(0.0), (b - t).max(0.0));
        let tbl = self.pointer(50)?;
        let first = if group { records(tbl, r.body, r.end).into_iter().find(|k| k.kind == 0xF004)? } else { r };
        let own = records(tbl, first.body, first.end);
        let mut q = self.usual.clone();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(tbl, k));
        if q.flag(0x3BF, 1) == Some(true) {
            return None;
        }
        self.deep += 1;
        let content = if group { self.group(tbl, &r, w, h, head) } else { self.shape(tbl, &r, w, h, None, head) };
        self.deep -= 1;
        let content = content?;
        if inline {
            self.ids += 1;
            return Some(format!(
                "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w:.0}\" cy=\"{h:.0}\"/><wp:docPr id=\"{0}\" name=\"Shape {0}\" descr=\"{1}\"/><a:graphic>{content}</a:graphic></wp:inline></w:drawing>",
                self.ids,
                esc(&q.text(0x381).unwrap_or_default())
            ));
        }
        // From what the place counts: the newer settings, else the marks of the anchor.
        let from = |new: u16, marks: u16, names: [&'static str; 4]| q.get(new).and_then(|v| usize::try_from(v).ok()).and_then(|v| names.get(v).copied()).unwrap_or(["page", names[0], names[2]].get(usize::from(marks & 3)).copied().unwrap_or("page"));
        let (across, down) = (from(0x390, 0, ["margin", "page", "column", "character"]), from(0x392, 0, ["margin", "page", "paragraph", "line"]));
        let across = if q.get(0x390).is_some() { across } else { ["margin", "page", "column", "column"][usize::from(a.flags >> 1 & 3)] };
        let down = if q.get(0x392).is_some() { down } else { ["margin", "page", "paragraph", "paragraph"][usize::from(a.flags >> 3 & 3)] };
        let side = |id: u16, names: [&str; 6]| q.get(id).and_then(|v| usize::try_from(v).ok()).and_then(|v| names.get(v).copied()).filter(|n| !n.is_empty()).map(|n| format!("<wp:align>{n}</wp:align>"));
        let x_at = side(0x38F, ["", "left", "center", "right", "inside", "outside"]).unwrap_or_else(|| format!("<wp:posOffset>{l:.0}</wp:posOffset>"));
        let y_at = side(0x391, ["", "top", "center", "bottom", "inside", "outside"]).unwrap_or_else(|| format!("<wp:posOffset>{t:.0}</wp:posOffset>"));
        let which = ["bothSides", "left", "right", "largest"][usize::from(a.flags >> 9 & 3)];
        let wrap = match a.flags >> 5 & 15 {
            1 => "<wp:wrapTopAndBottom/>".to_string(),
            3 => "<wp:wrapNone/>".to_string(),
            _ => format!("<wp:wrapSquare wrapText=\"{which}\"/>"),
        };
        let behind = q.flag(0x3BF, 5) == Some(true) || a.flags & 0x4000 != 0;
        let gap = |id: u16, usual: i32| q.get(id).unwrap_or(usual).clamp(0, 10_000_000);
        self.ids += 1;
        Some(format!(
            "<w:drawing><wp:anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" simplePos=\"0\" relativeHeight=\"{}\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"{across}\">{x_at}</wp:positionH><wp:positionV relativeFrom=\"{down}\">{y_at}</wp:positionV><wp:extent cx=\"{w:.0}\" cy=\"{h:.0}\"/>{wrap}<wp:docPr id=\"{4}\" name=\"{6}\" descr=\"{7}\"/><a:graphic>{content}</a:graphic></wp:anchor></w:drawing>",
            gap(0x385, 0),
            gap(0x387, 0),
            gap(0x384, 114_300),
            gap(0x386, 114_300),
            self.ids,
            u8::from(behind),
            esc(&q.text(0x380).unwrap_or_else(|| format!("Shape {}", self.ids))),
            esc(&q.text(0x381).unwrap_or_default()),
        ))
    }

    /// A drawing of Word 6 or 95: shapes one after the other, each at its place in the drawing.
    fn old_drawing(&mut self, at: usize, head: usize) -> String {
        const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
        let mut out = String::new();
        let main = self.main;
        let Some(size) = u16_at(main, at + 2).map(usize::from) else { return out };
        let Some(b) = main.get(at..at + size) else { return out };
        let (across, down) = (b.get(4).copied().unwrap_or(0), b.get(5).copied().unwrap_or(0));
        let (across, down) = (["margin", "page", "column", "column"][usize::from(across & 3)], ["margin", "page", "paragraph", "paragraph"][usize::from(down & 3)]);
        let high = u16_at(b, 6).unwrap_or(0);
        let mut groups: Vec<(f64, f64)> = vec![(0.0, 0.0)];
        let mut q = 10;
        // A colour: red, green, blue, or a number of the list.
        let paint = |v: &[u8]| match v {
            [n, _, _, k, ..] if k & 1 != 0 => COLORS.get(usize::from(*n)).filter(|c| **c != "auto").copied().unwrap_or("000000").to_string(),
            [r, g, b, ..] => format!("{r:02X}{g:02X}{b:02X}"),
            _ => "000000".into(),
        };
        while let (Some(kind), Some(len)) = (u16_at(b, q).map(|k| k & 0xFF), u16_at(b, q + 2).map(usize::from)) {
            if len < 12 || self.left == 0 {
                break;
            }
            self.left -= 1;
            let d = b.get(q..(q + len).min(b.len())).unwrap_or(&[]);
            q += len;
            let v = |o: usize| u16_at(d, o).map_or(0.0, |v| f64::from(v as i16));
            let base = groups.last().copied().unwrap_or_default();
            let (x, y, w, h) = (base.0 + v(4), base.1 + v(6), v(8), v(10));
            if kind == 0 {
                groups.push((x, y));
                continue;
            }
            if kind == 8 {
                groups.pop();
                continue;
            }
            // Where the line starts, then the fill after it.
            let l = if kind == 1 { 20 } else { 12 };
            let (shade, bits) = (l + 8, match kind {
                1 => 0,
                6 => 12 + 8 + 10 + 2 + 6,
                _ => 12 + 8 + 10 + 6,
            });
            let round = matches!(kind, 2 | 3) && u16_at(d, bits).unwrap_or(0) & 1 != 0;
            let mut arc = String::new();
            let form = match kind {
                1 => {
                    let flip = |a: f64, b: f64| b < a;
                    if flip(v(12), v(16)) != flip(v(14), v(18)) {
                        arc = " flipV=\"1\"".into();
                    }
                    "<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>".to_string()
                }
                2 | 3 if round => "<a:prstGeom prst=\"roundRect\"><a:avLst/></a:prstGeom>".into(),
                2 | 3 => "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into(),
                5 => "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>".into(),
                4 => {
                    let (left, up) = (d.get(36).is_some_and(|b| b & 1 != 0), d.get(37).is_some_and(|b| b & 1 != 0));
                    arc = format!("{}{}", if left { " flipH=\"1\"" } else { "" }, if up { "" } else { " flipV=\"1\"" });
                    "<a:custGeom><a:avLst/><a:pathLst><a:path w=\"100\" h=\"100\" fill=\"none\"><a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo><a:arcTo wR=\"100\" hR=\"100\" stAng=\"16200000\" swAng=\"5400000\"/></a:path></a:pathLst></a:custGeom>".into()
                }
                6 => {
                    let many = u16_at(d, bits).unwrap_or(0);
                    let points: Vec<(f64, f64)> = (0..usize::from(many >> 1)).map_while(|k| Some((f64::from(u16_at(d, bits + 2 + k * 4)? as i16), f64::from(u16_at(d, bits + 4 + k * 4)? as i16)))).collect();
                    let mut p = String::new();
                    for (k, (x, y)) in points.iter().enumerate() {
                        let tag = if k == 0 { "moveTo" } else { "lnTo" };
                        let _ = write!(p, "<a:{tag}><a:pt x=\"{x:.0}\" y=\"{y:.0}\"/></a:{tag}>");
                    }
                    if many & 1 != 0 {
                        p += "<a:close/>";
                    }
                    format!("<a:custGeom><a:avLst/><a:pathLst><a:path w=\"{:.0}\" h=\"{:.0}\">{p}</a:path></a:pathLst></a:custGeom>", w.max(1.0), h.max(1.0))
                }
                _ => continue,
            };
            let part = |o: usize| d.get(o..o + 4).unwrap_or(&[]);
            let style = u16_at(d, l + 6).unwrap_or(0);
            let line = if style >= 5 {
                "<a:ln><a:noFill/></a:ln>".to_string()
            } else {
                let dash = ["solid", "dash", "sysDot", "dashDot", "lgDashDotDot"][usize::from(style)];
                format!("<a:ln w=\"{:.0}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:prstDash val=\"{dash}\"/></a:ln>", v(l + 4).max(1.0) * 635.0, paint(part(l)))
            };
            let fill = match u16_at(d, shade + 8) {
                Some(p) if p != 0 && kind != 1 => format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", paint(part(if p == 1 { shade + 4 } else { shade }))),
                _ => "<a:noFill/>".into(),
            };
            let mut body = String::new();
            let mut inside = 0.0;
            if kind == 2 {
                inside = v(bits + 2).max(0.0) * 635.0;
                let start = self.starts[if head == 1 { 7 } else { 6 }];
                let n = self.old_boxes[head];
                self.old_boxes[head] += 1;
                if let (Some(a), Some(b)) = (self.boxes[head].get(n).copied(), self.boxes[head].get(n + 1).copied()) {
                    let list = self.split(start + a, start + b, Story::Other);
                    let inner = self.blocks(&list, 0, Story::Other, &mut Vec::new());
                    body = format!("<wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx>");
                }
            }
            self.ids += 1;
            let (w, h) = (w.max(0.0) * 635.0, h.max(0.0) * 635.0);
            let _ = write!(
                out,
                "<w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"{}\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"{across}\"><wp:posOffset>{:.0}</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"{down}\"><wp:posOffset>{:.0}</wp:posOffset></wp:positionV><wp:extent cx=\"{w:.0}\" cy=\"{h:.0}\"/><wp:wrapNone/><wp:docPr id=\"{4}\" name=\"Shape {4}\"/><a:graphic><a:graphicData uri=\"{WPS}\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm{arc}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w:.0}\" cy=\"{h:.0}\"/></a:xfrm>{form}{fill}{line}</wps:spPr>{body}<wps:bodyPr lIns=\"{inside:.0}\" tIns=\"{inside:.0}\" rIns=\"{inside:.0}\" bIns=\"{inside:.0}\" anchor=\"t\"/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>",
                u32::from(high) & 0x1FFF,
                u8::from(high & 0x2000 != 0),
                x * 635.0,
                y * 635.0,
                self.ids
            );
        }
        out
    }

    /// The graphicData of a shape. `at`: its place in a group, as the start of an xfrm element.
    fn shape(&mut self, b: &[u8], r: &Rec, w: f64, h: f64, at: Option<(f64, f64)>, head: usize) -> Option<String> {
        let own = records(b, r.body, r.end);
        let fsp = own.iter().find(|k| k.kind == 0xF00A)?;
        let (kind, flags) = (fsp.inst, i32_at(b, fsp.body + 4).unwrap_or(0));
        let mut q = self.usual.clone();
        own.iter().filter(|k| matches!(k.kind, 0xF00B | 0xF122)).for_each(|k| q.read(b, k));
        let turn = q.turn();
        let mut xf = String::from("<a:xfrm");
        if turn > 0.01 {
            let _ = write!(xf, " rot=\"{:.0}\"", turn * 60_000.0);
        }
        for (bit, name) in [(0x40, "flipH"), (0x80, "flipV")] {
            if flags & bit != 0 {
                let _ = write!(xf, " {name}=\"1\"");
            }
        }
        let (x, y) = at.unwrap_or((0.0, 0.0));
        // Beside a quarter turn the file gives the box as it looks.
        let (ow, oh) = (w, h);
        let lying = (45.0..135.0).contains(&turn) || (225.0..315.0).contains(&turn);
        let (w, h) = if lying && at.is_some() { (oh, ow) } else { (w, h) };
        let (x, y) = (x + (ow - w) / 2.0, y + (oh - h) / 2.0);
        let _ = write!(xf, "><a:off x=\"{x:.0}\" y=\"{y:.0}\"/><a:ext cx=\"{w:.0}\" cy=\"{h:.0}\"/></a:xfrm>");
        let wrap = |uri: &str, x: String| if at.is_some() { x } else { format!("<a:graphicData uri=\"{uri}\">{x}</a:graphicData>") };
        if let Some(k) = q.get(0x104).and_then(|k| usize::try_from(k).ok()?.checked_sub(1)) {
            let blip = self.store.get(k)?.clone()?;
            let id = self.keep(blip);
            let x = picture_element(id, &escher::crop(&q), w, h, &xf);
            return Some(wrap("http://schemas.openxmlformats.org/drawingml/2006/picture", x));
        }
        let paint = |c: i32| {
            let v = c.to_le_bytes();
            match v[3] {
                // A colour of the program (8: by its number), or of the system.
                0x10 => if v[0] == 0xF0 { 0xFF_FFFF } else { 0 },
                8 => COLORS.get(usize::from(v[0])).and_then(|c| u32::from_str_radix(c, 16).ok()).unwrap_or(0),
                _ => u32::from(v[0]) << 16 | u32::from(v[1]) << 8 | u32::from(v[2]),
            }
        };
        let fill = q.get(0x186).and_then(|k| usize::try_from(k).ok()?.checked_sub(1)).and_then(|k| self.store.get(k)?.clone()).map(|b| self.keep(b));
        let look = escher::fill_and_line(kind, &q, &paint, &|_| fill.map(|f| format!("rP{f}")));
        let mut body = String::new();
        // WordArt has its words in the settings.
        if let Some(art) = q.text(0xC0).filter(|_| (24..32).contains(&kind) || (136..176).contains(&kind)) {
            let size = f64::from(q.get(0xC3).unwrap_or(36 << 16)) / 65536.0;
            let fill = look.split("<a:ln").next().unwrap_or("");
            let c = fill.split("srgbClr val=\"").nth(1).and_then(|t| t.get(..6)).unwrap_or("000000");
            let font = q.text(0xC5).map(|f| format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\"/>", esc(&f))).unwrap_or_default();
            let size = size.min(h / 12_700.0 * 0.75).max(4.0);
            body = format!("<wps:txbx><w:txbxContent><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr>{font}<w:color w:val=\"{c}\"/><w:sz w:val=\"{:.0}\"/></w:rPr><w:t>{}</w:t></w:r></w:p></w:txbxContent></wps:txbx>", size * 2.0, esc(&art));
            return Some(wrap("http://schemas.microsoft.com/office/word/2010/wordprocessingShape", format!("<wps:wsp><wps:cNvSpPr/><wps:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr>{body}<wps:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\"/></wps:wsp>")));
        }
        // The number of its text, in the high half.
        if let Some(n) = q.get(0x80).and_then(|v| usize::try_from(v >> 16).ok()?.checked_sub(1)) {
            let start = self.starts[if head == 1 { 7 } else { 6 }];
            if let (Some(a), Some(b)) = (self.boxes[head].get(n).copied(), self.boxes[head].get(n + 1).copied()) {
                let list = self.split(start + a, start + b, Story::Other);
                let inner = self.blocks(&list, 0, Story::Other, &mut Vec::new());
                body = format!("<wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx>");
            }
        }
        let inset = |id: u16, usual: i32| q.get(id).unwrap_or(usual).clamp(0, 20_000_000);
        let anchor = ["t", "ctr", "b", "t", "ctr", "b"].get(usize::try_from(q.get(0x87).unwrap_or(0)).unwrap_or(0)).copied().unwrap_or("t");
        let flow = match q.get(0x88).unwrap_or(0) {
            1 | 3 | 5 => " vert=\"vert\"",
            2 => " vert=\"vert270\"",
            _ => "",
        };
        let fit = if q.flag(0xBF, 1) == Some(true) { "<a:spAutoFit/>" } else { "" };
        let inside = format!("<wps:bodyPr lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{anchor}\"{flow}>{fit}</wps:bodyPr>", inset(0x81, 91_440), inset(0x82, 45_720), inset(0x83, 91_440), inset(0x84, 45_720));
        Some(wrap(
            "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
            format!("<wps:wsp><wps:cNvSpPr/><wps:spPr>{xf}{}{look}</wps:spPr>{body}{inside}</wps:wsp>", escher::geometry(kind, &q)),
        ))
    }

    fn group(&mut self, b: &[u8], g: &Rec, w: f64, h: f64, head: usize) -> Option<String> {
        let mut out = String::new();
        self.members(b, g, (0.0, 0.0, w, h), head, 0, &mut out)?;
        Some(format!(
            "<a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"><wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w:.0}\" cy=\"{h:.0}\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{w:.0}\" cy=\"{h:.0}\"/></a:xfrm></wpg:grpSpPr>{out}</wpg:wgp></a:graphicData>"
        ))
    }

    /// The shapes of a group in the box that the group has.
    fn members(&mut self, b: &[u8], g: &Rec, at: (f64, f64, f64, f64), head: usize, deep: usize, out: &mut String) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        let kids = records(b, g.body, g.end);
        let first = kids.first().filter(|k| k.kind == 0xF004 && deep < 10)?;
        let space = records(b, first.body, first.end).into_iter().find(|k| k.kind == 0xF009 && k.end - k.body >= 16)?;
        let v = |o: usize| i32_at(b, o).map_or(0.0, f64::from);
        let (x0, y0, x1, y1) = (v(space.body), v(space.body + 4), v(space.body + 8), v(space.body + 12));
        let (sx, sy) = (at.2 / (x1 - x0).abs().max(1.0), at.3 / (y1 - y0).abs().max(1.0));
        for k in kids.iter().skip(1) {
            let sp = match k.kind {
                0xF004 => *k,
                0xF003 => match records(b, k.body, k.end).first().filter(|s| s.kind == 0xF004) {
                    Some(s) => *s,
                    None => continue,
                },
                _ => continue,
            };
            let Some(e) = records(b, sp.body, sp.end).into_iter().find(|k| k.kind == 0xF00F && k.end - k.body >= 16) else { continue };
            let (l, t, r, d) = (v(e.body), v(e.body + 4), v(e.body + 8), v(e.body + 12));
            let (bx, by) = (at.0 + (l.min(r) - x0) * sx, at.1 + (t.min(d) - y0) * sy);
            let (bw, bh) = ((r - l).abs() * sx, (d - t).abs() * sy);
            if k.kind == 0xF003 {
                self.members(b, k, (bx, by, bw, bh), head, deep + 1, out);
            } else if let Some(x) = self.shape(b, k, bw, bh, Some((bx, by)), head) {
                *out += &x;
            }
        }
        Some(())
    }
}

fn picture_element(id: usize, crop: &str, w: f64, h: f64, place: &str) -> String {
    let xf = if place.is_empty() { format!("<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w:.0}\" cy=\"{h:.0}\"/></a:xfrm>") } else { place.to_string() };
    format!("<pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"Picture\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rP{id}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>")
}

fn flush(words: &mut Vec<u16>, inside: bool, gone: bool, x: &mut String) {
    if words.is_empty() {
        return;
    }
    let t = String::from_utf16_lossy(words);
    words.clear();
    let tag = match (inside, gone) {
        (true, true) => "delInstrText",
        (true, false) => "instrText",
        (false, true) => "delText",
        (false, false) => "t",
    };
    let _ = write!(x, "<w:{tag} xml:space=\"preserve\">{}</w:{tag}>", esc(&t));
}

/// A date of 32 bits: minutes, hours, day, month, years from 1900.
fn date(v: i32) -> Option<String> {
    let (m, h, d, mo, y) = (v & 63, v >> 6 & 31, v >> 11 & 31, v >> 16 & 15, (v >> 20 & 511) + 1900);
    (d > 0 && mo > 0 && m < 60 && h < 24).then(|| format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:00Z"))
}

/// Where a table is when the text goes around it.
fn floating(p: &Props) -> String {
    let get = |op: u16| p.get(&op).map(|v| short(v));
    let (Some(from), x, y) = (p.get(&0x360D).and_then(|v| v.first()), get(0x940E), get(0x940F)) else { return String::new() };
    if x.is_none() && y.is_none() {
        return String::new();
    }
    let mut s = String::from("<w:tblpPr");
    for (op, name) in [(0x9410, "leftFromText"), (0x941E, "rightFromText"), (0x9411, "topFromText"), (0x941F, "bottomFromText")] {
        if let Some(v) = get(op) {
            let _ = write!(s, " w:{name}=\"{v}\"");
        }
    }
    let _ = write!(s, " w:vertAnchor=\"{}\" w:horzAnchor=\"{}\"", ["margin", "page", "text", "text"][usize::from(from >> 4 & 3)], ["text", "margin", "page", "text"][usize::from(from >> 6 & 3)]);
    s += &position(x.unwrap_or(0), "tblpX", [(-4, "center"), (-8, "right"), (-12, "inside"), (-16, "outside")]);
    s += &position(y.unwrap_or(0), "tblpY", [(-4, "top"), (-8, "center"), (-12, "bottom"), (-16, "inside")]);
    s + "/>"
}

/// A place, or one of the usual places that small negative numbers stand for.
fn position(v: i32, name: &str, usual: [(i32, &str); 4]) -> String {
    match usual.iter().find(|u| u.0 == v) {
        Some((_, n)) => format!(" w:{name}Spec=\"{n}\""),
        None => format!(" w:{name}=\"{v}\""),
    }
}

/// The frame of a paragraph, or its large first letter.
fn frame(p: &Props) -> String {
    let get = |op: u16| p.get(&op).map(|v| short(v));
    let drop = p.get(&0x442C).map_or(0, |v| word(v));
    let (x, y, w) = (get(0x8418), get(0x8419), get(0x841A));
    if x.is_none() && y.is_none() && w.is_none() && drop & 7 == 0 {
        return String::new();
    }
    let mut s = String::from("<w:framePr");
    if drop & 7 != 0 {
        let _ = write!(s, " w:dropCap=\"{}\" w:lines=\"{}\"", if drop & 7 == 2 { "margin" } else { "drop" }, drop >> 3 & 31);
    }
    if let Some(w) = w.filter(|w| *w > 0) {
        let _ = write!(s, " w:w=\"{w}\"");
    }
    if let Some(h) = p.get(&0x442B).map(|v| word(v)).filter(|h| h & 0x7FFF != 0) {
        let _ = write!(s, " w:h=\"{}\" w:hRule=\"{}\"", h & 0x7FFF, if h & 0x8000 != 0 { "atLeast" } else { "exact" });
    }
    for (op, name) in [(0x842F, "hSpace"), (0x842E, "vSpace")] {
        if let Some(v) = get(op) {
            let _ = write!(s, " w:{name}=\"{v}\"");
        }
    }
    let wrap = p.get(&0x2423).and_then(|v| v.first()).copied().unwrap_or(0);
    let _ = write!(s, " w:wrap=\"{}\"", ["auto", "notBeside", "around", "none", "tight", "through"].get(usize::from(wrap)).unwrap_or(&"around"));
    let from = p.get(&0x261B).and_then(|v| v.first()).copied().unwrap_or(0);
    let _ = write!(s, " w:vAnchor=\"{}\" w:hAnchor=\"{}\"", ["margin", "page", "text", "text"][usize::from(from >> 4 & 3)], ["text", "margin", "page", "text"][usize::from(from >> 6 & 3)]);
    if drop & 7 == 0 {
        // Places count from 1 here.
        let one = |v: i32| if v > 0 { v - 1 } else { v };
        s += &position(one(x.unwrap_or(0)), "x", [(-4, "center"), (-8, "right"), (-12, "inside"), (-16, "outside")]).replace("xSpec", "xAlign");
        s += &position(one(y.unwrap_or(0)), "y", [(-4, "top"), (-8, "center"), (-12, "bottom"), (-16, "inside")]).replace("ySpec", "yAlign");
    }
    s + "/>"
}

fn table_borders(p: &Props) -> String {
    const SIDES: [&str; 6] = ["top", "left", "bottom", "right", "insideH", "insideV"];
    let (v, size) = match (p.get(&0xD613), p.get(&0xD605)) {
        (Some(v), _) => (v, 8),
        (None, Some(v)) => (v, 4),
        _ => return String::new(),
    };
    let b: String = SIDES.iter().zip(v.chunks_exact(size)).filter_map(|(n, v)| border(n, v)).collect();
    if b.is_empty() { b } else { format!("<w:tblBorders>{b}</w:tblBorders>") }
}

#[derive(Default)]
struct Row {
    edges: Vec<i32>,
    cells: Vec<Cell>,
}

#[derive(Default)]
struct Cell {
    flags: u16,
    /// Top, left, bottom, right.
    borders: [Option<String>; 4],
    shade: Option<String>,
    margins: [Option<i32>; 4],
}

impl Row {
    fn read(p: &Props) -> Row {
        let mut r = Row::default();
        let Some(d) = p.get(&0xD608) else { return r };
        let n = usize::from(d.first().copied().unwrap_or(0));
        r.edges = (0..=n).map_while(|k| d.get(1 + k * 2..3 + k * 2)).map(short).collect();
        const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];
        for k in 0..n {
            let c = d.get(3 + n * 2 + k * 20..23 + n * 2 + k * 20).unwrap_or(&[0; 20]);
            let mut cell = Cell { flags: word(c) as u16, ..Cell::default() };
            for (s, side) in SIDES.iter().enumerate() {
                cell.borders[s] = border(side, &c[4 + s * 4..8 + s * 4]);
            }
            r.cells.push(cell);
        }
        // The exact colours of the lines are in lists of their own.
        for (s, op) in [0xD61A, 0xD61B, 0xD61C, 0xD61D].into_iter().enumerate() {
            for (cell, c) in r.cells.iter_mut().zip(p.get(&op).map_or(&[][..], |v| v.as_slice()).chunks_exact(4)) {
                if let Some((a, _)) = cell.borders[s].as_ref().and_then(|b| b.split_once(" w:color=")) {
                    cell.borders[s] = Some(format!("{a} w:color=\"{}\"/>", color(c)));
                }
            }
        }
        if let Some(v) = p.get(&0xD609) {
            for (cell, s) in r.cells.iter_mut().zip(v.chunks_exact(2)) {
                cell.shade = shading(s);
            }
        }
        for (op, from) in [(0xD612, 0), (0xD616, 22), (0xD60C, 44)] {
            let v = if op == 0xD612 { each(p.get(&op)).last().copied().unwrap_or(&[]) } else { p.get(&op).map_or(&[][..], |v| v.as_slice()) };
            for (cell, s) in r.cells.iter_mut().skip(from).zip(v.chunks_exact(10)) {
                cell.shade = shading(s);
            }
        }
        let range = |v: &[u8], n: usize| usize::from(v[0]).min(n)..usize::from(v[1]).min(n);
        for v in each(p.get(&0xD620)).into_iter().chain(each(p.get(&0xD62F))).filter(|v| matches!(v.len(), 7 | 11)) {
            let l = range(v, n);
            for cell in r.cells.get_mut(l).into_iter().flatten() {
                for (s, side) in SIDES.iter().enumerate().filter(|(s, _)| v[2] >> s & 1 != 0) {
                    cell.borders[s] = Some(border(side, &v[3..]).unwrap_or_else(|| format!("<w:{side} w:val=\"nil\"/>")));
                }
            }
        }
        for v in each(p.get(&0xD632)).into_iter().filter(|v| v.len() == 6 && v[3] == 3) {
            let l = range(v, n);
            for cell in r.cells.get_mut(l).into_iter().flatten() {
                for s in (0..4).filter(|s| v[2] >> s & 1 != 0) {
                    cell.margins[s] = Some(word(&v[4..]));
                }
            }
        }
        for v in each(p.get(&0xD62B)).into_iter().filter(|v| v.len() == 2) {
            if let Some(c) = r.cells.get_mut(usize::from(v[0])) {
                c.flags = c.flags & !0x60 | u16::from(v[1] & 3) << 5;
            }
        }
        for v in each(p.get(&0xD62C)).into_iter().filter(|v| v.len() == 3) {
            let l = range(v, n);
            for c in r.cells.get_mut(l).into_iter().flatten() {
                c.flags = c.flags & !0x180 | u16::from(v[2] & 3) << 7;
            }
        }
        r
    }
}

impl Cell {
    /// What tcPr has beside the width and the span.
    fn element(&self) -> String {
        let mut x = String::new();
        match self.flags >> 5 & 3 {
            1 => x += "<w:vMerge/>",
            3 | 2 => x += "<w:vMerge w:val=\"restart\"/>",
            _ => {}
        }
        let b: String = self.borders.iter().flatten().map(String::as_str).collect();
        if !b.is_empty() {
            let _ = write!(x, "<w:tcBorders>{b}</w:tcBorders>");
        }
        x += self.shade.as_deref().unwrap_or("");
        if self.flags & 0x2000 != 0 {
            x += "<w:noWrap/>";
        }
        let m: String = ["top", "left", "bottom", "right"].iter().zip(self.margins).filter_map(|(n, v)| Some(format!("<w:{n} w:w=\"{}\" w:type=\"dxa\"/>", v?))).collect();
        if !m.is_empty() {
            let _ = write!(x, "<w:tcMar>{m}</w:tcMar>");
        }
        match self.flags >> 2 & 7 {
            1 | 5 => x += "<w:textDirection w:val=\"tbRl\"/>",
            3 => x += "<w:textDirection w:val=\"btLr\"/>",
            _ => {}
        }
        match self.flags >> 7 & 3 {
            1 => x += "<w:vAlign w:val=\"center\"/>",
            2 => x += "<w:vAlign w:val=\"bottom\"/>",
            _ => {}
        }
        x
    }
}
