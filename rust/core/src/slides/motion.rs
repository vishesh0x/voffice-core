//! Motion paths: the route a shape travels during a motion-path animation ([`super::fx::EffectClass::Motion`]).
//!
//! A path is a list of points in slide fractions relative to where the shape starts (the first point is the start,
//! usually `0,0`), joined by straight segments or, for an arc, by one quadratic Bézier. Sampling is by arc length, so
//! a shape moves at a steady speed whatever the path's shape. Paths read and write in PowerPoint's `p:animMotion`
//! syntax (`M 0 0 L 0.25 0 E`, coordinates in slide fractions); the same string is what ODF keeps in `svg:path`
//! (without the trailing `E`).

/// Most points a freeform path keeps (fixed size, so an animation stays `Copy`).
pub const MAX_POINTS: usize = 8;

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
        let mut pts = [(0.0, 0.0); MAX_POINTS];
        for (i, p) in pts.iter_mut().enumerate() {
            let a = std::f32::consts::TAU * i as f32 / (MAX_POINTS - 1) as f32;
            *p = (r * a.sin(), -r * (1.0 - a.cos()));
        }
        MotionPath { points: pts, len: MAX_POINTS as u8, join: Join::Straight }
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

    /// PowerPoint's `p:animMotion/@path`: `M x y L x y … E` (an arc writes its Bézier as `Q cx cy x y`).
    pub fn to_pptx_path(&self) -> String {
        let pts = self.points();
        let mut s = format!("M {} {}", num(pts[0].0), num(pts[0].1));
        if self.join == Join::Arc && pts.len() >= 3 {
            s += &format!(" Q {} {} {} {}", num(pts[1].0), num(pts[1].1), num(pts[2].0), num(pts[2].1));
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

    /// Reads a PowerPoint or ODF motion path (`M`/`L`/`Q`/`C`/`Z`/`E`; a cubic becomes its end point, an arc's
    /// control point is kept). Relative commands (`m`/`l`/`q`/`c`) are taken relative to the previous point.
    /// None when there is no move or no second point.
    pub fn from_path(s: &str) -> Option<Self> {
        let mut toks = s.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty());
        let mut pts: Vec<(f32, f32)> = Vec::new();
        let mut arc = false;
        let mut cur = (0.0f32, 0.0f32);
        while let Some(tok) = toks.next() {
            let rel = tok.chars().next().is_some_and(|c| c.is_ascii_lowercase());
            match tok.to_ascii_uppercase().as_str() {
                "M" | "L" => {
                    let (x, y) = (next_num(&mut toks)?, next_num(&mut toks)?);
                    cur = if rel && !pts.is_empty() { (cur.0 + x, cur.1 + y) } else { (x, y) };
                    pts.push(cur);
                }
                "Q" => {
                    let (cx, cy) = (next_num(&mut toks)?, next_num(&mut toks)?);
                    let (x, y) = (next_num(&mut toks)?, next_num(&mut toks)?);
                    let c = if rel { (cur.0 + cx, cur.1 + cy) } else { (cx, cy) };
                    cur = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                    if pts.len() == 1 {
                        pts.push(c);
                        arc = true;
                    }
                    pts.push(cur);
                }
                "C" => {
                    let _ = (next_num(&mut toks)?, next_num(&mut toks)?, next_num(&mut toks)?, next_num(&mut toks)?);
                    let (x, y) = (next_num(&mut toks)?, next_num(&mut toks)?);
                    cur = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                    pts.push(cur);
                }
                "Z" => {
                    if let Some(first) = pts.first().copied() {
                        pts.push(first);
                        cur = first;
                    }
                }
                "E" => break,
                _ => return None,
            }
        }
        if pts.len() < 2 {
            return None;
        }
        // Paths are relative to where the shape starts: shift so the first point is the origin the sampler expects
        // only when PowerPoint wrote it away from 0,0 (it normally writes M 0 0).
        let start = pts[0];
        if start != (0.0, 0.0) {
            for p in &mut pts {
                *p = (p.0 - start.0, p.1 - start.1);
            }
        }
        Some(if arc && pts.len() == 3 { Self::from_points(&pts, Join::Arc) } else { Self::freeform(&pts) })
    }
}

fn next_num<'a>(toks: &mut impl Iterator<Item = &'a str>) -> Option<f32> {
    toks.next().and_then(|t| t.parse::<f32>().ok())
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
        let many: Vec<(f32, f32)> = (0..20).map(|i| (i as f32 / 20.0, 0.0)).collect();
        let p = MotionPath::freeform(&many);
        assert_eq!(p.points().len(), MAX_POINTS);
        assert!(near(p.end(), (0.95, 0.0)));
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
        assert!(near(p.end(), (0.2, 0.0)), "shifted to the start: {:?}", p.end());
        let p = MotionPath::from_path("M 0 0 C 0.1 -0.1 0.2 -0.1 0.3 0 E").unwrap();
        assert!(near(p.end(), (0.3, 0.0)));
        assert!(MotionPath::from_path("").is_none());
        assert!(MotionPath::from_path("M 0 0 E").is_none());
        assert!(MotionPath::from_path("banana").is_none());
    }
}
