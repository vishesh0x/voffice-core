//! Text of PDF pages with the position of every character, for search highlighting and copying.
//!
//! A small content-stream interpreter: graphics and text state, the text-showing operators, form XObjects and font decoding
//! (ToUnicode maps, WinAnsi / MacRoman with Differences, composite fonts with their code maps). Text is kept in content-stream
//! order, like PDFBox's default stripper, but a line with letters that go from right to left is put in the order of its text
//! (pdf_order.rs). Spaces and line breaks are inferred from gaps and baseline changes. Where the file says what a piece of the page
//! reads (/ActualText), that counts and not the shapes.

use crate::pdf::{deref, flat_page, load, number, sub_dict};
use crate::pdf_cid::{CodeMap, Set};
use crate::pdf_order::{self, Cluster};
use crate::pdf_widths;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::HashMap;
use std::rc::Rc;

/// A rectangle in page space, 0..1, origin top left, in the page as displayed (rotation applied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

/// The text of one page: `chars[i]` is the character `text[i]` with its box (None for inferred spaces and line breaks).
#[derive(Debug, Clone, Default)]
pub struct PageText {
    pub chars: Vec<(char, Option<Rect>)>,
}

impl PageText {
    pub fn text(&self) -> String {
        self.chars.iter().map(|c| c.0).collect()
    }

    /// Boxes of every case-insensitive match of `query` (whitespace runs count as one space); a match across lines gives one box per line.
    pub fn find(&self, query: &str) -> Vec<Rect> {
        let q: Vec<char> = query.split_whitespace().collect::<Vec<_>>().join(" ").chars().map(lower).collect();
        if q.is_empty() {
            return Vec::new();
        }
        let hay: Vec<char> = self.chars.iter().map(|c| if c.0 == '\n' { ' ' } else { lower(c.0) }).collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i + q.len() <= hay.len() {
            if hay[i..i + q.len()] == q[..] {
                out.extend(self.line_boxes(i, i + q.len()));
                i += q.len();
            } else {
                i += 1;
            }
        }
        out
    }

    /// The page as table rows: each text line split into cells where the gap between characters is much wider than a space (as
    /// columns in a printed table are). Lines without such gaps are one cell.
    pub fn rows(&self) -> Vec<Vec<String>> {
        let mut widths: Vec<f32> = self.chars.iter().filter_map(|c| c.1.map(|b| b.r - b.l)).filter(|w| *w > 0.0).collect();
        widths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let typical = widths.get(widths.len() / 2).copied().unwrap_or(0.01);
        let gap = (typical * 2.5).max(0.012);
        if self.chars.iter().any(|c| pdf_order::is_right(c.0)) {
            return self.chars.split(|c| c.0 == '\n').map(|l| cells_by_place(l, gap)).filter(|l| !l.is_empty()).collect();
        }
        let mut rows = Vec::new();
        let mut row: Vec<String> = Vec::new();
        let mut cell = String::new();
        let mut last_r: Option<f32> = None;
        let flush_row = |row: &mut Vec<String>, cell: &mut String, rows: &mut Vec<Vec<String>>| {
            let c = cell.trim().to_string();
            if !c.is_empty() || !row.is_empty() {
                row.push(c);
            }
            cell.clear();
            if row.iter().any(|c| !c.is_empty()) {
                rows.push(std::mem::take(row));
            } else {
                row.clear();
            }
        };
        for (c, b) in &self.chars {
            if *c == '\n' {
                flush_row(&mut row, &mut cell, &mut rows);
                last_r = None;
                continue;
            }
            match b {
                Some(b) => {
                    if let Some(r) = last_r {
                        if b.l - r > gap && !cell.trim().is_empty() {
                            row.push(cell.trim().to_string());
                            cell.clear();
                        }
                    }
                    cell.push(*c);
                    last_r = Some(b.r);
                }
                None => cell.push(*c),
            }
        }
        flush_row(&mut row, &mut cell, &mut rows);
        rows
    }

    /// The boxes of the characters `from..to`, one for each line.
    pub fn line_boxes(&self, from: usize, to: usize) -> Vec<Rect> {
        let mut out: Vec<Rect> = Vec::new();
        let mut cur: Option<Rect> = None;
        for (c, b) in &self.chars[from..to] {
            if *c == '\n' {
                out.extend(cur.take());
                continue;
            }
            let Some(b) = b else { continue };
            cur = Some(match cur {
                None => *b,
                Some(r) => Rect { l: r.l.min(b.l), t: r.t.min(b.t), r: r.r.max(b.r), b: r.b.max(b.b) },
            });
        }
        out.extend(cur);
        out
    }
}

/// The cells of one line by the gaps between its letters on the page, in the order of the text. In a line with letters from right to
/// left, a letter can stand left of the one before it.
fn cells_by_place(line: &[(char, Option<Rect>)], gap: f32) -> Vec<String> {
    let mut places: Vec<Rect> = line.iter().filter_map(|c| c.1).collect();
    places.sort_by(|a, b| a.l.total_cmp(&b.l));
    // The left side of each cell.
    let mut starts: Vec<f32> = Vec::new();
    let mut end = f32::MIN;
    for b in &places {
        if b.l - end > gap {
            starts.push(b.l);
        }
        end = end.max(b.r);
    }
    let mut cells: Vec<(usize, String)> = Vec::new();
    for (c, b) in line {
        let at = b.map(|b| starts.partition_point(|s| *s <= b.l));
        match cells.last_mut() {
            Some((k, t)) if at.is_none_or(|a| a == *k) => t.push(*c),
            _ => match at {
                Some(a) => match cells.iter().position(|(k, _)| *k == a) {
                    // Back in a cell that began before: its text goes on.
                    Some(k) => cells[k].1.push(*c),
                    None => cells.push((a, String::from(*c))),
                },
                None => {}
            },
        }
    }
    cells.into_iter().map(|(_, t)| t.trim().to_string()).collect()
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

// ------------------------------------------------------------------ fonts

pub(crate) const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778,
    722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

pub(crate) const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

const MAC_ROMAN_HIGH: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•', '¶', 'ß',
    '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{A0}', 'À', 'Ã', 'Õ',
    'Œ', 'œ', '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€', '‹', '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô', '\u{F8FF}', 'Ò', 'Ú', 'Û',
    'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
];

const GLYPH_NAMES: &[(&str, char)] = &[
    ("space", ' '), ("exclam", '!'), ("quotedbl", '"'), ("numbersign", '#'), ("dollar", '$'), ("percent", '%'), ("ampersand", '&'), ("quotesingle", '\''), ("parenleft", '('), ("parenright", ')'),
    ("asterisk", '*'), ("plus", '+'), ("comma", ','), ("hyphen", '-'), ("minus", '−'), ("period", '.'), ("slash", '/'), ("zero", '0'), ("one", '1'), ("two", '2'), ("three", '3'), ("four", '4'),
    ("five", '5'), ("six", '6'), ("seven", '7'), ("eight", '8'), ("nine", '9'), ("colon", ':'), ("semicolon", ';'), ("less", '<'), ("equal", '='), ("greater", '>'), ("question", '?'), ("at", '@'),
    ("bracketleft", '['), ("backslash", '\\'), ("bracketright", ']'), ("asciicircum", '^'), ("underscore", '_'), ("grave", '`'), ("braceleft", '{'), ("bar", '|'), ("braceright", '}'),
    ("asciitilde", '~'), ("bullet", '•'), ("endash", '–'), ("emdash", '—'), ("quoteleft", '‘'), ("quoteright", '’'), ("quotedblleft", '“'), ("quotedblright", '”'), ("quotesinglbase", '‚'),
    ("quotedblbase", '„'), ("ellipsis", '…'), ("dagger", '†'), ("daggerdbl", '‡'), ("perthousand", '‰'), ("guilsinglleft", '‹'), ("guilsinglright", '›'), ("guillemotleft", '«'),
    ("guillemotright", '»'), ("fi", 'ﬁ'), ("fl", 'ﬂ'), ("Euro", '€'), ("trademark", '™'), ("registered", '®'), ("copyright", '©'), ("degree", '°'), ("plusminus", '±'), ("multiply", '×'),
    ("divide", '÷'), ("section", '§'), ("paragraph", '¶'), ("periodcentered", '·'), ("sterling", '£'), ("yen", '¥'), ("cent", '¢'), ("currency", '¤'), ("florin", 'ƒ'), ("nbspace", '\u{A0}'),
    ("Aacute", 'Á'), ("Agrave", 'À'), ("Acircumflex", 'Â'), ("Atilde", 'Ã'), ("Adieresis", 'Ä'), ("Aring", 'Å'), ("AE", 'Æ'), ("Ccedilla", 'Ç'), ("Eacute", 'É'), ("Egrave", 'È'),
    ("Ecircumflex", 'Ê'), ("Edieresis", 'Ë'), ("Iacute", 'Í'), ("Igrave", 'Ì'), ("Icircumflex", 'Î'), ("Idieresis", 'Ï'), ("Ntilde", 'Ñ'), ("Oacute", 'Ó'), ("Ograve", 'Ò'), ("Ocircumflex", 'Ô'),
    ("Otilde", 'Õ'), ("Odieresis", 'Ö'), ("Oslash", 'Ø'), ("Uacute", 'Ú'), ("Ugrave", 'Ù'), ("Ucircumflex", 'Û'), ("Udieresis", 'Ü'), ("Yacute", 'Ý'), ("germandbls", 'ß'),
    ("aacute", 'á'), ("agrave", 'à'), ("acircumflex", 'â'), ("atilde", 'ã'), ("adieresis", 'ä'), ("aring", 'å'), ("ae", 'æ'), ("ccedilla", 'ç'), ("eacute", 'é'), ("egrave", 'è'),
    ("ecircumflex", 'ê'), ("edieresis", 'ë'), ("iacute", 'í'), ("igrave", 'ì'), ("icircumflex", 'î'), ("idieresis", 'ï'), ("ntilde", 'ñ'), ("oacute", 'ó'), ("ograve", 'ò'), ("ocircumflex", 'ô'),
    ("otilde", 'õ'), ("odieresis", 'ö'), ("oslash", 'ø'), ("uacute", 'ú'), ("ugrave", 'ù'), ("ucircumflex", 'û'), ("udieresis", 'ü'), ("yacute", 'ý'), ("ydieresis", 'ÿ'), ("scaron", 'š'),
    ("Scaron", 'Š'), ("zcaron", 'ž'), ("Zcaron", 'Ž'), ("OE", 'Œ'), ("oe", 'œ'), ("Ydieresis", 'Ÿ'), ("dotlessi", 'ı'), ("Lslash", 'Ł'), ("lslash", 'ł'), ("circumflex", 'ˆ'), ("tilde", '˜'),
    ("Eth", 'Ð'), ("Thorn", 'Þ'), ("acute", '´'), ("breve", '˘'), ("brokenbar", '¦'), ("caron", 'ˇ'), ("cedilla", '¸'), ("dieresis", '¨'), ("dotaccent", '˙'), ("eth", 'ð'),
    ("exclamdown", '¡'), ("fraction", '⁄'), ("hungarumlaut", '˝'), ("logicalnot", '¬'), ("macron", '¯'), ("mu", 'µ'), ("ogonek", '˛'), ("onehalf", '½'), ("onequarter", '¼'),
    ("onesuperior", '¹'), ("ordfeminine", 'ª'), ("ordmasculine", 'º'), ("questiondown", '¿'), ("ring", '˚'), ("thorn", 'þ'), ("threequarters", '¾'), ("threesuperior", '³'),
    ("twosuperior", '²'),
];

fn glyph_unicode(name: &str) -> Option<String> {
    if let Some((_, c)) = GLYPH_NAMES.iter().find(|(n, _)| *n == name) {
        return Some(c.to_string());
    }
    let mut it = name.chars();
    if let (Some(c), None) = (it.next(), it.next()) {
        if c.is_ascii_alphabetic() {
            return Some(c.to_string());
        }
    }
    let hex = name.strip_prefix("uni").filter(|h| h.len() >= 4 && h.len() % 4 == 0).or_else(|| name.strip_prefix('u').filter(|h| (4..=6).contains(&h.len())));
    if let Some(h) = hex {
        if name.starts_with("uni") {
            let units: Option<Vec<u16>> = (0..h.len() / 4).map(|i| u16::from_str_radix(&h[i * 4..i * 4 + 4], 16).ok()).collect();
            return units.map(|u| String::from_utf16_lossy(&u));
        }
        return u32::from_str_radix(h, 16).ok().and_then(char::from_u32).map(|c| c.to_string());
    }
    None
}

#[derive(Default)]
struct Font {
    /// How the bytes of a string make codes, for a composite font. None: each byte is a code.
    map: Option<CodeMap>,
    /// In 1/1000 em, by the code, or for a composite font by the number of the sign.
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// In text from top to bottom: how far a sign goes down.
    drop: f64,
    to_unicode: HashMap<u32, String>,
    /// The codes are the letters themselves (/ToUnicode /Identity-H).
    told: Option<CodeMap>,
    encoding: Vec<Option<String>>, // 256 entries for simple fonts
    /// The places of the letters are a guess: the file gives no widths and names no standard font, or it has a letter code
    /// that this reader does not know.
    guessed: bool,
}

impl Font {
    fn width(&self, code: &[u8]) -> f64 {
        let k = self.map.as_ref().map_or_else(|| be_int(code), |m| if self.widths.is_empty() { 0 } else { m.sign(code) });
        self.widths.get(&k).copied().unwrap_or(self.default_width)
    }

    fn unicode(&self, code: &[u8]) -> String {
        let value = be_int(code);
        if let Some(s) = self.to_unicode.get(&value) {
            return pdf_order::plain(s.clone());
        }
        match &self.map {
            Some(m) => self.told.as_ref().unwrap_or(m).text(code).unwrap_or_default(),
            None => self.encoding.get(value as usize).cloned().flatten().map(pdf_order::plain).unwrap_or_default(),
        }
    }
}

fn hex_units(b: &[u8]) -> String {
    let units: Vec<u16> = if b.len() == 1 { vec![b[0] as u16] } else { b.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect() };
    String::from_utf16_lossy(&units)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Hex(Vec<u8>),
    Open,
    Close,
    Word(String),
    Number(u32),
}

pub(crate) fn cmap_tokens(d: &[u8]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < d.len() {
        match d[i] {
            b'<' if d.get(i + 1) != Some(&b'<') => {
                let end = d[i..].iter().position(|&c| c == b'>').map(|p| i + p).unwrap_or(d.len());
                let digits: Vec<u8> = d[i + 1..end].iter().copied().filter(|c| c.is_ascii_hexdigit()).collect();
                let bytes = digits.chunks(2).map(|p| u8::from_str_radix(&String::from_utf8_lossy(p), 16).unwrap_or(0) << if p.len() == 1 { 4 } else { 0 }).collect();
                out.push(Tok::Hex(bytes));
                i = end + 1;
            }
            b'[' => {
                out.push(Tok::Open);
                i += 1;
            }
            b']' => {
                out.push(Tok::Close);
                i += 1;
            }
            c if c.is_ascii_alphabetic() => {
                let end = d[i..].iter().position(|c| !c.is_ascii_alphanumeric()).map(|p| i + p).unwrap_or(d.len());
                out.push(Tok::Word(String::from_utf8_lossy(&d[i..end]).into_owned()));
                i = end;
            }
            c if c.is_ascii_digit() => {
                let end = d[i..].iter().position(|c| !c.is_ascii_digit()).map(|p| i + p).unwrap_or(d.len());
                out.push(Tok::Number(std::str::from_utf8(&d[i..end]).ok().and_then(|n| n.parse().ok()).unwrap_or(0)));
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

pub(crate) fn be_int(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |a, &x| (a << 8) | x as u32)
}

/// bfchar and bfrange entries of a ToUnicode CMap.
fn parse_to_unicode(data: &[u8]) -> HashMap<u32, String> {
    let toks = cmap_tokens(data);
    let mut map = HashMap::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Word(w) if w == "beginbfchar" => {
                i += 1;
                while let (Some(Tok::Hex(src)), Some(Tok::Hex(dst))) = (toks.get(i), toks.get(i + 1)) {
                    map.insert(be_int(src), hex_units(dst));
                    i += 2;
                }
            }
            Tok::Word(w) if w == "beginbfrange" => {
                i += 1;
                while let (Some(Tok::Hex(lo)), Some(Tok::Hex(hi))) = (toks.get(i), toks.get(i + 1)) {
                    let (lo, hi) = (be_int(lo), be_int(hi));
                    match toks.get(i + 2) {
                        Some(Tok::Hex(dst)) => {
                            let base = hex_units(dst);
                            for (k, code) in (lo..=hi.min(lo + 0xFFFF)).enumerate() {
                                let mut chars: Vec<char> = base.chars().collect();
                                if let Some(last) = chars.last_mut() {
                                    *last = char::from_u32(*last as u32 + k as u32).unwrap_or('\u{FFFD}');
                                }
                                map.insert(code, chars.into_iter().collect());
                            }
                            i += 3;
                        }
                        Some(Tok::Open) => {
                            i += 3;
                            let mut code = lo;
                            while let Some(Tok::Hex(d)) = toks.get(i) {
                                map.insert(code, hex_units(d));
                                code += 1;
                                i += 1;
                            }
                            if toks.get(i) == Some(&Tok::Close) {
                                i += 1;
                            }
                        }
                        _ => break,
                    }
                }
            }
            _ => i += 1,
        }
    }
    map
}

fn stream_bytes(doc: &Document, o: &Object) -> Option<Vec<u8>> {
    match deref(doc, o) {
        Object::Stream(s) => s.decompressed_content_with_limit(MAX_CONTENT).ok().or_else(|| Some(s.content.clone()).filter(|c| c.len() <= MAX_CONTENT)),
        _ => None,
    }
}

fn base_encoding(name: &[u8]) -> Vec<Option<String>> {
    let mac = name == b"MacRomanEncoding";
    (0..256u32)
        .map(|c| {
            let ch = match c {
                32..=126 => Some(c as u8 as char),
                128..=159 if !mac => Some(CP1252_HIGH[(c - 128) as usize]),
                128..=255 if mac => Some(MAC_ROMAN_HIGH[(c - 128) as usize]),
                160..=255 => char::from_u32(c),
                _ => None,
            };
            ch.map(|c| c.to_string())
        })
        .collect()
}

fn load_font(doc: &Document, dict: &Dictionary) -> Font {
    let mut f = Font { default_width: 500.0, ..Default::default() };
    let subtype = dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"");
    if let Ok(t) = dict.get(b"ToUnicode") {
        if let Some(d) = stream_bytes(doc, t) {
            f.to_unicode = parse_to_unicode(&d);
        }
    }
    if subtype == b"Type0" {
        f.default_width = 1000.0;
        f.drop = 1000.0;
        if dict.get(b"ToUnicode").is_ok_and(|t| matches!(deref(doc, t), Object::Name(n) if n.starts_with(b"Identity"))) {
            f.told = Some(CodeMap::named(b"UniJIS-UTF16-H", None));
        }
        let desc = match dict.get(b"DescendantFonts").map(|o| deref(doc, o)) {
            Ok(Object::Array(a)) => a.first().map(|o| deref(doc, o).clone()),
            _ => None,
        };
        let set = match &desc {
            Some(Object::Dictionary(d)) => match d.get(b"CIDSystemInfo").map(|o| deref(doc, o)) {
                Ok(Object::Dictionary(i)) => i.get(b"Ordering").ok().and_then(|o| deref(doc, o).as_str().ok()).and_then(Set::of),
                _ => None,
            },
            _ => None,
        };
        let map = match dict.get(b"Encoding").map(|o| deref(doc, o)) {
            Ok(Object::Name(n)) => CodeMap::named(n, set),
            Ok(o @ Object::Stream(_)) => stream_bytes(doc, o).map(|t| CodeMap::of_file(&t, set)).unwrap_or_default(),
            _ => CodeMap::unknown(),
        };
        f.guessed = map.guessed;
        f.map = Some(map);
        if let Some(Object::Dictionary(d)) = desc {
            if let Ok(Object::Array(a)) = d.get(b"DW2").map(|o| deref(doc, o)) {
                f.drop = a.get(1).and_then(|o| number(deref(doc, o))).map_or(1000.0, |v| -f64::from(v)).max(1.0);
            }
            if let Some(dw) = d.get(b"DW").ok().map(|o| deref(doc, o)).and_then(number) {
                f.default_width = dw as f64;
            }
            if let Ok(Object::Array(w)) = d.get(b"W").map(|o| deref(doc, o)) {
                let items: Vec<&Object> = w.iter().map(|o| deref(doc, o)).collect();
                let mut i = 0;
                while i < items.len() {
                    let Some(first) = number(items[i]) else { break };
                    match items.get(i + 1) {
                        Some(Object::Array(list)) => {
                            for (k, v) in list.iter().enumerate() {
                                if let Some(x) = number(deref(doc, v)) {
                                    f.widths.insert(first as u32 + k as u32, x as f64);
                                }
                            }
                            i += 2;
                        }
                        Some(last) => {
                            if let (Some(last), Some(w)) = (number(last), items.get(i + 2).and_then(|o| number(o))) {
                                for c in first as u32..=(last as u32).min(first as u32 + 0xFFFF) {
                                    f.widths.insert(c, w as f64);
                                }
                            }
                            i += 3;
                        }
                        None => break,
                    }
                }
            }
        }
        return f;
    }
    // Simple fonts.
    let base_font = dict.get(b"BaseFont").ok().and_then(|o| o.as_name().ok()).map(|n| String::from_utf8_lossy(n).to_string()).unwrap_or_default();
    let enc_obj = dict.get(b"Encoding").ok().map(|o| deref(doc, o));
    let (base_name, differences): (Vec<u8>, Vec<Object>) = match enc_obj {
        Some(Object::Name(n)) => (n.clone(), Vec::new()),
        Some(Object::Dictionary(d)) => (
            d.get(b"BaseEncoding").ok().and_then(|o| o.as_name().ok()).unwrap_or(b"WinAnsiEncoding").to_vec(),
            match d.get(b"Differences").map(|o| deref(doc, o)) {
                Ok(Object::Array(a)) => a.iter().map(|o| deref(doc, o).clone()).collect(),
                _ => Vec::new(),
            },
        ),
        _ => (b"WinAnsiEncoding".to_vec(), Vec::new()),
    };
    f.encoding = base_encoding(&base_name);
    let mut code = 0usize;
    for item in differences {
        match item {
            Object::Integer(n) => code = n.max(0) as usize,
            Object::Name(n) => {
                if code < 256 {
                    if let Some(u) = glyph_unicode(&String::from_utf8_lossy(&n)) {
                        f.encoding[code] = Some(u);
                    }
                }
                code += 1;
            }
            _ => {}
        }
    }
    let scale = if subtype == b"Type3" {
        match dict.get(b"FontMatrix").map(|o| deref(doc, o)) {
            Ok(Object::Array(m)) => m.first().and_then(|o| number(deref(doc, o))).unwrap_or(0.001) as f64 * 1000.0,
            _ => 1.0,
        }
    } else {
        1.0
    };
    let first = dict.get(b"FirstChar").ok().map(|o| deref(doc, o)).and_then(number).unwrap_or(0.0) as u32;
    if let Ok(Object::Array(w)) = dict.get(b"Widths").map(|o| deref(doc, o)) {
        for (i, v) in w.iter().enumerate() {
            if let Some(x) = number(deref(doc, v)) {
                f.widths.insert(first + i as u32, x as f64 * scale);
            }
        }
    }
    if f.widths.is_empty() {
        // A standard font may come without widths: those of its own face, by letter.
        let flags = dict.get(b"FontDescriptor").ok().and_then(|o| deref(doc, o).as_dict().ok()).and_then(|d| number(deref(doc, d.get(b"Flags").ok()?))).unwrap_or(0.0) as i64;
        let face = pdf_widths::face_of(&base_font, flags);
        let name = base_font.rsplit('+').next().unwrap_or_default();
        f.guessed = !["Helvetica", "Arial", "Times", "Courier", "Symbol", "ZapfDingbats"].iter().any(|n| name.starts_with(n));
        f.default_width = if face == pdf_widths::Face::Courier { 600.0 } else { 556.0 };
        for code in 0..=255u8 {
            let ch = f.encoding[code as usize].as_ref().and_then(|s| s.chars().next());
            if let Some(w) = pdf_widths::width(face, code, ch) {
                f.widths.insert(code as u32, w as f64);
            }
        }
    } else if let Some(Object::Dictionary(fd)) = dict.get(b"FontDescriptor").ok().map(|o| deref(doc, o)) {
        if let Some(mw) = fd.get(b"MissingWidth").ok().map(|o| deref(doc, o)).and_then(number) {
            f.default_width = mw as f64;
        }
    }
    f
}

// ------------------------------------------------------------------ interpreter

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul(a: M, b: M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: M, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

struct RawGlyph {
    text: String,
    bbox: (f64, f64, f64, f64), // x0, y0, x1, y1 in user space (y up)
    size: f64,                  // glyph height in user space
    /// Glyph origin and the end of its advance, in user space.
    origin: (f64, f64),
    end: (f64, f64),
    /// Not drawn (the text layer of a scan).
    unseen: bool,
    /// The text is its share of what the file says of a piece, so it is only near this place.
    near: bool,
}

impl RawGlyph {
    /// The way of the line: from the start of this glyph to its end.
    fn way(&self) -> (f64, f64) {
        let (dx, dy) = (self.end.0 - self.origin.0, self.end.1 - self.origin.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1e-9 { (dx / len, dy / len) } else { (1.0, 0.0) }
    }

    /// From the end of this glyph to the start of the next: along the line and across it. Measured in this glyph's own writing
    /// direction, so that rotated text keeps its lines together.
    fn step(&self, next: &RawGlyph) -> (f64, f64) {
        let (ux, uy) = self.way();
        let (vx, vy) = (next.origin.0 - self.end.0, next.origin.1 - self.end.1);
        (vx * ux + vy * uy, -vx * uy + vy * ux)
    }
}

/// A line with letters that go from right to left.
enum Line {
    /// Its cells, each from left to right on the page.
    Cells(Vec<Vec<Cluster>>),
    /// In the order of its text.
    Ready(Vec<(Cluster, bool)>),
}

/// The lines of a page: the glyphs of each, and for a line with letters from right to left its text in order.
fn lines_of(glyphs: &[&RawGlyph]) -> Vec<(Vec<usize>, Option<Vec<Cluster>>)> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for k in 0..glyphs.len() {
        let same = k > 0 && {
            let (p, g) = (glyphs[k - 1], glyphs[k]);
            let (along, across) = p.step(g);
            let size = g.size.max(p.size).max(1.0);
            across.abs() <= size * 0.5 && along >= -size
        };
        match lines.last_mut().filter(|_| same) {
            Some(l) => l.push(k),
            None => lines.push(vec![k]),
        }
    }
    let right = |l: &[usize]| l.iter().any(|k| pdf_order::has_right(&glyphs[*k].text));
    if !lines.iter().any(|l| right(l)) {
        return lines.into_iter().map(|l| (l, None)).collect();
    }
    // Where a glyph is along the line that begins with glyph `a`, and how far from it.
    let place = |a: usize, k: usize| {
        let (a, g) = (glyphs[a], glyphs[k]);
        let (ux, uy) = a.way();
        let along = |p: (f64, f64)| (p.0 - a.origin.0) * ux + (p.1 - a.origin.1) * uy;
        let (from, to) = (along(g.origin), along(g.end));
        (from.min(to), from.max(to), -(g.origin.0 - a.origin.0) * uy + (g.origin.1 - a.origin.1) * ux)
    };
    // The words of such a line can come one by one, the first one at the right, or first the signs of one font and then those of
    // another between them.
    let mut whole: Vec<(Vec<usize>, Vec<(f64, f64)>, bool)> = Vec::new();
    for l in lines {
        let r = right(&l);
        let taken = |a: usize| -> Vec<(f64, f64)> {
            let of = l.iter().filter(|k| !glyphs[**k].text.trim().is_empty() && !pdf_order::is_mark(&glyphs[**k].text));
            of.map(|k| place(a, *k)).map(|p| (p.0, p.1)).collect()
        };
        if let Some((before, there, was)) = whole.last_mut().filter(|w| w.2 || r) {
            let (a, size) = (before[0], glyphs[before[0]].size.max(glyphs[l[0]].size).max(1.0));
            if place(a, l[0]).2.abs() <= size * 0.5 && glyphs[l[0]].unseen == glyphs[a].unseen {
                let mut own = taken(a);
                own.sort_by(|a, b| a.0.total_cmp(&b.0));
                // How much of the shorter one lies over the other.
                let long = |l: &[(f64, f64)]| l.iter().map(|p| p.1 - p.0).sum::<f64>();
                let (mut over, mut k) = (0.0, 0);
                for (f, t) in &own {
                    while k < there.len() && there[k].1 <= *f {
                        k += 1;
                    }
                    over += there[k..].iter().take_while(|p| p.0 < *t).map(|p| (p.1.min(*t) - p.0.max(*f)).max(0.0)).sum::<f64>();
                }
                if over <= long(&own).min(long(there)) * 0.3 {
                    before.extend(l);
                    there.extend(own);
                    there.sort_by(|a, b| a.0.total_cmp(&b.0));
                    *was |= r;
                    continue;
                }
            }
        }
        let mut own = taken(l[0]);
        own.sort_by(|a, b| a.0.total_cmp(&b.0));
        whole.push((l, own, r));
    }
    let sorted: Vec<(Vec<usize>, Option<Line>)> = whole
        .into_iter()
        .map(|(l, _, r)| {
            if !r {
                return (l, None);
            }
            if glyphs[l[0]].unseen {
                // A program that reads scans writes each word in the order of its letters, and the words in the order of the text.
                let mut out: Vec<(Cluster, bool)> = Vec::new();
                for k in &l {
                    let (from, to, _) = place(l[0], *k);
                    if let Some((p, _)) = out.last().filter(|(p, _)| (from - p.to).max(p.from - to) > glyphs[*k].size.max(1.0) * 0.2 && !p.text.ends_with(' ') && !glyphs[*k].text.starts_with(' ')) {
                        let (from, to) = (p.from, p.to);
                        out.push((Cluster { text: " ".into(), glyph: usize::MAX, from, to }, false));
                    }
                    out.push((Cluster { text: glyphs[*k].text.clone(), glyph: *k, from, to }, false));
                }
                return (l, Some(Line::Ready(out)));
            }
            let mut out: Vec<Cluster> = Vec::new();
            let mut waiting: Vec<usize> = Vec::new();
            for (i, k) in l.iter().enumerate() {
                let (from, to, _) = place(l[0], *k);
                if pdf_order::is_mark(&glyphs[*k].text) {
                    // A mark belongs to the letter that it stands over; at a border, to the one right of it.
                    let middle = (from + to) / 2.0;
                    let edge = glyphs[*k].size * 0.02;
                    let next = l[i + 1..].iter().find(|n| !pdf_order::is_mark(&glyphs[**n].text)).map(|n| place(l[0], *n));
                    let over = out.last().is_some_and(|c| c.from + edge < middle && middle < c.to - edge);
                    if !over && next.is_some_and(|n| n.0 - edge <= middle && middle <= n.1 + edge) {
                        waiting.push(*k);
                    } else if let Some(c) = out.last_mut() {
                        c.text += &glyphs[*k].text;
                    } else {
                        waiting.push(*k);
                    }
                    continue;
                }
                let mut text = glyphs[*k].text.clone();
                waiting.drain(..).rev().for_each(|m| text += &glyphs[m].text);
                out.push(Cluster { text, glyph: *k, from, to });
            }
            out.sort_by(|a, b| (a.from + a.to).total_cmp(&(b.from + b.to)));
            // Cells: wide gaps part a row of a table. Each cell has its own order, and they follow as the file has them.
            let mut cells: Vec<Vec<Cluster>> = Vec::new();
            for c in out {
                let size = glyphs[c.glyph].size.max(1.0);
                match cells.last_mut().and_then(|l| Some((l.last()?.to, l))).filter(|(to, _)| c.from - to <= size * 2.0) {
                    Some((to, l)) => {
                        if c.from - to > size * 0.2 && !l.last().is_some_and(|p| p.text.ends_with(' ')) && !c.text.starts_with(' ') {
                            l.push(Cluster { text: " ".into(), glyph: usize::MAX, from: to, to: c.from });
                        }
                        l.push(c);
                    }
                    None => cells.push(vec![c]),
                }
            }
            cells.sort_by_key(|l| l.iter().filter(|c| !c.text.trim().is_empty()).map(|c| c.glyph).min());
            (l, Some(Line::Cells(cells)))
        })
        .collect();
    // Which way most letters of the page go.
    let (mut rights, mut lefts) = (0usize, 0usize);
    for c in glyphs.iter().flat_map(|g| g.text.chars()).filter(|c| c.is_alphabetic()) {
        if pdf_order::is_right(c) { rights += 1 } else { lefts += 1 }
    }
    let mut out: Vec<(Vec<usize>, Option<Vec<Cluster>>)> = Vec::new();
    let mut ordered: Vec<Vec<(Cluster, bool)>> = Vec::new();
    for (l, cells) in sorted {
        if let Some(cells) = cells {
            let cells = match cells {
                Line::Cells(c) => c,
                Line::Ready(c) => {
                    ordered.push(c);
                    out.push((l, Some(Vec::new())));
                    continue;
                }
            };
            let mut all = Vec::new();
            for (n, c) in cells.into_iter().enumerate() {
                if n > 0 {
                    all.push((Cluster { text: " ".into(), glyph: usize::MAX, from: 0.0, to: 0.0 }, false));
                }
                let left = pdf_order::goes_left(&c, rights, lefts);
                all.extend(pdf_order::in_order(c, left));
            }
            ordered.push(all);
            out.push((l, Some(Vec::new())));
        } else {
            out.push((l, None));
        }
    }
    pdf_order::turn_brackets(&mut ordered);
    for (o, l) in out.iter_mut().filter_map(|o| o.1.as_mut()).zip(ordered) {
        *o = l.into_iter().map(|c| c.0).collect();
    }
    out
}

#[derive(Default)]
struct Marked {
    /// It is in a hidden layer.
    off: bool,
    /// What its content reads, and the first letter of it.
    reads: Option<String>,
    from: usize,
}

struct Interp<'a> {
    doc: &'a Document,
    fonts: HashMap<(ObjectId, Vec<u8>), Rc<Font>>,
    glyphs: Vec<RawGlyph>,
    /// Layers (optional content groups) that are off: their text is not shown, so it is not found or copied either.
    hidden: std::collections::BTreeSet<ObjectId>,
    /// The open marked-content sections (BMC/BDC .. EMC).
    marked: Vec<Marked>,
    /// A letter came from a font whose widths are a guess.
    guessed: bool,
}

/// The most bytes one content stream may inflate to. A larger one is a decompression bomb: reading it all would stop
/// the app (Rust cannot recover from running out of memory).
pub(crate) const MAX_CONTENT: usize = 64 << 20;

/// The layers that are off when the file opens: the default configuration's /OFF list, or every layer that is not in
/// /ON when its base state is /OFF.
fn hidden_layers(doc: &Document) -> std::collections::BTreeSet<ObjectId> {
    let mut out = std::collections::BTreeSet::new();
    let Some(cat) = doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok()).and_then(|r| doc.get_dictionary(r).ok()) else { return out };
    let Ok(Object::Dictionary(props)) = cat.get(b"OCProperties").map(|o| deref(doc, o)) else { return out };
    let Ok(Object::Dictionary(d)) = props.get(b"D").map(|o| deref(doc, o)) else { return out };
    let refs = |key: &[u8]| -> Vec<ObjectId> {
        match d.get(key).map(|o| deref(doc, o)) {
            Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            _ => vec![],
        }
    };
    if d.get(b"BaseState").ok().and_then(|o| o.as_name().ok()) == Some(b"OFF") {
        let on = refs(b"ON");
        if let Ok(Object::Array(all)) = props.get(b"OCGs").map(|o| deref(doc, o)) {
            out.extend(all.iter().filter_map(|o| o.as_reference().ok()).filter(|id| !on.contains(id)));
        }
    }
    out.extend(refs(b"OFF"));
    out
}

#[derive(Clone)]
struct TextState {
    font: Option<Rc<Font>>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    mode: f64,
}

fn nums(ops: &[Object]) -> Vec<f64> {
    ops.iter().filter_map(|o| number(o)).map(|v| v as f64).collect()
}

impl<'a> Interp<'a> {
    fn font_for(&mut self, res: &Dictionary, name: &[u8]) -> Option<Rc<Font>> {
        let fonts = sub_dict(self.doc, res, b"Font");
        let r = fonts.get(name).ok()?;
        let key = match r {
            Object::Reference(id) => (*id, Vec::new()),
            _ => (ObjectId::default(), name.to_vec()),
        };
        if let Some(f) = self.fonts.get(&key) {
            return Some(f.clone());
        }
        let Object::Dictionary(d) = deref(self.doc, r) else { return None };
        let f = Rc::new(load_font(self.doc, d));
        self.fonts.insert(key, f.clone());
        Some(f)
    }

    /// True when an optional-content entry (a layer, or a membership dictionary of layers) is off.
    fn layer_off(&self, oc: &Object) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let id = oc.as_reference().ok();
        if id.is_some_and(|id| self.hidden.contains(&id)) {
            return true;
        }
        let Object::Dictionary(d) = deref(self.doc, oc) else { return false };
        if d.get(b"Type").ok().and_then(|t| t.as_name().ok()) != Some(b"OCMD") {
            return false;
        }
        let ocgs: Vec<ObjectId> = match d.get(b"OCGs").map(|o| deref(self.doc, o)) {
            Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            Ok(_) => d.get(b"OCGs").ok().and_then(|o| o.as_reference().ok()).into_iter().collect(),
            Err(_) => vec![],
        };
        let off = ocgs.iter().filter(|id| self.hidden.contains(id)).count();
        match d.get(b"P").ok().and_then(|p| p.as_name().ok()).unwrap_or(b"AnyOn") {
            b"AllOn" => off > 0,
            b"AnyOff" => !ocgs.is_empty() && off == 0,
            b"AllOff" => !ocgs.is_empty() && off < ocgs.len(),
            _ => !ocgs.is_empty() && off == ocgs.len(),
        }
    }

    fn run(&mut self, content: &[u8], res: &Dictionary, base: M, depth: usize) {
        // A number such as 1e5 or --3 makes lopdf drop the whole content stream; read it again with those numbers mended.
        let fixed = crate::pdf_repair::fix_numbers(content);
        let Ok(c) = Content::decode(fixed.as_deref().unwrap_or(content)) else { return };
        let mut ctm = base;
        let mut stack: Vec<(M, TextState)> = Vec::new();
        let mut ts = TextState { font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, mode: 0.0 };
        let (mut tm, mut tlm) = (ID, ID);
        for op in &c.operations {
            let a = &op.operands;
            let n = nums(a);
            match op.operator.as_str() {
                "q" => stack.push((ctm, ts.clone())),
                "Q" => {
                    if let Some((m, t)) = stack.pop() {
                        ctm = m;
                        ts = t;
                    }
                }
                "cm" if n.len() == 6 => ctm = mul([n[0], n[1], n[2], n[3], n[4], n[5]], ctm),
                "BT" => {
                    tm = ID;
                    tlm = ID;
                }
                "Tf" => {
                    if let Some(Object::Name(name)) = a.first() {
                        ts.font = self.font_for(res, name);
                    }
                    ts.size = n.last().copied().unwrap_or(0.0);
                }
                "Tc" if !n.is_empty() => ts.tc = n[0],
                "Tw" if !n.is_empty() => ts.tw = n[0],
                "Tz" if !n.is_empty() => ts.th = n[0] / 100.0,
                "TL" if !n.is_empty() => ts.tl = n[0],
                "Ts" if !n.is_empty() => ts.rise = n[0],
                "Tr" if !n.is_empty() => ts.mode = n[0],
                "Td" | "TD" if n.len() == 2 => {
                    if op.operator == "TD" {
                        ts.tl = -n[1];
                    }
                    tlm = mul([1.0, 0.0, 0.0, 1.0, n[0], n[1]], tlm);
                    tm = tlm;
                }
                "Tm" if n.len() == 6 => {
                    tlm = [n[0], n[1], n[2], n[3], n[4], n[5]];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -ts.tl], tlm);
                    tm = tlm;
                }
                "BMC" => self.marked.push(Marked::default()),
                "BDC" => {
                    let props = sub_dict(self.doc, res, b"Properties");
                    let told = match a.get(1) {
                        Some(Object::Name(p)) => props.get(p).ok(),
                        o => o,
                    };
                    let off = a.first().and_then(|t| t.as_name().ok()) == Some(b"OC") && told.is_some_and(|o| self.layer_off(o));
                    let reads = told.and_then(|o| deref(self.doc, o).as_dict().ok()).and_then(|d| deref(self.doc, d.get(b"ActualText").ok()?).as_str().ok()).map(crate::pdf::text_string);
                    self.marked.push(Marked { off, reads, from: self.glyphs.len() });
                }
                "EMC" => {
                    if let Some(Marked { reads: Some(t), from, .. }) = self.marked.pop() {
                        self.guessed |= !reads_as(&mut self.glyphs[from..], &t);
                    }
                }
                "Tj" => {
                    if let Some(Object::String(s, _)) = a.first() {
                        self.show(s, &ts, &mut tm, ctm);
                    }
                }
                "'" | "\"" => {
                    if op.operator == "\"" && n.len() >= 2 {
                        ts.tw = n[0];
                        ts.tc = n[1];
                    }
                    tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -ts.tl], tlm);
                    tm = tlm;
                    if let Some(Object::String(s, _)) = a.last() {
                        self.show(s, &ts, &mut tm, ctm);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = a.first() {
                        for it in items {
                            match it {
                                Object::String(s, _) => self.show(s, &ts, &mut tm, ctm),
                                o => {
                                    if let Some(v) = number(o) {
                                        let step = -(v as f64) / 1000.0 * ts.size;
                                        let down = ts.font.as_ref().is_some_and(|f| f.map.as_ref().is_some_and(|m| m.down));
                                        tm = mul(if down { [1.0, 0.0, 0.0, 1.0, 0.0, step] } else { [1.0, 0.0, 0.0, 1.0, step * ts.th, 0.0] }, tm);
                                    }
                                }
                            }
                        }
                    }
                }
                "Do" if depth < 4 => {
                    if let Some(Object::Name(name)) = a.first() {
                        let xo = sub_dict(self.doc, res, b"XObject");
                        if let Ok(Object::Reference(id)) = xo.get(name) {
                            if let Ok(Object::Stream(s)) = self.doc.get_object(*id) {
                                if s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Form") && !s.dict.get(b"OC").is_ok_and(|oc| self.layer_off(oc)) {
                                    let fm = match s.dict.get(b"Matrix").map(|o| deref(self.doc, o)) {
                                        Ok(Object::Array(m)) if m.len() == 6 => {
                                            let v: Vec<f64> = m.iter().filter_map(|o| number(deref(self.doc, o))).map(|x| x as f64).collect();
                                            if v.len() == 6 { [v[0], v[1], v[2], v[3], v[4], v[5]] } else { ID }
                                        }
                                        _ => ID,
                                    };
                                    let own = sub_dict(self.doc, &s.dict, b"Resources");
                                    let form_res = if own.is_empty() { res.clone() } else { own };
                                    if let Ok(data) = s.decompressed_content_with_limit(MAX_CONTENT) {
                                        self.run(&data, &form_res, mul(fm, ctm), depth + 1);
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn show(&mut self, s: &[u8], ts: &TextState, tm: &mut M, ctm: M) {
        let Some(font) = ts.font.clone() else { return };
        let hidden = self.marked.iter().any(|m| m.off);
        // A piece with text of its own needs the places of all its shapes.
        let told = self.marked.iter().any(|m| m.reads.is_some());
        let down = font.map.as_ref().is_some_and(|m| m.down);
        let mut rest = s;
        while !rest.is_empty() {
            let (code, next) = rest.split_at(font.map.as_ref().map_or(1, |m| m.length(rest)));
            rest = next;
            let w0 = font.width(code) / 1000.0;
            let text = font.unicode(code);
            let trm = mul([ts.size * ts.th, 0.0, 0.0, ts.size, 0.0, ts.rise], mul(*tm, ctm));
            // The sides of the sign, and where the next one starts. From top to bottom, a sign hangs under the middle of its upper side.
            let drop = font.drop / 1000.0;
            let (l, r, b, t) = if down { (-w0 / 2.0, w0 / 2.0, -drop, 0.0) } else { (0.0, w0, -0.21, 0.8) };
            let corners = [apply(trm, l, b), apply(trm, r, b), apply(trm, l, t), apply(trm, r, t)];
            let xs = corners.iter().map(|c| c.0);
            let ys = corners.iter().map(|c| c.1);
            let (x0, x1) = (xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max));
            let (y0, y1) = (ys.clone().fold(f64::MAX, f64::min), ys.fold(f64::MIN, f64::max));
            if (told || !text.is_empty()) && !hidden {
                self.guessed |= font.guessed;
                let size = (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
                let end = if down { apply(trm, 0.0, -drop) } else { apply(trm, w0, 0.0) };
                self.glyphs.push(RawGlyph { text, bbox: (x0, y0, x1, y1), size, origin: apply(trm, 0.0, 0.0), end, unseen: ts.mode == 3.0 || ts.mode == 7.0, near: false });
            }
            let space = ts.tc + if code == b" " { ts.tw } else { 0.0 };
            let step = if down { (0.0, -drop * ts.size - space) } else { ((w0 * ts.size + space) * ts.th, 0.0) };
            *tm = mul([1.0, 0.0, 0.0, 1.0, step.0, step.1], *tm);
        }
    }
}

/// Gives glyphs the text that the file says they read, each its share of the letters. False: they stand in more than one line, so a
/// share can be in the wrong one.
fn reads_as(glyphs: &mut [RawGlyph], t: &str) -> bool {
    let n = glyphs.len();
    // The hyphen at the end of a line, which the page shows, is a soft one in the text: it stays as the page has it.
    if n == 0 || t == "\u{AD}" {
        return true;
    }
    let letters: Vec<char> = pdf_order::plain(t.chars().filter(|c| !c.is_control()).collect()).chars().collect();
    if glyphs.iter().flat_map(|g| g.text.chars()).eq(letters.iter().copied()) {
        return true;
    }
    let one_line = glyphs.iter().all(|g| glyphs[0].step(g).1.abs() <= g.size * 0.5);
    for g in glyphs.iter_mut() {
        g.text.clear();
        g.near = true;
    }
    let right = letters.iter().any(|c| pdf_order::is_right(*c));
    if right && letters.iter().any(|c| c.is_alphanumeric() && !pdf_order::is_right(*c)) {
        // Two directions: in one piece, so that its order stays.
        let (a, b) = glyphs.iter().fold((glyphs[0].bbox, glyphs[0].end), |(a, _), g| ((a.0.min(g.bbox.0), a.1.min(g.bbox.1), a.2.max(g.bbox.2), a.3.max(g.bbox.3)), g.end));
        (glyphs[0].bbox, glyphs[0].end) = (a, b);
        glyphs[0].text = letters.into_iter().collect();
        return one_line;
    }
    let mut order: Vec<usize> = (0..n).collect();
    if right && glyphs[n - 1].end.0 > glyphs[0].origin.0 {
        order.reverse();
    }
    // Marks go with the letter before them.
    let mut k = 0;
    for (i, c) in letters.iter().enumerate() {
        if i == 0 || !pdf_order::is_mark(c.encode_utf8(&mut [0; 4])) {
            k = i * n / letters.len();
        }
        glyphs[order[k]].text.push(*c);
    }
    one_line
}

fn crop_rect(doc: &Document, page: &Dictionary) -> (f64, f64, f64, f64) {
    for key in [&b"CropBox"[..], b"MediaBox"] {
        if let Ok(Object::Array(a)) = page.get(key).map(|o| deref(doc, o)) {
            let v: Vec<f64> = a.iter().filter_map(|o| number(deref(doc, o))).map(|x| x as f64).collect();
            if v.len() == 4 {
                let (x0, x1) = (v[0].min(v[2]), v[0].max(v[2]));
                let (y0, y1) = (v[1].min(v[3]), v[1].max(v[3]));
                if x1 > x0 && y1 > y0 {
                    return (x0, y0, x1 - x0, y1 - y0);
                }
            }
        }
    }
    (0.0, 0.0, 595.0, 842.0)
}

/// Text and character boxes of every page, in content-stream order.
pub fn pages_text(bytes: &[u8]) -> Result<Vec<PageText>, String> {
    let doc = load(bytes)?;
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(page_text(&doc, id));
    }
    Ok(out)
}

fn page_text(doc: &Document, id: ObjectId) -> PageText {
    page_marks(doc, id).text
}

/// The text of a page with what a redaction must know of it.
#[derive(Default)]
pub(crate) struct PageMarks {
    pub text: PageText,
    /// For each character of `text`: its place is only near, as the page does not draw it (the text layer of a scan) or draws shapes
    /// that the file has one text for.
    pub unseen: Vec<bool>,
    /// The places of some letters are a guess.
    pub guessed: bool,
}

pub(crate) fn page_marks(doc: &Document, id: ObjectId) -> PageMarks {
    let Ok(page) = flat_page(doc, id) else { return PageMarks::default() };
    let res = sub_dict(doc, &page, b"Resources");
    let content = doc.get_page_content_with_limit(id, MAX_CONTENT).unwrap_or_default();
    let mut it = Interp { doc, fonts: HashMap::new(), glyphs: Vec::new(), hidden: hidden_layers(doc), marked: Vec::new(), guessed: false };
    it.run(&content, &res, ID, 0);
    let (x0, y0, w, h) = crop_rect(doc, &page);
    let rot = page.get(b"Rotate").ok().map(|o| deref(doc, o)).and_then(crate::pdf::as_i64).unwrap_or(0).rem_euclid(360);
    let norm = |x: f64, y: f64| -> (f32, f32) {
        let (u, v) = ((x - x0) / w, (y0 + h - y) / h);
        let (a, b) = match rot {
            90 => (1.0 - v, u),
            180 => (1.0 - u, 1.0 - v),
            270 => (v, 1.0 - u),
            _ => (u, v),
        };
        (a.clamp(0.0, 1.0) as f32, b.clamp(0.0, 1.0) as f32)
    };
    let glyphs: Vec<&RawGlyph> = it.glyphs.iter().filter(|g| !g.text.is_empty()).collect();
    let mut chars: Vec<(char, Option<Rect>)> = Vec::new();
    let mut unseen = Vec::new();
    let mut put = |t: &str, g: Option<&RawGlyph>| {
        let Some(g) = g else {
            chars.extend(t.chars().map(|c| (c, None)));
            return;
        };
        let (a, b) = (norm(g.bbox.0, g.bbox.1), norm(g.bbox.2, g.bbox.3));
        let rect = Rect { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0), b: a.1.max(b.1) };
        chars.extend(t.chars().map(|c| (c, if c == ' ' { None } else { Some(rect) })));
        unseen.resize(chars.len(), g.unseen || g.near);
    };
    for (n, (line, sorted)) in lines_of(&glyphs).into_iter().enumerate() {
        if n > 0 {
            put("\n", None);
        }
        if let Some(clusters) = sorted {
            for c in clusters {
                // The parts of a letter and its marks have the place of the letter.
                put(&c.text, glyphs.get(c.glyph).copied());
            }
            continue;
        }
        let mut prev: Option<&RawGlyph> = None;
        for g in line.into_iter().map(|k| glyphs[k]) {
            if let Some(p) = prev {
                if p.step(g).0 > g.size.max(p.size).max(1.0) * 0.2 && !p.text.ends_with(' ') && !g.text.starts_with(' ') {
                    put(" ", None);
                }
            }
            put(&g.text, Some(g));
            prev = Some(g);
        }
    }
    unseen.resize(chars.len(), false);
    PageMarks { text: PageText { chars }, unseen, guessed: it.guessed }
}

/// Text and character boxes of one page (zero-based), for selecting text on that page.
pub fn page(bytes: &[u8], index: usize) -> Result<PageText, String> {
    let doc = load(bytes)?;
    let id = *doc.get_pages().values().nth(index).ok_or("No such page")?;
    Ok(page_text(&doc, id))
}

/// For every page that contains `query` (case-insensitive): its zero-based index and the boxes of the matches.
pub fn search(bytes: &[u8], query: &str) -> Result<Vec<(usize, Vec<Rect>)>, String> {
    Ok(pages_text(bytes)?.iter().enumerate().filter_map(|(i, p)| Some(p.find(query)).filter(|r| !r.is_empty()).map(|r| (i, r))).collect())
}
