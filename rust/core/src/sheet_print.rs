//! How a sheet goes on paper: the page setup of a file (paper, margins, scale, print area, repeated rows and columns, page
//! breaks, headers and footers), and how the sheet is cut into pages with it.

use crate::refs::{col_index, col_name, ref_name, sheet_ref_name};
use crate::sheet_grid::{chart_box, font_px, picture_box, Axis, Grid, Measure, COLS, ROWS};
use crate::xml::Node;
use crate::{Book, Sheet, Value};
use std::collections::HashSet;

/// Points in one sheet pixel at 100 %.
pub const PT: f64 = 0.75;
const MM: f64 = 72.0 / 25.4;
const AREA: &str = "_xlnm.Print_Area";
const TITLES: &str = "_xlnm.Print_Titles";

/// Paper sizes: the number that Excel files have for them, a name, and the width and height in millimetres.
pub const PAPERS: [(u32, &str, f64, f64); 33] = [
    (1, "Letter", 215.9, 279.4),
    (3, "Tabloid", 279.4, 431.8),
    (4, "Ledger", 431.8, 279.4),
    (5, "Legal", 215.9, 355.6),
    (6, "Statement", 139.7, 215.9),
    (7, "Executive", 184.15, 266.7),
    (8, "A3", 297.0, 420.0),
    (9, "A4", 210.0, 297.0),
    (11, "A5", 148.0, 210.0),
    (12, "B4 (JIS)", 257.0, 364.0),
    (13, "B5 (JIS)", 182.0, 257.0),
    (14, "Folio", 215.9, 330.2),
    (15, "Quarto", 215.0, 275.0),
    (16, "10 × 14 in", 254.0, 355.6),
    (19, "Envelope 9", 98.425, 225.425),
    (20, "Envelope 10", 104.775, 241.3),
    (21, "Envelope 11", 114.3, 263.525),
    (22, "Envelope 12", 120.65, 279.4),
    (23, "Envelope 14", 127.0, 292.1),
    (27, "Envelope DL", 110.0, 220.0),
    (28, "Envelope C5", 162.0, 229.0),
    (29, "Envelope C3", 324.0, 458.0),
    (30, "Envelope C4", 229.0, 324.0),
    (31, "Envelope C6", 114.0, 162.0),
    (33, "B4 (ISO)", 250.0, 353.0),
    (34, "B5 (ISO)", 176.0, 250.0),
    (35, "B6 (ISO)", 176.0, 125.0),
    (37, "Envelope Monarch", 98.425, 190.5),
    (39, "Fanfold US", 377.825, 279.4),
    (40, "Fanfold German", 215.9, 304.8),
    (41, "Fanfold German legal", 215.9, 330.2),
    (66, "A2", 420.0, 594.0),
    (70, "A6", 105.0, 148.0),
];

/// The codes of a header or a footer, as Excel has them ("&LName&CTitle&RPage &P of &N"): of odd, even and first pages.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Banner {
    pub odd: String,
    pub even: String,
    pub first: String,
}

/// The page setup of one sheet. Lengths are points; rows and columns count from 0.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    /// The paper as it lies: wider than high when the page is on its side.
    pub size: (f64, f64),
    /// Left, right, top, bottom.
    pub margins: [f64; 4],
    /// From the edge of the paper to the header and to the footer.
    pub edges: (f64, f64),
    /// 1.0 is 100 %.
    pub scale: f64,
    /// The scale is as large as possible, up to 100 %, for this many pages across and down; 0: as many as there are.
    pub fit: Option<(u32, u32)>,
    /// Pages go to the right first and then down.
    pub across_first: bool,
    /// In the middle of the width, and of the height.
    pub center: (bool, bool),
    /// The lines between the cells, and the column letters and row numbers.
    pub lines: bool,
    pub heads: bool,
    /// The number of the first page.
    pub first: Option<u32>,
    /// Rows and columns that start a new page.
    pub row_breaks: Vec<u32>,
    pub col_breaks: Vec<u32>,
    /// Only these ranges print, as [r1, c1, r2, c2]; empty: all that is on the sheet.
    pub areas: Vec<[u32; 4]>,
    /// Rows and columns that each page has.
    pub rows: Option<(u32, u32)>,
    pub cols: Option<(u32, u32)>,
    pub head: Banner,
    pub foot: Banner,
    pub first_differs: bool,
    pub even_differs: bool,
    /// The header and the footer have the scale of the sheet.
    pub banner_scales: bool,
    /// The file says how the paper lies. If not, a wide sheet can go on its side.
    pub said: bool,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            size: (210.0 * MM, 297.0 * MM),
            margins: [50.4, 50.4, 54.0, 54.0],
            edges: (21.6, 21.6),
            scale: 1.0,
            fit: None,
            across_first: false,
            center: (false, false),
            lines: false,
            heads: false,
            first: None,
            row_breaks: Vec::new(),
            col_breaks: Vec::new(),
            areas: Vec::new(),
            rows: None,
            cols: None,
            head: Banner::default(),
            foot: Banner::default(),
            first_differs: false,
            even_differs: false,
            banner_scales: true,
            said: false,
        }
    }
}

fn yes(n: &Node, k: &str) -> bool {
    matches!(n.attr(k).map(str::trim), Some("1" | "true"))
}

fn num(n: &Node, k: &str) -> Option<f64> {
    n.attr(k)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// "297mm" in points.
fn length(t: &str) -> Option<f64> {
    let t = t.trim();
    let at = t.find(|c: char| c.is_ascii_alphabetic())?;
    let v: f64 = t[..at].trim().parse().ok()?;
    let k = match &t[at..] { "mm" => MM, "cm" => 10.0 * MM, "in" => 72.0, "pt" => 1.0, "pc" | "pi" => 12.0, _ => return None };
    Some(v * k).filter(|v| (20.0..=20_000.0).contains(v))
}

/// The parts of a list of references: "Sheet1!$A$1:$B$2,Sheet1!$D$1".
fn parts(t: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in t.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                now.push(c);
            }
            ',' if !quoted => out.push(std::mem::take(&mut now)),
            _ => now.push(c),
        }
    }
    out.push(now);
    out.retain(|p| !p.trim().is_empty());
    out
}

/// A range such as "$A$1:$B$9", "$A:$C" or "$1:$3" as [r1, c1, r2, c2], and whether it is of whole rows or whole columns.
fn range(t: &str) -> Option<([u32; 4], bool, bool)> {
    let t = t.rsplit_once('!').map_or(t, |p| p.1).trim().trim_start_matches('=').replace('$', "");
    let whole = t.contains(':');
    let (a, b) = t.split_once(':').unwrap_or((&t, &t));
    let one = |s: &str| {
        let at = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
        let (c, r) = s.split_at(at);
        if (c.is_empty() && r.is_empty()) || c.len() > 3 || !r.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let row = if r.is_empty() { None } else { Some(r.parse::<u32>().ok().filter(|r| (1..=ROWS).contains(r))? - 1) };
        let col = if c.is_empty() { None } else { Some(col_index(&c.to_ascii_uppercase())).filter(|c| *c < COLS).map(Some)? };
        Some((row, col))
    };
    let ((r1, c1), (r2, c2)) = (one(a)?, one(b)?);
    if r1.is_some() != r2.is_some() || c1.is_some() != c2.is_some() || (!whole && (r1.is_none() || c1.is_none())) {
        return None;
    }
    let (ra, rb) = (r1.unwrap_or(0), r2.unwrap_or(ROWS - 1));
    let (ca, cb) = (c1.unwrap_or(0), c2.unwrap_or(COLS - 1));
    Some(([ra.min(rb), ca.min(cb), ra.max(rb), ca.max(cb)], c1.is_none(), r1.is_none()))
}

fn parsed(s: &Sheet) -> Node {
    crate::xml::parse(format!("<p>{}</p>", s.print.xml).as_bytes()).unwrap_or_else(|_| Node::new("p", &[]))
}

impl PageSetup {
    pub fn of(s: &Sheet) -> PageSetup {
        let mut p = PageSetup::default();
        let x = parsed(s);
        if let Some(o) = x.child("printOptions") {
            p.center = (yes(o, "horizontalCentered"), yes(o, "verticalCentered"));
            p.lines = yes(o, "gridLines");
            p.heads = yes(o, "headings");
        }
        if let Some(m) = x.child("pageMargins") {
            p.said = true;
            let get = |k: &str, v: f64| num(m, k).filter(|v| (0.0..=50.0).contains(v)).map_or(v, |v| v * 72.0);
            p.margins = [get("left", p.margins[0]), get("right", p.margins[1]), get("top", p.margins[2]), get("bottom", p.margins[3])];
            p.edges = (get("header", p.edges.0), get("footer", p.edges.1));
        }
        if let Some(e) = x.child("pageSetup") {
            p.said = true;
            let code = num(e, "paperSize").unwrap_or(1.0) as u32;
            // The printer's own settings hold for a file that says so.
            if !yes(e, "usePrinterDefaults") || e.attr("paperSize").is_some() {
                let code = match code { 0 | 2 | 18 | 256.. => 1, 10 => 9, 17 => 3, c => c };
                if let Some(k) = PAPERS.iter().find(|k| k.0 == code) {
                    p.size = (k.2 * MM, k.3 * MM);
                }
            }
            if let (Some(w), Some(h)) = (e.attr("paperWidth").and_then(length), e.attr("paperHeight").and_then(length)) {
                p.size = (w, h);
            }
            if e.attr("orientation") == Some("landscape") {
                p.size = (p.size.1, p.size.0);
            }
            p.scale = num(e, "scale").filter(|v| (10.0..=400.0).contains(v)).unwrap_or(100.0) / 100.0;
            if s.print.fit {
                let pages = |k: &str| num(e, k).map_or(1, |v| v.clamp(0.0, 32_767.0) as u32);
                p.fit = Some((pages("fitToWidth"), pages("fitToHeight")));
            }
            p.across_first = e.attr("pageOrder") == Some("overThenDown");
            if yes(e, "useFirstPageNumber") {
                p.first = Some(num(e, "firstPageNumber").unwrap_or(1.0).clamp(0.0, 1e9) as u32);
            }
        } else if s.print.fit {
            p.fit = Some((1, 1));
        }
        if let Some(h) = x.child("headerFooter") {
            let text = |k: &str| h.child(k).map(|n| n.text.clone()).unwrap_or_default();
            p.head = Banner { odd: text("oddHeader"), even: text("evenHeader"), first: text("firstHeader") };
            p.foot = Banner { odd: text("oddFooter"), even: text("evenFooter"), first: text("firstFooter") };
            p.first_differs = yes(h, "differentFirst");
            p.even_differs = yes(h, "differentOddEven");
            p.banner_scales = !matches!(h.attr("scaleWithDoc"), Some("0" | "false"));
        }
        let breaks = |k: &str, end: u32| {
            let mut v: Vec<u32> = x.child(k).map(|b| b.kids("brk").filter_map(|n| num(n, "id")).filter(|v| *v >= 1.0 && *v < f64::from(end)).map(|v| v as u32).collect()).unwrap_or_default();
            v.sort_unstable();
            v.dedup();
            v
        };
        p.row_breaks = breaks("rowBreaks", ROWS);
        p.col_breaks = breaks("colBreaks", COLS);
        for (name, t) in &s.print.names {
            for (r, rows, cols) in parts(t).iter().filter_map(|t| range(t)) {
                match (name.as_str(), rows, cols) {
                    (AREA, _, _) => p.areas.push(r),
                    (TITLES, true, false) => p.rows = Some((r[0], r[2])),
                    (TITLES, false, true) => p.cols = Some((r[1], r[3])),
                    _ => {}
                }
            }
        }
        p
    }

    /// Whether the page lies on its side.
    pub fn landscape(&self) -> bool {
        self.size.0 > self.size.1
    }

    /// The number of the paper in [`PAPERS`], if it is one of them.
    pub fn paper(&self) -> Option<u32> {
        let near = |k: &(u32, &str, f64, f64), w: f64, h: f64| (k.2 * MM - w).abs() < 2.0 && (k.3 * MM - h).abs() < 2.0;
        let find = |w: f64, h: f64| PAPERS.iter().find(|k| near(k, w, h)).map(|k| k.0);
        find(self.size.0, self.size.1).or_else(|| find(self.size.1, self.size.0))
    }

    /// Puts the setup in the sheet, in the form that a file has. What the setup does not know stays.
    pub fn put(&self, s: &mut Sheet) {
        let mut x = parsed(s);
        let flag = |b: bool| b.then_some("1");
        let set = |n: &mut Node, k: &str, v: Option<String>| n.set_attr(k, v.as_deref());
        let short = |v: f64| Some(((v * 1e6).round() / 1e6).to_string());
        let o = x.child_or_add("printOptions");
        o.set_attr("horizontalCentered", flag(self.center.0));
        o.set_attr("verticalCentered", flag(self.center.1));
        o.set_attr("headings", flag(self.heads));
        o.set_attr("gridLines", flag(self.lines));
        let m = x.child_or_add("pageMargins");
        for (k, v) in ["left", "right", "top", "bottom"].iter().zip(self.margins).chain([(&"header", self.edges.0), (&"footer", self.edges.1)]) {
            set(m, k, short(v / 72.0));
        }
        let e = x.child_or_add("pageSetup");
        let code = self.paper();
        set(e, "paperSize", Some(code.unwrap_or(256).to_string()));
        // Paper that is wide by itself (Ledger) lies upright when it is wide.
        let own_wide = code.and_then(|c| PAPERS.iter().find(|k| k.0 == c)).is_some_and(|k| k.2 > k.3);
        let side = self.landscape() != own_wide;
        let (w, h) = if side { (self.size.1, self.size.0) } else { self.size };
        let mm = |v: f64| code.is_none().then(|| format!("{}mm", (v / MM * 100.0).round() / 100.0));
        set(e, "paperWidth", mm(w));
        set(e, "paperHeight", mm(h));
        set(e, "scale", Some((self.scale * 100.0).round().to_string()).filter(|v| v != "100"));
        e.set_attr("orientation", Some(if side { "landscape" } else { "portrait" }));
        e.set_attr("pageOrder", self.across_first.then_some("overThenDown"));
        set(e, "fitToWidth", self.fit.filter(|f| f.0 != 1).map(|f| f.0.to_string()));
        set(e, "fitToHeight", self.fit.filter(|f| f.1 != 1).map(|f| f.1.to_string()));
        e.set_attr("useFirstPageNumber", flag(self.first.is_some()));
        set(e, "firstPageNumber", self.first.map(|n| n.to_string()));
        e.set_attr("usePrinterDefaults", None);
        let mut h = Node::new("headerFooter", &[]);
        h.set_attr("differentOddEven", flag(self.even_differs));
        h.set_attr("differentFirst", flag(self.first_differs));
        h.set_attr("scaleWithDoc", (!self.banner_scales).then_some("0"));
        let mut some = false;
        for (k, t) in [("oddHeader", &self.head.odd), ("oddFooter", &self.foot.odd), ("evenHeader", &self.head.even), ("evenFooter", &self.foot.even), ("firstHeader", &self.head.first), ("firstFooter", &self.foot.first)] {
            if !t.is_empty() {
                let mut n = Node::new(k, &[]);
                n.text = t.clone();
                n.order.push(crate::xml::Item::Text(t.clone()));
                h.add(n);
                some = true;
            }
        }
        x.retain_children(|c| !matches!(c.name.as_str(), "headerFooter" | "rowBreaks" | "colBreaks"));
        if some || self.even_differs || self.first_differs {
            x.add(h);
        }
        for (k, list, end) in [("rowBreaks", &self.row_breaks, COLS - 1), ("colBreaks", &self.col_breaks, ROWS - 1)] {
            if !list.is_empty() {
                let n = list.len().to_string();
                let mut b = Node::new(k, &[("count", &n), ("manualBreakCount", &n)]);
                for id in list {
                    b.add(Node::new("brk", &[("id", &id.to_string()), ("max", &end.to_string()), ("man", "1")]));
                }
                x.add(b);
            }
        }
        x.retain_children(|c| c.name != "printOptions" || ["horizontalCentered", "verticalCentered", "headings", "gridLines", "gridLinesSet"].iter().any(|k| c.attr(k).is_some()));
        s.print.xml.clear();
        for name in crate::save_loss::ORDER {
            if let Some(c) = x.child(name) {
                c.to_xml(&mut s.print.xml);
            }
        }
        s.print.fit = self.fit.is_some();
        let sheet = sheet_ref_name(&s.name);
        let cell = |r: u32, c: u32| {
            let t = ref_name(r, c);
            let at = t.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
            format!("${}${}", &t[..at], &t[at..])
        };
        s.print.names.retain(|n| n.0 != AREA && n.0 != TITLES);
        if !self.areas.is_empty() {
            let l: Vec<String> = self.areas.iter().map(|a| format!("{sheet}!{}:{}", cell(a[0], a[1]), cell(a[2], a[3]))).collect();
            s.print.names.push((AREA.into(), l.join(",")));
        }
        let cols = self.cols.map(|(a, b)| format!("{sheet}!${}:${}", col_name(a), col_name(b)));
        let rows = self.rows.map(|(a, b)| format!("{sheet}!${}:${}", a + 1, b + 1));
        let l: Vec<String> = cols.into_iter().chain(rows).collect();
        if !l.is_empty() {
            s.print.names.push((TITLES.into(), l.join(",")));
        }
    }

    /// The codes of the header and of the footer on a page: its number, and whether it is the first page of the sheet.
    pub fn banners(&self, number: u32, first: bool) -> (&str, &str) {
        let pick = |b| Self::pick(b, first && self.first_differs, self.even_differs && number % 2 == 0);
        (pick(&self.head), pick(&self.foot))
    }

    fn pick(b: &Banner, first: bool, even: bool) -> &str {
        if first { &b.first } else if even { &b.even } else { &b.odd }
    }
}

/// A sheet of a [`Paper`].
#[derive(Clone, Debug)]
pub struct PaperSheet {
    /// Which sheet of the workbook.
    pub sheet: usize,
    pub grid: Grid,
    pub setup: PageSetup,
    /// The scale that it prints at.
    pub scale: f64,
}

/// One printed page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePart {
    /// Which of the sheets of the [`Paper`] it shows.
    pub sheet: usize,
    pub r1: u32,
    pub r2: u32,
    pub c1: u32,
    pub c2: u32,
    /// Rows above and columns before them that each page has.
    pub rows: Option<(u32, u32)>,
    pub cols: Option<(u32, u32)>,
    /// The number of the page, and whether it is the first one of its sheet.
    pub number: u32,
    pub first: bool,
}

/// Sheets cut into printed pages.
#[derive(Clone, Debug, Default)]
pub struct Paper {
    pub sheets: Vec<PaperSheet>,
    pub parts: Vec<PagePart>,
}

/// A piece of a page: these cells go to this place of the paper (points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub r1: u32,
    pub r2: u32,
    pub c1: u32,
    pub c2: u32,
}

/// The room of the row numbers and of the column letters on paper, in sheet pixels.
pub const HEADS: (f64, f64) = (40.0, 20.0);

fn span(a: &Axis, r: Option<(u32, u32)>) -> f64 {
    r.map_or(0.0, |(p, q)| a.pos(q + 1) - a.pos(p))
}

/// The part of the repeated rows or columns that stands before a page that starts at `from`.
fn repeated(r: Option<(u32, u32)>, from: u32) -> Option<(u32, u32)> {
    r.filter(|r| r.0 < from).map(|r| (r.0, r.1.min(from - 1)))
}

fn split(a: &Axis, from: u32, to: u32, room: f64, titles: Option<(u32, u32)>, breaks: &[u32]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut p = from;
    while p <= to {
        let rep = span(a, repeated(titles, p));
        let room = if rep > room * 0.9 { room } else { room - rep };
        let start = a.pos(p);
        let mut q = p;
        while q < to && breaks.binary_search(&(q + 1)).is_err() && a.pos(q + 2) - start <= room + 0.01 {
            q += 1;
        }
        out.push((p, q));
        if out.len() >= 100_000 {
            break;
        }
        p = q + 1;
    }
    out
}

/// What is on a sheet, as ranges of cells that show something.
fn marks(book: &Book, i: usize, g: &Grid, measure: Measure) -> (Vec<[u32; 4]>, Option<(u32, u32)>) {
    let s = &book.sheets[i];
    let mut out: Vec<[u32; 4]> = Vec::new();
    let mut end = (0, 0);
    let filled: Vec<((u32, u32), bool)> = s.filled().map(|(k, t)| (k, t.starts_with('='))).collect();
    for ((r, c), _) in &filled {
        end = (end.0.max(r + 1), end.1.max(c + 1));
        out.push([*r, *c, *r, *c]);
    }
    let edge = g.cols.pos(end.1);
    // Text runs over the empty cells on its right.
    for ((r, c), _) in &filled {
        let f = s.drawn(s.fmt_of(*r, *c));
        if f.wrap || f.align > 1 || f.rotation != 0 || g.rows.size(*r) <= 0.0 {
            continue;
        }
        let x = g.cols.pos(*c);
        let text = s.shown_in(*r, *c, &book.sheets);
        let guess = text.chars().count() as f64 * font_px(&f);
        if x + guess < edge || guess < g.cols.size(*c) || matches!(s.value_in(*r, *c, &book.sheets), Value::Number(_) | Value::Bool(_)) {
            continue;
        }
        if (*c + 1..end.1).any(|n| !s.raw(*r, n).is_empty()) {
            continue;
        }
        let to = g.cols.at(x + 4.0 + measure(&text, &f, None).0 - 0.5);
        if to > *c {
            out.push([*r, *c, *r, to]);
        }
    }
    // Colours and lines count, but not a look that goes on for a long way after the last value.
    let looks: Vec<(u32, u32)> = s.fmt_entries().into_iter().filter(|(_, _, f)| f.fill >> 24 != 0 || f.border.iter().any(|b| b.style != 0)).map(|e| (e.0, e.1)).collect();
    let far = looks.iter().fold(end, |e, p| (e.0.max(p.0 + 1), e.1.max(p.1 + 1)));
    let last = (if far.0 > end.0 + 84 { end.0 } else { far.0 }, if far.1 > end.1 + 30 { end.1 } else { far.1 });
    let looks: Vec<&(u32, u32)> = looks.iter().filter(|p| p.0 < last.0 && p.1 < last.1).collect();
    let colours = looks.iter().map(|p| **p).reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
    out.extend(looks.iter().filter(|p| !s.libre || s.fmt_of(p.0, p.1).border.iter().any(|b| b.style != 0)).map(|p| [p.0, p.1, p.0, p.1]));
    out.extend(s.merges.iter().filter(|m| !s.raw(m[0], m[1]).is_empty()));
    out.extend(s.sparklines.iter().map(|p| [p.r, p.c, p.r, p.c]));
    for b in s.pictures.iter().map(|p| picture_box(g, p)).chain((0..s.chart_count()).map(|k| chart_box(g, s, k))).chain(s.objects.iter().filter(|o| o.shows() && !o.screen_only).map(|o| crate::sheet_grid::place_box(g, &o.place))) {
        out.push([g.rows.at(b.1), g.cols.at(b.0), g.rows.at(b.1 + b.3 - 0.5), g.cols.at(b.0 + b.2 - 0.5)]);
    }
    let end = out.iter().map(|m| (m[2], m[3])).chain(colours).reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
    (out, end)
}

/// Which pages have something on them.
fn used_pages(marks: &[[u32; 4]], rows: &[(u32, u32)], cols: &[(u32, u32)]) -> HashSet<(usize, usize)> {
    let find = |l: &[(u32, u32)], a: u32, b: u32| l.partition_point(|p| p.1 < a)..l.partition_point(|p| p.0 <= b);
    let mut out = HashSet::new();
    for m in marks {
        for r in find(rows, m[0], m[2]) {
            out.extend(find(cols, m[1], m[3]).map(|c| (r, c)));
        }
    }
    out
}

/// The pages with something on them as `[row page, column page]`, rows first, for an app that cuts a sheet itself: `rows` and
/// `cols` are the first row and column of each page, `cells` the cells in use (row in the high bits, column in the low 20). At
/// least the first page.
pub fn pages_in_use(rows: &[i32], cols: &[i32], cells: &[i64]) -> Vec<[i32; 2]> {
    let page = |l: &[i32], at: i64| l.partition_point(|f| i64::from(*f) <= at).saturating_sub(1) as i32;
    let used: std::collections::BTreeSet<[i32; 2]> = cells.iter().map(|k| [page(rows, k >> 20), page(cols, k & 0xF_FFFF)]).collect();
    if used.is_empty() { vec![[0, 0]] } else { used.into_iter().collect() }
}

/// Cuts sheets into pages, each with its own page setup. Hidden sheets print only when no other sheet is asked for. There
/// is always at least one page.
pub fn paper(book: &Book, sheets: &[usize], measure: Measure) -> Paper {
    let mut out = Paper::default();
    let there: Vec<usize> = sheets.iter().copied().filter(|i| *i < book.sheets.len()).collect();
    let some = there.iter().any(|i| !book.sheets[*i].hidden);
    let mut number = 0;
    for i in there.into_iter().filter(|i| !some || !book.sheets[*i].hidden) {
        let s = &book.sheets[i];
        let mut setup = PageSetup::of(s);
        if setup.areas.is_empty() && s.rows() == 0 && s.chart_count() == 0 && s.pictures.is_empty() && s.objects.is_empty() && s.is_unformatted() {
            continue;
        }
        let g = Grid::of(s, &mut *measure);
        let (marks, end) = marks(book, i, &g, &mut *measure);
        // A print area prints also when nothing is in it.
        let Some(end) = end.or(setup.areas.first().map(|a| (a[0], a[1]))) else { continue };
        let areas: Vec<[u32; 4]> = if setup.areas.is_empty() { vec![[0, 0, end.0, end.1]] } else { setup.areas.iter().map(|a| [a[0], a[1], if a[2] == ROWS - 1 { end.0.max(a[0]) } else { a[2] }, if a[3] == COLS - 1 { end.1.max(a[1]) } else { a[3] }]).collect() };
        let room = |p: &PageSetup, k: f64| {
            let heads = if p.heads { HEADS } else { (0.0, 0.0) };
            let at = |all: f64, a: f64, b: f64, h: f64| ((all - a - b).max(36.0) / PT / k - h).max(20.0);
            (at(p.size.0, p.margins[0], p.margins[1], heads.0), at(p.size.1, p.margins[2], p.margins[3], heads.1))
        };
        if !setup.said && !setup.landscape() && areas.iter().any(|a| span(&g.cols, Some((a[1], a[3]))) > room(&setup, 1.0).0) {
            setup.size = (setup.size.1, setup.size.0);
        }
        let mut scale = setup.scale;
        if let Some((across, down)) = setup.fit {
            let fits = |percent: u32| {
                let (w, h) = room(&setup, f64::from(percent) / 100.0);
                areas.iter().all(|a| {
                    (across == 0 || split(&g.cols, a[1], a[3], w, setup.cols, &[]).len() <= across as usize) && (down == 0 || split(&g.rows, a[0], a[2], h, setup.rows, &[]).len() <= down as usize)
                })
            };
            let (mut lo, mut hi) = (10, 100);
            while lo < hi {
                let mid = (lo + hi + 1) / 2;
                if fits(mid) { lo = mid } else { hi = mid - 1 }
            }
            scale = f64::from(lo) / 100.0;
        }
        // Breaks by hand do not count when the pages are fitted.
        let (rb, cb): (&[u32], &[u32]) = if setup.fit.is_some() { (&[], &[]) } else { (&setup.row_breaks, &setup.col_breaks) };
        let (w, h) = room(&setup, scale);
        let at = out.sheets.len();
        let from = out.parts.len();
        number = setup.first.map_or(number, |f| f.saturating_sub(1));
        for a in areas {
            let cols: Vec<(u32, u32)> = split(&g.cols, a[1], a[3], w, setup.cols, cb).into_iter().filter(|c| span(&g.cols, Some(*c)) > 0.0).collect();
            let rows: Vec<(u32, u32)> = split(&g.rows, a[0], a[2], h, setup.rows, rb).into_iter().filter(|r| span(&g.rows, Some(*r)) > 0.0).collect();
            let mut used = used_pages(&marks, &rows, &cols);
            if used.is_empty() && !setup.areas.is_empty() && !rows.is_empty() && !cols.is_empty() {
                used.insert((0, 0));
            }
            let mut order: Vec<(usize, usize)> = used.into_iter().collect();
            order.sort_unstable_by_key(|&(r, c)| if setup.across_first { (r, c) } else { (c, r) });
            for (r, c) in order {
                let ((r1, r2), (c1, c2)) = (rows[r], cols[c]);
                number += 1;
                out.parts.push(PagePart { sheet: at, r1, r2, c1, c2, rows: repeated(setup.rows, r1), cols: repeated(setup.cols, c1), number, first: out.parts.len() == from });
            }
        }
        if out.parts.len() > from {
            out.sheets.push(PaperSheet { sheet: i, grid: g, setup, scale });
        }
    }
    if out.parts.is_empty() {
        let i = sheets.first().copied().unwrap_or(0).min(book.sheets.len().saturating_sub(1));
        let (grid, mut setup) = book.sheets.get(i).map_or_else(|| (Grid::plain(&Sheet::new()), PageSetup::default()), |s| (Grid::plain(s), PageSetup::of(s)));
        // Nothing is on it, no header and no footer.
        (setup.head, setup.foot) = Default::default();
        out.sheets.push(PaperSheet { sheet: i, grid, setup, scale: 1.0 });
        out.parts.push(PagePart { sheet: 0, r1: ROWS - 1, r2: ROWS - 1, c1: COLS - 1, c2: COLS - 1, rows: None, cols: None, number: 1, first: true });
    }
    out
}

impl Paper {
    /// The pieces of a page: the cells, and the repeated rows and columns with the corner of both. With column letters and
    /// row numbers, these go in the room of [`HEADS`] before the first piece.
    pub fn pieces(&self, page: usize) -> Vec<Piece> {
        let Some(q) = self.parts.get(page) else { return Vec::new() };
        let p = &self.sheets[q.sheet];
        let (k, g, set) = (p.scale * PT, &p.grid, &p.setup);
        let heads = if set.heads { (HEADS.0 * k, HEADS.1 * k) } else { (0.0, 0.0) };
        // Repeated rows that would fill the page are left out, as in `split`.
        let fits = |rep: f64, all: f64| rep * k <= all * 0.9;
        let room = (set.size.0 - set.margins[0] - set.margins[1], set.size.1 - set.margins[2] - set.margins[3]);
        let rows = q.rows.filter(|r| fits(span(&g.rows, Some(*r)), room.1));
        let cols = q.cols.filter(|c| fits(span(&g.cols, Some(*c)), room.0));
        let (rw, rh) = (span(&g.cols, cols) * k, span(&g.rows, rows) * k);
        let (w, h) = (span(&g.cols, Some((q.c1, q.c2))) * k, span(&g.rows, Some((q.r1, q.r2))) * k);
        let mid = |on: bool, all: f64, own: f64| if on { ((all - own) / 2.0).max(0.0) } else { 0.0 };
        let x = set.margins[0] + mid(set.center.0, room.0, heads.0 + rw + w) + heads.0;
        let y = set.margins[2] + mid(set.center.1, room.1, heads.1 + rh + h) + heads.1;
        let mut out = Vec::new();
        for (ry, rhh, r) in rows.map(|r| (y, rh, r)).into_iter().chain([(y + rh, h, (q.r1, q.r2))]) {
            for (cx, cww, c) in cols.map(|c| (x, rw, c)).into_iter().chain([(x + rw, w, (q.c1, q.c2))]) {
                out.push(Piece { x: cx, y: ry, w: cww, h: rhh, r1: r.0, r2: r.1, c1: c.0, c2: c.1 });
            }
        }
        out
    }
}

/// A part of the text of a header or a footer that has one look.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BannerText {
    pub text: String,
    pub font: Option<String>,
    /// Points; 0: the usual size.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 1 raised, -1 lowered.
    pub rise: i8,
    /// ARGB; 0: the usual colour.
    pub color: u32,
}

/// What the codes of a header stand for.
#[derive(Clone, Debug, Default)]
pub struct BannerFacts {
    pub page: u32,
    pub pages: u32,
    pub date: String,
    pub time: String,
    pub file: String,
    pub folder: String,
    pub sheet: String,
}

/// The left, middle and right text of a header or footer from its codes.
pub fn banner(code: &str, facts: &BannerFacts) -> [Vec<BannerText>; 3] {
    let mut out: [Vec<BannerText>; 3] = Default::default();
    let mut at = 1;
    let mut look = BannerText::default();
    let push = |out: &mut [Vec<BannerText>; 3], at: usize, look: &BannerText, t: &str| {
        if t.is_empty() {
            return;
        }
        match out[at].last_mut() {
            Some(l) if (BannerText { text: String::new(), ..l.clone() }) == *look => l.text.push_str(t),
            _ => out[at].push(BannerText { text: t.into(), ..look.clone() }),
        }
    };
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        if c != '&' {
            let end = rest.find('&').unwrap_or(rest.len());
            push(&mut out, at, &look, &rest[..end].replace("\r\n", "\n").replace('\r', "\n"));
            rest = &rest[end..];
            continue;
        }
        rest = &rest[1..];
        let Some(c) = rest.chars().next() else { break };
        rest = &rest[c.len_utf8()..];
        match c.to_ascii_uppercase() {
            '&' => push(&mut out, at, &look, "&"),
            'L' | 'C' | 'R' => {
                at = match c.to_ascii_uppercase() { 'L' => 0, 'C' => 1, _ => 2 };
                look = BannerText::default();
            }
            'P' => {
                // "&P+2": the number with something added.
                let sign = match rest.as_bytes().first() { Some(b'+') => 1i64, Some(b'-') => -1, _ => 0 };
                let digits = rest.get(1..).map_or(0, |r| r.bytes().take_while(u8::is_ascii_digit).take(6).count());
                let mut n = i64::from(facts.page);
                if sign != 0 && digits > 0 {
                    n += sign * rest[1..=digits].parse::<i64>().unwrap_or(0);
                    rest = &rest[1 + digits..];
                }
                push(&mut out, at, &look, &n.to_string());
            }
            'N' => push(&mut out, at, &look, &facts.pages.to_string()),
            'D' => push(&mut out, at, &look, &facts.date),
            'T' => push(&mut out, at, &look, &facts.time),
            'F' => push(&mut out, at, &look, &facts.file),
            'Z' => push(&mut out, at, &look, &facts.folder),
            'A' => push(&mut out, at, &look, &facts.sheet),
            'B' => look.bold = !look.bold,
            'I' => look.italic = !look.italic,
            'U' | 'E' => look.underline = !look.underline,
            'S' => look.strike = !look.strike,
            'X' => look.rise = i8::from(look.rise != 1),
            'Y' => look.rise = -i8::from(look.rise != -1),
            'K' => {
                let n = rest.bytes().take_while(u8::is_ascii_hexdigit).take(6).count();
                if n == 6 {
                    look.color = 0xFF00_0000 | u32::from_str_radix(&rest[..6], 16).unwrap_or(0);
                    rest = &rest[6..];
                } else if rest.len() >= 6 && rest.is_char_boundary(6) {
                    // A colour of the theme ("01+034"): the first two are white and black, the others are seldom used.
                    rest = &rest[6..];
                }
            }
            '"' => {
                let end = rest.find('"').unwrap_or(rest.len());
                let (font, style) = rest[..end].split_once(',').unwrap_or((&rest[..end], ""));
                if !font.is_empty() && font != "-" {
                    look.font = Some(font.to_string());
                }
                let style = style.to_lowercase();
                look.bold = style.contains("bold");
                look.italic = style.contains("italic") || style.contains("oblique");
                rest = rest.get(end + 1..).unwrap_or("");
            }
            '0'..='9' => {
                let n = rest.bytes().take_while(u8::is_ascii_digit).take(2).count();
                let t = format!("{c}{}", &rest[..n]);
                look.size = t.parse::<f32>().unwrap_or(0.0).clamp(1.0, 409.0);
                rest = &rest[n..];
            }
            _ => {}
        }
    }
    out
}
