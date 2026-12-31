//! What lies over the cells of an OpenDocument sheet: pictures, shapes, groups, embedded documents, form controls and the look of
//! charts. The apps show it. A save puts each one back as it was in the file, at the place that it has now, with the styles,
//! pictures and documents that it needs.

use crate::charts::KeptChart;
use crate::sheet::{ChartSpec, Place, Sheet, SheetPic};
use crate::sheet_objects::{end, SheetObject};
use crate::slides::model::Entries;
use crate::xml::{esc, Node};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

/// Styles, pictures and documents that the kept elements of a workbook use.
#[derive(Debug, Default, PartialEq)]
struct Pool {
    /// The namespaces that the file declares.
    spaces: Vec<(String, String)>,
    fonts: String,
    /// Styles of the content part, and styles with a name of their own.
    auto: String,
    common: String,
    /// `{href:2}` in an element or a style stands for the third of these.
    parts: Vec<Held>,
}

/// A picture, or a folder with all files of a document.
#[derive(Debug, PartialEq)]
struct Held {
    folder: bool,
    ending: String,
    mime: String,
    /// Path in the folder (empty for a picture), type and content.
    files: Vec<(String, String, Arc<Vec<u8>>)>,
}

/// An element as the file has it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Raw {
    xml: Arc<String>,
    pool: Arc<Pool>,
    /// The cell that holds it; without one it hangs on the sheet.
    cell: Option<(u32, u32)>,
    /// The upper left corner of its box, from the corner of that cell or of the sheet.
    from: (i64, i64),
    was: Place,
    sheet: String,
}

/// What a sheet keeps besides its objects.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    /// The charts of the file, and how each one was read.
    charts: Vec<(ChartSpec, Raw)>,
    /// The charts that the sheet only keeps, in the same way.
    others: Vec<(KeptChart, Raw)>,
    forms: Option<Raw>,
}

const EMU_PT: f64 = 12_700.0;

fn emu(v: Option<&str>) -> Option<i64> {
    let v = v?.trim();
    let at = v.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(v.len());
    let n: f64 = v[..at].trim().parse().ok()?;
    let k = match &v[at..] {
        "cm" => 360_000.0,
        "mm" => 36_000.0,
        "in" => 914_400.0,
        "pt" | "" => EMU_PT,
        "pc" => EMU_PT * 12.0,
        "px" => 9_525.0,
        _ => return None,
    };
    Some((n * k) as i64).filter(|n| n.abs() < 1 << 40)
}

fn cm(v: i64) -> String {
    format!("{:.4}cm", v as f64 / 360_000.0)
}

/// The box around some points.
#[derive(Clone, Copy, Debug)]
struct Bounds(i64, i64, i64, i64);

impl Bounds {
    fn join(a: Option<Bounds>, b: Option<Bounds>) -> Option<Bounds> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Bounds(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
            (a, b) => a.or(b),
        }
    }
}

/// The steps of a draw:transform: a name and its numbers (lengths in EMU).
fn steps(t: &str) -> Vec<(String, Vec<f64>)> {
    t.split(')')
        .filter_map(|s| s.split_once('('))
        .map(|(n, v)| {
            let n = n.trim().trim_start_matches(',').trim().to_string();
            let length = n == "translate";
            let v = v.split([' ', ',']).filter(|v| !v.is_empty()).filter_map(|v| if length { emu(Some(v)).map(|v| v as f64) } else { v.parse().ok() }).collect();
            (n, v)
        })
        .collect()
}

/// Whether an element is turned or slanted.
fn turned(n: &Node) -> bool {
    n.attr("draw:transform").is_some_and(|t| steps(t).iter().any(|s| s.0 != "translate" && s.1.iter().any(|v| v.abs() > 1e-6)))
}

fn bounds(n: &Node, depth: usize) -> Option<Bounds> {
    if n.name == "draw:g" || n.name == "draw:a" {
        return n.children.iter().filter(|_| depth < 40).fold(None, |b, c| Bounds::join(b, bounds(c, depth + 1)));
    }
    let of = |k: &str| emu(n.attr(k));
    if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (of("svg:x1"), of("svg:y1"), of("svg:x2"), of("svg:y2")) {
        return Some(Bounds(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)));
    }
    if n.name.starts_with("svg:") || n.name.starts_with("office:") {
        return None;
    }
    let (w, h) = (of("svg:width").or(of("svg:r").map(|r| r * 2))?, of("svg:height").or(of("svg:r").map(|r| r * 2)).or(emu(n.child("draw:text-box").and_then(|t| t.attr("fo:min-height")))).unwrap_or(0));
    let (x, y) = (of("svg:x").or(of("svg:cx").map(|c| c - w / 2)).unwrap_or(0), of("svg:y").or(of("svg:cy").map(|c| c - h / 2)).unwrap_or(0));
    let Some(t) = n.attr("draw:transform") else { return Some(Bounds(x, y, x + w, y + h)) };
    let mut p = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(x, y)| (x as f64, y as f64));
    for (name, v) in steps(t) {
        let a = v.first().copied().unwrap_or(0.0);
        for p in &mut p {
            *p = match name.as_str() {
                "rotate" => (p.0 * a.cos() + p.1 * a.sin(), p.1 * a.cos() - p.0 * a.sin()),
                "translate" => (p.0 + a, p.1 + v.get(1).copied().unwrap_or(0.0)),
                "skewX" => (p.0 + p.1 * a.tan(), p.1),
                "skewY" => (p.0, p.1 + p.0 * a.tan()),
                "scale" => (p.0 * a, p.1 * v.get(1).copied().unwrap_or(a)),
                _ => *p,
            };
        }
    }
    let least = |f: fn(&(f64, f64)) -> f64| p.iter().map(f).fold(f64::MAX, f64::min) as i64;
    let most = |f: fn(&(f64, f64)) -> f64| p.iter().map(f).fold(f64::MIN, f64::max) as i64;
    Some(Bounds(least(|p| p.0), least(|p| p.1), most(|p| p.0), most(|p| p.1)))
}

/// The box of a shape or a group in points: left, top, width, height.
pub(crate) fn box_of(n: &Node) -> Option<[f32; 4]> {
    let b = bounds(n, 0)?;
    Some([b.0, b.1, b.2 - b.0, b.3 - b.1].map(|v| (v as f64 / EMU_PT) as f32))
}

fn is_object(n: &Node) -> bool {
    (n.name.starts_with("draw:") || n.name.starts_with("dr3d:")) && n.name != "draw:a" || n.name == "draw:a" && !n.children.is_empty()
}

// -------------------------------------------------------------------- reading

/// Collects what the kept elements need.
struct Maker<'a> {
    entries: &'a Entries,
    /// Every style, font and fill of the file by its name: its element and whether it has a name of its own.
    named: HashMap<&'a str, Vec<(&'a Node, bool)>>,
    mimes: HashMap<String, String>,
    taken: HashSet<*const Node>,
    at: HashMap<String, usize>,
    pool: Pool,
}

fn defines(n: &Node) -> Option<&str> {
    match n.name.as_str() {
        "style:style" if n.attr("style:family").is_some_and(|f| f.starts_with("table")) => None,
        "style:style" | "text:list-style" | "style:font-face" => n.attr("style:name"),
        _ if n.name.starts_with("draw:") => n.attr("draw:name"),
        _ if n.name.starts_with("number:") => n.attr("style:name"),
        _ => None,
    }
}

impl<'a> Maker<'a> {
    fn new(entries: &'a Entries, content: &'a Node, styles: Option<&'a Node>) -> Maker<'a> {
        let mut m = Maker { entries, named: HashMap::new(), mimes: HashMap::new(), taken: HashSet::new(), at: HashMap::new(), pool: Pool::default() };
        for (root, list, own) in [(Some(content), "office:automatic-styles", false), (Some(content), "office:font-face-decls", false), (styles, "office:styles", true), (styles, "office:font-face-decls", false)] {
            for n in root.and_then(|r| r.child(list)).iter().flat_map(|l| &l.children) {
                if let Some(name) = defines(n) {
                    m.named.entry(name).or_default().push((n, own));
                }
            }
        }
        for (k, v) in content.attrs.iter().chain(styles.iter().flat_map(|s| &s.attrs)) {
            if k.starts_with("xmlns:") && !m.pool.spaces.iter().any(|s| s.0 == *k) {
                m.pool.spaces.push((k.clone(), v.clone()));
            }
        }
        if let Some(root) = entries.iter().find(|e| e.0 == "META-INF/manifest.xml").and_then(|e| crate::xml::parse_lenient(&e.1).ok()) {
            for f in root.all_local("file-entry") {
                if let Some((p, t)) = f.attr_local("full-path").zip(f.attr_local("media-type")) {
                    m.mimes.insert(p.to_string(), t.to_string());
                }
            }
        }
        // The usual look of shapes, which all others start from.
        for n in styles.and_then(|s| s.child("office:styles")).iter().flat_map(|l| l.kids("style:default-style")).filter(|n| n.attr("style:family") == Some("graphic")) {
            let x = m.element(n);
            m.pool.common += &x;
        }
        m
    }

    /// The text of an element, with its links as numbers. The styles that it names come too.
    fn element(&mut self, n: &Node) -> String {
        let mut n = n.clone();
        self.walk(&mut n, 0);
        let mut x = String::new();
        n.to_mixed_xml(&mut x);
        x
    }

    fn walk(&mut self, n: &mut Node, depth: usize) {
        if depth > 300 {
            return;
        }
        for (k, v) in &mut n.attrs {
            if k == "xlink:href" {
                if let Some(i) = self.part(v) {
                    *v = format!("{{href:{i}}}");
                }
                continue;
            }
            if k.ends_with("-name") || matches!(k.as_str(), "draw:stroke-dash" | "draw:marker-start" | "draw:marker-end" | "style:font-family-generic") {
                self.style(v);
            }
        }
        n.children.iter_mut().for_each(|c| self.walk(c, depth + 1));
    }

    fn style(&mut self, name: &str) {
        for (n, own) in self.named.get(name).cloned().unwrap_or_default() {
            if !self.taken.insert(n) {
                continue;
            }
            let x = self.element(n);
            let list = if n.name == "style:font-face" { &mut self.pool.fonts } else if own { &mut self.pool.common } else { &mut self.pool.auto };
            if !list.contains(&x) {
                *list += &x;
            }
        }
    }

    fn part(&mut self, href: &str) -> Option<usize> {
        let path = href.trim_start_matches("./").trim_end_matches('/');
        if path.is_empty() || path.starts_with('#') || path.contains("://") {
            return None;
        }
        if let Some(i) = self.at.get(path) {
            return Some(*i);
        }
        let mime = |m: &Maker, p: &str| m.mimes.get(p).cloned().unwrap_or_default();
        let inside = format!("{path}/");
        let mut files: Vec<(String, String, Arc<Vec<u8>>)> = self
            .entries
            .iter()
            .filter(|(n, _)| n.starts_with(&inside) && !n.ends_with('/'))
            .map(|(n, b)| (n[inside.len()..].to_string(), mime(self, n), Arc::new(b.clone())))
            .collect();
        let folder = !files.is_empty();
        if !folder {
            let (n, b) = self.entries.iter().find(|(n, _)| n == path)?;
            files.push((String::new(), mime(self, n), Arc::new(b.clone())));
        }
        let ending = path.rsplit('/').next().and_then(|f| f.rsplit_once('.')).filter(|_| !folder).map(|f| f.1.to_string()).unwrap_or_default();
        let of = if folder { mime(self, &inside) } else { mime(self, path) };
        self.pool.parts.push(Held { folder, ending, mime: of, files });
        self.at.insert(path.to_string(), self.pool.parts.len() - 1);
        Some(self.pool.parts.len() - 1)
    }
}

/// An element of a sheet before the styles and parts of the whole workbook are known.
struct Found {
    sheet: usize,
    xml: String,
    cell: Option<(u32, u32)>,
    from: (i64, i64),
    place: Place,
    press: Option<crate::macros::press::Press>,
    screen_only: bool,
    own_name: String,
    kind: Kind,
}

enum Kind {
    Chart(Box<ChartSpec>),
    Kept(Box<KeptChart>),
    Picture(Vec<u8>, String),
    Other(String, Vec<crate::slides::model::SShape>, (usize, usize)),
    Forms,
}

/// The cells of a table that hold objects, with their place, and the objects on the sheet itself.
fn holders(t: &Node) -> Vec<(Option<(u32, u32)>, &Node)> {
    let mut out: Vec<(Option<(u32, u32)>, &Node)> = t.kids("table:shapes").flat_map(|s| &s.children).filter(|n| is_object(n)).map(|n| (None, n)).collect();
    let mut rows = Vec::new();
    crate::ods::collect_rows(t, 0, false, &mut rows);
    let mut r = 0u32;
    for (row, _, _) in rows {
        let mut c = 0u32;
        for cell in row.children.iter().filter(|n| matches!(n.name.as_str(), "table:table-cell" | "table:covered-table-cell")) {
            out.extend(cell.children.iter().filter(|n| is_object(n)).map(|n| (Some((r.min(1_048_575), c.min(16_383))), n)));
            c = c.saturating_add(crate::ods::attr_count(cell, "table:number-columns-repeated") as u32);
        }
        r = r.saturating_add(crate::ods::attr_count(row, "table:number-rows-repeated") as u32);
    }
    out
}

fn corner(sh: &Sheet, (r, c): (u32, u32)) -> (i64, i64) {
    ((0..c).map(|c| crate::xlsx::col_emu(sh, c)).sum(), (0..r).map(|r| crate::xlsx::row_emu(sh, r)).sum())
}

/// The picture of a frame that holds only a picture: the first one that is made of pixels, else the first.
fn picture_of(n: &Node, m: &Maker) -> Option<(Vec<u8>, String)> {
    if n.name != "draw:frame" || turned(n) || !n.children.iter().all(|c| matches!(c.name.as_str(), "draw:image" | "svg:title" | "svg:desc" | "office:event-listeners")) {
        return None;
    }
    let all: Vec<(Vec<u8>, String)> = n
        .kids("draw:image")
        .filter_map(|i| {
            let data = match i.attr("xlink:href") {
                Some(h) => m.entries.iter().find(|e| e.0 == h.trim_start_matches("./"))?.1.clone(),
                None => crate::docs::html::base64_decode(&i.child("office:binary-data")?.text)?,
            };
            let ext = match data.as_slice() {
                [0x89, b'P', ..] => "png",
                [0xFF, 0xD8, ..] => "jpeg",
                [b'G', b'I', b'F', ..] => "gif",
                [b'B', b'M', ..] => "bmp",
                _ => "",
            };
            let named = i.attr("xlink:href").and_then(|h| h.rsplit('/').next()?.rsplit_once('.')).map(|e| e.1.to_ascii_lowercase());
            Some((data, if ext.is_empty() { named.unwrap_or_else(|| "bin".into()) } else { ext.into() }))
        })
        .collect();
    let k = all.iter().position(|p| matches!(p.1.as_str(), "png" | "jpeg" | "gif" | "bmp")).unwrap_or(0);
    all.into_iter().nth(k)
}

/// Reads the objects of the sheets. `chart`: gives the chart that a document in the package holds.
pub(crate) fn read(bytes: &[u8], content: &Node, styles: Option<&Node>, tables: &[&Node], sheets: &mut [Sheet], chart: &mut dyn FnMut(&str, &str, Place) -> Option<Result<ChartSpec, KeptChart>>) {
    let held: Vec<_> = tables.iter().map(|t| holders(t)).collect();
    if held.iter().all(|h| h.is_empty()) && tables.iter().all(|t| t.child("office:forms").is_none_or(|f| f.children.is_empty())) {
        return;
    }
    let entries = crate::slides::model::read_entries(bytes).unwrap_or_default();
    let mut m = Maker::new(&entries, content, styles);
    let mut found: Vec<Found> = Vec::new();
    // The controls by their names, with the number of the sheet.
    let mut forms: HashMap<&str, &Node> = HashMap::new();
    for t in tables {
        crate::sheet_controls::by_name(t, &mut forms);
    }
    let control = |n: &Node| n.attr("draw:control").and_then(|id| forms.get(id)).copied();
    for (sheet, ((t, held), sh)) in tables.iter().zip(held).zip(sheets.iter()).enumerate() {
        if let Some(f) = t.child("office:forms").filter(|f| !f.children.is_empty()) {
            found.push(Found { sheet, xml: m.element(f), cell: None, from: (0, 0), place: Place::default(), press: None, screen_only: false, own_name: String::new(), kind: Kind::Forms });
        }
        let mut over = (0, 0);
        for (cell, n) in held {
            let b = bounds(n, 0).unwrap_or(Bounds(0, 0, 0, 0));
            let at = cell.map_or((0, 0), |c| corner(sh, c));
            let (col, dx, row, dy) = crate::xlsx::walk_to(sh, (at.0 + b.0).max(0), (at.1 + b.1).max(0));
            let place = Place { row, col, dx, dy, cx: b.2 - b.0, cy: b.3 - b.1 };
            let shows = n.attr_local("display") != Some("none") && !turned(n);
            let kind = if let Some(c) = n.child("draw:object").filter(|_| shows).and_then(|o| o.attr("xlink:href")).and_then(|h| chart(h.trim_start_matches("./").trim_end_matches('/'), &sh.name, place)) {
                match c {
                    Ok(mut c) => {
                        c.place = (place.cx > 0 && place.cy > 0).then_some(place);
                        over.1 += 1;
                        Kind::Chart(Box::new(c))
                    }
                    Err(k) => Kind::Kept(Box::new(k)),
                }
            } else if let Some((data, ext)) = picture_of(n, &m) {
                over.0 += 1;
                Kind::Picture(data, ext)
            } else {
                let words = |k: &str| n.child(k).map(|t| t.text.trim().to_string()).filter(|t| !t.is_empty());
                let name = words("svg:desc").or(words("svg:title")).or(n.attr("draw:name").map(str::to_string)).unwrap_or_default();
                // An object that is hidden keeps its place in the file and does not show.
                let name = if n.attr_local("display") == Some("none") { String::new() } else { name };
                Kind::Other(name, Vec::new(), over)
            };
            let press = crate::sheet_controls::pressed(n, control(n));
            found.push(Found { sheet, xml: m.element(n), cell, from: (b.0, b.1), place, press, screen_only: false, own_name: n.attr("draw:name").unwrap_or("").to_string(), kind });
        }
    }
    // How the other objects look, made by the reader of slides.
    let mut others: Vec<(&Node, Bounds)> = Vec::new();
    for (cell, n) in tables.iter().flat_map(|t| holders(t)) {
        let _ = cell;
        others.push((n, bounds(n, 0).unwrap_or(Bounds(0, 0, 0, 0))));
    }
    let boxes: Vec<(&Node, [f32; 4])> = others
        .iter()
        .zip(found.iter().filter(|f| !matches!(f.kind, Kind::Forms)))
        .filter(|(_, f)| matches!(f.kind, Kind::Other(..)))
        .map(|((n, b), _)| (*n, [b.0, b.1, b.2 - b.0, b.3 - b.1].map(|v| (v as f64 / EMU_PT) as f32)))
        .collect();
    if !boxes.is_empty() {
        let mut looks = crate::slides::odp::drawing_shapes(&entries, content, &boxes).into_iter();
        for f in &mut found {
            if let Kind::Other(_, s, _) = &mut f.kind {
                *s = looks.next().unwrap_or_default();
            }
        }
    }
    // The look of a control is in the forms and not at its place.
    for ((n, _), f) in others.iter().zip(found.iter_mut().filter(|f| !matches!(f.kind, Kind::Forms))) {
        let Some(c) = control(n) else { continue };
        f.screen_only = c.attr("form:printable") == Some("false");
        f.own_name = c.attr("form:name").unwrap_or("").to_string();
        let Kind::Other(name, s, _) = &mut f.kind else { continue };
        let Some(look) = crate::sheet_controls::of_odf(c, sheets.get(f.sheet)).filter(|_| n.attr_local("display") != Some("none")) else { continue };
        *name = Some(&look.text).filter(|t| !t.is_empty()).cloned().or_else(|| c.attr("form:name").map(str::to_string)).unwrap_or_default();
        *s = crate::sheet_objects::control(&look, f.place);
    }
    let pool = Arc::new(m.pool);
    let mut kept: Vec<Kept> = vec![Kept::default(); sheets.len()];
    for f in found {
        let Some(sh) = sheets.get_mut(f.sheet) else { continue };
        let raw = Raw { xml: Arc::new(f.xml), pool: pool.clone(), cell: f.cell, from: f.from, was: f.place, sheet: sh.name.clone() };
        let p = f.place;
        match f.kind {
            Kind::Forms => kept[f.sheet].forms = Some(raw),
            Kind::Chart(c) => {
                kept[f.sheet].charts.push((ChartSpec { place: None, ..(*c).clone() }, raw));
                sh.charts.push(*c);
            }
            Kind::Kept(c) => {
                kept[f.sheet].others.push(((*c).clone(), raw));
                sh.kept_charts.push(*c);
            }
            Kind::Picture(data, ext) => {
                let file = Some(Arc::new(crate::sheet_objects::PictureFile::of_odf(raw, f.press)));
                sh.pictures.push(SheetPic { row: p.row, col: p.col, dx: p.dx, dy: p.dy, cx: p.cx, cy: p.cy, data, ext, file });
            }
            Kind::Other(name, shapes, over) => {
                let mut o = SheetObject::of_odf(p, name, shapes, over, raw);
                (o.press, o.screen_only, o.own_name) = (f.press, f.screen_only, f.own_name);
                sh.objects.push(o);
            }
        }
    }
    for (sh, k) in sheets.iter_mut().zip(kept) {
        sh.odf = Arc::new(k);
    }
}

// -------------------------------------------------------------------- writing

/// The parts, styles and documents of the objects in the new file.
#[derive(Default)]
pub(crate) struct Out {
    /// The pools that were met, and where each of their parts is now.
    pools: Vec<(usize, Vec<Option<String>>)>,
    pub spaces: Vec<(String, String)>,
    pub fonts: String,
    pub auto: String,
    pub common: String,
    pub files: Vec<(String, Arc<Vec<u8>>)>,
    pub manifest: String,
    folders: usize,
    pictures: HashMap<(usize, u64), String>,
}

/// Another name for all styles in a text, so that two files with the same names can be in one.
fn renamed(x: &str, k: usize) -> String {
    let mut out = String::with_capacity(x.len());
    let mut rest = x;
    while let Some(i) = rest.find("=\"") {
        let (head, tail) = rest.split_at(i + 2);
        out += head;
        let tag = head.rfind('<').map_or("", |a| &head[a + 1..]);
        let key = head[..i].rsplit([' ', '<']).next().unwrap_or("");
        let style = key.ends_with("-name") && key != "table:base-cell-name" || matches!(key, "style:name" | "draw:stroke-dash" | "draw:marker-start" | "draw:marker-end") || key == "draw:name" && ["draw:gradient", "draw:hatch", "draw:fill-image", "draw:marker", "draw:stroke-dash", "draw:opacity"].iter().any(|t| tag.starts_with(t));
        if style && !tail.starts_with('"') {
            let _ = write!(out, "m{k}_");
        }
        let end = tail.find('"').map_or(tail.len(), |e| e + 1);
        out += &tail[..end];
        rest = &tail[end..];
    }
    out + rest
}

impl Out {
    fn fill(&mut self, x: &str, pool: &Arc<Pool>) -> String {
        let key = Arc::as_ptr(pool) as usize;
        let k = match self.pools.iter().position(|p| p.0 == key) {
            Some(k) => k,
            None => {
                self.pools.push((key, vec![None; pool.parts.len()]));
                let k = self.pools.len() - 1;
                for s in &pool.spaces {
                    if !self.spaces.iter().any(|o| o.0 == s.0) {
                        self.spaces.push(s.clone());
                    }
                }
                let (auto, common, fonts) = (self.put(&pool.auto, pool, k), self.put(&pool.common, pool, k), self.put(&pool.fonts, pool, k));
                self.auto += &auto;
                self.common += &common;
                self.fonts += &fonts;
                k
            }
        };
        self.put(x, pool, k)
    }

    fn put(&mut self, x: &str, pool: &Arc<Pool>, k: usize) -> String {
        let named = if k == 0 { x.to_string() } else { renamed(x, k + 1) };
        let mut out = String::with_capacity(named.len());
        let mut rest = named.as_str();
        while let Some((head, tail)) = rest.split_once("{href:") {
            out += head;
            let Some((n, after)) = tail.split_once('}') else {
                rest = tail;
                break;
            };
            if let Some(at) = n.parse().ok().and_then(|n: usize| self.part(pool, k, n)) {
                out += &at;
            }
            rest = after;
        }
        out + rest
    }

    fn part(&mut self, pool: &Arc<Pool>, k: usize, n: usize) -> Option<String> {
        if let Some(at) = self.pools.get(k)?.1.get(n)? {
            return Some(at.clone());
        }
        let h = pool.parts.get(n)?;
        let at = if h.folder {
            self.folders += 1;
            let folder = format!("Object k{}", self.folders);
            let _ = write!(self.manifest, "<manifest:file-entry manifest:full-path=\"{folder}/\" manifest:media-type=\"{}\"/>", esc(&h.mime));
            for (p, mime, b) in &h.files {
                self.file(&format!("{folder}/{p}"), mime, b);
            }
            format!("./{folder}")
        } else {
            self.picture(h.files.first()?.2.clone(), &h.ending, &h.mime)
        };
        self.pools[k].1[n] = Some(at.clone());
        Some(at)
    }

    fn file(&mut self, path: &str, mime: &str, b: &Arc<Vec<u8>>) {
        let _ = write!(self.manifest, "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>", esc(path), esc(mime));
        self.files.push((path.to_string(), b.clone()));
    }

    /// Writes a picture one time.
    fn picture(&mut self, data: Arc<Vec<u8>>, ext: &str, mime: &str) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        data.hash(&mut h);
        let key = (data.len(), h.finish());
        if let Some(at) = self.pictures.get(&key) {
            return at.clone();
        }
        let at = format!("Pictures/k{}{}{ext}", self.pictures.len() + 1, if ext.is_empty() { "" } else { "." });
        self.file(&at, mime, &data);
        self.pictures.insert(key, at.clone());
        at
    }

    /// An element at the place that it has now, and the cell that holds it.
    fn place(&mut self, s: &Sheet, raw: &Raw, p: &Place) -> (Option<(u32, u32)>, String) {
        let x = self.fill(&raw.xml, &raw.pool);
        let shift = |a: u32, new: u32, old: u32| u32::try_from(i64::from(a) + i64::from(new) - i64::from(old)).unwrap_or(0);
        let cell = raw.cell.map(|(r, c)| (shift(r, p.row, raw.was.row).min(1_048_575), shift(c, p.col, raw.was.col).min(16_383)));
        let (at, now) = (cell.map_or((0, 0), |c| corner(s, c)), corner(s, (p.row, p.col)));
        let mut d = (now.0 + p.dx - at.0 - raw.from.0, now.1 + p.dy - at.1 - raw.from.1);
        // Lengths of the file have four digits: a smaller distance is no move. An object can also begin left of the first cell.
        let near = |v: i64, whole: i64, from: i64| v.abs() < 1_500 || whole == 0 && from < 0;
        d = (if near(d.0, now.0 + p.dx, raw.from.0) { 0 } else { d.0 }, if near(d.1, now.1 + p.dy, raw.from.1) { 0 } else { d.1 });
        let sized = (p.cx, p.cy) != (raw.was.cx, raw.was.cy);
        let same = d == (0, 0) && !sized && cell == raw.cell && s.name == raw.sheet;
        if same {
            return (cell, x);
        }
        let Ok(mut n) = crate::xml::parse_lenient(format!("<x>{x}</x>").as_bytes()) else { return (cell, x) };
        let Some(e) = n.children.first_mut() else { return (cell, x) };
        shifted(e, d, 0);
        if sized && !turned(e) && e.attr("svg:width").is_some() {
            e.set_attr("svg:width", Some(&cm(p.cx)));
            e.set_attr("svg:height", Some(&cm(p.cy)));
        }
        if e.attr("table:end-cell-address").is_some() {
            let (c, dx, r, dy) = end(s, p);
            e.set_attr("table:end-cell-address", Some(&format!("{}.{}", crate::ods::odf_sheet_name(&s.name), crate::refs::ref_name(r, c))));
            e.set_attr("table:end-x", Some(&cm(dx)));
            e.set_attr("table:end-y", Some(&cm(dy)));
        }
        let mut x = String::new();
        e.to_mixed_xml(&mut x);
        (cell, x)
    }
}

/// Moves an element and all that it holds.
fn shifted(n: &mut Node, d: (i64, i64), depth: usize) {
    if d == (0, 0) || depth > 40 {
        return;
    }
    if n.name == "draw:g" || n.name == "draw:a" {
        n.children.iter_mut().for_each(|c| shifted(c, d, depth + 1));
        return;
    }
    if !is_object(n) {
        return;
    }
    if let Some(t) = n.attr("draw:transform").map(str::to_string) {
        // One more step at the end moves the whole element.
        n.set_attr("draw:transform", Some(&format!("{t} translate ({} {})", cm(d.0), cm(d.1))));
        return;
    }
    for (keys, d) in [(["svg:x", "svg:x1", "svg:x2", "svg:cx"], d.0), (["svg:y", "svg:y1", "svg:y2", "svg:cy"], d.1)] {
        for (i, k) in keys.iter().enumerate() {
            match emu(n.attr(k)) {
                Some(v) => n.set_attr(k, Some(&cm(v + d))),
                None if i == 0 && n.attr(keys[1]).is_none() && n.attr(keys[3]).is_none() => n.set_attr(k, Some(&cm(d))),
                None => {}
            }
        }
    }
}

/// The objects of a sheet in the new file.
#[derive(Default)]
pub(crate) struct Drawn {
    pub forms: String,
    /// The elements on the sheet itself.
    pub shapes: String,
    pub cells: HashMap<(u32, u32), String>,
    /// The charts that need a new document.
    pub charts: Vec<NewChart>,
}

/// A chart that has no document in the file, or one that is out of date.
pub(crate) struct NewChart {
    pub place: Option<Place>,
    /// The cells that it uses, as the attribute of its frame has them.
    pub ranges: String,
    pub document: String,
}

impl NewChart {
    fn of(plot: &crate::plot::Plot, place: Option<Place>) -> Option<NewChart> {
        let size = place.filter(|p| p.cx > 0 && p.cy > 0).map_or((368.5, 212.6), |p| ((p.cx as f64 / EMU_PT) as f32, (p.cy as f64 / EMU_PT) as f32));
        let (document, ranges) = crate::odf_plot_xml::write(plot, size)?;
        Some(NewChart { place, ranges, document })
    }
}

pub(crate) fn write(s: &Sheet, out: &mut Out) -> Drawn {
    let mut d = Drawn::default();
    if let Some(f) = &s.odf.forms {
        let mut x = out.fill(&f.xml, &f.pool);
        if f.sheet != s.name {
            // Cells that controls are linked to are named with their sheet.
            for (a, b) in [("\"", "."), ("\"$", "."), (":", "."), (" ", ".")] {
                let name = |n: &str| format!("{a}{}{b}", esc(&crate::ods::odf_sheet_name(n)));
                x = x.replace(&name(&f.sheet), &name(&s.name));
            }
        }
        d.forms = x;
    }
    fn put(d: &mut Drawn, (cell, x): (Option<(u32, u32)>, String)) {
        match cell {
            Some(c) => d.cells.entry(c).or_default().push_str(&x),
            None => d.shapes += &x,
        }
    }
    let (mut pictures, mut charts) = (s.pictures.iter(), s.charts.iter());
    let picture = |d: &mut Drawn, out: &mut Out, p: &SheetPic| {
        let place = Place { row: p.row, col: p.col, dx: p.dx, dy: p.dy, cx: p.cx, cy: p.cy };
        let e = match p.file.as_ref().and_then(|f| f.odf()) {
            Some(raw) => out.place(s, raw, &place),
            None => {
                let mime = match p.ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg".to_string(),
                    "svg" => "image/svg+xml".into(),
                    e => format!("image/{e}"),
                };
                let at = out.picture(Arc::new(p.data.clone()), &p.ext, &mime);
                let (c, dx, r, dy) = end(s, &place);
                (Some((p.row, p.col)), format!("<draw:frame svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\" table:end-cell-address=\"{}.{}\" table:end-x=\"{}\" table:end-y=\"{}\"><draw:image xlink:href=\"{at}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
                    cm(p.cx), cm(p.cy), cm(p.dx), cm(p.dy), esc(&crate::ods::odf_sheet_name(&s.name)), crate::refs::ref_name(r, c), cm(dx), cm(dy)))
            }
        };
        put(d, e);
    };
    let mut used = vec![false; s.odf.charts.len()];
    let mut chart = |d: &mut Drawn, out: &mut Out, c: &ChartSpec| {
        let bare = ChartSpec { place: None, ..c.clone() };
        let k = s.odf.charts.iter().enumerate().position(|(i, (was, raw))| !used[i] && *was == bare && raw.sheet == s.name);
        match (k, c.place) {
            (Some(k), Some(p)) => {
                used[k] = true;
                let e = out.place(s, &s.odf.charts[k].1, &p);
                put(d, e);
            }
            _ => d.charts.push(c.own_plot().and_then(|p| NewChart::of(p, c.place)).unwrap_or_else(|| crate::ods::new_chart(&s.name, c))),
        }
    };
    // The order of the file is the order in which they cover each other.
    let (mut np, mut nc) = (0, 0);
    for o in &s.objects {
        let Some(raw) = o.odf() else { continue };
        while np < o.over.0 {
            np += 1;
            pictures.next().into_iter().for_each(|p| picture(&mut d, out, p));
        }
        while nc < o.over.1 {
            nc += 1;
            charts.next().into_iter().for_each(|c| chart(&mut d, out, c));
        }
        let e = out.place(s, raw, &o.place);
        put(&mut d, e);
    }
    pictures.for_each(|p| picture(&mut d, out, p));
    charts.for_each(|c| chart(&mut d, out, c));
    for k in &s.kept_charts {
        let own = |same: &dyn Fn(&KeptChart) -> bool| s.odf.others.iter().find(|(was, raw)| raw.sheet == s.name && same(was));
        // A chart whose cells moved gets a new document, and else the one of the file.
        let raw = match own(&|was| KeptChart { place: k.place, ..was.clone() } == *k) {
            Some(r) => Some(r),
            None => match k.plot.as_deref().and_then(|p| NewChart::of(p, Some(k.place))) {
                Some(c) => {
                    d.charts.push(c);
                    None
                }
                None => own(&|was| Arc::ptr_eq(&was.links, &k.links)),
            },
        };
        if let Some((_, raw)) = raw {
            let e = out.place(s, raw, &k.place);
            put(&mut d, e);
        }
    }
    d
}
