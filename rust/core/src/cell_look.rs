//! What a cell of an .xlsx file looks like, whole. `CellFmt` holds what the apps can change; a file says more: the font of
//! the cell, strike, a pattern or a gradient, lines across the cell, an indent, theme colours, the cell style by name. A
//! `CellFmt` that comes from a file has the number of its whole look here (`CellFmt::look`), so the look goes where the
//! cell goes, also to another workbook. The writer starts from it and changes only what the user changed.

use crate::sheet::{Border, CellFmt};
use crate::xml::{esc, Node};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The colours that a file can name by a number.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Palette {
    pub theme: Vec<u32>,
    /// The colours that the file has in place of the usual ones for the colour numbers.
    pub own: Vec<u32>,
}

impl Palette {
    pub fn color(&self, c: &Node) -> u32 {
        match c.attr("indexed").and_then(|i| self.own.get(i.parse::<usize>().ok()?)) {
            Some(v) if c.attr("rgb").is_none() && c.attr("theme").is_none() => *v,
            _ => crate::xlsx::color_of(c, &self.theme),
        }
    }
}

/// The look of one cell format of a file.
#[derive(Debug, Default)]
pub struct Look {
    font: Node,
    fill: Node,
    border: Node,
    /// The attributes of the format itself without the numbers of its parts: which parts count, and the quote mark.
    attrs: Vec<(String, String)>,
    alignment: Option<Node>,
    protection: Option<Node>,
    /// The number format: its number, and its text when the file has one.
    num: (i32, Option<String>),
    /// The name of the cell style.
    style: Option<String>,
    colors: Arc<Palette>,
    /// What the reader made of it: a part that is still the same is written as it was.
    fmt: CellFmt,
    custom: Option<String>,
}

#[derive(Default)]
struct Store {
    all: Vec<Arc<Look>>,
    by_text: HashMap<String, Vec<u32>>,
}

/// Every look that this program read. Equal ones are one entry, so it stays small.
fn store() -> std::sync::MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The look with this number; None for 0, which stands for "no more than the format says".
pub fn look(id: u32) -> Option<Arc<Look>> {
    store().all.get((id as usize).checked_sub(1)?).cloned()
}

fn xml(n: &Node) -> String {
    let mut s = String::new();
    n.to_xml(&mut s);
    s
}

fn keep(l: Look) -> u32 {
    let mut key = format!("{}{}{}{:?}{:?}{:?}{:?}{:?}", xml(&l.font), xml(&l.fill), xml(&l.border), l.attrs, l.num, l.style, l.fmt, l.custom);
    for n in [&l.alignment, &l.protection].into_iter().flatten() {
        key += &xml(n);
    }
    let mut s = store();
    if let Some(i) = s.by_text.get(&key).and_then(|v| v.iter().find(|i| s.all.get(**i as usize - 1).is_some_and(|o| o.colors == l.colors))) {
        return *i;
    }
    s.all.push(Arc::new(l));
    let id = s.all.len() as u32;
    s.by_text.entry(key).or_default().push(id);
    id
}

fn on(n: Option<&Node>) -> bool {
    n.is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false" | "none")))
}

impl Look {
    /// The font that the file names for the cell.
    pub fn font_name(&self) -> Option<&str> {
        self.font.child("name").and_then(|n| n.attr("val"))
    }
    pub fn strike(&self) -> bool {
        on(self.font.child("strike"))
    }
    /// 1 raised, -1 lowered, 0 on the line.
    pub fn raised(&self) -> i8 {
        match self.font.child("vertAlign").and_then(|n| n.attr("val")) {
            Some("superscript") => 1,
            Some("subscript") => -1,
            _ => 0,
        }
    }
    pub fn double_underline(&self) -> bool {
        matches!(self.font.child("u").and_then(|n| n.attr("val")), Some("double" | "doubleAccounting"))
    }
    /// The space before the text, in steps of about three characters of the usual font.
    pub fn indent(&self) -> u32 {
        self.alignment.as_ref().and_then(|a| a.attr("indent")).and_then(|v| v.parse().ok()).unwrap_or(0).min(250)
    }
    /// The horizontal alignment as the file names it ("justify", "fill", "centerContinuous", ...).
    pub fn horizontal(&self) -> Option<&str> {
        self.alignment.as_ref().and_then(|a| a.attr("horizontal"))
    }
    /// The formula of the cell must not show while the sheet is protected.
    pub fn hides_formula(&self) -> bool {
        self.protection.as_ref().is_some_and(|p| matches!(p.attr("hidden"), Some("1" | "true")))
    }
    /// The lines from corner to corner: (from the top left, from the bottom left), when there are some.
    pub fn diagonal(&self) -> Option<(bool, bool, Border)> {
        let set = |k: &str| matches!(self.border.attr(k), Some("1" | "true"));
        let (down, up) = (set("diagonalDown"), set("diagonalUp"));
        let b = side(&self.border, "diagonal", &self.colors);
        ((down || up) && b.style != 0).then_some((down, up, b))
    }
}

/// What a cell can have besides its `CellFmt`, for the readers and writers of other files.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct More {
    pub font: Option<String>,
    pub strike: bool,
    pub double_underline: bool,
    /// 1 raised, -1 lowered.
    pub raised: i8,
    pub indent: u32,
    /// "justify", "fill", "centerContinuous" or "distributed".
    pub horizontal: Option<&'static str>,
    pub diagonal: Option<(bool, bool, Border)>,
}

/// The look of a cell without a format in a workbook with this usual font (its size in half points).
pub(crate) fn usual(font: &str, size: u16) -> u32 {
    let mut n = Node::new("font", &[]);
    n.children = vec![Node::new("sz", &[("val", &half_points(size.clamp(2, 818)))]), Node::new("name", &[("val", font)])];
    let border = ["left", "right", "top", "bottom", "diagonal"].map(|s| Node::new(s, &[])).to_vec();
    let mut fill = Node::new("fill", &[]);
    fill.children = vec![Node::new("patternFill", &[("patternType", "none")])];
    keep(Look { font: n, fill, border: Node { children: border, ..Node::new("border", &[]) }, ..Default::default() })
}

/// The format with more on it. `normal` is the look from [`usual`].
pub(crate) fn with(mut fmt: CellFmt, custom: &Option<String>, m: &More, normal: u32) -> CellFmt {
    if *m == More::default() {
        return fmt;
    }
    fmt.look = 0;
    let colors = Palette::default();
    let p = parts(&fmt, custom, None, look(normal).as_deref(), &colors);
    let node = |t: &str| crate::xml::parse(t.as_bytes()).unwrap_or_default();
    let xf = node(&format!("<xf{}>{}</xf>", p.attrs, p.inside));
    let (mut font, mut border) = (node(&p.font), node(&p.border));
    if let Some(name) = &m.font {
        font.children.retain(|c| !matches!(c.name.as_str(), "family" | "charset" | "scheme"));
        put(&mut font, &FONT_ORDER, Node::new("name", &[("val", name)]));
    }
    if m.strike {
        put(&mut font, &FONT_ORDER, Node::new("strike", &[]));
    }
    if m.double_underline && fmt.underline {
        put(&mut font, &FONT_ORDER, Node::new("u", &[("val", "double")]));
    }
    if m.raised != 0 {
        put(&mut font, &FONT_ORDER, Node::new("vertAlign", &[("val", if m.raised > 0 { "superscript" } else { "subscript" })]));
    }
    if let Some((down, up, b)) = m.diagonal {
        border.set_attr("diagonalUp", up.then_some("1"));
        border.set_attr("diagonalDown", down.then_some("1"));
        let mut n = Node::new("diagonal", &[]);
        n.set_attr("style", crate::xlsx::border_style_name(b.style));
        if b.color != 0 {
            n.children.push(Node::new("color", &[("rgb", &format!("{:08X}", b.color))]));
        }
        border.children.retain(|c| c.name != "diagonal");
        border.children.push(n);
    }
    let mut alignment = xf.child("alignment").cloned();
    if m.indent > 0 || m.horizontal.is_some() {
        let a = alignment.get_or_insert_with(|| Node::new("alignment", &[]));
        if let Some(h) = m.horizontal {
            a.set_attr("horizontal", Some(h));
        }
        if m.indent > 0 {
            a.set_attr("indent", Some(&m.indent.min(250).to_string()));
            if a.attr("horizontal").is_none() {
                a.set_attr("horizontal", Some("left"));
            }
        }
    }
    let mut attrs = xf.attrs.clone();
    if alignment.is_some() && !attrs.iter().any(|a| a.0 == "applyAlignment") {
        attrs.push(("applyAlignment".into(), "1".into()));
    }
    let num = match p.num { Ok(id) => (id, None), Err(code) => (164, Some(code)) };
    fmt.look = keep(Look { font, fill: node(&p.fill), border, attrs, alignment, protection: xf.child("protection").cloned(), num, style: None, colors: Arc::new(colors), fmt, custom: custom.clone() });
    fmt
}

impl Look {
    /// The size of the letters in half points; 0 when the file does not say it.
    pub fn font_size(&self) -> u16 {
        self.font.child("sz").and_then(|s| s.attr("val")).and_then(|v| v.parse::<f32>().ok()).map_or(0, |v| (v * 2.0).round().clamp(2.0, 818.0) as u16)
    }
}

fn side(border: &Node, name: &str, colors: &Palette) -> Border {
    let Some(el) = border.child(name) else { return Border::default() };
    match crate::xlsx::border_style_of(el.attr("style")) {
        0 => Border::default(),
        style => Border { style, color: el.child("color").map_or(0, |c| colors.color(c)) },
    }
}

// -------------------------------------------------------------------- reading

/// A cell style of the file: what the styles part says about it, and its look.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    attrs: Vec<(String, String)>,
    look: u32,
}

/// The formats of a styles part.
#[derive(Clone, Debug, Default)]
pub(crate) struct Styles {
    /// The format of each number that a cell can have, with its text.
    pub cells: Vec<(CellFmt, Option<String>)>,
    /// The differential formats, for conditional formats and filters.
    pub dxfs: Vec<Node>,
    pub book: BookLooks,
}

/// What a workbook needs besides the looks of its cells.
#[derive(Clone, Debug, Default)]
pub(crate) struct BookLooks {
    /// The look of a cell without a format; its font gives the width of the columns.
    normal: u32,
    named: Vec<Named>,
    colors: Arc<Palette>,
    /// The colour list and the usual table styles of the styles part.
    color_list: Option<Node>,
    pub theme: Option<Arc<Vec<u8>>>,
}

impl BookLooks {
    pub fn colors(&self) -> &Palette {
        &self.colors
    }

    pub fn normal(&self) -> u32 {
        self.normal
    }

    /// For a workbook of another file type.
    pub fn plain(normal: u32) -> BookLooks {
        BookLooks { normal, ..Default::default() }
    }
}

pub(crate) fn read(root: &Node, theme: Vec<u32>) -> Styles {
    let own: Vec<u32> = root
        .all("indexedColors")
        .first()
        .map(|l| l.kids("rgbColor").map(|c| c.attr("rgb").and_then(|v| u32::from_str_radix(v, 16).ok()).map_or(0, |v| v | 0xFF00_0000)).collect())
        .unwrap_or_default();
    let colors = Arc::new(Palette { theme, own });
    let codes: HashMap<i32, String> =
        root.all("numFmt").iter().filter_map(|n| Some((n.attr("numFmtId")?.parse().ok()?, n.attr("formatCode")?.to_string()))).collect();
    fn plain(n: &Node) -> Node {
        let mut n = n.clone();
        n.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
        n.children.retain(|c| !c.name.contains(':') && c.name != "extLst");
        n.children = n.children.iter().map(plain).collect();
        n.text.clear();
        n
    }
    let list = |of: &str, kind: &str| -> Vec<Node> { root.child(of).map(|l| l.kids(kind).map(plain).collect()).unwrap_or_default() };
    let (fonts, fills, borders) = (list("fonts", "font"), list("fills", "fill"), list("borders", "border"));
    let get = |l: &[Node], xf: &Node, k: &str| l.get(xf.attr(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0usize)).cloned();
    let half = |n: &Node| -> u16 {
        n.child("sz").and_then(|s| s.attr("val")).and_then(|v| v.parse::<f32>().ok()).map_or(0, |v| (v * 2.0).round().clamp(2.0, 818.0) as u16)
    };
    let ink = |n: &Node| n.child("color").map_or(0, |c| colors.color(c));
    // The colour of the usual font (usually the text of the theme, which is black) is no colour of its own; nor is its size.
    let (base, base_size) = fonts.first().map_or((0, 0), |f| (ink(f), half(f)));
    let make = |xf: &Node, style: Option<String>| -> Look {
        let font = get(&fonts, xf, "fontId").unwrap_or_else(|| Node::new("font", &[]));
        let fill = get(&fills, xf, "fillId").unwrap_or_else(|| Node::new("fill", &[]));
        let border = get(&borders, xf, "borderId").unwrap_or_else(|| Node::new("border", &[]));
        let id: i32 = xf.attr("numFmtId").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let code = codes.get(&id).cloned();
        let (num, custom) = crate::xlsx::num_code(id, code.as_deref());
        let al = xf.child("alignment");
        let flag = |k: &str| matches!(al.and_then(|a| a.attr(k)), Some("1" | "true"));
        let fmt = CellFmt {
            bold: on(font.child("b")),
            italic: on(font.child("i")),
            underline: on(font.child("u")),
            color: if ink(&font) == base { 0 } else { ink(&font) },
            size: if half(&font) == base_size { 0 } else { half(&font) },
            align: match al.and_then(|a| a.attr("horizontal")) {
                Some("left") => 1,
                Some("center" | "centerContinuous") => 2,
                Some("right") => 3,
                _ => 0,
            },
            valign: match al.and_then(|a| a.attr("vertical")) {
                Some("top") => 1,
                Some("center") => 2,
                Some("bottom") => 3,
                _ => 0,
            },
            num,
            fill: paint(&fill, &colors),
            wrap: flag("wrapText"),
            shrink: flag("shrinkToFit"),
            rotation: match al.and_then(|a| a.attr("textRotation")).and_then(|v| v.parse::<i32>().ok()) {
                Some(255) => 255,
                Some(v) if (0..=90).contains(&v) => v as i16,
                Some(v) if (91..=180).contains(&v) => (90 - v) as i16, // 135 means -45 degrees
                _ => 0,
            },
            unlocked: matches!(xf.child("protection").and_then(|p| p.attr("locked")), Some("0" | "false")),
            border: ["left", "right", "top", "bottom"].map(|s| match side(&border, s, &colors) {
                // A sheet from right to left has "start" and "end" in some files.
                b if b.style == 0 && s == "left" => side(&border, "start", &colors),
                b if b.style == 0 && s == "right" => side(&border, "end", &colors),
                b => b,
            }),
            look: 0,
        };
        let attrs = xf.attrs.iter().filter(|(k, _)| !k.contains(':') && !k.ends_with("Id")).cloned().collect();
        Look { font, fill, border, attrs, alignment: al.map(plain), protection: xf.child("protection").map(plain), num: (id, code), style, colors: colors.clone(), fmt, custom }
    };
    let mut out = Styles { book: BookLooks { colors: colors.clone(), color_list: root.child("colors").map(plain), ..Default::default() }, ..Default::default() };
    out.dxfs = list("dxfs", "dxf");
    let Some(xfs) = root.child("cellXfs") else { return out };
    let mut names: HashMap<String, String> = HashMap::new();
    for s in root.child("cellStyles").into_iter().flat_map(|l| l.kids("cellStyle")) {
        let (Some(id), Some(name)) = (s.attr("xfId"), s.attr("name")) else { continue };
        let Some(xf) = id.trim().parse::<usize>().ok().and_then(|i| root.child("cellStyleXfs")?.kids("xf").nth(i)) else { continue };
        names.entry(id.trim().to_string()).or_insert_with(|| name.to_string());
        let attrs = s.attrs.iter().filter(|(k, _)| !k.contains(':') && k != "xfId").cloned().collect();
        out.book.named.push(Named { attrs, look: keep(make(xf, None)) });
    }
    for (i, xf) in xfs.kids("xf").enumerate() {
        let l = make(xf, xf.attr("xfId").and_then(|id| names.get(id.trim())).cloned());
        let (mut fmt, custom) = (l.fmt, l.custom.clone());
        if i == 0 {
            out.book.normal = keep(l);
            fmt.look = if fmt.is_plain() { 0 } else { out.book.normal };
        } else if says_more(&l, made(&CellFmt { look: 0, ..fmt }, &custom, out.book.normal, &out.book.colors)) {
            fmt.look = keep(l);
        }
        out.cells.push((fmt, custom));
    }
    out
}

/// The one colour that a fill shows as.
fn paint(fill: &Node, colors: &Palette) -> u32 {
    if let Some(g) = fill.child("gradientFill") {
        // A gradient shows as the colour in its middle.
        let stops: Vec<u32> = g.kids("stop").filter_map(|s| s.child("color")).map(|c| colors.color(c)).collect();
        return match (stops.first(), stops.last()) {
            (Some(a), Some(b)) => crate::xls_look::blend(2, *a, *b),
            _ => 0,
        };
    }
    let p = fill.child("patternFill");
    let color = |name: &str| p.and_then(|p| p.child(name)).map_or(0, |c| colors.color(c));
    let kind = crate::xls_look::pattern_kind(p.and_then(|p| p.attr("patternType")).unwrap_or("none"));
    crate::xls_look::blend(kind, color("fgColor"), color("bgColor"))
}

// -------------------------------------------------------------------- writing

/// The parts of a format as the styles part has them.
#[derive(PartialEq, Debug)]
struct Parts {
    font: String,
    fill: String,
    border: String,
    /// The number of a usual number format, or the text of another one.
    num: Result<i32, String>,
    /// The attributes and the content of the format.
    attrs: String,
    inside: String,
    style: Option<String>,
}

/// The colours of `n` as they are, for a workbook where the colour numbers mean something else.
fn fixed_colors(n: &mut Node, colors: &Palette) {
    if n.attr("theme").is_some() || n.attr("indexed").is_some() && n.attr("indexed").and_then(|i| i.parse::<u32>().ok()).is_some_and(|i| i < 64) {
        let c = colors.color(n);
        n.attrs.retain(|(k, _)| !matches!(k.as_str(), "theme" | "indexed" | "tint"));
        n.set_attr("rgb", Some(&format!("{c:08X}")));
    }
    n.children.iter_mut().for_each(|c| fixed_colors(c, colors));
}

const FONT_ORDER: [&str; 15] = ["b", "i", "strike", "condense", "extend", "outline", "shadow", "u", "vertAlign", "sz", "color", "name", "family", "charset", "scheme"];

fn put(n: &mut Node, order: &[&str], new: Node) {
    n.children.retain(|c| c.name != new.name);
    let rank = |s: &str| order.iter().position(|o| *o == s).unwrap_or(order.len());
    let at = n.children.iter().position(|c| rank(&c.name) > rank(&new.name)).unwrap_or(n.children.len());
    n.children.insert(at, new);
}

fn usual_font() -> Node {
    let mut f = Node::new("font", &[]);
    f.children = vec![Node::new("sz", &[("val", "11")]), Node::new("name", &[("val", "Calibri")])];
    f
}

fn half_points(z: u16) -> String {
    if z % 2 == 0 { (z / 2).to_string() } else { format!("{}.5", z / 2) }
}

fn attrs_text(attrs: &[(String, String)]) -> String {
    attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect()
}

/// A look with nothing changed.
fn whole(l: &Look) -> Parts {
    parts(&l.fmt, &l.custom, Some(l), None, &l.colors)
}

/// Whether the look has something that `plain`, made from the format alone, does not have.
fn says_more(l: &Look, mut plain: Parts) -> bool {
    let mut p = whole(l);
    // Which parts count over the cell style: in a cell all of them do.
    p.attrs = attrs_text(&l.attrs.iter().filter(|a| !a.0.starts_with("apply") && !matches!(a.1.as_str(), "0" | "false")).cloned().collect::<Vec<_>>());
    plain.attrs.clear();
    p != plain
}

fn made(f: &CellFmt, custom: &Option<String>, normal: u32, colors: &Palette) -> Parts {
    parts(f, custom, look(f.look).as_deref(), look(normal).as_deref(), colors)
}

/// The parts of `f`. What it says the same as `own`, its look, or without one as the normal cell, is written as the file had it.
fn parts(f: &CellFmt, custom: &Option<String>, own: Option<&Look>, normal: Option<&Look>, colors: &Palette) -> Parts {
    let start = own.or(normal);
    let was = own.map(|l| l.fmt).unwrap_or_default();
    let was_custom = own.and_then(|l| l.custom.clone());
    let fixed = |mut n: Node, l: Option<&Look>| {
        if let Some(l) = l.filter(|l| *l.colors != *colors) {
            fixed_colors(&mut n, &l.colors);
        }
        n
    };
    let usual = normal.map_or_else(usual_font, |l| fixed(l.font.clone(), normal));
    let mut font = start.map_or_else(usual_font, |l| fixed(l.font.clone(), start));
    for (tag, now, then) in [("b", f.bold, was.bold), ("i", f.italic, was.italic), ("u", f.underline, was.underline)] {
        if now && !then {
            put(&mut font, &FONT_ORDER, Node::new(tag, &[]));
        } else if then && !now {
            font.children.retain(|c| c.name != tag);
        }
    }
    let usual_part = |font: &mut Node, tag: &str| match usual.child(tag) {
        Some(n) => put(font, &FONT_ORDER, n.clone()),
        None => font.children.retain(|c| c.name != tag),
    };
    if f.size != was.size {
        match f.size {
            0 => usual_part(&mut font, "sz"),
            z => put(&mut font, &FONT_ORDER, Node::new("sz", &[("val", &half_points(z))])),
        }
    }
    if f.color != was.color {
        match f.color {
            0 => usual_part(&mut font, "color"),
            c => put(&mut font, &FONT_ORDER, Node::new("color", &[("rgb", &format!("{c:08X}"))])),
        }
    }
    let fill = match start.filter(|_| f.fill == was.fill) {
        Some(l) => fixed(l.fill.clone(), start),
        None => {
            let mut p = Node::new("patternFill", &[("patternType", if f.fill == 0 { "none" } else { "solid" })]);
            if f.fill != 0 {
                p.children = vec![Node::new("fgColor", &[("rgb", &format!("{:08X}", f.fill))]), Node::new("bgColor", &[("indexed", "64")])];
            }
            let mut n = Node::new("fill", &[]);
            n.children.push(p);
            n
        }
    };
    let mut border = start.map_or_else(|| Node::new("border", &[]), |l| fixed(l.border.clone(), start));
    const SIDES: [&str; 5] = ["left", "right", "top", "bottom", "diagonal"];
    for (i, name) in SIDES.iter().enumerate() {
        let now = f.border.get(i).copied();
        if border.child(name).is_none() || now.is_some_and(|b| b != was.border[i]) {
            let other = ["start", "end"].get(i).copied().unwrap_or_default();
            if now == was.border.get(i).copied() && border.child(other).is_some() {
                continue;
            }
            border.children.retain(|c| c.name != other);
            let mut n = Node::new(name, &[]);
            if let Some((b, style)) = now.and_then(|b| Some((b, crate::xlsx::border_style_name(b.style)?))) {
                n.set_attr("style", Some(style));
                if b.color != 0 {
                    n.children.push(Node::new("color", &[("rgb", &format!("{:08X}", b.color))]));
                }
            }
            put(&mut border, &["start", "end", "left", "right", "top", "bottom", "diagonal", "vertical", "horizontal"], n);
        }
    }
    let same_num = f.num == was.num && *custom == was_custom;
    let num = match start.filter(|_| same_num) {
        // A file may give a number of Excel (below 164) a text of its own.
        Some(Look { num: (_, Some(code)), .. }) => Err(code.clone()),
        Some(l) => Ok(l.num.0),
        None => match f.num {
            0 => Ok(0),
            1 => Ok(2),
            2 => Ok(9),
            3 => Ok(3),
            4 => Ok(4),
            5 => Ok(14),
            10 => Ok(13),
            11 => Ok(11),
            12 => Ok(49),
            13 => Ok(10),
            14 => Ok(44),
            6..=9 | 15 => crate::numfmt::code_text(f.num).map_or(Ok(0), |t| Err(t.to_string())),
            16 => Err(custom.as_deref().map_or_else(|| "General".to_string(), crate::xlsx::excel_code)),
            _ => Ok(0),
        },
    };
    let mut attrs = start.map(|l| l.attrs.clone()).unwrap_or_default();
    let mut set = |k: &str| match attrs.iter_mut().find(|a| a.0 == k) {
        Some(a) => a.1 = "1".into(),
        None => attrs.push((k.into(), "1".into())),
    };
    let edges = f.align != was.align || f.valign != was.valign || f.wrap != was.wrap || f.shrink != was.shrink || f.rotation != was.rotation;
    let fresh = start.is_none();
    for (k, changed) in [
        ("applyNumberFormat", !same_num),
        ("applyFont", (f.bold, f.italic, f.underline, f.color, f.size) != (was.bold, was.italic, was.underline, was.color, was.size)),
        ("applyFill", f.fill != was.fill),
        ("applyBorder", f.border != was.border),
    ] {
        if changed || fresh {
            set(k);
        }
    }
    if edges {
        set("applyAlignment");
    }
    if f.unlocked != was.unlocked {
        set("applyProtection");
    }
    let mut alignment = start.and_then(|l| l.alignment.clone());
    if edges {
        let a = alignment.get_or_insert_with(|| Node::new("alignment", &[]));
        if f.align != was.align {
            a.set_attr("horizontal", [None, Some("left"), Some("center"), Some("right")][(f.align as usize).min(3)]);
            if matches!(f.align, 0 | 2) {
                a.set_attr("indent", None);
            }
        }
        if f.valign != was.valign {
            a.set_attr("vertical", [None, Some("top"), Some("center"), Some("bottom")][(f.valign as usize).min(3)]);
        }
        if f.wrap != was.wrap {
            a.set_attr("wrapText", f.wrap.then_some("1"));
        }
        if f.shrink != was.shrink {
            a.set_attr("shrinkToFit", f.shrink.then_some("1"));
        }
        if f.rotation != was.rotation {
            // Excel: 0..90 counter-clockwise, 91..180 for -1..-90 degrees, 255 for letters one over the other.
            let v = if f.rotation >= 0 { f.rotation as i32 } else { 90 - f.rotation as i32 };
            a.set_attr("textRotation", (v != 0).then(|| v.to_string()).as_deref());
        }
    }
    let mut protection = start.and_then(|l| l.protection.clone());
    if f.unlocked != was.unlocked {
        protection.get_or_insert_with(|| Node::new("protection", &[])).set_attr("locked", Some(if f.unlocked { "0" } else { "1" }));
    }
    let inside = alignment.iter().chain(&protection).filter(|n| !n.attrs.is_empty()).map(xml).collect();
    Parts { font: xml(&font), fill: xml(&fill), border: xml(&border), num, attrs: attrs_text(&attrs), inside, style: start.and_then(|l| l.style.clone()) }
}

#[derive(Default)]
struct List {
    items: Vec<String>,
    at: HashMap<String, usize>,
}

impl List {
    fn id(&mut self, s: String) -> usize {
        if let Some(i) = self.at.get(&s) {
            return *i;
        }
        self.items.push(s.clone());
        self.at.insert(s, self.items.len() - 1);
        self.items.len() - 1
    }
}

/// A cell format, its number-format text (when the code is 16), and whether the cell has a text that looks like a number.
pub(crate) type Key = (CellFmt, Option<String>, bool);

/// Makes the styles part of a workbook.
pub(crate) struct Writer {
    book: BookLooks,
    fonts: List,
    fills: List,
    borders: List,
    nums: List,
    xfs: List,
    by_key: HashMap<Key, usize>,
    /// Name, format and attributes of each cell style.
    named: Vec<(String, String, String)>,
}

impl Writer {
    pub fn new(book: Option<&BookLooks>) -> Writer {
        let mut w = Writer {
            book: book.cloned().unwrap_or_default(),
            fonts: List::default(),
            fills: List::default(),
            borders: List::default(),
            nums: List::default(),
            xfs: List::default(),
            by_key: HashMap::new(),
            named: Vec::new(),
        };
        for t in ["none", "gray125"] {
            w.fills.id(format!("<fill><patternFill patternType=\"{t}\"/></fill>"));
        }
        w.by_key.insert((CellFmt::default(), None, false), 0);
        w.by_key.insert((CellFmt::default(), None, true), 0);
        // The normal cell comes first, and its style before the others.
        let normal = look(w.book.normal);
        let p = match &normal {
            Some(l) => parts(&l.fmt, &l.custom, Some(l), None, &w.book.colors),
            None => made(&CellFmt::default(), &None, 0, &w.book.colors),
        };
        let mut named = w.book.named.clone();
        if named.is_empty() {
            named.push(Named { attrs: vec![("name".into(), "Normal".into()), ("builtinId".into(), "0".into())], look: 0 });
        }
        let is_normal = |n: &Named| n.attrs.iter().any(|a| a.0 == "builtinId" && a.1 == "0");
        named.sort_by_key(|n| !is_normal(n));
        // The font of the normal style is the first one.
        w.fonts.id(p.font.clone());
        w.borders.id(p.border.clone());
        for n in named {
            let q = match look(n.look) {
                Some(l) => parts(&l.fmt, &l.custom, Some(&l), None, &w.book.colors),
                None => Parts { attrs: String::new(), inside: String::new(), num: Ok(0), style: None, font: p.font.clone(), fill: "<fill><patternFill patternType=\"none\"/></fill>".into(), border: p.border.clone() },
            };
            let name = n.attrs.iter().find(|a| a.0 == "name").map(|a| a.1.clone()).unwrap_or_default();
            let xf = w.xf(q, None);
            w.named.push((name, xf, attrs_text(&n.attrs)));
        }
        let first = w.xf_with_style(p);
        w.xfs.id(first);
        w
    }

    fn xf(&mut self, p: Parts, style: Option<usize>) -> String {
        let num = match p.num {
            Ok(id) => id as usize,
            Err(code) => 164 + self.nums.id(code),
        };
        let (font, fill, border) = (self.fonts.id(p.font), self.fills.id(p.fill), self.borders.id(p.border));
        let style = style.map(|s| format!(" xfId=\"{s}\"")).unwrap_or_default();
        format!("<xf numFmtId=\"{num}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\"{style}{}{}", p.attrs, if p.inside.is_empty() { "/>".to_string() } else { format!(">{}</xf>", p.inside) })
    }

    fn xf_with_style(&mut self, p: Parts) -> String {
        let style = p.style.as_ref().and_then(|s| self.named.iter().position(|n| n.0 == *s)).unwrap_or(0);
        self.xf(p, Some(style))
    }

    /// The number of the format for a cell; `add` was called with it before.
    pub fn get(&self, key: &Key) -> usize {
        self.by_key.get(key).copied().unwrap_or(0)
    }

    pub fn add(&mut self, key: Key) -> usize {
        if let Some(i) = self.by_key.get(&key) {
            return *i;
        }
        let mut p = made(&key.0, &key.1, self.book.normal, &self.book.colors);
        if !key.2 {
            // The mark of a text that looks like a number does not fit a cell that has something else now.
            p.attrs = p.attrs.replace(" quotePrefix=\"1\"", "");
        }
        let xf = self.xf_with_style(p);
        let i = self.xfs.id(xf);
        self.by_key.insert(key, i);
        i
    }

    /// The styles part. `dxfs` and `tables` are its lists of differential formats and of table styles.
    pub fn text(&self, dxfs: &str, tables: &str) -> String {
        let list = |tag: &str, l: &List| format!("<{tag} count=\"{}\">{}</{tag}>", l.items.len(), l.items.concat());
        let mut s = String::from("<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">");
        if !self.nums.items.is_empty() {
            s += &format!("<numFmts count=\"{}\">", self.nums.items.len());
            for (i, t) in self.nums.items.iter().enumerate() {
                s += &format!("<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, esc(t));
            }
            s += "</numFmts>";
        }
        s += &list("fonts", &self.fonts);
        s += &list("fills", &self.fills);
        s += &list("borders", &self.borders);
        let (mut style_xfs, mut names) = (String::new(), String::new());
        for (i, (_, xf, attrs)) in self.named.iter().enumerate() {
            style_xfs += xf;
            names += &format!("<cellStyle{attrs} xfId=\"{i}\"/>");
        }
        let n = self.named.len();
        s += &format!("<cellStyleXfs count=\"{n}\">{style_xfs}</cellStyleXfs>");
        s += &list("cellXfs", &self.xfs);
        s += &format!("<cellStyles count=\"{n}\">{names}</cellStyles>{dxfs}{tables}");
        if let Some(c) = &self.book.color_list {
            s += &xml(c);
        }
        s + "</styleSheet>"
    }
}
