//! Rich Text Format reader / writer (port of `Rtf.kt`): paragraphs, character formatting (font, size, colour, highlight,
//! strike, underline kinds, character spacing, small caps, super/subscript, links), alignment, lists, tables, PNG / JPEG
//! pictures and unicode escapes. There is no stylesheet mapping: heading styles are not read from or written to one.
//!
//! Endnotes are written where their mark is, as Word writes them (`{\super\chftn}{\footnote\ftnalt ...}`), and a
//! `\footnote` group with `\ftnalt` is read as an endnote, its mark put where the group was.
//!
//! The file is read as Latin-1 text (one char per byte), as the Kotlin reader did.

use super::codepage;
use super::kt;
use super::{endnotes, lists, runs, Doc, DocError, Image, Look, Looks, PStyle, PageSetup, Para, Run, Table};
use std::collections::HashMap;

const SKIP_DEST: [&str; 21] = [
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "headerl", "headerr", "footerl", "footerr",
    "generator", "listtable", "listoverridetable", "rsidtbl", "revtbl", "themedata", "colorschememapping", "datastore", "xmlnstbl",
    "latentstyles", "fldinst", "object",
];

#[derive(Clone)]
struct St {
    b: bool,
    i: bool,
    u: bool,
    /// Underline kind of `Run::u_style` (0 single, 1 double, 2 dotted, 3 wavy, 4 dashed).
    u_style: i32,
    /// Character spacing in points (`\expndtw` twentieths of a point, `\expnd` quarter points).
    spacing: f32,
    small_caps: bool,
    /// `\striked1` (double strikethrough) and `\caps` (shown in capitals).
    dstrike: bool,
    caps: bool,
    skip: bool,
    uc: i32,
    fs: i32,
    list_text: bool,
    f: i32,
    cf: i32,
    strike: bool,
    /// Hidden text (`\v`).
    hidden: bool,
    pict: bool,
    hl: i32,
    va: i32,
    link: Option<String>,
    inst: bool,
    /// Inside a header/footer/footnote destination: 1 header, 2 footer, 3 first-page header, 4 first-page footer, 5 footnote.
    dest: u8,
    /// A `\footnote` destination with `\ftnalt`: an endnote.
    alt: bool,
}

impl Default for St {
    fn default() -> Self {
        St { b: false, i: false, u: false, u_style: 0, spacing: 0.0, small_caps: false, dstrike: false, caps: false, skip: false, uc: 1, fs: 0, list_text: false, f: -1, cf: 0, strike: false, hidden: false, pict: false, hl: 0, va: 0, link: None, inst: false, dest: 0, alt: false }
    }
}

fn damaged() -> DocError {
    DocError("This RTF file is damaged".into())
}

/// A digit string as a number, held at i32::MAX when it is larger. Word writes numbers that fit in 32 bits, but a file
/// with `\fs99999999999999` is still a document: the Kotlin reader refused the whole file there.
fn int(s: &[char]) -> Result<i32, DocError> {
    let digits = s.iter().skip_while(|&&c| c == '0');
    let mut v: i64 = 0;
    for c in digits {
        let d = c.to_digit(10).ok_or_else(damaged)? as i64;
        v = (v * 10 + d).min(i32::MAX as i64);
    }
    Ok(v as i32)
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic()
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// Java's `\s`.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

fn find(src: &[char], pat: &str, from: usize) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    if p.len() > src.len() {
        return None;
    }
    (from..=src.len() - p.len()).find(|&i| src[i..i + p.len()] == p[..])
}

fn starts(src: &[char], at: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    at + p.len() <= src.len() && src[at..at + p.len()] == p[..]
}

/// The first `\word` followed by a number (regex `\\word(-?\d+)`, or `\\word(\d+)` without `neg`), as its text.
fn word_num(src: &[char], word: &str, neg: bool) -> Option<Vec<char>> {
    let pat = format!("\\{word}");
    let mut from = 0;
    while let Some(at) = find(src, &pat, from) {
        let mut e = at + pat.chars().count();
        let s = e;
        if neg && e < src.len() && src[e] == '-' {
            e += 1;
        }
        let ds = e;
        while e < src.len() && is_digit(src[e]) {
            e += 1;
        }
        if e > ds {
            return Some(src[s..e].to_vec());
        }
        from = at + 1;
    }
    None
}

/// Removes every match of `\{[^}]*\}`, then of `\\[a-z*]+-?\d*\s?`.
fn clean_font_name(s: &[char]) -> String {
    let mut a: Vec<char> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == '{' {
            if let Some(e) = s[i + 1..].iter().position(|&c| c == '}') {
                i += e + 2;
                continue;
            }
        }
        a.push(s[i]);
        i += 1;
    }
    let mut b: Vec<char> = Vec::new();
    let mut i = 0;
    while i < a.len() {
        if a[i] == '\\' {
            let mut e = i + 1;
            while e < a.len() && (a[e].is_ascii_lowercase() || a[e] == '*') {
                e += 1;
            }
            if e > i + 1 {
                if e < a.len() && a[e] == '-' {
                    e += 1;
                }
                while e < a.len() && is_digit(a[e]) {
                    e += 1;
                }
                if e < a.len() && is_space(a[e]) {
                    e += 1;
                }
                i = e;
                continue;
            }
        }
        b.push(a[i]);
        i += 1;
    }
    kt::trim(&b.iter().collect::<String>()).to_string()
}

/// Font names by number from {\fonttbl ...}, and the code page of each font that names one (\fcharsetN).
fn font_table(src: &[char]) -> Result<(HashMap<i32, String>, HashMap<i32, u32>), DocError> {
    let mut out = HashMap::new();
    let mut pages = HashMap::new();
    let Some(start) = find(src, "{\\fonttbl", 0) else { return Ok((out, pages)) };
    let mut depth = 0i32;
    let mut end = start;
    while end < src.len() {
        if src[end] == '{' {
            depth += 1;
        } else if src[end] == '}' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        end += 1;
    }
    let from = (start + 9).min(end);
    let s = &src[from..end];
    // Regex `\{\\f(\d+)([^;]*);`, matches taken left to right without overlap.
    let mut i = 0;
    while i < s.len() {
        if starts(s, i, "{\\f") {
            let ds = i + 3;
            let mut e = ds;
            while e < s.len() && is_digit(s[e]) {
                e += 1;
            }
            if e > ds {
                if let Some(semi) = s[e..].iter().position(|&c| c == ';') {
                    let name = clean_font_name(&s[e..e + semi]);
                    let n = int(&s[ds..e])?;
                    if let Some(cp) = word_num(&s[e..e + semi], "fcharset", false).and_then(|d| int(&d).ok()).and_then(codepage::of_charset) {
                        pages.insert(n, cp);
                    }
                    if !name.is_empty() {
                        out.insert(n, name);
                    }
                    i = e + semi + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    Ok((out, pages))
}

/// Colours from {\colortbl;...}: index 0 is "automatic" (0).
fn color_table(src: &[char]) -> Result<Vec<i32>, DocError> {
    let Some(start) = find(src, "{\\colortbl", 0) else { return Ok(vec![0]) };
    let Some(end) = src[start..].iter().position(|&c| c == '}').map(|p| p + start) else { return Ok(vec![0]) };
    let body: String = src[(start + 10).min(end)..end].iter().collect();
    let mut parts: Vec<&str> = body.split(';').collect();
    parts.pop();
    let mut out = Vec::new();
    for e in parts {
        let ec: Vec<char> = e.chars().collect();
        let c = |n: &str| -> Result<i32, DocError> {
            let pat = format!("\\{n}");
            let mut from = 0;
            while let Some(at) = find(&ec, &pat, from) {
                let ds = at + pat.len();
                let mut k = ds;
                while k < ec.len() && is_digit(ec[k]) {
                    k += 1;
                }
                if k > ds {
                    return int(&ec[ds..k]);
                }
                from = at + 1;
            }
            Ok(-1)
        };
        let red = c("red")?;
        let ch = |v: i32| v.clamp(0, 255);
        out.push(if red < 0 { 0 } else { (0xFF << 24) | (ch(red) << 16) | (ch(c("green")?) << 8) | ch(c("blue")?) });
    }
    Ok(out)
}

/// Windows-1252 as Java decodes it (the five undefined bytes become U+FFFD).
fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD,
        0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('\u{FFFD}')
    } else {
        b as char
    }
}

/// The link of a field instruction: `HYPERLINK\s+(?:\\l\s+)?"([^"]+)"`, "#name" for a bookmark.
fn hyperlink(inst: &str) -> Option<String> {
    let c: Vec<char> = inst.chars().collect();
    let mut from = 0;
    while let Some(at) = find(&c, "HYPERLINK", from) {
        from = at + 1;
        let mut k = at + 9;
        let ws = k;
        while k < c.len() && is_space(c[k]) {
            k += 1;
        }
        if k == ws {
            continue;
        }
        let try_quote = |mut k: usize| -> Option<String> {
            if k < c.len() && c[k] == '"' {
                k += 1;
                let s = k;
                while k < c.len() && c[k] != '"' {
                    k += 1;
                }
                if k < c.len() && k > s {
                    return Some(c[s..k].iter().collect());
                }
            }
            None
        };
        // The optional `\l` switch first (the regex tries it before skipping it).
        let mut got = None;
        if starts(&c, k, "\\l") {
            let mut j = k + 2;
            let s = j;
            while j < c.len() && is_space(c[j]) {
                j += 1;
            }
            if j > s {
                got = try_quote(j);
            }
        }
        if got.is_none() {
            got = try_quote(k);
        }
        if let Some(u) = got {
            return Some(if inst.contains("\\l ") { format!("#{u}") } else { u });
        }
    }
    None
}

/// Reads an RTF file.
pub fn read(bytes: &[u8]) -> Result<Doc, DocError> {
    let src: Vec<char> = bytes.iter().map(|&b| b as char).collect();
    let n = src.len();
    if !src.iter().collect::<String>().trim_start_matches(kt::ws).starts_with("{\\rtf") {
        return Err(DocError("Not an RTF file".into()));
    }
    let (fonts, font_pages) = font_table(&src)?;
    // The code page of \'hh bytes: the document's (\ansicpgN, \mac, \pc, \pca), unless the font names its own.
    let head = &src[..n.min(400)];
    let ansi_page = match word_num(head, "ansicpg", false).and_then(|d| int(&d).ok()) {
        Some(cp) if cp > 0 => cp as u32,
        _ if find(head, "\\mac", 0).is_some() => 10000,
        _ if find(head, "\\pca", 0).is_some() => 850,
        _ if find(head, "\\pc", 0).is_some_and(|i| !head.get(i + 3).is_some_and(|c| c.is_ascii_alphabetic())) => 437,
        _ => 1252,
    };
    let colors = color_table(&src)?;
    let deff = match word_num(&src[..n.min(400)], "deff", false) {
        Some(d) => int(&d)?,
        None => 0,
    };
    let tw = |word: &str| -> Option<f32> { word_num(&src, word, true).and_then(|d| d.iter().collect::<String>().parse::<f32>().ok()).map(|v| v / 20.0) };
    let d = PageSetup::default();
    let page = PageSetup {
        w: tw("paperw").unwrap_or(d.w),
        h: tw("paperh").unwrap_or(d.h),
        left: tw("margl").unwrap_or(d.left),
        right: tw("margr").unwrap_or(d.right),
        top: tw("margt").unwrap_or(d.top),
        bottom: tw("margb").unwrap_or(d.bottom),
        ..d
    };

    let mut r = Reader {
        paras: Vec::new(),
        runs: Vec::new(),
        sb: String::new(),
        fonts,
        font_pages,
        ansi_page,
        lead: None,
        colors,
        deff,
        sb0: None,
        sa0: None,
        sl0: None,
        li0: 0.0,
        fi0: 0.0,
        keeps: (None, None, None),
        page_next: false,
        cur: St::default(),
        align: 0,
        max_fs: 0,
        pending_pics: Vec::new(),
        list_label: String::new(),
        list_kind: None,
        in_tbl: false,
        cell: String::new(),
        row_cells: Vec::new(),
        table_rows: Vec::new(),
        table_edges: None,
        table_lines: false,
        inst: String::new(),
        high: None,
        header: String::new(),
        footer: String::new(),
        first_header: String::new(),
        section_parts: Vec::new(),
        same_section: false,
        first_footer: String::new(),
        footnote: String::new(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        note_para: None,
    };
    let mut stack: Vec<St> = Vec::new();
    let mut pict_hex = String::new();
    let mut pict_kind = "";
    let mut pict_w = 0f32;
    let mut pict_scale = 100f32;
    let mut pict_depth: i64 = -1;
    let mut row_edges: Vec<i32> = Vec::new();
    let mut cell_border = false;
    // The page of the section that is being read, and where the sections before it end.
    let mut sec = page.clone();
    let mut ends: Vec<(usize, PageSetup)> = Vec::new();

    let mut k = 0usize;
    while k < n {
        let ch = src[k];
        match ch {
            '{' => {
                stack.push(r.cur.clone());
                k += 1;
            }
            '}' => {
                if r.cur.pict && stack.last().map_or(true, |s| !s.pict) {
                    if pict_kind == "png" || pict_kind == "jpeg" {
                        let hb = pict_hex.as_bytes();
                        let bytes: Vec<u8> = (0..hb.len() / 2)
                            .map(|j| (((hex(hb[2 * j]) << 4) | hex(hb[2 * j + 1])) & 0xFF) as u8)
                            .collect();
                        let frac = if pict_w > 0.0 { (pict_w * pict_scale / 100.0 / sec.text_width()).clamp(0.1, 1.0) } else { 0.6 };
                        if let Some(im) = Image::from_raw(bytes, frac) {
                            r.pending_pics.push(im);
                        }
                    }
                    pict_hex.clear();
                    pict_kind = "";
                    pict_w = 0.0;
                    pict_scale = 100.0;
                    pict_depth = -1;
                }
                // An endnote (`\ftnalt`) keeps its place in the text: its mark goes where the note was, once the group is
                // closed. A footnote's mark is not put in the text (as before endnotes were read).
                let mut endnote = None;
                if r.cur.dest == 5 && stack.last().map_or(true, |s| s.dest != 5) {
                    let note = kt::trim(&std::mem::take(&mut r.footnote)).to_string();
                    if r.cur.alt {
                        if !r.cur.skip && !r.cur.list_text && !r.cur.inst {
                            endnote = Some(note);
                        }
                    } else if !note.is_empty() {
                        r.footnotes.push(note);
                    }
                }
                if r.cur.list_text && stack.last().map_or(true, |s| !s.list_text) {
                    r.list_kind = Some(if r.list_label.chars().any(|c| c.is_numeric() || c.is_alphabetic()) {
                        PStyle::Number
                    } else {
                        PStyle::Bullet
                    });
                    r.list_label.clear();
                } else {
                    r.flush();
                }
                if let Some(s) = stack.pop() {
                    r.cur = s;
                }
                if r.cur.alt {
                    // Still inside an endnote: its paragraph settings stay its own.
                } else if let Some(saved) = r.note_para.take() {
                    r.restore_para(saved);
                }
                if let Some(note) = endnote {
                    r.endnotes.push(note);
                    r.put(&endnotes::sup(r.endnotes.len()));
                }
                k += 1;
            }
            '\r' | '\n' => k += 1,
            '\\' => {
                k += 1;
                if k >= n {
                    break;
                }
                let c = src[k];
                if c == '\\' || c == '{' || c == '}' {
                    r.put(&c.to_string());
                    k += 1;
                } else if c == '\'' {
                    let h: String = src[k + 1..(k + 3).min(n)].iter().collect();
                    if let Ok(v) = u8::from_str_radix(&h, 16) {
                        r.put_byte(v);
                    }
                    k += 3;
                } else if c == '~' {
                    r.put(" ");
                    k += 1;
                } else if c == '*' {
                    r.cur.skip = true;
                    k += 1;
                } else if c == '-' || c == '_' || c == '|' || c == ':' {
                    k += 1;
                } else if is_letter(c) {
                    let mut e = k;
                    while e < n && is_letter(src[e]) {
                        e += 1;
                    }
                    let word: String = src[k..e].iter().collect();
                    let mut neg = false;
                    if e < n && src[e] == '-' {
                        neg = true;
                        e += 1;
                    }
                    let ds = e;
                    while e < n && is_digit(src[e]) {
                        e += 1;
                    }
                    let num = if e > ds { Some(int(&src[ds..e])? * if neg { -1 } else { 1 }) } else { None };
                    if e < n && src[e] == ' ' {
                        e += 1;
                    }
                    k = e;
                    let lt = r.cur.list_text;
                    match word.as_str() {
                        "sect" if r.cur.dest == 0 && !r.cur.skip => {
                            r.in_tbl = false;
                            // Word needs a paragraph between a table and the end of its section; it is not a paragraph of the text.
                            if !r.runs.is_empty() || !r.sb.is_empty() || !r.pending_pics.is_empty() || r.table_rows.is_empty() {
                                r.end_para();
                            } else {
                                r.emit_table();
                            }
                            r.end_section();
                            ends.push((r.paras.len(), sec.clone()));
                        }
                        // The new section goes on on the same page: the two are one here.
                        "sbknone" if !r.cur.skip && ends.last().is_some_and(|e| e.0 == r.paras.len()) => {
                            ends.pop();
                            r.same_section = true;
                        }
                        "sectd" if !r.cur.skip => sec = page.clone(),
                        "pgwsxn" | "pghsxn" | "marglsxn" | "margrsxn" | "margtsxn" | "margbsxn" | "colsx" if !r.cur.skip => {
                            let v = num.unwrap_or(0) as f32 / 20.0;
                            match word.as_str() {
                                "pgwsxn" => sec.w = v,
                                "pghsxn" => sec.h = v,
                                "marglsxn" => sec.left = v,
                                "margrsxn" => sec.right = v,
                                "margtsxn" => sec.top = v,
                                "margbsxn" => sec.bottom = v,
                                _ => sec.col_gap = v,
                            }
                        }
                        "cols" if !r.cur.skip => sec.cols = num.unwrap_or(1).clamp(1, 4),
                        "par" | "sect" => {
                            if r.cur.dest != 0 && !r.cur.skip {
                                r.dest_text().push('\n');
                            } else if !r.cur.skip && !lt {
                                r.end_para();
                            }
                        }
                        "header" => r.cur.dest = 1,
                        "footer" => r.cur.dest = 2,
                        "headerf" => r.cur.dest = 3,
                        "footerf" => r.cur.dest = 4,
                        "footnote" => r.cur.dest = 5,
                        "ftnalt" => {
                            // An endnote: the paragraph settings in it (\pard, \sa, \li...) are kept for the endnote and
                            // given back to the paragraph around it when the endnote ends.
                            if r.cur.dest == 5 && !r.cur.alt {
                                r.cur.alt = true;
                                if r.note_para.is_none() {
                                    r.note_para = Some(r.save_para());
                                }
                            }
                        }
                        "pard" => {
                            // No emit_table here: Word puts \pard before every table row's cells, so emitting
                            // would split one table into a table per row. end_para emits before real text.
                            r.align = 0;
                            r.sb0 = None;
                            r.sa0 = None;
                            r.sl0 = None;
                            r.li0 = 0.0;
                            r.fi0 = 0.0;
                            r.keeps = (None, None, None);
                            if !lt {
                                r.in_tbl = false;
                            }
                        }
                        "sb" => {
                            if !lt {
                                r.sb0 = Some((num.unwrap_or(0) as f32 / 20.0).clamp(0.0, 1584.0))
                            }
                        }
                        "sa" => {
                            if !lt {
                                r.sa0 = Some((num.unwrap_or(0) as f32 / 20.0).clamp(0.0, 1584.0))
                            }
                        }
                        "sl" => {
                            if !lt {
                                r.sl0 = num.filter(|&v| v > 0).map(|v| (v as f32 / 240.0).clamp(0.8, 3.0))
                            }
                        }
                        "li" => {
                            if !lt {
                                r.li0 = (num.unwrap_or(0) as f32 / 20.0).clamp(-1584.0, 1584.0)
                            }
                        }
                        "fi" => {
                            if !lt {
                                r.fi0 = (num.unwrap_or(0) as f32 / 20.0).clamp(-1584.0, 1584.0)
                            }
                        }
                        "page" => {
                            if !r.cur.skip {
                                r.page_next = true
                            }
                        }
                        "pagebb" => {
                            if !lt {
                                r.page_next = true
                            }
                        }
                        "pict" => {
                            r.cur.pict = true;
                            r.cur.skip = true;
                            pict_hex.clear();
                            pict_kind = "";
                            pict_w = 0.0;
                            pict_scale = 100.0;
                            pict_depth = stack.len() as i64;
                        }
                        "picscalex" => {
                            if r.cur.pict {
                                pict_scale = num.unwrap_or(100) as f32
                            }
                        }
                        "pngblip" => {
                            if r.cur.pict {
                                pict_kind = "png"
                            }
                        }
                        "jpegblip" => {
                            if r.cur.pict {
                                pict_kind = "jpeg"
                            }
                        }
                        "emfblip" | "wmetafile" => {
                            if r.cur.pict {
                                pict_kind = "meta"
                            }
                        }
                        "picwgoal" => {
                            if r.cur.pict {
                                pict_w = num.unwrap_or(0) as f32 / 20.0
                            }
                        }
                        "f" => {
                            r.flush();
                            r.cur.f = num.unwrap_or(r.deff);
                        }
                        "cf" => {
                            r.flush();
                            r.cur.cf = num.unwrap_or(0);
                        }
                        "strike" => {
                            r.flush();
                            r.cur.strike = num != Some(0);
                        }
                        "highlight" | "cb" | "chcbpat" => {
                            r.flush();
                            r.cur.hl = num.unwrap_or(0);
                        }
                        "super" => {
                            r.flush();
                            r.cur.va = 1;
                        }
                        "sub" => {
                            r.flush();
                            r.cur.va = 2;
                        }
                        "nosupersub" => {
                            r.flush();
                            r.cur.va = 0;
                        }
                        "up" => {
                            r.flush();
                            r.cur.va = if num.unwrap_or(6) > 0 { 1 } else { 0 };
                        }
                        "dn" => {
                            r.flush();
                            r.cur.va = if num.unwrap_or(6) > 0 { 2 } else { 0 };
                        }
                        "fldinst" => {
                            r.cur.inst = true;
                            r.cur.skip = true;
                            r.inst.clear();
                        }
                        "fldrslt" => {
                            r.flush();
                            r.cur.link = hyperlink(&r.inst);
                        }
                        "listtext" | "pntext" => {
                            r.cur.list_text = true;
                            r.list_label.clear();
                        }
                        "intbl" => r.in_tbl = true,
                        "trowd" => {
                            row_edges.clear();
                            cell_border = false;
                        }
                        "cellx" => {
                            row_edges.push(num.unwrap_or(0));
                            if r.table_edges.as_ref().map_or(true, |t| t.len() < row_edges.len()) {
                                r.table_edges = Some(row_edges.clone());
                            }
                        }
                        "clbrdrt" | "clbrdrl" | "clbrdrb" | "clbrdrr" => cell_border = true,
                        "brdrs" | "brdrth" | "brdrdb" | "brdrdot" | "brdrdash" | "brdrsh" | "brdrtriple" | "brdrhair" => {
                            if cell_border {
                                r.table_lines = true;
                                cell_border = false;
                            }
                        }
                        "brdrnone" | "brdrnil" => cell_border = false,
                        "cell" => {
                            if !r.cur.skip {
                                r.take_cell_text();
                                let c = std::mem::take(&mut r.cell);
                                r.row_cells.push(c);
                            }
                        }
                        "row" => {
                            if !r.cur.skip {
                                if !r.row_cells.is_empty() {
                                    let row = std::mem::take(&mut r.row_cells);
                                    r.table_rows.push(row);
                                }
                                r.row_cells = Vec::new();
                                r.in_tbl = false;
                            }
                        }
                        "line" => r.put(" "),
                        "tab" => r.put("\t"),
                        "b" => {
                            r.flush();
                            r.cur.b = num != Some(0);
                        }
                        "i" => {
                            r.flush();
                            r.cur.i = num != Some(0);
                        }
                        "ul" | "ulw" | "ulth" => {
                            r.flush();
                            r.cur.u = num != Some(0);
                            r.cur.u_style = 0;
                        }
                        "ulnone" => {
                            r.flush();
                            r.cur.u = false;
                            r.cur.u_style = 0;
                        }
                        // Underline kinds; the thick / dash-dot variants keep the nearest kind the model has.
                        "uldb" | "ululdbwave" => {
                            r.flush();
                            r.cur.u = num != Some(0);
                            r.cur.u_style = 1;
                        }
                        "uld" | "ulthd" => {
                            r.flush();
                            r.cur.u = num != Some(0);
                            r.cur.u_style = 2;
                        }
                        "ulwave" | "ulhwave" => {
                            r.flush();
                            r.cur.u = num != Some(0);
                            r.cur.u_style = 3;
                        }
                        "uldash" | "ulldash" | "ulthdash" | "ulthldash" | "uldashd" | "uldashdd" | "ulthdashd" | "ulthdashdd" => {
                            r.flush();
                            r.cur.u = num != Some(0);
                            r.cur.u_style = 4;
                        }
                        "expndtw" => {
                            r.flush();
                            r.cur.spacing = num.unwrap_or(0) as f32 / 20.0;
                        }
                        "expnd" => {
                            r.flush();
                            r.cur.spacing = num.unwrap_or(0) as f32 / 4.0;
                        }
                        "scaps" => {
                            r.flush();
                            r.cur.small_caps = num != Some(0);
                        }
                        "striked" => {
                            r.flush();
                            r.cur.dstrike = num != Some(0);
                        }
                        "caps" => {
                            r.flush();
                            r.cur.caps = num != Some(0);
                        }
                        "v" => {
                            r.flush();
                            r.cur.hidden = num != Some(0);
                        }
                        "keepn" => {
                            if !lt {
                                r.keeps.0 = Some(num != Some(0));
                            }
                        }
                        "keep" => {
                            if !lt {
                                r.keeps.1 = Some(num != Some(0));
                            }
                        }
                        "widctlpar" | "nowidctlpar" => {
                            if !lt {
                                r.keeps.2 = Some(word == "widctlpar");
                            }
                        }
                        "plain" => {
                            r.flush();
                            let c = &mut r.cur;
                            c.b = false;
                            c.i = false;
                            c.u = false;
                            c.u_style = 0;
                            c.spacing = 0.0;
                            c.small_caps = false;
                            c.dstrike = false;
                            c.caps = false;
                            c.hidden = false;
                            c.f = r.deff;
                            c.fs = 24;
                            c.cf = 0;
                            c.strike = false;
                            c.hl = 0;
                            c.va = 0;
                        }
                        "qc" => r.align = 1,
                        "qr" => r.align = 2,
                        "qj" => r.align = 3,
                        "ql" => r.align = 0,
                        // Word's largest font is 1,638 pt; \uc counts the bytes that stand for a \u character, which is
                        // a few at most (a count of 2,000,000,000 made the reader loop that many times for each character).
                        "fs" => r.cur.fs = num.unwrap_or(0).clamp(0, 3276),
                        "uc" => r.cur.uc = num.unwrap_or(1).clamp(0, 16),
                        "emdash" => r.put("—"),
                        "endash" => r.put("–"),
                        "bullet" => r.put("•"),
                        "lquote" => r.put("‘"),
                        "rquote" => r.put("’"),
                        "ldblquote" => r.put("“"),
                        "rdblquote" => r.put("”"),
                        "u" => {
                            let v = num.unwrap_or(63);
                            let code = if v < 0 { v + 65536 } else { v };
                            r.put_unit(code as u32 & 0xFFFF);
                            // The stand-in characters after \u: each \'hh, control word or character is one, and a
                            // group's brace ends them (the RTF standard), so text after the group is never eaten.
                            for _ in 0..r.cur.uc.max(0) {
                                if k >= n || src[k] == '{' || src[k] == '}' {
                                    break;
                                }
                                if starts(&src, k, "\\'") {
                                    k += 4
                                } else if src[k] == '\\' && k + 1 < n && is_letter(src[k + 1]) {
                                    k += 1;
                                    while k < n && is_letter(src[k]) {
                                        k += 1;
                                    }
                                    if k < n && src[k] == '-' {
                                        k += 1;
                                    }
                                    while k < n && is_digit(src[k]) {
                                        k += 1;
                                    }
                                    if k < n && src[k] == ' ' {
                                        k += 1;
                                    }
                                } else {
                                    k += 1
                                }
                            }
                        }
                        w => {
                            if SKIP_DEST.contains(&w) {
                                r.cur.skip = true
                            }
                        }
                    }
                } else {
                    k += 1;
                }
            }
            _ => {
                if r.cur.pict {
                    if stack.len() as i64 == pict_depth && ch.is_ascii_hexdigit() {
                        pict_hex.push(ch);
                    }
                } else if (ch as u32) >= 0x80 || r.lead.is_some() {
                    // A byte over 0x7F written as it is (not as \'hh) is in the same code page.
                    r.put_byte(ch as u32 as u8);
                } else {
                    r.put(&ch.to_string());
                }
                k += 1;
            }
        }
    }
    r.in_tbl = false;
    if !r.runs.is_empty() || !r.sb.is_empty() {
        r.end_para();
    }
    r.emit_table();
    r.end_section();
    let mut paras = std::mem::take(&mut r.paras);
    while paras.len() > 1 && paras.last().map_or(false, |p| p.text().is_empty() && !p.is_block()) {
        paras.pop();
    }
    // A section that ends where the text ends has no section after it.
    let page = match ends.iter().find(|e| e.0 >= paras.len()) {
        Some(e) => e.1.clone(),
        None => sec,
    };
    ends.retain(|e| e.0 > 0 && e.0 < paras.len());
    for (i, own) in &ends {
        paras[i - 1].section_break = true;
        paras[i - 1].section_page = (*own != page).then(|| std::sync::Arc::new(own.clone()));
    }
    let body = Look { font: r.fonts.get(&r.deff).cloned().unwrap_or_else(|| "Times New Roman".into()), size_pt: 12.0, after: 0.0, line: 1.0, ..Look::default() };
    let heading = Look { bold: true, before: 6.0, after: 3.0, ..body.clone() };
    let by_style = vec![
        (PStyle::Body, body.clone()),
        (PStyle::Title, Look { size_pt: 22.0, bold: false, ..heading.clone() }),
        (PStyle::H1, Look { size_pt: 18.0, ..heading.clone() }),
        (PStyle::H2, Look { size_pt: 15.0, ..heading.clone() }),
        (PStyle::H3, Look { size_pt: 13.0, ..heading.clone() }),
        (PStyle::Quote, Look { italic: true, ..body.clone() }),
        (PStyle::H4, Look { size_pt: 12.0, italic: true, ..heading.clone() }),
        (PStyle::H5, Look { size_pt: 11.0, italic: true, ..heading.clone() }),
        (PStyle::H6, Look { size_pt: 11.0, color: 0xFF595959u32 as i32, ..heading }),
        (PStyle::Subtitle, Look { color: 0xFF5A5A5Au32 as i32, ..body.clone() }),
        (PStyle::Code, Look { font: "Courier New".into(), size_pt: 10.0, ..body.clone() }),
        (PStyle::Bullet, body.clone()),
        (PStyle::Number, body),
    ];
    let mut doc = Doc::new(paras, Looks { by_style, by_id: Vec::new(), page, add_space: true, ..Default::default() });
    let mut parts = std::mem::take(&mut r.section_parts).into_iter().map(|(h, f)| crate::doc::SectionProps { header: kt::trim(&h).to_string(), footer: kt::trim(&f).to_string() });
    let first = parts.next().unwrap_or_default();
    (doc.header, doc.footer) = (first.header, first.footer);
    doc.sections = parts.take(ends.len()).collect();
    doc.first_header = kt::trim(&r.first_header).to_string();
    doc.first_footer = kt::trim(&r.first_footer).to_string();
    doc.first_page = !doc.first_header.is_empty() || !doc.first_footer.is_empty();
    doc.footnotes = r.footnotes;
    doc.endnotes = r.endnotes;
    Ok(doc)
}

fn hex(b: u8) -> i32 {
    (b as char).to_digit(16).map_or(-1, |d| d as i32)
}

struct Reader {
    paras: Vec<Para>,
    runs: Vec<Run>,
    sb: String,
    fonts: HashMap<i32, String>,
    /// Code pages of the fonts that name one, and of the document.
    font_pages: HashMap<i32, u32>,
    ansi_page: u32,
    /// The first byte of a Japanese, Chinese or Korean character, while its second byte is still to come.
    lead: Option<u8>,
    colors: Vec<i32>,
    deff: i32,
    sb0: Option<f32>,
    sa0: Option<f32>,
    sl0: Option<f32>,
    li0: f32,
    fi0: f32,
    /// `\keepn`, `\keep` and `\widctlpar` / `\nowidctlpar` of the paragraph being read.
    keeps: (Option<bool>, Option<bool>, Option<bool>),
    page_next: bool,
    cur: St,
    align: i32,
    max_fs: i32,
    pending_pics: Vec<Image>,
    list_label: String,
    list_kind: Option<PStyle>,
    in_tbl: bool,
    cell: String,
    row_cells: Vec<String>,
    table_rows: Vec<Vec<String>>,
    table_edges: Option<Vec<i32>>,
    table_lines: bool,
    inst: String,
    /// A high surrogate from `\u`, waiting for its low half.
    high: Option<u32>,
    header: String,
    footer: String,
    first_header: String,
    /// The header and the footer of each section that ended.
    section_parts: Vec<(String, String)>,
    /// The section being read goes on on the page of the one before.
    same_section: bool,
    first_footer: String,
    footnote: String,
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    /// The paragraph settings from before the endnote being read, given back when it ends.
    note_para: Option<ParaState>,
}

/// The paragraph settings of `Reader` that the text of an endnote can change.
struct ParaState {
    align: i32,
    sb0: Option<f32>,
    sa0: Option<f32>,
    sl0: Option<f32>,
    li0: f32,
    fi0: f32,
    keeps: (Option<bool>, Option<bool>, Option<bool>),
    page_next: bool,
    in_tbl: bool,
    list_kind: Option<PStyle>,
}

impl Reader {
    fn save_para(&self) -> ParaState {
        ParaState {
            align: self.align,
            sb0: self.sb0,
            sa0: self.sa0,
            sl0: self.sl0,
            li0: self.li0,
            fi0: self.fi0,
            keeps: self.keeps,
            page_next: self.page_next,
            in_tbl: self.in_tbl,
            list_kind: self.list_kind,
        }
    }

    fn restore_para(&mut self, s: ParaState) {
        self.align = s.align;
        self.sb0 = s.sb0;
        self.sa0 = s.sa0;
        self.sl0 = s.sl0;
        self.li0 = s.li0;
        self.fi0 = s.fi0;
        self.keeps = s.keeps;
        self.page_next = s.page_next;
        self.in_tbl = s.in_tbl;
        self.list_kind = s.list_kind;
    }

    fn color(&self, i: i32) -> i32 {
        if i < 0 {
            0
        } else {
            self.colors.get(i as usize).copied().unwrap_or(0)
        }
    }

    fn flush(&mut self) {
        if !self.sb.is_empty() {
            let c = &self.cur;
            let font = self.fonts.get(&if c.f >= 0 { c.f } else { self.deff }).cloned();
            let run = Run {
                text: std::mem::take(&mut self.sb),
                b: c.b,
                i: c.i,
                u: c.u,
                size: if c.fs > 0 { c.fs as f32 / 2.0 } else { 0.0 },
                color: self.color(c.cf),
                font,
                strike: c.strike,
                hl: self.color(c.hl),
                va: c.va,
                link: c.link.clone(),
                rev: 0,
                by: None,
                math: None,
        field: None,
        control: None,
                u_style: c.u_style,
                spacing: c.spacing,
                small_caps: c.small_caps,
                double_strike: c.dstrike,
                caps: c.caps,
                hidden: c.hidden,
            };
            self.runs.push(run);
        }
    }

    fn emit_table(&mut self) {
        if self.table_rows.is_empty() {
            return;
        }
        let cols = self.table_rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let widths = self.table_edges.as_ref().filter(|e| e.len() == cols).map(|e| {
            e.iter().enumerate().map(|(i, &x)| (x as i64 - if i == 0 { 0 } else { e[i - 1] as i64 }) as f32).collect::<Vec<f32>>()
        });
        let widths = widths.filter(|w| w.iter().all(|&v| v > 0.0));
        let rows: Vec<Vec<String>> = std::mem::take(&mut self.table_rows)
            .into_iter()
            .map(|mut r| {
                r.resize(cols, String::new());
                r
            })
            .collect();
        let mut p = Para::default();
        p.table = Some(Table::new(rows, self.table_lines, widths));
        self.paras.push(p);
        self.table_edges = None;
        self.table_lines = false;
    }

    fn take_cell_text(&mut self) {
        self.flush();
        if !self.cell.is_empty() {
            self.cell.push('\n');
        }
        self.cell.push_str(kt::trim(&runs::plain(&self.runs)));
        self.runs.clear();
        self.max_fs = 0;
    }

    fn end_section(&mut self) {
        let parts = (std::mem::take(&mut self.header), std::mem::take(&mut self.footer));
        if !std::mem::take(&mut self.same_section) || self.section_parts.is_empty() {
            self.section_parts.push(parts);
        }
    }

    fn end_para(&mut self) {
        if self.in_tbl {
            self.take_cell_text();
            return;
        }
        self.emit_table();
        self.flush();
        let n = runs::norm(std::mem::take(&mut self.runs));
        let style = self.list_kind.unwrap_or(match self.max_fs {
            f if f >= 44 => PStyle::Title,
            f if f >= 36 => PStyle::H1,
            f if f >= 30 => PStyle::H2,
            _ => PStyle::Body,
        });
        // A paragraph with no text and only pictures is left out. Rust cannot tell yet whether the platform can show a picture
        // that needs re-encoding (not PNG / JPEG, or too large), so for those it adds a stand-in that the caller keeps when
        // none of the pictures is kept. The page break stays pending, as it does when the pictures are kept.
        let empty = n.is_empty();
        if empty && !self.pending_pics.is_empty() {
            if self.pending_pics.iter().any(|im| !im.ready()) {
                let mut p = Para::new(style, n);
                p.align = self.align;
                p.before = self.sb0;
                p.after = self.sa0;
                p.line = self.sl0;
                p.indent = self.li0;
                p.first_line = self.fi0;
                p.page_break = self.page_next;
                p.stand_in = true;
                self.paras.push(p);
            }
        } else {
            let mut p = Para::new(style, n);
            p.align = self.align;
            p.before = self.sb0;
            p.after = self.sa0;
            p.line = self.sl0;
            p.indent = self.li0;
            p.first_line = self.fi0;
            (p.keep_next, p.keep_lines, p.widow) = self.keeps;
            p.hidden = self.cur.hidden;
            if self.page_next {
                p.page_break = true;
                self.page_next = false;
            }
            self.paras.push(p);
        }
        for im in std::mem::take(&mut self.pending_pics) {
            let mut p = Para::default();
            p.image = Some(im);
            p.align = self.align;
            self.paras.push(p);
        }
        self.max_fs = 0;
        self.list_kind = None;
    }

    /// The header/footer text being captured (see `St::dest`).
    fn dest_text(&mut self) -> &mut String {
        match self.cur.dest {
            1 => &mut self.header,
            2 => &mut self.footer,
            3 => &mut self.first_header,
            5 => &mut self.footnote,
            _ => &mut self.first_footer,
        }
    }

    fn put(&mut self, s: &str) {
        if let Some(_h) = self.high.take() {
            self.put_raw("\u{FFFD}");
        }
        self.put_raw(s);
    }

    /// One UTF-16 unit from `\uN`: surrogate pairs are joined.
    /// One byte of text in the code page of the current font or of the document. A Japanese, Chinese or Korean character
    /// takes two bytes: the first is kept until the second comes (codepage::decode2; U+FFFD for a code with no character).
    fn put_byte(&mut self, b: u8) {
        let cp = self.font_pages.get(&if self.cur.f >= 0 { self.cur.f } else { self.deff }).copied().unwrap_or(self.ansi_page);
        if let Some(lead) = self.lead.take() {
            let c = codepage::decode2(cp, lead, b).unwrap_or('\u{FFFD}');
            self.put(&c.to_string());
        } else if codepage::is_lead(cp, b) {
            self.lead = Some(b);
        } else {
            let c = codepage::decode(cp, b).unwrap_or_else(|| cp1252(b));
            self.put(&c.to_string());
        }
    }

    fn put_unit(&mut self, u: u32) {
        if (0xD800..0xDC00).contains(&u) {
            if self.high.take().is_some() {
                self.put_raw("\u{FFFD}");
            }
            self.high = Some(u);
            return;
        }
        if (0xDC00..0xE000).contains(&u) {
            match self.high.take() {
                Some(h) => {
                    let c = char::from_u32(0x10000 + ((h - 0xD800) << 10) + (u - 0xDC00)).unwrap_or('\u{FFFD}');
                    self.put_raw(&c.to_string());
                }
                None => self.put_raw("\u{FFFD}"),
            }
            return;
        }
        self.put(&char::from_u32(u).unwrap_or('\u{FFFD}').to_string());
    }

    fn put_raw(&mut self, s: &str) {
        if self.cur.inst {
            self.inst.push_str(s);
            return;
        }
        if self.cur.list_text {
            self.list_label.push_str(s);
            return;
        }
        if self.cur.dest != 0 && !self.cur.skip {
            self.dest_text().push_str(s);
        } else if !self.cur.skip {
            self.sb.push_str(s);
            if !kt::blank(s) {
                self.max_fs = self.max_fs.max(self.cur.fs);
            }
        }
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writes an RTF file (Latin-1 bytes; text beyond ASCII is written as `\uN?`).
pub fn write(m0: &Doc) -> Vec<u8> {
    let m = m0.accepted();
    let mut font_list: Vec<String> = vec!["Calibri".into()];
    for p in &m.paras {
        for r in &p.runs {
            if let Some(f) = &r.font {
                if f != "Calibri" && !font_list.contains(f) {
                    font_list.push(f.clone());
                }
            }
        }
    }
    let mut color_list: Vec<i32> = vec![0];
    for p in &m.paras {
        for r in &p.runs {
            for c in [r.color, r.hl] {
                if c != 0 && !color_list.contains(&c) {
                    color_list.push(c);
                }
            }
        }
    }
    let mut sb = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl");
    for (k, f) in font_list.iter().enumerate() {
        let clean: String = f.chars().filter(|c| !matches!(c, '{' | '}' | ';' | '\\')).collect();
        sb.push_str(&format!("{{\\f{k}\\fnil {clean};}}"));
    }
    sb.push_str("}{\\colortbl;");
    for &c in &color_list[1..] {
        sb.push_str(&format!("\\red{}\\green{}\\blue{};", (c >> 16) & 255, (c >> 8) & 255, c & 255));
    }
    sb.push_str("}\\viewkind4\\uc1\n");
    // Endnotes as Word writes them: at the end of the document, numbered i, ii, iii (\fet: 1 endnotes only, 2 both kinds).
    // A document without endnotes is written as before.
    if !m.endnotes.is_empty() {
        sb.push_str(&format!("\\fet{}\\aenddoc\\aftnnrlc\n", if m.footnotes.is_empty() { 1 } else { 2 }));
    }
    // The page: without it, the text of a landscape or a letter page flows on an A4 page after a save.
    let pages = m.section_pages();
    let pg = &pages[0];
    let tw = |v: f32| kt::round(v * 20.0);
    sb.push_str(&format!("\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}", tw(pg.w), tw(pg.h), tw(pg.left), tw(pg.right), tw(pg.top), tw(pg.bottom)));
    if pg.w > pg.h {
        sb.push_str("\\landscape");
    }
    if pg.cols > 1 {
        sb.push_str(&format!("\\cols{}\\colsx{}", pg.cols, tw(pg.col_gap)));
    }
    sb.push('\n');
    let mut used = vec![false; m.endnotes.len()];
    fn esc(t: &str) -> String {
        let mut o = String::new();
        for ch in t.chars() {
            match ch {
                '\\' => o.push_str("\\\\"),
                '{' => o.push_str("\\{"),
                '}' => o.push_str("\\}"),
                '\t' => o.push_str("\\tab "),
                // A line break in a run: a raw line end is not text in RTF, so the words on each side were joined.
                '\n' => o.push_str("\\line "),
                '\r' => {}
                c if (c as u32) > 126 => {
                    let mut buf = [0u16; 2];
                    for u in c.encode_utf16(&mut buf) {
                        o.push_str(&format!("\\u{}?", *u as i16 as i32));
                    }
                }
                c => o.push(c),
            }
        }
        o
    }
    /// The text with each endnote mark written as Word writes an endnote where it is: the mark (`\chftn`) and the
    /// endnote's text (`\footnote\ftnalt`). `par` writes line breaks as paragraph ends (table cells).
    fn esc_notes(t: &str, notes: &[String], used: &mut [bool], par: bool) -> String {
        let plain = |x: &str| if par { esc(x).replace("\\line ", "\\par ") } else { esc(x) };
        if notes.is_empty() || !t.chars().any(endnotes::is_mark_char) {
            return plain(t);
        }
        let mut o = String::new();
        for (piece, n) in endnotes::split(t, notes.len()) {
            if n == 0 {
                o.push_str(&plain(&piece));
            } else {
                used[n - 1] = true;
                o.push_str(&note_group(&notes[n - 1]));
            }
        }
        o
    }
    fn note_group(note: &str) -> String {
        format!("{{\\super\\chftn}}{{\\footnote\\ftnalt\\pard\\plain {{\\super\\chftn}} {}\\par}}", esc(note))
    }
    // Headers/footers as destinations; a first-page pair needs \titlepg.
    if !m.first_header.is_empty() || !m.first_footer.is_empty() {
        sb.push_str("\\titlepg");
    }
    for (word, text) in [("header", &m.header), ("footer", &m.footer), ("headerf", &m.first_header), ("footerf", &m.first_footer)] {
        if !text.is_empty() {
            sb.push_str(&format!("{{\\{word}\\pard {} \\par}}", esc(text)));
        }
    }
    let rtf_nums = lists::numbers(&m.paras);
    let mut text_width = pg.text_width();
    let mut sect = 0;
    let mut ended = false;
    for (pi, p) in m.paras.iter().enumerate() {
        if std::mem::take(&mut ended) {
            // The paragraph before ends its section: \sect stands in place of its \par.
            if m.paras[pi - 1].table.is_none() && sb.ends_with("\\par\n") {
                sb.truncate(sb.len() - 5);
            }
            sect += 1;
            let pg = pages.get(sect).unwrap_or(&m.looks.page);
            text_width = pg.text_width();
            sb.push_str("\\sect\\sectd\\sbkpage");
            sb.push_str(&format!("\\pgwsxn{}\\pghsxn{}\\marglsxn{}\\margrsxn{}\\margtsxn{}\\margbsxn{}", tw(pg.w), tw(pg.h), tw(pg.left), tw(pg.right), tw(pg.top), tw(pg.bottom)));
            if pg.w > pg.h {
                sb.push_str("\\lndscpsxn");
            }
            if pg.cols > 1 {
                sb.push_str(&format!("\\cols{}\\colsx{}", pg.cols, tw(pg.col_gap)));
            }
            sb.push('\n');
            if let Some(own) = m.sections.get(sect - 1) {
                for (word, text) in [("header", &own.header), ("footer", &own.footer)] {
                    if !text.is_empty() {
                        sb.push_str(&format!("{{\\{word}\\pard {} \\par}}", esc(text)));
                    }
                }
            }
        }
        ended = p.section_break;
        if let Some(im) = &p.image {
            let w_tw = kt::round(text_width * im.frac * 20.0);
            let h_tw = if im.w > 0 { kt::round(w_tw as f32 * im.h as f32 / im.w as f32) } else { w_tw };
            sb.push_str("\\pard");
            sb.push_str(match p.align {
                1 => "\\qc",
                2 => "\\qr",
                _ => "\\ql",
            });
            sb.push_str("\\sa120 {\\pict");
            sb.push_str(if im.ext == "png" { "\\pngblip" } else { "\\jpegblip" });
            sb.push_str(&format!("\\picw{}\\pich{}\\picwgoal{}\\pichgoal{}\n", im.w, im.h, w_tw, h_tw));
            for (k, b) in im.bytes.iter().enumerate() {
                sb.push(HEX[(b >> 4) as usize] as char);
                sb.push(HEX[(b & 15) as usize] as char);
                if k % 64 == 63 {
                    sb.push('\n');
                }
            }
            sb.push_str("}\\par\n");
            continue;
        }
        if let Some(tb) = &p.table {
            let cols = tb.rows.iter().map(|r| r.len()).max().unwrap_or(0);
            if cols == 0 {
                continue;
            }
            let fr = tb.fractions();
            let mut acc = 0f32;
            let edges: Vec<i32> = fr
                .iter()
                .enumerate()
                .map(|(i, &f)| {
                    acc = if i == 0 { f } else { acc + f };
                    kt::round(text_width * 20.0 * acc)
                })
                .collect();
            let lines = if tb.borders { "\\clbrdrt\\brdrs\\clbrdrl\\brdrs\\clbrdrb\\brdrs\\clbrdrr\\brdrs" } else { "" };
            for row in &tb.rows {
                sb.push_str("\\trowd\\trgaph108");
                for c in 0..cols {
                    sb.push_str(lines);
                    sb.push_str(&format!("\\cellx{}", edges.get(c).copied().unwrap_or_else(|| kt::round(text_width * 20.0))));
                }
                sb.push('\n');
                for c in 0..cols {
                    sb.push_str("\\pard\\intbl\\fs22 ");
                    // A cell of several paragraphs (or a nested table's cells) keeps them as paragraphs in the cell.
                    // Line ends at the end stay as they were (the \cell ends the last paragraph).
                    let cell = row.get(c).map_or("", |s| s.as_str());
                    let body = cell.trim_end_matches('\n');
                    sb.push_str(&esc_notes(body, &m.endnotes, &mut used, true));
                    sb.push_str(&cell[body.len()..]);
                    sb.push_str("\\cell\n");
                }
                sb.push_str("\\row\n");
            }
            sb.push_str("\\pard\n");
            continue;
        }
        let fs = match p.style {
            PStyle::Title => 52,
            PStyle::H1 => 40,
            PStyle::H2 => 32,
            PStyle::H3 => 28,
            PStyle::H4 => 24,
            PStyle::H5 | PStyle::H6 => 22,
            PStyle::Code => 20,
            _ => 22,
        };
        let bold_all = p.style == PStyle::Title || p.style.is_heading();
        sb.push_str("\\pard");
        sb.push_str(match p.align {
            1 => "\\qc",
            2 => "\\qr",
            3 => "\\qj",
            _ => "\\ql",
        });
        // Pagination the paragraph sets itself (what its style says is not written: the file has no styles, and files
        // without these settings save as before).
        if p.keep_next == Some(true) {
            sb.push_str("\\keepn");
        }
        if p.keep_lines == Some(true) {
            sb.push_str("\\keep");
        }
        match p.widow {
            Some(true) => sb.push_str("\\widctlpar"),
            Some(false) => sb.push_str("\\nowidctlpar"),
            None => {}
        }
        // The spaces and indents that the paragraph sets itself.
        if p.page_break {
            sb.push_str("\\pagebb");
        }
        if let Some(v) = p.before {
            sb.push_str(&format!("\\sb{}", tw(v)));
        }
        if let Some(v) = p.line {
            sb.push_str(&format!("\\sl{}\\slmult1", kt::round(v * 240.0)));
        }
        if p.style != PStyle::Bullet && p.style != PStyle::Number {
            if p.indent != 0.0 {
                sb.push_str(&format!("\\li{}", tw(p.indent)));
            }
            if p.first_line != 0.0 {
                sb.push_str(&format!("\\fi{}", tw(p.first_line)));
            }
        }
        sb.push_str(&format!("\\sa{}\\fs{fs} ", p.after.map_or(120, tw)));
        let li = 720 + 360 * p.level.clamp(0, lists::MAX);
        if p.style == PStyle::Bullet {
            let ch = m.looks.bullet(p.level).encode_utf16().next().unwrap_or(0x2022) as i32;
            sb.push_str(&format!("{{\\pntext \\u{ch}?\\tab}}{{\\*\\pn\\pnlvlblt\\pnindent360{{\\pntxtb \\u{ch}?}}}}\\fi-360\\li{li} "));
        } else if p.style == PStyle::Number {
            sb.push_str(&format!(
                "{{\\pntext {}\\tab}}{{\\*\\pn\\pnlvlbody\\pndec\\pnstart1\\pnindent360{{\\pntxta .}}}}\\fi-360\\li{li} ",
                lists::number(p.level, rtf_nums[pi])
            ));
        }
        if bold_all {
            sb.push_str("\\b ");
        }
        if p.style == PStyle::Quote {
            sb.push_str("\\i ");
        }
        for r in &p.runs {
            let mut g = String::from("{");
            if r.b && !bold_all {
                g.push_str("\\b");
            }
            if r.i {
                g.push_str("\\i");
            }
            if r.u {
                g.push_str(match r.u_style {
                    1 => "\\uldb",
                    2 => "\\uld",
                    3 => "\\ulwave",
                    4 => "\\uldash",
                    _ => "\\ul",
                });
            }
            if r.spacing != 0.0 {
                g.push_str(&format!("\\expndtw{}", kt::round(r.spacing * 20.0)));
            }
            if r.small_caps {
                g.push_str("\\scaps");
            }
            if r.strike && !r.double_strike {
                g.push_str("\\strike");
            }
            if r.double_strike {
                g.push_str("\\striked1");
            }
            if r.caps {
                g.push_str("\\caps");
            }
            if r.hidden {
                g.push_str("\\v");
            }
            if let Some(f) = &r.font {
                g.push_str(&format!("\\f{}", font_list.iter().position(|x| x == f).map_or(-1, |i| i as i32)));
            }
            if r.size > 0.0 {
                g.push_str(&format!("\\fs{}", kt::round(r.size * 2.0)));
            }
            if r.color != 0 {
                g.push_str(&format!("\\cf{}", color_list.iter().position(|&x| x == r.color).unwrap_or(0)));
            }
            if r.hl != 0 {
                g.push_str(&format!("\\highlight{}", color_list.iter().position(|&x| x == r.hl).unwrap_or(0)));
            }
            if r.va == 1 {
                g.push_str("\\super");
            } else if r.va == 2 {
                g.push_str("\\sub");
            }
            if g.len() > 1 {
                g.push(' ');
            }
            g.push_str(&esc_notes(&r.text, &m.endnotes, &mut used, false));
            g.push('}');
            match &r.link {
                None => sb.push_str(&g),
                Some(link) => {
                    sb.push_str("{\\field{\\*\\fldinst HYPERLINK ");
                    if let Some(rest) = link.strip_prefix('#') {
                        sb.push_str("\\\\l \"");
                        sb.push_str(&esc(rest));
                    } else {
                        sb.push('"');
                        sb.push_str(&esc(link));
                    }
                    sb.push_str("\"}{\\fldrslt ");
                    sb.push_str(&g);
                    sb.push_str("}}");
                }
            }
        }
        sb.push_str(if p.hidden && !p.section_break { "\\b0\\i0{\\v\\par}\n" } else { "\\b0\\i0\\par\n" });
    }
    // Endnotes whose mark is not in the text: their marks go in a paragraph at the end, so their text is kept.
    if used.iter().any(|u| !u) {
        sb.push_str("\\pard\\ql\\sa120\\fs22 ");
        for (k, note) in m.endnotes.iter().enumerate() {
            if !used[k] {
                sb.push_str(&note_group(note));
            }
        }
        sb.push_str("\\par\n");
    }
    for note in &m.footnotes {
        sb.push_str(&format!("{{\\footnote\\pard {} \\par}}", esc(note)));
    }
    sb.push('}');
    sb.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs_of(rtf: &str) -> Vec<Run> {
        read(rtf.as_bytes()).unwrap().paras.into_iter().flat_map(|p| p.runs).collect()
    }


    #[test]
    fn the_page_setup_is_kept() {
        let mut d = read(br"{\rtf1\paperw15840\paperh12240\margl1800\margr1440\margt720\margb700\cols2\colsx400 x\par}").unwrap();
        assert_eq!((d.looks.page.w, d.looks.page.left, d.looks.page.cols, d.looks.page.col_gap), (792.0, 90.0, 2, 20.0));
        let first = d.looks.page.clone();
        for _ in 0..2 {
            d = read(&write(&d)).unwrap();
            assert_eq!(d.looks.page, first);
        }
    }

    #[test]
    fn sections_and_spaces_are_kept() {
        let page = |w: f32, h: f32, left: f32| PageSetup { w, h, left, ..PageSetup::default() };
        let mut end = Para { before: Some(12.0), after: Some(0.0), line: Some(1.5), indent: 36.0, first_line: -18.0, ..Para::new(PStyle::Body, vec![Run::plain("tall")]) };
        end.section_break = true;
        end.section_page = Some(std::sync::Arc::new(page(612.0, 792.0, 90.0)));
        let mut table = Para { table: Some(Table::new(vec![vec!["a".into(), "b".into()]], true, None)), ..Default::default() };
        table.section_break = true;
        table.section_page = Some(std::sync::Arc::new(PageSetup { cols: 2, col_gap: 20.0, ..page(792.0, 612.0, 50.0) }));
        let last = Para { page_break: true, ..Para::new(PStyle::Body, vec![Run::plain("last")]) };
        let mut d = Doc::new(vec![end, table, last], Looks::default_looks());
        d.looks.page = page(595.0, 842.0, 60.0);
        d.header = "top".into();
        d.sections = vec![crate::doc::SectionProps { header: "two".into(), footer: "low".into() }, Default::default()];
        let (pages, parts) = (d.section_pages(), d.sections.clone());
        for _ in 0..3 {
            d = read(&write(&d)).unwrap();
            assert_eq!(d.paras.len(), 3);
            assert_eq!(d.section_pages(), pages);
            assert_eq!((d.header.as_str(), &d.sections), ("top", &parts));
            let p = &d.paras[0];
            assert_eq!((p.before, p.after, p.line, p.indent, p.first_line), (Some(12.0), Some(0.0), Some(1.5), 36.0, -18.0));
            assert!(d.paras[2].page_break && d.paras[2].text() == "last");
        }
        // A section that goes on on the same page is not another section here.
        let d = read(br"{\rtf1 one\par\sect\sectd\sbknone two\par}").unwrap();
        assert!(d.paras.iter().all(|p| !p.section_break));
    }

    #[test]
    fn adjacent_tables_merge_like_word_rows() {
        // Word writes \row\pard\trowd between the rows of ONE table, so back-to-back tables are
        // indistinguishable from more rows; they merge (splitting here broke every multi-row table).
        let rtf = concat!(
            r"{\rtf1\ansi\pard before\par",
            r"\trowd\cellx9026\pard\intbl one\cell\row\pard",
            r"\trowd\cellx9026\pard\intbl two\cell\row\pard",
            r"\pard after\par}"
        );
        let m = read(rtf.as_bytes()).unwrap();
        let tables: Vec<&Table> = m.paras.iter().filter_map(|p| p.table.as_ref()).collect();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows, vec![vec!["one".to_string()], vec!["two".to_string()]]);
    }

    #[test]
    fn header_footer_read_and_round_trip() {
        let rtf = concat!(
            r"{\rtf1\ansi\pard body\par",
            r"{\header\pard HEAD\par}{\footer\pard FOOT {\field{\*\fldinst PAGE}{\fldrslt 1}}\par}",
            r"{\headerf\pard FIRST\par}}"
        );
        let m = read(rtf.as_bytes()).unwrap();
        assert_eq!(m.header, "HEAD");
        assert!(m.footer.starts_with("FOOT"), "{}", m.footer);
        assert_eq!(m.first_header, "FIRST");
        assert!(m.first_page);
        assert!(m.paras.iter().all(|p| !p.text().contains("HEAD")), "header text stays out of the body");
        let back = read(&write(&m)).unwrap();
        assert_eq!(back.header, "HEAD");
        assert!(back.footer.starts_with("FOOT"), "{}", back.footer);
        assert_eq!(back.first_header, "FIRST");
    }

    #[test]
    fn reads_underline_kinds_spacing_and_small_caps() {
        let rs = runs_of(
            concat!(
                r"{\rtf1\ansi\deff0{\fonttbl{\f0 Calibri;}}\pard\fs22{\ul single }{\uldb double }{\uld dotted }{\ulwave wavy }",
                r"{\uldash dashed }{\ulthdash thick-dashed }{\expndtw60 wide }{\expndtw-30 tight }{\expnd2 quarter }{\scaps small }plain\par}"
            ),
        );
        let got: Vec<(&str, bool, i32, f32, bool)> = rs.iter().map(|r| (r.text.trim(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        assert_eq!(
            got,
            [
                ("single", true, 0, 0.0, false),
                ("double", true, 1, 0.0, false),
                ("dotted", true, 2, 0.0, false),
                ("wavy", true, 3, 0.0, false),
                // \uldash and \ulthdash are the same kind here, so the runs join.
                ("dashed thick-dashed", true, 4, 0.0, false),
                ("wide", false, 0, 3.0, false),
                ("tight", false, 0, -1.5, false),
                ("quarter", false, 0, 0.5, false),
                ("small", false, 0, 0.0, true),
                ("plain", false, 0, 0.0, false),
            ]
        );
    }

    #[test]
    fn ulnone_scaps0_and_plain_turn_them_off() {
        let rs = runs_of(r"{\rtf1\ansi\pard{\ulwave\scaps\expndtw40 on}\ulnone\scaps0\expndtw0 off {\uldb\scaps again}\plain reset\par}");
        let got: Vec<(&str, bool, i32, bool, f32)> = rs.iter().map(|r| (r.text.trim(), r.u, r.u_style, r.small_caps, r.spacing)).collect();
        assert_eq!(got, [("on", true, 3, true, 2.0), ("off", false, 0, false, 0.0), ("again", true, 1, true, 0.0), ("reset", false, 0, false, 0.0)]);
    }

    #[test]
    fn writes_and_rereads_underline_kinds_spacing_and_small_caps() {
        let runs = vec![
            Run { u: true, u_style: 1, ..Run::plain("double ") },
            Run { u: true, u_style: 2, ..Run::plain("dotted ") },
            Run { u: true, u_style: 3, spacing: 2.5, ..Run::plain("wavy ") },
            Run { u: true, u_style: 4, spacing: -0.75, small_caps: true, ..Run::plain("dashed") },
        ];
        let doc = Doc::new(vec![Para::new(PStyle::Body, runs.clone())], Looks::default_looks());
        let bytes = write(&doc);
        let text = String::from_utf8_lossy(&bytes);
        for word in [r"\uldb", r"\uld", r"\ulwave", r"\uldash", r"\expndtw50", r"\expndtw-15", r"\scaps"] {
            assert!(text.contains(word), "{word} in {text}");
        }
        let back = read(&bytes).unwrap();
        let got: Vec<(String, bool, i32, f32, bool)> =
            back.paras[0].runs.iter().map(|r| (r.text.clone(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        let want: Vec<(String, bool, i32, f32, bool)> = runs.iter().map(|r| (r.text.clone(), r.u, r.u_style, r.spacing, r.small_caps)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn heading_5_and_6_looks_and_writing() {
        let doc = read(br"{\rtf1\ansi\pard text\par}").unwrap();
        assert!(doc.looks.style(PStyle::H5).is_some_and(|l| l.italic && l.size_pt == 11.0));
        assert!(doc.looks.style(PStyle::H6).is_some_and(|l| l.size_pt == 11.0));
        // No stylesheet is written, so H5/H6 go out as bold 11pt paragraphs like the other headings.
        let doc = Doc::new(
            vec![Para::text_para(PStyle::H5, "Five"), Para::text_para(PStyle::H6, "Six")],
            Looks::default_looks(),
        );
        let text = String::from_utf8_lossy(&write(&doc)).into_owned();
        assert!(text.contains(r"\fs22 \b {Five}"), "{text}");
        assert!(text.contains(r"\fs22 \b {Six}"), "{text}");
    }
}
