//! Motion paths: the route a shape travels during a motion-path animation ([`super::fx::EffectClass::Motion`]).
//!
//! A path is a list of points in slide fractions relative to where the shape starts (the first point is the start,
//! usually `0,0`), joined by straight segments, by one quadratic Bézier (an arc), or by cubic Béziers. Sampling is by arc length, so
//! a shape moves at a steady speed whatever the path's shape. Paths read and write in PowerPoint's `p:animMotion`
//! syntax (`M 0 0 L 0.25 0 E`, coordinates in slide fractions); the same string is what ODF keeps in `svg:path`
//! (without the trailing `E`).

/// Most points a path keeps (fixed size, so an animation stays `Copy`): 16 cubic curves.
pub const MAX_POINTS: usize = 49;
/// Points of the circle preset.
const LOOP_POINTS: usize = 8;

/// Motion-path preset ids (the `effect` of a motion animation).
pub mod preset {
    /// Straight right.
    pub const LINE_RIGHT: u16 = 0;
    /// Straight down.
    pub const LINE_DOWN: u16 = 1;
    /// An arc bowing up and to the right, ending right of the start.
    pub const ARC: u16 = 2;
    /// A circle, back to the start.
    pub const LOOP: u16 = 3;
    /// Diagonal down-right.
    pub const DIAGONAL: u16 = 4;
    /// How many presets there are.
    pub const COUNT: u16 = 5;
}

/// How a path's points are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    /// Straight segments (a line, or a freeform polyline).
    Straight,
    /// One quadratic Bézier through points 0, 1 (control) and 2.
    Arc,
    /// Cubic Béziers: after the start, each three points are two controls and an end.
    Curves,
}

/// A motion path: up to [`MAX_POINTS`] points relative to the shape's start, in slide fractions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionPath {
    pub points: [(f32, f32); MAX_POINTS],
    pub len: u8,
    pub join: Join,
}

impl MotionPath {
    /// A straight line ending `dx, dy` from the start.
    pub fn line(dx: f32, dy: f32) -> Self {
        Self::from_points(&[(0.0, 0.0), (dx, dy)], Join::Straight)
    }

    /// An arc from the start to `dx, dy`, bowing `bow` (slide fractions) to the left of the direction of travel
    /// (positive bow on a rightward path bows up, since y grows downwards).
    pub fn arc(dx: f32, dy: f32, bow: f32) -> Self {
        let (mx, my) = (dx / 2.0, dy / 2.0);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        // Control point: the midpoint pushed perpendicular, twice the bow (a quadratic Bézier reaches half of it).
        let (cx, cy) = (mx + dy / l * bow * 2.0, my - dx / l * bow * 2.0);
        Self::from_points(&[(0.0, 0.0), (cx, cy), (dx, dy)], Join::Arc)
    }

    /// A freeform path through `points` (relative to the start; the first is where it begins). Extra points past
    /// [`MAX_POINTS`] are dropped, keeping the last one so the path still ends where it was drawn to.
    pub fn freeform(points: &[(f32, f32)]) -> Self {
        if points.len() <= MAX_POINTS {
            return Self::from_points(points, Join::Straight);
        }
        let mut kept: Vec<(f32, f32)> = points[..MAX_POINTS - 1].to_vec();
        kept.extend(points.last().copied());
        Self::from_points(&kept, Join::Straight)
    }

    /// A circle of radius `r` (slide fractions), starting at the shape and returning to it.
    pub fn loop_path(r: f32) -> Self {
        let pts: Vec<(f32, f32)> = (0..LOOP_POINTS)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / (LOOP_POINTS - 1) as f32;
                (r * a.sin(), -r * (1.0 - a.cos()))
            })
            .collect();
        Self::from_points(&pts, Join::Straight)
    }

    /// The path of preset `effect` (unknown ids give [`preset::LINE_RIGHT`]).
    pub fn preset(effect: u16) -> Self {
        match effect {
            preset::LINE_DOWN => Self::line(0.0, 0.25),
            preset::ARC => Self::arc(0.3, 0.0, 0.12),
            preset::LOOP => Self::loop_path(0.12),
            preset::DIAGONAL => Self::line(0.25, 0.25),
            _ => Self::line(0.25, 0.0),
        }
    }

    fn from_points(points: &[(f32, f32)], join: Join) -> Self {
        let mut pts = [(0.0, 0.0); MAX_POINTS];
        let n = points.len().min(MAX_POINTS);
        pts[..n].copy_from_slice(&points[..n]);
        MotionPath { points: pts, len: n.max(1) as u8, join }
    }

    /// The path's own points.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points[..(self.len as usize).clamp(1, MAX_POINTS)]
    }

    /// Where the path ends, relative to the start.
    pub fn end(&self) -> (f32, f32) {
        self.points().last().copied().unwrap_or((0.0, 0.0))
    }

    /// The path flattened to a polyline (an arc becomes 24 segments), for length and sampling.
    fn flattened(&self) -> Vec<(f32, f32)> {
        let pts = self.points();
        if self.join == Join::Arc && pts.len() >= 3 {
            let (p0, c, p1) = (pts[0], pts[1], pts[2]);
            return (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0;
                    let (a, b, d) = ((1.0 - t) * (1.0 - t), 2.0 * (1.0 - t) * t, t * t);
                    (a * p0.0 + b * c.0 + d * p1.0, a * p0.1 + b * c.1 + d * p1.1)
                })
                .collect();
        }
        if self.join == Join::Curves {
            let mut out = vec![pts[0]];
            for c in pts[1..].chunks_exact(3) {
                let p0 = out[out.len() - 1];
                out.extend((1..=16).map(|i| cubic(p0, c[0], c[1], c[2], i as f32 / 16.0)));
            }
            return out;
        }
        pts.to_vec()
    }

    /// Total length in slide fractions.
    pub fn length(&self) -> f32 {
        self.flattened().windows(2).map(|w| dist(w[0], w[1])).sum()
    }

    /// The offset at progress `t` (0..1, clamped), by arc length so the speed is steady.
    pub fn sample(&self, t: f32) -> (f32, f32) {
        let line = self.flattened();
        if line.len() < 2 {
            return line.first().copied().unwrap_or((0.0, 0.0));
        }
        let total: f32 = line.windows(2).map(|w| dist(w[0], w[1])).sum();
        if total <= 1e-9 {
            return line[0];
        }
        let mut want = t.clamp(0.0, 1.0) * total;
        for w in line.windows(2) {
            let seg = dist(w[0], w[1]);
            if want <= seg || seg <= 1e-9 {
                let f = if seg <= 1e-9 { 0.0 } else { want / seg };
                return (w[0].0 + (w[1].0 - w[0].0) * f, w[0].1 + (w[1].1 - w[0].1) * f);
            }
            want -= seg;
        }
        line.last().copied().unwrap_or((0.0, 0.0))
    }

    /// `n + 1` evenly spaced (by arc length) points along the path, start and end included.
    pub fn samples(&self, n: usize) -> Vec<(f32, f32)> {
        let n = n.max(1);
        (0..=n).map(|i| self.sample(i as f32 / n as f32)).collect()
    }

    /// Direction of travel at progress `t`, in degrees clockwise from pointing right (0 = right, 90 = down).
    pub fn tangent_deg(&self, t: f32) -> f32 {
        let a = self.sample((t - 0.01).max(0.0));
        let b = self.sample((t + 0.01).min(1.0));
        (b.1 - a.1).atan2(b.0 - a.0).to_degrees()
    }

    /// Which preset this path is, when it matches one (within a thousandth of a slide): how a path read from a file
    /// gets its gallery name back. A path of the caller's own matches none.
    pub fn preset_id(&self) -> Option<u16> {
        (0..preset::COUNT).find(|&e| {
            let p = Self::preset(e);
            self.join == p.join
                && [0.25, 0.5, 0.75, 1.0].iter().all(|&t| {
                    let (a, b) = (self.sample(t), p.sample(t));
                    (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001
                })
        })
    }

    /// PowerPoint's `p:animMotion/@path`: `M x y L x y … E`. PowerPoint has no quadratic curves, so an arc is the same curve as a `C`.
    pub fn to_pptx_path(&self) -> String {
        let pts = self.points();
        let mut s = format!("M {} {}", num(pts[0].0), num(pts[0].1));
        if self.join == Join::Arc && pts.len() >= 3 {
            let c = raise(pts[0], pts[1], pts[2]);
            s += &format!(" C {} {} {} {} {} {}", num(c[0].0), num(c[0].1), num(c[1].0), num(c[1].1), num(c[2].0), num(c[2].1));
        } else if self.join == Join::Curves {
            for c in pts[1..].chunks_exact(3) {
                s += &format!(" C {} {} {} {} {} {}", num(c[0].0), num(c[0].1), num(c[1].0), num(c[1].1), num(c[2].0), num(c[2].1));
            }
        } else {
            for p in &pts[1..] {
                s += &format!(" L {} {}", num(p.0), num(p.1));
            }
        }
        s + " E"
    }

    /// ODF's `svg:path` for `anim:animateMotion`: the same, without the trailing `E`.
    pub fn to_odf_path(&self) -> String {
        self.to_pptx_path().trim_end_matches(" E").to_string()
    }

    /// Reads a PowerPoint or ODF motion path (`M`/`L`/`H`/`V`/`Q`/`C`/`Z`/`E`). Relative commands (small letters) are taken relative to
    /// the previous point. A path that starts away from 0,0 starts there, as in PowerPoint: a second path goes on where the first one
    /// ended. None when there is no move or no second point.
    pub fn from_path(s: &str) -> Option<Self> {
        let words = split_path(s);
        let mut toks = words.iter().map(String::as_str).peekable();
        // Each piece is a straight line or a cubic curve with its two controls.
        enum Piece {
            Line((f32, f32)),
            Curve([(f32, f32); 3]),
        }
        let mut start: Option<(f32, f32)> = None;
        let mut pieces: Vec<Piece> = Vec::new();
        let mut cur = (0.0f32, 0.0f32);
        let mut quad: Option<(f32, f32)> = None;
        let mut last = "M".to_string();
        while let Some(&tok) = toks.peek() {
            // Numbers with no letter before them repeat the last command (after a move: a line).
            if tok.starts_with(|c: char| c.is_ascii_alphabetic()) {
                last = tok.to_string();
                toks.next();
            } else if last.eq_ignore_ascii_case("m") {
                last = if last == "m" { "l".into() } else { "L".into() };
            }
            let rel = last.starts_with(|c: char| c.is_ascii_lowercase());
            let from = cur;
            let mut point = || -> Option<(f32, f32)> {
                let (x, y) = (next_num(&mut toks)?, next_num(&mut toks)?);
                Some(if rel { (from.0 + x, from.1 + y) } else { (x, y) })
            };
            match last.to_ascii_uppercase().as_str() {
                "M" => {
                    cur = point()?;
                    if start.is_none() {
                        start = Some(cur);
                    } else {
                        pieces.push(Piece::Line(cur));
                    }
                }
                "L" => {
                    cur = point()?;
                    pieces.push(Piece::Line(cur));
                }
                "H" | "V" => {
                    let v = next_num(&mut toks)?;
                    let across = last.eq_ignore_ascii_case("h");
                    let base = if !rel { 0.0 } else if across { cur.0 } else { cur.1 };
                    if across { cur.0 = base + v } else { cur.1 = base + v }
                    pieces.push(Piece::Line(cur));
                }
                "Q" => {
                    let (c, end) = (point()?, point()?);
                    quad = pieces.is_empty().then_some(c);
                    pieces.push(Piece::Curve(raise(cur, c, end)));
                    cur = end;
                }
                "C" => {
                    let c = [point()?, point()?, point()?];
                    // A cubic made from a quadratic curve (an arc of this app) is that curve again.
                    let q = |a: (f32, f32), b: (f32, f32)| ((3.0 * a.0 - b.0) / 2.0, (3.0 * a.1 - b.1) / 2.0);
                    let (a, b) = (q(c[0], cur), q(c[1], c[2]));
                    quad = (pieces.is_empty() && dist(a, b) < 1e-4).then_some(a);
                    pieces.push(Piece::Curve(c));
                    cur = c[2];
                }
                "Z" => {
                    if let Some(first) = start.filter(|f| dist(*f, cur) > 1e-6) {
                        pieces.push(Piece::Line(first));
                        cur = first;
                    }
                    last = "Z".into();
                    if toks.peek().is_some_and(|t| !t.starts_with(|c: char| c.is_ascii_alphabetic())) {
                        return None;
                    }
                }
                "E" => break,
                _ => return None,
            }
        }
        let start = start?;
        if pieces.is_empty() {
            return None;
        }
        if let (Some(c), [Piece::Curve(e)]) = (quad, pieces.as_slice()) {
            return Some(Self::from_points(&[start, c, e[2]], Join::Arc));
        }
        if pieces.iter().all(|p| matches!(p, Piece::Line(_))) {
            let pts: Vec<(f32, f32)> = std::iter::once(start).chain(pieces.iter().map(|p| if let Piece::Line(e) = p { *e } else { start })).collect();
            return Some(Self::freeform(&pts));
        }
        let mut pts = vec![start];
        for p in &pieces {
            let from = pts[pts.len() - 1];
            match p {
                Piece::Curve(c) => pts.extend(c),
                Piece::Line(e) => pts.extend([(from.0 + (e.0 - from.0) / 3.0, from.1 + (e.1 - from.1) / 3.0), (from.0 + (e.0 - from.0) * 2.0 / 3.0, from.1 + (e.1 - from.1) * 2.0 / 3.0), *e]),
            }
        }
        if pts.len() <= MAX_POINTS {
            return Some(Self::from_points(&pts, Join::Curves));
        }
        // Too many curves to keep: even steps along them.
        let mut line = vec![start];
        for c in pts[1..].chunks_exact(3) {
            let p0 = line[line.len() - 1];
            line.extend((1..=8).map(|i| cubic(p0, c[0], c[1], c[2], i as f32 / 8.0)));
        }
        let n = line.len() - 1;
        let even: Vec<(f32, f32)> = (0..MAX_POINTS).map(|i| line[(i * n + (MAX_POINTS - 1) / 2) / (MAX_POINTS - 1)]).collect();
        Some(Self::from_points(&even, Join::Straight))
    }
}

/// The commands and the numbers of a path, also when nothing stands between them ("M0,0C.1-.2").
fn split_path(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in s.chars() {
        let exponent = matches!(c, 'e' | 'E') && word.chars().last().is_some_and(|l| l.is_ascii_digit() || l == '.');
        let after_exponent = word.ends_with(['e', 'E']);
        let ends = c.is_whitespace() || c == ',' || (c.is_ascii_alphabetic() && !exponent) || (matches!(c, '-' | '+') && !after_exponent) || (c == '.' && word.contains('.'));
        if ends && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if c.is_ascii_alphabetic() && !exponent {
            out.push(c.to_string());
        } else if !c.is_whitespace() && c != ',' {
            word.push(c);
        }
    }
    if !word.is_empty() {
        // "…0.25E": the end sign of PowerPoint right after a number.
        let end = word.ends_with('E').then(|| word.pop()).flatten();
        out.push(word);
        out.extend(end.map(String::from));
    }
    out
}

/// The point at `t` of a cubic curve.
fn cubic(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (k[0] * a.0 + k[1] * b.0 + k[2] * c.0 + k[3] * d.0, k[0] * a.1 + k[1] * b.1 + k[2] * c.1 + k[3] * d.1)
}

/// A quadratic curve as a cubic one: its two controls and its end.
fn raise(a: (f32, f32), c: (f32, f32), b: (f32, f32)) -> [(f32, f32); 3] {
    let to = |p: (f32, f32)| (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
    [to(a), to(b), b]
}

fn next_num<'a>(toks: &mut impl Iterator<Item = &'a str>) -> Option<f32> {
    toks.next().and_then(|t| t.parse::<f32>().ok()).filter(|v| v.is_finite())
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

/// A coordinate as PowerPoint writes it: up to 5 decimals, no trailing zeros.
fn num(v: f32) -> String {
    let s = format!("{:.5}", if v == 0.0 { 0.0 } else { v });
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.002 && (a.1 - b.1).abs() < 0.002
    }

    #[test]
    fn line_samples_by_length() {
        let p = MotionPath::line(0.4, 0.0);
        assert!(near(p.sample(0.0), (0.0, 0.0)));
        assert!(near(p.sample(0.5), (0.2, 0.0)));
        assert!(near(p.sample(1.0), (0.4, 0.0)));
        assert!(near(p.sample(2.0), (0.4, 0.0)), "clamped");
        assert!((p.length() - 0.4).abs() < 1e-6);
        assert!(p.tangent_deg(0.5).abs() < 0.1);
        assert!((MotionPath::line(0.0, 0.3).tangent_deg(0.5) - 90.0).abs() < 0.1);
    }

    #[test]
    fn freeform_keeps_steady_speed() {
        // An L: 0.3 right then 0.1 down. Half the length is 0.2 along, still on the first leg.
        let p = MotionPath::freeform(&[(0.0, 0.0), (0.3, 0.0), (0.3, 0.1)]);
        assert!((p.length() - 0.4).abs() < 1e-6);
        assert!(near(p.sample(0.5), (0.2, 0.0)));
        assert!(near(p.sample(0.875), (0.3, 0.05)));
        assert!(near(p.end(), (0.3, 0.1)));
        assert_eq!(p.samples(4).len(), 5);
        // Too many points: the end is kept.
        let many: Vec<(f32, f32)> = (0..60).map(|i| (i as f32 / 60.0, 0.0)).collect();
        let p = MotionPath::freeform(&many);
        assert_eq!(p.points().len(), MAX_POINTS);
        assert!(near(p.end(), (59.0 / 60.0, 0.0)));
    }

    #[test]
    fn arc_bows_and_ends() {
        let p = MotionPath::arc(0.3, 0.0, 0.12);
        assert!(near(p.sample(0.0), (0.0, 0.0)));
        assert!(near(p.sample(1.0), (0.3, 0.0)));
        let mid = p.sample(0.5);
        assert!(near(mid, (0.15, -0.12)), "mid {mid:?} bows up by the bow");
        assert!(p.length() > 0.3, "longer than its chord");
        assert!(p.tangent_deg(0.0) < -20.0, "starts heading up-right");
    }

    #[test]
    fn loop_returns_to_start() {
        let p = MotionPath::preset(preset::LOOP);
        assert!(near(p.sample(0.0), (0.0, 0.0)));
        assert!(near(p.sample(1.0), (0.0, 0.0)));
        assert!(p.sample(0.25).0 > 0.05, "goes right first");
        assert!(p.length() > 0.5);
    }

    #[test]
    fn presets_are_distinct_and_sane() {
        for e in 0..preset::COUNT {
            let p = MotionPath::preset(e);
            assert!(p.length() > 0.1, "preset {e}");
            assert!(near(p.sample(0.0), (0.0, 0.0)), "preset {e} starts at the shape");
        }
        assert_eq!(MotionPath::preset(99), MotionPath::preset(preset::LINE_RIGHT));
        for e in 0..preset::COUNT {
            assert_eq!(MotionPath::preset(e).preset_id(), Some(e));
            assert_eq!(MotionPath::from_path(&MotionPath::preset(e).to_pptx_path()).unwrap().preset_id(), Some(e));
        }
        assert_eq!(MotionPath::line(0.5, 0.1).preset_id(), None);
    }

    #[test]
    fn pptx_path_round_trips() {
        for e in 0..preset::COUNT {
            let p = MotionPath::preset(e);
            let s = p.to_pptx_path();
            assert!(s.starts_with("M 0 0"), "{s}");
            assert!(s.ends_with(" E"), "{s}");
            let back = MotionPath::from_path(&s).unwrap();
            assert!(near(back.end(), p.end()), "preset {e}: {s}");
            assert!(near(back.sample(0.5), p.sample(0.5)), "preset {e}: {s}");
            assert_eq!(MotionPath::from_path(&p.to_odf_path()).unwrap().end(), back.end());
        }
        assert_eq!(MotionPath::line(0.25, 0.0).to_pptx_path(), "M 0 0 L 0.25 0 E");
        // PowerPoint also writes relative moves and cubics; both read.
        let p = MotionPath::from_path("M 0.1 0.1 l 0.2 0 E").unwrap();
        assert!(near(p.sample(0.0), (0.1, 0.1)) && near(p.end(), (0.3, 0.1)), "it starts where the file says: {:?}", p.end());
        // No space between a sign and the number before it, and one letter for more than one point.
        let p = MotionPath::from_path("M0,0L.1-.2.3.1 1E-1 0E").unwrap();
        assert_eq!(p.points(), [(0.0, 0.0), (0.1, -0.2), (0.3, 0.1), (0.1, 0.0)]);
        let p = MotionPath::from_path("M 0 0 h 0.2 v 0.1 C 0.3 0.1 0.3 0.3 0.2 0.3 Z").unwrap();
        assert!(p.join == Join::Curves && near(p.end(), (0.0, 0.0)) && near(p.sample(1.0), (0.0, 0.0)));
        let p = MotionPath::from_path("M 0 0 C 0.1 -0.1 0.2 -0.1 0.3 0 E").unwrap();
        assert!(near(p.end(), (0.3, 0.0)));
        assert!(MotionPath::from_path("").is_none());
        assert!(MotionPath::from_path("M 0 0 E").is_none());
        assert!(MotionPath::from_path("banana").is_none());
    }
}
