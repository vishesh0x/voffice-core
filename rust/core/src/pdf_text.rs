//! Text of PDF pages with the position of every character, for search highlighting and copying.
//!
//! A small content-stream interpreter: graphics and text state, the text-showing operators, form XObjects and font decoding
//! (ToUnicode maps, WinAnsi / MacRoman with Differences, composite fonts with the default two-byte encoding). Text is kept in
//! content-stream order, like PDFBox's default stripper; spaces and line breaks are inferred from gaps and baseline changes.

use crate::pdf::{deref, flat_page, load, number, sub_dict};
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
    two_byte: bool,
    widths: HashMap<u32, f64>, // in 1/1000 em
    default_width: f64,
    to_unicode: HashMap<u32, String>,
    encoding: Vec<Option<String>>, // 256 entries for simple fonts
    /// The places of the letters are a guess: the file gives no widths and names no standard font, or it has a letter code
    /// that this reader does not know.
    guessed: bool,
}

impl Font {
    fn width(&self, code: u32) -> f64 {
        self.widths.get(&code).copied().unwrap_or(self.default_width)
    }

    fn unicode(&self, code: u32) -> String {
        if let Some(s) = self.to_unicode.get(&code) {
            return s.clone();
        }
        if !self.two_byte {
            if let Some(Some(s)) = self.encoding.get(code as usize) {
                return s.clone();
            }
        }
        String::new()
    }
}

fn hex_units(b: &[u8]) -> String {
    let units: Vec<u16> = if b.len() == 1 { vec![b[0] as u16] } else { b.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect() };
    String::from_utf16_lossy(&units)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Hex(Vec<u8>),
    Open,
    Close,
    Word(String),
}

fn cmap_tokens(d: &[u8]) -> Vec<Tok> {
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
            _ => i += 1,
        }
    }
    out
}

fn be_int(b: &[u8]) -> u32 {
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
        f.two_byte = true;
        f.guessed = !matches!(dict.get(b"Encoding").map(|o| deref(doc, o)), Ok(Object::Name(n)) if n == b"Identity-H" || n.ends_with(b"UCS2-H") || n.ends_with(b"UTF16-H"));
        f.default_width = 1000.0;
        let desc = match dict.get(b"DescendantFonts").map(|o| deref(doc, o)) {
            Ok(Object::Array(a)) => a.first().map(|o| deref(doc, o).clone()),
            _ => None,
        };
        if let Some(Object::Dictionary(d)) = desc {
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
}

struct Interp<'a> {
    doc: &'a Document,
    fonts: HashMap<(ObjectId, Vec<u8>), Rc<Font>>,
    glyphs: Vec<RawGlyph>,
    /// Layers (optional content groups) that are off: their text is not shown, so it is not found or copied either.
    hidden: std::collections::BTreeSet<ObjectId>,
    /// For each open marked-content section (BMC/BDC .. EMC): whether it is in a hidden layer.
    marked: Vec<bool>,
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
                "BMC" => self.marked.push(false),
                "BDC" => {
                    let off = a.first().and_then(|t| t.as_name().ok()) == Some(b"OC") && match a.get(1) {
                        Some(Object::Name(p)) => sub_dict(self.doc, res, b"Properties").get(p).map(|o| self.layer_off(o)).unwrap_or(false),
                        Some(o) => self.layer_off(o),
                        None => false,
                    };
                    self.marked.push(off);
                }
                "EMC" => {
                    self.marked.pop();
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
                                        tm = mul([1.0, 0.0, 0.0, 1.0, -(v as f64) / 1000.0 * ts.size * ts.th, 0.0], tm);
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
        let hidden = self.marked.iter().any(|&off| off);
        let step = if font.two_byte { 2 } else { 1 };
        for chunk in s.chunks(step) {
            let code = be_int(chunk);
            let w0 = font.width(code) / 1000.0;
            let text = font.unicode(code);
            let trm = mul([ts.size * ts.th, 0.0, 0.0, ts.size, 0.0, ts.rise], mul(*tm, ctm));
            let corners = [apply(trm, 0.0, -0.21), apply(trm, w0, -0.21), apply(trm, 0.0, 0.8), apply(trm, w0, 0.8)];
            let xs = corners.iter().map(|c| c.0);
            let ys = corners.iter().map(|c| c.1);
            let (x0, x1) = (xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max));
            let (y0, y1) = (ys.clone().fold(f64::MAX, f64::min), ys.fold(f64::MIN, f64::max));
            if !text.is_empty() && !hidden {
                self.guessed |= font.guessed;
                let size = (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
                self.glyphs.push(RawGlyph { text, bbox: (x0, y0, x1, y1), size, origin: apply(trm, 0.0, 0.0), end: apply(trm, w0, 0.0), unseen: ts.mode == 3.0 || ts.mode == 7.0 });
            }
            let tx = (w0 * ts.size + ts.tc + if !font.two_byte && code == 32 { ts.tw } else { 0.0 }) * ts.th;
            *tm = mul([1.0, 0.0, 0.0, 1.0, tx, 0.0], *tm);
        }
    }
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
    /// For each character of `text`: the page does not draw it (the text layer of a scan).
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
    let mut chars: Vec<(char, Option<Rect>)> = Vec::new();
    let mut unseen = Vec::new();
    let mut prev: Option<&RawGlyph> = None;
    for g in &it.glyphs {
        if let Some(p) = prev {
            // Measure along the previous glyph's own writing direction, so rotated text keeps its lines together.
            let (dx, dy) = (p.end.0 - p.origin.0, p.end.1 - p.origin.1);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 1e-9 { (dx / len, dy / len) } else { (1.0, 0.0) };
            let (vx, vy) = (g.origin.0 - p.end.0, g.origin.1 - p.end.1);
            let (along, across) = (vx * ux + vy * uy, -vx * uy + vy * ux);
            let size = g.size.max(p.size).max(1.0);
            if across.abs() > size * 0.5 || along < -size {
                if chars.last().map(|c| c.0) != Some('\n') {
                    chars.push(('\n', None));
                }
            } else if along > size * 0.2 && chars.last().map(|c| c.0 != ' ').unwrap_or(false) && !g.text.starts_with(' ') {
                chars.push((' ', None));
            }
        }
        let (a, b) = (norm(g.bbox.0, g.bbox.1), norm(g.bbox.2, g.bbox.3));
        let rect = Rect { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0), b: a.1.max(b.1) };
        for c in g.text.chars() {
            chars.push((c, if c == ' ' { None } else { Some(rect) }));
        }
        unseen.resize(chars.len(), g.unseen);
        prev = Some(g);
    }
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
