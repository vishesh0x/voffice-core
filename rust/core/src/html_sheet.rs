//! Tables in HTML as a sheet. Web sites and other programs give such files the name .xls, and Excel saves a workbook as a
//! "web page" or as one file with all its parts (MHTML).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::docs::html::{Reader, css_background, css_colour, css_decls, css_len, tokenize};
use crate::sheet::{Border, CellFmt, Sheet};
use crate::sheet_extra::Link;

const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;

type Attrs = Vec<(String, String)>;

/// The sheets of a file that is HTML with tables, or MHTML. None: the bytes are something else.
pub(crate) fn read(bytes: &[u8]) -> Option<Vec<Sheet>> {
    if let Some(parts) = mail_parts(bytes) {
        return parts_to_sheets(&parts);
    }
    let html = crate::office_logic::is_html_head(bytes) || starts_with_table(bytes);
    let src = html.then(|| crate::office_logic::decode_html(bytes))?;
    has_table(&src).then(|| vec![one(&src, names(&src).into_iter().next().map(|n| n.0))])
}

/// True when the file starts with a table, with no head before it.
fn starts_with_table(bytes: &[u8]) -> bool {
    let s = crate::office_logic::decode_text(&bytes[..bytes.len().min(1024)]).to_lowercase();
    let s = s.trim_start_matches(['\u{FEFF}', ' ', '\t', '\r', '\n']);
    ["<table", "<style", "<meta", "<div", "<!--"].iter().any(|t| s.starts_with(t)) && s.contains("<table")
}

fn has_table(src: &str) -> bool {
    src.as_bytes().windows(6).any(|w| w.eq_ignore_ascii_case(b"<table"))
}

/// True when the bytes are a sheet that is HTML or MHTML.
pub(crate) fn is_sheet(bytes: &[u8]) -> bool {
    is_mail(bytes) || ((crate::office_logic::is_html_head(bytes) || starts_with_table(bytes)) && has_table(&crate::office_logic::decode_html(bytes)))
}

// ------------------------------------------------------------------ MHTML

fn is_mail(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
    head.trim_start().starts_with("mime-version:") && head.contains("multipart/related") && head.contains("boundary")
}

struct Part {
    place: String,
    kind: String,
    data: Vec<u8>,
}

/// The value of a head line, with the lines that go on after it.
fn head_value(head: &str, name: &str) -> Option<String> {
    let mut lines = head.lines();
    while let Some(l) = lines.next() {
        if l.len() > name.len() && l.is_char_boundary(name.len()) && l[..name.len()].eq_ignore_ascii_case(name) && l.as_bytes()[name.len()] == b':' {
            let mut v = l[name.len() + 1..].trim().to_string();
            for more in lines.take_while(|l| l.starts_with([' ', '\t'])) {
                v.push(' ');
                v += more.trim();
            }
            return Some(v);
        }
    }
    None
}

fn quoted_printable(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            let rest = &b[i + 1..];
            if rest.starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if rest.starts_with(b"\n") {
                i += 2;
                continue;
            }
            if let Some(v) = rest.get(..2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The parts of a file that is written as a mail.
fn mail_parts(bytes: &[u8]) -> Option<Vec<Part>> {
    if !is_mail(bytes) {
        return None;
    }
    let find = |from: usize, what: &[u8]| bytes.get(from..)?.windows(what.len().max(1)).position(|w| w == what).map(|p| p + from);
    let head_end = |from: usize| match (find(from, b"\r\n\r\n"), find(from, b"\n\n")) {
        (Some(a), Some(b)) if b < a => Some((b, b + 2)),
        (Some(a), _) => Some((a, a + 4)),
        (None, b) => b.map(|b| (b, b + 2)),
    };
    let (end, _) = head_end(0)?;
    let head = String::from_utf8_lossy(&bytes[..end]);
    let kind = head_value(&head, "Content-Type")?;
    let at = kind.to_lowercase().find("boundary=")? + 9;
    let mark = kind.get(at..)?.trim();
    let mark = match mark.strip_prefix('"') {
        Some(m) => m.split('"').next()?,
        None => mark.split([';', ' ']).next()?,
    };
    let mark = format!("--{mark}");
    let mut parts = Vec::new();
    let mut pos = find(end, mark.as_bytes())?;
    while parts.len() < 5000 {
        let start = pos + mark.len();
        if bytes.get(start..start + 2) == Some(b"--") {
            break;
        }
        let next = find(start, mark.as_bytes()).unwrap_or(bytes.len());
        if let Some((h, data)) = head_end(start).filter(|h| h.1 <= next) {
            let head = String::from_utf8_lossy(&bytes[start..h]);
            let raw = &bytes[data..next];
            let how = head_value(&head, "Content-Transfer-Encoding").unwrap_or_default().to_lowercase();
            let data = match how.as_str() {
                "quoted-printable" => quoted_printable(raw),
                "base64" => crate::docs::html::base64_decode(&String::from_utf8_lossy(raw).split_whitespace().collect::<String>()).unwrap_or_default(),
                _ => raw.to_vec(),
            };
            parts.push(Part { place: head_value(&head, "Content-Location").unwrap_or_default(), kind: head_value(&head, "Content-Type").unwrap_or_default().to_lowercase(), data });
        }
        if next >= bytes.len() {
            break;
        }
        pos = next;
    }
    Some(parts)
}

fn parts_to_sheets(parts: &[Part]) -> Option<Vec<Sheet>> {
    let mut pages = parts.iter().filter(|p| p.kind.starts_with("text/html") || p.kind.is_empty());
    let first = pages.next()?;
    let src = crate::office_logic::decode_html(&first.data);
    let last = |p: &str| p.replace('\\', "/").rsplit('/').next().unwrap_or_default().to_lowercase();
    // The first page names the sheets, and the parts that they are in.
    let names = names(&src);
    // The looks of all sheets can stand in a part of their own.
    let looks: String = parts.iter().filter(|p| p.kind.starts_with("text/css")).map(|p| format!("<style>{}</style>", crate::office_logic::decode_text(&p.data))).collect();
    let mut sheets = Vec::new();
    for (name, place) in names.iter().filter(|n| !n.1.is_empty()) {
        if let Some(p) = parts.iter().find(|p| last(&p.place) == last(place)) {
            sheets.push(one(&(looks.clone() + &crate::office_logic::decode_html(&p.data)), Some(name.clone())));
        }
    }
    if sheets.is_empty() {
        if !has_table(&src) {
            return None;
        }
        sheets.push(one(&(looks + &src), names.into_iter().next().map(|n| n.0)));
    }
    Some(sheets)
}

/// The names of the sheets that Excel writes in a comment, and the file of each, if any.
fn names(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for w in src.split("<x:ExcelWorksheet>").skip(1).take(1000) {
        let w = w.split("</x:ExcelWorksheet>").next().unwrap_or(w);
        let Some(name) = w.split("<x:Name>").nth(1).and_then(|n| n.split("</x:Name>").next()) else { continue };
        let mut text = Words::default();
        tokenize(name, &mut text);
        let place = w.split("<x:WorksheetSource").nth(1).and_then(|s| s.split("HRef=\"").nth(1)).and_then(|s| s.split('"').next()).unwrap_or_default();
        out.push((text.0.trim().to_string(), place.to_string()));
    }
    out
}

/// Only the text of a piece of HTML.
#[derive(Default)]
struct Words(String);

impl Reader for Words {
    fn start(&mut self, _: &str, _: Attrs, _: bool) {}
    fn end(&mut self, _: &str) {}
    fn text(&mut self, t: &str) {
        self.0 += t;
    }
}

// ------------------------------------------------------------------ one page

/// How many cells each table has of its own, in the order of the file, and the largest table in it.
#[derive(Default)]
struct Count {
    open: Vec<usize>,
    tables: Vec<(usize, usize)>,
}

impl Reader for Count {
    fn start(&mut self, name: &str, _: Attrs, _: bool) {
        match name {
            "table" => {
                self.open.push(self.tables.len());
                self.tables.push((0, 0));
            }
            "td" | "th" => {
                if let Some(t) = self.open.last() {
                    self.tables[*t].0 += 1;
                }
            }
            _ => {}
        }
    }
    fn end(&mut self, name: &str) {
        if name == "table" {
            if let Some(t) = self.open.pop() {
                let n = self.tables[t].0.max(self.tables[t].1);
                if let Some(o) = self.open.last() {
                    self.tables[*o].1 = self.tables[*o].1.max(n);
                }
            }
        }
    }
    fn text(&mut self, _: &str) {}
}

/// What the tags and styles around a text say of it.
#[derive(Clone, Default)]
struct Style {
    fmt: CellFmt,
    /// mso-number-format.
    num: Option<String>,
}

#[derive(Default)]
struct Cell {
    r: u32,
    c: u32,
    rows: u32,
    cols: u32,
    text: String,
    /// A space stands before the next word.
    space: bool,
    attrs: Attrs,
    style: Style,
    /// The look of the text in it: of the first letter, and whether all letters have it.
    look: Option<CellFmt>,
    link: Option<Link>,
}

struct Table {
    /// A table that only puts other parts of the page in their place.
    only_place: bool,
    r: u32,
    c: u32,
    any_row: bool,
    /// The cells that go down into the next rows: column, the row after the last one.
    down: BTreeMap<u32, u32>,
    border: bool,
    style: Style,
}

#[derive(Default)]
struct Page {
    sizes: Vec<bool>,
    seen: usize,
    css: HashMap<String, Vec<(String, String)>>,
    tables: Vec<Table>,
    /// The next free row.
    row: u32,
    cell: Option<Cell>,
    /// Text that stands in no table.
    loose: Cell,
    row_style: Option<Style>,
    /// The tags around the text, with the look that each one gives.
    tags: Vec<(String, Style)>,
    done: Vec<Cell>,
}

/// Tags that start a new line.
const BLOCKS: [&str; 18] = ["p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "pre", "blockquote", "hr", "dt", "dd", "caption", "center"];

fn get<'a>(a: &'a Attrs, k: &str) -> Option<&'a str> {
    a.iter().find(|x| x.0 == k).map(|x| x.1.as_str())
}

impl Page {
    /// The look that a tag gives, over the one around it.
    fn style(&self, tag: &str, attrs: &Attrs, from: &Style) -> Style {
        let mut s = from.clone();
        let mut decls: Vec<&(String, String)> = Vec::new();
        decls.extend(self.css.get(tag).into_iter().flatten());
        for c in get(attrs, "class").unwrap_or_default().split_whitespace() {
            let c = c.to_lowercase();
            decls.extend(self.css.get(&format!(".{c}")).into_iter().flatten());
            decls.extend(self.css.get(&format!("{tag}.{c}")).into_iter().flatten());
        }
        let own = get(attrs, "style").map(css_decls).unwrap_or_default();
        decls.extend(&own);
        match tag {
            "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => s.fmt.bold = true,
            "i" | "em" => s.fmt.italic = true,
            "u" | "ins" => s.fmt.underline = true,
            _ => {}
        }
        if tag == "th" && s.fmt.align == 0 {
            s.fmt.align = 2;
        }
        if let Some(c) = get(attrs, "bgcolor").and_then(|c| css_colour(c).or_else(|| css_colour(&format!("#{c}")))) {
            s.fmt.fill = c;
        }
        if tag == "font" {
            if let Some(c) = get(attrs, "color").and_then(|c| css_colour(c).or_else(|| css_colour(&format!("#{c}")))) {
                s.fmt.color = c;
            }
        }
        let across = |v: &str| match v.trim().to_lowercase().as_str() {
            "left" => Some(1),
            "center" | "middle" => Some(2),
            "right" => Some(3),
            "general" => Some(0),
            _ => None,
        };
        let down = |v: &str| match v.trim().to_lowercase().as_str() {
            "top" => Some(1),
            "middle" | "center" => Some(2),
            "bottom" => Some(0),
            _ => None,
        };
        if tag != "table" {
            s.fmt.align = get(attrs, "align").and_then(across).unwrap_or(s.fmt.align);
            s.fmt.valign = get(attrs, "valign").and_then(down).unwrap_or(s.fmt.valign);
        }
        for (k, v) in decls {
            let low = v.to_lowercase();
            match k.as_str() {
                "font-weight" => s.fmt.bold = low.starts_with("bold") || low.parse::<u32>().is_ok_and(|n| n >= 600),
                "font-style" => s.fmt.italic = low.starts_with("italic") || low.starts_with("oblique"),
                "text-decoration" | "text-decoration-line" | "text-underline-style" => s.fmt.underline = low.contains("underline") || (k == "text-underline-style" && low != "none"),
                "color" if low != "windowtext" => s.fmt.color = css_colour(v).filter(|c| *c != 0xFF00_0000).unwrap_or(0),
                "background" | "background-color" => {
                    if let Some(c) = css_background(v) {
                        s.fmt.fill = c;
                    }
                }
                "font-size" => {
                    if let Some(n) = css_len(v).filter(|n| *n >= 1.0 && *n < 400.0) {
                        s.fmt.size = (n * 2.0).round() as u16;
                    }
                }
                "text-align" => s.fmt.align = across(v).unwrap_or(s.fmt.align),
                "vertical-align" => s.fmt.valign = down(v).unwrap_or(s.fmt.valign),
                "white-space" => s.fmt.wrap = low == "normal",
                "mso-number-format" => s.num = Some(css_text(v)),
                "mso-protection" => s.fmt.unlocked = low.contains("unlocked"),
                "border" | "border-left" | "border-right" | "border-top" | "border-bottom" if matches!(tag, "td" | "th") => {
                    let b = line(&low);
                    let sides: &[usize] = match k.as_str() {
                        "border-left" => &[0],
                        "border-right" => &[1],
                        "border-top" => &[2],
                        "border-bottom" => &[3],
                        _ => &[0, 1, 2, 3],
                    };
                    sides.iter().for_each(|i| s.fmt.border[*i] = b);
                }
                _ => {}
            }
        }
        // LibreOffice writes the language of the number, that of the format, and the format.
        if let Some(f) = get(attrs, "sdnum").and_then(|n| n.splitn(3, ';').nth(2)).filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("general")) {
            s.num = Some(f.to_string());
        }
        s
    }

    /// The look of the text at this place.
    fn now(&self) -> Style {
        self.tags.last().map(|t| t.1.clone()).or_else(|| self.cell.as_ref().map(|c| c.style.clone())).unwrap_or_default()
    }

    /// The end of a cell, or of a line of text in no table.
    fn close_cell(&mut self) {
        if let Some(c) = self.cell.take() {
            self.done.push(c);
            self.tags.clear();
        }
    }

    fn close_loose(&mut self) {
        let mut c = std::mem::take(&mut self.loose);
        if !c.text.trim().is_empty() && self.row < MAX_ROWS {
            (c.r, c.c, c.rows, c.cols) = (self.row, 0, 1, 1);
            self.row += 1;
            self.done.push(c);
        }
    }

    fn in_data(&self) -> bool {
        self.tables.last().is_some_and(|t| !t.only_place)
    }
}

/// The line of a border: "1.0pt solid black".
fn line(v: &str) -> Border {
    let mut b = Border { style: 0, color: 0xFF00_0000 };
    let mut wide = 0.75f32;
    for w in v.split_whitespace() {
        match w {
            "none" | "hidden" => return Border::default(),
            "solid" => b.style = b.style.max(1),
            "double" => b.style = 4,
            "dotted" | "dashed" | "hairline" => b.style = 1,
            _ => {
                if let Some(c) = css_colour(w) {
                    b.color = c;
                } else if let Some(n) = css_len(w) {
                    wide = n;
                }
            }
        }
    }
    if wide <= 0.0 {
        return Border::default();
    }
    if b.style == 1 && wide > 1.2 {
        b.style = if wide > 1.8 { 3 } else { 2 };
    }
    if b.style == 0 { Border::default() } else { b }
}

/// A value of a style with quotes and with letters behind back slashes: "\#\,\#\#0\.00", \@, 0022.
fn css_text(v: &str) -> String {
    let v = v.trim();
    let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
    let ch: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] != '\\' {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let hex: String = ch[i + 1..].iter().take(4).take_while(|c| c.is_ascii_hexdigit()).collect();
        if hex.len() == 4 {
            out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
            i += 5;
        } else {
            out.extend(ch.get(i + 1));
            i += 2;
        }
    }
    out
}

impl Reader for Page {
    fn css(&mut self, text: &str) {
        let text = text.replace("<!--", "").replace("-->", "");
        // Without the remarks, and without what stands behind an @ rule.
        let mut clean = String::new();
        for (k, p) in text.split("/*").enumerate() {
            clean += if k == 0 { p } else { p.split_once("*/").map_or("", |x| x.1) };
        }
        for rule in clean.split('}') {
            let Some((names, body)) = rule.split_once('{') else { continue };
            let decls = css_decls(&body.replace(['\n', '\r', '\t'], " "));
            for n in names.split(',') {
                let n = n.trim().to_lowercase();
                if !n.is_empty() && !n.starts_with('@') && !n.contains([' ', ':', '>', '#']) {
                    self.css.entry(n).or_default().extend(decls.iter().cloned());
                }
            }
        }
    }

    fn start(&mut self, name: &str, attrs: Attrs, closed: bool) {
        match name {
            "table" => {
                let only_place = self.sizes.get(self.seen).copied().unwrap_or(false);
                self.seen += 1;
                if self.in_data() && self.cell.is_some() {
                    // A small table in a cell: its text goes in the cell.
                    self.tables.push(Table { only_place, r: 0, c: 0, any_row: false, down: BTreeMap::new(), border: false, style: Style::default() });
                    return;
                }
                self.close_loose();
                let border = get(&attrs, "border").is_some_and(|b| b.trim() != "0");
                let mut style = self.style("table", &attrs, &Style::default());
                style.fmt.border = Default::default();
                self.tables.push(Table { only_place, r: self.row, c: 0, any_row: false, down: BTreeMap::new(), border, style });
                self.row_style = None;
            }
            "tr" | "td" | "th" if self.tables.len() > 1 && self.cell.is_some() && self.nested() => {
                if let Some(c) = &mut self.cell {
                    if name == "tr" { newline(c) } else { c.space = !c.text.is_empty() }
                }
            }
            "tr" => {
                self.close_cell();
                if !self.in_data() {
                    return self.close_loose();
                }
                let from = self.tables.last().map(|t| t.style.clone()).unwrap_or_default();
                self.row_style = Some(self.style("tr", &attrs, &from));
                if let Some(t) = self.tables.last_mut() {
                    t.r += u32::from(t.any_row);
                    t.c = 0;
                    t.any_row = true;
                    self.row = self.row.max(t.r + 1);
                }
            }
            "td" | "th" => {
                self.close_cell();
                if !self.in_data() {
                    return self.close_loose();
                }
                let from = self.row_style.clone().or_else(|| self.tables.last().map(|t| t.style.clone())).unwrap_or_default();
                let mut style = self.style(name, &attrs, &from);
                let Some(t) = self.tables.last_mut() else { return };
                if !t.any_row {
                    t.any_row = true;
                    self.row = self.row.max(t.r + 1);
                }
                if t.border {
                    for b in style.fmt.border.iter_mut().filter(|b| b.style == 0) {
                        *b = Border { style: 1, color: 0xFF00_0000 };
                    }
                }
                let r = t.r;
                t.down.retain(|_, end| *end > r);
                while t.down.contains_key(&t.c) {
                    t.c += 1;
                }
                let span = |k: &str, max: u32| get(&attrs, k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1).clamp(1, max);
                let (cols, rows) = (span("colspan", 1000), span("rowspan", 65_000));
                let c = t.c;
                if rows > 1 {
                    (c..c + cols).for_each(|k| _ = t.down.insert(k, r + rows));
                }
                t.c += cols;
                if r < MAX_ROWS && c < MAX_COLS {
                    self.cell = Some(Cell { r, c, rows: rows.min(MAX_ROWS - r), cols: cols.min(MAX_COLS - c), attrs, style, ..Cell::default() });
                }
            }
            "br" => newline(self.cell.as_mut().unwrap_or(&mut self.loose)),
            _ => {
                if BLOCKS.contains(&name) {
                    match &mut self.cell {
                        Some(c) => newline(c),
                        None => self.close_loose(),
                    }
                }
                if closed || matches!(name, "img" | "hr" | "input" | "meta" | "link" | "col" | "tbody" | "thead" | "tfoot" | "colgroup" | "html" | "body" | "head") {
                    return;
                }
                let s = self.style(name, &attrs, &self.now());
                if name == "a" {
                    if let (Some(c), Some(to)) = (self.cell.as_mut().filter(|c| c.link.is_none()), get(&attrs, "href").map(str::trim)) {
                        let low = to.to_lowercase();
                        if ["http://", "https://", "mailto:"].iter().any(|p| low.starts_with(p)) {
                            c.link = Some(Link { address: to.to_string(), tip: get(&attrs, "title").unwrap_or_default().to_string(), ..Link::default() });
                        }
                    }
                }
                self.tags.push((name.to_string(), s));
            }
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "table" => {
                let nested = self.tables.len() > 1 && self.cell.is_some() && self.nested();
                if !nested {
                    self.close_cell();
                    self.close_loose();
                }
                self.tables.pop();
                self.row_style = None;
            }
            "td" | "th" | "tr" => {
                if self.cell.is_some() && self.nested() {
                    return;
                }
                self.close_cell();
                if !self.in_data() {
                    self.close_loose();
                }
            }
            _ => {
                if let Some(k) = self.tags.iter().rposition(|t| t.0 == name) {
                    self.tags.truncate(k);
                }
                if BLOCKS.contains(&name) {
                    match &mut self.cell {
                        Some(c) => newline(c),
                        None => self.close_loose(),
                    }
                }
                if let (true, Some(t)) = (name == "caption", self.tables.last_mut().filter(|t| !t.any_row)) {
                    t.r = self.row;
                }
            }
        }
    }

    fn text(&mut self, t: &str) {
        let look = self.now().fmt;
        // Text between the cells of a table is no text, but it can have a title.
        if self.cell.is_none() && self.in_data() && !self.tags.iter().any(|t| t.0 == "caption") {
            return;
        }
        let c = self.cell.as_mut().unwrap_or(&mut self.loose);
        for w in t.split_inclusive([' ', '\n', '\t', '\r']) {
            let word = w.trim_end_matches([' ', '\n', '\t', '\r']);
            if !word.is_empty() {
                if c.space && !c.text.is_empty() && !c.text.ends_with('\n') {
                    c.text.push(' ');
                }
                c.text += word;
                c.space = false;
                match c.look {
                    None => c.look = Some(look),
                    Some(l) if l != look => {
                        // The text has more than one look: only what all of it has stays.
                        c.look = Some(CellFmt { bold: l.bold && look.bold, italic: l.italic && look.italic, underline: l.underline && look.underline, color: if l.color == look.color { l.color } else { 0 }, size: if l.size == look.size { l.size } else { 0 }, ..l });
                    }
                    _ => {}
                }
            }
            c.space |= w.len() > word.len();
        }
    }
}

impl Page {
    /// Whether the open table stands in a cell of a table with data.
    fn nested(&self) -> bool {
        let n = self.tables.len();
        n > 1 && !self.tables[n - 2].only_place
    }
}

fn newline(c: &mut Cell) {
    c.space = false;
    if !c.text.is_empty() {
        c.text.push('\n');
    }
}

fn one(src: &str, name: Option<String>) -> Sheet {
    let mut count = Count::default();
    tokenize(src, &mut count);
    let mut page = Page { sizes: count.tables.iter().map(|t| t.1 >= t.0 && t.1 > 0).collect(), ..Page::default() };
    tokenize(src, &mut page);
    page.close_cell();
    page.close_loose();
    let mut texts = Vec::new();
    // What the file says of a value beside the text.
    let mut said: Vec<(u32, u32, String)> = Vec::new();
    for c in &page.done {
        let text = c.text.trim().to_string();
        let number = |v: &str| crate::value::parse_number(v).filter(|n| n.is_finite()).map(|_| v.trim().to_string());
        let own = get(&c.attrs, "x:num").or_else(|| get(&c.attrs, "sdval")).map(|v| if v.is_empty() { text.clone() } else { v.to_string() }).and_then(|v| number(&v));
        // Google Sheets: {"1":3,"3":12.5} is a number, {"1":4,"4":1} is TRUE.
        let google = get(&c.attrs, "data-sheets-value").and_then(|v| {
            let kind = v.split("\"1\":").nth(1)?.chars().next()?;
            let v: String = v.split(&format!("\"{kind}\":")).nth(1)?.chars().take_while(|c| !matches!(c, ',' | '}')).collect();
            Some((kind, v))
        });
        let own = own.or_else(|| google.as_ref().filter(|g| g.0 == '3').and_then(|g| number(&g.1)));
        if let Some(f) = get(&c.attrs, "x:fmla").and_then(|f| f.strip_prefix('=')) {
            said.push((c.r, c.c, format!("={}", crate::formula_text::from_xlsx(f))));
        } else if get(&c.attrs, "x:str").is_some() || c.style.num.as_deref() == Some("@") {
            if !text.is_empty() {
                said.push((c.r, c.c, crate::sheet::text_raw(&text).into_owned()));
            }
        } else if let Some(b) = get(&c.attrs, "x:bool").or_else(|| google.as_ref().filter(|g| g.0 == '4').map(|g| g.1.as_str())) {
            said.push((c.r, c.c, if b == "TRUE" || b == "1" { "TRUE" } else { "FALSE" }.into()));
        } else if let (Some(v), Some(true)) = (&own, get(&c.attrs, "sdnum").map(|s| s.to_uppercase().ends_with("BOOLEAN"))) {
            said.push((c.r, c.c, if v == "0" { "FALSE" } else { "TRUE" }.into()));
        } else if let Some(v) = own {
            said.push((c.r, c.c, v));
        } else if text.starts_with('=') {
            // A page is no place for formulas of the text itself.
            said.push((c.r, c.c, crate::sheet::text_raw(&text).into_owned()));
        } else if !text.is_empty() {
            texts.push((c.r, c.c, text));
        }
    }
    let comma = crate::csv::has_commas(&texts);
    let mut sh = crate::csv::sheet(texts, comma);
    sh.name = name.filter(|n| !n.is_empty()).unwrap_or_default();
    for (r, c, v) in said {
        sh.set(r, c, &v);
    }
    for c in page.done {
        let had = sh.fmt_of(c.r, c.c);
        let mut f = c.style.fmt;
        if let Some(l) = c.look {
            (f.bold, f.italic, f.underline, f.color, f.size) = (l.bold, l.italic, l.underline, l.color, l.size);
        }
        f.wrap |= c.text.trim().contains('\n');
        f.num = had.num;
        // The format of the file comes before the one of the text.
        if let Some((num, code)) = c.style.num.as_deref().map(crate::spreadsheetml::num_format).filter(|n| n.0 != 0) {
            f.num = num;
            sh.num_fmt_text.remove(&(c.r, c.c));
            sh.num_fmt_text.extend(code.map(|t| ((c.r, c.c), t)));
        }
        let (r2, c2) = (c.r + c.rows - 1, c.c + c.cols - 1);
        if (r2, c2) != (c.r, c.c) && sh.merges.len() < 100_000 {
            sh.merges.push([c.r, c.c, r2, c2]);
        }
        if !f.is_plain() {
            // The lines and the colour of a cell go over all of the cells that it takes.
            for r in c.r..=r2.min(c.r + 200) {
                for k in c.c..=c2.min(c.c + 200) {
                    sh.put_fmt(r, k, if (r, k) == (c.r, c.c) { f } else { CellFmt { fill: f.fill, border: f.border, ..CellFmt::default() } });
                }
            }
        }
        if let Some(l) = c.link {
            sh.extras.entry((c.r, c.c)).or_default().link = Some(Arc::new(l));
        }
    }
    sh
}
