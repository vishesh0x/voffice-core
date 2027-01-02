//! Shape look: fill, outline, shadow and flips, read from and written to DrawingML (`p:spPr`, `p:bgPr`) and
//! ODF (`style:graphic-properties`, `draw:gradient`, `draw:stroke-dash`, `draw:marker`).
//!
//! Colours are ARGB. DrawingML lengths are EMU (12700 per point), angles 60000ths of a degree, percentages 1000ths.

use super::theme::{self, hex6, parse_hex, ColorScheme};
use crate::xml::{esc, parse, Node};
use quick_xml::events::Event;
use quick_xml::Reader;

/// How a shape or background is filled.
#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    /// No fill (transparent).
    None,
    /// One colour.
    Solid(u32),
    /// Linear gradient; `angle_deg` clockwise from left-to-right, stops at positions 0..1.
    Linear { angle_deg: f32, stops: Vec<(f32, u32)> },
    /// Radial gradient from its centre (position 0) to the farthest corner (position 1); `center` is a share of the width
    /// and of the height.
    Radial { stops: Vec<(f32, u32)>, center: (f32, f32) },
    /// Picture from the relationship `rel_id`, tiled or stretched.
    Picture { rel_id: String, tile: bool },
}

/// Line dash pattern (DrawingML prstDash solid, sysDot, dash, lgDash, dashDot, lgDashDot, lgDashDotDot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dot,
    Dash,
    LongDash,
    DashDot,
    LongDashDot,
    LongDashDotDot,
}

/// Every dash pattern, in declaration order.
pub const DASHES: [Dash; 7] =
    [Dash::Solid, Dash::Dot, Dash::Dash, Dash::LongDash, Dash::DashDot, Dash::LongDashDot, Dash::LongDashDotDot];

/// A shape outline.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Line colour; `None` = no line.
    pub color: Option<u32>,
    /// Width in points.
    pub width_pt: f32,
    /// Dash pattern.
    pub dash: Dash,
    /// Line start end: 0 none, 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 arrow.
    pub head: u8,
    /// Line end, same codes as `head`.
    pub tail: u8,
}

impl Default for Line {
    fn default() -> Self {
        Line { color: Some(0xFF00_0000), width_pt: 0.75, dash: Dash::Solid, head: 0, tail: 0 }
    }
}

/// An outer shadow.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    /// Shadow colour, alpha included.
    pub color: u32,
    /// Blur radius in points.
    pub blur_pt: f32,
    /// Distance from the shape in points.
    pub dist_pt: f32,
    /// Direction in degrees, clockwise from the positive x axis.
    pub dir_deg: f32,
    /// Its size as a share of the shape, across and down (1: the same size).
    pub scale: [f32; 2],
    /// The point of the shape that it grows from, as shares of the box (0.5, 1 is the middle of the lower side).
    pub from: [f32; 2],
}

impl Default for Shadow {
    fn default() -> Self {
        Shadow { color: 0xFF00_0000, blur_pt: 0.0, dist_pt: 0.0, dir_deg: 0.0, scale: [1.0, 1.0], from: [0.5, 0.5] }
    }
}

const SIDES: [(&str, [f32; 2]); 9] = [
    ("tl", [0.0, 0.0]), ("t", [0.5, 0.0]), ("tr", [1.0, 0.0]), ("l", [0.0, 0.5]), ("ctr", [0.5, 0.5]), ("r", [1.0, 0.5]), ("bl", [0.0, 1.0]), ("b", [0.5, 1.0]), ("br", [1.0, 1.0]),
];

/// Looks of a shape beside its shadow. They come from a file, and a change of the look of a shape leaves them as they are.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Effects {
    /// Light around it: the colour with its alpha, and how far it goes, in points.
    pub glow: Option<(u32, f32)>,
    /// How far from its edge it starts to go clear, in points (0: it does not).
    pub soft: f32,
    /// A shadow that lies in the shape, along its edge.
    pub inner: Option<Shadow>,
    pub mirror: Option<Mirror>,
}

/// The picture of a shape on a shining floor under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mirror {
    /// From the lower edge of the shape to it, in points.
    pub dist_pt: f32,
    pub blur_pt: f32,
    /// How strong it is (0 to 1), from the share `at[0]` of the height of the shape, and how strong at the share `at[1]`.
    pub strong: [f32; 2],
    pub at: [f32; 2],
}

/// The look of one shape. `None` fields are left as they are (theme or existing XML).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapeStyle {
    /// Fill; `None` = leave as is / theme.
    pub fill: Option<Fill>,
    /// Outline; `None` = leave as is / theme.
    pub line: Option<Line>,
    /// Outer shadow; `None` = no outer shadow (an existing one is removed, other effects are kept).
    pub shadow: Option<Shadow>,
    /// Mirrored left to right.
    pub flip_h: bool,
    /// Mirrored top to bottom.
    pub flip_v: bool,
    pub effects: Option<Box<Effects>>,
}

const END_TYPES: [&str; 6] = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];

fn emu(pt: f32) -> i64 {
    (pt as f64 * 12700.0).round() as i64
}

fn pct(f: f32) -> i64 {
    (f as f64 * 100_000.0).round() as i64
}

/// A number with at most `dp` decimals and no trailing zeros.
fn num(v: f64, dp: usize) -> String {
    let s = format!("{v:.dp$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// `a:srgbClr` for a colour, with an `a:alpha` child when it is not opaque.
pub fn color_xml(c: u32) -> String {
    let a = c >> 24;
    if a == 255 {
        format!(r#"<a:srgbClr val="{}"/>"#, hex6(c))
    } else {
        format!(r#"<a:srgbClr val="{}"><a:alpha val="{}"/></a:srgbClr>"#, hex6(c), (a as f64 * 100_000.0 / 255.0).round() as i64)
    }
}

fn stops_xml(stops: &[(f32, u32)]) -> String {
    let gs: String = stops.iter().map(|(p, c)| format!(r#"<a:gs pos="{}">{}</a:gs>"#, pct(p.clamp(0.0, 1.0)), color_xml(*c))).collect();
    format!("<a:gsLst>{gs}</a:gsLst>")
}

/// DrawingML fill element: `a:noFill`, `a:solidFill`, `a:gradFill` or `a:blipFill`.
pub fn fill_xml(f: &Fill) -> String {
    match f {
        Fill::None => "<a:noFill/>".into(),
        Fill::Solid(c) => format!("<a:solidFill>{}</a:solidFill>", color_xml(*c)),
        Fill::Linear { angle_deg, stops } => {
            let ang = ((*angle_deg as f64 * 60000.0).round() as i64).rem_euclid(21_600_000);
            format!(r#"<a:gradFill rotWithShape="1">{}<a:lin ang="{ang}" scaled="0"/></a:gradFill>"#, stops_xml(stops))
        }
        Fill::Radial { stops, center: (x, y) } => format!(
            r#"<a:gradFill rotWithShape="1">{}<a:path path="circle"><a:fillToRect l="{}" t="{}" r="{}" b="{}"/></a:path></a:gradFill>"#,
            stops_xml(stops),
            pct(*x),
            pct(*y),
            pct(1.0 - x),
            pct(1.0 - y)
        ),
        Fill::Picture { rel_id, tile } => {
            let mode = if *tile {
                r#"<a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/>"#
            } else {
                "<a:stretch><a:fillRect/></a:stretch>"
            };
            format!(r#"<a:blipFill rotWithShape="1"><a:blip r:embed="{}"/>{mode}</a:blipFill>"#, esc(rel_id))
        }
    }
}

fn dash_name(d: Dash) -> &'static str {
    match d {
        Dash::Solid => "solid",
        Dash::Dot => "sysDot",
        Dash::Dash => "dash",
        Dash::LongDash => "lgDash",
        Dash::DashDot => "dashDot",
        Dash::LongDashDot => "lgDashDot",
        Dash::LongDashDotDot => "lgDashDotDot",
    }
}

fn dash_from(name: &str) -> Dash {
    match name {
        "sysDot" | "dot" => Dash::Dot,
        "dash" | "sysDash" => Dash::Dash,
        "lgDash" => Dash::LongDash,
        "dashDot" | "sysDashDot" => Dash::DashDot,
        "lgDashDot" => Dash::LongDashDot,
        "lgDashDotDot" | "sysDashDotDot" => Dash::LongDashDotDot,
        _ => Dash::Solid,
    }
}

/// DrawingML `a:ln` for an outline.
pub fn line_xml(l: &Line) -> String {
    let fill = match l.color {
        Some(c) => format!("<a:solidFill>{}</a:solidFill>", color_xml(c)),
        None => "<a:noFill/>".into(),
    };
    let end = |tag: &str, k: u8| match END_TYPES.get(k as usize) {
        Some(t) if k > 0 => format!(r#"<a:{tag} type="{t}"/>"#),
        _ => String::new(),
    };
    format!(
        r#"<a:ln w="{}">{fill}<a:prstDash val="{}"/>{}{}</a:ln>"#,
        emu(l.width_pt.max(0.0)),
        dash_name(l.dash),
        end("headEnd", l.head),
        end("tailEnd", l.tail)
    )
}

/// DrawingML `a:effectLst` with an outer shadow, or an empty `<a:effectLst/>` for `None`.
pub fn shadow_xml(s: Option<&Shadow>) -> String {
    match s {
        None => "<a:effectLst/>".into(),
        Some(s) => format!(
            r#"<a:effectLst><a:outerShdw blurRad="{}" dist="{}" dir="{}"{} algn="{}" rotWithShape="0">{}</a:outerShdw></a:effectLst>"#,
            emu(s.blur_pt.max(0.0)),
            emu(s.dist_pt.max(0.0)),
            ((s.dir_deg as f64 * 60000.0).round() as i64).rem_euclid(21_600_000),
            [("sx", s.scale[0]), ("sy", s.scale[1])].iter().filter(|v| v.1 != 1.0 && v.1.is_finite()).map(|(n, v)| format!(" {n}=\"{}\"", (v * 100_000.0).round() as i32)).collect::<String>(),
            SIDES.iter().find(|a| a.1 == s.from).map_or("ctr", |a| a.0),
            color_xml(s.color)
        ),
    }
}

/// Slide background element: `<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>`.
pub fn bg_xml(f: &Fill) -> String {
    format!("<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>", fill_xml(f))
}

// ---- spPr surgery -------------------------------------------------------------------------------------------

/// Schema rank of an `spPr` child (by local name); unknown children rank `None`.
fn rank(local: &str) -> Option<u8> {
    Some(match local {
        "xfrm" => 0,
        "custGeom" | "prstGeom" => 1,
        "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill" => 2,
        "ln" => 3,
        "effectLst" | "effectDag" => 4,
        "scene3d" => 5,
        "sp3d" => 6,
        "extLst" => 7,
        _ => return None,
    })
}

fn local_of(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The top-level children of a fragment: (local name, start, end), plus the content range.
fn children_of(s: &str, whole: bool) -> Option<(usize, usize, Vec<(String, usize, usize)>)> {
    let mut r = Reader::from_str(s);
    let kid_depth = if whole { 1 } else { 0 };
    let (mut depth, mut pos) = (0usize, 0usize);
    let (mut content, mut kids, mut cur) = ((0usize, s.len()), Vec::new(), None);
    loop {
        let ev = r.read_event().ok()?;
        let end = r.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                if depth == kid_depth {
                    cur = Some((local_of(e.name().as_ref()).to_string(), pos));
                }
                depth += 1;
                if whole && depth == 1 {
                    content.0 = end;
                }
            }
            Event::Empty(e) if depth == kid_depth => {
                kids.push((local_of(e.name().as_ref()).to_string(), pos, end))
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == kid_depth {
                    let (n, st) = cur.take()?;
                    kids.push((n, st, end));
                }
                if whole && depth == 0 {
                    content.1 = pos;
                }
            }
            Event::Eof => break,
            _ => {}
        }
        pos = end;
    }
    Some((content.0, content.1, kids))
}

/// Name of the first element of `s` when it is an `*:spPr` element.
fn sppr_root(s: &str) -> Option<&str> {
    let t = s.trim_start();
    let t = if t.starts_with("<?") { t[t.find("?>")? + 2..].trim_start() } else { t };
    let name = t.strip_prefix('<')?;
    let name = &name[..name.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?];
    (local_of(name) == "spPr").then_some(name)
}

/// Sets (`Some`) or removes (`None`) an attribute in a start tag.
fn set_attr(tag: &str, name: &str, val: Option<&str>) -> String {
    let mut t = tag.to_string();
    for q in ['"', '\''] {
        let key = format!(" {name}={q}");
        if let Some(i) = t.find(&key) {
            if let Some(j) = t[i + key.len()..].find(q) {
                t.replace_range(i..i + key.len() + j + 1, "");
            }
        }
    }
    if let Some(v) = val {
        let at = if t.ends_with("/>") { t.len() - 2 } else { t.len() - 1 };
        t.insert_str(at, &format!(r#" {name}="{v}""#));
    }
    t
}

/// Returns `sp_pr_xml` (the whole `p:spPr` element or just its content) with the fill, `a:ln` and `a:effectLst`
/// replaced or inserted in schema order and the `a:xfrm` flipH / flipV set or removed. Other bytes are kept.
/// A `None` fill or line is left as is; a `None` shadow removes an existing outer shadow only.
pub fn apply_sppr(sp_pr_xml: &str, style: &ShapeStyle) -> String {
    let mut src = sp_pr_xml.to_string();
    let whole = sppr_root(&src).map(str::to_string);
    if let Some(name) = &whole {
        // Expand a self-closing <p:spPr/>.
        let start = src.find(&format!("<{name}")).unwrap_or(0);
        if let Some(gt) = src[start..].find('>').map(|g| g + start) {
            if src.as_bytes()[gt - 1] == b'/' {
                src.replace_range(gt - 1..gt + 1, &format!("></{name}>"));
            }
        }
    }
    let Some((_, c1, kids)) = children_of(&src, whole.is_some()) else { return sp_pr_xml.to_string() };
    let insert_at = |r: u8| kids.iter().find(|k| rank(&k.0).is_some_and(|x| x > r)).map_or(c1, |k| k.1);
    let find = |r: u8| kids.iter().find(|k| rank(&k.0) == Some(r));
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut put = |r: u8, xml: String| match find(r) {
        Some(k) => edits.push((k.1, k.2, xml)),
        None => edits.push((insert_at(r), insert_at(r), xml)),
    };
    if let Some(f) = &style.fill {
        put(2, fill_xml(f));
    }
    if let Some(l) = &style.line {
        put(3, line_xml(l));
    }
    match &style.shadow {
        Some(s) => put(4, shadow_xml(Some(s))),
        None => {
            if let Some(k) = find(4) {
                if src[k.1..k.2].contains("outerShdw") {
                    let empty = parse(&src.as_bytes()[k.1..k.2]).ok().and_then(|n| {
                        let rest: Vec<_> = n.children.iter().filter(|c| local_of(&c.name) != "outerShdw").collect();
                        rest.is_empty().then(|| "<a:effectLst/>".to_string())
                    });
                    // Keep other effects: cut just the outerShdw element out.
                    let text = empty.unwrap_or_else(|| cut_element(&src[k.1..k.2], "outerShdw"));
                    edits.push((k.1, k.2, text));
                }
            }
        }
    }
    let (h, v) = (style.flip_h.then_some("1"), style.flip_v.then_some("1"));
    match find(0) {
        Some(k) => {
            let gt = src[k.1..].find('>').map_or(k.2, |g| k.1 + g + 1);
            let tag = set_attr(&set_attr(&src[k.1..gt], "flipH", h), "flipV", v);
            edits.push((k.1, gt, tag));
        }
        None if h.is_some() || v.is_some() => {
            let tag = set_attr(&set_attr("<a:xfrm/>", "flipH", h), "flipV", v);
            edits.push((insert_at(0), insert_at(0), tag));
        }
        None => {}
    }
    // Apply from the back; at one spot a replacement goes first, then the inserts before it in schema order.
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = src;
    let mut i = 0;
    while i < edits.len() {
        // Group inserts at the same position so they land in push order.
        let mut j = i;
        while j + 1 < edits.len() && edits[j + 1].0 == edits[i].0 && edits[j + 1].1 == edits[i].1 {
            j += 1;
        }
        let mut group: Vec<_> = edits[i..=j].to_vec();
        group.sort_by_key(|e| rank_of_xml(&e.2));
        let text: String = group.iter().map(|e| e.2.as_str()).collect();
        out.replace_range(edits[i].0..edits[i].1, &text);
        i = j + 1;
    }
    out
}

fn rank_of_xml(xml: &str) -> u8 {
    let name = xml.trim_start_matches('<');
    let name = &name[..name.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(name.len())];
    rank(local_of(name)).unwrap_or(9)
}

/// Removes the first `*:{local}` element (with its content) from an XML fragment.
fn cut_element(s: &str, local: &str) -> String {
    let Some((_, _, kids)) = children_of(s, true) else { return s.to_string() };
    match kids.iter().find(|k| k.0 == local) {
        Some(k) => format!("{}{}", &s[..k.1], &s[k.2..]),
        None => s.to_string(),
    }
}

// ---- DrawingML readers --------------------------------------------------------------------------------------

fn lname(n: &Node) -> &str {
    local_of(&n.name)
}

fn kid<'a>(n: &'a Node, local: &str) -> Option<&'a Node> {
    n.children.iter().find(|c| lname(c) == local)
}

fn int(n: &Node, a: &str) -> Option<i64> {
    let v = n.attr(a)?.trim();
    // A file of the strict kind writes "60%" for 60000.
    v.parse().ok().or_else(|| v.strip_suffix('%')?.trim().parse::<f64>().ok().filter(|p| p.abs() < 1e6).map(|p| (p * 1000.0).round() as i64))
}

/// Reads a DrawingML colour: a colour element (srgbClr, schemeClr, sysClr, prstClr, scrgbClr) or a node holding
/// one (solidFill, gs, outerShdw ...), with its lumMod / lumOff / tint / shade / alpha children applied in order.
pub fn color_of(node: &Node, scheme: &ColorScheme) -> Option<u32> {
    let is_clr = |n: &Node| matches!(lname(n), "srgbClr" | "schemeClr" | "sysClr" | "prstClr" | "scrgbClr" | "hslClr");
    let c = if is_clr(node) { node } else { node.children.iter().find(|c| is_clr(c))? };
    let mut v = match lname(c) {
        "srgbClr" => parse_hex(c.attr("val")?)?,
        "schemeClr" => theme::resolve(scheme, c.attr("val")?)?,
        "sysClr" => c.attr("lastClr").and_then(parse_hex).unwrap_or(if c.attr("val") == Some("window") { 0xFFFF_FFFF } else { 0xFF00_0000 }),
        "prstClr" => theme::named(c.attr("val")?)?,
        "scrgbClr" => {
            let ch = |a: &str| ((int(c, a).unwrap_or(0) as f64 / 100_000.0).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u32;
            0xFF00_0000 | ch("r") << 16 | ch("g") << 8 | ch("b")
        }
        _ => {
            let (h, s, l) = (int(c, "hue")? as f64 / 60000.0, int(c, "sat")? as f64 / 100_000.0, int(c, "lum")? as f64 / 100_000.0);
            theme::from_hsl(h, s, l, 255)
        }
    };
    for m in &c.children {
        v = theme::change(v, lname(m), int(m, "val").map(|x| x as i32));
    }
    Some(v)
}

fn office() -> ColorScheme {
    theme::builtin().swap_remove(0).colors
}

/// Reads a fill: `node` is a fill element or a node holding one (`p:spPr`, `p:bgPr`). Scheme colours use the
/// Office scheme; see [`fill_with`]. `None` when there is no fill element (or a group fill).
pub fn fill_from(node: &Node) -> Option<Fill> {
    fill_with(node, &office())
}

/// Like [`fill_from`], resolving scheme colours with `scheme`.
pub fn fill_with(node: &Node, scheme: &ColorScheme) -> Option<Fill> {
    let is_fill = |n: &Node| rank(lname(n)) == Some(2);
    let f = if is_fill(node) { node } else { node.children.iter().find(|c| is_fill(c))? };
    Some(match lname(f) {
        "noFill" => Fill::None,
        "solidFill" => Fill::Solid(color_of(f, scheme)?),
        "pattFill" => Fill::Solid(kid(f, "fgClr").and_then(|c| color_of(c, scheme)).unwrap_or(0xFF00_0000)),
        "gradFill" => {
            let mut stops: Vec<(f32, u32)> = kid(f, "gsLst")
                .map(|l| l.children.iter().filter_map(|g| Some((int(g, "pos")? as f32 / 100_000.0, color_of(g, scheme)?))).collect())
                .unwrap_or_default();
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some(p) = kid(f, "path") {
                let r = kid(p, "fillToRect");
                let v = |a: &str| r.and_then(|r| int(r, a)).unwrap_or(0) as f32 / 100_000.0;
                let c = |a: f32, b: f32| ((a + 1.0 - b) / 2.0).clamp(0.0, 1.0);
                let center = if r.is_some() { (c(v("l"), v("r")), c(v("t"), v("b"))) } else { (0.5, 0.5) };
                Fill::Radial { stops, center }
            } else {
                let angle_deg = kid(f, "lin").and_then(|l| int(l, "ang")).unwrap_or(0) as f32 / 60000.0;
                Fill::Linear { angle_deg, stops }
            }
        }
        "blipFill" => Fill::Picture {
            rel_id: kid(f, "blip").and_then(|b| b.attr_local("embed")).unwrap_or("").to_string(),
            tile: kid(f, "tile").is_some(),
        },
        _ => return None,
    })
}

/// Reads an outline (`a:ln`, or the line of a table cell).
pub fn line_of(ln: &Node, scheme: &ColorScheme) -> Line {
    let color = match fill_with(ln, scheme) {
        Some(Fill::None) => None,
        Some(Fill::Solid(c)) => Some(c),
        Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => Some(stops.first().map_or(0xFF00_0000, |s| s.1)),
        _ => Some(0xFF00_0000),
    };
    let end = |tag: &str| {
        kid(ln, tag).and_then(|e| e.attr("type")).and_then(|t| END_TYPES.iter().position(|x| *x == t)).unwrap_or(0) as u8
    };
    Line {
        color,
        width_pt: int(ln, "w").map_or(0.75, |w| w as f32 / 12700.0),
        dash: kid(ln, "prstDash").and_then(|d| d.attr("val")).map_or(Dash::Solid, dash_from),
        head: end("headEnd"),
        tail: end("tailEnd"),
    }
}

/// Reads a shape's look from its `p:spPr` (whole element, its content, or a shape holding one). Scheme colours
/// use the Office scheme; see [`style_from_sppr_with`].
pub fn style_from_sppr(xml: &[u8]) -> ShapeStyle {
    style_from_sppr_with(xml, &office())
}

/// Like [`style_from_sppr`], resolving scheme colours with `scheme`.
pub fn style_from_sppr_with(xml: &[u8], scheme: &ColorScheme) -> ShapeStyle {
    let s = String::from_utf8_lossy(xml);
    let root = if sppr_root(&s).is_some() {
        parse(xml).ok()
    } else {
        match parse(xml).ok().and_then(|r| r.all_local("spPr").first().map(|n| (*n).clone())) {
            Some(n) => Some(n),
            None => parse(format!("<p:spPr>{s}</p:spPr>").as_bytes()).ok(),
        }
    };
    let Some(sp) = root else { return ShapeStyle::default() };
    let xfrm = kid(&sp, "xfrm");
    let flag = |a: &str| xfrm.and_then(|x| x.attr(a)).is_some_and(|v| v == "1" || v == "true");
    ShapeStyle {
        fill: fill_with(&sp, scheme),
        line: kid(&sp, "ln").map(|l| line_of(l, scheme)),
        shadow: kid(&sp, "effectLst").and_then(|e| kid(e, "outerShdw")).map(|o| Shadow {
            color: color_of(o, scheme).unwrap_or(0xFF00_0000),
            blur_pt: int(o, "blurRad").unwrap_or(0) as f32 / 12700.0,
            dist_pt: int(o, "dist").unwrap_or(0) as f32 / 12700.0,
            dir_deg: int(o, "dir").unwrap_or(0) as f32 / 60000.0,
            scale: ["sx", "sy"].map(|a| int(o, a).map_or(1.0, |v| (v as f32 / 100_000.0).clamp(-10.0, 10.0))),
            from: SIDES.iter().find(|a| Some(a.0) == o.attr("algn")).map_or([0.5, 1.0], |a| a.1),
        }),
        flip_h: flag("flipH"),
        flip_v: flag("flipV"),
        effects: kid(&sp, "effectLst").and_then(|e| effects_of(e, scheme)),
    }
}

/// What an `a:effectLst` has beside the outer shadow.
fn effects_of(list: &Node, scheme: &ColorScheme) -> Option<Box<Effects>> {
    let pt = |n: &Node, a: &str| (int(n, a).unwrap_or(0) as f32 / 12700.0).clamp(0.0, 2000.0);
    let share = |n: &Node, a: &str, usual: f32| int(n, a).map_or(usual, |v| (v as f32 / 100_000.0).clamp(0.0, 1.0));
    let e = Effects {
        glow: kid(list, "glow").map(|g| (color_of(g, scheme).unwrap_or(0xFF00_0000), pt(g, "rad"))).filter(|g| g.1 > 0.0),
        soft: kid(list, "softEdge").map_or(0.0, |s| pt(s, "rad")),
        inner: kid(list, "innerShdw").map(|o| Shadow { color: color_of(o, scheme).unwrap_or(0xFF00_0000), blur_pt: pt(o, "blurRad"), dist_pt: pt(o, "dist"), dir_deg: int(o, "dir").unwrap_or(0) as f32 / 60000.0, ..Default::default() }),
        mirror: kid(list, "reflection").map(|r| Mirror { dist_pt: pt(r, "dist"), blur_pt: pt(r, "blurRad"), strong: [share(r, "stA", 1.0), share(r, "endA", 0.0)], at: [share(r, "stPos", 0.0), share(r, "endPos", 1.0)] }),
    };
    (e != Effects::default()).then(|| Box::new(e))
}

// ---- ODF ------------------------------------------------------------------------------------------------------

fn odf_color(c: u32) -> String {
    format!("#{}", hex6(c).to_lowercase())
}

fn odf_pct(alpha: u32) -> String {
    format!("{}%", num(alpha as f64 * 100.0 / 255.0, 0))
}

fn cm(pt: f64) -> String {
    format!("{}cm", num(pt * 2.54 / 72.0, 4))
}

/// Parses an ODF length ("0.035cm", "2mm", "1in", "3pt", "4px") into points.
pub fn odf_len_pt(s: &str) -> Option<f32> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let v: f64 = s[..split].parse().ok()?;
    let f = match &s[split..] {
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "in" | "inch" => 72.0,
        "pt" | "" => 1.0,
        "pc" => 12.0,
        "px" => 0.75,
        _ => return None,
    };
    Some((v * f) as f32)
}

fn alpha_from_pct(s: &str) -> Option<u32> {
    let v: f64 = s.trim().trim_end_matches('%').parse().ok()?;
    Some((v.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u32)
}

const DASH_IDS: [&str; 7] = ["Solid", "Dot", "Dash", "LongDash", "DashDot", "LongDashDot", "LongDashDotDot"];
const MARKER_IDS: [&str; 6] = ["None", "Triangle", "Stealth", "Diamond", "Oval", "Arrow"];

/// The `draw:stroke-dash` definition (name, element) for office:styles; `None` for a solid line.
/// Lengths are relative to the line width, like DrawingML presets.
pub fn odf_dash_xml(d: Dash) -> Option<(String, String)> {
    // (dots1 count, dots1 length %, dots2 count, dots2 length %, distance %)
    let (n1, l1, n2, l2, gap) = match d {
        Dash::Solid => return None,
        Dash::Dot => (1, 100, 0, 0, 100),
        Dash::Dash => (1, 400, 0, 0, 300),
        Dash::LongDash => (1, 800, 0, 0, 300),
        Dash::DashDot => (1, 400, 1, 100, 300),
        Dash::LongDashDot => (1, 800, 1, 100, 300),
        Dash::LongDashDotDot => (1, 800, 2, 100, 300),
    };
    let id = DASH_IDS[DASHES.iter().position(|x| *x == d)?];
    let name = format!("Voffice_{id}");
    let dots2 = if n2 > 0 { format!(r#" draw:dots2="{n2}" draw:dots2-length="{l2}%""#) } else { String::new() };
    let el = format!(
        r#"<draw:stroke-dash draw:name="{name}" draw:display-name="{id}" draw:style="rect" draw:dots1="{n1}" draw:dots1-length="{l1}%"{dots2} draw:distance="{gap}%"/>"#
    );
    Some((name, el))
}

fn dash_from_odf(name: &str) -> Dash {
    if let Some(i) = name.strip_prefix("Voffice_").and_then(|id| DASH_IDS.iter().position(|x| *x == id)) {
        return DASHES[i];
    }
    let n = name.to_lowercase();
    match (n.contains("dot"), n.contains("dash")) {
        (true, true) => Dash::DashDot,
        (true, false) => Dash::Dot,
        _ if n.contains("long") => Dash::LongDash,
        _ => Dash::Dash,
    }
}

/// The `draw:marker` definition (name, element) for a line end kind (1 triangle, 2 stealth, 3 diamond, 4 oval,
/// 5 arrow); `None` for 0 or an unknown kind.
pub fn odf_marker_xml(kind: u8) -> Option<(String, String)> {
    let (vb, d) = match kind {
        1 => ("0 0 20 30", "M10 0l10 30h-20z"),
        2 => ("0 0 20 30", "M10 0l10 30-10-8-10 8z"),
        3 => ("0 0 20 20", "M10 0l10 10-10 10-10-10z"),
        4 => ("0 0 20 20", "M10 0C15.5 0 20 4.5 20 10S15.5 20 10 20 0 15.5 0 10 4.5 0 10 0z"),
        5 => ("0 0 20 30", "M10 0l10 26-3 4-7-18-7 18-3-4z"),
        _ => return None,
    };
    let id = MARKER_IDS[kind as usize];
    let name = format!("Voffice_{id}");
    Some((name.clone(), format!(r#"<draw:marker draw:name="{name}" draw:display-name="{id}" svg:viewBox="{vb}" svg:d="{d}"/>"#)))
}

/// A percentage as a share.
pub(crate) fn odf_share(v: &str) -> Option<f32> {
    v.trim().strip_suffix('%')?.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v / 100.0)
}

/// The pattern of a `draw:stroke-dash` on a line of `width` points; None: the line has no gaps that can be seen.
pub(crate) fn dash_of_odf(d: &Node, width: f32) -> Option<Dash> {
    if let Some(i) = d.attr("draw:name").and_then(|n| n.strip_prefix("Voffice_")).and_then(|id| DASH_IDS.iter().position(|x| *x == id)) {
        return Some(DASHES[i]);
    }
    let width = width.max(0.75);
    // In widths of the line.
    let len = |a: &str| d.attr(a).and_then(|v| odf_share(v).or_else(|| odf_len_pt(v).map(|v| v / width))).unwrap_or(1.0);
    let count = |a: &str| d.attr(a).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let (n1, n2) = (count("draw:dots1"), count("draw:dots2"));
    let (l1, l2) = (len("draw:dots1-length"), len("draw:dots2-length"));
    let long = if n1 > 0 { l1 } else { 0.0 }.max(if n2 > 0 { l2 } else { 0.0 });
    Some(match (n1 > 0 && n2 > 0 && (l1 - l2).abs() > 1.0, long) {
        (true, l) if l > 6.0 && n1.min(n2) == 1 && n1.max(n2) > 1 => Dash::LongDashDotDot,
        (true, l) if l > 6.0 => Dash::LongDashDot,
        (true, _) => Dash::DashDot,
        (false, l) if l < 2.0 => Dash::Dot,
        (false, l) if l > 6.0 => Dash::LongDash,
        _ => Dash::Dash,
    })
}

/// How a file changes the colours of a picture.
pub(crate) fn odf_recolor(props: &[(String, String)]) -> Vec<super::model::Recolor> {
    use super::model::Recolor;
    let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let mut out = Vec::new();
    let (light, contrast) = (get("draw:luminance").and_then(odf_share).unwrap_or(0.0), get("draw:contrast").and_then(odf_share).unwrap_or(0.0));
    if light != 0.0 || contrast != 0.0 {
        out.push(Recolor::Light(light.clamp(-1.0, 1.0), contrast.clamp(-1.0, 1.0)));
    }
    match get("draw:color-mode") {
        Some("greyscale") => out.push(Recolor::Gray),
        Some("mono") => out.push(Recolor::BlackWhite(0.5)),
        Some("watermark") => out.push(Recolor::Light(0.5, -0.7)),
        _ => {}
    }
    out
}

/// The colour of a gradient at a place from 0 to 1.
fn stop_at(stops: &[(f32, f32)], at: f32) -> f32 {
    let Some(first) = stops.first() else { return 1.0 };
    let mut before = *first;
    for s in stops {
        if at <= s.0 {
            let k = if s.0 > before.0 { (at - before.0) / (s.0 - before.0) } else { 1.0 };
            return before.1 + (s.1 - before.1) * k;
        }
        before = *s;
    }
    before.1
}

/// A fill with one opacity for all of it, or with a `draw:opacity` that goes in steps.
pub(crate) fn with_opacity(f: Fill, steps: Option<&Node>, all: Option<f32>) -> Fill {
    let faded = |c: u32, a: f32| (c & 0xFF_FFFF) | (((c >> 24) as f32 * a.clamp(0.0, 1.0)).round() as u32) << 24;
    let Some(n) = steps else {
        return match (f, all) {
            // A plain colour has its opacity already.
            (Fill::Linear { angle_deg, stops }, Some(a)) => Fill::Linear { angle_deg, stops: stops.into_iter().map(|s| (s.0, faded(s.1, a))).collect() },
            (Fill::Radial { center, stops }, Some(a)) => Fill::Radial { center, stops: stops.into_iter().map(|s| (s.0, faded(s.1, a))).collect() },
            (f, _) => f,
        };
    };
    let (alpha, angle, round) = odf_steps(n, |c| c.attr("svg:stop-opacity").and_then(|v| odf_share(v).or_else(|| v.parse().ok())), |a| n.attr(a).and_then(odf_share), ("draw:start", "draw:end"));
    let merge = |stops: &[(f32, u32)]| {
        let mut at: Vec<f32> = stops.iter().map(|s| s.0).chain(alpha.iter().map(|s| s.0)).collect();
        at.sort_by(f32::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        let part = |s: u32| -> Vec<(f32, f32)> { stops.iter().map(|(p, c)| (*p, ((c >> s) & 255) as f32)).collect() };
        let parts = [part(16), part(8), part(0)];
        at.into_iter()
            .map(|p| {
                let c = parts.iter().fold(0u32, |c, q| c << 8 | stop_at(q, p).round().clamp(0.0, 255.0) as u32);
                (p, c | ((stop_at(&alpha, p) * 255.0).round().clamp(0.0, 255.0) as u32) << 24)
            })
            .collect::<Vec<_>>()
    };
    match f {
        Fill::Solid(c) if round => Fill::Radial { stops: merge(&[(0.0, c), (1.0, c)]), center: (0.5, 0.5) },
        Fill::Solid(c) => Fill::Linear { angle_deg: angle, stops: merge(&[(0.0, c), (1.0, c)]) },
        Fill::Linear { angle_deg, stops } => Fill::Linear { angle_deg, stops: merge(&stops) },
        Fill::Radial { stops, center } => Fill::Radial { stops: merge(&stops), center },
        f => f,
    }
}

/// The steps of a `draw:gradient` or `draw:opacity` with the border in them, the angle clockwise from left to right, and
/// whether they run from a middle outwards.
fn odf_steps<T: Copy>(g: &Node, stop: impl Fn(&Node) -> Option<T>, end: impl Fn(&str) -> Option<T>, names: (&str, &str)) -> (Vec<(f32, T)>, f32, bool) {
    let mut stops: Vec<(f32, T)> = g
        .children
        .iter()
        .filter(|c| c.name.ends_with("-stop"))
        .filter_map(|c| Some((c.attr("svg:offset")?.parse::<f32>().ok().filter(|v| v.is_finite())?.clamp(0.0, 1.0), stop(c)?)))
        .collect();
    if stops.len() < 2 {
        stops = [(0.0, end(names.0)), (1.0, end(names.1))].into_iter().filter_map(|(p, v)| Some((p, v?))).collect();
    }
    let border = g.attr_local("border").and_then(odf_share).unwrap_or(0.0).clamp(0.0, 1.0);
    for s in &mut stops {
        s.0 = border + s.0 * (1.0 - border);
    }
    let angle = ((90.0 - g.attr_local("angle").map_or(0.0, odf_angle)).rem_euclid(360.0)) as f32;
    let kind = g.attr_local("style").unwrap_or("linear");
    let round = !matches!(kind, "linear" | "axial");
    if kind == "axial" {
        // The first colour is in the middle, and the last one, with the border, at both sides.
        for s in &mut stops {
            s.0 = (s.0 - border).max(0.0);
        }
        let half: Vec<(f32, T)> = stops.iter().rev().map(|s| ((1.0 - s.0) / 2.0, s.1)).collect();
        stops = half.iter().copied().chain(half.iter().rev().map(|s| (1.0 - s.0, s.1))).collect();
        stops.dedup_by(|a, b| a.0 == b.0);
    } else if round {
        // The first colour is at the edge.
        stops = stops.iter().rev().map(|s| (1.0 - s.0, s.1)).collect();
    }
    (stops, angle, round)
}

fn marker_from_odf(name: &str) -> u8 {
    if let Some(i) = name.strip_prefix("Voffice_").and_then(|id| MARKER_IDS.iter().position(|x| *x == id)) {
        return i as u8;
    }
    let n = name.to_lowercase();
    if n.is_empty() {
        0
    } else if n.contains("diamond") || n.contains("square_20_45") {
        3
    } else if n.contains("circle") || n.contains("oval") {
        4
    } else if n.contains("concave") || n.contains("stealth") {
        2
    } else if n.contains("line") || n.contains("open") {
        5
    } else {
        1
    }
}

/// ODF `style:graphic-properties` attributes for a shape look, plus the `draw:gradient` definition (for
/// office:styles, named `gradient_name`) when the fill is a gradient. A picture fill uses its `rel_id` as the
/// `draw:fill-image-name`. Dashes and markers are referenced by the names of [`odf_dash_xml`] and
/// [`odf_marker_xml`]; the caller adds those definitions too.
pub fn odf_graphic_props(s: &ShapeStyle, gradient_name: &str) -> (Vec<(String, String)>, Option<String>) {
    let mut p: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, v: String| p.push((k.to_string(), v));
    let mut grad = None;
    match &s.fill {
        None => {}
        Some(Fill::None) => add("draw:fill", "none".into()),
        Some(Fill::Solid(c)) => {
            add("draw:fill", "solid".into());
            add("draw:fill-color", odf_color(*c));
            if c >> 24 != 255 {
                add("draw:opacity", odf_pct(c >> 24));
            }
        }
        Some(f @ (Fill::Linear { stops, .. } | Fill::Radial { stops, .. })) => {
            let first = stops.first().map_or(0xFF00_0000, |s| s.1);
            let last = stops.last().map_or(first, |s| s.1);
            add("draw:fill", "gradient".into());
            add("draw:fill-color", odf_color(first));
            add("draw:fill-gradient-name", gradient_name.to_string());
            let n = esc(gradient_name);
            grad = Some(match f {
                Fill::Linear { angle_deg, .. } => {
                    let a = ((90.0 - *angle_deg as f64).rem_euclid(360.0) * 10.0).round() as i64 % 3600;
                    format!(
                        r#"<draw:gradient draw:name="{n}" draw:display-name="{n}" draw:style="linear" draw:start-color="{}" draw:end-color="{}" draw:start-intensity="100%" draw:end-intensity="100%" draw:angle="{a}" draw:border="0%" loext:gradient-step-count="0"/>"#,
                        odf_color(first),
                        odf_color(last)
                    )
                }
                // ODF radial gradients run from the edge (start) to the centre (end).
                _ => format!(
                    r#"<draw:gradient draw:name="{n}" draw:display-name="{n}" draw:style="radial" draw:cx="50%" draw:cy="50%" draw:start-color="{}" draw:end-color="{}" draw:start-intensity="100%" draw:end-intensity="100%" draw:angle="0" draw:border="0%" loext:gradient-step-count="0"/>"#,
                    odf_color(last),
                    odf_color(first)
                ),
            });
        }
        Some(Fill::Picture { rel_id, tile }) => {
            add("draw:fill", "bitmap".into());
            add("draw:fill-image-name", rel_id.clone());
            add("style:repeat", if *tile { "repeat" } else { "stretch" }.into());
        }
    }
    if let Some(l) = &s.line {
        match l.color {
            None => add("draw:stroke", "none".into()),
            Some(c) => {
                match odf_dash_xml(l.dash) {
                    Some((name, _)) => {
                        add("draw:stroke", "dash".into());
                        add("draw:stroke-dash", name);
                    }
                    None => add("draw:stroke", "solid".into()),
                }
                add("svg:stroke-color", odf_color(c));
                add("svg:stroke-width", cm(l.width_pt as f64));
                if c >> 24 != 255 {
                    add("svg:stroke-opacity", odf_pct(c >> 24));
                }
                let mw = cm((l.width_pt as f64 * 3.0).max(5.0));
                for (k, kind) in [("start", l.head), ("end", l.tail)] {
                    if let Some((name, _)) = odf_marker_xml(kind) {
                        add(&format!("draw:marker-{k}"), name);
                        add(&format!("draw:marker-{k}-width"), mw.clone());
                    }
                }
            }
        }
    }
    match &s.shadow {
        None => add("draw:shadow", "hidden".into()),
        Some(sh) => {
            let r = (sh.dir_deg as f64).to_radians();
            add("draw:shadow", "visible".into());
            add("draw:shadow-offset-x", cm(sh.dist_pt as f64 * r.cos()));
            add("draw:shadow-offset-y", cm(sh.dist_pt as f64 * r.sin()));
            add("draw:shadow-color", odf_color(sh.color));
            add("draw:shadow-opacity", odf_pct(sh.color >> 24));
            add("loext:shadow-blur", cm(sh.blur_pt as f64));
        }
    }
    let mirror = match (s.flip_h, s.flip_v) {
        (true, true) => Some("horizontal vertical"),
        (true, false) => Some("horizontal"),
        (false, true) => Some("vertical"),
        _ => None,
    };
    if let Some(m) = mirror {
        add("style:mirror", m.into());
    }
    (p, grad)
}

/// Reads a shape look from `style:graphic-properties` attributes. A gradient fill reads as `Solid` of
/// `draw:fill-color`; read its definition with [`gradient_from_odf`].
pub fn style_from_odf(props: &[(String, String)]) -> ShapeStyle {
    let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let with_alpha = |c: u32, op: Option<&str>| op.and_then(alpha_from_pct).map_or(c, |a| (c & 0xFF_FFFF) | (a << 24));
    let fill_color = get("draw:fill-color").and_then(parse_hex);
    let fill = match get("draw:fill") {
        Some("none") => Some(Fill::None),
        Some("solid") => Some(Fill::Solid(with_alpha(fill_color.unwrap_or(0xFF72_9FCF), get("draw:opacity")))),
        Some("gradient" | "hatch") => fill_color.map(Fill::Solid),
        Some("bitmap") => Some(Fill::Picture {
            rel_id: get("draw:fill-image-name").unwrap_or("").to_string(),
            tile: get("style:repeat") == Some("repeat"),
        }),
        _ => None,
    };
    let stroke = get("draw:stroke").or(get("svg:stroke-color").map(|_| "solid"));
    let line = stroke.map(|st| {
        if st == "none" {
            return Line { color: None, ..Line::default() };
        }
        let c = get("svg:stroke-color").and_then(parse_hex).unwrap_or(0xFF00_0000);
        Line {
            color: Some(with_alpha(c, get("svg:stroke-opacity"))),
            width_pt: get("svg:stroke-width").and_then(odf_len_pt).unwrap_or(0.0),
            dash: if st == "dash" { get("draw:stroke-dash").map_or(Dash::Dash, dash_from_odf) } else { Dash::Solid },
            head: get("draw:marker-start").map_or(0, marker_from_odf),
            tail: get("draw:marker-end").map_or(0, marker_from_odf),
        }
    });
    let shadow = (get("draw:shadow") == Some("visible")).then(|| {
        let x = get("draw:shadow-offset-x").and_then(odf_len_pt).unwrap_or(0.0) as f64;
        let y = get("draw:shadow-offset-y").and_then(odf_len_pt).unwrap_or(0.0) as f64;
        let c = get("draw:shadow-color").and_then(parse_hex).unwrap_or(0xFF80_8080);
        Shadow {
            color: with_alpha(c, get("draw:shadow-opacity")),
            blur_pt: get("loext:shadow-blur").and_then(odf_len_pt).unwrap_or(0.0),
            dist_pt: x.hypot(y) as f32,
            dir_deg: y.atan2(x).to_degrees().rem_euclid(360.0) as f32,
            ..Default::default()
        }
    });
    let mirror = get("style:mirror").unwrap_or("");
    let far = |k: &str| get(k).and_then(odf_len_pt).filter(|v| *v > 0.0).map(|v| v.min(2000.0));
    let glow = far("loext:glow-radius").map(|r| {
        let clear = get("loext:glow-transparency").and_then(alpha_from_pct).unwrap_or(0);
        (get("loext:glow-color").and_then(parse_hex).unwrap_or(0xFF00_0000) & 0xFF_FFFF | (255 - clear.min(255)) << 24, r)
    });
    let e = Effects { glow, soft: far("loext:softedge-radius").unwrap_or(0.0), ..Default::default() };
    let effects = (e != Effects::default()).then(|| Box::new(e));
    ShapeStyle { fill, line, shadow, flip_h: mirror.contains("horizontal"), flip_v: mirror.contains("vertical"), effects }
}

/// Parses an ODF angle ("450" in tenths of a degree, "45deg", "0.785rad", "50grad") into degrees.
fn odf_angle(s: &str) -> f64 {
    let s = s.trim();
    // "NaN" and "inf" parse as numbers in Rust: a hostile angle reads as 0.
    let num = |t: &str| t.trim().parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0);
    if let Some(v) = s.strip_suffix("deg") {
        num(v)
    } else if let Some(v) = s.strip_suffix("grad") {
        num(v) * 0.9
    } else if let Some(v) = s.strip_suffix("rad") {
        num(v).to_degrees()
    } else {
        num(s) / 10.0
    }
}

/// Reads a `draw:gradient` element as a fill: linear and axial (three stops) as `Linear`, the round and square
/// styles as `Radial` (centre first).
pub fn gradient_from_odf(el_xml: &[u8]) -> Option<Fill> {
    let n = parse(el_xml).ok()?;
    let g = if lname(&n) == "gradient" { &n } else { *n.all_local("gradient").first()? };
    let dim = |c: u32, a: &str| {
        let k = g.attr_local(a).and_then(odf_share).unwrap_or(1.0).clamp(0.0, 1.0);
        [16, 8, 0].iter().fold(c >> 24, |o, s| o << 8 | (((c >> s) & 255) as f32 * k).round() as u32)
    };
    let end = |a: &str| {
        let local = a.rsplit(':').next().unwrap_or(a);
        let c = g.attr_local(local).and_then(parse_hex).unwrap_or(if local == "start-color" { 0xFF00_0000 } else { 0xFFFF_FFFF });
        Some(dim(c, if local == "start-color" { "start-intensity" } else { "end-intensity" }))
    };
    let (stops, angle_deg, round) = odf_steps(g, |c| c.attr_local("color-value").and_then(parse_hex), end, ("draw:start-color", "draw:end-color"));
    if !round {
        return Some(Fill::Linear { angle_deg, stops });
    }
    let at = |a: &str| g.attr_local(a).and_then(odf_share).unwrap_or(0.5).clamp(0.0, 1.0);
    Some(Fill::Radial { stops, center: (at("cx"), at("cy")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(xml: &str) -> Node {
        parse(xml.as_bytes()).unwrap()
    }

    fn round_fill(f: &Fill) -> Fill {
        fill_from(&node(&fill_xml(f))).unwrap()
    }

    fn approx_fill(a: &Fill, b: &Fill) -> bool {
        let stops_eq = |x: &[(f32, u32)], y: &[(f32, u32)]| {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| (p.0 - q.0).abs() < 1e-4 && p.1 == q.1)
        };
        match (a, b) {
            (Fill::Linear { angle_deg: a1, stops: s1 }, Fill::Linear { angle_deg: a2, stops: s2 }) => (a1 - a2).abs() < 1e-3 && stops_eq(s1, s2),
            (Fill::Radial { stops: s1, .. }, Fill::Radial { stops: s2, .. }) => stops_eq(s1, s2),
            _ => a == b,
        }
    }

    #[test]
    fn odf_angle_hostile_text_is_finite() {
        for bad in ["NaN", "inf", "-inf", "NaNdeg", "inf rad", "1e999"] {
            assert!(odf_angle(bad).is_finite(), "{bad}");
        }
        assert_eq!(odf_angle("450"), 45.0);
    }

    #[test]
    fn solid_fill_with_alpha_round_trips() {
        for c in [0xFF4472C4, 0x80C4421A, 0x00000000, 0x01FFFFFF] {
            let x = fill_xml(&Fill::Solid(c));
            assert!(parse(x.as_bytes()).is_ok());
            assert_eq!(round_fill(&Fill::Solid(c)), Fill::Solid(c));
        }
        assert_eq!(fill_xml(&Fill::Solid(0x80FF0000)), r#"<a:solidFill><a:srgbClr val="FF0000"><a:alpha val="50196"/></a:srgbClr></a:solidFill>"#);
        assert_eq!(round_fill(&Fill::None), Fill::None);
    }

    #[test]
    fn linear_gradients_round_trip() {
        let two = Fill::Linear { angle_deg: 90.0, stops: vec![(0.0, 0xFF4472C4), (1.0, 0xFFFFFFFF)] };
        let three = Fill::Linear { angle_deg: 45.5, stops: vec![(0.0, 0xFF000000), (0.35, 0x80C4421A), (1.0, 0xFFFFFFFF)] };
        for f in [&two, &three] {
            assert!(approx_fill(&round_fill(f), f), "{:?}", round_fill(f));
        }
        let x = fill_xml(&two);
        assert!(x.contains(r#"<a:lin ang="5400000" scaled="0"/>"#) && x.contains(r#"rotWithShape="1""#));
        assert!(x.contains(r#"<a:gs pos="100000">"#));
    }

    #[test]
    fn radial_and_picture_fills_round_trip() {
        let r = Fill::Radial { stops: vec![(0.0, 0xFFFFFFFF), (1.0, 0xFF2E7D32)], center: (0.5, 0.5) };
        assert!(approx_fill(&round_fill(&r), &r));
        assert!(fill_xml(&r).contains(r#"<a:path path="circle"><a:fillToRect l="50000""#));
        for tile in [false, true] {
            let p = Fill::Picture { rel_id: "rId7".into(), tile };
            let xml = format!(r#"<p:bgPr xmlns:r="r">{}</p:bgPr>"#, fill_xml(&p));
            assert_eq!(fill_from(&node(&xml)), Some(p));
        }
    }

    #[test]
    fn every_dash_and_end_round_trips() {
        for (i, d) in DASHES.iter().enumerate() {
            let l = Line { color: Some(0xFF123456), width_pt: 2.25, dash: *d, head: (i % 6) as u8, tail: 5 - (i % 6) as u8 };
            let back = line_of(&node(&line_xml(&l)), &office());
            assert_eq!(back, l);
        }
        let x = line_xml(&Line { color: Some(0xFF000000), width_pt: 1.0, dash: Dash::LongDashDotDot, head: 1, tail: 2 });
        assert_eq!(x, r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:prstDash val="lgDashDotDot"/><a:headEnd type="triangle"/><a:tailEnd type="stealth"/></a:ln>"#);
        let none = Line { color: None, ..Line::default() };
        assert!(line_xml(&none).contains("<a:noFill/>"));
        assert_eq!(line_of(&node(&line_xml(&none)), &office()).color, None);
    }

    #[test]
    fn shadow_round_trips() {
        let s = Shadow { color: 0x66000000, blur_pt: 4.0, dist_pt: 3.0, dir_deg: 45.0, ..Default::default() };
        let x = shadow_xml(Some(&s));
        assert!(x.contains(r#"blurRad="50800" dist="38100" dir="2700000" algn="ctr" rotWithShape="0""#));
        let st = style_from_sppr(format!("<p:spPr>{x}</p:spPr>").as_bytes());
        assert_eq!(st.shadow, Some(s));
        assert_eq!(shadow_xml(None), "<a:effectLst/>");
        assert_eq!(style_from_sppr(b"<p:spPr><a:effectLst/></p:spPr>").shadow, None);
    }

    #[test]
    fn background_xml() {
        let b = bg_xml(&Fill::Solid(0xFFF7F5F0));
        assert_eq!(b, r#"<p:bg><p:bgPr><a:solidFill><a:srgbClr val="F7F5F0"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"#);
        let n = node(&b);
        assert_eq!(fill_from(n.child("p:bgPr").unwrap()), Some(Fill::Solid(0xFFF7F5F0)));
    }

    #[test]
    fn reads_scheme_colours_with_transforms() {
        let x = r#"<p:spPr><a:solidFill><a:schemeClr val="accent1"><a:lumMod val="20000"/><a:lumOff val="80000"/></a:schemeClr></a:solidFill><a:ln><a:solidFill><a:prstClr val="red"/></a:solidFill></a:ln></p:spPr>"#;
        let st = style_from_sppr(x.as_bytes());
        let Some(Fill::Solid(c)) = st.fill else { panic!() };
        assert!([16, 8, 0].iter().all(|s| (((c >> s) & 255) as i32 - ((0xDAE3F3u32 >> s) & 255) as i32).abs() <= 3));
        let l = st.line.unwrap();
        assert_eq!((l.color, l.width_pt, l.dash), (Some(0xFFFF0000), 0.75, Dash::Solid));
    }

    const SP: &str = r#"<p:spPr><a:xfrm rot="60000"><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:extLst><a:ext uri="u"/></a:extLst></p:spPr>"#;

    #[test]
    fn a_shape_has_light_soft_edges_a_shadow_in_it_and_a_mirror() {
        let fx = |x: &str| style_from_sppr(format!("<p:spPr><a:effectLst>{x}</a:effectLst></p:spPr>").as_bytes()).effects.map(|e| *e);
        let c = "<a:srgbClr val=\"FF0000\"><a:alpha val=\"40000\"/></a:srgbClr>";
        assert_eq!(fx(&format!("<a:glow rad=\"127000\">{c}</a:glow>")).unwrap().glow, Some((0x66FF_0000, 10.0)));
        assert_eq!(fx("<a:softEdge rad=\"63500\"/>").unwrap().soft, 5.0);
        let i = fx(&format!("<a:innerShdw blurRad=\"25400\" dist=\"50800\" dir=\"5400000\">{c}</a:innerShdw>")).unwrap().inner.unwrap();
        assert_eq!((i.color, i.blur_pt, i.dist_pt, i.dir_deg), (0x66FF_0000, 2.0, 4.0, 90.0));
        let m = fx("<a:reflection blurRad=\"6350\" stA=\"52000\" endA=\"300\" endPos=\"35000\" dist=\"12700\" dir=\"5400000\" sy=\"-100000\" algn=\"bl\" rotWithShape=\"0\"/>").unwrap().mirror;
        assert_eq!(m, Some(Mirror { dist_pt: 1.0, blur_pt: 0.5, strong: [0.52, 0.003], at: [0.0, 0.35] }));
        assert_eq!(fx("<a:outerShdw dist=\"1\"/>"), None);
        // A new look leaves them in the file.
        let out = apply_sppr("<p:spPr><a:effectLst><a:glow rad=\"127000\"/><a:softEdge rad=\"1\"/></a:effectLst></p:spPr>", &ShapeStyle { fill: Some(Fill::None), ..Default::default() });
        assert!(out.contains("<a:glow rad=\"127000\"/><a:softEdge rad=\"1\"/>"), "{out}");
        let odf = |p: &[(&str, &str)]| style_from_odf(&p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>()).effects.map(|e| *e);
        let e = odf(&[("loext:glow-radius", "10pt"), ("loext:glow-color", "#ff0000"), ("loext:glow-transparency", "60%"), ("loext:softedge-radius", "5pt")]).unwrap();
        assert_eq!((e.glow, e.soft), (Some((0x66FF_0000, 10.0)), 5.0));
        assert_eq!(odf(&[("loext:glow-radius", "0cm")]), None);
    }

    #[test]
    fn apply_sppr_keeps_geometry_and_orders_children() {
        let st = ShapeStyle {
            fill: Some(Fill::Solid(0xFF00FF00)),
            line: Some(Line::default()),
            shadow: Some(Shadow { color: 0x80000000, blur_pt: 2.0, dist_pt: 1.0, dir_deg: 90.0, ..Default::default() }),
            flip_h: true,
            flip_v: false,
            effects: None,
        };
        let out = apply_sppr(SP, &st);
        assert!(out.contains(r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#));
        assert!(out.contains(r#"<a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm>"#));
        assert!(out.contains(r#"<a:xfrm rot="60000" flipH="1">"#));
        assert!(!out.contains("FF0000"));
        let order: Vec<usize> = ["<a:xfrm", "<a:prstGeom", "<a:solidFill", "<a:ln", "<a:effectLst", "<a:extLst"].iter().map(|t| out.find(t).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{out}");
        assert_eq!(style_from_sppr(out.as_bytes()), st);
        // Removing the flip and the shadow, leaving fill and line alone.
        let back = apply_sppr(&out, &ShapeStyle::default());
        assert!(back.contains(r#"<a:xfrm rot="60000">"#));
        assert!(back.contains("<a:effectLst/>") && !back.contains("outerShdw"));
        assert!(back.contains(r#"<a:srgbClr val="00FF00"/>"#) && back.contains("<a:ln "));
    }

    #[test]
    fn apply_sppr_on_content_and_empty_elements() {
        let inner = r#"<a:prstGeom prst="ellipse"/><a:ln w="1"/>"#;
        let st = ShapeStyle { fill: Some(Fill::None), flip_v: true, ..Default::default() };
        let out = apply_sppr(inner, &st);
        assert_eq!(out, r#"<a:xfrm flipV="1"/><a:prstGeom prst="ellipse"/><a:noFill/><a:ln w="1"/>"#);
        let out = apply_sppr("<p:spPr/>", &ShapeStyle { fill: Some(Fill::Solid(0xFF000000)), ..Default::default() });
        assert_eq!(out, r#"<p:spPr><a:solidFill><a:srgbClr val="000000"/></a:solidFill></p:spPr>"#);
        // Unknown children and other effects are kept.
        let fx = r#"<p:spPr><a:prstGeom prst="rect"/><foo:bar/><a:effectLst><a:glow rad="1"/><a:outerShdw dist="1"/></a:effectLst></p:spPr>"#;
        let out = apply_sppr(fx, &ShapeStyle::default());
        assert_eq!(out, r#"<p:spPr><a:prstGeom prst="rect"/><foo:bar/><a:effectLst><a:glow rad="1"/></a:effectLst></p:spPr>"#);
    }

    #[test]
    fn odf_solid_line_shadow_mirror_round_trip() {
        let st = ShapeStyle {
            fill: Some(Fill::Solid(0x80C4421A)),
            line: Some(Line { color: Some(0xFF1A1917), width_pt: 1.5, dash: Dash::DashDot, head: 4, tail: 1 }),
            shadow: Some(Shadow { color: 0x4D000000, blur_pt: 3.0, dist_pt: 2.0, dir_deg: 45.0, ..Default::default() }),
            flip_h: true,
            flip_v: true,
            effects: None,
        };
        let (props, grad) = odf_graphic_props(&st, "g1");
        assert!(grad.is_none());
        let get = |k: &str| props.iter().find(|p| p.0 == k).map(|p| p.1.as_str());
        assert_eq!(get("draw:opacity"), Some("50%"));
        assert_eq!(get("draw:stroke"), Some("dash"));
        assert_eq!(get("draw:stroke-dash"), Some("Voffice_DashDot"));
        assert_eq!(get("style:mirror"), Some("horizontal vertical"));
        let back = style_from_odf(&props);
        assert_eq!(back.fill, Some(Fill::Solid(0x80C4421A)));
        let l = back.line.unwrap();
        assert_eq!((l.color, l.dash, l.head, l.tail), (Some(0xFF1A1917), Dash::DashDot, 4, 1));
        assert!((l.width_pt - 1.5).abs() < 0.01);
        let s = back.shadow.unwrap();
        assert!((s.dist_pt - 2.0).abs() < 0.01 && (s.dir_deg - 45.0).abs() < 0.1 && (s.blur_pt - 3.0).abs() < 0.01);
        assert!(((s.color >> 24) as i32 - 0x4D).abs() <= 1);
        assert!(back.flip_h && back.flip_v);
        let none = style_from_odf(&odf_graphic_props(&ShapeStyle { fill: Some(Fill::None), line: Some(Line { color: None, ..Line::default() }), ..Default::default() }, "x").0);
        assert_eq!((none.fill, none.line.unwrap().color, none.shadow), (Some(Fill::None), None, None));
    }

    #[test]
    fn odf_gradients_round_trip() {
        let lin = Fill::Linear { angle_deg: 0.0, stops: vec![(0.0, 0xFF4472C4), (0.5, 0xFF00FF00), (1.0, 0xFFFFFFFF)] };
        let (props, g) = odf_graphic_props(&ShapeStyle { fill: Some(lin), ..Default::default() }, "Grad 1");
        let g = g.unwrap();
        assert!(g.contains(r#"draw:angle="900""#) && g.contains(r#"draw:style="linear""#));
        assert!(props.contains(&("draw:fill-gradient-name".into(), "Grad 1".into())));
        assert_eq!(style_from_odf(&props).fill, Some(Fill::Solid(0xFF4472C4)));
        let xml = format!(r#"<o xmlns:draw="d" xmlns:loext="l">{g}</o>"#);
        let back = gradient_from_odf(xml.as_bytes()).unwrap();
        assert!(approx_fill(&back, &Fill::Linear { angle_deg: 0.0, stops: vec![(0.0, 0xFF4472C4), (1.0, 0xFFFFFFFF)] }), "{back:?}");
        for a in [30.0f32, 90.0, 225.0] {
            let f = Fill::Linear { angle_deg: a, stops: vec![(0.0, 0xFF000000), (1.0, 0xFFFFFFFF)] };
            let g = odf_graphic_props(&ShapeStyle { fill: Some(f.clone()), ..Default::default() }, "g").1.unwrap();
            assert!(approx_fill(&gradient_from_odf(g.as_bytes()).unwrap(), &f));
        }
        let rad = Fill::Radial { stops: vec![(0.0, 0xFFFFFFFF), (1.0, 0xFF2E7D32)], center: (0.5, 0.5) };
        let g = odf_graphic_props(&ShapeStyle { fill: Some(rad.clone()), ..Default::default() }, "r").1.unwrap();
        assert!(g.contains(r##"draw:start-color="#2e7d32""##));
        assert!(approx_fill(&gradient_from_odf(g.as_bytes()).unwrap(), &rad));
        assert_eq!(odf_angle("45deg"), 45.0);
        let axial = gradient_from_odf(br##"<draw:gradient draw:style="axial" draw:start-color="#000000" draw:end-color="#ffffff" draw:angle="0"/>"##).unwrap();
        assert!(matches!(axial, Fill::Linear { ref stops, .. } if stops.len() == 3));
    }

    #[test]
    fn odf_dash_and_marker_definitions() {
        assert!(odf_dash_xml(Dash::Solid).is_none());
        for d in &DASHES[1..] {
            let (name, el) = odf_dash_xml(*d).unwrap();
            let n = parse(el.as_bytes()).unwrap();
            assert_eq!(n.attr("draw:name"), Some(name.as_str()));
            assert_eq!(dash_from_odf(&name), *d);
        }
        assert!(odf_marker_xml(0).is_none() && odf_marker_xml(6).is_none());
        for k in 1..=5u8 {
            let (name, el) = odf_marker_xml(k).unwrap();
            let n = parse(el.as_bytes()).unwrap();
            assert!(n.attr("svg:viewBox").is_some() && n.attr("svg:d").is_some());
            assert_eq!(marker_from_odf(&name), k);
        }
        assert_eq!(marker_from_odf("Arrow"), 1);
        assert_eq!(dash_from_odf("Fine_20_Dotted"), Dash::Dot);
        assert_eq!(odf_len_pt("0.035cm").map(|v| (v * 100.0).round()), Some(99.0));
    }
}
