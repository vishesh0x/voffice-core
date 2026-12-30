//! Places and outlines of the shapes of OpenDocument files: `draw:transform`, `draw:enhanced-geometry` with its formulas,
//! `svg:d` and `draw:points`. An outline is given in shares of the box of the shape.

use crate::slides::geom::{arc_cubics, backward, custom_spec, PathCmd, SubPath};
use crate::slides::style::odf_len_pt;
use crate::xml::Node;
use std::collections::HashMap;

type Pt = (f32, f32);

/// The most steps of an outline and the deepest formula, so that a bad file cannot take all the time.
const MAX_STEPS: usize = 200_000;
const MAX_DEPTH: usize = 40;

/// Where a shape stands: its box in points before it is turned about its middle, and the turn in degrees, clockwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub turn: f32,
    /// The transform mirrors the shape top to bottom.
    pub flip: bool,
}

fn len(n: &Node, a: &str) -> f32 {
    n.attr(a).and_then(odf_len_pt).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1.0e6, 1.0e6)
}

/// The place of a shape with a box (`svg:x`, `svg:width` and `draw:transform`).
pub(crate) fn place(n: &Node) -> Place {
    let (w, h) = (len(n, "svg:width").max(0.0), len(n, "svg:height").max(0.0));
    let m = n.attr("draw:transform").map(matrix).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    // A shape with a transform has its place there; the plain place is moved by it too.
    let (x, y) = (len(n, "svg:x"), len(n, "svg:y"));
    let on = |p: Pt| (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5]);
    let c = on((x + w / 2.0, y + h / 2.0));
    let (sx, sy) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
    let (w, h) = (w * if sx > 0.0 { sx } else { 1.0 }, h * if sy > 0.0 { sy } else { 1.0 });
    let flip = m[0] * m[3] - m[1] * m[2] < 0.0;
    let turn = if n.attr("draw:transform").is_some() { m[1].atan2(m[0]).to_degrees() } else { 0.0 };
    // A shape that its own geometry mirrors once turns the other way: LibreOffice mirrors it after the turn.
    let mirrored = |a: &str| n.child("draw:enhanced-geometry").and_then(|e| e.attr(a)) == Some("true");
    let turn = if mirrored("draw:mirror-horizontal") != mirrored("draw:mirror-vertical") { -turn } else { turn };
    let turn = if turn.abs() < 0.01 { 0.0 } else { turn.rem_euclid(360.0) };
    Place { x: c.0 - w / 2.0, y: c.1 - h / 2.0, w, h, turn, flip }
}

/// The matrix (a b c d e f, as in SVG) of a `draw:transform`. Its steps are done from left to right, and it turns against
/// the clock.
fn matrix(t: &str) -> [f32; 6] {
    let mut m = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = t;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim().to_string();
        let Some(close) = rest[open..].find(')') else { break };
        let v: Vec<&str> = rest[open + 1..open + close].split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
        rest = &rest[open + close + 1..];
        let num = |i: usize| v.get(i).and_then(|s| s.parse::<f32>().ok()).filter(|v| v.is_finite());
        let size = |i: usize| v.get(i).and_then(|s| odf_len_pt(s)).filter(|v| v.is_finite()).unwrap_or(0.0);
        let step = match name.as_str() {
            "rotate" => {
                let (s, c) = num(0).unwrap_or(0.0).sin_cos();
                [c, -s, s, c, 0.0, 0.0]
            }
            "translate" => [1.0, 0.0, 0.0, 1.0, size(0), size(1)],
            "scale" => {
                let x = num(0).unwrap_or(1.0);
                [x, 0.0, 0.0, num(1).unwrap_or(x), 0.0, 0.0]
            }
            "skewX" => [1.0, 0.0, num(0).unwrap_or(0.0).tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, num(0).unwrap_or(0.0).tan(), 0.0, 1.0, 0.0, 0.0],
            "matrix" => [num(0).unwrap_or(1.0), num(1).unwrap_or(0.0), num(2).unwrap_or(0.0), num(3).unwrap_or(1.0), size(4), size(5)],
            _ => continue,
        };
        // What was done before goes through the new step.
        m = [
            step[0] * m[0] + step[2] * m[1],
            step[1] * m[0] + step[3] * m[1],
            step[0] * m[2] + step[2] * m[3],
            step[1] * m[2] + step[3] * m[3],
            step[0] * m[4] + step[2] * m[5] + step[4],
            step[1] * m[4] + step[3] * m[5] + step[5],
        ];
    }
    if m.iter().all(|v| v.is_finite()) { m } else { [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] }
}

fn view_box(n: &Node) -> Option<[f32; 4]> {
    let v: Vec<f32> = n.attr("svg:viewBox")?.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|t| t.parse().ok()).collect();
    <[f32; 4]>::try_from(v).ok().filter(|v| v.iter().all(|x| x.is_finite()))
}

fn scaled(cmds: Vec<PathCmd>, f: impl Fn(Pt) -> Pt) -> Vec<PathCmd> {
    cmds.into_iter()
        .map(|c| match c {
            PathCmd::Move(x, y) => {
                let p = f((x, y));
                PathCmd::Move(p.0, p.1)
            }
            PathCmd::Line(x, y) => {
                let p = f((x, y));
                PathCmd::Line(p.0, p.1)
            }
            PathCmd::Cubic(a, b, c, d, x, y) => {
                let (p, q, r) = (f((a, b)), f((c, d)), f((x, y)));
                PathCmd::Cubic(p.0, p.1, q.0, q.1, r.0, r.1)
            }
            PathCmd::Quad(a, b, x, y) => {
                let (p, r) = (f((a, b)), f((x, y)));
                PathCmd::Quad(p.0, p.1, r.0, r.1)
            }
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

/// The outline of a `draw:path`, `draw:polygon`, `draw:polyline` or a connector with its own path, as the name of a geometry.
pub(crate) fn drawn(n: &Node) -> Option<String> {
    let vb = view_box(n)?;
    let cmds = match (n.attr("svg:d"), n.attr("draw:points")) {
        (Some(d), _) => path_data(d),
        (None, Some(p)) => {
            let v: Vec<f32> = p.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|t| t.parse().ok()).take(MAX_STEPS).collect();
            let mut out: Vec<PathCmd> = v.chunks_exact(2).enumerate().map(|(i, p)| if i == 0 { PathCmd::Move(p[0], p[1]) } else { PathCmd::Line(p[0], p[1]) }).collect();
            if n.name == "draw:polygon" {
                out.push(PathCmd::Close);
            }
            out
        }
        _ => return None,
    };
    if cmds.len() < 2 {
        return None;
    }
    let share = |v: f32, from: f32, size: f32| if size.abs() > 1e-6 { (v - from) / size } else { 0.0 };
    let cmds = scaled(cmds, |p| (share(p.0, vb[0], vb[2]), share(p.1, vb[1], vb[3])));
    let fill = n.name != "draw:polyline" && n.name != "draw:connector" && cmds.contains(&PathCmd::Close);
    Some(custom_spec(&[SubPath { cmds, fill, stroke: true, shade: 0 }]))
}

/// The way of a connector as a geometry, where it starts from the corner of its box, and the size of the box (points).
pub(crate) fn way(n: &Node) -> Option<(String, Pt, Pt)> {
    const UNIT: f32 = 72.0 / 2540.0;
    let vb = view_box(n)?;
    let spec = drawn(n)?;
    let cmds = path_data(n.attr("svg:d")?);
    let PathCmd::Move(x, y) = *cmds.first()? else { return None };
    // A way that is straight across or down has a box with no size there; its path is in shares, so it needs one.
    if vb[2] <= 1.0 || vb[3] <= 1.0 {
        return None;
    }
    Some((spec, ((x - vb[0]) * UNIT, (y - vb[1]) * UNIT), (vb[2] * UNIT, vb[3] * UNIT)))
}

/// A part of an ellipse: a pie, a segment or an arc. None: all of it.
pub(crate) fn pie(n: &Node, w: f32, h: f32) -> Option<String> {
    let kind = n.attr("draw:kind").filter(|k| matches!(*k, "section" | "cut" | "arc"))?;
    let angle = |a: &str| n.attr(a).and_then(|v| v.trim_end_matches("deg").parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
    // The file counts against the clock.
    let (from, to) = (-angle("draw:start-angle"), -angle("draw:end-angle"));
    let mut sweep = (from - to).rem_euclid(360.0);
    if sweep == 0.0 {
        sweep = 360.0;
    }
    let real = |d: f32| {
        let a = d.to_radians();
        (a.sin() * w.max(0.01)).atan2(a.cos() * h.max(0.01))
    };
    let t = if w > 0.0 && h > 0.0 { real(from) } else { from.to_radians() };
    let mut cmds = vec![PathCmd::Move(0.5 + 0.5 * t.cos(), 0.5 + 0.5 * t.sin())];
    ellipse((0.5, 0.5), (0.5, 0.5), t, -sweep.to_radians(), &mut cmds);
    if kind == "section" {
        cmds.push(PathCmd::Line(0.5, 0.5));
    }
    if kind != "arc" {
        cmds.push(PathCmd::Close);
    }
    Some(custom_spec(&[SubPath { cmds, fill: kind != "arc", stroke: true, shade: 0 }]))
}

/// A polygon with equal sides, or a star.
pub(crate) fn regular(n: &Node) -> Option<String> {
    let corners = n.attr("draw:corners")?.parse::<usize>().ok()?.clamp(3, 500);
    let star = n.attr("draw:concave") == Some("true");
    let inner = 1.0 - n.attr("draw:sharpness").and_then(|v| v.strip_suffix('%')?.parse::<f32>().ok()).unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
    let count = if star { corners * 2 } else { corners };
    let mut cmds: Vec<PathCmd> = (0..count)
        .map(|i| {
            let a = (i as f32 / count as f32 * 360.0 - 90.0).to_radians();
            let r = 0.5 * if star && i % 2 == 1 { inner } else { 1.0 };
            let (x, y) = (0.5 + r * a.cos(), 0.5 + r * a.sin());
            if i == 0 { PathCmd::Move(x, y) } else { PathCmd::Line(x, y) }
        })
        .collect();
    cmds.push(PathCmd::Close);
    Some(custom_spec(&[SubPath { cmds, fill: true, stroke: true, shade: 0 }]))
}

/// A box with a line to the thing that it speaks of.
pub(crate) fn caption(n: &Node, w: f32, h: f32) -> Option<String> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (x, y) = (len(n, "draw:caption-point-x") / w, len(n, "draw:caption-point-y") / h);
    let cmds = vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(1.0, 0.0), PathCmd::Line(1.0, 1.0), PathCmd::Line(0.0, 1.0), PathCmd::Close];
    let line = vec![PathCmd::Move(x, y), PathCmd::Line(if x < 0.5 { 0.0 } else { 1.0 }, y.clamp(0.0, 1.0).min(0.5))];
    Some(custom_spec(&[SubPath { cmds, fill: true, stroke: true, shade: 0 }, SubPath { cmds: line, fill: false, stroke: true, shade: 0 }]))
}

/// The shares that `fo:clip="rect(top right bottom left)"` cuts off a picture: top, right, bottom, left. The lengths count in
/// the picture's own size `whole`, in points, however large it is shown.
pub(crate) fn clip_shares(clip: &str, whole: (f32, f32)) -> Option<[f32; 4]> {
    let inner = clip.split_once("rect(")?.1.split(')').next()?;
    let parts: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
    let parts: [&str; 4] = parts.try_into().ok()?;
    let mut out = [0.0; 4];
    for (i, (o, v)) in out.iter_mut().zip(parts).enumerate() {
        let side = if i % 2 == 0 { whole.1 } else { whole.0 };
        let share = match v.strip_suffix('%') {
            Some(p) => p.parse::<f32>().unwrap_or(0.0) / 100.0,
            None => odf_len_pt(v).unwrap_or(0.0) / side.max(0.01),
        };
        *o = if share.is_finite() { share } else { 0.0 };
    }
    Some(out)
}

/// The `rect(…)` of the shares top, right, bottom, left.
pub(crate) fn clip_rect(shares: [f32; 4], whole: (f32, f32)) -> String {
    let cm = |v: f32| format!("{:.4}cm", v * 2.54 / 72.0);
    let [t, r, b, l] = shares;
    format!("rect({}, {}, {}, {})", cm(t * whole.1), cm(r * whole.0), cm(b * whole.1), cm(l * whole.0))
}

/// The steps of an SVG path.
pub(crate) fn path_data(d: &str) -> Vec<PathCmd> {
    let b = d.as_bytes();
    let mut i = 0;
    // The next number of the text, and nothing when a letter comes.
    let num = |i: &mut usize| -> Option<f32> {
        while b.get(*i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            *i += 1;
        }
        let from = *i;
        if b.get(*i).is_some_and(|c| matches!(c, b'+' | b'-')) {
            *i += 1;
        }
        let mut dot = false;
        while let Some(c) = b.get(*i) {
            match c {
                b'0'..=b'9' => {}
                b'.' if !dot => dot = true,
                b'e' | b'E' if *i > from && b.get(*i + 1).is_some_and(|n| n.is_ascii_digit() || *n == b'-') => *i += 1,
                _ => break,
            }
            *i += 1;
        }
        let v = d.get(from..*i)?.parse::<f32>().ok().filter(|v| v.is_finite());
        if v.is_none() {
            *i = from;
        }
        v
    };
    let mut out: Vec<PathCmd> = Vec::new();
    let (mut at, mut start): (Pt, Pt) = ((0.0, 0.0), (0.0, 0.0));
    let mut ctl: Option<(u8, Pt)> = None;
    let mut op = 0u8;
    while out.len() < MAX_STEPS {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            i += 1;
        }
        let Some(c) = b.get(i).copied() else { break };
        if c.is_ascii_alphabetic() {
            op = c;
            i += 1;
            if matches!(op, b'z' | b'Z') {
                out.push(PathCmd::Close);
                at = start;
                ctl = None;
                continue;
            }
        }
        let rel = op.is_ascii_lowercase();
        let n = match op.to_ascii_uppercase() {
            b'M' | b'L' | b'T' => 2,
            b'H' | b'V' => 1,
            b'C' => 6,
            b'S' | b'Q' => 4,
            b'A' => 7,
            _ => break,
        };
        // The two flags of an arc are one digit each, and the next number can follow with nothing between.
        let flag = |i: &mut usize| {
            while b.get(*i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
                *i += 1;
            }
            let v = b.get(*i).filter(|c| matches!(c, b'0' | b'1')).map(|c| f32::from(c - b'0'));
            *i += usize::from(v.is_some());
            v
        };
        let v: Vec<f32> = (0..n).map_while(|k| if n == 7 && matches!(k, 3 | 4) { flag(&mut i) } else { num(&mut i) }).collect();
        if v.len() < n {
            break;
        }
        let (bx, by) = if rel { at } else { (0.0, 0.0) };
        let p = |k: usize| (v[k] + bx, v[k + 1] + by);
        let mirrored = |kind: u8| ctl.filter(|c| c.0 == kind).map_or(at, |c| (2.0 * at.0 - c.1 .0, 2.0 * at.1 - c.1 .1));
        let mut next = None;
        match op.to_ascii_uppercase() {
            b'M' => {
                at = p(0);
                start = at;
                out.push(PathCmd::Move(at.0, at.1));
                op = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                at = p(0);
                out.push(PathCmd::Line(at.0, at.1));
            }
            b'H' => {
                at.0 = v[0] + bx;
                out.push(PathCmd::Line(at.0, at.1));
            }
            b'V' => {
                at.1 = v[0] + by;
                out.push(PathCmd::Line(at.0, at.1));
            }
            b'C' => {
                let (a, c, e) = (p(0), p(2), p(4));
                out.push(PathCmd::Cubic(a.0, a.1, c.0, c.1, e.0, e.1));
                next = Some((b'C', c));
                at = e;
            }
            b'S' => {
                let (a, c, e) = (mirrored(b'C'), p(0), p(2));
                out.push(PathCmd::Cubic(a.0, a.1, c.0, c.1, e.0, e.1));
                next = Some((b'C', c));
                at = e;
            }
            b'Q' => {
                let (c, e) = (p(0), p(2));
                out.push(PathCmd::Quad(c.0, c.1, e.0, e.1));
                next = Some((b'Q', c));
                at = e;
            }
            b'T' => {
                let (c, e) = (mirrored(b'Q'), p(0));
                out.push(PathCmd::Quad(c.0, c.1, e.0, e.1));
                next = Some((b'Q', c));
                at = e;
            }
            _ => {
                let e = p(5);
                svg_arc(at, (v[0].abs(), v[1].abs()), v[2], v[3] != 0.0, v[4] != 0.0, e, &mut out);
                at = e;
            }
        }
        ctl = next;
    }
    out
}

/// An elliptical arc of SVG as curves.
fn svg_arc(from: Pt, r: Pt, turn: f32, large: bool, sweep: bool, to: Pt, out: &mut Vec<PathCmd>) {
    if r.0 <= 0.0 || r.1 <= 0.0 || from == to {
        out.push(PathCmd::Line(to.0, to.1));
        return;
    }
    let (s, c) = turn.to_radians().sin_cos();
    let d = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let p = (c * d.0 + s * d.1, -s * d.0 + c * d.1);
    let grow = ((p.0 / r.0).powi(2) + (p.1 / r.1).powi(2)).sqrt().max(1.0);
    let r = (r.0 * grow, r.1 * grow);
    let den = (r.0 * p.1).powi(2) + (r.1 * p.0).powi(2);
    let k = (((r.0 * r.1).powi(2) - den) / den).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let q = (k * r.0 * p.1 / r.1, -k * r.1 * p.0 / r.0);
    let mid = (c * q.0 - s * q.1 + (from.0 + to.0) / 2.0, s * q.0 + c * q.1 + (from.1 + to.1) / 2.0);
    let a = ((p.1 - q.1) / r.1).atan2((p.0 - q.0) / r.0);
    let mut span = ((-p.1 - q.1) / r.1).atan2((-p.0 - q.0) / r.0) - a;
    let whole = 2.0 * std::f32::consts::PI;
    if sweep && span < 0.0 {
        span += whole;
    }
    if !sweep && span > 0.0 {
        span -= whole;
    }
    let steps = (span.abs() / (whole / 4.0)).ceil().clamp(1.0, 8.0) as usize;
    let on = |x: f32, y: f32| (mid.0 + c * x * r.0 - s * y * r.1, mid.1 + s * x * r.0 + c * y * r.1);
    let step = span / steps as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..steps {
        let (t0, t1) = (a + step * i as f32, a + step * (i + 1) as f32);
        let p1 = on(t0.cos() - k * t0.sin(), t0.sin() + k * t0.cos());
        let p2 = on(t1.cos() + k * t1.sin(), t1.sin() - k * t1.cos());
        let e = if i + 1 == steps { to } else { on(t1.cos(), t1.sin()) };
        out.push(PathCmd::Cubic(p1.0, p1.1, p2.0, p2.1, e.0, e.1));
    }
}

/// A custom shape as it is drawn.
pub(crate) struct Custom {
    /// The name of the geometry, with the outline in it.
    pub geom: String,
    /// The place of the text as shares of the shape: left, top, width, height.
    pub text: Option<[f32; 4]>,
}

/// The numbers of a `draw:enhanced-geometry`.
struct Values<'a> {
    formulas: HashMap<&'a str, &'a str>,
    known: HashMap<String, f32>,
    modifiers: Vec<f32>,
    /// left, top, width and height of the coordinates, and the real width and height in 1/100 mm.
    vb: [f32; 4],
    real: (f32, f32),
}

impl Values<'_> {
    fn name(&mut self, n: &str, depth: usize) -> f32 {
        if let Some(v) = self.known.get(n) {
            return *v;
        }
        let Some(f) = self.formulas.get(n).copied().filter(|_| depth < MAX_DEPTH) else { return 0.0 };
        let v = Formula { t: f.as_bytes(), at: 0 }.sum(self, depth + 1);
        let v = if v.is_finite() { v } else { 0.0 };
        self.known.insert(n.to_string(), v);
        v
    }

    fn word(&self, w: &str) -> f32 {
        match w {
            "pi" => std::f32::consts::PI,
            "left" => self.vb[0],
            "top" => self.vb[1],
            "right" => self.vb[0] + self.vb[2],
            "bottom" => self.vb[1] + self.vb[3],
            "width" => self.vb[2],
            "height" => self.vb[3],
            "logwidth" => self.real.0,
            "logheight" => self.real.1,
            "hasstroke" | "hasfill" => 1.0,
            _ => 0.0,
        }
    }

    /// A number, `$n`, `?name` or a word.
    fn token(&mut self, t: &str) -> f32 {
        let v = if let Some(n) = t.strip_prefix('?') {
            self.name(n, 0)
        } else if let Some(n) = t.strip_prefix('$') {
            n.parse::<usize>().ok().and_then(|i| self.modifiers.get(i).copied()).unwrap_or(0.0)
        } else {
            t.parse::<f32>().unwrap_or_else(|_| self.word(t))
        };
        if v.is_finite() { v } else { 0.0 }
    }
}

/// Reads a formula of `draw:equation`.
struct Formula<'a> {
    t: &'a [u8],
    at: usize,
}

impl Formula<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.t.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        self.t.get(self.at).copied()
    }

    fn sum(&mut self, v: &mut Values, depth: usize) -> f32 {
        let mut a = self.product(v, depth);
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.at += 1;
            let b = self.product(v, depth);
            a = if c == b'+' { a + b } else { a - b };
        }
        a
    }

    fn product(&mut self, v: &mut Values, depth: usize) -> f32 {
        let mut a = self.one(v, depth);
        while let Some(c @ (b'*' | b'/')) = self.peek() {
            self.at += 1;
            let b = self.one(v, depth);
            a = if c == b'*' {
                a * b
            } else if b != 0.0 {
                a / b
            } else {
                0.0
            };
        }
        a
    }

    fn take(&mut self, ok: impl Fn(u8) -> bool) -> String {
        let from = self.at;
        while self.t.get(self.at).is_some_and(|c| ok(*c)) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.t[from..self.at]).into_owned()
    }

    fn one(&mut self, v: &mut Values, depth: usize) -> f32 {
        if depth > MAX_DEPTH {
            return 0.0;
        }
        match self.peek() {
            Some(b'-') => {
                self.at += 1;
                -self.one(v, depth + 1)
            }
            Some(b'+') => {
                self.at += 1;
                self.one(v, depth + 1)
            }
            Some(b'(') => {
                self.at += 1;
                let a = self.sum(v, depth + 1);
                if self.peek() == Some(b')') {
                    self.at += 1;
                }
                a
            }
            Some(b'?') => {
                self.at += 1;
                let n = self.take(|c| c.is_ascii_alphanumeric() || c == b'_');
                v.name(&n, depth)
            }
            Some(b'$') => {
                self.at += 1;
                let n = self.take(|c| c.is_ascii_digit());
                v.token(&format!("${n}"))
            }
            Some(b'0'..=b'9' | b'.') => {
                let mut t = self.take(|c| c.is_ascii_digit() || c == b'.');
                if matches!(self.t.get(self.at), Some(b'e' | b'E')) && self.t.get(self.at + 1).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+')) {
                    self.at += 2;
                    t = format!("{t}e{}{}", self.t[self.at - 1] as char, self.take(|c| c.is_ascii_digit()));
                }
                t.parse().unwrap_or(0.0)
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let n = self.take(|c| c.is_ascii_alphanumeric());
                if self.peek() != Some(b'(') {
                    return v.word(&n);
                }
                self.at += 1;
                let mut args = Vec::new();
                loop {
                    if args.len() > 8 || self.peek().is_none_or(|c| c == b')') {
                        break;
                    }
                    args.push(self.sum(v, depth + 1));
                    if self.peek() == Some(b',') {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                if self.peek() == Some(b')') {
                    self.at += 1;
                }
                let a = |i: usize| args.get(i).copied().unwrap_or(0.0);
                match n.as_str() {
                    "abs" => a(0).abs(),
                    "sqrt" => a(0).max(0.0).sqrt(),
                    "sin" => a(0).sin(),
                    "cos" => a(0).cos(),
                    "tan" => a(0).tan(),
                    "atan" => a(0).atan(),
                    "atan2" => a(0).atan2(a(1)),
                    "min" => a(0).min(a(1)),
                    "max" => a(0).max(a(1)),
                    "if" => {
                        if a(0) > 0.0 {
                            a(1)
                        } else {
                            a(2)
                        }
                    }
                    _ => 0.0,
                }
            }
            _ => {
                self.at += 1;
                0.0
            }
        }
    }
}

/// The parts of an enhanced path: commands of one letter, and numbers, `$n`, `?name` and words.
fn tokens(t: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in t.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()) {
        let mut rest = w;
        while let Some(c) = rest.chars().next() {
            let word = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
            let n = if c == '?' || c == '$' {
                1 + rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len() - 1)
            } else if c.is_ascii_uppercase() {
                1
            } else if c.is_ascii_alphabetic() {
                word
            } else {
                // A number, with a minus at its start and an exponent.
                let b = rest.as_bytes();
                let mut k = c.len_utf8();
                while k < b.len() && (b[k].is_ascii_digit() || b[k] == b'.' || (b[k] == b'e' && k + 1 < b.len()) || (b[k] == b'-' && b[k - 1] == b'e')) {
                    k += 1;
                }
                k
            };
            out.push(rest[..n].to_string());
            rest = &rest[n..];
        }
        if out.len() > MAX_STEPS {
            break;
        }
    }
    out
}

/// The darker (-1) and lighter (1) sides that a shape with this name has in LibreOffice, for each part of its outline.
fn shades_of(kind: &str) -> &'static [i8] {
    match kind {
        "quad-bevel" => &[0, 1, -1, -1, 1],
        "octagon-bevel" | "col-60da8460" => &[0, -1, -1, -1, 1, 1],
        "diamond-bevel" | "col-502ad400" => &[0, 1, -1, -1, 1],
        "cube" => &[0, 1, -1],
        "can" => &[0, 1],
        "paper" | "mso-spt102" | "mso-spt103" | "mso-spt104" | "mso-spt105" => &[0, -1],
        "smiley" | "vertical-scroll" | "horizontal-scroll" => &[0, -1, -1],
        _ => &[],
    }
}

/// A figure inside another one is a hole, whichever way it is drawn: the drawers fill where the figures turn, so a hole
/// must turn the other way.
fn with_holes(cmds: Vec<PathCmd>) -> Vec<PathCmd> {
    let mut figures: Vec<Vec<PathCmd>> = Vec::new();
    for c in cmds {
        match figures.last_mut() {
            Some(f) if !matches!(c, PathCmd::Move(..)) => f.push(c),
            _ => figures.push(vec![c]),
        }
    }
    if figures.len() < 2 || figures.len() > 200 {
        return figures.concat();
    }
    let flat: Vec<Vec<Pt>> = figures.iter().map(|f| corners(f)).collect();
    let area = |p: &[Pt]| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>();
    let inside = |p: &[Pt], q: Pt| {
        (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).filter(|(a, b)| (a.1 > q.1) != (b.1 > q.1) && q.0 < (b.0 - a.0) * (q.1 - a.1) / (b.1 - a.1) + a.0).count() % 2 == 1
    };
    // The way that the outer figure goes; one figure in it goes the other way, the next one again as the outer one.
    let around = |i: usize| (0..flat.len()).filter(|&k| k != i && flat[i].iter().all(|q| inside(&flat[k], *q))).collect::<Vec<_>>();
    let outer: Vec<Vec<usize>> = (0..flat.len()).map(around).collect();
    for i in 0..figures.len() {
        let Some(&first) = outer[i].iter().find(|k| outer[**k].is_empty()) else { continue };
        let same = (area(&flat[i]) > 0.0) == (area(&flat[first]) > 0.0);
        if same == (outer[i].len() % 2 == 1) {
            figures[i] = backward(&figures[i]);
        }
    }
    figures.concat()
}

/// Points along one figure.
fn corners(f: &[PathCmd]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    for c in f {
        let from = out.last().copied().unwrap_or((0.0, 0.0));
        match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => out.push((x, y)),
            PathCmd::Cubic(a, b, c, d, x, y) => out.extend([0.25f32, 0.5, 0.75, 1.0].map(|t| {
                let on = |p: f32, q: f32, r: f32, s: f32| p * (1.0 - t).powi(3) + 3.0 * q * t * (1.0 - t).powi(2) + 3.0 * r * t * t * (1.0 - t) + s * t.powi(3);
                (on(from.0, a, c, x), on(from.1, b, d, y))
            })),
            PathCmd::Quad(a, b, x, y) => out.extend([0.5f32, 1.0].map(|t| {
                let on = |p: f32, q: f32, r: f32| p * (1.0 - t) * (1.0 - t) + 2.0 * q * t * (1.0 - t) + r * t * t;
                (on(from.0, a, x), on(from.1, b, y))
            })),
            PathCmd::Close => {}
        }
    }
    out
}

/// The outline of a `draw:enhanced-geometry` on a shape of `w` × `h` points.
pub(crate) fn enhanced(eg: &Node, w: f32, h: f32) -> Option<Custom> {
    let path = eg.attr("draw:enhanced-path").filter(|p| !p.trim().is_empty())?;
    let real = (w.max(0.01) * 2540.0 / 72.0, h.max(0.01) * 2540.0 / 72.0);
    let mut vb = view_box(eg).unwrap_or([0.0; 4]);
    // The usual measure of the shapes that LibreOffice knows by their names.
    if eg.attr("svg:viewBox").is_none() && eg.attr("draw:type").is_some_and(|t| t != "non-primitive") {
        vb = [0.0, 0.0, 21600.0, 21600.0];
    }
    if vb[2] <= 0.0 {
        vb[2] = real.0;
    }
    if vb[3] <= 0.0 {
        vb[3] = real.1;
    }
    let nums = |a: &str| -> Vec<f32> { eg.attr(a).unwrap_or("").split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse().unwrap_or(0.0)).collect() };
    let mut v = Values {
        formulas: eg.kids("draw:equation").filter_map(|e| Some((e.attr("draw:name")?, e.attr("draw:formula")?))).collect(),
        known: HashMap::new(),
        modifiers: nums("draw:modifiers"),
        vb,
        real,
    };
    // A shape that grows in one direction keeps the shape of its ends: the places after the stretch point move.
    let ratio = (real.0 / real.1) / (vb[2] / vb[3]);
    let stretch = |a: &str| eg.attr(a).and_then(|s| s.parse::<f32>().ok());
    let (rx, sx) = stretch("draw:path-stretchpoint-x").filter(|_| ratio > 1.0).map_or((1.0, 0.0), |s| (ratio, s));
    let (ry, sy) = stretch("draw:path-stretchpoint-y").filter(|_| ratio < 1.0).map_or((1.0, 0.0), |s| (1.0 / ratio, s));
    let to = |p: Pt| -> Pt {
        let go = |x: f32, from: f32, size: f32, r: f32, s: f32| {
            let x = x - from;
            (if r != 1.0 && x > s { x + size * (r - 1.0) } else { x }) / (size * r)
        };
        (go(p.0, vb[0], vb[2], rx, sx), go(p.1, vb[1], vb[3], ry, sy))
    };
    // Each part of the outline can have coordinates of its own.
    let views: Vec<(f32, f32)> = ["draw:sub-view-size", "drawooo:sub-view-size", "loext:sub-view-size"]
        .iter()
        .find_map(|a| eg.attr(a))
        .map(|t| t.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|x| x.parse::<f32>().ok()).collect::<Vec<f32>>().chunks_exact(2).map(|p| (p[0], p[1])).collect())
        .unwrap_or_default();
    // A newer path stands beside the plain one.
    let path = eg.attr("drawooo:enhanced-path").filter(|p| !p.trim().is_empty()).unwrap_or(path);
    let toks = tokens(path);
    let is_cmd = |t: &str| t.len() == 1 && t.as_bytes()[0].is_ascii_uppercase();
    let mut parts: Vec<SubPath> = Vec::new();
    let mut cur = SubPath { cmds: Vec::new(), fill: true, stroke: true, shade: 0 };
    let (mut at, mut start): (Pt, Pt) = ((0.0, 0.0), (0.0, 0.0));
    let mut i = 0;
    let mut steps = 0;
    while i < toks.len() && steps < MAX_STEPS {
        steps += 1;
        let op = toks[i].clone();
        i += 1;
        if !is_cmd(&op) {
            continue;
        }
        let mut args: Vec<f32> = Vec::new();
        while i < toks.len() && !is_cmd(&toks[i]) {
            args.push(v.token(&toks[i]));
            i += 1;
        }
        let c = &mut cur.cmds;
        let pt = |a: &[f32], k: usize| (a[k], a[k + 1]);
        match op.as_bytes()[0] {
            b'M' => {
                for (k, a) in args.chunks_exact(2).enumerate() {
                    at = pt(a, 0);
                    if k == 0 {
                        start = at;
                        c.push(PathCmd::Move(at.0, at.1));
                    } else {
                        c.push(PathCmd::Line(at.0, at.1));
                    }
                }
            }
            b'L' => {
                for a in args.chunks_exact(2) {
                    at = pt(a, 0);
                    c.push(PathCmd::Line(at.0, at.1));
                }
            }
            b'C' => {
                for a in args.chunks_exact(6) {
                    at = pt(a, 4);
                    c.push(PathCmd::Cubic(a[0], a[1], a[2], a[3], a[4], a[5]));
                }
            }
            b'Q' => {
                for a in args.chunks_exact(4) {
                    at = pt(a, 2);
                    c.push(PathCmd::Quad(a[0], a[1], a[2], a[3]));
                }
            }
            b'Z' => {
                c.push(PathCmd::Close);
                at = start;
            }
            b'N' => {
                if !c.is_empty() {
                    parts.push(std::mem::replace(&mut cur, SubPath { cmds: Vec::new(), fill: true, stroke: true, shade: 0 }));
                }
            }
            b'F' => cur.fill = false,
            b'S' => cur.stroke = false,
            b'H' | b'I' => cur.shade = -1,
            b'J' | b'K' => cur.shade = 1,
            b'T' | b'U' => {
                for a in args.chunks_exact(6) {
                    let (mid, r, from, end) = (pt(a, 0), (a[2].abs(), a[3].abs()), a[4], a[5]);
                    let mut sweep = end - from;
                    if sweep.abs() >= 360.0 {
                        sweep = 360.0;
                    } else if sweep < 0.0 {
                        sweep += 360.0;
                    }
                    let t = from.to_radians();
                    // The angles count on the ellipse as on a circle.
                    let p = (mid.0 + r.0 * t.cos(), mid.1 + r.1 * t.sin());
                    if op == "U" || c.is_empty() {
                        start = p;
                        c.push(PathCmd::Move(p.0, p.1));
                    } else {
                        c.push(PathCmd::Line(p.0, p.1));
                    }
                    at = ellipse(mid, r, t, sweep.to_radians(), c);
                }
            }
            k @ (b'A' | b'B' | b'W' | b'V') => {
                for (n, a) in args.chunks_exact(8).enumerate() {
                    let (p, q) = (pt(a, 0), pt(a, 2));
                    let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
                    let r = ((q.0 - p.0).abs() / 2.0, (q.1 - p.1).abs() / 2.0);
                    let angle = |p: Pt| ((p.1 - mid.1) * r.0).atan2((p.0 - mid.0) * r.1);
                    let (t0, t1) = (angle(pt(a, 4)), angle(pt(a, 6)));
                    let whole = 2.0 * std::f32::consts::PI;
                    let clock = matches!(k, b'W' | b'V');
                    let mut sweep = if clock { (t1 - t0).rem_euclid(whole) } else { -(t0 - t1).rem_euclid(whole) };
                    if sweep.abs() < 1e-4 {
                        sweep = if clock { whole } else { -whole };
                    }
                    let s = (mid.0 + r.0 * t0.cos(), mid.1 + r.1 * t0.sin());
                    if n == 0 && matches!(k, b'B' | b'V') || c.is_empty() {
                        start = s;
                        c.push(PathCmd::Move(s.0, s.1));
                    } else {
                        c.push(PathCmd::Line(s.0, s.1));
                    }
                    at = ellipse(mid, r, t0, sweep, c);
                }
            }
            b'X' | b'Y' => {
                let mut along_x = op == "X";
                const K: f32 = 0.552_284_8;
                for a in args.chunks_exact(2) {
                    let e = pt(a, 0);
                    let d = (e.0 - at.0, e.1 - at.1);
                    if along_x {
                        c.push(PathCmd::Cubic(at.0 + d.0 * K, at.1, e.0, e.1 - d.1 * K, e.0, e.1));
                    } else {
                        c.push(PathCmd::Cubic(at.0, at.1 + d.1 * K, e.0 - d.0 * K, e.1, e.0, e.1));
                    }
                    along_x = !along_x;
                    at = e;
                }
            }
            b'G' => {
                for a in args.chunks_exact(4) {
                    let (curves, end) = arc_cubics(at, a[0].abs(), a[1].abs(), a[2], a[3].clamp(-360.0, 360.0));
                    if a[0] != 0.0 && a[1] != 0.0 && a[3] != 0.0 {
                        c.extend(curves);
                        at = end;
                    }
                }
            }
            _ => {}
        }
    }
    if !cur.cmds.is_empty() {
        parts.push(cur);
    }
    let shades = shades_of(eg.attr("draw:type").unwrap_or(""));
    for (p, s) in parts.iter_mut().zip(shades).filter(|(p, _)| p.shade == 0) {
        p.shade = *s;
    }
    parts.retain(|p| p.cmds.len() > 1 && (p.fill || p.stroke));
    if parts.is_empty() {
        return None;
    }
    let parts: Vec<SubPath> = parts
        .into_iter()
        .enumerate()
        .map(|(k, p)| {
            let own = views.get(k).copied().filter(|s| s.0 > 0.0 && s.1 > 0.0);
            let cmds = match own {
                Some(s) => scaled(p.cmds, |q| (q.0 / s.0, q.1 / s.1)),
                None => scaled(p.cmds, to),
            };
            SubPath { cmds: with_holes(cmds), ..p }
        })
        .collect();
    let areas: Vec<String> = eg.attr("draw:text-areas").map(tokens).unwrap_or_default();
    let text = (areas.len() >= 4).then(|| {
        let a: Vec<f32> = areas[..4].iter().map(|t| v.token(t)).collect();
        let (p, q) = (to((a[0], a[1])), to((a[2], a[3])));
        [p.0.min(q.0), p.1.min(q.1), (q.0 - p.0).abs(), (q.1 - p.1).abs()]
    });
    let text = text.filter(|t| t.iter().all(|v| v.is_finite()) && t[2] > 0.001 && t[3] > 0.001);
    Some(Custom { geom: custom_spec(&parts), text })
}

/// Curves along an ellipse from the angle `t` (radians, clockwise) by `sweep`. Gives the end.
pub(crate) fn ellipse(mid: Pt, r: Pt, t: f32, sweep: f32, out: &mut Vec<PathCmd>) -> Pt {
    let n = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().clamp(1.0, 8.0) as usize;
    let step = sweep / n as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let on = |x: f32, y: f32| (mid.0 + r.0 * x, mid.1 + r.1 * y);
    let mut e = on(t.cos(), t.sin());
    for i in 0..n {
        let (a, b) = (t + step * i as f32, t + step * (i + 1) as f32);
        let p = on(a.cos() - k * a.sin(), a.sin() + k * a.cos());
        let q = on(b.cos() + k * b.sin(), b.sin() - k * b.cos());
        e = on(b.cos(), b.sin());
        out.push(PathCmd::Cubic(p.0, p.1, q.0, q.1, e.0, e.1));
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(xml: &str) -> Node {
        crate::xml::parse(xml.as_bytes()).unwrap()
    }

    #[test]
    fn arc_flags_without_spaces() {
        let (a, b) = (path_data("M0 0a5 5 0 0110 0l1 1"), path_data("M 0 0 a 5 5 0 0 1 10 0 l 1 1"));
        assert_eq!(a, b);
        assert_eq!(a.last(), Some(&PathCmd::Line(11.0, 1.0)));
    }

    #[test]
    fn holes_and_darker_sides_of_shapes() {
        // Two squares that are drawn the same way: the inner one turns the other way in the outline that is given.
        let e = |t: &str, path: &str| enhanced(&node(&format!(r#"<a svg:viewBox="0 0 10 10" draw:type="{t}" draw:enhanced-path="{path}"/>"#)), 50.0, 50.0).unwrap().geom;
        assert_eq!(e("frame", "M 0 0 L 10 0 10 10 0 10 Z M 2 2 L 8 2 8 8 2 8 Z N"), "cust:11 M 0 0 L 1 0 L 1 1 L 0 1 Z M 0.2 0.8 L 0.8 0.8 L 0.8 0.2 L 0.2 0.2 Z");
        // Beside each other they stay as they are.
        assert!(e("x", "M 0 0 L 2 0 2 2 Z M 5 5 L 8 5 8 8 Z N").ends_with("M 0.5 0.5 L 0.8 0.5 L 0.8 0.8 Z"));
        assert_eq!(e("can", "M 0 0 L 10 0 10 10 Z N M 0 0 L 2 0 2 2 Z N"), "cust:11 M 0 0 L 1 0 L 1 1 Z;11+ M 0 0 L 0.2 0 L 0.2 0.2 Z");
        assert!(e("ooxml-can", "M 0 0 L 10 0 10 10 Z I N").starts_with("cust:11- "));
        // A shape with a known name and no measure of its own, and more arcs in one step.
        let g = enhanced(&node(r#"<a draw:type="mso-spt100" draw:enhanced-path="V 0 0 21600 21600 10800 0 21600 10800 0 0 21600 21600 10800 21600 0 10800 Z N"/>"#), 10.0, 20.0).unwrap().geom;
        assert!(g.starts_with("cust:11 M 0.5 0 C ") && g.contains(" L 0.5 1 C ") && !g[9..].contains('M'), "{g}");
    }

    #[test]
    fn a_turned_shape_has_its_place_and_its_turn() {
        // LibreOffice writes a quarter turn to the right of a 4 cm × 2 cm box about its middle at (5 cm, 5 cm) so.
        let p = place(&node(r#"<a svg:width="4cm" svg:height="2cm" draw:transform="rotate (-1.5707963267949) translate (6cm 3cm)"/>"#));
        let cm = 72.0 / 2.54;
        assert!((p.x - 3.0 * cm).abs() < 0.1 && (p.y - 4.0 * cm).abs() < 0.1, "{p:?}");
        assert!((p.turn - 90.0).abs() < 0.01 && (p.w - 4.0 * cm).abs() < 0.1 && !p.flip);
        let p = place(&node(r#"<a svg:width="10pt" svg:height="20pt" svg:x="3pt" svg:y="4pt"/>"#));
        assert_eq!((p.x, p.y, p.w, p.h, p.turn), (3.0, 4.0, 10.0, 20.0, 0.0));
    }

    #[test]
    fn formulas_modifiers_and_text_areas_count() {
        let eg = node(
            r#"<g svg:viewBox="0 0 100 100" draw:modifiers="30" draw:enhanced-path="M ?a 0 L right 0 right bottom ?a bottom Z N F M 0 0 L 100 100 N" draw:text-areas="?a 0 100 ?b"><draw:equation draw:name="a" draw:formula="min($0,50)+if(-1,5,10)*(2-1)"/><draw:equation draw:name="b" draw:formula="?a * 2 - sin(0)"/></g>"#,
        );
        let c = enhanced(&eg, 200.0, 100.0).unwrap();
        assert_eq!(c.geom, "cust:11 M 0.4 0 L 1 0 L 1 1 L 0.4 1 Z;01 M 0 0 L 1 1");
        let t = c.text.unwrap();
        assert!((t[0] - 0.4).abs() < 1e-4 && (t[2] - 0.6).abs() < 1e-4 && (t[3] - 0.8).abs() < 1e-4);
    }

    #[test]
    fn a_formula_that_names_itself_ends() {
        let eg = node(r#"<g svg:viewBox="0 0 10 10" draw:enhanced-path="M ?a 0 L 10 ?b N"><draw:equation draw:name="a" draw:formula="?b+1"/><draw:equation draw:name="b" draw:formula="?a*((((("/></g>"#);
        assert!(enhanced(&eg, 10.0, 10.0).is_some());
    }

    #[test]
    fn arcs_end_where_they_should() {
        let eg = node(r#"<g svg:viewBox="0 0 100 100" draw:enhanced-path="V 0 0 100 100 50 0 100 50 L 50 50 Z N B 0 0 100 100 50 0 0 50 N U 50 50 50 50 0 360 Z N M 0 50 X 50 0 100 50 N"/>"#);
        let c = enhanced(&eg, 10.0, 10.0).unwrap().geom;
        let parts: Vec<&str> = c["cust:".len()..].split(';').collect();
        assert!(parts[0].starts_with("11 M 0.5 0 C") && parts[0].contains(" 1 0.5 L 0.5 0.5 Z"), "{c}");
        assert!(parts[1].ends_with(" 0 0.5"), "{c}");
        assert_eq!(parts[2].matches('C').count(), 4);
        assert!(parts[3].ends_with("1 0.5"), "{c}");
    }

    #[test]
    fn a_path_can_use_each_kind_of_step() {
        let p = path_data("m10 10h10v10l-10,0zM0 0c1 1 2 2 3 3s2 2 3 3q1-1 2 0t2 0a5 5 0 0 1 10 0");
        assert_eq!(p[..5], [PathCmd::Move(10.0, 10.0), PathCmd::Line(20.0, 10.0), PathCmd::Line(20.0, 20.0), PathCmd::Line(10.0, 20.0), PathCmd::Close]);
        let Some(PathCmd::Cubic(.., x, y)) = p.last() else { panic!("{p:?}") };
        assert!((x - 20.0).abs() < 0.01 && (y - 6.0).abs() < 0.01, "{p:?}");
        assert!(path_data("M 1 2 L x").len() == 1 && path_data("é").is_empty());
    }
}
