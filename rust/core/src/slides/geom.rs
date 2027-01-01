//! Preset shape geometry for slide shapes.
//!
//! One engine for every platform: it turns a DrawingML preset name (`prstGeom`) and its adjust values into
//! outlines made of moves, lines and Bézier curves, so Android, macOS and Linux draw the same shapes.
//! The formulas follow ECMA-376 `presetShapeDefinitions.xml` where they set the look; a few rare details are simpler.
//! Angles are in degrees, clockwise from the positive x axis (y grows down), as in DrawingML.

use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::OnceLock;

mod more;

const EPS: f32 = 1e-6;

/// One step of an outline. Coordinates use the units of the box given to [`outline`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    /// Start a new figure at (x, y).
    Move(f32, f32),
    /// Straight line to (x, y).
    Line(f32, f32),
    /// Cubic Bézier curve: first control point, second control point, end point.
    Cubic(f32, f32, f32, f32, f32, f32),
    /// Quadratic Bézier curve: control point, end point.
    Quad(f32, f32, f32, f32),
    /// Close the figure with a line back to its start.
    Close,
}

/// One part of a shape, drawn in order. A part can hold more than one figure (a hole is a figure that turns the other way).
#[derive(Debug, Clone, PartialEq)]
pub struct SubPath {
    /// The drawing steps.
    pub cmds: Vec<PathCmd>,
    /// True when the part gets the shape's fill.
    pub fill: bool,
    /// True when the part gets the shape's line.
    pub stroke: bool,
    /// Fill shading as in DrawingML: 0 normal, -1 darker (for example a cube side), +1 lighter (for example the top of a can).
    pub shade: i8,
}

/// The full outline of a preset shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    /// The parts, in drawing order.
    pub paths: Vec<SubPath>,
    /// Text rectangle inside the shape (left, top, right, bottom), in the same units as the box.
    pub text: (f32, f32, f32, f32),
    /// True for lines and connectors, which have no inside.
    pub open: bool,
}

type Rect = (f32, f32, f32, f32);
type Pt = (f32, f32);

const MENU: &[(&str, &[&str])] = &[
    ("lines", &["line", "straightConnector1", "bentConnector2", "bentConnector3", "bentConnector4", "curvedConnector2", "curvedConnector3"]),
    ("basic", &[
        "rect", "roundRect", "snip1Rect", "snip2SameRect", "round1Rect", "round2SameRect", "ellipse", "triangle", "rtTriangle", "diamond",
        "parallelogram", "trapezoid", "pentagon", "hexagon", "heptagon", "octagon", "decagon", "dodecagon", "pie", "chord", "teardrop",
        "frame", "halfFrame", "corner", "diagStripe", "plus", "plaque", "can", "cube", "bevel", "donut", "noSmoking", "blockArc",
        "foldedCorner", "smileyFace", "heart", "lightningBolt", "sun", "moon", "cloud", "arc", "bracketPair", "bracePair",
        "leftBracket", "rightBracket", "leftBrace", "rightBrace",
    ]),
    ("arrows", &[
        "rightArrow", "leftArrow", "upArrow", "downArrow", "leftRightArrow", "upDownArrow", "quadArrow", "leftRightUpArrow", "bentArrow",
        "uturnArrow", "leftUpArrow", "bentUpArrow", "curvedRightArrow", "curvedLeftArrow", "curvedUpArrow", "curvedDownArrow",
        "stripedRightArrow", "notchedRightArrow", "homePlate", "chevron", "rightArrowCallout", "leftArrowCallout", "upArrowCallout",
        "downArrowCallout", "circularArrow",
    ]),
    ("flowchart", &[
        "flowChartProcess", "flowChartAlternateProcess", "flowChartDecision", "flowChartInputOutput", "flowChartPredefinedProcess",
        "flowChartInternalStorage", "flowChartDocument", "flowChartMultidocument", "flowChartTerminator", "flowChartPreparation",
        "flowChartManualInput", "flowChartManualOperation", "flowChartConnector", "flowChartOffpageConnector", "flowChartPunchedCard",
        "flowChartPunchedTape", "flowChartSummingJunction", "flowChartOr", "flowChartCollate", "flowChartSort", "flowChartExtract",
        "flowChartMerge", "flowChartOnlineStorage", "flowChartDelay", "flowChartMagneticTape", "flowChartMagneticDisk",
        "flowChartMagneticDrum", "flowChartDisplay",
    ]),
    ("stars", &[
        "star4", "star5", "star6", "star7", "star8", "star10", "star12", "star16", "star24", "star32", "irregularSeal1", "irregularSeal2",
        "ribbon2", "ellipseRibbon2", "wave", "doubleWave", "verticalScroll", "horizontalScroll",
    ]),
    ("callouts", &[
        "wedgeRectCallout", "wedgeRoundRectCallout", "wedgeEllipseCallout", "cloudCallout", "borderCallout1", "borderCallout2",
        "accentCallout1", "callout1",
    ]),
];

/// Presets that LibreOffice has a native `draw:type` for. The others use LibreOffice's own "ooxml-" names.
const NATIVE: &[(&str, &str)] = &[
    ("rect", "rectangle"), ("roundRect", "round-rectangle"), ("ellipse", "ellipse"), ("triangle", "isosceles-triangle"),
    ("rtTriangle", "right-triangle"), ("diamond", "diamond"), ("parallelogram", "parallelogram"), ("trapezoid", "trapezoid"),
    ("pentagon", "pentagon"), ("hexagon", "hexagon"), ("octagon", "octagon"), ("plus", "cross"), ("can", "can"), ("cube", "cube"),
    ("donut", "ring"), ("blockArc", "block-arc"), ("foldedCorner", "paper"), ("smileyFace", "smiley"), ("sun", "sun"), ("moon", "moon"),
    ("heart", "heart"), ("lightningBolt", "lightning"), ("noSmoking", "forbidden"), ("frame", "frame"), ("bevel", "quad-bevel"),
    ("pie", "circle-pie"), ("bracketPair", "bracket-pair"), ("bracePair", "brace-pair"), ("leftBracket", "left-bracket"),
    ("rightBracket", "right-bracket"), ("leftBrace", "left-brace"), ("rightBrace", "right-brace"),
    ("rightArrow", "right-arrow"), ("leftArrow", "left-arrow"), ("upArrow", "up-arrow"), ("downArrow", "down-arrow"),
    ("leftRightArrow", "left-right-arrow"), ("upDownArrow", "up-down-arrow"), ("quadArrow", "quad-arrow"), ("chevron", "chevron"),
    ("homePlate", "pentagon-right"), ("notchedRightArrow", "notched-right-arrow"), ("stripedRightArrow", "striped-right-arrow"),
    ("circularArrow", "circular-arrow"), ("rightArrowCallout", "right-arrow-callout"), ("leftArrowCallout", "left-arrow-callout"),
    ("upArrowCallout", "up-arrow-callout"), ("downArrowCallout", "down-arrow-callout"),
    ("flowChartProcess", "flowchart-process"), ("flowChartAlternateProcess", "flowchart-alternate-process"),
    ("flowChartDecision", "flowchart-decision"), ("flowChartInputOutput", "flowchart-data"),
    ("flowChartPredefinedProcess", "flowchart-predefined-process"), ("flowChartInternalStorage", "flowchart-internal-storage"),
    ("flowChartDocument", "flowchart-document"), ("flowChartMultidocument", "flowchart-multidocument"),
    ("flowChartTerminator", "flowchart-terminator"), ("flowChartPreparation", "flowchart-preparation"),
    ("flowChartManualInput", "flowchart-manual-input"), ("flowChartManualOperation", "flowchart-manual-operation"),
    ("flowChartConnector", "flowchart-connector"), ("flowChartOffpageConnector", "flowchart-off-page-connector"),
    ("flowChartPunchedCard", "flowchart-card"), ("flowChartPunchedTape", "flowchart-punched-tape"),
    ("flowChartSummingJunction", "flowchart-summing-junction"), ("flowChartOr", "flowchart-or"), ("flowChartCollate", "flowchart-collate"),
    ("flowChartSort", "flowchart-sort"), ("flowChartExtract", "flowchart-extract"), ("flowChartMerge", "flowchart-merge"),
    ("flowChartOnlineStorage", "flowchart-stored-data"), ("flowChartDelay", "flowchart-delay"),
    ("flowChartMagneticTape", "flowchart-sequential-access"), ("flowChartMagneticDisk", "flowchart-magnetic-disk"),
    ("flowChartMagneticDrum", "flowchart-direct-access-storage"), ("flowChartDisplay", "flowchart-display"),
    ("star4", "star4"), ("star5", "star5"), ("star6", "star6"), ("star8", "star8"), ("star12", "star12"), ("star24", "star24"),
    ("irregularSeal1", "bang"), ("verticalScroll", "vertical-scroll"), ("horizontalScroll", "horizontal-scroll"),
    ("wedgeRectCallout", "rectangular-callout"), ("wedgeRoundRectCallout", "round-rectangular-callout"),
    ("wedgeEllipseCallout", "round-callout"), ("cloudCallout", "cloud-callout"),
];

fn all_names() -> impl Iterator<Item = &'static str> {
    MENU.iter().flat_map(|(_, ns)| ns.iter().copied())
}

/// Every preset the engine draws, grouped for a menu: (group id, names).
/// Groups: "lines", "basic", "arrows", "flowchart", "stars", "callouts".
pub fn menu() -> Vec<(&'static str, Vec<&'static str>)> {
    MENU.iter().map(|(g, ns)| (*g, ns.to_vec())).collect()
}

/// True when `name` is a preset this engine draws (every menu name, plus the internal "lineInv").
pub fn is_known(name: &str) -> bool {
    name == "lineInv" || all_names().any(|n| n == name)
}

/// ODF `draw:type` for a preset, as LibreOffice names it (for example "flowchart-decision").
/// A preset with no native LibreOffice type gets the "ooxml-" name that LibreOffice itself uses for it;
/// an unknown name gets "rectangle".
pub fn odf_type(name: &str) -> &'static str {
    static OOXML: OnceLock<Vec<(&'static str, String)>> = OnceLock::new();
    let name = if name == "lineInv" { "line" } else { name };
    if let Some((_, t)) = NATIVE.iter().find(|(n, _)| *n == name) {
        return t;
    }
    OOXML
        .get_or_init(|| all_names().map(|n| (n, format!("ooxml-{n}"))).collect())
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("rectangle", |(_, t)| t.as_str())
}

/// The preset for an ODF `draw:type`. Accepts LibreOffice names and "ooxml-" names; an unknown type gives "rect".
pub fn from_odf(t: &str) -> String {
    let t = t.trim();
    let bare = t.strip_prefix("ooxml-").unwrap_or(t);
    if is_known(bare) {
        return bare.to_string();
    }
    NATIVE.iter().find(|(_, o)| *o == t || *o == bare).map_or("rect", |(n, _)| n).to_string()
}

// ---------------------------------------------------------------------------------------------------------------
// Path building helpers

#[derive(Default)]
struct Pen(Vec<PathCmd>);

impl Pen {
    fn m(mut self, x: f32, y: f32) -> Self {
        self.0.push(PathCmd::Move(x, y));
        self
    }
    fn l(mut self, x: f32, y: f32) -> Self {
        self.0.push(PathCmd::Line(x, y));
        self
    }
    fn lp(self, p: Pt) -> Self {
        self.l(p.0, p.1)
    }
    fn c(mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) -> Self {
        self.0.push(PathCmd::Cubic(x1, y1, x2, y2, x, y));
        self
    }
    fn q(mut self, x1: f32, y1: f32, x: f32, y: f32) -> Self {
        self.0.push(PathCmd::Quad(x1, y1, x, y));
        self
    }
    fn z(mut self) -> Self {
        self.0.push(PathCmd::Close);
        self
    }
    /// A polyline through `p`, starting a new figure.
    fn pts(mut self, p: &[Pt]) -> Self {
        for (i, &(x, y)) in p.iter().enumerate() {
            self = if i == 0 { self.m(x, y) } else { self.l(x, y) };
        }
        self
    }
    fn cur(&self) -> Option<Pt> {
        match *self.0.last()? {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => Some((x, y)),
            PathCmd::Close => None,
        }
    }
    /// Elliptic arc around (cx, cy) from angle `st` over `sw` degrees (negative = counter-clockwise), as cubic Béziers.
    /// Starts a figure if none is open, else joins with a line when the pen is elsewhere.
    fn arc(mut self, cx: f32, cy: f32, rx: f32, ry: f32, st: f32, sw: f32) -> Self {
        let (a0, a1) = (st.to_radians(), (st + sw).to_radians());
        let at = |t: f32| (cx + rx * t.cos(), cy + ry * t.sin());
        let p0 = at(a0);
        match self.cur() {
            None => self = self.m(p0.0, p0.1),
            Some(c) if (c.0 - p0.0).abs() + (c.1 - p0.1).abs() > 1e-4 => self = self.lp(p0),
            _ => {}
        }
        if rx.abs() < EPS || ry.abs() < EPS || sw.abs() < EPS {
            let p1 = at(a1);
            return if (p1.0 - p0.0).abs() + (p1.1 - p0.1).abs() > 1e-4 { self.lp(p1) } else { self };
        }
        let n = (sw.abs() / 90.0).ceil().max(1.0) as usize;
        let d = (a1 - a0) / n as f32;
        let k = 4.0 / 3.0 * (d / 4.0).tan();
        for i in 0..n {
            let (s, e) = (a0 + d * i as f32, a0 + d * (i + 1) as f32);
            let (cs, sn, ce, se) = (s.cos(), s.sin(), e.cos(), e.sin());
            self = self.c(cx + rx * (cs - k * sn), cy + ry * (sn + k * cs), cx + rx * (ce + k * se), cy + ry * (se - k * ce), cx + rx * ce, cy + ry * se);
        }
        self
    }
    /// A whole closed ellipse; `rev` turns it counter-clockwise (for holes).
    fn ell(self, cx: f32, cy: f32, rx: f32, ry: f32, rev: bool) -> Self {
        self.arc(cx, cy, rx, ry, 0.0, if rev { -360.0 } else { 360.0 }).z()
    }
    fn v(self) -> Vec<PathCmd> {
        self.0
    }
}

/// The place at an angle (degrees, clockwise) on an ellipse.
fn polar_at(cx: f32, cy: f32, rx: f32, ry: f32, a: f32) -> Pt {
    let a = a.to_radians();
    (cx + rx * a.cos(), cy + ry * a.sin())
}

fn poly(p: &[Pt]) -> Vec<PathCmd> {
    Pen::default().pts(p).z().v()
}

fn rectp(x0: f32, y0: f32, x1: f32, y1: f32) -> [Pt; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

fn rect(w: f32, h: f32) -> Vec<PathCmd> {
    poly(&rectp(0.0, 0.0, w, h))
}

/// Rounded rectangle, clockwise; corner radii (rx, ry) for top-left, top-right, bottom-right, bottom-left.
fn rrect(x0: f32, y0: f32, x1: f32, y1: f32, r: [Pt; 4]) -> Pen {
    Pen::default()
        .m(x0 + r[0].0, y0)
        .l(x1 - r[1].0, y0)
        .arc(x1 - r[1].0, y0 + r[1].1, r[1].0, r[1].1, 270.0, 90.0)
        .l(x1, y1 - r[2].1)
        .arc(x1 - r[2].0, y1 - r[2].1, r[2].0, r[2].1, 0.0, 90.0)
        .l(x0 + r[3].0, y1)
        .arc(x0 + r[3].0, y1 - r[3].1, r[3].0, r[3].1, 90.0, 90.0)
        .l(x0, y0 + r[0].1)
        .arc(x0 + r[0].0, y0 + r[0].1, r[0].0, r[0].1, 180.0, 90.0)
        .z()
}

fn ellipse(w: f32, h: f32) -> Vec<PathCmd> {
    Pen::default().ell(w / 2.0, h / 2.0, w / 2.0, h / 2.0, false).v()
}

/// Text rectangle of an ellipse: the square inscribed at 45 degrees.
fn ell_text(w: f32, h: f32) -> Rect {
    let k = 0.5 - FRAC_1_SQRT_2 / 2.0;
    (w * k, h * k, w * (1.0 - k), h * (1.0 - k))
}

/// Maps every point of `c` with `f`.
fn tf(c: &[PathCmd], f: impl Fn(f32, f32) -> Pt) -> Vec<PathCmd> {
    c.iter()
        .map(|&k| match k {
            PathCmd::Move(x, y) => {
                let p = f(x, y);
                PathCmd::Move(p.0, p.1)
            }
            PathCmd::Line(x, y) => {
                let p = f(x, y);
                PathCmd::Line(p.0, p.1)
            }
            PathCmd::Cubic(a, b, c, d, x, y) => {
                let (p, q, r) = (f(a, b), f(c, d), f(x, y));
                PathCmd::Cubic(p.0, p.1, q.0, q.1, r.0, r.1)
            }
            PathCmd::Quad(a, b, x, y) => {
                let (p, r) = (f(a, b), f(x, y));
                PathCmd::Quad(p.0, p.1, r.0, r.1)
            }
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

/// Appends `b` to `a`, turning the moves of `b` into lines (one joined figure).
fn join(mut a: Vec<PathCmd>, b: &[PathCmd]) -> Vec<PathCmd> {
    a.extend(b.iter().map(|&k| if let PathCmd::Move(x, y) = k { PathCmd::Line(x, y) } else { k }));
    a
}

fn fs(cmds: Vec<PathCmd>) -> SubPath {
    SubPath { cmds, fill: true, stroke: true, shade: 0 }
}
fn shd(cmds: Vec<PathCmd>, shade: i8) -> SubPath {
    SubPath { cmds, fill: true, stroke: true, shade }
}
fn fo(cmds: Vec<PathCmd>) -> SubPath {
    SubPath { cmds, fill: true, stroke: false, shade: 0 }
}
fn so(cmds: Vec<PathCmd>) -> SubPath {
    SubPath { cmds, fill: false, stroke: true, shade: 0 }
}
/// An open stroke with a closed fill behind it (brackets, braces).
fn two(open: Vec<PathCmd>) -> Vec<SubPath> {
    let mut closed = open.clone();
    closed.push(PathCmd::Close);
    vec![fo(closed), so(open)]
}
fn o(paths: Vec<SubPath>, text: Rect) -> Outline {
    Outline { paths, text, open: false }
}

/// Clockwise sweep from angle `s` to angle `e`, in (0, 360].
fn sweep(s: f32, e: f32) -> f32 {
    let d = (e - s).rem_euclid(360.0);
    if d < 1e-3 { 360.0 } else { d }
}

/// Scales points of a unit shape so their bounding box fills w x h.
struct Fit {
    x0: f32,
    y0: f32,
    sx: f32,
    sy: f32,
}

impl Fit {
    fn new(p: &[Pt], w: f32, h: f32) -> Fit {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in p {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        Fit { x0, y0, sx: w / (x1 - x0).max(EPS), sy: h / (y1 - y0).max(EPS) }
    }
    fn p(&self, (x, y): Pt) -> Pt {
        ((x - self.x0) * self.sx, (y - self.y0) * self.sy)
    }
    fn all(&self, p: &[Pt]) -> Vec<Pt> {
        p.iter().map(|&q| self.p(q)).collect()
    }
    /// The unit square of half size `r` around the centre, mapped to the box.
    fn square(&self, r: f32) -> Rect {
        let (a, b) = (self.p((-r, -r)), self.p((r, r)));
        (a.0, a.1, b.0, b.1)
    }
}

fn polar(n: usize, st: f32, r: impl Fn(usize) -> f32) -> Vec<Pt> {
    (0..n)
        .map(|k| {
            let t = (st + 360.0 * k as f32 / n as f32).to_radians();
            (r(k) * t.cos(), r(k) * t.sin())
        })
        .collect()
}

/// Regular polygon with `n` corners, the first at angle `st`, stretched to fill the box.
fn regular(n: usize, st: f32, w: f32, h: f32) -> Outline {
    let u = polar(n, st, |_| 1.0);
    let f = Fit::new(&u, w, h);
    o(vec![fs(poly(&f.all(&u)))], f.square(0.62))
}

/// Star with `n` points and inner radius `inner` (outer radius 1), the first point at angle `st`, stretched to fill the box.
fn star(n: usize, inner: f32, st: f32, w: f32, h: f32) -> Outline {
    let u = polar(2 * n, st, |k| if k % 2 == 0 { 1.0 } else { inner });
    let f = Fit::new(&u, w, h);
    o(vec![fs(poly(&f.all(&u)))], f.square(inner * FRAC_1_SQRT_2))
}

/// Points given on a g x g grid, scaled to w x h.
fn grid(p: &[Pt], g: f32, w: f32, h: f32) -> Vec<Pt> {
    p.iter().map(|&(x, y)| (x * w / g, y * h / g)).collect()
}

/// Turns a shape drawn pointing right: dir 0 right, 1 left (mirror), 2 down (transpose), 3 up.
/// Shapes for dir 2 and 3 are drawn in a frame of h x w.
fn dmap(dir: u8, w: f32, h: f32, x: f32, y: f32) -> Pt {
    match dir {
        1 => (w - x, y),
        2 => (y, x),
        3 => (y, h - x),
        _ => (x, y),
    }
}

/// The frame (along, across) a turned shape is drawn in.
fn dframe(dir: u8, w: f32, h: f32) -> Pt {
    if dir >= 2 { (h, w) } else { (w, h) }
}

fn turn(x: &Cx, dir: u8, out: Outline) -> Outline {
    let m = |a: f32, b: f32| dmap(dir, x.w, x.h, a, b);
    let (p, q) = (m(out.text.0, out.text.1), m(out.text.2, out.text.3));
    Outline {
        paths: out.paths.into_iter().map(|s| SubPath { cmds: tf(&s.cmds, m), ..s }).collect(),
        text: (p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)),
        open: out.open,
    }
}

/// Box size and adjust values of one call.
struct Cx<'a> {
    w: f32,
    h: f32,
    ss: f32,
    hc: f32,
    vc: f32,
    adj: &'a [f32],
}

impl Cx<'_> {
    /// Adjust value `i` as a fraction (DrawingML units / 100000), or the default `d`.
    fn a(&self, i: usize, d: f32) -> f32 {
        self.adj.get(i).copied().filter(|v| v.is_finite()).unwrap_or(d) / 100000.0
    }
    /// Adjust value `i` as an angle in degrees (DrawingML units / 60000), or the default `d`.
    fn deg(&self, i: usize, d: f32) -> f32 {
        self.adj.get(i).copied().filter(|v| v.is_finite()).unwrap_or(d) / 60000.0
    }
    fn full(&self) -> Rect {
        (0.0, 0.0, self.w, self.h)
    }
    fn one(&self, c: Vec<PathCmd>) -> Outline {
        o(vec![fs(c)], self.full())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Public entry points

/// Outline of preset `name` (DrawingML prstGeom name, e.g. "rect", "flowChartDecision") in a box of w x h starting at (0,0).
/// `adj` overrides adjust values in order (DrawingML adj, adj1, adj2... in 1/100000 units, angles in 1/60000 degree);
/// empty = defaults. Unknown names -> rect.
pub fn outline(name: &str, w: f32, h: f32, adj: &[f32]) -> Outline {
    let w = if w.is_finite() { w.max(0.0) } else { 0.0 };
    let h = if h.is_finite() { h.max(0.0) } else { 0.0 };
    if let Some(spec) = name.strip_prefix(CUSTOM) {
        if let Some(o) = custom(spec, w, h) {
            return o;
        }
    }
    let x = Cx { w, h, ss: w.min(h), hc: w / 2.0, vc: h / 2.0, adj };
    lines(name, &x)
        .or_else(|| basic(name, &x))
        .or_else(|| arrows(name, &x))
        .or_else(|| flow(name, &x))
        .or_else(|| stars(name, &x))
        .or_else(|| callouts(name, &x))
        .or_else(|| more::more(name, &x))
        .unwrap_or_else(|| x.one(rect(w, h)))
}

/// The line `p` of width `lw` without the parts that its heads cover (the kinds of [`arrow_head`] at its start and its end):
/// a thick line does not show beside the point of a triangle.
pub fn cut_for_heads(p: &SubPath, head: u8, tail: u8, lw: f32) -> SubPath {
    let size = if lw.is_finite() { lw.abs().max(0.5) * 3.0 } else { 1.5 };
    let cut = |kind: u8| match kind { 1 => size * 0.5, 2 => size * 0.4, 5 => size * 0.15, _ => 0.0 };
    let (a, b) = (cut(head), cut(tail));
    if a + b == 0.0 || p.cmds.len() < 2 || p.cmds.contains(&PathCmd::Close) || p.cmds.iter().filter(|c| matches!(c, PathCmd::Move(..))).count() != 1 {
        return p.clone();
    }
    let mut out = p.clone();
    if b > 0.0 {
        out.cmds = cut_start(&backward(&out.cmds), b);
        out.cmds = backward(&out.cmds);
    }
    if a > 0.0 {
        out.cmds = cut_start(&out.cmds, a);
    }
    out
}

/// One open figure without the first `by` points of its length; at least a fifth of its first step stays.
fn cut_start(cmds: &[PathCmd], by: f32) -> Vec<PathCmd> {
    let (Some(PathCmd::Move(x, y)), Some(first)) = (cmds.first().copied(), cmds.get(1).copied()) else { return cmds.to_vec() };
    let mix = |p: Pt, q: Pt, t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
    let far = |p: Pt, q: Pt| (q.0 - p.0).hypot(q.1 - p.1);
    let p0 = (x, y);
    let mut out = cmds.to_vec();
    let (start, step) = match first {
        PathCmd::Line(a, b) => (mix(p0, (a, b), (by / far(p0, (a, b)).max(EPS)).min(0.4)), first),
        PathCmd::Cubic(a, b, c, d, e, f) => {
            let (p1, p2, p3) = ((a, b), (c, d), (e, f));
            // The share of the curve whose chord is as long as the cut.
            let at = |t: f32| {
                let (q0, q1, q2) = (mix(p0, p1, t), mix(p1, p2, t), mix(p2, p3, t));
                let (r0, r1) = (mix(q0, q1, t), mix(q1, q2, t));
                (mix(r0, r1, t), r1, q2)
            };
            let (mut lo, mut hi) = (0.0f32, 0.8f32);
            for _ in 0..20 {
                let t = (lo + hi) / 2.0;
                if far(p0, at(t).0) < by { lo = t } else { hi = t }
            }
            let (s, c1, c2) = at(lo);
            (s, PathCmd::Cubic(c1.0, c1.1, c2.0, c2.1, e, f))
        }
        PathCmd::Quad(a, b, e, f) => {
            let t = (by / (far(p0, (a, b)) * 2.0).max(EPS)).min(0.8);
            let (q0, q1) = (mix(p0, (a, b), t), mix((a, b), (e, f), t));
            (mix(q0, q1, t), PathCmd::Quad(q1.0, q1.1, e, f))
        }
        _ => return out,
    };
    out[0] = PathCmd::Move(start.0, start.1);
    out[1] = step;
    out
}

/// The same figure, drawn from its end to its start.
pub(crate) fn backward(f: &[PathCmd]) -> Vec<PathCmd> {
    let end = |c: &PathCmd| match *c {
        PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => Some((x, y)),
        PathCmd::Close => None,
    };
    let steps: Vec<&PathCmd> = f.iter().filter(|c| **c != PathCmd::Close).collect();
    let Some(last) = steps.last().and_then(|c| end(c)) else { return f.to_vec() };
    let mut out = vec![PathCmd::Move(last.0, last.1)];
    for w in steps.windows(2).rev() {
        let Some((x, y)) = end(w[0]) else { continue };
        out.push(match *w[1] {
            PathCmd::Cubic(a, b, c, d, ..) => PathCmd::Cubic(c, d, a, b, x, y),
            PathCmd::Quad(a, b, ..) => PathCmd::Quad(a, b, x, y),
            _ => PathCmd::Line(x, y),
        });
    }
    if f.contains(&PathCmd::Close) {
        out.push(PathCmd::Close);
    }
    out
}

/// Arrow heads for lines and connectors: kind 0 none, 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 open arrow ("arrow").
/// Returns the head outline at the end point `tip` of a line coming from `from`, sized for line width `lw`.
pub fn arrow_head(kind: u8, from: Pt, tip: Pt, lw: f32) -> SubPath {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let len = dx.hypot(dy);
    let (ux, uy) = if len > EPS { (dx / len, dy / len) } else { (1.0, 0.0) };
    let s = if lw.is_finite() { lw.abs().max(0.5) * 3.0 } else { 1.5 };
    // A point `along` the line from the tip (negative = back toward `from`) and `across` it.
    let p = |along: f32, across: f32| (tip.0 + ux * along - uy * across, tip.1 + uy * along + ux * across);
    match kind {
        1 => fs(poly(&[tip, p(-s, s / 2.0), p(-s, -s / 2.0)])),
        2 => fs(poly(&[tip, p(-s, s / 2.0), p(-0.6 * s, 0.0), p(-s, -s / 2.0)])),
        3 => fs(poly(&[p(s / 2.0, 0.0), p(0.0, s / 2.0), p(-s / 2.0, 0.0), p(0.0, -s / 2.0)])),
        4 => fs(tf(&Pen::default().ell(0.0, 0.0, s / 2.0, s / 2.0, false).v(), p)),
        5 => so(Pen::default().pts(&[p(-s, s / 2.0), tip, p(-s, -s / 2.0)]).v()),
        _ => SubPath { cmds: Vec::new(), fill: false, stroke: false, shade: 0 },
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Groups

fn lines(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, hc, vc) = (x.w, x.h, x.hc, x.vc);
    let p = Pen::default().m(0.0, 0.0);
    let c = match n {
        "line" | "straightConnector1" => p.l(w, h),
        "lineInv" => Pen::default().m(0.0, h).l(w, 0.0),
        "bentConnector2" => p.l(w, 0.0).l(w, h),
        "bentConnector3" => {
            let x1 = w * x.a(0, 50000.0);
            p.l(x1, 0.0).l(x1, h).l(w, h)
        }
        "bentConnector4" => {
            let (x1, y2) = (w * x.a(0, 50000.0), h * x.a(1, 50000.0));
            p.l(x1, 0.0).l(x1, y2).l(w, y2).l(w, h)
        }
        "curvedConnector2" => p.c(hc, 0.0, w, vc, w, h),
        "curvedConnector3" => {
            let x2 = w * x.a(0, 50000.0);
            p.c(x2 / 2.0, 0.0, x2, h / 4.0, x2, vc).c(x2, h * 0.75, (w + x2) / 2.0, h, w, h)
        }
        _ => return None,
    };
    Some(Outline { paths: vec![so(c.v())], text: x.full(), open: true })
}

const LIGHTNING: [Pt; 11] = [
    (8472.0, 0.0), (12860.0, 6080.0), (11050.0, 6797.0), (16577.0, 12007.0), (14767.0, 12877.0), (21600.0, 21600.0),
    (10012.0, 14915.0), (12222.0, 13987.0), (5022.0, 9705.0), (7602.0, 8382.0), (0.0, 3890.0),
];

/// A cloud: round lobes around an ellipse, with uneven spacing so it looks drawn by hand.
fn cloud(w: f32, h: f32) -> Vec<PathCmd> {
    const ANG: [f32; 11] = [0.0, 32.0, 62.0, 95.0, 128.0, 160.0, 192.0, 222.0, 255.0, 290.0, 325.0];
    let (hc, vc) = (w / 2.0, h / 2.0);
    let u: Vec<Pt> = ANG.iter().map(|a| (0.8 * a.to_radians().cos(), 0.8 * a.to_radians().sin())).collect();
    let m = |(a, b): Pt| (hc + hc * a, vc + vc * b);
    let mut p = Pen::default().m(m(u[0]).0, m(u[0]).1);
    for (a, b) in u.iter().zip(u.iter().cycle().skip(1)) {
        // Outward normal of the chord, 0.55 times as long: each lobe bulges out like a half circle.
        let (nx, ny) = ((b.1 - a.1) * 0.55, -(b.0 - a.0) * 0.55);
        let (c1, c2, e) = (m((a.0 + nx, a.1 + ny)), m((b.0 + nx, b.1 + ny)), m(*b));
        p = p.c(c1.0, c1.1, c2.0, c2.1, e.0, e.1);
    }
    p.z().v()
}

fn basic(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, ss, hc, vc) = (x.w, x.h, x.ss, x.hc, x.vc);
    Some(match n {
        "rect" => x.one(rect(w, h)),
        "roundRect" => {
            let r = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            let i = r * (1.0 - FRAC_1_SQRT_2);
            o(vec![fs(rrect(0.0, 0.0, w, h, [(r, r); 4]).v())], (i, i, w - i, h - i))
        }
        "snip1Rect" => {
            let d = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            o(vec![fs(poly(&[(0.0, 0.0), (w - d, 0.0), (w, d), (w, h), (0.0, h)]))], (0.0, d / 2.0, w - d / 2.0, h))
        }
        "snip2SameRect" => {
            let (d1, d2) = (ss * x.a(0, 16667.0).clamp(0.0, 0.5), ss * x.a(1, 0.0).clamp(0.0, 0.5));
            let c = poly(&[(d1, 0.0), (w - d1, 0.0), (w, d1), (w, h - d2), (w - d2, h), (d2, h), (0.0, h - d2), (0.0, d1)]);
            o(vec![fs(c)], (d1.max(d2) / 2.0, d1 / 2.0, w - d1.max(d2) / 2.0, h - d2 / 2.0))
        }
        "round1Rect" => {
            let r = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            x.one(rrect(0.0, 0.0, w, h, [(0.0, 0.0), (r, r), (0.0, 0.0), (0.0, 0.0)]).v())
        }
        "round2SameRect" => {
            let (r1, r2) = (ss * x.a(0, 16667.0).clamp(0.0, 0.5), ss * x.a(1, 0.0).clamp(0.0, 0.5));
            x.one(rrect(0.0, 0.0, w, h, [(r1, r1), (r1, r1), (r2, r2), (r2, r2)]).v())
        }
        "ellipse" => o(vec![fs(ellipse(w, h))], ell_text(w, h)),
        "triangle" => {
            let t = w * x.a(0, 50000.0).clamp(0.0, 1.0);
            o(vec![fs(poly(&[(t, 0.0), (w, h), (0.0, h)]))], (t / 2.0, vc, (t + w) / 2.0, h))
        }
        "rtTriangle" => o(vec![fs(poly(&[(0.0, 0.0), (w, h), (0.0, h)]))], (w / 12.0, h * 7.0 / 12.0, w * 7.0 / 12.0, h * 11.0 / 12.0)),
        "diamond" => o(vec![fs(poly(&[(hc, 0.0), (w, vc), (hc, h), (0.0, vc)]))], (w / 4.0, h / 4.0, w * 0.75, h * 0.75)),
        "parallelogram" => {
            let d = (ss * x.a(0, 25000.0).max(0.0)).min(w);
            o(vec![fs(poly(&[(d, 0.0), (w, 0.0), (w - d, h), (0.0, h)]))], (d / 2.0, 0.0, w - d / 2.0, h))
        }
        "trapezoid" => {
            let d = (ss * x.a(0, 25000.0).max(0.0)).min(hc);
            o(vec![fs(poly(&[(0.0, h), (d, 0.0), (w - d, 0.0), (w, h)]))], (d / 2.0, 0.0, w - d / 2.0, h))
        }
        "pentagon" => regular(5, -90.0, w, h),
        "hexagon" => {
            let d = (ss * x.a(0, 25000.0).max(0.0)).min(hc);
            let c = poly(&[(0.0, vc), (d, 0.0), (w - d, 0.0), (w, vc), (w - d, h), (d, h)]);
            o(vec![fs(c)], (d / 2.0, h / 4.0, w - d / 2.0, h * 0.75))
        }
        "heptagon" => regular(7, -90.0, w, h),
        "octagon" => {
            let d = ss * x.a(0, 29289.0).clamp(0.0, 0.5);
            let c = poly(&[(d, 0.0), (w - d, 0.0), (w, d), (w, h - d), (w - d, h), (d, h), (0.0, h - d), (0.0, d)]);
            o(vec![fs(c)], (d / 2.0, d / 2.0, w - d / 2.0, h - d / 2.0))
        }
        "decagon" => regular(10, 0.0, w, h),
        "dodecagon" => regular(12, 15.0, w, h),
        "pie" => {
            let s = x.deg(0, 0.0);
            let sw = sweep(s, x.deg(1, 16_200_000.0));
            o(vec![fs(Pen::default().m(hc, vc).arc(hc, vc, hc, vc, s, sw).z().v())], ell_text(w, h))
        }
        "chord" => {
            let s = x.deg(0, 2_700_000.0);
            let sw = sweep(s, x.deg(1, 16_200_000.0));
            o(vec![fs(Pen::default().arc(hc, vc, hc, vc, s, sw).z().v())], ell_text(w, h))
        }
        "teardrop" => {
            // The top-right quarter runs out to a point; at adj 100000 the point is the box corner.
            let t = x.a(0, 100000.0).clamp(0.0, 2.0);
            let (tx, ty) = (hc + hc * t, vc - vc * t);
            let c = Pen::default()
                .m(0.0, vc)
                .arc(hc, vc, hc, vc, 180.0, 90.0)
                .q(tx, ty.min(0.0), tx, ty)
                .q(w.max(tx), ty, w, vc)
                .arc(hc, vc, hc, vc, 0.0, 180.0)
                .z();
            o(vec![fs(c.v())], ell_text(w, h))
        }
        "frame" => {
            let d = ss * x.a(0, 12500.0).clamp(0.0, 0.5);
            let c = [poly(&rectp(0.0, 0.0, w, h)), poly(&[(d, d), (d, h - d), (w - d, h - d), (w - d, d)])].concat();
            o(vec![fs(c)], (d, d, w - d, h - d))
        }
        "halfFrame" => {
            let y1 = (ss * x.a(0, 33333.0).max(0.0)).min(h);
            let x1 = (ss * x.a(1, 33333.0).max(0.0)).min(w);
            let (x2, y2) = (w - y1 * w / h.max(EPS), h - x1 * h / w.max(EPS));
            x.one(poly(&[(0.0, 0.0), (w, 0.0), (x2.max(x1), y1), (x1, y1), (x1, y2.max(y1)), (0.0, h)]))
        }
        "corner" => {
            let d1 = (ss * x.a(0, 50000.0).max(0.0)).min(h);
            let d2 = (ss * x.a(1, 50000.0).max(0.0)).min(w);
            o(vec![fs(poly(&[(0.0, 0.0), (d2, 0.0), (d2, h - d1), (w, h - d1), (w, h), (0.0, h)]))], (0.0, h - d1, w, h))
        }
        "diagStripe" => {
            let t = x.a(0, 50000.0).clamp(0.0, 1.0);
            o(vec![fs(poly(&[(0.0, h * t), (w * t, 0.0), (w, 0.0), (0.0, h)]))], (0.0, 0.0, w * (1.0 + t) / 2.0, h * (1.0 + t) / 2.0))
        }
        "plus" => {
            let d = ss * x.a(0, 25000.0).clamp(0.0, 0.5);
            let c = poly(&[
                (d, 0.0), (w - d, 0.0), (w - d, d), (w, d), (w, h - d), (w - d, h - d),
                (w - d, h), (d, h), (d, h - d), (0.0, h - d), (0.0, d), (d, d),
            ]);
            o(vec![fs(c)], (0.0, d, w, h - d))
        }
        "plaque" => {
            let d = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            let c = Pen::default()
                .m(0.0, d)
                .arc(0.0, 0.0, d, d, 90.0, -90.0)
                .l(w - d, 0.0)
                .arc(w, 0.0, d, d, 180.0, -90.0)
                .l(w, h - d)
                .arc(w, h, d, d, 270.0, -90.0)
                .l(d, h)
                .arc(0.0, h, d, d, 0.0, -90.0)
                .z();
            let i = d * FRAC_1_SQRT_2;
            o(vec![fs(c.v())], (i, i, w - i, h - i))
        }
        "can" => {
            let y1 = (ss * x.a(0, 25000.0).max(0.0) / 2.0).min(h / 2.0);
            let body = Pen::default()
                .m(0.0, y1)
                .l(0.0, h - y1)
                .arc(hc, h - y1, hc, y1, 180.0, -180.0)
                .l(w, y1)
                .arc(hc, y1, hc, y1, 0.0, -180.0)
                .z();
            let top = Pen::default().ell(hc, y1, hc, y1, false);
            o(vec![fs(body.v()), shd(top.v(), 1)], (0.0, 2.0 * y1, w, h - y1))
        }
        "cube" => {
            let d = ss * x.a(0, 25000.0).clamp(0.0, 1.0);
            let front = poly(&[(0.0, d), (w - d, d), (w - d, h), (0.0, h)]);
            let top = poly(&[(0.0, d), (d, 0.0), (w, 0.0), (w - d, d)]);
            let side = poly(&[(w - d, d), (w, 0.0), (w, h - d), (w - d, h)]);
            o(vec![fs(front), shd(top, 1), shd(side, -1)], (0.0, d, w - d, h))
        }
        "bevel" => {
            let d = ss * x.a(0, 12500.0).clamp(0.0, 0.5);
            let (r, b) = (w - d, h - d);
            o(
                vec![
                    fs(poly(&rectp(d, d, r, b))),
                    shd(poly(&[(0.0, 0.0), (w, 0.0), (r, d), (d, d)]), 1),
                    shd(poly(&[(w, 0.0), (w, h), (r, b), (r, d)]), -1),
                    shd(poly(&[(w, h), (0.0, h), (d, b), (r, b)]), -1),
                    shd(poly(&[(0.0, h), (0.0, 0.0), (d, d), (d, b)]), 1),
                ],
                (d, d, r, b),
            )
        }
        "donut" => {
            let d = ss * x.a(0, 25000.0).clamp(0.0, 0.5);
            let c = Pen::default().ell(hc, vc, hc, vc, false).ell(hc, vc, hc - d, vc - d, true);
            o(vec![fs(c.v())], ell_text(w, h))
        }
        "noSmoking" => {
            // Worked on a unit circle stretched to the box: a ring of thickness t and a bar of the same width
            // along the diagonal from top-left to bottom-right; the two holes turn the other way.
            let t = (2.0 * x.a(0, 18750.0)).clamp(0.0, 1.0);
            let ri = 1.0 - t;
            let al = (t / 2.0 / ri.max(EPS)).min(1.0).acos().to_degrees();
            let c = Pen::default()
                .ell(hc, vc, hc, vc, false)
                .arc(hc, vc, hc * ri, vc * ri, -45.0 + al, -2.0 * al)
                .z()
                .arc(hc, vc, hc * ri, vc * ri, 135.0 + al, -2.0 * al)
                .z();
            o(vec![fs(c.v())], ell_text(w, h))
        }
        "blockArc" => {
            let s = x.deg(0, 10_800_000.0);
            let sw = sweep(s, x.deg(1, 0.0));
            let d = ss * x.a(2, 25000.0).clamp(0.0, 0.5);
            let c = Pen::default().arc(hc, vc, hc, vc, s, sw).arc(hc, vc, hc - d, vc - d, s + sw, -sw).z();
            x.one(c.v())
        }
        "foldedCorner" => {
            let d = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            let body = poly(&[(0.0, 0.0), (w, 0.0), (w, h - d), (w - d, h), (0.0, h)]);
            let fold = poly(&[(w - d, h), (w - d * 0.8, h - d * 0.8), (w, h - d)]);
            o(vec![fs(body), shd(fold, -1)], (0.0, 0.0, w, h - d))
        }
        "smileyFace" => {
            let g = |v: f32| v / 21600.0;
            let (rx, ry, ey) = (w * g(1125.0), h * g(1125.0), h * g(7570.0));
            let dy = h * x.a(0, 4653.0).clamp(-0.04653, 0.04653);
            let y4 = h * g(16515.0);
            let mouth = Pen::default().m(w * g(4969.0), y4 - dy).q(hc, y4 + 3.0 * dy, w * g(16640.0), y4 - dy);
            o(
                vec![
                    fs(ellipse(w, h)),
                    shd(Pen::default().ell(w * g(6215.0), ey, rx, ry, false).v(), -1),
                    shd(Pen::default().ell(w * g(13135.0), ey, rx, ry, false).v(), -1),
                    so(mouth.v()),
                ],
                ell_text(w, h),
            )
        }
        "heart" => {
            let (d1, d2, y1) = (w * 49.0 / 48.0, w * 10.0 / 48.0, -h / 3.0);
            let c = Pen::default()
                .m(hc, h / 4.0)
                .c(hc + d2, y1, hc + d1, h / 4.0, hc, h)
                .c(hc - d1, h / 4.0, hc - d2, y1, hc, h / 4.0)
                .z();
            o(vec![fs(c.v())], (w / 4.0, h / 4.0, w * 0.75, h * 2.0 / 3.0))
        }
        "lightningBolt" => o(vec![fs(poly(&grid(&LIGHTNING, 21600.0, w, h)))], (w * 0.38, h * 0.3, w * 0.62, h * 0.6)),
        "sun" => {
            let ri = 1.0 - 2.0 * x.a(0, 25000.0).clamp(0.125, 0.46875);
            let rb = ri + (1.0 - ri) * 0.2;
            let m = |r: f32, a: f32| (hc + hc * r * a.to_radians().cos(), vc + vc * r * a.to_radians().sin());
            let mut paths: Vec<SubPath> = (0..8)
                .map(|k| {
                    let a = k as f32 * 45.0;
                    fs(poly(&[m(1.0, a), m(rb, a + 11.0), m(rb, a - 11.0)]))
                })
                .collect();
            paths.push(fs(Pen::default().ell(hc, vc, hc * ri, vc * ri, false).v()));
            let k = ri * FRAC_1_SQRT_2;
            o(paths, (hc - hc * k, vc - vc * k, hc + hc * k, vc + vc * k))
        }
        "moon" => {
            let t = x.a(0, 50000.0).clamp(0.0, 0.875);
            let rin = w * (1.0 - t);
            let c = Pen::default().m(w, h).arc(w, vc, w, vc, 90.0, 180.0).arc(w, vc, rin, vc, 270.0, -180.0).z();
            o(vec![fs(c.v())], ((w - rin) * 0.25, h / 4.0, w - rin, h * 0.75))
        }
        "cloud" => o(vec![fs(cloud(w, h))], (w * 0.15, h * 0.2, w * 0.85, h * 0.8)),
        "arc" => {
            let s = x.deg(0, 16_200_000.0);
            let sw = sweep(s, x.deg(1, 0.0));
            let fill = Pen::default().m(hc, vc).arc(hc, vc, hc, vc, s, sw).z();
            let line = Pen::default().arc(hc, vc, hc, vc, s, sw);
            o(vec![fo(fill.v()), so(line.v())], ell_text(w, h))
        }
        "bracketPair" => {
            let d = ss * x.a(0, 16667.0).clamp(0.0, 0.5);
            let left = Pen::default().m(d, h).arc(d, h - d, d, d, 90.0, 90.0).l(0.0, d).arc(d, d, d, d, 180.0, 90.0).v();
            let right = Pen::default().m(w - d, 0.0).arc(w - d, d, d, d, 270.0, 90.0).l(w, h - d).arc(w - d, h - d, d, d, 0.0, 90.0).v();
            let mut fill = join(right.clone(), &left);
            fill.push(PathCmd::Close);
            let i = d * (1.0 - FRAC_1_SQRT_2);
            o(vec![fo(fill), so(left), so(right)], (i, i, w - i, h - i))
        }
        "bracePair" => {
            let d = ss * x.a(0, 8333.0).clamp(0.0, 0.25);
            let d2 = 2.0 * d;
            let left = Pen::default()
                .m(d2, h)
                .arc(d2, h - d, d, d, 90.0, 90.0)
                .l(d, vc + d)
                .arc(0.0, vc + d, d, d, 0.0, -90.0)
                .arc(0.0, vc - d, d, d, 90.0, -90.0)
                .l(d, d)
                .arc(d2, d, d, d, 180.0, 90.0)
                .v();
            let right = Pen::default()
                .m(w - d2, 0.0)
                .arc(w - d2, d, d, d, 270.0, 90.0)
                .l(w - d, vc - d)
                .arc(w, vc - d, d, d, 180.0, -90.0)
                .arc(w, vc + d, d, d, 270.0, -90.0)
                .l(w - d, h - d)
                .arc(w - d2, h - d, d, d, 0.0, 90.0)
                .v();
            let mut fill = join(right.clone(), &left);
            fill.push(PathCmd::Close);
            o(vec![fo(fill), so(left), so(right)], (d2, d2 / 2.0, w - d2, h - d2 / 2.0))
        }
        "leftBracket" => {
            let d = (ss * x.a(0, 8333.0).max(0.0)).min(vc);
            let c = Pen::default().m(w, h).arc(w, h - d, w, d, 90.0, 90.0).l(0.0, d).arc(w, d, w, d, 180.0, 90.0);
            o(two(c.v()), (w * 0.3, d, w, h - d))
        }
        "rightBracket" => {
            let d = (ss * x.a(0, 8333.0).max(0.0)).min(vc);
            let c = Pen::default().m(0.0, 0.0).arc(0.0, d, w, d, 270.0, 90.0).l(w, h - d).arc(0.0, h - d, w, d, 0.0, 90.0);
            o(two(c.v()), (0.0, d, w * 0.7, h - d))
        }
        "leftBrace" => {
            let d = (ss * x.a(0, 8333.0).max(0.0)).min(h / 4.0);
            let y3 = (h * x.a(1, 50000.0)).clamp(2.0 * d, h - 2.0 * d);
            let c = Pen::default()
                .m(w, h)
                .arc(w, h - d, hc, d, 90.0, 90.0)
                .l(hc, y3 + d)
                .arc(0.0, y3 + d, hc, d, 0.0, -90.0)
                .arc(0.0, y3 - d, hc, d, 90.0, -90.0)
                .l(hc, d)
                .arc(w, d, hc, d, 180.0, 90.0);
            o(two(c.v()), (w * 0.6, d, w, h - d))
        }
        "rightBrace" => {
            let d = (ss * x.a(0, 8333.0).max(0.0)).min(h / 4.0);
            let y3 = (h * x.a(1, 50000.0)).clamp(2.0 * d, h - 2.0 * d);
            let c = Pen::default()
                .m(0.0, 0.0)
                .arc(0.0, d, hc, d, 270.0, 90.0)
                .l(hc, y3 - d)
                .arc(w, y3 - d, hc, d, 180.0, -90.0)
                .arc(w, y3 + d, hc, d, 270.0, -90.0)
                .l(hc, h - d)
                .arc(0.0, h - d, hc, d, 0.0, 90.0);
            o(two(c.v()), (0.0, d, w * 0.4, h - d))
        }
        _ => return None,
    })
}

/// Block arrow (rightArrow and its turns): adj1 shaft thickness of the box's cross size, adj2 head length of ss.
fn block_arrow(x: &Cx, dir: u8) -> Outline {
    let (l, t) = dframe(dir, x.w, x.h);
    let dy1 = t * x.a(0, 50000.0).clamp(0.0, 1.0) / 2.0;
    let dx2 = (x.ss * x.a(1, 50000.0).max(0.0)).min(l);
    let (y1, y2, x2) = (t / 2.0 - dy1, t / 2.0 + dy1, l - dx2);
    let c = poly(&[(0.0, y1), (x2, y1), (x2, 0.0), (l, t / 2.0), (x2, t), (x2, y2), (0.0, y2)]);
    turn(x, dir, o(vec![fs(c)], (0.0, y1, x2 + dy1 * dx2 / (t / 2.0).max(EPS), y2)))
}

/// Arrow with a head at both ends (leftRightArrow, upDownArrow).
fn double_arrow(x: &Cx, dir: u8) -> Outline {
    let (l, t) = dframe(dir, x.w, x.h);
    let dy1 = t * x.a(0, 50000.0).clamp(0.0, 1.0) / 2.0;
    let dx2 = (x.ss * x.a(1, 50000.0).max(0.0)).min(l / 2.0);
    let (y1, y2, m) = (t / 2.0 - dy1, t / 2.0 + dy1, t / 2.0);
    let c = poly(&[
        (0.0, m), (dx2, 0.0), (dx2, y1), (l - dx2, y1), (l - dx2, 0.0), (l, m),
        (l - dx2, t), (l - dx2, y2), (dx2, y2), (dx2, t),
    ]);
    let e = dy1 * dx2 / m.max(EPS);
    turn(x, dir, o(vec![fs(c)], (dx2 - e, y1, l - dx2 + e, y2)))
}

/// Box with an arrow coming out of it (rightArrowCallout and its turns); adj4 is the box length.
fn arrow_callout(x: &Cx, dir: u8) -> Outline {
    let (l, t) = dframe(dir, x.w, x.h);
    let m = t / 2.0;
    let dy1 = (x.ss * x.a(1, 25000.0).max(0.0)).min(m);
    let dy2 = (x.ss * x.a(0, 25000.0).max(0.0) / 2.0).min(dy1);
    let dx3 = (x.ss * x.a(2, 25000.0).max(0.0)).min(l);
    let x3 = l - dx3;
    let x2 = (l * x.a(3, 64977.0)).clamp(0.0, x3);
    let c = poly(&[
        (0.0, 0.0), (x2, 0.0), (x2, m - dy2), (x3, m - dy2), (x3, m - dy1), (l, m),
        (x3, m + dy1), (x3, m + dy2), (x2, m + dy2), (x2, t), (0.0, t),
    ]);
    turn(x, dir, o(vec![fs(c)], (0.0, 0.0, x2, t)))
}

/// Curved arrow, drawn pointing right: a band along the left side, tail at the top, head at the bottom.
fn curved_arrow(x: &Cx, dir: u8) -> Outline {
    let (fw, fh) = dframe(dir, x.w, x.h);
    let th = x.ss * x.a(0, 25000.0).clamp(0.0, 1.0);
    let hw = (x.ss * x.a(1, 50000.0).clamp(0.0, 1.0) / 2.0).max(th / 2.0);
    let ah = x.ss * x.a(2, 25000.0).clamp(0.0, 1.0);
    let xr = (fw - ah).max(th);
    let cy = (th / 2.0 + fh - hw) / 2.0;
    let ry = ((fh - hw - th / 2.0) / 2.0).max(0.0);
    let (ryo, ryi, rxi) = (ry + th / 2.0, (ry - th / 2.0).max(0.0), (xr - th).max(0.0));
    let c = Pen::default()
        .m(xr, cy - ryo)
        .arc(xr, cy, xr, ryo, 270.0, -180.0)
        .l(xr, fh)
        .l(fw, fh - hw)
        .l(xr, fh - 2.0 * hw)
        .l(xr, cy + ryi)
        .arc(xr, cy, rxi, ryi, 90.0, 180.0)
        .z();
    turn(x, dir, o(vec![fs(c.v())], (0.0, 0.0, fw, fh)))
}

fn arrows(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, ss, hc, vc) = (x.w, x.h, x.ss, x.hc, x.vc);
    Some(match n {
        "rightArrow" => block_arrow(x, 0),
        "leftArrow" => block_arrow(x, 1),
        "downArrow" => block_arrow(x, 2),
        "upArrow" => block_arrow(x, 3),
        "leftRightArrow" => double_arrow(x, 0),
        "upDownArrow" => double_arrow(x, 2),
        "rightArrowCallout" => arrow_callout(x, 0),
        "leftArrowCallout" => arrow_callout(x, 1),
        "downArrowCallout" => arrow_callout(x, 2),
        "upArrowCallout" => arrow_callout(x, 3),
        "curvedRightArrow" => curved_arrow(x, 0),
        "curvedLeftArrow" => curved_arrow(x, 1),
        "curvedDownArrow" => curved_arrow(x, 2),
        "curvedUpArrow" => curved_arrow(x, 3),
        "quadArrow" | "leftRightUpArrow" => {
            // d1 half shaft, d2 half head width, d3 head length; leftRightUpArrow has its cross bar at the bottom.
            let quad = n == "quadArrow";
            let def = if quad { 22500.0 } else { 25000.0 };
            let d2 = (ss * x.a(1, def).max(0.0)).min(ss / 2.0);
            let d1 = (ss * x.a(0, def).max(0.0) / 2.0).min(d2);
            let d3 = (ss * x.a(2, def).max(0.0)).min(ss / 2.0 - d1);
            let yc = if quad { vc } else { h - d2 };
            let mut p = vec![
                (0.0, yc), (d3, yc - d2), (d3, yc - d1), (hc - d1, yc - d1), (hc - d1, d3), (hc - d2, d3), (hc, 0.0),
                (hc + d2, d3), (hc + d1, d3), (hc + d1, yc - d1), (w - d3, yc - d1), (w - d3, yc - d2), (w, yc),
                (w - d3, yc + d2), (w - d3, yc + d1),
            ];
            if quad {
                p.extend([(hc + d1, yc + d1), (hc + d1, h - d3), (hc + d2, h - d3), (hc, h), (hc - d2, h - d3), (hc - d1, h - d3), (hc - d1, yc + d1)]);
            }
            p.extend([(d3, yc + d1), (d3, yc + d2)]);
            o(vec![fs(poly(&p))], (d3, yc - d1, w - d3, yc + d1))
        }
        "bentArrow" => {
            let th = ss * x.a(0, 25000.0).clamp(0.0, 0.5);
            let hw = (ss * x.a(1, 25000.0).clamp(0.0, 0.5)).max(th / 2.0);
            let ah = ss * x.a(2, 25000.0).clamp(0.0, 0.5);
            let (yt, yb, xh) = (hw - th / 2.0, hw + th / 2.0, (w - ah).max(th));
            let bd = (ss * x.a(3, 43750.0).max(0.0)).min(xh).min(h - yt);
            let bi = (bd - th).max(0.0);
            let c = Pen::default()
                .m(0.0, h)
                .l(0.0, yt + bd)
                .arc(bd, yt + bd, bd, bd, 180.0, 90.0)
                .l(xh, yt)
                .l(xh, 0.0)
                .l(w, hw)
                .l(xh, 2.0 * hw)
                .l(xh, yb)
                .l(th + bi, yb)
                .arc(th + bi, yb + bi, bi, bi, 270.0, -90.0)
                .l(th, h)
                .z();
            o(vec![fs(c.v())], (0.0, yb, th, h))
        }
        "uturnArrow" => {
            let th = ss * x.a(0, 25000.0).clamp(0.0, 0.5);
            let hw = (ss * x.a(1, 25000.0).clamp(0.0, 0.5)).max(th / 2.0);
            let ah = ss * x.a(2, 25000.0).clamp(0.0, 1.0);
            let (xc, xr) = (w - hw, w - hw + th / 2.0);
            let bd = (ss * x.a(3, 43750.0).max(0.0)).min(xr / 2.0).max(th.min(xr / 2.0));
            let bi = (bd - th).max(0.0);
            let tipy = (h * x.a(4, 75000.0)).max(bd + ah).min(h);
            let yh = tipy - ah;
            let c = Pen::default()
                .m(0.0, h)
                .l(0.0, bd)
                .arc(bd, bd, bd, bd, 180.0, 90.0)
                .l(xr - bd, 0.0)
                .arc(xr - bd, bd, bd, bd, 270.0, 90.0)
                .l(xr, yh)
                .l(w, yh)
                .l(xc, tipy)
                .l(xc - hw, yh)
                .l(xr - th, yh)
                .l(xr - th, th + bi)
                .arc(xr - th - bi, th + bi, bi, bi, 0.0, -90.0)
                .l(th + bi, th)
                .arc(th + bi, th + bi, bi, bi, 270.0, -90.0)
                .l(th, h)
                .z();
            o(vec![fs(c.v())], (0.0, 0.0, xr, th))
        }
        "leftUpArrow" | "bentUpArrow" => {
            let d2 = (ss * x.a(1, 25000.0).max(0.0)).min(ss / 2.0);
            let d1 = (ss * x.a(0, 25000.0).max(0.0) / 2.0).min(d2);
            let d4 = (ss * x.a(2, 25000.0).max(0.0)).min(ss - 2.0 * d2);
            let (xc, yc) = (w - d2, h - d2);
            let up = [(xc - d1, d4), (xc - d2, d4), (xc, 0.0), (xc + d2, d4), (xc + d1, d4)];
            let mut p: Vec<Pt> = Vec::new();
            if n == "leftUpArrow" {
                p.extend([(0.0, yc), (d4, yc - d2), (d4, yc - d1), (xc - d1, yc - d1)]);
                p.extend(up);
                p.extend([(xc + d1, yc + d1), (d4, yc + d1), (d4, h)]);
                o(vec![fs(poly(&p))], (d4, yc - d1, xc + d1, yc + d1))
            } else {
                let yb = h - 2.0 * d1;
                p.extend([(0.0, yb), (xc - d1, yb)]);
                p.extend(up);
                p.extend([(xc + d1, h), (0.0, h)]);
                o(vec![fs(poly(&p))], (0.0, yb, xc + d1, h))
            }
        }
        "stripedRightArrow" => {
            let dy1 = h * x.a(0, 50000.0).clamp(0.0, 1.0) / 2.0;
            let x4 = ss * 5.0 / 32.0;
            let x5 = w - (ss * x.a(1, 50000.0).max(0.0)).min(w - x4);
            let (y1, y2) = (vc - dy1, vc + dy1);
            let bar1 = poly(&rectp(0.0, y1, ss / 32.0, y2));
            let bar2 = poly(&rectp(ss / 16.0, y1, ss / 8.0, y2));
            let body = poly(&[(x4, y1), (x5, y1), (x5, 0.0), (w, vc), (x5, h), (x5, y2), (x4, y2)]);
            o(vec![fs(bar1), fs(bar2), fs(body)], (x4, y1, x5 + dy1 * (w - x5) / vc.max(EPS), y2))
        }
        "notchedRightArrow" => {
            let dy1 = h * x.a(0, 50000.0).clamp(0.0, 1.0) / 2.0;
            let dx2 = (ss * x.a(1, 50000.0).max(0.0)).min(w);
            let (y1, y2, x2) = (vc - dy1, vc + dy1, w - dx2);
            let x1 = dy1 * dx2 / vc.max(EPS);
            let c = poly(&[(0.0, y1), (x2, y1), (x2, 0.0), (w, vc), (x2, h), (x2, y2), (0.0, y2), (x1, vc)]);
            o(vec![fs(c)], (x1, y1, x2 + x1, y2))
        }
        "homePlate" => {
            let x1 = w - (ss * x.a(0, 50000.0).max(0.0)).min(w);
            o(vec![fs(poly(&[(0.0, 0.0), (x1, 0.0), (w, vc), (x1, h), (0.0, h)]))], (0.0, 0.0, (x1 + w) / 2.0, h))
        }
        "chevron" => {
            let x1 = (ss * x.a(0, 50000.0).max(0.0)).min(w);
            let c = poly(&[(0.0, 0.0), (w - x1, 0.0), (w, vc), (w - x1, h), (0.0, h), (x1, vc)]);
            o(vec![fs(c)], (x1, 0.0, (w - x1).max(x1), h))
        }
        "circularArrow" => {
            // A ring band from angle adj4 clockwise to adj3, with the head (adj2 degrees long) at the end.
            let th = ss * x.a(0, 12500.0).clamp(0.0, 0.25);
            let e = ss * x.a(4, 12500.0).clamp(0.0, 0.25);
            let st = x.deg(3, 10_800_000.0);
            let total = sweep(st, x.deg(2, 20_457_681.0));
            let ha = x.deg(1, 1_142_319.0).clamp(0.0, total);
            let (bs, b) = (total - ha, st + total - ha);
            let (rx, ry) = ((hc - th / 2.0 - e).max(0.0), (vc - th / 2.0 - e).max(0.0));
            let pt = |a: f32, off: f32| (hc + (rx + off) * a.to_radians().cos(), vc + (ry + off) * a.to_radians().sin());
            let c = Pen::default()
                .arc(hc, vc, rx + th / 2.0, ry + th / 2.0, st, bs)
                .lp(pt(b, th / 2.0 + e))
                .lp(pt(st + total, 0.0))
                .lp(pt(b, -th / 2.0 - e))
                .arc(hc, vc, (rx - th / 2.0).max(0.0), (ry - th / 2.0).max(0.0), b, -bs)
                .z();
            x.one(c.v())
        }
        _ => return None,
    })
}

const MULTIDOC_BACK: [[Pt; 6]; 2] = [
    [(3255.0, 0.0), (21600.0, 0.0), (21600.0, 14392.0), (20000.0, 14392.0), (20000.0, 1815.0), (3255.0, 1815.0)],
    [(1532.0, 1815.0), (20000.0, 1815.0), (20000.0, 16252.0), (18595.0, 16252.0), (18595.0, 3675.0), (1532.0, 3675.0)],
];

fn flow(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, ss, hc, vc) = (x.w, x.h, x.ss, x.hc, x.vc);
    let (gx, gy) = (w / 21600.0, h / 21600.0);
    let line = |a: Pt, b: Pt| so(Pen::default().m(a.0, a.1).lp(b).v());
    Some(match n {
        "flowChartProcess" => x.one(rect(w, h)),
        "flowChartAlternateProcess" => {
            let r = ss / 6.0;
            let i = r * (1.0 - FRAC_1_SQRT_2);
            o(vec![fs(rrect(0.0, 0.0, w, h, [(r, r); 4]).v())], (i, i, w - i, h - i))
        }
        "flowChartDecision" => o(vec![fs(poly(&[(hc, 0.0), (w, vc), (hc, h), (0.0, vc)]))], (w / 4.0, h / 4.0, w * 0.75, h * 0.75)),
        "flowChartInputOutput" => o(vec![fs(poly(&[(w / 5.0, 0.0), (w, 0.0), (w * 0.8, h), (0.0, h)]))], (w / 5.0, 0.0, w * 0.8, h)),
        "flowChartPredefinedProcess" => o(
            vec![fs(rect(w, h)), line((w / 8.0, 0.0), (w / 8.0, h)), line((w * 0.875, 0.0), (w * 0.875, h))],
            (w / 8.0, 0.0, w * 0.875, h),
        ),
        "flowChartInternalStorage" => o(
            vec![fs(rect(w, h)), line((w / 8.0, 0.0), (w / 8.0, h)), line((0.0, h / 8.0), (w, h / 8.0))],
            (w / 8.0, h / 8.0, w, h),
        ),
        "flowChartDocument" => {
            let c = Pen::default()
                .pts(&[(0.0, 0.0), (w, 0.0), (w, 17322.0 * gy)])
                .c(10800.0 * gx, 17322.0 * gy, 10800.0 * gx, 23922.0 * gy, 0.0, 20172.0 * gy)
                .z();
            o(vec![fs(c.v())], (0.0, 0.0, w, 17322.0 * gy))
        }
        "flowChartMultidocument" => {
            let mut paths: Vec<SubPath> = MULTIDOC_BACK.iter().map(|p| fs(poly(&grid(p, 21600.0, w, h)))).collect();
            let main = Pen::default()
                .pts(&[(0.0, 3675.0 * gy), (18595.0 * gx, 3675.0 * gy), (18595.0 * gx, 18022.0 * gy)])
                .c(9298.0 * gx, 18022.0 * gy, 9298.0 * gx, 23542.0 * gy, 0.0, 20782.0 * gy)
                .z();
            paths.push(fs(main.v()));
            o(paths, (0.0, 3675.0 * gy, 18595.0 * gx, 18022.0 * gy))
        }
        "flowChartTerminator" => {
            let rx = 3475.0 * gx;
            o(vec![fs(rrect(0.0, 0.0, w, h, [(rx, vc); 4]).v())], (1018.0 * gx, 3163.0 * gy, 20582.0 * gx, 18437.0 * gy))
        }
        "flowChartPreparation" => o(
            vec![fs(poly(&[(0.0, vc), (w / 5.0, 0.0), (w * 0.8, 0.0), (w, vc), (w * 0.8, h), (w / 5.0, h)]))],
            (w / 5.0, 0.0, w * 0.8, h),
        ),
        "flowChartManualInput" => o(vec![fs(poly(&[(0.0, h / 5.0), (w, 0.0), (w, h), (0.0, h)]))], (0.0, h / 5.0, w, h)),
        "flowChartManualOperation" => o(vec![fs(poly(&[(0.0, 0.0), (w, 0.0), (w * 0.8, h), (w / 5.0, h)]))], (w / 5.0, 0.0, w * 0.8, h)),
        "flowChartConnector" => o(vec![fs(ellipse(w, h))], ell_text(w, h)),
        "flowChartOffpageConnector" => {
            o(vec![fs(poly(&[(0.0, 0.0), (w, 0.0), (w, h * 0.8), (hc, h), (0.0, h * 0.8)]))], (0.0, 0.0, w, h * 0.8))
        }
        "flowChartPunchedCard" => o(vec![fs(poly(&[(w / 5.0, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, h / 5.0)]))], (0.0, h / 5.0, w, h)),
        "flowChartPunchedTape" => {
            let (ux, uy) = (w / 20.0, h / 20.0);
            let c = Pen::default()
                .m(0.0, 2.0 * uy)
                .arc(5.0 * ux, 2.0 * uy, 5.0 * ux, 2.0 * uy, 180.0, -180.0)
                .arc(15.0 * ux, 2.0 * uy, 5.0 * ux, 2.0 * uy, 180.0, 180.0)
                .l(w, 18.0 * uy)
                .arc(15.0 * ux, 18.0 * uy, 5.0 * ux, 2.0 * uy, 0.0, -180.0)
                .arc(5.0 * ux, 18.0 * uy, 5.0 * ux, 2.0 * uy, 0.0, 180.0)
                .z();
            o(vec![fs(c.v())], (0.0, h / 5.0, w, h * 0.8))
        }
        "flowChartSummingJunction" | "flowChartOr" => {
            let p = |a: f32, b: f32| (hc + hc * a, vc + vc * b);
            let k = FRAC_1_SQRT_2;
            let (l1, l2) = if n == "flowChartOr" {
                (line(p(0.0, -1.0), p(0.0, 1.0)), line(p(-1.0, 0.0), p(1.0, 0.0)))
            } else {
                (line(p(-k, -k), p(k, k)), line(p(k, -k), p(-k, k)))
            };
            o(vec![fs(ellipse(w, h)), l1, l2], ell_text(w, h))
        }
        "flowChartCollate" => {
            o(vec![fs(poly(&[(0.0, 0.0), (w, 0.0), (hc, vc), (w, h), (0.0, h), (hc, vc)]))], (w / 4.0, h / 4.0, w * 0.75, h * 0.75))
        }
        "flowChartSort" => o(
            vec![fs(poly(&[(hc, 0.0), (w, vc), (hc, h), (0.0, vc)])), line((0.0, vc), (w, vc))],
            (w / 4.0, h / 4.0, w * 0.75, h * 0.75),
        ),
        "flowChartExtract" => o(vec![fs(poly(&[(hc, 0.0), (w, h), (0.0, h)]))], (w / 4.0, vc, w * 0.75, h)),
        "flowChartMerge" => o(vec![fs(poly(&[(0.0, 0.0), (w, 0.0), (hc, h)]))], (w / 4.0, 0.0, w * 0.75, vc)),
        "flowChartOnlineStorage" => {
            let ux = w / 6.0;
            let c = Pen::default().m(ux, 0.0).l(w, 0.0).arc(w, vc, ux, vc, 270.0, -180.0).l(ux, h).arc(ux, vc, ux, vc, 90.0, 180.0).z();
            o(vec![fs(c.v())], (ux, 0.0, 5.0 * ux, h))
        }
        "flowChartDelay" => {
            let c = Pen::default().m(0.0, 0.0).l(hc, 0.0).arc(hc, vc, hc, vc, 270.0, 180.0).l(0.0, h).z();
            let k = 0.5 - FRAC_1_SQRT_2 / 2.0;
            o(vec![fs(c.v())], (0.0, h * k, w * (1.0 - k), h * (1.0 - k)))
        }
        "flowChartMagneticTape" => {
            let yb = vc + vc * FRAC_1_SQRT_2;
            let c = Pen::default().m(hc, h).arc(hc, vc, hc, vc, 90.0, 315.0).l(w, yb).l(w, h).z();
            o(vec![fs(c.v())], ell_text(w, h))
        }
        "flowChartMagneticDisk" => {
            let uy = h / 6.0;
            let body = Pen::default().m(0.0, uy).arc(hc, uy, hc, uy, 180.0, 180.0).l(w, 5.0 * uy).arc(hc, 5.0 * uy, hc, uy, 0.0, 180.0).z();
            let rim = Pen::default().arc(hc, uy, hc, uy, 0.0, 180.0);
            o(vec![fs(body.v()), so(rim.v())], (0.0, 2.0 * uy, w, 5.0 * uy))
        }
        "flowChartMagneticDrum" => {
            let ux = w / 6.0;
            let body = Pen::default().m(ux, 0.0).l(5.0 * ux, 0.0).arc(5.0 * ux, vc, ux, vc, 270.0, 180.0).l(ux, h).arc(ux, vc, ux, vc, 90.0, 180.0).z();
            let rim = Pen::default().arc(5.0 * ux, vc, ux, vc, 90.0, 180.0);
            o(vec![fs(body.v()), so(rim.v())], (ux, 0.0, 4.0 * ux, h))
        }
        "flowChartDisplay" => {
            let ux = w / 6.0;
            let c = Pen::default().m(0.0, vc).l(ux, 0.0).l(5.0 * ux, 0.0).arc(5.0 * ux, vc, ux, vc, 270.0, 180.0).l(ux, h).z();
            o(vec![fs(c.v())], (ux, 0.0, 5.0 * ux, h))
        }
        _ => return None,
    })
}

const SEAL1: [Pt; 24] = [
    (10800.0, 5800.0), (14522.0, 0.0), (14155.0, 5325.0), (18380.0, 4457.0), (16702.0, 7315.0), (21097.0, 8137.0),
    (17607.0, 10475.0), (21600.0, 13290.0), (16837.0, 12942.0), (18145.0, 18095.0), (14020.0, 14457.0), (13247.0, 19737.0),
    (10532.0, 14935.0), (8485.0, 21600.0), (7715.0, 15627.0), (4762.0, 17617.0), (5667.0, 13937.0), (135.0, 14587.0),
    (3722.0, 11775.0), (0.0, 8615.0), (4627.0, 7617.0), (370.0, 2295.0), (7312.0, 6320.0), (8352.0, 2295.0),
];
const SEAL2: [Pt; 28] = [
    (11462.0, 4342.0), (14790.0, 0.0), (14525.0, 5777.0), (18007.0, 3172.0), (16380.0, 6532.0), (21600.0, 6645.0),
    (16985.0, 9402.0), (18270.0, 11290.0), (16380.0, 12310.0), (18877.0, 15632.0), (14640.0, 14350.0), (14942.0, 17370.0),
    (12180.0, 15935.0), (11612.0, 18842.0), (9872.0, 17370.0), (8700.0, 19712.0), (7527.0, 18125.0), (4917.0, 21600.0),
    (4805.0, 18240.0), (1285.0, 17825.0), (3330.0, 15370.0), (0.0, 12877.0), (3935.0, 11592.0), (1172.0, 8270.0),
    (5372.0, 7817.0), (4502.0, 3625.0), (8550.0, 6382.0), (9722.0, 1887.0),
];

/// Up ribbon: a raised middle band with two notched ends behind it, joined by darker folds. `arch` bends it upward.
fn ribbon(x: &Cx, arch: bool) -> Outline {
    let (w, h, hc) = (x.w, x.h, x.hc);
    let k = if arch { h * x.a(2, 12500.0).clamp(0.0, 0.25) * 1.6 } else { 0.0 };
    let hh = h - k;
    let dy = hh * x.a(0, if arch { 25000.0 } else { 16667.0 }).clamp(0.0, 0.4);
    let x2 = w * (1.0 - x.a(1, 50000.0).clamp(0.25, 0.75)) / 2.0;
    let x3 = w - x2;
    let (f, nt, ym) = ((w / 16.0).min(x2), w / 8.0, (dy + hh) / 2.0);
    let steps = if arch { 8 } else { 1 };
    // Splits each edge so the arch can bend it: y grows by k * u^2, u = -1 at the left edge, 0 at the middle, 1 at the right.
    let bend = |p: &[Pt]| {
        let mut out = Vec::new();
        for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
            for s in 0..steps {
                let t = s as f32 / steps as f32;
                let px = a.0 + (b.0 - a.0) * t;
                let u = (px - hc) / hc.max(EPS);
                out.push((px, a.1 + (b.1 - a.1) * t + k * u * u));
            }
        }
        poly(&out)
    };
    o(
        vec![
            fs(bend(&[(0.0, dy), (x2, dy), (x2, hh), (0.0, hh), (nt, ym)])),
            fs(bend(&[(x3, dy), (w, dy), (w - nt, ym), (w, hh), (x3, hh)])),
            shd(bend(&rectp(x2, hh - dy, x2 + f, hh)), -1),
            shd(bend(&rectp(x3 - f, hh - dy, x3, hh)), -1),
            fs(bend(&rectp(x2, 0.0, x3, hh - dy))),
        ],
        (x2, 0.0, x3, hh - dy),
    )
}

/// Horizontal scroll: a sheet with a roll along the top (from the right) and along the bottom (from the left).
/// The vertical scroll is the same shape turned on its side.
fn scroll(x: &Cx, vertical: bool) -> Outline {
    let (fw, fh) = if vertical { (x.h, x.w) } else { (x.w, x.h) };
    let ch = x.ss * x.a(0, 12500.0).clamp(0.0, 0.25);
    let r = ch / 2.0;
    let rr = [(r, r); 4];
    let out = o(
        vec![
            fs(poly(&rectp(r, r, fw - r, fh - r))),
            fs(rrect(ch, 0.0, fw, ch, rr).v()),
            fs(rrect(0.0, fh - ch, fw - ch, fh, rr).v()),
            shd(Pen::default().ell(ch + r, r, r / 2.0, r / 2.0, false).v(), -1),
            shd(Pen::default().ell(fw - ch - r, fh - r, r / 2.0, r / 2.0, false).v(), -1),
        ],
        (r, ch, fw - r, fh - ch),
    );
    if vertical { turn(x, 2, out) } else { out }
}

fn stars(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h) = (x.w, x.h);
    // DrawingML gives the inner radius in 1/50000 of the outer radius.
    let st = |pts: usize, def: f32, start: f32| star(pts, (x.a(0, def) * 2.0).clamp(0.0, 1.0), start, w, h);
    let seal = |p: &[Pt]| o(vec![fs(poly(&grid(p, 21600.0, w, h)))], (w * 0.25, h * 0.3, w * 0.75, h * 0.7));
    Some(match n {
        "star4" => st(4, 12500.0, -90.0),
        "star5" => st(5, 19098.0, -90.0),
        "star6" => st(6, 28868.0, -90.0),
        "star7" => st(7, 34601.0, -90.0),
        "star8" => st(8, 37500.0, -90.0),
        "star10" => st(10, 42533.0, 0.0),
        "star12" => st(12, 37500.0, -90.0),
        "star16" => st(16, 37500.0, -90.0),
        "star24" => st(24, 37500.0, -90.0),
        "star32" => st(32, 37500.0, -90.0),
        "irregularSeal1" => seal(&SEAL1),
        "irregularSeal2" => seal(&SEAL2),
        "ribbon2" => ribbon(x, false),
        "ellipseRibbon2" => ribbon(x, true),
        "verticalScroll" => scroll(x, true),
        "horizontalScroll" => scroll(x, false),
        "wave" => {
            let y1 = h * x.a(0, 12500.0).clamp(0.0, 0.2);
            let (dy, y4) = (y1 * 10.0 / 3.0, h - y1);
            let c = Pen::default()
                .m(0.0, y1)
                .c(w / 3.0, y1 - dy, w * 2.0 / 3.0, y1 + dy, w, y1)
                .l(w, y4)
                .c(w * 2.0 / 3.0, y4 + dy, w / 3.0, y4 - dy, 0.0, y4)
                .z();
            o(vec![fs(c.v())], (0.0, 2.0 * y1, w, h - 2.0 * y1))
        }
        "doubleWave" => {
            let y1 = h * x.a(0, 6250.0).clamp(0.0, 0.125);
            let (dy, y4) = (y1 * 10.0 / 3.0, h - y1);
            let c = Pen::default()
                .m(0.0, y1)
                .c(w / 6.0, y1 - dy, w / 3.0, y1 + dy, w / 2.0, y1)
                .c(w * 2.0 / 3.0, y1 - dy, w * 5.0 / 6.0, y1 + dy, w, y1)
                .l(w, y4)
                .c(w * 5.0 / 6.0, y4 + dy, w * 2.0 / 3.0, y4 - dy, w / 2.0, y4)
                .c(w / 3.0, y4 + dy, w / 6.0, y4 - dy, 0.0, y4)
                .z();
            o(vec![fs(c.v())], (0.0, 2.0 * y1, w, h - 2.0 * y1))
        }
        _ => return None,
    })
}

/// Rectangle (corner radius `r`) with a wedge that points at `tip`, on the side that faces it.
fn wedge_rect(w: f32, h: f32, r: f32, tip: Pt) -> Vec<PathCmd> {
    let (dx, dy) = (tip.0 - w / 2.0, tip.1 - h / 2.0);
    let side = if (dx * h / w.max(EPS)).abs() > dy.abs() {
        if dx > 0.0 { 1 } else { 3 }
    } else if dy > 0.0 {
        2
    } else {
        0
    };
    let xs = if dx < 0.0 { (w * 2.0 / 12.0, w * 5.0 / 12.0) } else { (w * 7.0 / 12.0, w * 10.0 / 12.0) };
    let ys = if dy < 0.0 { (h * 2.0 / 12.0, h * 5.0 / 12.0) } else { (h * 7.0 / 12.0, h * 10.0 / 12.0) };
    let mut p = Pen::default().m(r, 0.0);
    if side == 0 {
        p = p.l(xs.0, 0.0).lp(tip).l(xs.1, 0.0);
    }
    p = p.l(w - r, 0.0).arc(w - r, r, r, r, 270.0, 90.0);
    if side == 1 {
        p = p.l(w, ys.0).lp(tip).l(w, ys.1);
    }
    p = p.l(w, h - r).arc(w - r, h - r, r, r, 0.0, 90.0);
    if side == 2 {
        p = p.l(xs.1, h).lp(tip).l(xs.0, h);
    }
    p = p.l(r, h).arc(r, h - r, r, r, 90.0, 90.0);
    if side == 3 {
        p = p.l(0.0, ys.1).lp(tip).l(0.0, ys.0);
    }
    p.l(0.0, r).arc(r, r, r, r, 180.0, 90.0).z().v()
}

fn callouts(n: &str, x: &Cx) -> Option<Outline> {
    const C1: [Pt; 2] = [(18750.0, -8333.0), (112500.0, -38333.0)];
    let (w, h, ss, hc, vc) = (x.w, x.h, x.ss, x.hc, x.vc);
    let tip = || (hc + w * x.a(0, -20833.0), vc + h * x.a(1, 62500.0));
    // Leader line through points given as (y, x) adjust pairs, in the order DrawingML gives them.
    let leader = |defs: &[Pt]| {
        let p: Vec<Pt> = defs.iter().enumerate().map(|(i, &(dy, dx))| (w * x.a(2 * i + 1, dx), h * x.a(2 * i, dy))).collect();
        so(Pen::default().pts(&p).v())
    };
    Some(match n {
        "wedgeRectCallout" => x.one(wedge_rect(w, h, 0.0, tip())),
        "wedgeRoundRectCallout" => {
            let r = ss * x.a(2, 16667.0).clamp(0.0, 1.0 / 6.0);
            x.one(wedge_rect(w, h, r, tip()))
        }
        "wedgeEllipseCallout" => {
            let t = tip();
            let a = ((t.1 - vc) / vc.max(EPS)).atan2((t.0 - hc) / hc.max(EPS)).to_degrees();
            let c = Pen::default().arc(hc, vc, hc, vc, a + 10.0, 340.0).lp(t).z();
            o(vec![fs(c.v())], ell_text(w, h))
        }
        "cloudCallout" => {
            let t = tip();
            let (ux, uy) = ((t.0 - hc) / hc.max(EPS), (t.1 - vc) / vc.max(EPS));
            let len = ux.hypot(uy).max(EPS);
            let e = (hc + hc * 0.85 * ux / len, vc + vc * 0.85 * uy / len);
            let mut paths = vec![fs(cloud(w, h))];
            for (f, r) in [(0.3, 0.07), (0.65, 0.05), (1.0, 0.03)] {
                let c = (e.0 + (t.0 - e.0) * f, e.1 + (t.1 - e.1) * f);
                paths.push(fs(Pen::default().ell(c.0, c.1, ss * r, ss * r, false).v()));
            }
            o(paths, (w * 0.15, h * 0.2, w * 0.85, h * 0.8))
        }
        "borderCallout1" => o(vec![fs(rect(w, h)), leader(&C1)], x.full()),
        "borderCallout2" => o(vec![fs(rect(w, h)), leader(&[(18750.0, -8333.0), (18750.0, -16667.0), (112500.0, -46667.0)])], x.full()),
        "accentCallout1" => {
            let xa = w * x.a(1, -8333.0);
            o(vec![fo(rect(w, h)), so(Pen::default().m(xa, 0.0).l(xa, h).v()), leader(&C1)], x.full())
        }
        "callout1" => o(vec![fo(rect(w, h)), leader(&C1)], x.full()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(o: &Outline) -> Vec<Pt> {
        o.paths
            .iter()
            .flat_map(|s| s.cmds.iter())
            .filter_map(|c| match *c {
                PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => Some((x, y)),
                PathCmd::Close => None,
            })
            .collect()
    }

    fn every_name() -> Vec<&'static str> {
        menu().into_iter().flat_map(|(_, ns)| ns).collect()
    }

    fn near(a: Pt, b: Pt) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn menu_names_are_known_and_drawn_inside_the_box() {
        for (group, names) in menu() {
            for n in names {
                assert!(is_known(n), "{n}");
                for (w, h) in [(200.0, 120.0), (120.0, 200.0), (100.0, 100.0)] {
                    let out = outline(n, w, h, &[]);
                    assert!(!out.paths.is_empty() && out.paths.iter().all(|s| !s.cmds.is_empty()), "{n}");
                    assert!(out.paths.iter().all(|s| matches!(s.cmds[0], PathCmd::Move(..))), "{n} must start with a move");
                    if group == "callouts" {
                        continue; // tails and leader lines point outside the box by design
                    }
                    let tol = 0.01 * w.max(h);
                    for (px, py) in ends(&out) {
                        assert!((-tol..=w + tol).contains(&px) && (-tol..=h + tol).contains(&py), "{n} {w}x{h}: ({px}, {py})");
                    }
                }
            }
        }
    }

    #[test]
    fn menu_has_six_groups_without_duplicates() {
        let groups: Vec<_> = menu().iter().map(|(g, _)| *g).collect();
        assert_eq!(groups, ["lines", "basic", "arrows", "flowchart", "stars", "callouts"]);
        let mut all = every_name();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        assert_eq!(count, 133);
    }

    #[test]
    fn unknown_names_draw_a_rect() {
        assert!(!is_known("noSuchShape"));
        assert!(!is_known(""));
        assert_eq!(outline("noSuchShape", 50.0, 30.0, &[]), outline("rect", 50.0, 30.0, &[]));
        assert_eq!(ends(&outline("rect", 50.0, 30.0, &[])), [(0.0, 0.0), (50.0, 0.0), (50.0, 30.0), (0.0, 30.0)]);
    }

    #[test]
    fn every_shape_but_the_rect_kinds_differs_from_rect() {
        let r = outline("rect", 100.0, 80.0, &[]);
        for n in every_name() {
            if n != "rect" && n != "flowChartProcess" {
                assert_ne!(outline(n, 100.0, 80.0, &[]), r, "{n} falls back to rect");
            }
        }
    }

    #[test]
    fn app_names_still_work() {
        for n in [
            "rect", "roundRect", "ellipse", "triangle", "diamond", "pentagon", "hexagon", "octagon", "parallelogram", "rightArrow", "leftArrow",
            "upArrow", "downArrow", "chevron", "star5", "heart", "plus", "wedgeRectCallout", "lineInv", "line",
        ] {
            assert!(is_known(n), "{n}");
        }
        let inv = outline("lineInv", 10.0, 20.0, &[]);
        assert!(inv.open);
        assert_eq!(ends(&inv), [(0.0, 20.0), (10.0, 0.0)]);
        assert_eq!(ends(&outline("line", 10.0, 20.0, &[])), [(0.0, 0.0), (10.0, 20.0)]);
    }

    #[test]
    fn lines_and_connectors_are_open_without_fill() {
        for n in menu()[0].1.iter().copied().chain(["lineInv"]) {
            let out = outline(n, 100.0, 50.0, &[]);
            assert!(out.open, "{n}");
            assert!(out.paths.iter().all(|s| !s.fill && s.stroke), "{n}");
            assert!(out.paths.iter().all(|s| !s.cmds.contains(&PathCmd::Close)), "{n}");
        }
        assert!(!outline("rect", 10.0, 10.0, &[]).open);
        let bent = outline("bentConnector3", 100.0, 50.0, &[25000.0]);
        assert_eq!(ends(&bent), [(0.0, 0.0), (25.0, 0.0), (25.0, 50.0), (100.0, 50.0)]);
    }

    #[test]
    fn round_rect_radius_follows_adjust() {
        let start = |adj: &[f32]| match outline("roundRect", 200.0, 100.0, adj).paths[0].cmds[0] {
            PathCmd::Move(x, _) => x,
            _ => panic!("no move"),
        };
        assert!((start(&[]) - 16.667).abs() < 0.01);
        assert!((start(&[50000.0]) - 50.0).abs() < 1e-3);
        assert!(start(&[0.0]).abs() < 1e-6);
        assert!((start(&[90000.0]) - 50.0).abs() < 1e-3, "clamped to half the short side");
    }

    #[test]
    fn star5_has_ten_points() {
        let out = outline("star5", 100.0, 100.0, &[]);
        assert_eq!(out.paths.len(), 1);
        let c = &out.paths[0].cmds;
        assert_eq!(c.len(), 11);
        assert_eq!(c.iter().filter(|k| matches!(k, PathCmd::Move(..) | PathCmd::Line(..))).count(), 10);
        // The top point sits at the top centre and the shape fills the box.
        assert!(matches!(c[0], PathCmd::Move(x, y) if (x - 50.0).abs() < 1e-3 && y.abs() < 1e-3));
        let e = ends(&out);
        assert!(e.iter().any(|p| p.1 > 99.9) && e.iter().any(|p| p.0 < 0.1) && e.iter().any(|p| p.0 > 99.9));
        assert_eq!(ends(&outline("star12", 100.0, 100.0, &[])).len(), 24);
    }

    #[test]
    fn decision_is_the_four_point_diamond() {
        let out = outline("flowChartDecision", 80.0, 40.0, &[]);
        assert_eq!(out.paths.len(), 1);
        assert_eq!(ends(&out), [(40.0, 0.0), (80.0, 20.0), (40.0, 40.0), (0.0, 20.0)]);
        assert_eq!(out.paths[0].cmds.last(), Some(&PathCmd::Close));
        assert_eq!(out.text, (20.0, 10.0, 60.0, 30.0));
    }

    #[test]
    fn right_arrow_follows_adjust_values() {
        let p = ends(&outline("rightArrow", 200.0, 100.0, &[]));
        assert_eq!(p, [(0.0, 25.0), (150.0, 25.0), (150.0, 0.0), (200.0, 50.0), (150.0, 100.0), (150.0, 75.0), (0.0, 75.0)]);
        let q = ends(&outline("rightArrow", 200.0, 100.0, &[20000.0, 100000.0]));
        assert_eq!(q[0], (0.0, 40.0));
        assert_eq!(q[1], (100.0, 40.0));
        // Turned arrows keep their tip at the matching edge of the box.
        assert!(ends(&outline("upArrow", 100.0, 200.0, &[])).contains(&(50.0, 0.0)));
        assert!(ends(&outline("downArrow", 100.0, 200.0, &[])).contains(&(50.0, 200.0)));
        assert!(ends(&outline("leftArrow", 200.0, 100.0, &[])).contains(&(0.0, 50.0)));
    }

    #[test]
    fn ellipse_uses_kappa_curves() {
        let out = outline("ellipse", 200.0, 100.0, &[]);
        let c = &out.paths[0].cmds;
        assert_eq!(c[0], PathCmd::Move(200.0, 50.0));
        assert_eq!(c.iter().filter(|k| matches!(k, PathCmd::Cubic(..))).count(), 4);
        match c[1] {
            PathCmd::Cubic(x1, y1, _, _, x, y) => {
                assert!(near((x1, y1), (200.0, 50.0 + 50.0 * 0.552_285)));
                assert!(near((x, y), (100.0, 100.0)));
            }
            _ => panic!("expected a cubic"),
        }
    }

    #[test]
    fn callout_tail_points_at_the_adjust_point() {
        let p = ends(&outline("wedgeRectCallout", 120.0, 60.0, &[]));
        let tip = (60.0 - 120.0 * 0.20833, 30.0 + 60.0 * 0.625);
        assert!(p.iter().any(|&q| near(q, tip)));
        let p = ends(&outline("wedgeRectCallout", 120.0, 60.0, &[80000.0, 0.0]));
        assert!(p.iter().any(|&q| near(q, (156.0, 30.0))), "tail to the right");
        let line = &outline("borderCallout1", 100.0, 100.0, &[]).paths[1];
        assert!(!line.fill && line.stroke);
        assert!(ends(&outline("wedgeEllipseCallout", 100.0, 100.0, &[])).iter().any(|q| q.1 > 100.0));
    }

    #[test]
    fn odf_names_round_trip() {
        for n in every_name() {
            let t = odf_type(n);
            assert!(!t.is_empty());
            assert_eq!(from_odf(t), n, "{t}");
            assert_eq!(from_odf(&format!("ooxml-{n}")), n);
        }
        assert_eq!(odf_type("flowChartDecision"), "flowchart-decision");
        assert_eq!(odf_type("plus"), "cross");
        assert_eq!(odf_type("wedgeRectCallout"), "rectangular-callout");
        assert_eq!(odf_type("heptagon"), "ooxml-heptagon");
        assert_eq!(odf_type("lineInv"), "ooxml-line");
        assert_eq!(odf_type("whatever"), "rectangle");
        assert_eq!(from_odf("rectangle"), "rect");
        assert_eq!(from_odf("ooxml-rectangle"), "rect");
        assert_eq!(from_odf("mystery-shape"), "rect");
        assert_eq!(from_odf(""), "rect");
    }

    #[test]
    fn arrow_heads() {
        let t = arrow_head(1, (0.0, 0.0), (10.0, 0.0), 1.0);
        assert_eq!(t.cmds[0], PathCmd::Move(10.0, 0.0));
        assert!(t.fill);
        assert_eq!(ends(&o(vec![t], (0.0, 0.0, 0.0, 0.0))), [(10.0, 0.0), (7.0, 1.5), (7.0, -1.5)]);
        let up = arrow_head(1, (5.0, 10.0), (5.0, 0.0), 2.0);
        assert_eq!(up.cmds[0], PathCmd::Move(5.0, 0.0));
        assert!(ends(&o(vec![up], (0.0, 0.0, 0.0, 0.0))).iter().all(|p| p.1 >= 0.0));
        assert!(arrow_head(0, (0.0, 0.0), (1.0, 1.0), 1.0).cmds.is_empty());
        let open = arrow_head(5, (0.0, 0.0), (10.0, 0.0), 1.0);
        assert!(!open.fill && open.stroke);
        for k in 2..=4 {
            let s = arrow_head(k, (0.0, 0.0), (10.0, 0.0), 1.0);
            assert!(s.fill && !s.cmds.is_empty(), "kind {k}");
        }
        assert!(matches!(arrow_head(4, (0.0, 0.0), (0.0, 0.0), 1.0).cmds[0], PathCmd::Move(x, _) if x.is_finite()));
    }

    #[test]
    fn three_d_shapes_are_shaded() {
        let shades: Vec<i8> = outline("cube", 100.0, 100.0, &[]).paths.iter().map(|s| s.shade).collect();
        assert_eq!(shades, [0, 1, -1]);
        assert_eq!(outline("can", 100.0, 100.0, &[]).paths[1].shade, 1);
        assert!(outline("foldedCorner", 100.0, 100.0, &[]).paths.iter().any(|s| s.shade == -1));
    }

    #[test]
    fn holes_and_parts() {
        let moves = |n: &str| outline(n, 100.0, 100.0, &[]).paths[0].cmds.iter().filter(|c| matches!(c, PathCmd::Move(..))).count();
        assert_eq!(moves("donut"), 2);
        assert_eq!(moves("frame"), 2);
        assert_eq!(moves("noSmoking"), 3);
        let arc = outline("arc", 100.0, 100.0, &[]);
        assert!(arc.paths[0].fill && !arc.paths[0].stroke && !arc.paths[1].fill && arc.paths[1].stroke);
        assert!(near(*ends(&arc).last().unwrap(), (100.0, 50.0)));
        assert_eq!(outline("bracketPair", 100.0, 60.0, &[]).paths.len(), 3);
        assert_eq!(outline("flowChartPredefinedProcess", 100.0, 60.0, &[]).paths.len(), 3);
    }

    #[test]
    fn pie_default_leaves_out_the_top_right_quarter() {
        let p = ends(&outline("pie", 100.0, 100.0, &[]));
        assert_eq!(p[0], (50.0, 50.0));
        assert!(near(p[1], (100.0, 50.0)));
        assert!(near(*p.last().unwrap(), (50.0, 0.0)));
    }

    #[test]
    fn text_rects_lie_inside_the_box() {
        for n in every_name() {
            let (l, t, r, b) = outline(n, 160.0, 90.0, &[]).text;
            assert!(l <= r + 1e-3 && t <= b + 1e-3, "{n}");
            assert!(l >= -0.5 && t >= -0.5 && r <= 160.5 && b <= 90.5, "{n}: {:?}", (l, t, r, b));
        }
    }

    #[test]
    fn degenerate_boxes_give_finite_points() {
        let finite = |out: &Outline| {
            out.paths.iter().flat_map(|s| s.cmds.iter()).all(|c| match *c {
                PathCmd::Move(x, y) | PathCmd::Line(x, y) => x.is_finite() && y.is_finite(),
                PathCmd::Cubic(a, b, c, d, x, y) => [a, b, c, d, x, y].iter().all(|v| v.is_finite()),
                PathCmd::Quad(a, b, x, y) => [a, b, x, y].iter().all(|v| v.is_finite()),
                PathCmd::Close => true,
            })
        };
        for n in every_name().into_iter().chain(["lineInv", "unknown"]) {
            for (w, h) in [(0.0, 0.0), (0.0, 50.0), (50.0, 0.0), (f32::NAN, 10.0), (-5.0, 10.0)] {
                assert!(finite(&outline(n, w, h, &[])), "{n} {w}x{h}");
            }
            for adj in [[-1e9_f32; 8], [1e9; 8], [0.0; 8], [f32::NAN; 8]] {
                assert!(finite(&outline(n, 100.0, 70.0, &adj)), "{n} {adj:?}");
            }
        }
    }
}


// ---------------------------------------------------------------------------------------------------------------
// Custom geometry (DrawingML a:custGeom)

/// Prefix of a shape's geometry name that holds its own outline (DrawingML `a:custGeom`), written by [`custom_spec`].
pub const CUSTOM: &str = "cust:";

/// A custom outline as a geometry name: `cust:` then one part per path, separated by `;`. A part starts with two flags,
/// fill and stroke (`1` or `0`), and `-` or `+` for a darker or a lighter fill, then steps `M x y`, `L x y`, `C x1 y1 x2 y2 x y`, `Q x1 y1 x y` and `Z`, with x and y as
/// fractions of the box (0..1, values outside are kept).
pub fn custom_spec(parts: &[SubPath]) -> String {
    let n = |v: f32| {
        let s = format!("{:.4}", if v.is_finite() { v } else { 0.0 });
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s == "-0" || s.is_empty() { "0".to_string() } else { s }
    };
    let mut out = String::from(CUSTOM);
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push(if p.fill { '1' } else { '0' });
        out.push(if p.stroke { '1' } else { '0' });
        if p.shade != 0 {
            out.push(if p.shade < 0 { '-' } else { '+' });
        }
        for c in &p.cmds {
            let t = match *c {
                PathCmd::Move(x, y) => format!(" M {} {}", n(x), n(y)),
                PathCmd::Line(x, y) => format!(" L {} {}", n(x), n(y)),
                PathCmd::Cubic(a, b, c2, d, e, f) => format!(" C {} {} {} {} {} {}", n(a), n(b), n(c2), n(d), n(e), n(f)),
                PathCmd::Quad(a, b, c2, d) => format!(" Q {} {} {} {}", n(a), n(b), n(c2), n(d)),
                PathCmd::Close => " Z".to_string(),
            };
            out.push_str(&t);
        }
    }
    out
}

/// The outline of a `cust:` geometry name in a w x h box, or None when the name cannot be read.
fn custom(spec: &str, w: f32, h: f32) -> Option<Outline> {
    let mut paths = Vec::new();
    for part in spec.split(';') {
        let mut it = part.split_whitespace();
        let flags = it.next()?.as_bytes();
        if !(2..=3).contains(&flags.len()) {
            return None;
        }
        let num = |it: &mut std::str::SplitWhitespace| -> Option<f32> { it.next()?.parse::<f32>().ok().filter(|v| v.is_finite()) };
        let mut cmds = Vec::new();
        while let Some(op) = it.next() {
            let c = match op {
                "M" => PathCmd::Move(num(&mut it)? * w, num(&mut it)? * h),
                "L" => PathCmd::Line(num(&mut it)? * w, num(&mut it)? * h),
                "C" => PathCmd::Cubic(num(&mut it)? * w, num(&mut it)? * h, num(&mut it)? * w, num(&mut it)? * h, num(&mut it)? * w, num(&mut it)? * h),
                "Q" => PathCmd::Quad(num(&mut it)? * w, num(&mut it)? * h, num(&mut it)? * w, num(&mut it)? * h),
                "Z" => PathCmd::Close,
                _ => return None,
            };
            cmds.push(c);
        }
        paths.push(SubPath { cmds, fill: flags[0] == b'1', stroke: flags[1] == b'1', shade: match flags.get(2) { Some(b'-') => -1, Some(b'+') => 1, _ => 0 } });
    }
    if paths.iter().all(|p| p.cmds.is_empty()) {
        return None;
    }
    // One line that does not come back can have ends.
    let open = paths.len() == 1 && !paths[0].fill && !paths[0].cmds.contains(&PathCmd::Close);
    Some(Outline { paths, text: (0.0, 0.0, w, h), open })
}

/// Cubic curves for an elliptical arc of radii (wr, hr) that starts at `from`, at angle `st` (degrees, clockwise from the
/// x axis, as DrawingML measures it on the ellipse), and turns by `sw` degrees. Returns the curves and the end point.
pub fn arc_cubics(from: Pt, wr: f32, hr: f32, st: f32, sw: f32) -> (Vec<PathCmd>, Pt) {
    // DrawingML angles are visual angles: the point of the ellipse in that direction from the centre.
    let param = |deg: f32| {
        let a = deg.to_radians();
        (a.sin() * wr).atan2(a.cos() * hr)
    };
    let t0 = param(st);
    let centre = (from.0 - wr * t0.cos(), from.1 - hr * t0.sin());
    let n = ((sw.abs() / 90.0).ceil() as usize).clamp(1, 16);
    let mut out = Vec::with_capacity(n);
    let mut prev_t = t0;
    let mut prev_deg = st;
    let mut end = from;
    for i in 1..=n {
        let deg = st + sw * i as f32 / n as f32;
        // The parameter follows the visual angle, turning the same way and by about the same amount.
        let mut t = param(deg);
        let turn = (deg - prev_deg).to_radians();
        while t - prev_t > turn + std::f32::consts::PI {
            t -= 2.0 * std::f32::consts::PI;
        }
        while t - prev_t < turn - std::f32::consts::PI {
            t += 2.0 * std::f32::consts::PI;
        }
        let k = 4.0 / 3.0 * ((t - prev_t) / 4.0).tan();
        let p0 = (centre.0 + wr * prev_t.cos(), centre.1 + hr * prev_t.sin());
        let p3 = (centre.0 + wr * t.cos(), centre.1 + hr * t.sin());
        let c1 = (p0.0 - k * wr * prev_t.sin(), p0.1 + k * hr * prev_t.cos());
        let c2 = (p3.0 + k * wr * t.sin(), p3.1 - k * hr * t.cos());
        out.push(PathCmd::Cubic(c1.0, c1.1, c2.0, c2.1, p3.0, p3.1));
        end = p3;
        prev_t = t;
        prev_deg = deg;
    }
    (out, end)
}

#[cfg(test)]
mod custom_tests {
    use super::*;

    #[test]
    fn custom_spec_round_trip_and_scale() {
        let parts = vec![SubPath {
            cmds: vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(1.0, 0.0), PathCmd::Cubic(1.0, 0.5, 0.5, 1.0, 0.0, 1.0), PathCmd::Close],
            fill: true,
            stroke: false,
            shade: 0,
        }];
        let name = custom_spec(&parts);
        assert_eq!(name, "cust:10 M 0 0 L 1 0 C 1 0.5 0.5 1 0 1 Z");
        let o = outline(&name, 200.0, 100.0, &[]);
        assert_eq!(o.paths.len(), 1);
        assert!(o.paths[0].fill && !o.paths[0].stroke);
        assert_eq!(o.paths[0].cmds[1], PathCmd::Line(200.0, 0.0));
        assert_eq!(o.paths[0].cmds[2], PathCmd::Cubic(200.0, 50.0, 100.0, 100.0, 0.0, 100.0));
        // A damaged name is a rectangle, never a panic.
        assert_eq!(outline("cust:1 M x", 10.0, 10.0, &[]).paths[0].cmds.len(), rect(10.0, 10.0).len());
        assert_eq!(outline("cust:", 10.0, 10.0, &[]).paths[0].cmds.len(), rect(10.0, 10.0).len());
    }

    #[test]
    fn arc_of_a_circle_ends_where_it_should() {
        // A half circle of radius 10 from (20, 10) (angle 0) turning 180 degrees ends at (0, 10).
        let (c, end) = arc_cubics((20.0, 10.0), 10.0, 10.0, 0.0, 180.0);
        assert_eq!(c.len(), 2);
        assert!((end.0 - 0.0).abs() < 0.01 && (end.1 - 10.0).abs() < 0.01, "{end:?}");
        // A full ellipse comes back to its start.
        let (_, end) = arc_cubics((30.0, 10.0), 30.0, 10.0, 0.0, 360.0);
        assert!((end.0 - 30.0).abs() < 0.01 && (end.1 - 10.0).abs() < 0.01, "{end:?}");
        // Counter-clockwise works too.
        let (_, end) = arc_cubics((20.0, 10.0), 10.0, 10.0, 0.0, -90.0);
        assert!((end.0 - 10.0).abs() < 0.01 && end.1.abs() < 0.01, "{end:?}");
    }
}
