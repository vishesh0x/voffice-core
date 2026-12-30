//! SVG pictures as the commands of a metafile, so that each app that draws metafiles draws them too. Reads shapes, paths, text,
//! pictures, groups, `use`, styles (attributes, `style` and simple rules of a style sheet), gradients, clip paths and
//! opacity. Filters, masks, patterns and animations are left out. Nothing outside the file is read.

use super::{Fill, Line, Op, Played, Words, MAX_OPS};
use crate::odf_geom::{ellipse, path_data};
use crate::slides::geom::PathCmd;
use crate::xml::{Item, Node};
use std::collections::HashMap;

type Matrix = [f32; 6];
const PLAIN: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// Points of a CSS pixel.
const PX: f32 = 0.75;
const MAX_DEPTH: usize = 40;
/// The rings of a round gradient.
const RINGS: usize = 48;

/// Whether the data is an SVG picture: an XML text whose first element is `svg`.
pub(super) fn is_svg(b: &[u8]) -> bool {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let Some(first) = b.iter().position(|c| !c.is_ascii_whitespace()) else { return false };
    if b[first] != b'<' {
        return false;
    }
    let mut at = first;
    let rest = |at: usize| &b[at..b.len().min(at + 5)];
    // The declaration, comments and the document type come before it.
    while at < b.len() && at < 20_000 {
        match b[at..].iter().position(|c| *c == b'<') {
            Some(k) => at += k,
            None => return false,
        }
        let r = rest(at);
        let end: &[u8] = if r.starts_with(b"<!--") {
            b"-->"
        } else if r.starts_with(b"<?") {
            b"?>"
        } else if r.starts_with(b"<!") {
            // A document type can hold entities in brackets.
            let inner = b[at..].iter().position(|c| *c == b'>').is_some_and(|e| b[at..at + e].contains(&b'['));
            if inner { b"]" } else { b">" }
        } else {
            let name: Vec<u8> = b[at + 1..].iter().copied().take(40).take_while(|c| !c.is_ascii_whitespace() && !matches!(c, b'>' | b'/')).collect();
            return name == b"svg" || name.ends_with(b":svg");
        };
        match b[at..].windows(end.len()).position(|w| w == end) {
            Some(k) => at += k + end.len(),
            None => return false,
        }
    }
    false
}

fn local(n: &Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

/// The first of `a` and then `b`.
fn then(a: Matrix, b: Matrix) -> Matrix {
    [
        b[0] * a[0] + b[2] * a[1],
        b[1] * a[0] + b[3] * a[1],
        b[0] * a[2] + b[2] * a[3],
        b[1] * a[2] + b[3] * a[3],
        b[0] * a[4] + b[2] * a[5] + b[4],
        b[1] * a[4] + b[3] * a[5] + b[5],
    ]
}

fn on(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// How much larger things get.
fn grows(m: &Matrix) -> f32 {
    (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
}

fn moved(path: &[PathCmd], m: &Matrix) -> Vec<PathCmd> {
    path.iter()
        .map(|c| match *c {
            PathCmd::Move(x, y) => { let p = on(m, x, y); PathCmd::Move(p.0, p.1) }
            PathCmd::Line(x, y) => { let p = on(m, x, y); PathCmd::Line(p.0, p.1) }
            PathCmd::Quad(a, b, x, y) => { let (c, p) = (on(m, a, b), on(m, x, y)); PathCmd::Quad(c.0, c.1, p.0, p.1) }
            PathCmd::Cubic(a, b, c, d, x, y) => { let (q, r, p) = (on(m, a, b), on(m, c, d), on(m, x, y)); PathCmd::Cubic(q.0, q.1, r.0, r.1, p.0, p.1) }
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

/// The box around the points of a path: left, top, right, bottom.
fn bounds(path: &[PathCmd]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut add = |x: f32, y: f32| b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    for c in path {
        match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => add(x, y),
            PathCmd::Quad(a, b, x, y) => { add(a, b); add(x, y) }
            PathCmd::Cubic(a, b, c, d, x, y) => { add(a, b); add(c, d); add(x, y) }
            PathCmd::Close => {}
        }
    }
    if b[0] > b[2] { [0.0; 4] } else { b }
}

fn numbers(s: &str) -> Vec<f32> {
    s.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).collect()
}

/// A length in pixels; `whole` is what 100% means and `em` the size of the font.
fn len(v: &str, whole: f32, em: f32) -> Option<f32> {
    let v = v.trim();
    let end = v.char_indices().find(|(i, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+') || matches!(c, 'e' | 'E') && v[i + 1..].starts_with(|n: char| n.is_ascii_digit() || n == '-'))).map_or(v.len(), |(i, _)| i);
    let n = v[..end].parse::<f32>().ok().filter(|n| n.is_finite())?;
    Some(match v[end..].trim() {
        "" | "px" => n,
        "pt" => n / 0.75,
        "pc" => n * 16.0,
        "mm" => n * 96.0 / 25.4,
        "cm" => n * 96.0 / 2.54,
        "in" => n * 96.0,
        "em" | "rem" => n * em,
        "ex" => n * em / 2.0,
        "%" => n / 100.0 * whole,
        _ => return None,
    })
}

fn matrix(t: &str) -> Matrix {
    let mut m = PLAIN;
    let mut rest = t;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim_matches(|c: char| c == ',' || c.is_whitespace());
        let Some(close) = rest[open..].find(')') else { break };
        let v = numbers(&rest[open + 1..open + close]);
        let at = |i: usize, usual: f32| v.get(i).copied().unwrap_or(usual);
        let step = match name {
            "matrix" if v.len() >= 6 => [v[0], v[1], v[2], v[3], v[4], v[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, at(0, 0.0), at(1, 0.0)],
            "scale" => [at(0, 1.0), 0.0, 0.0, at(1, at(0, 1.0)), 0.0, 0.0],
            "rotate" => {
                let (s, c) = at(0, 0.0).to_radians().sin_cos();
                let (x, y) = (at(1, 0.0), at(2, 0.0));
                [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]
            }
            "skewX" => [1.0, 0.0, at(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, at(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => PLAIN,
        };
        // The last step comes first.
        m = then(step, m);
        rest = &rest[open + close + 1..];
    }
    if m.iter().all(|v| v.is_finite()) { m } else { PLAIN }
}

fn clear(c: u32, share: f32) -> u32 {
    ((c >> 24) as f32 * share.clamp(0.0, 1.0)).round() as u32 * 0x0100_0000 | c & 0xFF_FFFF
}

/// A CSS colour as 0xAARRGGBB, also `rgba(…)` and `hsl(…)`.
fn colour(v: &str) -> Option<u32> {
    let v = v.trim();
    let inside = |name: &str| Some(v.strip_prefix(name)?.trim_start().strip_prefix('(')?.strip_suffix(')')?);
    if let Some(p) = inside("rgba").or_else(|| inside("rgb")) {
        let part = |s: &str, whole: f32| if let Some(p) = s.strip_suffix('%') { p.parse::<f32>().ok().map(|v| v / 100.0 * whole) } else { s.parse::<f32>().ok() };
        let p: Vec<&str> = p.split(|c: char| matches!(c, ',' | '/') || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
        let c = |i: usize| part(p.get(i)?, 255.0).map(|v| v.clamp(0.0, 255.0).round() as u32);
        let a = p.get(3).and_then(|s| part(s, 1.0)).unwrap_or(1.0);
        return Some(clear(0xFF00_0000 | c(0)? << 16 | c(1)? << 8 | c(2)?, a));
    }
    if let Some(p) = inside("hsla").or_else(|| inside("hsl")) {
        let n: Vec<f32> = p.split(|c: char| matches!(c, ',' | '/') || c.is_whitespace()).filter_map(|s| s.trim_end_matches("deg").trim_end_matches('%').parse().ok()).collect();
        let (h, s, l) = (n.first()?.rem_euclid(360.0), n.get(1)?.clamp(0.0, 100.0) / 100.0, n.get(2)?.clamp(0.0, 100.0) / 100.0);
        let f = |k: f32| {
            let k = (k + h / 30.0) % 12.0;
            ((l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u32
        };
        return Some(0xFF00_0000 | f(0.0) << 16 | f(8.0) << 8 | f(4.0));
    }
    if v.eq_ignore_ascii_case("transparent") {
        return Some(0);
    }
    crate::docs::html::css_colour(v).map(|c| c | 0xFF00_0000)
}

#[derive(Clone, PartialEq)]
enum Paint {
    None,
    Colour(u32),
    /// A gradient, and what stands in for it when it is not there.
    Named(String, Option<u32>),
}

/// The settings that go from a group to what is in it.
#[derive(Clone)]
struct Look {
    fill: Paint,
    stroke: Paint,
    fill_share: f32,
    stroke_share: f32,
    share: f32,
    width: f32,
    dash: Vec<f32>,
    round: bool,
    even_odd: bool,
    clip_even_odd: bool,
    ink: u32,
    font: String,
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    anchor: u8,
    /// How far the base line is under the place of the text, as a share of the size.
    lower: f32,
    visible: bool,
    /// The names of the signs at the start, the corners and the end of lines.
    marks: [Option<String>; 3],
}

/// One rule of a style sheet: element, class and id of what it is for (empty: any), and its settings.
struct Rule {
    element: String,
    class: String,
    id: String,
    set: Vec<(String, String)>,
}

fn declarations(s: &str) -> Vec<(String, String)> {
    s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.replace("!important", "").trim().to_string())).collect()
}

fn rules(css: &str) -> Vec<Rule> {
    let mut plain = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        plain += &rest[..i];
        rest = rest[i..].find("*/").map_or("", |e| &rest[i + e + 2..]);
    }
    plain += rest;
    let mut out = Vec::new();
    for block in plain.split('}').take(5000) {
        let Some((names, set)) = block.split_once('{') else { continue };
        let set = declarations(set);
        for name in names.split(',') {
            // Only the last part of a name with more parts.
            let Some(last) = name.split(|c: char| c.is_whitespace() || c == '>').rfind(|s| !s.is_empty()).filter(|s| !s.starts_with('@')) else { continue };
            let last = last.split(':').next().unwrap_or("");
            let (mut element, mut class, mut id) = (String::new(), String::new(), String::new());
            let mut to = &mut element;
            for c in last.chars() {
                match c {
                    '.' => to = &mut class,
                    '#' => to = &mut id,
                    '*' => {}
                    c => to.push(c),
                }
            }
            out.push(Rule { element, class, id, set: set.clone() });
        }
    }
    // The weaker names first.
    out.sort_by_key(|r| (!r.id.is_empty(), !r.class.is_empty()));
    out
}

type Clips = Vec<(Vec<PathCmd>, bool)>;

struct Reader<'a> {
    ids: HashMap<&'a str, &'a Node>,
    rules: Vec<Rule>,
    ops: Vec<Op>,
    /// The clip areas that hold at the end of `ops`.
    clips: Clips,
    /// The size of the picture's own space, for percent.
    size: (f32, f32),
    /// Steps left, against files whose copies hold copies.
    budget: usize,
    in_pattern: bool,
}

/// The size of an SVG picture in points, and its own space: x, y, width, height.
fn frame(root: &Node) -> ((f32, f32), [f32; 4]) {
    let view = root.attr("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
    let side = |a: &str| root.attr(a).filter(|v| !v.trim().ends_with('%')).and_then(|v| len(v, 0.0, 16.0)).filter(|v| *v > 0.0);
    let (w, h) = (side("width"), side("height"));
    let (w, h) = match (w, h, &view) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v[3] / v[2]),
        (None, Some(h), Some(v)) => (h * v[2] / v[3], h),
        (None, None, Some(v)) => (v[2], v[3]),
        (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
    };
    let view = view.map_or([0.0, 0.0, w, h], |v| [v[0], v[1], v[2], v[3]]);
    ((w * PX, h * PX), view)
}

fn document(b: &[u8]) -> Option<Node> {
    crate::xml::parse_lenient(b).ok().filter(|n| local(n) == "svg")
}

pub(super) fn size(b: &[u8]) -> Option<(f32, f32)> {
    let root = document(b)?;
    if unsized_picture(&root) {
        return play(b).map(|p| (p.w, p.h));
    }
    Some(frame(&root).0)
}

/// A picture that says nothing of its size is as large as what is in it.
fn unsized_picture(root: &Node) -> bool {
    root.attr("viewBox").is_none() && ["width", "height"].iter().all(|k| root.attr(k).is_none_or(|v| v.trim().ends_with('%')))
}

fn crop(p: &mut Played) {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut add = |c: [f32; 4]| b = [b[0].min(c[0]), b[1].min(c[1]), b[2].max(c[2]), b[3].max(c[3])];
    for o in &p.ops {
        match o {
            Op::Shape { path, line, .. } => {
                let (c, e) = (bounds(path), line.as_ref().map_or(0.0, |l| l.width / 2.0));
                add([c[0] - e, c[1] - e, c[2] + e, c[3] + e]);
            }
            Op::Text(t) => {
                let w = t.text.chars().count() as f32 * t.size * 0.55 * t.stretch;
                let x = t.x - w * f32::from(t.align) / 2.0;
                add([x, t.y - t.size * 0.95, x + w, t.y + t.size * 0.25]);
            }
            Op::File { at, .. } | Op::Bitmap { at, .. } => {
                for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let q = (at[0] + at[2] * i + at[4] * j, at[1] + at[3] * i + at[5] * j);
                    add([q.0, q.1, q.0, q.1]);
                }
            }
            Op::Clip { .. } | Op::Unclip => {}
        }
    }
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if !(w > 0.0 && h > 0.0 && w < 100_000.0 && h < 100_000.0) {
        return;
    }
    (p.w, p.h) = (w, h);
    let m = [1.0, 0.0, 0.0, 1.0, -b[0], -b[1]];
    for o in &mut p.ops {
        match o {
            Op::Shape { path, fill, .. } => {
                *path = moved(path, &m);
                if let Some(Fill::Linear { from, to, .. }) = fill {
                    (*from, *to) = (on(&m, from.0, from.1), on(&m, to.0, to.1));
                }
            }
            Op::Clip { path, .. } => *path = moved(path, &m),
            Op::Text(t) => (t.x, t.y) = on(&m, t.x, t.y),
            Op::File { at, .. } | Op::Bitmap { at, .. } => (at[0], at[1]) = on(&m, at[0], at[1]),
            Op::Unclip => {}
        }
    }
}

/// Puts the space `view` into a box, as `preserveAspectRatio` says.
fn fit(view: [f32; 4], to: [f32; 4], how: Option<&str>) -> Matrix {
    let (sx, sy) = (to[2] / view[2], to[3] / view[3]);
    let how = how.unwrap_or("xMidYMid");
    let (sx, sy) = if how.contains("none") { (sx, sy) } else if how.contains("slice") { (sx.max(sy), sx.max(sy)) } else { (sx.min(sy), sx.min(sy)) };
    let at = |low: &str, high: &str| if how.contains(low) { 0.0 } else if how.contains(high) { 1.0 } else { 0.5 };
    let (x, y) = (to[0] + (to[2] - view[2] * sx) * at("xMin", "xMax"), to[1] + (to[3] - view[3] * sy) * at("YMin", "YMax"));
    [sx, 0.0, 0.0, sy, x - view[0] * sx, y - view[1] * sy]
}

pub(super) fn play(b: &[u8]) -> Option<Played> {
    let root = document(b)?;
    let ((w, h), view) = frame(&root);
    if !(w > 0.0 && h > 0.0 && w < 100_000.0 && h < 100_000.0) {
        return None;
    }
    let mut ids = HashMap::new();
    let mut css = String::new();
    fn walk<'a>(n: &'a Node, ids: &mut HashMap<&'a str, &'a Node>, css: &mut String, depth: usize) {
        if let Some(id) = n.attr("id").or_else(|| n.attr("xml:id")) {
            ids.entry(id).or_insert(n);
        }
        if local(n) == "style" {
            css.push_str(&n.text);
        }
        for c in n.children.iter().filter(|_| depth < 400) {
            walk(c, ids, css, depth + 1);
        }
    }
    walk(&root, &mut ids, &mut css, 0);
    let mut r = Reader { ids, rules: rules(&css), ops: Vec::new(), clips: Vec::new(), size: (view[2], view[3]), budget: MAX_OPS, in_pattern: false };
    let look = Look {
        fill: Paint::Colour(0xFF00_0000),
        stroke: Paint::None,
        fill_share: 1.0,
        stroke_share: 1.0,
        share: 1.0,
        width: 1.0,
        dash: Vec::new(),
        round: false,
        even_odd: false,
        clip_even_odd: false,
        ink: 0xFF00_0000,
        font: "sans-serif".into(),
        size: 16.0,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        anchor: 0,
        lower: 0.0,
        visible: true,
        marks: Default::default(),
    };
    let look = r.look(&root, &look);
    let m = fit(view, [0.0, 0.0, w, h], root.attr("preserveAspectRatio"));
    for n in &root.children {
        r.node(n, &m, &look, &Vec::new(), 0);
    }
    let mut p = Played { w, h, ops: r.ops };
    if unsized_picture(&root) {
        crop(&mut p);
    }
    Some(p)
}

impl<'a> Reader<'a> {
    /// The look of an element inside something with the look `from`.
    fn look(&self, n: &Node, from: &Look) -> Look {
        let mut l = from.clone();
        let mut set: Vec<(&str, &str)> = n.attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (name, class, id) = (local(n), n.attr("class").unwrap_or(""), n.attr("id").unwrap_or(""));
        for r in &self.rules {
            if (r.element.is_empty() || r.element == name) && (r.class.is_empty() || class.split_whitespace().any(|c| c == r.class)) && (r.id.is_empty() || r.id == id) {
                set.extend(r.set.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
        }
        let own = n.attr("style").map(declarations).unwrap_or_default();
        set.extend(own.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let share = |v: &str| if let Some(p) = v.strip_suffix('%') { p.trim().parse::<f32>().ok().map(|v| v / 100.0) } else { v.trim().parse::<f32>().ok() }.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        // The colour and the size of the text first, because others count from them.
        for (k, v) in &set {
            match *k {
                "color" => l.ink = colour(v).unwrap_or(l.ink),
                "font-size" => l.size = match v.trim() { "smaller" => from.size / 1.2, "larger" => from.size * 1.2, v => len(v, from.size, from.size).unwrap_or(l.size) }.clamp(0.0, 10_000.0),
                _ => {}
            }
        }
        let paint = |v: &str, was: &Paint| {
            let v = v.trim();
            if v == "inherit" {
                was.clone()
            } else if let Some(rest) = v.strip_prefix("url(") {
                let (name, rest) = rest.split_once(')').unwrap_or((rest, ""));
                let name = name.trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#');
                Paint::Named(name.to_string(), colour(rest))
            } else if v == "currentColor" || v == "currentcolor" {
                Paint::Colour(l.ink)
            } else if v == "none" {
                Paint::None
            } else {
                colour(v).map_or_else(|| was.clone(), Paint::Colour)
            }
        };
        let (mut fill, mut stroke) = (l.fill.clone(), l.stroke.clone());
        for (k, v) in &set {
            match *k {
                "fill" => fill = paint(v, &from.fill),
                "stroke" => stroke = paint(v, &from.stroke),
                _ => {}
            }
        }
        (l.fill, l.stroke) = (fill, stroke);
        let mut own_share = 1.0;
        for (k, v) in set {
            match k {
                "opacity" => own_share = share(v).unwrap_or(1.0),
                "fill-opacity" => l.fill_share = share(v).unwrap_or(l.fill_share),
                "stroke-opacity" => l.stroke_share = share(v).unwrap_or(l.stroke_share),
                "stroke-width" => l.width = len(v, self.size.0, l.size).unwrap_or(l.width).max(0.0),
                "stroke-dasharray" => l.dash = if v.trim() == "none" { Vec::new() } else { v.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| len(v, self.size.0, l.size)).map(|v| v.max(0.0)).take(32).collect() },
                "stroke-linecap" => l.round = v == "round",
                "stroke-linejoin" if v == "round" && l.dash.is_empty() => l.round = true,
                "fill-rule" => l.even_odd = v == "evenodd",
                "clip-rule" => l.clip_even_odd = v == "evenodd",
                "font-family" => l.font = v.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').to_string(),
                "font-weight" => l.bold = matches!(v.trim(), "bold" | "bolder") || v.trim().parse::<f32>().is_ok_and(|w| w >= 600.0),
                "font-style" => l.italic = matches!(v.trim(), "italic" | "oblique"),
                "text-decoration" | "text-decoration-line" => (l.underline, l.strike) = (v.contains("underline"), v.contains("line-through")),
                "text-anchor" => l.anchor = match v.trim() { "middle" => 1, "end" => 2, _ => 0 },
                "dominant-baseline" | "alignment-baseline" => l.lower = match v.trim() { "middle" => 0.27, "central" => 0.35, "hanging" => 0.74, "text-before-edge" | "text-top" => 0.9, "text-after-edge" | "text-bottom" | "ideographic" => -0.2, _ => 0.0 },
                "marker" | "marker-start" | "marker-mid" | "marker-end" => {
                    let id = v.trim().strip_prefix("url(").and_then(|v| v.split(')').next()).map(|v| v.trim_matches(|c| c == '"' || c == '\'' || c == ' ').trim_start_matches('#').to_string());
                    for (i, end) in ["start", "mid", "end"].iter().enumerate() {
                        if k == "marker" || k.ends_with(end) {
                            l.marks[i] = id.clone();
                        }
                    }
                }
                "visibility" if v.trim() != "inherit" => l.visible = v.trim() == "visible",
                _ => {}
            }
        }
        if l.dash.iter().sum::<f32>() <= 0.0 {
            l.dash.clear();
        }
        l.share *= own_share;
        l
    }

    /// A setting that does not go to the children.
    fn own<'n>(&'n self, n: &'n Node, key: &str) -> Option<String> {
        let mut out = n.attr(key).map(str::to_string);
        let (name, class, id) = (local(n), n.attr("class").unwrap_or(""), n.attr("id").unwrap_or(""));
        for r in &self.rules {
            if (r.element.is_empty() || r.element == name) && (r.class.is_empty() || class.split_whitespace().any(|c| c == r.class)) && (r.id.is_empty() || r.id == id) {
                if let Some((_, v)) = r.set.iter().find(|(k, _)| k == key) {
                    out = Some(v.clone());
                }
            }
        }
        n.attr("style").map(declarations).and_then(|d| d.into_iter().find(|(k, _)| k == key)).map(|(_, v)| v).or(out)
    }

    fn named(&self, v: &str) -> Option<&'a Node> {
        let v = v.trim();
        let v = v.strip_prefix("url(").and_then(|v| v.split(')').next()).unwrap_or(v);
        self.ids.get(v.trim().trim_matches(|c| c == '"' || c == '\'').strip_prefix('#')?).copied()
    }

    fn num(&self, n: &Node, key: &str, whole: f32, em: f32) -> f32 {
        n.attr(key).and_then(|v| len(v, whole, em)).unwrap_or(0.0)
    }

    /// The outline of a basic shape.
    fn outline(&self, n: &Node, em: f32) -> Option<Vec<PathCmd>> {
        let (w, h) = self.size;
        let diagonal = (w * w + h * h).sqrt() / std::f32::consts::SQRT_2;
        let (x, y) = (|k: &str| self.num(n, k, w, em), |k: &str| self.num(n, k, h, em));
        let round = |cx: f32, cy: f32, rx: f32, ry: f32| {
            let mut p = vec![PathCmd::Move(cx + rx, cy)];
            ellipse((cx, cy), (rx, ry), 0.0, std::f32::consts::TAU, &mut p);
            p.push(PathCmd::Close);
            p
        };
        let points = |close: bool| {
            let v = numbers(n.attr("points").unwrap_or(""));
            let mut p: Vec<PathCmd> = v.chunks_exact(2).enumerate().map(|(i, p)| if i == 0 { PathCmd::Move(p[0], p[1]) } else { PathCmd::Line(p[0], p[1]) }).collect();
            if close && !p.is_empty() {
                p.push(PathCmd::Close);
            }
            p
        };
        let p = match local(n) {
            "path" => path_data(n.attr("d").unwrap_or("")),
            "rect" => {
                let (x0, y0, w, h) = (x("x"), y("y"), x("width"), y("height"));
                if w <= 0.0 || h <= 0.0 {
                    return None;
                }
                let r = |k: &str, whole: f32| n.attr(k).filter(|v| *v != "auto").and_then(|v| len(v, whole, em));
                let (rx, ry) = (r("rx", self.size.0), r("ry", self.size.1));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0).clamp(0.0, w / 2.0), ry.or(rx).unwrap_or(0.0).clamp(0.0, h / 2.0));
                if rx <= 0.0 || ry <= 0.0 {
                    vec![PathCmd::Move(x0, y0), PathCmd::Line(x0 + w, y0), PathCmd::Line(x0 + w, y0 + h), PathCmd::Line(x0, y0 + h), PathCmd::Close]
                } else {
                    use std::f32::consts::{FRAC_PI_2, PI};
                    let mut p = vec![PathCmd::Move(x0 + rx, y0), PathCmd::Line(x0 + w - rx, y0)];
                    ellipse((x0 + w - rx, y0 + ry), (rx, ry), -FRAC_PI_2, FRAC_PI_2, &mut p);
                    p.push(PathCmd::Line(x0 + w, y0 + h - ry));
                    ellipse((x0 + w - rx, y0 + h - ry), (rx, ry), 0.0, FRAC_PI_2, &mut p);
                    p.push(PathCmd::Line(x0 + rx, y0 + h));
                    ellipse((x0 + rx, y0 + h - ry), (rx, ry), FRAC_PI_2, FRAC_PI_2, &mut p);
                    p.push(PathCmd::Line(x0, y0 + ry));
                    ellipse((x0 + rx, y0 + ry), (rx, ry), PI, FRAC_PI_2, &mut p);
                    p.push(PathCmd::Close);
                    p
                }
            }
            "circle" => round(x("cx"), y("cy"), self.num(n, "r", diagonal, em), self.num(n, "r", diagonal, em)),
            "ellipse" => round(x("cx"), y("cy"), x("rx"), y("ry")),
            "line" => vec![PathCmd::Move(x("x1"), y("y1")), PathCmd::Line(x("x2"), y("y2"))],
            "polyline" => points(false),
            "polygon" => points(true),
            _ => return None,
        };
        let finite = p.iter().all(|c| match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => x.is_finite() && y.is_finite(),
            PathCmd::Quad(a, b, x, y) => [a, b, x, y].iter().all(|v| v.is_finite()),
            PathCmd::Cubic(a, b, c, d, x, y) => [a, b, c, d, x, y].iter().all(|v| v.is_finite()),
            PathCmd::Close => true,
        });
        (p.len() > 1 && finite).then_some(p)
    }

    fn node(&mut self, n: &'a Node, m: &Matrix, from: &Look, clips: &Clips, depth: usize) {
        if depth > MAX_DEPTH || self.budget == 0 {
            return;
        }
        self.budget -= 1;
        if self.own(n, "display").as_deref() == Some("none") {
            return;
        }
        let look = self.look(n, from);
        let m = then(self.own(n, "transform").map_or(PLAIN, |t| matrix(&t)), *m);
        let mut clips = clips.clone();
        let mut next = self.own(n, "clip-path").and_then(|v| self.named(&v)).filter(|c| local(c) == "clipPath");
        // A clip path can be inside another one.
        for _ in 0..8 {
            let Some(c) = next else { break };
            clips.push(self.clip_area(c, n, &m, &look, depth));
            next = self.own(c, "clip-path").and_then(|v| self.named(&v)).filter(|c| local(c) == "clipPath");
        }
        match local(n) {
            "g" | "a" => {
                for c in &n.children {
                    self.node(c, &m, &look, &clips, depth + 1);
                }
            }
            "switch" => {
                if let Some(c) = n.children.iter().find(|c| local(c) != "foreignObject" && c.attr("requiredExtensions").is_none_or(|v| v.trim().is_empty()) && c.attr("systemLanguage").is_none_or(|v| v.split(',').any(|v| v.trim().starts_with("en")))) {
                    self.node(c, &m, &look, &clips, depth + 1);
                }
            }
            "svg" => self.inner(n, None, &m, &look, &clips, depth),
            "use" => {
                let Some(target) = n.attr("href").or_else(|| n.attr_local("href")).and_then(|v| self.named(v)) else { return };
                let (x, y) = (self.num(n, "x", self.size.0, look.size), self.num(n, "y", self.size.1, look.size));
                let m = then([1.0, 0.0, 0.0, 1.0, x, y], m);
                if matches!(local(target), "symbol" | "svg") {
                    let look = self.look(target, &look);
                    self.inner(target, Some(n), &m, &look, &clips, depth);
                } else {
                    self.node(target, &m, &look, &clips, depth + 1);
                }
            }
            "image" => self.image(n, &m, &look, &clips),
            "text" => self.text(n, &m, &look, &clips),
            _ => {
                if let Some(p) = self.outline(n, look.size).filter(|_| look.visible) {
                    self.shape(&p, &m, &look, &clips);
                    if matches!(local(n), "path" | "line" | "polyline" | "polygon") && !self.in_pattern {
                        self.markers(&p, &m, &look, &clips);
                    }
                }
            }
        }
    }

    /// The children of a symbol or an inner picture, in the box that `at` (or the element itself) says.
    fn inner(&mut self, n: &'a Node, at: Option<&Node>, m: &Matrix, look: &Look, clips: &Clips, depth: usize) {
        let side = |k: &str, whole: f32| at.and_then(|a| a.attr(k)).or_else(|| n.attr(k)).and_then(|v| len(v, whole, look.size)).unwrap_or(whole);
        let (w, h) = (side("width", self.size.0), side("height", self.size.1));
        let (x, y) = if at.is_some() { (0.0, 0.0) } else { (self.num(n, "x", self.size.0, look.size), self.num(n, "y", self.size.1, look.size)) };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let view = n.attr("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).map(|v| [v[0], v[1], v[2], v[3]]);
        let to = [x, y, w, h];
        let step = view.map_or([1.0, 0.0, 0.0, 1.0, x, y], |v| fit(v, to, n.attr("preserveAspectRatio")));
        let mut clips = clips.clone();
        if self.own(n, "overflow").as_deref() != Some("visible") {
            clips.push((moved(&[PathCmd::Move(x, y), PathCmd::Line(x + w, y), PathCmd::Line(x + w, y + h), PathCmd::Line(x, y + h), PathCmd::Close], m), false));
        }
        let was = std::mem::replace(&mut self.size, view.map_or((w, h), |v| (v[2], v[3])));
        let m = then(step, *m);
        for c in &n.children {
            self.node(c, &m, look, &clips, depth + 1);
        }
        self.size = was;
    }

    /// The area of a clip path for element `n`.
    fn clip_area(&self, c: &'a Node, n: &Node, m: &Matrix, look: &Look, depth: usize) -> (Vec<PathCmd>, bool) {
        let mut m = then(c.attr("transform").map_or(PLAIN, matrix), *m);
        if c.attr("clipPathUnits") == Some("objectBoundingBox") {
            let b = self.outline(n, look.size).map_or([0.0, 0.0, 1.0, 1.0], |p| bounds(&p));
            m = then([b[2] - b[0], 0.0, 0.0, b[3] - b[1], b[0], b[1]], m);
        }
        let (mut out, mut even_odd) = (Vec::new(), false);
        for k in c.children.iter().take(2000).filter(|_| depth < MAX_DEPTH) {
            let mut m = then(k.attr("transform").map_or(PLAIN, matrix), m);
            let mut k = k;
            if local(k) == "use" {
                m = then([1.0, 0.0, 0.0, 1.0, self.num(k, "x", self.size.0, look.size), self.num(k, "y", self.size.1, look.size)], m);
                match k.attr("href").or_else(|| k.attr_local("href")).and_then(|v| self.named(v)) {
                    Some(t) => {
                        m = then(t.attr("transform").map_or(PLAIN, matrix), m);
                        k = t;
                    }
                    None => continue,
                }
            }
            if let Some(p) = self.outline(k, look.size) {
                even_odd |= self.look(k, look).clip_even_odd;
                out.extend(moved(&p, &m));
            }
        }
        if out.is_empty() {
            // An empty area shows nothing.
            out = vec![PathCmd::Move(-1.0, -1.0), PathCmd::Close];
        }
        (out, even_odd)
    }

    fn put(&mut self, op: Op, clips: &Clips) {
        if self.ops.len() >= MAX_OPS {
            return;
        }
        if *clips != self.clips {
            let same = clips.len() > self.clips.len() && clips.starts_with(&self.clips);
            let from = if same { self.clips.len() } else { 0 };
            if !same && !self.clips.is_empty() {
                self.ops.push(Op::Unclip);
            }
            self.ops.extend(clips[from..].iter().map(|(path, even_odd)| Op::Clip { path: path.clone(), even_odd: *even_odd }));
            self.clips = clips.clone();
        }
        self.ops.push(op);
    }

    fn shape(&mut self, own: &[PathCmd], m: &Matrix, look: &Look, clips: &Clips) {
        let path = moved(own, m);
        match &look.fill {
            Paint::None => {}
            Paint::Colour(c) => {
                let c = clear(*c, look.fill_share * look.share);
                if c >> 24 > 0 {
                    self.put(Op::Shape { path: path.clone(), even_odd: look.even_odd, fill: Some(Fill::Solid(c)), line: None }, clips);
                }
            }
            Paint::Named(id, other) => {
                let node = self.ids.get(id.as_str()).copied();
                if let Some(n) = node.filter(|n| local(n) == "pattern") {
                    self.pattern(n, own, &path, m, look, clips);
                }
                match (node.and_then(|n| self.gradient(n, own, m)), other) {
                    (Some(g), _) => self.blend(&g, &path, look, clips),
                    (None, Some(c)) => self.put(Op::Shape { path: path.clone(), even_odd: look.even_odd, fill: Some(Fill::Solid(clear(*c, look.fill_share * look.share))), line: None }, clips),
                    _ => {}
                }
            }
        }
        let ink = match &look.stroke {
            Paint::None => None,
            Paint::Colour(c) => Some(*c),
            // A line has one colour here: the middle one of its gradient.
            Paint::Named(id, other) => self.ids.get(id.as_str()).copied().and_then(|n| self.gradient(n, own, m)).and_then(|g| g.stops.get(g.stops.len() / 2).map(|s| s.1)).or(*other),
        };
        let k = grows(m);
        if let Some(c) = ink.map(|c| clear(c, look.stroke_share * look.share)).filter(|c| c >> 24 > 0 && look.width * k > 0.0) {
            let line = Line { color: c, width: look.width * k, dash: look.dash.iter().map(|d| d * k).collect(), round: look.round };
            self.put(Op::Shape { path, even_odd: look.even_odd, fill: None, line: Some(line) }, clips);
        }
    }

    /// The signs at the corners and the ends of a line: arrow heads, dots.
    fn markers(&mut self, own: &[PathCmd], m: &Matrix, look: &Look, clips: &Clips) {
        if look.marks.iter().all(Option::is_none) {
            return;
        }
        // Each corner with the way into it and the way out of it.
        let mut at: Vec<((f32, f32), (f32, f32), (f32, f32))> = Vec::new();
        let (mut here, mut start) = ((0.0, 0.0), (0.0, 0.0));
        let way = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0, b.1 - a.1);
        for c in own {
            let (first, last, end) = match *c {
                PathCmd::Move(x, y) => {
                    (here, start) = ((x, y), (x, y));
                    at.push((here, (0.0, 0.0), (0.0, 0.0)));
                    continue;
                }
                PathCmd::Line(x, y) => (way(here, (x, y)), way(here, (x, y)), (x, y)),
                PathCmd::Quad(a, b, x, y) => (way(here, (a, b)), way((a, b), (x, y)), (x, y)),
                PathCmd::Cubic(a, b, c, d, x, y) => {
                    let some = |v: (f32, f32), other: (f32, f32)| if v == (0.0, 0.0) { other } else { v };
                    (some(way(here, (a, b)), way(here, (c, d))), some(way((c, d), (x, y)), way((a, b), (x, y))), (x, y))
                }
                PathCmd::Close => (way(here, start), way(here, start), start),
            };
            if let Some(l) = at.last_mut() {
                l.2 = first;
            }
            at.push((end, last, (0.0, 0.0)));
            here = end;
        }
        let count = at.len();
        self.in_pattern = true;
        for (i, (p, into, out)) in at.into_iter().enumerate().take(20_000) {
            let which = if i == 0 { 0 } else if i + 1 == count { 2 } else { 1 };
            let Some(n) = look.marks[which].as_ref().and_then(|id| self.ids.get(id.as_str()).copied()).filter(|n| local(n) == "marker") else { continue };
            let unit = |v: (f32, f32)| { let d = v.0.hypot(v.1); if d > 0.0 { (v.0 / d, v.1 / d) } else { (0.0, 0.0) } };
            let (a, b) = (unit(into), unit(out));
            let along = |v: (f32, f32)| v.1.atan2(v.0).to_degrees();
            let turn = match n.attr("orient").unwrap_or("0") {
                "auto" => along((a.0 + b.0, a.1 + b.1)),
                "auto-start-reverse" => along((a.0 + b.0, a.1 + b.1)) + if which == 0 { 180.0 } else { 0.0 },
                v => v.trim_end_matches("deg").parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(0.0),
            };
            let k = if n.attr("markerUnits") == Some("userSpaceOnUse") { 1.0 } else { look.width };
            let side = |key: &str| n.attr(key).and_then(|v| len(v, 3.0, look.size)).unwrap_or(3.0);
            let (w, h) = (side("markerWidth"), side("markerHeight"));
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let view = n.attr("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
            let step = view.as_ref().map_or(PLAIN, |v| fit([v[0], v[1], v[2], v[3]], [0.0, 0.0, w, h], n.attr("preserveAspectRatio")));
            let hold = |key: &str, whole: f32| match n.attr(key).unwrap_or("0").trim() { "center" => whole / 2.0, "right" | "bottom" => whole, v => len(v, whole, look.size).unwrap_or(0.0) };
            let r = on(&step, hold("refX", w), hold("refY", h));
            let (s, c) = turn.to_radians().sin_cos();
            let place = then([1.0, 0.0, 0.0, 1.0, -r.0, -r.1], then([c * k, s * k, -s * k, c * k, p.0, p.1], *m));
            let mut clips = clips.clone();
            if !matches!(self.own(n, "overflow").as_deref(), Some("visible" | "auto")) {
                clips.push((moved(&[PathCmd::Move(0.0, 0.0), PathCmd::Line(w, 0.0), PathCmd::Line(w, h), PathCmd::Line(0.0, h), PathCmd::Close], &place), false));
            }
            let base = Look { fill: Paint::Colour(0xFF00_0000), stroke: Paint::None, width: 1.0, dash: Vec::new(), fill_share: 1.0, stroke_share: 1.0, marks: Default::default(), ..look.clone() };
            let base = self.look(n, &base);
            let place = then(step, place);
            for c in &n.children {
                self.node(c, &place, &base, &clips, MAX_DEPTH / 2);
            }
        }
        self.in_pattern = false;
    }

    /// Fills a path with copies of a small picture.
    fn pattern(&mut self, n: &'a Node, own: &[PathCmd], path: &[PathCmd], m: &Matrix, look: &Look, clips: &Clips) {
        let from = Some(n).into_iter().chain(n.attr("href").or_else(|| n.attr_local("href")).and_then(|v| self.named(v))).collect::<Vec<_>>();
        let get = |k: &str| from.iter().find_map(|n| n.attr(k));
        let b = bounds(own);
        let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
        let boxed = get("patternUnits") != Some("userSpaceOnUse");
        let (w, h) = if boxed { (1.0, 1.0) } else { self.size };
        let at = |k: &str, whole: f32| get(k).and_then(|v| len(v, whole, look.size)).unwrap_or(0.0);
        let mut t = [at("x", w), at("y", h), at("width", w), at("height", h)];
        if boxed {
            t = [b[0] + t[0] * bw, b[1] + t[1] * bh, t[2] * bw, t[3] * bh];
        }
        let Some(kids) = from.iter().find(|n| !n.children.is_empty()).filter(|_| t[2] > 0.0 && t[3] > 0.0 && !self.in_pattern) else { return };
        let turn = get("patternTransform").map_or(PLAIN, matrix);
        let det = turn[0] * turn[3] - turn[1] * turn[2];
        if det.abs() < 1e-9 {
            return;
        }
        // The box of the shape in the space of the copies.
        let back = |x: f32, y: f32| { let (x, y) = (x - turn[4], y - turn[5]); ((x * turn[3] - y * turn[2]) / det, (y * turn[0] - x * turn[1]) / det) };
        let c = [back(b[0], b[1]), back(b[2], b[1]), back(b[2], b[3]), back(b[0], b[3])];
        let ends = |f: fn(&(f32, f32)) -> f32, from: f32, step: f32| {
            let (low, high) = c.iter().map(f).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
            (((low - from) / step).floor(), ((high - from) / step).ceil())
        };
        let ((x0, x1), (y0, y1)) = (ends(|p| p.0, t[0], t[2]), ends(|p| p.1, t[1], t[3]));
        let m = then(turn, *m);
        let mut inside = clips.clone();
        inside.push((path.to_vec(), look.even_odd));
        let count = (x1 - x0) * (y1 - y0);
        if !(1.0..=4000.0).contains(&count) {
            return;
        }
        let view = get("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
        let step = match &view {
            Some(v) => fit([v[0], v[1], v[2], v[3]], [0.0, 0.0, t[2], t[3]], get("preserveAspectRatio")),
            None if get("patternContentUnits") == Some("objectBoundingBox") => [bw, 0.0, 0.0, bh, 0.0, 0.0],
            None => PLAIN,
        };
        let base = Look { fill: Paint::Colour(0xFF00_0000), stroke: Paint::None, share: look.share * look.fill_share, fill_share: 1.0, ..look.clone() };
        let children: Vec<&'a Node> = kids.children.iter().collect();
        // A pattern in a pattern stays out.
        self.in_pattern = true;
        for i in 0..(y1 - y0) as usize {
            for k in 0..(x1 - x0) as usize {
                let m = then(step, then([1.0, 0.0, 0.0, 1.0, t[0] + (x0 + k as f32) * t[2], t[1] + (y0 + i as f32) * t[3]], m));
                for c in &children {
                    self.node(c, &m, &base, &inside, MAX_DEPTH / 2);
                }
            }
        }
        self.in_pattern = false;
    }

    /// The gradient of an element for the shape `own`, in points of the picture.
    fn gradient(&self, n: &'a Node, own: &[PathCmd], m: &Matrix) -> Option<Gradient> {
        // A gradient can take its settings and its colours from another one.
        let mut chain = vec![n];
        while let Some(next) = chain.last().and_then(|n| n.attr("href").or_else(|| n.attr_local("href"))).and_then(|v| self.named(v)).filter(|_| chain.len() < 10) {
            chain.push(next);
        }
        let get = |k: &str| chain.iter().find_map(|n| n.attr(k));
        let round = match local(n) {
            "linearGradient" => false,
            "radialGradient" => true,
            _ => return None,
        };
        let mut stops: Vec<(f32, u32)> = Vec::new();
        for s in chain.iter().find(|n| n.children.iter().any(|c| local(c) == "stop"))?.children.iter().filter(|c| local(c) == "stop").take(200) {
            let share = |v: String| if let Some(p) = v.strip_suffix('%') { p.trim().parse::<f32>().ok().map(|v| v / 100.0) } else { v.trim().parse().ok() };
            let at = s.attr("offset").and_then(|v| share(v.to_string())).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0).max(stops.last().map_or(0.0, |s| s.0));
            let c = self.own(s, "stop-color").and_then(|v| colour(&v)).unwrap_or(0xFF00_0000);
            stops.push((at, clear(c, self.own(s, "stop-opacity").and_then(share).unwrap_or(1.0))));
        }
        let boxed = get("gradientUnits") != Some("userSpaceOnUse");
        let b = bounds(own);
        let mut m = *m;
        if boxed {
            if b[2] <= b[0] || b[3] <= b[1] {
                return None;
            }
            m = then([b[2] - b[0], 0.0, 0.0, b[3] - b[1], b[0], b[1]], m);
        }
        m = then(get("gradientTransform").map_or(PLAIN, matrix), m);
        let (w, h) = if boxed { (1.0, 1.0) } else { self.size };
        let at = |k: &str, usual: f32, whole: f32| get(k).and_then(|v| len(v, whole, 16.0)).unwrap_or(usual * whole);
        let kind = if round {
            Kind::Round { mid: (at("cx", 0.5, w), at("cy", 0.5, h)), r: at("r", 0.5, if boxed { 1.0 } else { ((w * w + h * h) / 2.0).sqrt() }), m }
        } else {
            let (x1, y1, x2, y2) = (at("x1", 0.0, w), at("y1", 0.0, h), at("x2", 1.0, w), at("y2", 0.0, h));
            let (dx, dy) = (x2 - x1, y2 - y1);
            let (d, det) = (dx * dx + dy * dy, m[0] * m[3] - m[1] * m[2]);
            if d <= 0.0 || det == 0.0 {
                return Some(Gradient { stops: vec![*stops.last()?], kind: Kind::Line { from: (0.0, 0.0), to: (1.0, 0.0) } });
            }
            // The share of the way grows evenly along (gx, gy) also when the space is turned or stretched.
            let (gx, gy) = ((dx * m[3] - dy * m[1]) / det / d, (dy * m[0] - dx * m[2]) / det / d);
            let g = gx * gx + gy * gy;
            let from = on(&m, x1, y1);
            Kind::Line { from, to: (from.0 + gx / g, from.1 + gy / g) }
        };
        (!stops.is_empty()).then_some(Gradient { stops, kind })
    }

    /// Fills a path with a gradient. A metafile knows only an even change from one colour to another, so others are done in parts.
    fn blend(&mut self, g: &Gradient, path: &[PathCmd], look: &Look, clips: &Clips) {
        let share = look.fill_share * look.share;
        let stops: Vec<(f32, u32)> = g.stops.iter().map(|s| (s.0, clear(s.1, share))).collect();
        let (Some(first), Some(last)) = (stops.first().copied(), stops.last().copied()) else { return };
        let area = |fill: Fill| Op::Shape { path: path.to_vec(), even_odd: look.even_odd, fill: Some(fill), line: None };
        if stops.len() == 1 {
            return self.put(area(Fill::Solid(last.1)), clips);
        }
        let solid = stops.iter().all(|s| s.1 >> 24 == 255);
        let mut inside = clips.clone();
        match &g.kind {
            Kind::Line { from, to } => {
                let at = |t: f32| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                if stops.len() == 2 && last.0 > first.0 {
                    return self.put(area(Fill::Linear { from: at(first.0), to: at(last.0), a: first.1, b: last.1 }), clips);
                }
                inside.push((path.to_vec(), look.even_odd));
                let b = bounds(path);
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let d = dx * dx + dy * dy;
                // How far the box goes along the way of the gradient and across it.
                let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| ((x - from.0, y - from.1), 0)).map(|((x, y), _)| ((x * dx + y * dy) / d, (y * dx - x * dy) / d));
                let low = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MAX, f32::min) - 0.01;
                let high = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max) + 0.01;
                let (t0, t1, s0, s1) = (low(|c| c.0), high(|c| c.0), low(|c| c.1), high(|c| c.1));
                let on = |t: f32, s: f32| (from.0 + dx * t - dy * s, from.1 + dy * t + dx * s);
                let band = |a: f32, b: f32| {
                    let p = [on(a, s0), on(b, s0), on(b, s1), on(a, s1)];
                    vec![PathCmd::Move(p[0].0, p[0].1), PathCmd::Line(p[1].0, p[1].1), PathCmd::Line(p[2].0, p[2].1), PathCmd::Line(p[3].0, p[3].1), PathCmd::Close]
                };
                for (i, w) in stops.windows(2).enumerate() {
                    let start = if i == 0 { t0.min(w[0].0) } else { w[0].0 };
                    // A solid part goes on to the end, so that no gap shows between two parts.
                    let end = if solid || i + 2 == stops.len() { t1.max(w[1].0) } else { w[1].0 };
                    if end <= t0 || start >= t1 || end <= start {
                        continue;
                    }
                    let fill = if w[1].0 - w[0].0 < 1e-4 { Fill::Solid(w[1].1) } else { Fill::Linear { from: at(w[0].0), to: at(w[1].0), a: w[0].1, b: w[1].1 } };
                    self.put(Op::Shape { path: band(start.max(t0), end.min(t1)), even_odd: false, fill: Some(fill), line: None }, &inside);
                }
            }
            Kind::Round { mid, r, m } => {
                inside.push((path.to_vec(), look.even_odd));
                let ring = |share: f32| {
                    let r = r * share;
                    let mut p = vec![PathCmd::Move(mid.0 + r, mid.1)];
                    ellipse(*mid, (r, r), 0.0, std::f32::consts::TAU, &mut p);
                    p.push(PathCmd::Close);
                    moved(&p, m)
                };
                let shade = |t: f32| {
                    let k = stops.iter().position(|s| s.0 >= t);
                    match k {
                        None => last.1,
                        Some(0) => first.1,
                        Some(k) => {
                            let (a, b) = (stops[k - 1], stops[k]);
                            let s = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 1.0 };
                            let mix = |bit: u32| (((a.1 >> bit & 255) as f32 * (1.0 - s) + (b.1 >> bit & 255) as f32 * s).round() as u32) << bit;
                            mix(24) | mix(16) | mix(8) | mix(0)
                        }
                    }
                };
                let (mut outside, mut even_odd) = (path.to_vec(), look.even_odd);
                if !solid {
                    // What is round the last ring only.
                    let b = bounds(path);
                    outside = vec![PathCmd::Move(b[0], b[1]), PathCmd::Line(b[2], b[1]), PathCmd::Line(b[2], b[3]), PathCmd::Line(b[0], b[3]), PathCmd::Close];
                    outside.extend(ring(1.0));
                    even_odd = true;
                }
                self.put(Op::Shape { path: outside, even_odd, fill: Some(Fill::Solid(last.1)), line: None }, &inside);
                for k in (1..=RINGS).rev() {
                    let mut p = ring(k as f32 / RINGS as f32);
                    if !solid && k > 1 {
                        p.extend(ring((k - 1) as f32 / RINGS as f32));
                    }
                    self.put(Op::Shape { path: p, even_odd: true, fill: Some(Fill::Solid(shade((k as f32 - 0.5) / RINGS as f32))), line: None }, &inside);
                }
            }
        }
    }

    /// A picture in the picture. Only one that the file itself holds.
    fn image(&mut self, n: &Node, m: &Matrix, look: &Look, clips: &Clips) {
        let Some(data) = n.attr("href").or_else(|| n.attr_local("href")).and_then(|v| v.trim().strip_prefix("data:")).and_then(|v| v.split_once(";base64,")).filter(|_| look.visible) else { return };
        let Some(bytes) = crate::docs::html::base64_decode(data.1) else { return };
        let Some((w, h)) = crate::office_logic::picture_size(&bytes).filter(|s| s.0 > 0 && s.1 > 0) else { return };
        let (w, h) = (w as f32, h as f32);
        let side = |k: &str, whole: f32| n.attr(k).and_then(|v| len(v, whole, look.size)).filter(|v| *v > 0.0);
        let (bw, bh) = match (side("width", self.size.0), side("height", self.size.1)) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, a * h / w),
            (None, Some(b)) => (b * w / h, b),
            _ => (w, h),
        };
        let to = [self.num(n, "x", self.size.0, look.size), self.num(n, "y", self.size.1, look.size), bw, bh];
        let m = then(fit([0.0, 0.0, w, h], to, n.attr("preserveAspectRatio")), *m);
        let p = on(&m, 0.0, 0.0);
        self.put(Op::File { bytes, at: [p.0, p.1, m[0] * w, m[1] * w, m[2] * h, m[3] * h] }, clips);
    }

    fn text(&mut self, n: &'a Node, m: &Matrix, look: &Look, clips: &Clips) {
        // Pieces with one look that follow each other are placed by a guess of the width of their letters.
        let mut pieces: Vec<(Place, String, Look)> = Vec::new();
        let start = Place { x: Some(numbers_of(n, "x", self.size.0, look.size)).filter(|v| !v.is_empty()).or(Some(vec![0.0])), y: Some(first(n, "y", self.size.1, look.size).unwrap_or(0.0)), dx: first(n, "dx", self.size.0, look.size).unwrap_or(0.0), dy: first(n, "dy", self.size.1, look.size).unwrap_or(0.0), steps: later(n, self.size.0, look.size) };
        self.pieces(n, look, start, &mut pieces, 0);
        let (mut x, mut y) = (0.0, 0.0);
        let mut i = 0;
        while i < pieces.len() {
            let to = pieces.iter().skip(i + 1).position(|p| p.0.x.is_some()).map_or(pieces.len(), |k| i + 1 + k);
            let width = |s: &str, l: &Look| s.chars().map(|c| if matches!(c, 'i' | 'l' | 'j' | '.' | ',' | '\'' | '|' | '!' | ':' | ';') { 0.28 } else if matches!(c, 'm' | 'w' | 'M' | 'W') { 0.83 } else if c == ' ' { 0.28 } else if c.is_uppercase() { 0.68 } else if c as u32 > 0x2E80 { 1.0 } else { 0.55 }).sum::<f32>() * l.size;
            let all: f32 = pieces[i..to].iter().map(|p| width(&p.1, &p.2)).sum();
            let alone = to == i + 1;
            for k in i..to {
                let (at, s, l) = &pieces[k];
                if let Some(v) = &at.x {
                    x = v.first().copied().unwrap_or(0.0) - if alone { 0.0 } else { all * f32::from(l.anchor) / 2.0 };
                }
                x += at.dx;
                y = at.y.unwrap_or(y) + at.dy;
                let (s, l) = (s.trim_matches('\n'), l.clone());
                let color = match &l.fill {
                    Paint::Colour(c) => Some(*c),
                    Paint::Named(id, other) => self.ids.get(id.as_str()).copied().and_then(|n| self.gradient(n, &[PathCmd::Move(0.0, 0.0), PathCmd::Line(1.0, 1.0)], m)).and_then(|g| g.stops.first().map(|s| s.1)).or(*other),
                    Paint::None => match &l.stroke { Paint::Colour(c) => Some(*c), _ => None },
                };
                if let Some(c) = color.map(|c| clear(c, l.fill_share * l.share)).filter(|c| c >> 24 > 0 && l.visible && !s.trim().is_empty() && l.size > 0.0) {
                    let p = on(m, x, y + l.size * l.lower);
                    let (along, up) = (m[0].hypot(m[1]), m[2].hypot(m[3]).max(1e-6));
                    self.put(
                        Op::Text(Words {
                            text: s.to_string(),
                            x: p.0,
                            y: p.1,
                            align: if alone { l.anchor } else { 0 },
                            hold: 0,
                            size: l.size * up,
                            stretch: (along / up).clamp(0.05, 20.0),
                            turn: m[1].atan2(m[0]).to_degrees(),
                            font: l.font.clone(),
                            bold: l.bold,
                            italic: l.italic,
                            underline: l.underline,
                            strike: l.strike,
                            color: c,
                            steps: Vec::new(),
                        }),
                        clips,
                    );
                }
                x += width(s, &l);
            }
            i = to;
        }
    }

    fn pieces(&self, n: &'a Node, look: &Look, mut at: Place, out: &mut Vec<(Place, String, Look)>, depth: usize) {
        for item in &n.order {
            match item {
                Item::Text(t) => {
                    // All white space counts as one space.
                    let mut s = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !s.is_empty() || !t.is_empty() {
                        if t.starts_with(char::is_whitespace) && at.x.is_none() && !out.is_empty() && !out.last().is_some_and(|p| p.1.ends_with(' ')) {
                            s.insert(0, ' ');
                        }
                        if t.ends_with(char::is_whitespace) && !s.ends_with(' ') && !s.is_empty() {
                            s.push(' ');
                        }
                    }
                    if !s.is_empty() && out.len() < 20_000 {
                        let mut now = std::mem::take(&mut at);
                        // Each number after the first one is for one more letter.
                        let many = now.x.as_ref().map_or(0, Vec::len).max(now.steps.len() + usize::from(!now.steps.is_empty()));
                        let letters = s.chars().count();
                        if many > 1 && letters > 1 && letters < 5000 {
                            let xs = now.x.take().unwrap_or_default();
                            let steps = std::mem::take(&mut now.steps);
                            for (i, (at, c)) in s.char_indices().enumerate() {
                                let x = xs.get(i).map(|x| vec![*x]);
                                let first = i == 0;
                                let place = Place { x, y: now.y.filter(|_| first), dx: if first { now.dx } else { steps.get(i - 1).copied().unwrap_or(0.0) }, dy: if first { now.dy } else { 0.0 }, steps: Vec::new() };
                                if i + 1 >= many {
                                    out.push((place, s[at..].to_string(), look.clone()));
                                    break;
                                }
                                out.push((place, c.to_string(), look.clone()));
                            }
                        } else {
                            out.push((now, s, look.clone()));
                        }
                    }
                }
                Item::Child(i) => {
                    let Some(c) = n.children.get(*i).filter(|c| matches!(local(c), "tspan" | "a" | "textPath") && depth < MAX_DEPTH) else { continue };
                    let l = self.look(c, look);
                    let x = Some(numbers_of(c, "x", self.size.0, l.size)).filter(|v| !v.is_empty());
                    let was = std::mem::take(&mut at);
                    let own = Place {
                        x: x.or(was.x),
                        y: first(c, "y", self.size.1, l.size).or(was.y),
                        dx: was.dx + first(c, "dx", self.size.0, l.size).unwrap_or(0.0),
                        dy: was.dy + first(c, "dy", self.size.1, l.size).unwrap_or(0.0),
                        steps: later(c, self.size.0, l.size),
                    };
                    let count = out.len();
                    self.pieces(c, &l, own.clone(), out, depth + 1);
                    if out.len() == count {
                        at = own;
                    }
                }
            }
        }
    }
}

/// Where a piece of text starts, when the file says it: the places of its letters, its base line, and steps from there.
#[derive(Clone, Default)]
struct Place {
    x: Option<Vec<f32>>,
    y: Option<f32>,
    dx: f32,
    dy: f32,
    /// The steps before the letters after the first one.
    steps: Vec<f32>,
}

fn numbers_of(n: &Node, key: &str, whole: f32, em: f32) -> Vec<f32> {
    n.attr(key).map_or(Vec::new(), |v| v.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| len(v, whole, em)).collect())
}

fn first(n: &Node, key: &str, whole: f32, em: f32) -> Option<f32> {
    numbers_of(n, key, whole, em).first().copied()
}

/// The steps along the line before the second letter and those after it.
fn later(n: &Node, whole: f32, em: f32) -> Vec<f32> {
    numbers_of(n, "dx", whole, em).into_iter().skip(1).collect()
}

struct Gradient {
    stops: Vec<(f32, u32)>,
    kind: Kind,
}

enum Kind {
    Line { from: (f32, f32), to: (f32, f32) },
    Round { mid: (f32, f32), r: f32, m: Matrix },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(body: &str) -> Vec<Op> {
        let x = format!("<?xml version=\"1.0\"?><!-- a > b --><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\">{body}</svg>");
        assert!(is_svg(x.as_bytes()));
        play(x.as_bytes()).unwrap().ops
    }

    fn fills(o: &[Op]) -> Vec<u32> {
        o.iter().filter_map(|o| match o { Op::Shape { fill: Some(Fill::Solid(c)), .. } => Some(*c), _ => None }).collect()
    }

    #[test]
    fn what_is_an_svg() {
        assert!(is_svg(b"\xEF\xBB\xBF<!DOCTYPE svg [<!ENTITY a \"<b>\">]>\n<svg:svg/>"));
        assert!(!is_svg(b"<html><svg/></html>") && !is_svg(b"svg") && !is_svg(b"") && !is_svg(b"<") && !is_svg(b"<!--"));
    }

    #[test]
    fn size_and_space() {
        let p = play(b"<svg viewBox=\"10 10 20 10\" width=\"4in\"><rect x=\"10\" y=\"10\" width=\"20\" height=\"10\"/></svg>").unwrap();
        assert_eq!((p.w, p.h), (288.0, 144.0));
        let Op::Shape { path, .. } = &p.ops[0] else { panic!() };
        assert_eq!((path[0], path[2]), (PathCmd::Move(0.0, 0.0), PathCmd::Line(288.0, 144.0)));
    }

    #[test]
    fn looks_come_from_attributes_rules_and_style() {
        let o = ops("<style>.a{fill:#00f} #b , g.c{fill:rgb(0,128,0)}</style><g fill=\"red\" opacity=\"0.5\"><rect width=\"1\" height=\"1\"/><rect class=\"x a\" width=\"1\" height=\"1\"/>\
                     <rect id=\"b\" class=\"a\" width=\"1\" height=\"1\"/><rect style=\"fill:white;fill-opacity:.5\" class=\"a\" width=\"1\" height=\"1\"/><g display=\"none\"><rect width=\"1\" height=\"1\"/></g></g>");
        assert_eq!(fills(&o), [0x80FF_0000, 0x8000_00FF, 0x8000_8000, 0x40FF_FFFF]);
    }

    #[test]
    fn copies_clips_and_lines() {
        let o = ops("<defs><g id=\"g\"><circle r=\"5\" fill=\"none\" stroke=\"#123\" stroke-width=\"2\" stroke-dasharray=\"4 2\"/></g><clipPath id=\"c\"><rect width=\"10\" height=\"10\"/></clipPath></defs>\
                     <use xlink:href=\"#g\" x=\"10\" transform=\"scale(2)\" clip-path=\"url(#c)\"/><rect width=\"3\" height=\"3\"/>");
        assert!(matches!(&o[0], Op::Clip { path, .. } if path[2] == PathCmd::Line(15.0, 15.0)));
        let Op::Shape { path, line: Some(l), fill: None, .. } = &o[1] else { panic!("{o:?}") };
        assert_eq!((path[0], l.width, l.dash.as_slice(), l.color), (PathCmd::Move(22.5, 0.0), 3.0, &[6.0, 3.0][..], 0xFF11_2233));
        assert!(matches!(o[2], Op::Unclip));
    }

    #[test]
    fn gradients() {
        let g = |stops: &str| ops(&format!("<linearGradient id=\"s\">{stops}</linearGradient><linearGradient id=\"a\" href=\"#s\" x1=\"0\" x2=\"0\" y2=\"1\"/><rect width=\"80\" height=\"40\" fill=\"url(#a)\"/>"));
        let o = g("<stop stop-color=\"red\"/><stop offset=\"100%\" stop-color=\"blue\"/>");
        assert!(matches!(&o[0], Op::Shape { fill: Some(Fill::Linear { from, to, a: 0xFFFF_0000, b: 0xFF00_00FF }), .. } if from.1 == 0.0 && (to.1 - 30.0).abs() < 0.01 && to.0.abs() < 0.01));
        // Three colours: two parts inside the shape.
        let o = g("<stop stop-color=\"red\"/><stop offset=\".5\" stop-color=\"lime\"/><stop offset=\"1\" stop-color=\"blue\"/>");
        assert_eq!((o.len(), matches!(o[0], Op::Clip { .. })), (3, true));
        let o = ops("<radialGradient id=\"a\"><stop stop-color=\"#fff\"/><stop offset=\"1\"/></radialGradient><rect width=\"80\" height=\"40\" fill=\"url(#a)\"/><rect fill=\"url(#none) red\" width=\"1\" height=\"1\"/>");
        let f = fills(&o);
        assert_eq!((f.len(), f[0], *f.last().unwrap()), (RINGS + 2, 0xFF00_0000, 0xFFFF_0000));
    }

    #[test]
    fn words() {
        let o = ops("<text x=\"10\" y=\"20\" font-size=\"20\" text-anchor=\"middle\" transform=\"rotate(90)\">A <tspan x=\"5\" dy=\"4\" font-weight=\"700\" fill=\"red\">b\n c</tspan></text>");
        let t: Vec<&Words> = o.iter().filter_map(|o| match o { Op::Text(t) => Some(t), _ => None }).collect();
        assert_eq!((t[0].text.as_str(), t[0].size, t[0].align, t[0].turn), ("A ", 15.0, 1, 90.0));
        assert_eq!((t[1].text.as_str(), t[1].bold, t[1].color), ("b c", true, 0xFFFF_0000));
        assert!((t[1].x + 18.0).abs() < 0.01 && (t[1].y - 3.75).abs() < 0.01, "{t:?}");
    }

    #[test]
    fn letters_patterns_and_size() {
        let o = ops("<text y=\"9\" x=\"1 5\">abc</text>");
        let t: Vec<(&str, f32)> = o.iter().filter_map(|o| match o { Op::Text(t) => Some((t.text.as_str(), t.x)), _ => None }).collect();
        assert_eq!(t, [("a", 0.75), ("bc", 3.75)]);
        let o = ops("<pattern id=\"p\" width=\".5\" height=\"10\" patternUnits=\"userSpaceOnUse\"/><pattern id=\"q\" width=\".5\" height=\".5\"><rect width=\"4\" height=\"4\" fill=\"url(#q)\"/><rect width=\"4\" height=\"4\" fill=\"red\"/></pattern><rect width=\"20\" height=\"20\" fill=\"url(#q)\"/><rect width=\"20\" height=\"20\" fill=\"url(#p)\"/>");
        assert_eq!(fills(&o), [0xFFFF_0000; 4]);
        let x = b"<svg><rect x=\"40\" y=\"8\" width=\"20\" height=\"4\"/></svg>";
        let p = play(x).unwrap();
        assert_eq!((p.w, p.h, size(x)), (15.0, 3.0, Some((15.0, 3.0))));
        assert!(matches!(&p.ops[0], Op::Shape { path, .. } if path[0] == PathCmd::Move(0.0, 0.0)));
    }

    #[test]
    fn arrow_heads() {
        let o = ops("<marker id=\"a\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"4\" markerHeight=\"4\" orient=\"auto\"><path d=\"M0 0L10 5L0 10z\"/></marker><path d=\"M10 10V50\" stroke=\"red\" stroke-width=\"2\" marker-end=\"url(#a)\"/>");
        let Op::Shape { path, fill: Some(Fill::Solid(0xFF00_0000)), .. } = &o[3] else { panic!("{o:?}") };
        let PathCmd::Line(x, y) = path[1] else { panic!() };
        // The point of the arrow is at the end of the line.
        assert!((x - 7.5).abs() < 0.01 && (y - 37.5).abs() < 0.01, "{path:?}");
    }

    #[test]
    fn copies_of_copies_end() {
        let mut x = String::from("<g id=\"a0\"><rect width=\"1\" height=\"1\"/></g>");
        for i in 0..30 {
            x += &format!("<g id=\"a{}\"><use href=\"#a{i}\"/><use href=\"#a{i}\"/><use href=\"#a{}\"/></g>", i + 1, i + 1);
        }
        assert!(ops(&x).len() <= MAX_OPS);
    }
}
