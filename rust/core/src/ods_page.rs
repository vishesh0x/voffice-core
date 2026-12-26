//! The page setup of sheets in OpenDocument files: page layouts and master pages, print ranges, repeated rows and columns,
//! and page breaks.

use crate::refs::{col_name, parse_ref};
use crate::sheet_print::{Banner, PageSetup};
use crate::xml::{esc, Item, Node};
use std::collections::{HashMap, HashSet};

/// A length in points; nothing else than the units of the format, and 0 is a length.
fn length(v: Option<&str>) -> Option<f64> {
    let v = v?.trim();
    let at = v.find(|c: char| c.is_ascii_alphabetic())?;
    let n: f64 = v[..at].trim().parse().ok()?;
    let k = match &v[at..] { "cm" => 28.346_456_7, "mm" => 2.834_645_67, "in" => 72.0, "pt" => 1.0, "pc" => 12.0, "px" => 0.75, _ => return None };
    Some(n * k).filter(|v| (0.0..=20_000.0).contains(v))
}

/// The page styles of a file.
#[derive(Default)]
pub(crate) struct Pages<'a> {
    layouts: HashMap<&'a str, &'a Node>,
    masters: HashMap<&'a str, &'a Node>,
    /// Text styles of the headers.
    texts: HashMap<&'a str, &'a Node>,
    of_table: HashMap<&'a str, &'a str>,
    /// Styles of rows and columns that start a new page.
    breaks: HashSet<&'a str>,
}

impl<'a> Pages<'a> {
    pub fn new(styles: Option<&'a Node>, content: &'a Node) -> Pages<'a> {
        let mut p = Pages::default();
        for root in styles.into_iter().chain([content]) {
            p.layouts.extend(root.all("style:page-layout").into_iter().filter_map(|n| Some((n.attr("style:name")?, n))));
            p.masters.extend(root.all("style:master-page").into_iter().filter_map(|n| Some((n.attr("style:name")?, n))));
            for st in root.all("style:style") {
                let Some(name) = st.attr("style:name") else { continue };
                match st.attr("style:family") {
                    Some("table") => {
                        if let Some(m) = st.attr("style:master-page-name") {
                            p.of_table.insert(name, m);
                        }
                    }
                    Some("text") => {
                        p.texts.extend(st.child("style:text-properties").map(|t| (name, t)));
                    }
                    Some("table-row" | "table-column") => {
                        let page = st.children.iter().any(|c| c.attr("fo:break-before") == Some("page"));
                        if page {
                            p.breaks.insert(name);
                        }
                    }
                    _ => {}
                }
            }
        }
        p
    }

    /// Whether a row or a column with this style starts a new page.
    pub fn breaks(&self, style: Option<&str>) -> bool {
        style.is_some_and(|s| self.breaks.contains(s))
    }

    /// The page setup of a table; the page breaks are not in it. None: the file has none.
    pub fn setup(&self, table: &Node) -> Option<PageSetup> {
        let mut p = PageSetup::default();
        let mut some = false;
        let master = table.attr("table:style-name").and_then(|s| self.of_table.get(s)).copied().filter(|m| !m.is_empty()).unwrap_or("Default");
        if let Some(m) = self.masters.get(master) {
            if let Some(l) = m.attr("style:page-layout-name").and_then(|n| self.layouts.get(n)) {
                some = true;
                self.layout(l, m, &mut p);
            }
        }
        for r in table.attr("table:print-ranges").map(ranges).unwrap_or_default() {
            some = true;
            p.areas.push(r);
        }
        p.rows = heads(table, "table:table-row", "table:table-header-rows", "table:number-rows-repeated");
        p.cols = heads(table, "table:table-column", "table:table-header-columns", "table:number-columns-repeated");
        (some || p.rows.is_some() || p.cols.is_some()).then_some(p)
    }

    fn layout(&self, l: &Node, m: &Node, p: &mut PageSetup) {
        p.said = true;
        if let Some(a) = l.child("style:page-layout-properties") {
            if let (Some(w), Some(h)) = (length(a.attr("fo:page-width")).filter(|v| *v >= 20.0), length(a.attr("fo:page-height")).filter(|v| *v >= 20.0)) {
                p.size = (w, h);
            }
            if a.attr("style:print-orientation") == Some("landscape") && p.size.0 < p.size.1 {
                p.size = (p.size.1, p.size.0);
            }
            // A layout without margins has those of LibreOffice: 2 cm.
            let all = length(a.attr("fo:margin")).unwrap_or(56.7);
            p.margins = ["fo:margin-left", "fo:margin-right", "fo:margin-top", "fo:margin-bottom"].map(|k| length(a.attr(k)).unwrap_or(all));
            let printed: Vec<&str> = a.attr("style:print").unwrap_or("").split_whitespace().collect();
            p.lines = printed.contains(&"grid");
            p.heads = printed.contains(&"headers");
            let middle = a.attr("style:table-centering").unwrap_or("");
            p.center = (matches!(middle, "horizontal" | "both"), matches!(middle, "vertical" | "both"));
            p.across_first = a.attr("style:print-page-order") == Some("ltr");
            p.first = a.attr("style:first-page-number").and_then(|n| n.parse().ok()).filter(|n| *n > 0);
            if let Some(s) = a.attr("style:scale-to").and_then(|s| s.trim_end_matches('%').trim().parse::<f64>().ok()).filter(|s| (10.0..=400.0).contains(s)) {
                p.scale = s / 100.0;
            }
            let count = |k: &str| a.attr(k).and_then(|n| n.parse::<u32>().ok()).map(|n| n.min(32_767));
            if let Some(n) = count("style:scale-to-pages") {
                // So many pages in all: the pages go down.
                p.fit = Some((1, n.max(1)));
            }
            let (x, y) = (count("style:scale-to-X"), count("style:scale-to-Y"));
            if x.or(y).is_some() {
                p.fit = Some((x.unwrap_or(0), y.unwrap_or(0)));
            }
        }
        // In this format the header stands between the margin and the cells.
        p.edges = (p.margins[2], p.margins[3]);
        for (part, tag, at) in [("style:header-style", "style:header", 2), ("style:footer-style", "style:footer", 3)] {
            let on = |n: &&Node| n.attr("style:display") != Some("false");
            let Some(own) = m.child(tag).filter(on) else { continue };
            let props = l.child(part).and_then(|s| s.child("style:header-footer-properties"));
            let space = props.and_then(|a| length(a.attr(if at == 2 { "fo:margin-bottom" } else { "fo:margin-top" }))).unwrap_or(0.0);
            let high = props.and_then(|a| length(a.attr("fo:min-height")).or_else(|| length(a.attr("svg:height")))).unwrap_or(0.0);
            p.margins[at] += high.max(14.0 + space);
            let code = |n: Option<&Node>| n.map(|n| self.code(n)).unwrap_or_default();
            let (left, first) = (m.child(&format!("{tag}-left")).filter(on), m.child(&format!("{tag}-first")).filter(on));
            let b = Banner { odd: code(Some(own)), even: code(left), first: code(first) };
            p.even_differs |= left.is_some();
            p.first_differs |= first.is_some();
            if at == 2 { p.head = b } else { p.foot = b }
        }
        for b in [&mut p.head, &mut p.foot] {
            if p.even_differs && b.even.is_empty() {
                b.even = b.odd.clone();
            }
            if p.first_differs && b.first.is_empty() {
                b.first = b.odd.clone();
            }
        }
        p.banner_scales = false;
    }

    /// A header or footer as codes.
    fn code(&self, n: &Node) -> String {
        let regions = [("style:region-left", "&L"), ("style:region-center", "&C"), ("style:region-right", "&R")];
        let mut out = String::new();
        if regions.iter().any(|r| n.child(r.0).is_some()) {
            for (tag, code) in regions {
                let t = n.child(tag).map(|r| self.lines(r)).unwrap_or_default();
                if !t.is_empty() {
                    out += code;
                    out += &t;
                }
            }
        } else {
            let t = self.lines(n);
            if !t.is_empty() {
                out = format!("&C{t}");
            }
        }
        out
    }

    fn lines(&self, n: &Node) -> String {
        let l: Vec<String> = n
            .kids("text:p")
            .map(|p| {
                let mut s = String::new();
                self.words(p, &mut s, 0);
                s
            })
            .collect();
        l.join("\n").trim_end().to_string()
    }

    fn words(&self, n: &Node, out: &mut String, deep: u8) {
        if deep > 20 {
            return;
        }
        for i in &n.order {
            let c = match i {
                Item::Text(t) => {
                    *out += &t.replace('&', "&&");
                    continue;
                }
                Item::Child(c) => &n.children[*c],
            };
            match c.name.as_str() {
                "text:page-number" => *out += "&P",
                "text:page-count" => *out += "&N",
                "text:sheet-name" => *out += "&A",
                "text:date" | "text:creation-date" | "text:modification-date" => *out += "&D",
                "text:time" | "text:creation-time" | "text:modification-time" => *out += "&T",
                "text:file-name" => *out += if matches!(c.attr("text:display"), Some("path")) { "&Z" } else { "&F" },
                "text:s" => (0..c.attr("text:c").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).min(200)).for_each(|_| out.push(' ')),
                "text:tab" => out.push('\t'),
                "text:line-break" => out.push('\n'),
                "text:span" => {
                    let look = c.attr("text:style-name").and_then(|s| self.texts.get(s)).map(|p| look_code(p)).unwrap_or_default();
                    *out += &look;
                    self.words(c, out, deep + 1);
                    if !look.is_empty() {
                        *out += "&\"-,Regular\"&10&K000000";
                    }
                }
                _ => self.words(c, out, deep + 1),
            }
        }
    }
}

/// The look of a text as codes.
fn look_code(p: &Node) -> String {
    let font = p.attr("style:font-name").or_else(|| p.attr("fo:font-family")).map(|f| f.trim_matches('\'').replace(['"', ','], "")).unwrap_or_default();
    let (b, i) = (matches!(p.attr("fo:font-weight"), Some("bold" | "700" | "800" | "900")), matches!(p.attr("fo:font-style"), Some("italic" | "oblique")));
    let mut out = String::new();
    if !font.is_empty() || b || i {
        out += &format!("&\"{},{}\"", if font.is_empty() { "-" } else { &font }, match (b, i) { (true, true) => "Bold Italic", (true, false) => "Bold", (false, true) => "Italic", _ => "Regular" });
    }
    if let Some(s) = p.attr("fo:font-size").and_then(|s| length(Some(s))).filter(|s| *s >= 1.0) {
        out += &format!("&{}", (s.round() as u32).min(409));
    }
    if let Some(c) = p.attr("fo:color").and_then(|c| c.strip_prefix('#')).filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())) {
        out += &format!("&K{}", c.to_uppercase());
    }
    out
}

/// "Sheet1.A1:Sheet1.C5 'My sheet'.D1:.D9"
fn ranges(t: &str) -> Vec<[u32; 4]> {
    let (mut parts, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in t.chars() {
        match c {
            '\'' => quoted = !quoted,
            ' ' if !quoted => parts.push(std::mem::take(&mut now)),
            _ => now.push(if quoted { '_' } else { c }),
        }
    }
    parts.push(now);
    let one = |s: &str| parse_ref(&s.rsplit_once('.').map_or(s, |p| p.1).replace('$', ""));
    parts
        .iter()
        .filter_map(|p| {
            let (a, b) = p.split_once(':').unwrap_or((p, p));
            let ((r1, c1), (r2, c2)) = (one(a)?, one(b)?);
            Some([r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)])
        })
        .collect()
}

/// The first and the last row or column in the header parts of a table.
fn heads(table: &Node, item: &str, head: &str, repeat: &str) -> Option<(u32, u32)> {
    fn walk(n: &Node, item: &str, head: &str, repeat: &str, inside: bool, at: &mut u32, out: &mut Option<(u32, u32)>, deep: u8) {
        for c in &n.children {
            if c.name == item {
                let k = c.attr(repeat).and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1);
                if inside {
                    *out = Some((out.map_or(*at, |o| o.0), at.saturating_add(k - 1)));
                }
                *at = at.saturating_add(k);
            } else if deep < 12 && (c.name == head || c.name.starts_with(item)) {
                walk(c, item, head, repeat, inside || c.name == head, at, out, deep + 1);
            }
        }
    }
    let mut out = None;
    walk(table, item, head, repeat, false, &mut 0, &mut out, 0);
    out.filter(|o| o.1 < 1_048_576)
}

/// A page layout and a master page for a setup, with these names.
pub(crate) fn page_xml(p: &PageSetup, layout: &str, master: &str) -> (String, String) {
    let pt = |v: f64| format!("{}pt", (v * 1000.0).round() / 1000.0);
    let bands = [(&p.head, "header", p.margins[2], p.edges.0), (&p.foot, "footer", p.margins[3], p.edges.1)];
    let used = |b: &Banner| !b.odd.is_empty() || (p.even_differs && !b.even.is_empty()) || (p.first_differs && !b.first.is_empty());
    // With a header, the margin of the page ends at the header.
    let edge = |k: usize| if used(bands[k].0) { bands[k].3.min(bands[k].2) } else { bands[k].2 };
    let mut print = String::from("charts drawings objects zero-values");
    if p.lines {
        print += " grid";
    }
    if p.heads {
        print += " headers";
    }
    let mut a = format!(
        "<style:page-layout style:name=\"{layout}\"><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" style:print=\"{print}\" style:print-page-order=\"{}\" style:first-page-number=\"{}\"",
        pt(p.size.0),
        pt(p.size.1),
        if p.landscape() { "landscape" } else { "portrait" },
        pt(p.margins[0]),
        pt(p.margins[1]),
        pt(edge(0)),
        pt(edge(1)),
        if p.across_first { "ltr" } else { "ttb" },
        p.first.filter(|n| *n > 0).map_or_else(|| "continue".to_string(), |n| n.to_string())
    );
    match p.center {
        (true, true) => a += " style:table-centering=\"both\"",
        (true, false) => a += " style:table-centering=\"horizontal\"",
        (false, true) => a += " style:table-centering=\"vertical\"",
        _ => {}
    }
    match p.fit {
        Some((x, y)) => a += &format!(" style:scale-to-X=\"{x}\" style:scale-to-Y=\"{y}\""),
        None => a += &format!(" style:scale-to=\"{}%\"", (p.scale * 100.0).round()),
    }
    a += "/>";
    let mut m = format!("<style:master-page style:name=\"{}\" style:page-layout-name=\"{layout}\">", esc(master));
    for (k, (b, tag, margin, _)) in bands.iter().enumerate() {
        if !used(b) {
            m += &format!("<style:{tag} style:display=\"false\"/>");
            continue;
        }
        let side = if k == 0 { "bottom" } else { "top" };
        a += &format!("<style:{tag}-style><style:header-footer-properties fo:min-height=\"{}\" fo:margin-left=\"0pt\" fo:margin-right=\"0pt\" fo:margin-{side}=\"0pt\"/></style:{tag}-style>", pt((margin - edge(k)).max(0.0)));
        m += &format!("<style:{tag}>{}</style:{tag}>", regions(&b.odd));
        if p.even_differs {
            m += &format!("<style:{tag}-left>{}</style:{tag}-left>", regions(&b.even));
        }
        if p.first_differs {
            m += &format!("<style:{tag}-first>{}</style:{tag}-first>", regions(&b.first));
        }
    }
    (a + "</style:page-layout>", m + "</style:master-page>")
}

/// The codes of a header as the parts of an OpenDocument header. The looks of single words are not kept.
fn regions(code: &str) -> String {
    let mark = |c: char| c.to_string();
    // Marks in place of the facts; they cannot be in a file.
    let f = crate::sheet_print::BannerFacts { page: 0, pages: 0, date: mark('\u{FDD0}'), time: mark('\u{FDD1}'), file: mark('\u{FDD2}'), folder: mark('\u{FDD3}'), sheet: mark('\u{FDD4}') };
    // Page numbers are numbers, so they get their marks before the codes are read.
    let mut t = String::new();
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek().map(char::to_ascii_uppercase)) {
            ('&', Some('P' | 'N')) => t.push(if it.next().map(|c| c.to_ascii_uppercase()) == Some('P') { '\u{FDD5}' } else { '\u{FDD6}' }),
            ('&', Some(_)) => {
                t.push(c);
                t.extend(it.next());
            }
            _ => t.push(c),
        }
    }
    let mut out = String::new();
    for (part, tag) in crate::sheet_print::banner(&t, &f).iter().zip(["left", "center", "right"]) {
        out += &format!("<style:region-{tag}>");
        let all: String = part.iter().map(|p| p.text.as_str()).collect();
        for line in all.split('\n') {
            let mut l = esc(line);
            for (m, x) in [
                ('\u{FDD0}', "<text:date>1.1.2000</text:date>"),
                ('\u{FDD1}', "<text:time>00:00</text:time>"),
                ('\u{FDD2}', "<text:file-name text:display=\"name-and-extension\">?</text:file-name>"),
                ('\u{FDD3}', "<text:file-name text:display=\"path\">?</text:file-name>"),
                ('\u{FDD4}', "<text:sheet-name>?</text:sheet-name>"),
                ('\u{FDD5}', "<text:page-number>1</text:page-number>"),
                ('\u{FDD6}', "<text:page-count>1</text:page-count>"),
            ] {
                l = l.replace(m, x);
            }
            out += &format!("<text:p>{l}</text:p>");
        }
        out += &format!("</style:region-{tag}>");
    }
    out
}

/// The print ranges of a table as an attribute, with the space before it.
pub(crate) fn ranges_attr(p: &PageSetup, sheet: &str) -> String {
    if p.areas.is_empty() {
        return String::new();
    }
    let l: Vec<String> = p.areas.iter().map(|a| format!("{sheet}.{}{}:{sheet}.{}{}", col_name(a[1]), a[0] + 1, col_name(a[3]), a[2] + 1)).collect();
    format!(" table:print-ranges=\"{}\"", esc(&l.join(" ")))
}
