//! The formulas of an own outline (a:gdLst), as the DrawingML standard lists them.

use super::*;

const TURN: f64 = 21_600_000.0;

/// The values that an outline can name: those of its box, and its own.
pub(super) struct Guides {
    w: f64,
    h: f64,
    own: HashMap<String, f64>,
}

impl Guides {
    /// The guides of `geom` (a:custGeom) in a box of `w` x `h`. One that cannot be worked out has no value.
    pub(super) fn of(geom: &Node, w: f32, h: f32) -> Guides {
        let mut g = Guides { w: w as f64, h: h as f64, own: HashMap::new() };
        for gd in ["a:avLst", "a:gdLst"].iter().filter_map(|l| geom.child(l)).flat_map(|l| l.kids("a:gd")).take(100_000) {
            let Some(name) = gd.attr("name") else { continue };
            match gd.attr("fmla").and_then(|f| g.formula(f)).filter(|v| v.is_finite()) {
                Some(v) => g.own.insert(name.to_string(), v),
                None => g.own.remove(name),
            };
        }
        g
    }

    /// A number, or the value of a name.
    pub(super) fn value(&self, s: &str) -> Option<f64> {
        let s = s.trim();
        self.own.get(s).copied().or_else(|| s.parse::<f64>().ok()).or_else(|| self.of_box(s)).filter(|v| v.is_finite())
    }

    /// The names that each box has: sides, middles, parts of its size, and parts of a full turn.
    fn of_box(&self, s: &str) -> Option<f64> {
        let short = self.w.min(self.h);
        let part = |p: &str, whole: f64| p.parse::<u32>().ok().filter(|d| (2..=32).contains(d)).map(|d| whole / d as f64);
        Some(match s {
            "l" | "t" => 0.0,
            "r" | "w" => self.w,
            "b" | "h" => self.h,
            "hc" => self.w / 2.0,
            "vc" => self.h / 2.0,
            "ss" => short,
            "ls" => self.w.max(self.h),
            "3cd4" => TURN * 0.75,
            "3cd8" => TURN * 0.375,
            "5cd8" => TURN * 0.625,
            "7cd8" => TURN * 0.875,
            _ => {
                return if let Some(p) = s.strip_prefix("ssd") {
                    part(p, short)
                } else if let Some(p) = s.strip_prefix("wd") {
                    part(p, self.w)
                } else if let Some(p) = s.strip_prefix("hd") {
                    part(p, self.h)
                } else if let Some(p) = s.strip_prefix("cd") {
                    part(p, TURN)
                } else {
                    None
                };
            }
        })
    }

    fn formula(&self, f: &str) -> Option<f64> {
        let mut words = f.split_whitespace();
        let op = words.next()?;
        let v: Vec<f64> = words.map(|a| self.value(a)).collect::<Option<_>>()?;
        let angle = |a: f64| (a / TURN * std::f64::consts::TAU).sin_cos();
        Some(match (op, v.as_slice()) {
            ("val", [x]) => *x,
            ("*/", [x, y, z]) => if *z == 0.0 { 0.0 } else { x * y / z },
            ("+-", [x, y, z]) => x + y - z,
            ("+/", [x, y, z]) => if *z == 0.0 { 0.0 } else { (x + y) / z },
            ("?:", [x, y, z]) => if *x > 0.0 { *y } else { *z },
            ("abs", [x]) => x.abs(),
            ("sqrt", [x]) => x.max(0.0).sqrt(),
            ("max", [x, y]) => x.max(*y),
            ("min", [x, y]) => x.min(*y),
            ("mod", [x, y, z]) => (x * x + y * y + z * z).sqrt(),
            ("pin", [low, x, high]) => if x < low { *low } else if x > high { *high } else { *x },
            ("sin", [x, a]) => x * angle(*a).0,
            ("cos", [x, a]) => x * angle(*a).1,
            ("tan", [x, a]) => {
                let (s, c) = angle(*a);
                x * s / c
            }
            ("at2", [x, y]) => y.atan2(*x) / std::f64::consts::TAU * TURN,
            ("cat2", [x, y, z]) => x * z.atan2(*y).cos(),
            ("sat2", [x, y, z]) => x * z.atan2(*y).sin(),
            _ => return None,
        })
    }

    /// The place for the text (a:rect) as shares of the box, when it is not the whole box.
    pub(super) fn text_box(&self, geom: &Node) -> Option<[f32; 4]> {
        let r = geom.child("a:rect")?;
        let v = |a: &str| r.attr(a).and_then(|s| self.value(s));
        let (l, t, r, b) = (v("l")?, v("t")?, v("r")?, v("b")?);
        let (x, y, w, h) = (l / self.w, t / self.h, (r - l) / self.w, (b - t) / self.h);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
        let whole = near(x, 0.0) && near(y, 0.0) && near(w, 1.0) && near(h, 1.0);
        (!whole && w > 1e-4 && h > 1e-4 && [x, y, w, h].iter().all(|v| v.is_finite())).then_some([x as f32, y as f32, w as f32, h as f32])
    }
}
