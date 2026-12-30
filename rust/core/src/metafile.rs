//! EMF, WMF and SVG pictures: the drawing commands of Windows programs, turned into lines, areas, pictures and text that any
//! platform can draw. [`play`] gives them in points of the picture. The PowerPoint and Excel clip art of old files, pasted
//! charts and the icons of embedded files are such pictures.

use crate::doc::codepage;
use crate::slides::geom::PathCmd;

mod svg;
mod svm;

/// A picture as commands. Its corner is (0, 0) and its size is `w` x `h` points.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Played {
    pub w: f32,
    pub h: f32,
    pub ops: Vec<Op>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// An outline with its area and its line.
    Shape { path: Vec<PathCmd>, even_odd: bool, fill: Option<Fill>, line: Option<Line> },
    /// A picture: RGBA pixels, and where its corners go: x and y of the top left corner, then the way to the top right corner
    /// and the way to the bottom left one.
    Bitmap { w: u32, h: u32, rgba: Vec<u8>, at: [f32; 6] },
    /// A PNG or JPEG file that the metafile holds, in the same place.
    File { bytes: Vec<u8>, at: [f32; 6] },
    Text(Words),
    /// From here on only the inside of this outline shows. It comes on top of the areas before it.
    Clip { path: Vec<PathCmd>, even_odd: bool },
    /// Takes the clip areas away.
    Unclip,
}

/// Colours are 0xAARRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(u32),
    /// Lines over a clear ground (0 across, 1 down, 2 and 3 the two slopes, 4 a grid, 5 a sloped grid) and the colour under them.
    Hatch { kind: u8, color: u32, under: Option<u32> },
    /// From one place to another.
    Linear { from: (f32, f32), to: (f32, f32), a: u32, b: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub color: u32,
    pub width: f32,
    /// The lengths of lines and gaps; empty for a line without gaps.
    pub dash: Vec<f32>,
    pub round: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Words {
    pub text: String,
    /// Where the text is held: its start, middle or end (`align` 0, 1, 2) at its base line, top or bottom (`hold` 0, 1, 2).
    pub x: f32,
    pub y: f32,
    pub align: u8,
    pub hold: u8,
    /// The size of the font (its em) in points, and how much wider than normal the letters are.
    pub size: f32,
    pub stretch: f32,
    /// Degrees, clockwise.
    pub turn: f32,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: u32,
    /// The way from each letter to the next one, when the file says it.
    pub steps: Vec<f32>,
}

/// Draws a metafile as a PNG file.
pub type Painter = fn(&[u8]) -> Option<Vec<u8>>;

static PAINTER: std::sync::OnceLock<Painter> = std::sync::OnceLock::new();

/// An app that draws [`Played`] pictures says so once at its start. The readers then keep EMF and WMF pictures as they are; for the
/// other apps they take the largest bitmap out of them.
pub fn set_painter(p: Painter) {
    let _ = PAINTER.set(p);
}

/// A metafile as a PNG file, for a format that cannot hold metafiles.
pub fn as_png(b: &[u8]) -> Option<Vec<u8>> {
    PAINTER.get()?(b)
}

/// A StarView or SVG picture as a PNG file, because not every format can hold them. Other data stays as it is.
pub fn portable(b: Vec<u8>) -> Vec<u8> {
    if svm::is_svm(&b) || svg::is_svg(&unzipped(&b)) { as_png(&b).unwrap_or(b) } else { b }
}

/// The type of a metafile that this app can draw, "emf" or "wmf".
pub fn type_of(b: &[u8]) -> Option<&'static str> {
    if PAINTER.get().is_none() {
        None
    } else if is_emf(b) {
        Some("emf")
    } else if is_wmf(b) {
        Some("wmf")
    } else {
        None
    }
}

/// The size of a metafile in pixels of 1/96 inch.
pub fn pixels_of(b: &[u8]) -> Option<(i32, i32)> {
    let (w, h) = size_of(b)?;
    let px = |v: f32| ((v * 96.0 / 72.0).round() as i32).max(1);
    Some((px(w), px(h)))
}

const MAX_RECORDS: usize = 2_000_000;
/// More points or pixels than this are the work of a damaged file.
const MAX_OPS: usize = 400_000;
const MAX_PIXELS: usize = 60_000_000;

pub fn is_metafile(b: &[u8]) -> bool {
    is_emf(b) || is_wmf(b) || svm::is_svm(b) || svg::is_svg(b)
}

fn is_emf(b: &[u8]) -> bool {
    u32_at(b, 0) == Some(1) && b.get(40..44) == Some(b" EMF")
}

fn is_wmf(b: &[u8]) -> bool {
    u32_at(b, 0) == Some(0x9AC6_CDD7) || (matches!(u16_at(b, 0), Some(1 | 2)) && u16_at(b, 2) == Some(9) && matches!(u16_at(b, 4), Some(0x100 | 0x300)))
}

/// The size of the picture in points, without drawing it.
pub fn size_of(b: &[u8]) -> Option<(f32, f32)> {
    let (w, h) = if is_emf(b) {
        let f = |i: usize| i32_at(b, 24 + i * 4).map(|v| v as f32 / 100.0 * 72.0 / 25.4);
        ((f(2)? - f(0)?).abs(), (f(3)? - f(1)?).abs())
    } else if u32_at(b, 0) == Some(0x9AC6_CDD7) {
        let f = |i: usize| i16_at(b, 6 + i * 2).map(f32::from);
        let inch = f32::from(u16_at(b, 14)?.max(1));
        ((f(2)? - f(0)?).abs() / inch * 72.0, (f(3)? - f(1)?).abs() / inch * 72.0)
    } else if is_wmf(b) {
        let p = play(b)?;
        (p.w, p.h)
    } else if svm::is_svm(b) {
        svm::size(b)?
    } else if svg::is_svg(b) {
        svg::size(b)?
    } else {
        return None;
    };
    (w > 0.0 && h > 0.0 && w < 100_000.0 && h < 100_000.0).then_some((w, h))
}

/// The commands of an EMF, WMF or SVG file. None: it is no such file, or it draws nothing.
pub fn play(b: &[u8]) -> Option<Played> {
    let b = &unzipped(b)[..];
    let p = if is_emf(b) { emf(b) } else if is_wmf(b) { wmf(b) } else if svm::is_svm(b) { svm::play(b) } else if svg::is_svg(b) { svg::play(b) } else { None }?;
    (!p.ops.is_empty()).then_some(p)
}

/// The data of a compressed metafile (EMZ, WMZ), else the data as it is.
pub fn unzipped(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let inner = || {
        // The gzip header: ten bytes, then the parts that its flags name.
        let flags = *b.get(3).filter(|_| b.starts_with(&[0x1F, 0x8B, 8]))?;
        let mut at = 10usize;
        if flags & 4 != 0 {
            at += 2 + usize::from(u16_at(b, at)?);
        }
        for bit in [8, 16] {
            if flags & bit != 0 {
                at += b.get(at..)?.iter().position(|c| *c == 0)? + 1;
            }
        }
        if flags & 2 != 0 {
            at += 2;
        }
        miniz_oxide::inflate::decompress_to_vec_with_limit(b.get(at..)?, 200 << 20).ok()
    };
    match inner() {
        Some(v) => v.into(),
        None => b.into(),
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?))
}
fn i16_at(b: &[u8], i: usize) -> Option<i16> {
    u16_at(b, i).map(|v| v as i16)
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?))
}
fn i32_at(b: &[u8], i: usize) -> Option<i32> {
    u32_at(b, i).map(|v| v as i32)
}
fn f32_at(b: &[u8], i: usize) -> Option<f32> {
    u32_at(b, i).map(f32::from_bits).filter(|v| v.is_finite())
}

/// A COLORREF (0x00BBGGRR) as 0xFFRRGGBB.
fn rgb(c: u32) -> u32 {
    0xFF00_0000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF)
}

// ------------------------------------------------------------------ the state

/// x' = a x + c y + e, y' = b x + d y + f
#[derive(Clone, Copy, Debug, PartialEq)]
struct Matrix([f64; 6]);

const ONE: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

impl Matrix {
    /// First `self`, then `o`.
    fn then(self, o: Matrix) -> Matrix {
        let ([a, b, c, d, e, f], [p, q, r, s, t, u]) = (self.0, o.0);
        Matrix([a * p + b * r, a * q + b * s, c * p + d * r, c * q + d * s, e * p + f * r + t, e * q + f * s + u])
    }
    fn at(self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
}

#[derive(Clone, Debug)]
enum Object {
    Pen { style: u32, width: f64, color: u32, dash: Vec<f64> },
    Brush { style: u32, color: u32, hatch: u32 },
    Font(Font),
    Other,
}

#[derive(Clone, Debug, Default)]
struct Font {
    /// Under 0 the em, over 0 the height of a line.
    height: f64,
    width: f64,
    /// Tenths of a degree, against the clock.
    turn: f64,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    charset: i32,
    name: String,
}

#[derive(Clone, Debug)]
struct State {
    world: Matrix,
    map_mode: u32,
    win_org: (f64, f64),
    win_ext: (f64, f64),
    view_org: (f64, f64),
    view_ext: (f64, f64),
    pen: Object,
    brush: Object,
    font: Font,
    text_color: u32,
    back_color: u32,
    opaque: bool,
    align: u32,
    winding: bool,
    at: (f64, f64),
    clips: Vec<Op>,
}

fn no_pen() -> Object {
    Object::Pen { style: 5, width: 0.0, color: 0, dash: Vec::new() }
}

struct Player {
    s: State,
    saved: Vec<State>,
    objects: Vec<Option<Object>>,
    ops: Vec<Op>,
    /// Device units to points of the picture.
    device: Matrix,
    /// The path between BeginPath and EndPath, in points.
    path: Vec<PathCmd>,
    in_path: bool,
    /// A mask that waits for its picture (an icon has two bitmaps): the pixels and the place.
    mask: Option<(u32, u32, Vec<u8>, [f32; 6])>,
    pixels: usize,
    /// The smallest line in points.
    thin: f64,
}

impl Player {
    fn new(device: Matrix) -> Player {
        Player {
            s: State {
                world: ONE,
                map_mode: 1,
                win_org: (0.0, 0.0),
                win_ext: (1.0, 1.0),
                view_org: (0.0, 0.0),
                view_ext: (1.0, 1.0),
                pen: Object::Pen { style: 0, width: 0.0, color: 0xFF00_0000, dash: Vec::new() },
                brush: Object::Brush { style: 0, color: 0xFFFF_FFFF, hatch: 0 },
                font: Font { height: -12.0, name: "Arial".into(), ..Font::default() },
                text_color: 0xFF00_0000,
                back_color: 0xFFFF_FFFF,
                opaque: true,
                align: 0,
                winding: false,
                at: (0.0, 0.0),
                clips: Vec::new(),
            },
            saved: Vec::new(),
            objects: Vec::new(),
            ops: Vec::new(),
            device,
            path: Vec::new(),
            in_path: false,
            mask: None,
            pixels: 0,
            thin: 0.5,
        }
    }

    /// Logical units to points.
    fn matrix(&self) -> Matrix {
        let s = &self.s;
        let page = if s.map_mode == 1 {
            Matrix([1.0, 0.0, 0.0, 1.0, s.view_org.0 - s.win_org.0, s.view_org.1 - s.win_org.1])
        } else {
            let k = |v: f64, w: f64| if w == 0.0 { 1.0 } else { v / w };
            let (mut x, mut y) = (k(s.view_ext.0, s.win_ext.0), k(s.view_ext.1, s.win_ext.1));
            if s.map_mode == 7 {
                // The same scale both ways.
                let m = x.abs().min(y.abs());
                (x, y) = (m.copysign(x), m.copysign(y));
            }
            Matrix([x, 0.0, 0.0, y, s.view_org.0 - s.win_org.0 * x, s.view_org.1 - s.win_org.1 * y])
        };
        s.world.then(page).then(self.device)
    }

    fn pt(&self, p: (f64, f64)) -> (f32, f32) {
        let (x, y) = self.matrix().at(p.0, p.1);
        (x.clamp(-1e6, 1e6) as f32, y.clamp(-1e6, 1e6) as f32)
    }

    /// How long one unit is in points.
    fn scale(&self) -> f64 {
        let [a, b, c, d, ..] = self.matrix().0;
        ((a * d - b * c).abs()).sqrt()
    }

    fn push(&mut self, op: Op) {
        if self.ops.len() < MAX_OPS {
            if let Some((w, h, px, at)) = self.mask.take() {
                // A mask with no picture after it is black where it is black.
                let rgba = px.as_chunks::<4>().0.iter().flat_map(|p| [0, 0, 0, if p[0] < 128 { 255 } else { 0 }]).collect();
                self.ops.push(Op::Bitmap { w, h, rgba, at });
            }
            self.ops.push(op);
        }
    }

    fn fill(&self) -> Option<Fill> {
        match &self.s.brush {
            Object::Brush { style: 0 | 3 | 5 | 6, color, .. } => Some(Fill::Solid(*color)),
            Object::Brush { style: 2, color, hatch } => Some(Fill::Hatch { kind: (*hatch).min(5) as u8, color: *color, under: self.s.opaque.then_some(self.s.back_color) }),
            _ => None,
        }
    }

    fn line(&self) -> Option<Line> {
        let Object::Pen { style, width, color, dash } = &self.s.pen else { return None };
        // A cosmetic pen has the width of a pixel at every scale.
        let w = if style & 0x10000 == 0 && *width <= 1.0 { self.thin } else { (width * self.scale()).max(self.thin * 0.5) };
        let units: Vec<f64> = match style & 0xF {
            0 | 6 => Vec::new(),
            1 => vec![3.0, 1.0],
            2 => vec![1.0, 1.0],
            3 => vec![3.0, 1.0, 1.0, 1.0],
            4 => vec![3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            7 => dash.clone(),
            _ => return None,
        };
        let k = if style & 0xF == 7 { self.scale() } else { w.max(self.thin * 3.0) };
        Some(Line { color: *color, width: w as f32, dash: units.iter().map(|u| (u * k).max(0.1) as f32).collect(), round: style & 0xF00 == 0 && w > 1.5 })
    }

    fn shape(&mut self, path: Vec<PathCmd>, area: bool, outline: bool) {
        if path.len() < 2 {
            return;
        }
        if self.in_path {
            self.path.extend(path);
            return;
        }
        let (fill, line) = (if area { self.fill() } else { None }, if outline { self.line() } else { None });
        if fill.is_some() || line.is_some() {
            self.push(Op::Shape { path, even_odd: !self.s.winding, fill, line });
        }
    }

    fn poly(&self, ps: &[(f64, f64)], close: bool) -> Vec<PathCmd> {
        let mut out: Vec<PathCmd> = ps
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let (x, y) = self.pt(*p);
                if k == 0 { PathCmd::Move(x, y) } else { PathCmd::Line(x, y) }
            })
            .collect();
        if close && !out.is_empty() {
            out.push(PathCmd::Close);
        }
        out
    }

    fn bezier(&self, start: Option<(f64, f64)>, ps: &[(f64, f64)]) -> Vec<PathCmd> {
        let mut out = Vec::new();
        let rest = match start {
            Some(_) if self.in_path => ps,
            Some(s) => {
                let (x, y) = self.pt(s);
                out.push(PathCmd::Move(x, y));
                ps
            }
            None => {
                let Some((f, rest)) = ps.split_first() else { return out };
                let (x, y) = self.pt(*f);
                out.push(PathCmd::Move(x, y));
                rest
            }
        };
        for c in rest.as_chunks::<3>().0 {
            let (a, b, e) = (self.pt(c[0]), self.pt(c[1]), self.pt(c[2]));
            out.push(PathCmd::Cubic(a.0, a.1, b.0, b.1, e.0, e.1));
        }
        out
    }

    fn rect_path(&self, l: f64, t: f64, r: f64, b: f64) -> Vec<PathCmd> {
        self.poly(&[(l, t), (r, t), (r, b), (l, b)], true)
    }

    /// A part of an ellipse from one angle over a sweep (radians, against the clock as Windows draws them). `kind`: 0 the arc alone,
    /// 1 closed by a line, 2 closed through the middle.
    fn arc(&self, b: [f64; 4], from: f64, sweep: f64, kind: u8) -> Vec<PathCmd> {
        let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let (rx, ry) = ((b[2] - b[0]).abs() / 2.0, (b[3] - b[1]).abs() / 2.0);
        let n = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().clamp(1.0, 4.0) as usize;
        let step = sweep / n as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let p = |a: f64| (cx + rx * a.cos(), cy - ry * a.sin());
        let mut out = Vec::new();
        let first = self.pt(p(from));
        if kind == 2 {
            let c = self.pt((cx, cy));
            out.push(PathCmd::Move(c.0, c.1));
            out.push(PathCmd::Line(first.0, first.1));
        } else {
            out.push(PathCmd::Move(first.0, first.1));
        }
        for i in 0..n {
            let (a, e) = (from + step * i as f64, from + step * (i + 1) as f64);
            let (pa, pe) = (p(a), p(e));
            let c1 = (pa.0 - k * rx * a.sin(), pa.1 - k * ry * a.cos());
            let c2 = (pe.0 + k * rx * e.sin(), pe.1 + k * ry * e.cos());
            let (c1, c2, e) = (self.pt(c1), self.pt(c2), self.pt(pe));
            out.push(PathCmd::Cubic(c1.0, c1.1, c2.0, c2.1, e.0, e.1));
        }
        if kind > 0 {
            out.push(PathCmd::Close);
        }
        out
    }

    /// Arc, chord and pie of a box between two rays from its middle.
    fn arc_between(&mut self, b: [f64; 4], s: (f64, f64), e: (f64, f64), kind: u8) {
        let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let (rx, ry) = (((b[2] - b[0]).abs() / 2.0).max(1e-6), ((b[3] - b[1]).abs() / 2.0).max(1e-6));
        let angle = |p: (f64, f64)| (-(p.1 - cy) / ry).atan2((p.0 - cx) / rx);
        let (a, z) = (angle(s), angle(e));
        let mut sweep = z - a;
        if sweep <= 1e-9 {
            sweep += std::f64::consts::TAU;
        }
        let path = self.arc(b, a, sweep, kind);
        self.shape(path, kind > 0, true);
    }

    fn round_rect(&self, b: [f64; 4], ew: f64, eh: f64) -> Vec<PathCmd> {
        let (l, t, r, bt) = (b[0].min(b[2]), b[1].min(b[3]), b[0].max(b[2]), b[1].max(b[3]));
        let (rx, ry) = ((ew.abs() / 2.0).min((r - l) / 2.0), (eh.abs() / 2.0).min((bt - t) / 2.0));
        const K: f64 = 0.447_7;
        let mut out = Vec::new();
        let go = |x: f64, y: f64| self.pt((x, y));
        let m = go(l + rx, t);
        out.push(PathCmd::Move(m.0, m.1));
        // Each side, then the corner after it.
        for (to, c1, c2, e) in [
            ((r - rx, t), (r - rx * K, t), (r, t + ry * K), (r, t + ry)),
            ((r, bt - ry), (r, bt - ry * K), (r - rx * K, bt), (r - rx, bt)),
            ((l + rx, bt), (l + rx * K, bt), (l, bt - ry * K), (l, bt - ry)),
            ((l, t + ry), (l, t + ry * K), (l + rx * K, t), (l + rx, t)),
        ] {
            let (to, c1, c2, e) = (go(to.0, to.1), go(c1.0, c1.1), go(c2.0, c2.1), go(e.0, e.1));
            out.push(PathCmd::Line(to.0, to.1));
            out.push(PathCmd::Cubic(c1.0, c1.1, c2.0, c2.1, e.0, e.1));
        }
        out.push(PathCmd::Close);
        out
    }

    fn clip(&mut self, op: Op) {
        if self.s.clips.len() < 200 {
            self.s.clips.push(op.clone());
            self.push(op);
        }
    }

    fn unclip(&mut self) {
        if !self.s.clips.is_empty() {
            self.s.clips.clear();
            self.push(Op::Unclip);
        }
    }

    fn save(&mut self) {
        if self.saved.len() < 1000 {
            self.saved.push(self.s.clone());
        }
    }

    fn restore(&mut self, n: i32) {
        let to = if n < 0 { self.saved.len() as i64 + i64::from(n) } else { i64::from(n) - 1 };
        if to < 0 || to as usize >= self.saved.len() {
            return;
        }
        let had = self.s.clips.clone();
        self.saved.truncate(to as usize + 1);
        if let Some(s) = self.saved.pop() {
            self.s = s;
        }
        if had != self.s.clips {
            self.push(Op::Unclip);
            for c in self.s.clips.clone() {
                self.push(c);
            }
        }
    }

    fn put_object(&mut self, i: usize, o: Object) {
        if i < 100_000 {
            if self.objects.len() <= i {
                self.objects.resize(i + 1, None);
            }
            self.objects[i] = Some(o);
        }
    }

    /// WMF: a new object takes the first free place.
    fn add_object(&mut self, o: Object) {
        let i = self.objects.iter().position(Option::is_none).unwrap_or(self.objects.len());
        self.put_object(i, o);
    }

    fn select(&mut self, i: usize) {
        if let Some(Some(o)) = self.objects.get(i).cloned() {
            self.use_object(o);
        }
    }

    fn use_object(&mut self, o: Object) {
        match o {
            Object::Pen { .. } => self.s.pen = o,
            Object::Brush { .. } => self.s.brush = o,
            Object::Font(f) => self.s.font = f,
            Object::Other => {}
        }
    }

    fn bitmap(&mut self, dib: &Dib, src: [f64; 4], dst: [f64; 4], rop: u32) {
        if let Some(bytes) = dib.file() {
            let (o, a, b) = (self.pt((dst[0], dst[1])), self.pt((dst[0] + dst[2], dst[1])), self.pt((dst[0], dst[1] + dst[3])));
            return self.push(Op::File { bytes: bytes.to_vec(), at: [o.0, o.1, a.0 - o.0, a.1 - o.1, b.0 - o.0, b.1 - o.1] });
        }
        let Some((w, h, mut px)) = dib.part(src) else { return };
        self.pixels += px.len() / 4;
        if self.pixels > MAX_PIXELS {
            return;
        }
        let (o, a, b) = (self.pt((dst[0], dst[1])), self.pt((dst[0] + dst[2], dst[1])), self.pt((dst[0], dst[1] + dst[3])));
        let at = [o.0, o.1, a.0 - o.0, a.1 - o.1, b.0 - o.0, b.1 - o.1];
        let near = |p: &[f32; 6]| p.iter().zip(&at).all(|(a, b)| (a - b).abs() < 1.5);
        match rop {
            // SRCAND: black stays, white shows what is under it. The picture for the black part comes next.
            0x0088_00C6 => self.mask = Some((w, h, px, at)),
            // SRCPAINT and SRCINVERT with a mask: the picture where the mask is black.
            0x00EE_0086 | 0x0066_0046 => {
                match self.mask.take() {
                    Some((mw, mh, m, p)) if near(&p) => {
                        for (i, q) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let (x, y) = (i as u32 % w, i as u32 / w);
                            let k = ((y * mh / h) * mw + x * mw / w) as usize * 4;
                            q[3] = if m.get(k).is_some_and(|v| *v >= 128) { 0 } else { 255 };
                        }
                    }
                    _ => {
                        // Black adds nothing to what is under it.
                        for q in px.as_chunks_mut::<4>().0 {
                            if q[..3] == [0, 0, 0] {
                                q[3] = 0;
                            }
                        }
                    }
                }
                self.push(Op::Bitmap { w, h, rgba: px, at });
            }
            // DSTINVERT, and the operations that leave the ground as it is.
            0x0055_0009 | 0x00AA_0029 => {}
            _ => self.push(Op::Bitmap { w, h, rgba: px, at }),
        }
    }

    /// A box filled by an operation without a source.
    fn pattern(&mut self, d: [f64; 4], rop: u32) {
        let color = match rop {
            0x0000_0042 => Some(Fill::Solid(0xFF00_0000)),
            0x00FF_0062 => Some(Fill::Solid(0xFFFF_FFFF)),
            0x00F0_0021 => self.fill(),
            _ => None,
        };
        if let Some(f) = color {
            let path = self.rect_path(d[0], d[1], d[0] + d[2], d[1] + d[3]);
            self.push(Op::Shape { path, even_odd: false, fill: Some(f), line: None });
        }
    }

    fn text(&mut self, text: String, at: (f64, f64), steps: Vec<f64>, boxed: Option<([f64; 4], u32)>) {
        if let Some((b, options)) = boxed {
            if options & 2 != 0 {
                let path = self.rect_path(b[0], b[1], b[2], b[3]);
                self.push(Op::Shape { path, even_odd: false, fill: Some(Fill::Solid(self.s.back_color)), line: None });
            }
        }
        let text: String = text.trim_end_matches('\0').chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        if text.is_empty() {
            return;
        }
        let at = if self.s.align & 1 != 0 { self.s.at } else { at };
        let m = self.matrix().0;
        // The size is measured down the letters, their width along them.
        let (down, along) = (m[2].hypot(m[3]), m[0].hypot(m[1]));
        let f = &self.s.font;
        let em = if f.height < 0.0 { -f.height } else if f.height > 0.0 { f.height / 1.15 } else { 12.0 };
        let size = (em * down) as f32;
        let turn = m[1].atan2(m[0]).to_degrees() - f.turn / 10.0 * if m[3] < 0.0 { -1.0 } else { 1.0 };
        let (x, y) = self.pt(at);
        // The width of a font is the mean width of its letters, about 0.45 of its em.
        let own = if f.width != 0.0 { (f.width.abs() / (em * 0.45)).clamp(0.3, 3.0) } else { 1.0 };
        let stretch = (own * if down > 0.0 { along / down } else { 1.0 }).clamp(0.1, 10.0) as f32;
        if !(0.05..5000.0).contains(&size) {
            return;
        }
        let words = Words {
            x,
            y,
            align: match self.s.align & 6 { 6 => 1, 2 => 2, _ => 0 },
            hold: match self.s.align & 24 { 24 => 0, 8 => 2, _ => 1 },
            size,
            stretch: if (0.97..1.03).contains(&stretch) { 1.0 } else { stretch },
            turn: turn as f32,
            font: f.name.clone(),
            bold: f.bold,
            italic: f.italic,
            underline: f.underline,
            strike: f.strike,
            color: self.s.text_color,
            steps: steps.iter().map(|s| (s * along) as f32).collect(),
            text,
        };
        if self.s.align & 1 != 0 {
            self.s.at.0 += steps.iter().sum::<f64>();
        }
        self.push(Op::Text(words));
    }

    fn done(mut self, w: f64, h: f64) -> Option<Played> {
        if self.mask.is_some() {
            self.push(Op::Unclip);
        }
        (w > 0.0 && h > 0.0 && w < 100_000.0 && h < 100_000.0).then_some(Played { w: w as f32, h: h as f32, ops: self.ops })
    }
}

fn stock(i: u32) -> Object {
    let brush = |c: u32| Object::Brush { style: 0, color: c, hatch: 0 };
    let pen = |c: u32| Object::Pen { style: 0, width: 0.0, color: c, dash: Vec::new() };
    match i {
        0 => brush(0xFFFF_FFFF),
        1 => brush(0xFFC0_C0C0),
        2 => brush(0xFF80_8080),
        3 => brush(0xFF40_4040),
        4 => brush(0xFF00_0000),
        5 => Object::Brush { style: 1, color: 0, hatch: 0 },
        6 => pen(0xFFFF_FFFF),
        7 => pen(0xFF00_0000),
        8 => no_pen(),
        10..=17 => Object::Font(Font { height: -12.0, name: "Arial".into(), ..Font::default() }),
        _ => Object::Other,
    }
}

// ------------------------------------------------------------------ bitmaps

/// A device-independent bitmap: header, colours and pixels.
struct Dib<'a> {
    head: &'a [u8],
    bits: &'a [u8],
}

impl<'a> Dib<'a> {
    /// A bitmap whose pixels follow its colours.
    fn packed(d: &'a [u8]) -> Option<Dib<'a>> {
        let n = head_len(d)?;
        Some(Dib { head: d.get(..n)?, bits: d.get(n..)? })
    }

    /// A bitmap can be a whole JPEG or PNG file.
    fn file(&self) -> Option<&'a [u8]> {
        (u32_at(self.head, 0)? >= 40 && matches!(u32_at(self.head, 16)?, 4 | 5)).then_some(self.bits)
    }

    /// RGBA pixels, the top row first.
    fn pixels(&self) -> Option<(u32, u32, Vec<u8>)> {
        let h = self.head;
        let size = u32_at(h, 0)? as usize;
        let (w, height, bits, comp) = if size == 12 {
            (i32::from(u16_at(h, 4)?), i32::from(i16_at(h, 6)?), u16_at(h, 10)?, 0)
        } else {
            (i32_at(h, 4)?, i32_at(h, 8)?, u16_at(h, 14)?, u32_at(h, 16)?)
        };
        let (wu, hu) = (usize::try_from(w).ok()?, height.unsigned_abs() as usize);
        if wu == 0 || hu == 0 || wu.checked_mul(hu)? > MAX_PIXELS {
            return None;
        }
        let entry = if size == 12 { 3 } else { 4 };
        let masks_after = if size == 40 && comp == 3 { 12 } else { 0 };
        let table = h.get(size + masks_after..).unwrap_or(&[]);
        let color = |i: usize| -> [u8; 4] { table.get(i * entry..i * entry + 3).map_or([0, 0, 0, 255], |c| [c[2], c[1], c[0], 255]) };
        let mut out = vec![0u8; wu * hu * 4];
        let mut put = |x: usize, y: usize, c: [u8; 4]| {
            // The rows go from the bottom to the top, unless the height is under 0.
            let y = if height > 0 { hu - 1 - y } else { y };
            let k = (y * wu + x) * 4;
            out[k..k + 4].copy_from_slice(&c);
        };
        if matches!(comp, 1 | 2) {
            run_length(self.bits, comp == 2, wu, hu, &mut |x, y, i| put(x, y, color(i)));
            return Some((wu as u32, hu as u32, out));
        }
        let stride = (wu * bits as usize).div_ceil(32) * 4;
        let mask = |k: usize| u32_at(h, 40 + k * 4).unwrap_or(0);
        let masks = match (bits, comp) {
            (16, 3) | (32, 3) => [mask(0), mask(1), mask(2)],
            (16, _) => [0x7C00, 0x03E0, 0x001F],
            _ => [0xFF_0000, 0xFF00, 0xFF],
        };
        let channel = |v: u32, m: u32| -> u8 {
            if m == 0 {
                return 0;
            }
            let max = m >> m.trailing_zeros();
            (((v & m) >> m.trailing_zeros()) as u64 * 255 / u64::from(max)) as u8
        };
        for y in 0..hu {
            let Some(row) = self.bits.get(y * stride..).filter(|r| !r.is_empty()) else { break };
            for x in 0..wu {
                let c = match bits {
                    1 => color(row.get(x / 8).map_or(0, |b| usize::from(b >> (7 - x % 8) & 1))),
                    4 => color(row.get(x / 2).map_or(0, |b| usize::from(if x % 2 == 0 { b >> 4 } else { b & 15 }))),
                    8 => color(row.get(x).map_or(0, |b| usize::from(*b))),
                    16 => {
                        let v = u32::from(u16_at(row, x * 2).unwrap_or(0));
                        [channel(v, masks[0]), channel(v, masks[1]), channel(v, masks[2]), 255]
                    }
                    24 => row.get(x * 3..x * 3 + 3).map_or([0, 0, 0, 255], |c| [c[2], c[1], c[0], 255]),
                    32 => {
                        let v = u32_at(row, x * 4).unwrap_or(0);
                        [channel(v, masks[0]), channel(v, masks[1]), channel(v, masks[2]), 255]
                    }
                    _ => return None,
                };
                put(x, y, c);
            }
        }
        Some((wu as u32, hu as u32, out))
    }

    /// The pixels of a part (x, y, width, height from the top left corner); under 0: turned over.
    fn part(&self, src: [f64; 4]) -> Option<(u32, u32, Vec<u8>)> {
        let (w, h, px) = self.pixels()?;
        let (x0, x1) = (src[0].min(src[0] + src[2]).max(0.0).round() as u32, (src[0].max(src[0] + src[2]).round() as i64).clamp(0, i64::from(w)) as u32);
        let (y0, y1) = (src[1].min(src[1] + src[3]).max(0.0).round() as u32, (src[1].max(src[1] + src[3]).round() as i64).clamp(0, i64::from(h)) as u32);
        let (x0, x1, y0, y1) = if x1 <= x0 || y1 <= y0 { (0, w, 0, h) } else { (x0, x1, y0, y1) };
        let (fx, fy) = (src[2] < 0.0, src[3] < 0.0);
        if (x0, y0, x1, y1) == (0, 0, w, h) && !fx && !fy {
            return Some((w, h, px));
        }
        let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
        for y in 0..y1 - y0 {
            let sy = if fy { y1 - 1 - y } else { y0 + y };
            for x in 0..x1 - x0 {
                let sx = if fx { x1 - 1 - x } else { x0 + x };
                let k = ((sy * w + sx) * 4) as usize;
                out.extend_from_slice(&px[k..k + 4]);
            }
        }
        Some((x1 - x0, y1 - y0, out))
    }

    fn height(&self) -> f64 {
        if u32_at(self.head, 0) == Some(12) { i16_at(self.head, 6).map_or(0.0, f64::from) } else { i32_at(self.head, 8).map_or(0.0, f64::from) }.abs()
    }
}

/// How long the header of a packed bitmap is, with its masks and colours.
fn head_len(d: &[u8]) -> Option<usize> {
    let size = u32_at(d, 0)? as usize;
    if size == 12 {
        let bits = u16_at(d, 10)?;
        return Some(12 + if bits <= 8 { 3usize << bits } else { 0 });
    }
    if !(40..=200).contains(&size) {
        return None;
    }
    let (bits, comp, used) = (u16_at(d, 14)?, u32_at(d, 16)?, u32_at(d, 32)? as usize);
    let colors = if bits <= 8 { if used > 0 { used.min(256) } else { 1 << bits } } else { used.min(256) };
    Some(size + if size == 40 && comp == 3 { 12 } else { 0 } + colors * 4)
}

fn run_length(b: &[u8], four: bool, w: usize, h: usize, put: &mut dyn FnMut(usize, usize, usize)) {
    let (mut x, mut y, mut i) = (0usize, 0usize, 0usize);
    while let (Some(&n), Some(&v)) = (b.get(i), b.get(i + 1)) {
        i += 2;
        if n > 0 {
            for k in 0..usize::from(n) {
                let c = if four { if k % 2 == 0 { v >> 4 } else { v & 15 } } else { v };
                if x < w && y < h {
                    put(x, y, usize::from(c));
                }
                x += 1;
            }
            continue;
        }
        match v {
            0 => (x, y) = (0, y + 1),
            1 => return,
            2 => {
                let (Some(&dx), Some(&dy)) = (b.get(i), b.get(i + 1)) else { return };
                (x, y, i) = (x + usize::from(dx), y + usize::from(dy), i + 2);
            }
            n => {
                let n = usize::from(n);
                for k in 0..n {
                    let Some(&v) = b.get(i + if four { k / 2 } else { k }) else { return };
                    let c = if four { if k % 2 == 0 { v >> 4 } else { v & 15 } } else { v };
                    if x < w && y < h {
                        put(x, y, usize::from(c));
                    }
                    x += 1;
                }
                let len = if four { n.div_ceil(2) } else { n };
                i += len + len % 2;
            }
        }
        if y >= h {
            return;
        }
    }
}

fn words_of(b: &[u8], charset: i32) -> String {
    let cp = codepage::of_charset(charset).unwrap_or(1252);
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if codepage::is_lead(cp, b[i]) {
            if let Some(c) = b.get(i + 1).and_then(|t| codepage::decode2(cp, b[i], *t)) {
                out.push(c);
                i += 2;
                continue;
            }
        }
        out.push(codepage::decode(cp, b[i]).unwrap_or(b[i] as char));
        i += 1;
    }
    out
}

// ------------------------------------------------------------------ WMF

fn wmf(b: &[u8]) -> Option<Played> {
    let placeable = u32_at(b, 0) == Some(0x9AC6_CDD7);
    let start = if placeable { 22 } else { 0 };
    // The box of the picture in logical units: the first window that it sets, else the header's.
    let mut bounds: Option<[f64; 4]> = None;
    let mut size = None;
    if placeable {
        let f = |i: usize| i16_at(b, 6 + i * 2).map(f64::from);
        let (l, t, r, bt) = (f(0)?, f(1)?, f(2)?, f(3)?);
        let inch = f64::from(u16_at(b, 14)?.max(1));
        bounds = Some([l, t, r - l, bt - t]);
        size = Some(((r - l).abs() / inch * 72.0, (bt - t).abs() / inch * 72.0));
    }
    let records = || {
        let mut at = start + 18;
        std::iter::from_fn(move || {
            let (words, func) = (u32_at(b, at)? as usize, u16_at(b, at + 4)?);
            let len = words.checked_mul(2).filter(|n| *n >= 6)?;
            let rec = b.get(at..at + len).or_else(|| b.get(at..))?;
            at += len;
            (func != 0).then_some((func, rec))
        })
        .take(MAX_RECORDS)
    };
    let (mut org, mut ext) = (None, None);
    for (func, r) in records() {
        let two = || Some((f64::from(i16_at(r, 8)?), f64::from(i16_at(r, 6)?)));
        match func {
            0x020B if org.is_none() => org = two(),
            // A window of one by one is only a start; the real one comes before the drawing.
            0x020C if ext.is_none_or(|e: (f64, f64)| e.0.abs() <= 1.0 && e.1.abs() <= 1.0) => ext = two().filter(|e| e.0 != 0.0 && e.1 != 0.0),
            _ => {}
        }
        if org.is_some() && ext.is_some_and(|e| e.0.abs() > 1.0 || e.1.abs() > 1.0) {
            break;
        }
    }
    if let Some(e) = ext {
        let o = org.unwrap_or((0.0, 0.0));
        bounds = Some([o.0, o.1, e.0, e.1]);
    }
    let bounds = bounds.filter(|v| v[2] != 0.0 && v[3] != 0.0)?;
    let (w, h) = size.filter(|s: &(f64, f64)| s.0 > 0.0 && s.1 > 0.0 && s.0.max(s.1) >= 1.0).unwrap_or_else(|| {
        // Without a size of its own the picture is as wide as a page at most.
        let k = (480.0 / bounds[2].abs()).min(640.0 / bounds[3].abs());
        (bounds[2].abs() * k, bounds[3].abs() * k)
    });
    // The device has the size of the first window.
    let mut p = Player::new(Matrix([w / bounds[2].abs(), 0.0, 0.0, h / bounds[3].abs(), 0.0, 0.0]));
    p.thin = (w.max(h) / 800.0).clamp(0.1, 0.75);
    (p.s.map_mode, p.s.win_org, p.s.win_ext, p.s.view_ext) = (8, (bounds[0], bounds[1]), (bounds[2], bounds[3]), (bounds[2].abs(), bounds[3].abs()));
    for (func, r) in records() {
        p.wmf_record(func, r);
    }
    p.done(w, h)
}

impl Player {
    fn wmf_record(&mut self, func: u16, r: &[u8]) -> Option<()> {
        // The parameters are in turned order.
        let g = |i: usize| i16_at(r, 6 + i * 2).map(f64::from);
        let points = |at: usize, n: usize| -> Vec<(f64, f64)> { (0..n).map_while(|k| Some((g(at + k * 2)?, g(at + k * 2 + 1)?))).collect() };
        let long = |i: usize| u32_at(r, 6 + i * 2);
        match func {
            0x001E => self.save(),
            0x0127 => self.restore(g(0)? as i32),
            0x020B => self.s.win_org = (g(1)?, g(0)?),
            0x020C => self.s.win_ext = (g(1)?, g(0)?),
            0x020D => self.s.view_org = (g(1)?, g(0)?),
            0x020E => {
                // Files that scale by a device view: only its proportion to the window counts here, and most give the window alone.
            }
            0x020F => self.s.win_org = (self.s.win_org.0 + g(1)?, self.s.win_org.1 + g(0)?),
            0x0410 => {
                let (yd, yn, xd, xn) = (g(0)?, g(1)?, g(2)?, g(3)?);
                if xd != 0.0 && yd != 0.0 {
                    self.s.win_ext = (self.s.win_ext.0 * xn / xd, self.s.win_ext.1 * yn / yd);
                }
            }
            0x0102 => self.s.opaque = g(0)? == 2.0,
            0x0106 => self.s.winding = g(0)? == 2.0,
            0x012E => self.s.align = u32::from(u16_at(r, 6)?),
            0x0201 => self.s.back_color = rgb(long(0)?),
            0x0209 => self.s.text_color = rgb(long(0)?),
            0x02FA => {
                let (style, width, color) = (u32::from(u16_at(r, 6)?), g(1)?, long(3)?);
                self.add_object(Object::Pen { style, width: width.abs(), color: rgb(color), dash: Vec::new() });
            }
            0x02FC => {
                let (style, color, hatch) = (u32::from(u16_at(r, 6)?), long(1)?, u32::from(u16_at(r, 12)?));
                self.add_object(Object::Brush { style, color: rgb(color), hatch });
            }
            0x02FB => {
                let b = |i: usize| r.get(6 + i).copied();
                let charset = i32::from(b(13)?);
                let name = r.get(24..).unwrap_or(&[]);
                let name = &name[..name.iter().position(|c| *c == 0).unwrap_or(name.len()).min(32)];
                let f = Font { height: g(0)?, width: g(1)?, turn: g(2)?, bold: g(4)? >= 600.0, italic: b(10)? != 0, underline: b(11)? != 0, strike: b(12)? != 0, charset, name: words_of(name, charset) };
                self.add_object(Object::Font(f));
            }
            0x0142 | 0x01F9 => {
                // A pattern of pixels: its mean colour stands for it.
                let color = r.get(10..).and_then(Dib::packed).and_then(|d| d.pixels()).map_or(0xFF80_8080, |(_, _, px)| mean(&px));
                self.add_object(Object::Brush { style: 0, color, hatch: 0 });
            }
            0x00F7 | 0x06FF => self.add_object(Object::Other),
            0x012D => self.select(usize::from(u16_at(r, 6)?)),
            0x01F0 => {
                if let Some(o) = self.objects.get_mut(usize::from(u16_at(r, 6)?)) {
                    *o = None;
                }
            }
            0x0214 => self.s.at = (g(1)?, g(0)?),
            0x0213 => {
                let to = (g(1)?, g(0)?);
                let path = self.poly(&[self.s.at, to], false);
                self.shape(path, false, true);
                self.s.at = to;
            }
            0x0324 | 0x0325 => {
                let ps = points(1, usize::from(u16_at(r, 6)?));
                let path = self.poly(&ps, func == 0x0324);
                self.shape(path, func == 0x0324, true);
            }
            0x0538 => {
                let n = usize::from(u16_at(r, 6)?);
                let mut at = 1 + n;
                let mut path = Vec::new();
                for k in 0..n {
                    let count = usize::from(u16_at(r, 8 + k * 2)?);
                    path.extend(self.poly(&points(at, count), true));
                    at += count * 2;
                }
                self.shape(path, true, true);
            }
            0x041B => {
                let path = self.rect_path(g(3)?, g(2)?, g(1)?, g(0)?);
                self.shape(path, true, true);
            }
            0x0418 => {
                let path = self.arc([g(3)?, g(2)?, g(1)?, g(0)?], 0.0, std::f64::consts::TAU, 1);
                self.shape(path, true, true);
            }
            0x061C => {
                let path = self.round_rect([g(5)?, g(4)?, g(3)?, g(2)?], g(1)?, g(0)?);
                self.shape(path, true, true);
            }
            0x0817 | 0x081A | 0x0830 => {
                let kind = match func { 0x0817 => 0, 0x081A => 2, _ => 1 };
                self.arc_between([g(7)?, g(6)?, g(5)?, g(4)?], (g(3)?, g(2)?), (g(1)?, g(0)?), kind);
            }
            0x0416 => {
                let path = self.rect_path(g(3)?, g(2)?, g(1)?, g(0)?);
                self.clip(Op::Clip { path, even_odd: false });
            }
            0x012C if u16_at(r, 6) == Some(0) => self.unclip(),
            0x0521 => {
                let n = usize::from(u16_at(r, 6)?);
                let at = 1 + n.div_ceil(2);
                let text = words_of(r.get(8..8 + n)?, self.s.font.charset);
                self.text(text, (g(at + 1)?, g(at)?), Vec::new(), None);
            }
            0x0A32 => {
                let (y, x, n, options) = (g(0)?, g(1)?, usize::from(u16_at(r, 10)?), u32::from(u16_at(r, 12)?));
                let boxed = if options & 6 != 0 { Some(([g(4)?, g(5)?, g(6)?, g(7)?], options)) } else { None };
                let at = if options & 6 != 0 { 22 } else { 14 };
                let raw = r.get(at..at + n)?;
                let dx = at + n + n % 2;
                let steps: Vec<f64> = (0..n).map_while(|k| i16_at(r, dx + k * 2).map(f64::from)).collect();
                let text = words_of(raw, self.s.font.charset);
                // A letter of two bytes has the steps of both.
                let steps = if steps.len() == n && text.chars().count() == n { steps } else { Vec::new() };
                self.text(text, (x, y), steps, boxed);
            }
            0x061D => self.pattern([g(5)?, g(4)?, g(3)?, g(2)?], long(0)?),
            0x0F43 => {
                let d = Dib::packed(r.get(28..)?)?;
                let src = [g(6)?, d.height() - g(5)? - g(3)?, g(4)?, g(3)?];
                self.bitmap(&d, src, [g(10)?, g(9)?, g(8)?, g(7)?], long(0)?);
            }
            0x0B41 => {
                let d = Dib::packed(r.get(26..)?)?;
                self.bitmap(&d, [g(5)?, g(4)?, g(3)?, g(2)?], [g(9)?, g(8)?, g(7)?, g(6)?], long(0)?);
            }
            0x0940 => {
                let d = Dib::packed(r.get(22..)?)?;
                self.bitmap(&d, [g(3)?, g(2)?, g(5)?, g(4)?], [g(7)?, g(6)?, g(5)?, g(4)?], long(0)?);
            }
            0x0D33 => {
                let d = Dib::packed(r.get(24..)?)?;
                self.bitmap(&d, [g(4)?, g(3)?, g(6)?, g(5)?], [g(8)?, g(7)?, g(6)?, g(5)?], 0x00CC_0020);
            }
            _ => {}
        }
        Some(())
    }
}

fn mean(px: &[u8]) -> u32 {
    let n = (px.len() / 4).max(1) as u64;
    let sum = |k: usize| px.iter().skip(k).step_by(4).map(|v| u64::from(*v)).sum::<u64>() / n;
    0xFF00_0000 | (sum(0) as u32) << 16 | (sum(1) as u32) << 8 | sum(2) as u32
}

// ------------------------------------------------------------------ EMF

fn emf(b: &[u8]) -> Option<Played> {
    let f = |i: usize| i32_at(b, i).map(f64::from);
    let mm = 72.0 / 25.4;
    let frame = [f(24)? / 100.0, f(28)? / 100.0, f(32)? / 100.0, f(36)? / 100.0];
    let (dev, milli) = ((f(72)?.max(1.0), f(76)?.max(1.0)), (f(80)?.max(1.0), f(84)?.max(1.0)));
    let (mut w, mut h) = ((frame[2] - frame[0]).abs() * mm, (frame[3] - frame[1]).abs() * mm);
    let (kx, ky) = (milli.0 / dev.0 * mm, milli.1 / dev.1 * mm);
    let mut org = (frame[0] * mm, frame[1] * mm);
    if w < 0.01 || h < 0.01 {
        // No frame: the box of what is drawn, in pixels.
        (w, h) = ((f(16)? - f(8)?).abs().max(1.0) * kx, (f(20)? - f(12)?).abs().max(1.0) * ky);
        org = (f(8)? * kx, f(12)? * ky);
    }
    let mut p = Player::new(Matrix([kx, 0.0, 0.0, ky, -org.0, -org.1]));
    p.thin = (w.max(h) / 800.0).clamp(0.1, 0.75);
    let mut at = u32_at(b, 4)? as usize;
    for _ in 0..MAX_RECORDS {
        let (Some(kind), Some(size)) = (u32_at(b, at), u32_at(b, at + 4)) else { break };
        let size = size as usize;
        if size < 8 || kind == 14 {
            break;
        }
        let Some(rec) = b.get(at..at + size).or_else(|| b.get(at..)) else { break };
        p.emf_record(kind, rec, (dev, milli));
        at += size;
    }
    p.done(w, h)
}

impl Player {
    fn emf_record(&mut self, kind: u32, r: &[u8], (dev, milli): ((f64, f64), (f64, f64))) -> Option<()> {
        let i = |k: usize| i32_at(r, 8 + k * 4).map(f64::from);
        let u = |k: usize| u32_at(r, 8 + k * 4);
        let long = |at: usize, n: usize| -> Vec<(f64, f64)> { (0..n.min(r.len() / 8)).map_while(|k| Some((f64::from(i32_at(r, at + k * 8)?), f64::from(i32_at(r, at + k * 8 + 4)?)))).collect() };
        let short = |at: usize, n: usize| -> Vec<(f64, f64)> { (0..n.min(r.len() / 4)).map_while(|k| Some((f64::from(i16_at(r, at + k * 4)?), f64::from(i16_at(r, at + k * 4 + 2)?)))).collect() };
        // The points of a record with bounds and a count, in either size.
        let points = |small: bool| -> Option<Vec<(f64, f64)>> {
            let n = u(4)? as usize;
            Some(if small { short(28, n) } else { long(28, n) })
        };
        let matrix = |at: usize| -> Option<Matrix> {
            let mut m = [0.0; 6];
            for (k, v) in m.iter_mut().enumerate() {
                *v = f64::from(f32_at(r, at + k * 4)?);
            }
            Some(Matrix(m))
        };
        match kind {
            9 => self.s.win_ext = (i(0)?, i(1)?),
            10 => self.s.win_org = (i(0)?, i(1)?),
            11 => self.s.view_ext = (i(0)?, i(1)?),
            12 => self.s.view_org = (i(0)?, i(1)?),
            17 => {
                self.s.map_mode = u(0)?;
                // The modes with a fixed unit: tenths and hundredths of a millimetre, hundredths and thousandths of an inch, twips.
                let unit = match u(0)? { 2 => 0.1, 3 => 0.01, 4 => 0.254, 5 => 0.0254, 6 => 25.4 / 1440.0, _ => 0.0 };
                if unit > 0.0 {
                    self.s.win_ext = (1.0, 1.0);
                    self.s.view_ext = (unit * dev.0 / milli.0, -unit * dev.1 / milli.1);
                }
            }
            31 | 32 => {
                let (xn, xd, yn, yd) = (i(0)?, i(1)?, i(2)?, i(3)?);
                if xd != 0.0 && yd != 0.0 {
                    let e = if kind == 31 { &mut self.s.view_ext } else { &mut self.s.win_ext };
                    *e = (e.0 * xn / xd, e.1 * yn / yd);
                }
            }
            18 => self.s.opaque = u(0)? == 2,
            19 => self.s.winding = u(0)? == 2,
            22 => self.s.align = u(0)?,
            24 => self.s.text_color = rgb(u(0)?),
            25 => self.s.back_color = rgb(u(0)?),
            33 => self.save(),
            34 => self.restore(i32_at(r, 8)?),
            35 => self.s.world = matrix(8)?,
            36 => {
                let mode = u32_at(r, 32)?;
                self.s.world = match mode {
                    1 => ONE,
                    2 => matrix(8)?.then(self.s.world),
                    3 => self.s.world.then(matrix(8)?),
                    _ => matrix(8)?,
                };
            }
            37 => {
                let o = u(0)?;
                if o & 0x8000_0000 != 0 { self.use_object(stock(o & 0x7FFF_FFFF)) } else { self.select(o as usize) }
            }
            38 => {
                let (n, style, width, color) = (u(0)?, u(1)?, i(2)?, u(4)?);
                self.put_object(n as usize, Object::Pen { style, width: width.abs(), color: rgb(color), dash: Vec::new() });
            }
            95 => {
                // ExtCreatePen: index, bitmap offsets, then the pen.
                let (n, style, width, brush, color, dashes) = (u(0)?, u(5)?, u(6)?, u(7)?, u(8)?, u(10)?);
                let dash = (0..dashes.min(32) as usize).map_while(|k| u(11 + k).map(f64::from)).collect();
                self.put_object(n as usize, if brush == 1 { no_pen() } else { Object::Pen { style, width: f64::from(width), color: rgb(color), dash } });
            }
            39 => self.put_object(u(0)? as usize, Object::Brush { style: u(1)?, color: rgb(u(2)?), hatch: u(3)? }),
            93 | 94 => {
                let (o, n, ob, nb) = (u(2)? as usize, u(3)? as usize, u(4)? as usize, u(5)? as usize);
                let color = r.get(o..o.checked_add(n)?).zip(r.get(ob..ob.checked_add(nb)?)).and_then(|(head, bits)| Dib { head, bits }.pixels()).map_or(0xFF80_8080, |(_, _, px)| mean(&px));
                self.put_object(u(0)? as usize, Object::Brush { style: 0, color, hatch: 0 });
            }
            82 => {
                let b = |k: usize| r.get(12 + k).copied();
                let name: Vec<u16> = (0..32).map_while(|k| u16_at(r, 12 + 28 + k * 2)).take_while(|c| *c != 0).collect();
                let f = Font {
                    height: i(1)?,
                    width: i(2)?,
                    turn: i(3)?,
                    bold: i(5)? >= 600.0,
                    italic: b(20)? != 0,
                    underline: b(21)? != 0,
                    strike: b(22)? != 0,
                    charset: i32::from(b(23)?),
                    name: String::from_utf16_lossy(&name),
                };
                self.put_object(u(0)? as usize, Object::Font(f));
            }
            40 => {
                if let Some(o) = self.objects.get_mut(u(0)? as usize) {
                    *o = None;
                }
            }
            27 => {
                self.s.at = (i(0)?, i(1)?);
                if self.in_path {
                    let (x, y) = self.pt(self.s.at);
                    self.path.push(PathCmd::Move(x, y));
                }
            }
            54 => {
                let to = (i(0)?, i(1)?);
                let mut path = self.poly(&[self.s.at, to], false);
                if self.in_path {
                    path.remove(0);
                    self.path.extend(path);
                } else {
                    self.shape(path, false, true);
                }
                self.s.at = to;
            }
            // Curves, polygons and lines, with long points and with short ones.
            2 | 85 => {
                let path = self.bezier(None, &points(kind == 85)?);
                self.shape(path, false, true);
            }
            3 | 86 => {
                let path = self.poly(&points(kind == 86)?, true);
                self.shape(path, true, true);
            }
            4 | 87 => {
                let path = self.poly(&points(kind == 87)?, false);
                self.shape(path, false, true);
            }
            5 | 88 => {
                let ps = points(kind == 88)?;
                let path = self.bezier(Some(self.s.at), &ps);
                if self.in_path { self.path.extend(path) } else { self.shape(path, false, true) }
                self.s.at = *ps.last()?;
            }
            6 | 89 => {
                let mut ps = points(kind == 89)?;
                let last = *ps.last()?;
                ps.insert(0, self.s.at);
                let mut path = self.poly(&ps, false);
                if self.in_path {
                    path.remove(0);
                    self.path.extend(path);
                } else {
                    self.shape(path, false, true);
                }
                self.s.at = last;
            }
            7 | 8 | 90 | 91 => {
                let (groups, total, small, area) = (u(4)? as usize, u(5)? as usize, kind >= 90, matches!(kind, 8 | 91));
                let from = 32usize.checked_add(groups.checked_mul(4)?)?;
                let all = if small { short(from, total) } else { long(from, total) };
                let (mut path, mut at) = (Vec::new(), 0usize);
                for k in 0..groups.min(r.len() / 4) {
                    let n = u32_at(r, 32 + k * 4)? as usize;
                    let Some(part) = all.get(at..at.checked_add(n)?) else { break };
                    path.extend(self.poly(part, area));
                    at += n;
                }
                self.shape(path, area, true);
            }
            56 | 92 => {
                // PolyDraw: points with a kind for each.
                let ps = points(kind == 92)?;
                let types = r.get(28 + u(4)? as usize * if kind == 92 { 4 } else { 8 }..)?;
                let (mut path, mut k) = (Vec::new(), 0);
                while let (Some(p), Some(t)) = (ps.get(k), types.get(k)) {
                    let (x, y) = self.pt(*p);
                    match t & 6 {
                        6 => path.push(PathCmd::Move(x, y)),
                        2 => path.push(PathCmd::Line(x, y)),
                        4 => {
                            let (Some(b), Some(e)) = (ps.get(k + 1), ps.get(k + 2)) else { break };
                            let (b, e) = (self.pt(*b), self.pt(*e));
                            path.push(PathCmd::Cubic(x, y, b.0, b.1, e.0, e.1));
                            k += 2;
                        }
                        _ => {}
                    }
                    if types.get(k).is_some_and(|t| t & 1 != 0) {
                        path.push(PathCmd::Close);
                    }
                    k += 1;
                }
                self.shape(path, false, true);
            }
            42 => {
                let path = self.arc([i(0)?, i(1)?, i(2)?, i(3)?], 0.0, std::f64::consts::TAU, 1);
                self.shape(path, true, true);
            }
            43 => {
                let path = self.rect_path(i(0)?, i(1)?, i(2)?, i(3)?);
                self.shape(path, true, true);
            }
            44 => {
                let path = self.round_rect([i(0)?, i(1)?, i(2)?, i(3)?], i(4)?, i(5)?);
                self.shape(path, true, true);
            }
            45..=47 | 55 => self.arc_between([i(0)?, i(1)?, i(2)?, i(3)?], (i(4)?, i(5)?), (i(6)?, i(7)?), match kind { 46 => 1, 47 => 2, _ => 0 }),
            59 => {
                self.in_path = true;
                self.path.clear();
            }
            60 => self.in_path = false,
            61 => self.path.push(PathCmd::Close),
            68 => {
                self.in_path = false;
                self.path.clear();
            }
            62..=64 => {
                self.in_path = false;
                let path = std::mem::take(&mut self.path);
                self.shape(path, kind != 64, kind != 62);
            }
            67 => {
                self.in_path = false;
                let path = std::mem::take(&mut self.path);
                // 5: in place of the clip that there is.
                if u(0)? == 5 {
                    self.unclip();
                }
                if path.len() > 1 {
                    self.clip(Op::Clip { path, even_odd: !self.s.winding });
                }
            }
            30 => {
                let path = self.rect_path(i(0)?, i(1)?, i(2)?, i(3)?);
                self.clip(Op::Clip { path, even_odd: false });
            }
            75 => {
                let (n, mode) = (u(0)? as usize, u(1)?);
                if mode == 5 {
                    self.unclip();
                }
                if n >= 32 && matches!(mode, 1 | 5) {
                    // A region is a list of boxes in device units.
                    let count = u32_at(r, 16 + 8)? as usize;
                    let mut path = Vec::new();
                    for k in 0..count.min(5_000) {
                        let v = |j: usize| i32_at(r, 16 + 32 + k * 16 + j * 4).map(f64::from);
                        let (Some(l), Some(t), Some(rt), Some(b)) = (v(0), v(1), v(2), v(3)) else { break };
                        for (j, q) in [(l, t), (rt, t), (rt, b), (l, b)].into_iter().enumerate() {
                            let (x, y) = self.device.at(q.0, q.1);
                            path.push(if j == 0 { PathCmd::Move(x as f32, y as f32) } else { PathCmd::Line(x as f32, y as f32) });
                        }
                        path.push(PathCmd::Close);
                    }
                    if !path.is_empty() {
                        self.clip(Op::Clip { path, even_odd: false });
                    }
                }
            }
            83 | 84 => {
                let o = 36;
                let (x, y) = (f64::from(i32_at(r, o)?), f64::from(i32_at(r, o + 4)?));
                let (n, at, options, dx) = (u32_at(r, o + 8)? as usize, u32_at(r, o + 12)? as usize, u32_at(r, o + 16)?, u32_at(r, o + 36)? as usize);
                let b = |k: usize| i32_at(r, o + 20 + k * 4).map(f64::from);
                let boxed = if options & 6 != 0 { Some(([b(0)?, b(1)?, b(2)?, b(3)?], options)) } else { None };
                // Numbers of letters in the font (ETO_GLYPH_INDEX) say nothing without the font.
                if options & 0x10 != 0 || n > r.len() {
                    return None;
                }
                let (text, count) = if kind == 84 {
                    let l: Vec<u16> = (0..n).map_while(|k| u16_at(r, at + k * 2)).collect();
                    (String::from_utf16_lossy(&l), l.len())
                } else {
                    (words_of(r.get(at..at.checked_add(n)?)?, self.s.font.charset), n)
                };
                let pair = if options & 0x2000 != 0 { 8 } else { 4 };
                let steps: Vec<f64> = if dx > 0 && text.chars().count() == count { (0..n).map_while(|k| i32_at(r, dx + k * pair).map(f64::from)).collect() } else { Vec::new() };
                let steps = if steps.len() == n && steps.iter().any(|s| *s != 0.0) { steps } else { Vec::new() };
                self.text(text, (x, y), steps, boxed);
            }
            76 | 77 | 114 | 116 => {
                // Bounds, the box to fill, the operation, the corner of the source, its transform, the offsets of the bitmap.
                let d = [i(4)?, i(5)?, i(6)?, i(7)?];
                let rop = u(8)?;
                let (o, n, ob, nb) = (u(19)? as usize, u(20)? as usize, u(21)? as usize, u(22)? as usize);
                if n == 0 || nb == 0 {
                    if kind < 100 {
                        self.pattern(d, rop);
                    }
                    return None;
                }
                let dib = Dib { head: r.get(o..o.checked_add(n)?)?, bits: r.get(ob..ob.checked_add(nb)?)? };
                let (sw, sh) = if kind == 76 { (d[2], d[3]) } else { (i(23)?, i(24)?) };
                self.bitmap(&dib, [i(9)?, i(10)?, sw, sh], d, if kind > 100 { 0x00CC_0020 } else { rop });
            }
            80 | 81 => {
                let (o, n, ob, nb) = (u(10)? as usize, u(11)? as usize, u(12)? as usize, u(13)? as usize);
                let dib = Dib { head: r.get(o..o.checked_add(n)?)?, bits: r.get(ob..ob.checked_add(nb)?)? };
                let (sx, sy, sw, sh) = (i(6)?, i(7)?, i(8)?, i(9)?);
                let (dw, dh, rop) = if kind == 81 { (i(16)?, i(17)?, u(15)?) } else { (sw, sh, 0x00CC_0020) };
                // The source counts from the bottom of the bitmap.
                self.bitmap(&dib, [sx, dib.height() - sy - sh, sw, sh], [i(4)?, i(5)?, dw, dh], rop);
            }
            118 => {
                // GradientFill: corners with colours, then boxes of two corners.
                let (nv, ng, mode) = (u(4)? as usize, u(5)? as usize, u(6)?);
                if mode > 1 || nv > r.len() / 16 {
                    return None;
                }
                let corner = |k: usize| -> Option<((f64, f64), u32)> {
                    let at = 36 + k * 16;
                    let c = |j: usize| u16_at(r, at + 8 + j * 2).map(|v| u32::from(v >> 8));
                    Some(((f64::from(i32_at(r, at)?), f64::from(i32_at(r, at + 4)?)), 0xFF00_0000 | c(0)? << 16 | c(1)? << 8 | c(2)?))
                };
                for k in 0..ng.min(100_000) {
                    let at = 36 + nv * 16 + k * 8;
                    let ((a, ca), (b, cb)) = (corner(u32_at(r, at)? as usize)?, corner(u32_at(r, at + 4)? as usize)?);
                    let path = self.rect_path(a.0, a.1, b.0, b.1);
                    let to = self.pt(if mode == 0 { (b.0, a.1) } else { (a.0, b.1) });
                    self.push(Op::Shape { path, even_odd: false, fill: Some(Fill::Linear { from: self.pt(a), to, a: ca, b: cb }), line: None });
                }
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(func: u16, words: &[i16]) -> Vec<u8> {
        let mut r = ((words.len() + 3) as u32).to_le_bytes().to_vec();
        r.extend(func.to_le_bytes());
        words.iter().for_each(|w| r.extend(w.to_le_bytes()));
        r
    }

    /// A placeable WMF of 1 x 1 inch with 1000 units to the inch.
    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut b = 0x9AC6_CDD7u32.to_le_bytes().to_vec();
        for v in [0i16, 0, 0, 1000, 1000, 1000, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for v in [1u16, 9, 0x300, 0, 0, 0, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        records.iter().for_each(|r| b.extend(r));
        b.extend(rec(0, &[]));
        b
    }

    #[test]
    fn a_wmf_draws_its_shapes_with_the_pen_and_the_brush_that_are_selected() {
        let b = file(&[
            rec(0x020B, &[0, 0]),
            rec(0x020C, &[1000, 1000]),
            rec(0x02FC, &[0, 0x00FF, 0, 0]),
            rec(0x02FA, &[5, 0, 0, 0, 0]),
            rec(0x012D, &[0]),
            rec(0x012D, &[1]),
            rec(0x0324, &[3, 0, 0, 500, 0, 500, 1000]),
        ]);
        let p = play(&b).unwrap();
        assert_eq!((p.w, p.h), (72.0, 72.0));
        let [Op::Shape { path, fill, line, .. }] = &p.ops[..] else { panic!("{:?}", p.ops) };
        assert_eq!((fill, line), (&Some(Fill::Solid(0xFFFF_0000)), &None));
        assert_eq!(path[..], [PathCmd::Move(0.0, 0.0), PathCmd::Line(36.0, 0.0), PathCmd::Line(36.0, 72.0), PathCmd::Close]);
    }

    #[test]
    fn text_has_the_size_and_the_place_of_the_file() {
        let mut font = vec![-200i16, 0, 0, 0, 700];
        font.extend([0, 0, 0, 0, i16::from_le_bytes(*b"Ar"), i16::from_le_bytes(*b"ia"), i16::from_le_bytes(*b"l\0")]);
        let b = file(&[rec(0x020C, &[1000, 1000]), rec(0x02FB, &font), rec(0x012D, &[0]), rec(0x012E, &[24]), rec(0x0521, &[2, i16::from_le_bytes(*b"Hi"), 500, 250])]);
        let p = play(&b).unwrap();
        let [Op::Text(w)] = &p.ops[..] else { panic!("{:?}", p.ops) };
        assert_eq!((w.text.as_str(), w.font.as_str(), w.bold, w.hold), ("Hi", "Arial", true, 0));
        assert!((w.size - 14.4).abs() < 0.01 && (w.x - 18.0).abs() < 0.01 && (w.y - 36.0).abs() < 0.01, "{w:?}");
    }

    #[test]
    fn damaged_files_end_without_a_picture_or_with_a_part() {
        let whole = file(&[rec(0x020C, &[1000, 1000]), rec(0x041B, &[10, 10, 500, 500]), rec(0x0538, &[2, 3, 3000, 1, 1, 2, 2, 3, 3])]);
        for n in 0..whole.len() {
            let _ = play(&whole[..n]);
            let mut bad = whole.clone();
            bad[n] = bad[n].wrapping_add(127);
            let _ = play(&bad);
        }
        assert!(play(b"").is_none());
        assert!(play(b"\x01\0\x09\0").is_none());
    }
}
