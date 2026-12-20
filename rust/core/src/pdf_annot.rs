//! Real, editable PDF annotations (ink, lines, shapes, text boxes, callouts, stamps) that other readers show, list and edit, plus the
//! display list the app draws itself (Android's page renderer leaves annotations out), erasing, deleting and flattening.
//!
//! Coordinates are on the page as displayed: 0..1, origin top left, after the crop box and /Rotate. Appearance streams are drawn
//! upright as displayed and turned into page space with their /Matrix, so they also read upright on rotated pages.

use crate::pdf::{deref, f2, flat_page, literal, load, number, overlay_doc, rgba_xobject, save, text_string, Overlay, PageView};
use crate::pdf_edit::{pdf_date, pdf_text};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnnotKind {
    #[default]
    Ink,
    Line,
    Square,
    Circle,
    FreeText,
    Callout,
    Stamp,
}

/// An annotation to add. See the module docs for coordinates; colours are 0xRRGGBB, widths and font size in points.
#[derive(Debug, Clone)]
pub struct NewAnnot {
    pub kind: AnnotKind,
    /// Flat x,y pairs. Ink: all strokes concatenated; Line: the two ends; Callout: the point the arrow points at.
    pub points: Vec<f32>,
    /// Ink: points per stroke (empty = one stroke).
    pub stroke_lens: Vec<u32>,
    /// Ink: width per point (pen pressure), empty = constant `width`.
    pub widths: Vec<f32>,
    /// Square, Circle, FreeText, Callout box, Stamp: left, top, right, bottom.
    pub rect: (f32, f32, f32, f32),
    pub width: f32,
    pub rgb: u32,
    pub fill: Option<u32>,
    pub opacity: f32,
    pub text: String,
    pub font_size: f32,
    /// 0 left, 1 centre, 2 right.
    pub align: u8,
    pub arrow_start: bool,
    pub arrow_end: bool,
    /// Stamp name ("Approved", "Draft", ... or custom text).
    pub label: String,
    /// Stamp picture: straight RGBA, width, height.
    pub picture: Option<(Vec<u8>, u32, u32)>,
    /// Highlighter ink: multiply blend.
    pub multiply: bool,
}

impl Default for NewAnnot {
    fn default() -> Self {
        Self { kind: AnnotKind::Ink, points: vec![], stroke_lens: vec![], widths: vec![], rect: (0.0, 0.0, 0.0, 0.0), width: 1.0, rgb: 0, fill: None, opacity: 1.0, text: String::new(), font_size: 12.0, align: 0, arrow_start: false, arrow_end: false, label: String::new(), picture: None, multiply: false }
    }
}

/// An annotation as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnotInfo {
    pub page: usize,
    /// Position in that page's /Annots.
    pub index: usize,
    pub id: String,
    /// The subtype; "FreeTextCallout" for callouts.
    pub kind: String,
    /// Displayed 0..1 (l, t, r, b).
    pub rect: (f32, f32, f32, f32),
    pub rgb: u32,
    pub opacity: f32,
    pub contents: String,
    pub author: String,
    pub modified: String,
    pub label: String,
}

/// One annotation for the app to draw. Points are displayed 0..1; `stroke_width`, `widths` and `font_size` are fractions of the shown
/// page width. Kinds: ink, line (also PolyLine, with every vertex), rect, ellipse, text, callout (`points` = the leader line from its
/// tip), stamp, polygon, note.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    pub index: usize,
    pub kind: String,
    pub points: Vec<f32>,
    pub stroke_lens: Vec<u32>,
    pub widths: Vec<f32>,
    pub stroke_width: f32,
    pub rgb: u32,
    /// -1: none.
    pub fill: i64,
    pub opacity: f32,
    pub text: String,
    pub font_size: f32,
    pub arrow_start: bool,
    pub arrow_end: bool,
    pub has_picture: bool,
    pub rect: (f32, f32, f32, f32),
}

const MAX_NUMS: usize = 200_000;
const MAX_ANNOTS: usize = 20_000;
const K: f32 = 0.5523;
const STAMPS: [&str; 10] = ["Approved", "NotApproved", "Confidential", "Draft", "Final", "ForComment", "Expired", "Sold", "TopSecret", "Void"];

// Helvetica and Helvetica-Bold advance widths (1/1000 em) for ' '..='~'.
const HELV: [u16; 95] = [278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584];
const HELVB: [u16; 95] = [278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584];

pub(crate) fn text_w(s: &str, bold: bool) -> f32 {
    let t = if bold { &HELVB } else { &HELV };
    s.chars().map(|c| t.get((c as usize).wrapping_sub(32)).copied().unwrap_or(556) as f32).sum::<f32>() / 1000.0
}

/// What Helvetica (WinAnsi) can show; anything else becomes `?`.
fn lossy(s: &str) -> String {
    s.chars().filter(|c| *c != '\r').map(|c| if c == '\n' || (32..127).contains(&(c as u32)) || (160..=255).contains(&(c as u32)) { c } else { '?' }).collect()
}

fn rgbf(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

fn col(c: u32, op: &str) -> String {
    let [r, g, b] = rgbf(c);
    format!("{} {} {} {op} ", f2(r), f2(g), f2(b))
}

fn col_obj(c: u32) -> Object {
    Object::Array(rgbf(c).iter().map(|v| real(*v)).collect())
}

fn to_rgb(c: &[f32]) -> Option<u32> {
    let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    let [r, g, b] = match c.len() {
        1 => [c[0]; 3],
        3 => [c[0], c[1], c[2]],
        4 => [(1.0 - c[0]) * (1.0 - c[3]), (1.0 - c[1]) * (1.0 - c[3]), (1.0 - c[2]) * (1.0 - c[3])],
        _ => return None,
    };
    Some(f(r) << 16 | f(g) << 8 | f(b))
}

fn unique_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    format!("voffice-{t:x}-{:x}", N.fetch_add(1, Ordering::Relaxed))
}

/// The page as displayed, in points: x right and y up as shown, origin at the shown bottom left.
#[derive(Clone, Copy)]
struct Frame {
    o: (f32, f32),
    r: (f32, f32),
    u: (f32, f32),
    sw: f32,
    sh: f32,
}

impl Frame {
    fn of(doc: &Document, page: &Dictionary) -> Self {
        let v = PageView::of(doc, page);
        let (sw, sh) = v.shown_size();
        let (r, u) = v.axes();
        Frame { o: v.at(0.0, 1.0), r, u, sw: sw.max(1.0), sh: sh.max(1.0) }
    }
    /// Displayed fraction to shown points.
    fn pt(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.sw, (1.0 - y) * self.sh)
    }
    fn page(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.o.0 + x * self.r.0 + y * self.u.0, self.o.1 + x * self.r.1 + y * self.u.1)
    }
    /// Page space to displayed fraction.
    fn frac(&self, px: f32, py: f32) -> (f32, f32) {
        let (dx, dy) = (px - self.o.0, py - self.o.1);
        ((dx * self.r.0 + dy * self.r.1) / self.sw, 1.0 - (dx * self.u.0 + dy * self.u.1) / self.sh)
    }
    fn matrix(&self) -> Object {
        Object::Array([self.r.0, self.r.1, self.u.0, self.u.1, self.o.0, self.o.1].iter().map(|v| real(*v)).collect())
    }
    /// A box in shown points as a page-space rectangle (x0, y0, x1, y1).
    fn page_box(&self, b: [f32; 4]) -> [f32; 4] {
        let c = [self.page((b[0], b[1])), self.page((b[2], b[1])), self.page((b[0], b[3])), self.page((b[2], b[3]))];
        c.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, p| [a[0].min(p.0), a[1].min(p.1), a[2].max(p.0), a[3].max(p.1)])
    }
    /// A page-space rectangle as displayed (l, t, r, b).
    fn shown_rect(&self, r: [f32; 4]) -> (f32, f32, f32, f32) {
        let c = [self.frac(r[0], r[1]), self.frac(r[2], r[1]), self.frac(r[0], r[3]), self.frac(r[2], r[3])];
        let (mut l, mut t, mut rr, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in c {
            (l, t, rr, b) = (l.min(x), t.min(y), rr.max(x), b.max(y));
        }
        (l, t, rr, b)
    }
}

fn real(v: f32) -> Object {
    Object::Real((v as f64 * 1000.0).round() / 1000.0)
}

fn arr(v: &[f32]) -> Object {
    Object::Array(v.iter().map(|x| real(*x)).collect())
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> String {
    let p = |x: f32, y: f32| format!("{} {} ", f2(x), f2(y));
    let (kx, ky) = (K * rx, K * ry);
    format!(
        "{}m {}{}{}c {}{}{}c {}{}{}c {}{}{}c h ",
        p(cx + rx, cy),
        p(cx + rx, cy + ky), p(cx + kx, cy + ry), p(cx, cy + ry),
        p(cx - kx, cy + ry), p(cx - rx, cy + ky), p(cx - rx, cy),
        p(cx - rx, cy - ky), p(cx - kx, cy - ry), p(cx, cy - ry),
        p(cx + kx, cy - ry), p(cx + rx, cy - ky), p(cx + rx, cy)
    )
}

fn rounded(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> String {
    let p = |x: f32, y: f32| format!("{} {} ", f2(x), f2(y));
    let k = r - K * r;
    format!(
        "{}m {}l {}{}{}c {}l {}{}{}c {}l {}{}{}c {}l {}{}{}c h ",
        p(x0 + r, y0), p(x1 - r, y0), p(x1 - k, y0), p(x1, y0 + k), p(x1, y0 + r), p(x1, y1 - r), p(x1, y1 - k), p(x1 - k, y1), p(x1 - r, y1),
        p(x0 + r, y1), p(x0 + k, y1), p(x0, y1 - k), p(x0, y1 - r), p(x0, y0 + r), p(x0, y0 + k), p(x0 + k, y0), p(x0 + r, y0)
    )
}

/// An open arrow head at `tip`, pointing away from `from`.
fn arrow(tip: (f32, f32), from: (f32, f32), len: f32) -> String {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let n = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (dx, dy) = (dx / n, dy / n);
    let (c, s) = (0.866f32, 0.5f32);
    let w = |s: f32| (tip.0 - len * (dx * c - dy * s), tip.1 - len * (dx * s + dy * c));
    let (a, b) = (w(s), w(-s));
    format!("{} {} m {} {} l {} {} l S ", f2(a.0), f2(a.1), f2(tip.0), f2(tip.1), f2(b.0), f2(b.1))
}

fn wrap(text: &str, size: f32, maxw: f32) -> Vec<String> {
    let fits = |s: &str| text_w(s, false) * size <= maxw;
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if fits(&cand) {
                line = cand;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            line = word.to_string();
            while !fits(&line) && line.chars().count() > 1 && out.len() < 500 {
                let cut = (1..line.chars().count()).rev().find(|&n| fits(&line.chars().take(n).collect::<String>())).unwrap_or(1);
                out.push(line.chars().take(cut).collect());
                line = line.chars().skip(cut).collect();
            }
        }
        out.push(line);
        if out.len() >= 500 {
            break;
        }
    }
    out
}

/// Drawing ops for text lines in a box (shown points), clipped to it.
fn text_ops(b: [f32; 4], pad: f32, text: &str, size: f32, align: u8, rgb: u32) -> String {
    let (x0, y0, x1, y1) = (b[0] + pad, b[1] + pad, b[2] - pad, b[3] - pad);
    let mut o = format!("q {} {} {} {} re W n BT /Helv {} Tf {}", f2(b[0]), f2(b[1]), f2(b[2] - b[0]), f2(b[3] - b[1]), f2(size), col(rgb, "rg"));
    let mut y = y1 - size * 0.9;
    for line in wrap(text, size, (x1 - x0).max(size)) {
        if y < y0 - size {
            break;
        }
        let w = text_w(&line, false) * size;
        let x = match align {
            1 => (x0 + x1 - w) / 2.0,
            2 => x1 - w,
            _ => x0,
        };
        o += &format!("1 0 0 1 {} {} Tm (", f2(x), f2(y));
        o += &String::from_utf8_lossy(&literal(&line));
        o += ") Tj ";
        y -= size * 1.17;
    }
    o + "ET Q "
}

fn stamp_text(label: &str) -> String {
    let t = if STAMPS.contains(&label) {
        label.chars().enumerate().flat_map(|(i, c)| if i > 0 && c.is_ascii_uppercase() { vec![' ', c] } else { vec![c] }).collect()
    } else {
        label.to_string()
    };
    lossy(&t).replace('\n', " ").to_uppercase()
}

fn gstate(opacity: f32, multiply: bool) -> Dictionary {
    let mut g = dictionary! { "Type" => "ExtGState", "CA" => opacity, "ca" => opacity };
    if multiply {
        g.set("BM", "Multiply");
    }
    g
}

fn font(bold: bool) -> Dictionary {
    dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => if bold { "Helvetica-Bold" } else { "Helvetica" }, "Encoding" => "WinAnsiEncoding" }
}

/// Builds one annotation dictionary (without /P) and its appearance.
fn build(doc: &mut Document, fr: &Frame, n: &NewAnnot, author: &str, date: &str) -> Result<Dictionary, String> {
    let op = if n.opacity.is_finite() { n.opacity.clamp(0.0, 1.0) } else { 1.0 };
    let w = if n.width.is_finite() { n.width.clamp(0.0, 200.0) } else { 1.0 };
    let pts: Vec<(f32, f32)> = n.points.chunks_exact(2).filter(|c| c[0].is_finite() && c[1].is_finite()).map(|c| fr.pt(c[0], c[1])).collect();
    let rect = {
        let (l, t, r, b) = n.rect;
        let (a, c) = (fr.pt(l.min(r), t.min(b)), fr.pt(l.max(r), t.max(b)));
        [a.0, c.1, c.0, a.1]
    };
    let has_box = rect.iter().all(|v| v.is_finite()) && rect[2] - rect[0] > 0.5 && rect[3] - rect[1] > 0.5;
    let mut res = dictionary! { "ExtGState" => dictionary! { "GS0" => gstate(op, n.multiply) } };
    let mut d = dictionary! { "Type" => "Annot", "C" => col_obj(n.rgb), "CA" => op, "F" => 4, "T" => pdf_text(author), "M" => Object::string_literal(date), "CreationDate" => Object::string_literal(date), "NM" => pdf_text(&unique_id()), "Contents" => pdf_text(&n.text) };
    let bs = |w: f32| dictionary! { "W" => w, "S" => "S" };
    let mut ops = String::from("q /GS0 gs ");
    // (bbox in shown points, inner box in shown points for /RD)
    let (bbox, inner): ([f32; 4], Option<[f32; 4]>) = match n.kind {
        AnnotKind::Ink => {
            let mut lens: Vec<usize> = n.stroke_lens.iter().map(|&l| l as usize).collect();
            if lens.is_empty() || lens.iter().sum::<usize>() > pts.len() {
                lens = vec![pts.len()];
            }
            let var = n.widths.len() == n.points.len() / 2 && n.widths.len() == pts.len() && n.widths.iter().all(|v| v.is_finite());
            let wid = |i: usize| if var { n.widths[i].clamp(0.1, 200.0) } else { w.max(0.1) };
            if pts.is_empty() {
                return Err("An ink annotation needs points".into());
            }
            let maxw = (0..pts.len()).map(wid).fold(0.0, f32::max);
            let mut ink = Vec::new();
            let mut start = 0;
            ops += &if var { col(n.rgb, "rg") } else { format!("1 J 1 j {} w {}", f2(w.max(0.1)), col(n.rgb, "RG")) };
            for &len in &lens {
                let s = &pts[start..start + len];
                if !s.is_empty() {
                    ink.push(arr(&s.iter().flat_map(|p| { let q = fr.page(*p); [q.0, q.1] }).collect::<Vec<_>>()));
                }
                if var {
                    for (i, p) in s.iter().enumerate() {
                        ops += &ellipse(p.0, p.1, wid(start + i) / 2.0, wid(start + i) / 2.0);
                    }
                    for i in 1..s.len() {
                        let (a, b, ra, rb) = (s[i - 1], s[i], wid(start + i - 1) / 2.0, wid(start + i) / 2.0);
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let l = (dx * dx + dy * dy).sqrt();
                        if l < 1e-3 {
                            continue;
                        }
                        let (nx, ny) = (-dy / l, dx / l);
                        // Counter-clockwise like the circles, so the union fills without holes.
                        let q = [(a.0 - nx * ra, a.1 - ny * ra), (b.0 - nx * rb, b.1 - ny * rb), (b.0 + nx * rb, b.1 + ny * rb), (a.0 + nx * ra, a.1 + ny * ra)];
                        ops += &format!("{} {} m {} {} l {} {} l {} {} l h ", f2(q[0].0), f2(q[0].1), f2(q[1].0), f2(q[1].1), f2(q[2].0), f2(q[2].1), f2(q[3].0), f2(q[3].1));
                    }
                } else if let Some(f) = s.first() {
                    ops += &format!("{} {} m ", f2(f.0), f2(f.1));
                    for p in s.iter().skip(if s.len() > 1 { 1 } else { 0 }) {
                        ops += &format!("{} {} l ", f2(p.0), f2(p.1));
                    }
                }
                start += len;
            }
            ops += if var { "f " } else { "S " };
            d.set("Subtype", "Ink");
            d.set("InkList", Object::Array(ink));
            let avg = (0..pts.len()).map(wid).sum::<f32>() / pts.len() as f32;
            d.set("BS", bs(avg));
            if var {
                d.set("VofficeWidths", arr(&n.widths.iter().map(|v| v.clamp(0.1, 200.0)).collect::<Vec<_>>()));
            }
            let pad = maxw / 2.0 + 1.0;
            (bounds(&pts, pad), None)
        }
        AnnotKind::Line => {
            if pts.len() < 2 {
                return Err("A line needs two points".into());
            }
            let (a, b) = (pts[0], pts[1]);
            let len = (w * 3.0 + 4.0).min(60.0);
            ops += &format!("1 J 1 j {} w {}{} {} m {} {} l S ", f2(w.max(0.1)), col(n.rgb, "RG"), f2(a.0), f2(a.1), f2(b.0), f2(b.1));
            if n.arrow_start {
                ops += &arrow(a, b, len);
            }
            if n.arrow_end {
                ops += &arrow(b, a, len);
            }
            let (pa, pb) = (fr.page(a), fr.page(b));
            d.set("Subtype", "Line");
            d.set("L", arr(&[pa.0, pa.1, pb.0, pb.1]));
            let le = |on: bool| Object::Name(if on { b"OpenArrow".to_vec() } else { b"None".to_vec() });
            d.set("LE", Object::Array(vec![le(n.arrow_start), le(n.arrow_end)]));
            d.set("BS", bs(w));
            (bounds(&[a, b], len + w + 1.0), None)
        }
        AnnotKind::Square | AnnotKind::Circle => {
            if !has_box {
                return Err("A shape needs a box".into());
            }
            let [x0, y0, x1, y1] = rect;
            let path = if n.kind == AnnotKind::Square { format!("{} {} {} {} re ", f2(x0), f2(y0), f2(x1 - x0), f2(y1 - y0)) } else { ellipse((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0) };
            if let Some(f) = n.fill {
                ops += &col(f, "rg");
                d.set("IC", col_obj(f));
            }
            ops += &format!("{} w {}{}{} ", f2(w), col(n.rgb, "RG"), path, match (n.fill.is_some(), w > 0.0) { (true, true) => "B", (true, false) => "f", (false, true) => "S", _ => "n" });
            d.set("Subtype", if n.kind == AnnotKind::Square { "Square" } else { "Circle" });
            d.set("BS", bs(w));
            let p = w + 1.0;
            ([x0 - p, y0 - p, x1 + p, y1 + p], Some(rect))
        }
        AnnotKind::FreeText | AnnotKind::Callout => {
            if !has_box {
                return Err("A text box needs a box".into());
            }
            let size = if n.font_size.is_finite() && n.font_size > 0.5 { n.font_size.min(400.0) } else { 12.0 };
            let [x0, y0, x1, y1] = rect;
            if let Some(f) = n.fill {
                ops += &format!("{}{} {} {} {} re f ", col(f, "rg"), f2(x0), f2(y0), f2(x1 - x0), f2(y1 - y0));
                d.set("IC", col_obj(f));
                d.set("C", col_obj(f));
            } else {
                d.set("C", Object::Array(vec![]));
            }
            if w > 0.0 {
                ops += &format!("{} w {}{} {} {} {} re S ", f2(w), col(n.rgb, "RG"), f2(x0 + w / 2.0), f2(y0 + w / 2.0), f2(x1 - x0 - w), f2(y1 - y0 - w));
            }
            ops += &text_ops(rect, 2.0 + w, &lossy(&n.text), size, n.align.min(2), n.rgb);
            res.set("Font", dictionary! { "Helv" => font(false) });
            let [r, g, b] = rgbf(n.rgb);
            d.set("Subtype", "FreeText");
            d.set("DA", Object::string_literal(format!("/Helv {} Tf {r:.4} {g:.4} {b:.4} rg", f2(size))));
            d.set("DS", Object::string_literal(format!("font: Helvetica {}pt; text-align:{}; color:#{:06X}", f2(size), ["left", "center", "right"][n.align.min(2) as usize], n.rgb & 0xFFFFFF)));
            d.set("Q", n.align.min(2) as i64);
            d.set("BS", bs(w));
            let mut bb = [x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0];
            if n.kind == AnnotKind::Callout {
                let tip = *pts.first().ok_or("A callout needs the point it points at")?;
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let (dx, dy) = (tip.0 - cx, tip.1 - cy);
                let edge = if dx.abs() * (y1 - y0) >= dy.abs() * (x1 - x0) { (if dx < 0.0 { x0 } else { x1 }, cy) } else { (cx, if dy < 0.0 { y0 } else { y1 }) };
                let len = (w.max(1.0) * 3.0 + 4.0).min(60.0);
                ops += &format!("1 J 1 j {} w {}{} {} m {} {} l S {}", f2(w.max(1.0)), col(n.rgb, "RG"), f2(edge.0), f2(edge.1), f2(tip.0), f2(tip.1), arrow(tip, edge, len));
                let (pt, pe) = (fr.page(tip), fr.page(edge));
                d.set("IT", "FreeTextCallout");
                d.set("CL", arr(&[pt.0, pt.1, pe.0, pe.1]));
                d.set("LE", "OpenArrow");
                let p = len + w.max(1.0);
                bb = [bb[0].min(tip.0 - p), bb[1].min(tip.1 - p), bb[2].max(tip.0 + p), bb[3].max(tip.1 + p)];
            }
            (bb, Some(rect))
        }
        AnnotKind::Stamp => {
            if !has_box {
                return Err("A stamp needs a box".into());
            }
            let [x0, y0, x1, y1] = rect;
            let label = if n.label.trim().is_empty() { "Draft" } else { n.label.trim() };
            let name: String = label.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            d.set("Subtype", "Stamp");
            d.set("Name", Object::Name(if name.is_empty() { b"Draft".to_vec() } else { name.into_bytes() }));
            if n.text.is_empty() {
                d.set("Contents", pdf_text(label));
            }
            if let Some((px, pw, ph)) = &n.picture {
                let img = rgba_xobject(doc, px, *pw, *ph)?;
                res.set("XObject", dictionary! { "Im0" => img });
                ops += &format!("{} 0 0 {} {} {} cm /Im0 Do ", f2(x1 - x0), f2(y1 - y0), f2(x0), f2(y0));
            } else {
                let h = y1 - y0;
                let bw = if w > 0.0 { w.min(h / 4.0) } else { (h * 0.06).clamp(1.0, 6.0) };
                let path = rounded(x0 + bw / 2.0, y0 + bw / 2.0, x1 - bw / 2.0, y1 - bw / 2.0, (h * 0.2).min((x1 - x0) / 2.0));
                if let Some(f) = n.fill {
                    ops += &format!("{}{}f ", col(f, "rg"), path);
                }
                let text = stamp_text(label);
                let tw = text_w(&text, true).max(0.1);
                let size = ((h - 2.0 * bw) * 0.62).min((x1 - x0 - 3.0 * bw - h * 0.25) / tw).max(1.0);
                ops += &format!("{} w {}{}S BT /HeBo {} Tf {}{} {} Td (", f2(bw), col(n.rgb, "RG"), path, f2(size), col(n.rgb, "rg"), f2((x0 + x1 - tw * size) / 2.0), f2((y0 + y1) / 2.0 - size * 0.36));
                ops += &String::from_utf8_lossy(&literal(&text));
                ops += ") Tj ET ";
                res.set("Font", dictionary! { "HeBo" => font(true) });
            }
            ([x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0], Some(rect))
        }
    };
    ops += "Q\n";
    let mut s = Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => arr(&bbox), "Matrix" => fr.matrix(), "Resources" => res }, ops.into_bytes());
    let _ = s.compress();
    let ap = doc.add_object(s);
    let r = fr.page_box(bbox);
    d.set("Rect", arr(&r));
    if let Some(i) = inner {
        let b = fr.page_box(i);
        d.set("RD", arr(&[b[0] - r[0], r[3] - b[3], r[2] - b[2], b[1] - r[1]].map(|v| v.max(0.0))));
    }
    d.set("AP", dictionary! { "N" => ap });
    Ok(d)
}

fn bounds(p: &[(f32, f32)], pad: f32) -> [f32; 4] {
    let b = p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, q| [a[0].min(q.0), a[1].min(q.1), a[2].max(q.0), a[3].max(q.1)]);
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

fn page_id(doc: &Document, page: usize) -> Result<ObjectId, String> {
    doc.get_pages().values().nth(page).copied().ok_or_else(|| format!("Page {} is not in this document", page + 1))
}

fn annots_of(doc: &Document, pid: ObjectId) -> Vec<Object> {
    match doc.get_dictionary(pid).ok().and_then(|p| p.get(b"Annots").ok()).map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.iter().take(MAX_ANNOTS).cloned().collect(),
        _ => Vec::new(),
    }
}

fn set_annots(doc: &mut Document, pid: ObjectId, a: Vec<Object>) {
    if let Ok(Object::Dictionary(d)) = doc.get_object_mut(pid) {
        if a.is_empty() {
            d.remove(b"Annots");
        } else {
            d.set("Annots", Object::Array(a));
        }
    }
}

/// Adds annotations to a page (zero-based), keeping the ones already there.
pub fn add_annots(bytes: &[u8], page: usize, items: &[NewAnnot], author: &str) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let pid = page_id(&doc, page)?;
    let fr = Frame::of(&doc, &flat_page(&doc, pid)?);
    let date = pdf_date();
    let mut annots = annots_of(&doc, pid);
    for n in items {
        let mut d = build(&mut doc, &fr, n, author, &date)?;
        d.set("P", Object::Reference(pid));
        annots.push(Object::Reference(doc.add_object(d)));
    }
    set_annots(&mut doc, pid, annots);
    save(doc)
}

fn name_of(doc: &Document, d: &Dictionary, key: &[u8]) -> Vec<u8> {
    match d.get(key).map(|o| deref(doc, o)) {
        Ok(Object::Name(n)) => n.clone(),
        _ => Vec::new(),
    }
}

fn nums(doc: &Document, d: &Dictionary, key: &[u8]) -> Vec<f32> {
    match d.get(key).map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.iter().take(MAX_NUMS).filter_map(|o| number(deref(doc, o))).filter(|v| v.is_finite()).collect(),
        _ => Vec::new(),
    }
}

fn string_of(doc: &Document, d: &Dictionary, key: &[u8]) -> String {
    match d.get(key).map(|o| deref(doc, o)) {
        Ok(Object::String(b, _)) => text_string(b),
        _ => String::new(),
    }
}

fn flags(doc: &Document, d: &Dictionary) -> i64 {
    d.get(b"F").ok().map(|o| deref(doc, o)).and_then(|o| number(o)).unwrap_or(0.0) as i64
}

fn rect4(v: &[f32]) -> Option<[f32; 4]> {
    (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

/// Rect without its /RD (the shape's or text box's own box).
fn inner_rect(doc: &Document, d: &Dictionary) -> Option<[f32; 4]> {
    let r = rect4(&nums(doc, d, b"Rect"))?;
    let rd = nums(doc, d, b"RD");
    if rd.len() == 4 {
        let i = [r[0] + rd[0], r[1] + rd[3], r[2] - rd[2], r[3] - rd[1]];
        if i[2] > i[0] && i[3] > i[1] {
            return Some(i);
        }
    }
    Some(r)
}

/// Text colour and font size from a /DA string.
fn parse_da(da: &str) -> (Option<u32>, Option<f32>) {
    let t: Vec<&str> = da.split_whitespace().collect();
    let (mut c, mut s) = (None, None);
    for (i, w) in t.iter().enumerate() {
        let n = |k: usize| i.checked_sub(k).and_then(|j| t[j].parse::<f32>().ok());
        match *w {
            "rg" => c = n(3).zip(n(2)).zip(n(1)).and_then(|((r, g), b)| to_rgb(&[r, g, b])),
            "g" => c = n(1).and_then(|v| to_rgb(&[v])),
            "k" => c = (|| to_rgb(&[n(4)?, n(3)?, n(2)?, n(1)?]))(),
            "Tf" => s = n(1),
            _ => {}
        }
    }
    (c, s)
}

/// The annotations of a page that are shown and are not links, form fields or pop-ups: (index, dictionary, subtype).
fn shown_annots(doc: &Document, pid: ObjectId) -> Vec<(usize, Dictionary, Vec<u8>)> {
    annots_of(doc, pid)
        .iter()
        .enumerate()
        .filter_map(|(k, a)| {
            let Object::Dictionary(d) = deref(doc, a) else { return None };
            let st = name_of(doc, d, b"Subtype");
            (![&b"Link"[..], b"Widget", b"Popup", b""].contains(&st.as_slice()) && flags(doc, d) & 34 == 0).then(|| (k, d.clone(), st))
        })
        .collect()
}

/// Every annotation of the document (except links, form fields, pop-ups and hidden ones), page by page.
pub fn list_annots(bytes: &[u8]) -> Result<Vec<AnnotInfo>, String> {
    let doc = load(bytes)?;
    let mut out = Vec::new();
    for (i, pid) in doc.get_pages().values().enumerate() {
        let fr = Frame::of(&doc, &flat_page(&doc, *pid)?);
        for (k, d, st) in shown_annots(&doc, *pid) {
            let mut kind = String::from_utf8_lossy(&st).into_owned();
            let mut rgb = to_rgb(&nums(&doc, &d, b"C"));
            if st == b"FreeText" {
                if name_of(&doc, &d, b"IT") == b"FreeTextCallout" {
                    kind = "FreeTextCallout".into();
                }
                rgb = parse_da(&string_of(&doc, &d, b"DA")).0.or(rgb);
            }
            let rect = inner_rect(&doc, &d).map(|r| fr.shown_rect(r)).unwrap_or_default();
            let nm = string_of(&doc, &d, b"NM");
            out.push(AnnotInfo {
                page: i,
                index: k,
                id: if nm.is_empty() { format!("{i}:{k}") } else { nm },
                kind,
                rect,
                rgb: rgb.unwrap_or(0),
                opacity: d.get(b"CA").ok().and_then(|o| number(deref(&doc, o))).unwrap_or(1.0).clamp(0.0, 1.0),
                contents: string_of(&doc, &d, b"Contents"),
                author: string_of(&doc, &d, b"T"),
                modified: string_of(&doc, &d, b"M"),
                label: if st == b"Stamp" { String::from_utf8_lossy(&name_of(&doc, &d, b"Name")).into_owned() } else { String::new() },
            });
        }
    }
    Ok(out)
}

/// Drops entries `idx` of a page's /Annots, the pop-ups that belong to them and the form fields of dropped widgets.
fn remove_from_page(doc: &mut Document, pid: ObjectId, idx: &BTreeSet<usize>) -> Result<(), String> {
    let annots = annots_of(doc, pid);
    if let Some(i) = idx.iter().find(|i| **i >= annots.len()) {
        return Err(format!("Annotation {i} is not on this page"));
    }
    let mut gone: BTreeSet<ObjectId> = BTreeSet::new();
    let mut popups: BTreeSet<ObjectId> = BTreeSet::new();
    for &i in idx {
        if let Object::Reference(r) = annots[i] {
            gone.insert(r);
        }
        if let Object::Dictionary(d) = deref(doc, &annots[i]) {
            if let Ok(Object::Reference(p)) = d.get(b"Popup") {
                popups.insert(*p);
            }
        }
    }
    let keep: Vec<Object> = annots
        .iter()
        .enumerate()
        .filter(|(k, a)| {
            if idx.contains(k) || matches!(a, Object::Reference(r) if popups.contains(r)) {
                return false;
            }
            !matches!(deref(doc, a), Object::Dictionary(d) if name_of(doc, d, b"Subtype") == b"Popup" && matches!(d.get(b"Parent"), Ok(Object::Reference(p)) if gone.contains(p)))
        })
        .map(|(_, a)| a.clone())
        .collect();
    set_annots(doc, pid, keep);
    drop_fields(doc, &gone);
    Ok(())
}

/// Removes the form fields (or field kids) whose objects are in `gone`.
fn drop_fields(doc: &mut Document, gone: &BTreeSet<ObjectId>) {
    fn prune(doc: &mut Document, list: Vec<Object>, gone: &BTreeSet<ObjectId>, depth: usize) -> Vec<Object> {
        let mut out = Vec::new();
        for f in list {
            let Object::Reference(r) = f else { out.push(f); continue };
            if gone.contains(&r) {
                continue;
            }
            let kids = match doc.get_dictionary(r).ok().and_then(|d| d.get(b"Kids").ok()).map(|o| deref(doc, o)) {
                Some(Object::Array(k)) if depth < 16 => Some(k.clone()),
                _ => None,
            };
            if let Some(k) = kids {
                let had = !k.is_empty();
                let left = prune(doc, k, gone, depth + 1);
                if had && left.is_empty() {
                    continue;
                }
                if let Ok(Object::Dictionary(d)) = doc.get_object_mut(r) {
                    d.set("Kids", Object::Array(left));
                }
            }
            out.push(f);
        }
        out
    }
    let Some(root) = doc.trailer.get(b"Root").ok().and_then(|o| o.as_reference().ok()) else { return };
    let (form_ref, form) = match doc.get_dictionary(root).ok().and_then(|c| c.get(b"AcroForm").ok()).cloned() {
        Some(Object::Reference(r)) => (Some(r), doc.get_dictionary(r).ok().cloned()),
        Some(Object::Dictionary(d)) => (None, Some(d)),
        _ => return,
    };
    let Some(mut form) = form else { return };
    let fields = match form.get(b"Fields").map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.clone(),
        _ => return,
    };
    if !fields.iter().any(|f| matches!(f, Object::Reference(_))) || gone.is_empty() {
        return;
    }
    let left = prune(doc, fields, gone, 0);
    form.set("Fields", Object::Array(left));
    match form_ref {
        Some(r) => {
            doc.objects.insert(r, Object::Dictionary(form));
        }
        None => {
            if let Ok(Object::Dictionary(c)) = doc.get_object_mut(root) {
                c.set("AcroForm", Object::Dictionary(form));
            }
        }
    }
}

/// Removes annotations given as (page, index in that page's /Annots of the input file), with their pop-ups.
pub fn delete_annots(bytes: &[u8], which: &[(usize, usize)]) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let mut by_page: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(p, i) in which {
        by_page.entry(p).or_default().insert(i);
    }
    for (p, idx) in by_page {
        let pid = page_id(&doc, p)?;
        remove_from_page(&mut doc, pid, &idx)?;
    }
    save(doc)
}

/// The normal appearance stream of an annotation (picking /AS in a state dictionary).
fn normal_ap(doc: &Document, d: &Dictionary) -> Option<ObjectId> {
    let ap = match d.get(b"AP").ok().map(|o| deref(doc, o)) {
        Some(Object::Dictionary(a)) => a,
        _ => return None,
    };
    let n = ap.get(b"N").ok()?;
    match n {
        Object::Reference(r) => match doc.get_object(*r).ok()? {
            Object::Stream(_) => Some(*r),
            Object::Dictionary(states) => {
                let st = name_of(doc, d, b"AS");
                match states.get(&st).ok()? {
                    Object::Reference(s) if matches!(doc.get_object(*s), Ok(Object::Stream(_))) => Some(*s),
                    _ => None,
                }
            }
            _ => None,
        },
        Object::Dictionary(states) => match states.get(&name_of(doc, d, b"AS")).ok()? {
            Object::Reference(s) if matches!(doc.get_object(*s), Ok(Object::Stream(_))) => Some(*s),
            _ => None,
        },
        _ => None,
    }
}

/// Draws annotations into the page content (PDF 32000 12.5.5) and removes them. `pages` empty = all. Links, pop-ups (those of
/// flattened annotations go too), hidden ones and ones without an appearance stay; form fields are flattened only with
/// `include_forms` (and then leave the form).
pub fn flatten_annots(bytes: &[u8], pages: &[usize], include_forms: bool) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    if let Some(p) = pages.iter().find(|p| **p >= ids.len()) {
        return Err(format!("Page {} is not in this document", p + 1));
    }
    let mut plan: BTreeMap<usize, (Overlay, BTreeSet<usize>)> = BTreeMap::new();
    let mut forms: Vec<ObjectId> = Vec::new();
    for (i, pid) in ids.iter().enumerate() {
        if !pages.is_empty() && !pages.contains(&i) {
            continue;
        }
        let (mut ov, mut drop) = (Overlay::default(), BTreeSet::new());
        for (k, a) in annots_of(&doc, *pid).iter().enumerate() {
            let Object::Dictionary(d) = deref(&doc, a) else { continue };
            let st = name_of(&doc, d, b"Subtype");
            if st == b"Link" || st == b"Popup" || (st == b"Widget" && !include_forms) || flags(&doc, d) & 34 != 0 {
                continue;
            }
            let (Some(ap), Some(r)) = (normal_ap(&doc, d), rect4(&nums(&doc, d, b"Rect"))) else { continue };
            let Ok(Object::Stream(s)) = doc.get_object(ap) else { continue };
            let bb = rect4(&nums(&doc, &s.dict, b"BBox")).unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let m = match nums(&doc, &s.dict, b"Matrix") {
                v if v.len() == 6 => v,
                _ => vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            };
            let t = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
            let c = [t(bb[0], bb[1]), t(bb[2], bb[1]), t(bb[0], bb[3]), t(bb[2], bb[3])];
            let tb = c.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, p| [a[0].min(p.0), a[1].min(p.1), a[2].max(p.0), a[3].max(p.1)]);
            let (tw, th) = (tb[2] - tb[0], tb[3] - tb[1]);
            if !(tw > 1e-4 && th > 1e-4) {
                continue;
            }
            let (sx, sy) = ((r[2] - r[0]) / tw, (r[3] - r[1]) / th);
            let has_gs = matches!(s.dict.get(b"Resources").map(|o| deref(&doc, o)), Ok(Object::Dictionary(res)) if res.has(b"ExtGState"));
            let ca = d.get(b"CA").ok().and_then(|o| number(deref(&doc, o))).unwrap_or(1.0).clamp(0.0, 1.0);
            let mut q = String::from("q ");
            if ca < 1.0 && !has_gs {
                let g = doc.add_object(dictionary! { "Type" => "ExtGState", "CA" => ca, "ca" => ca });
                ov.gstates.push((format!("VoGS{k}"), g));
                q += &format!("/VoGS{k} gs ");
            }
            let e = |v: f32| format!("{v:.4}");
            q += &format!("{} 0 0 {} {} {} cm /VoAnn{k} Do Q\n", e(sx), e(sy), e(r[0] - sx * tb[0]), e(r[1] - sy * tb[1]));
            ov.content.extend(q.into_bytes());
            ov.xobjects.push((format!("VoAnn{k}"), ap));
            forms.push(ap);
            drop.insert(k);
        }
        if !drop.is_empty() {
            plan.insert(i, (ov, drop));
        }
    }
    for f in forms {
        if let Ok(Object::Stream(s)) = doc.get_object_mut(f) {
            s.dict.set("Type", "XObject");
            s.dict.set("Subtype", "Form");
        }
    }
    let mut drops: Vec<(usize, BTreeSet<usize>)> = Vec::new();
    overlay_doc(&mut doc, None, |_, _, i, _| {
        let (ov, drop) = plan.remove(&i)?;
        drops.push((i, drop));
        Some(ov)
    })?;
    for (i, drop) in drops {
        remove_from_page(&mut doc, ids[i], &drop)?;
    }
    save(doc)
}

fn display(doc: &Document, page: usize) -> Result<(Frame, Vec<DrawItem>), String> {
    let pid = page_id(doc, page)?;
    let fr = Frame::of(doc, &flat_page(doc, pid)?);
    let mut out = Vec::new();
    let flat = |v: &[f32]| -> Vec<f32> { v.chunks_exact(2).flat_map(|c| { let (x, y) = fr.frac(c[0], c[1]); [x, y] }).collect() };
    for (k, d, st) in shown_annots(doc, pid) {
        let n = |key: &[u8]| nums(doc, &d, key);
        let width = d.get(b"BS").ok().map(|o| deref(doc, o)).and_then(|o| o.as_dict().ok()).and_then(|bs| bs.get(b"W").ok()).and_then(|o| number(deref(doc, o))).or_else(|| n(b"Border").get(2).copied()).unwrap_or(1.0).max(0.0);
        let le = match d.get(b"LE").map(|o| deref(doc, o)) {
            Ok(Object::Array(a)) => a.iter().map(|o| o.as_name().map(|v| v != b"None").unwrap_or(false)).collect(),
            Ok(Object::Name(v)) => vec![v.as_slice() != b"None"],
            _ => vec![],
        };
        let rect = inner_rect(doc, &d).map(|r| fr.shown_rect(r)).unwrap_or_default();
        let mut it = DrawItem {
            index: k,
            kind: String::new(),
            points: vec![],
            stroke_lens: vec![],
            widths: vec![],
            stroke_width: width / fr.sw,
            rgb: to_rgb(&n(b"C")).unwrap_or(0),
            fill: to_rgb(&n(b"IC")).map(|v| v as i64).unwrap_or(-1),
            opacity: d.get(b"CA").ok().and_then(|o| number(deref(doc, o))).unwrap_or(1.0).clamp(0.0, 1.0),
            text: string_of(doc, &d, b"Contents"),
            font_size: 0.0,
            arrow_start: le.first().copied().unwrap_or(false),
            arrow_end: le.get(1).copied().unwrap_or(false),
            has_picture: false,
            rect,
        };
        match st.as_slice() {
            b"Ink" => {
                it.kind = "ink".into();
                if let Ok(Object::Array(strokes)) = d.get(b"InkList").map(|o| deref(doc, o)) {
                    for s in strokes.iter().take(1000) {
                        if let Object::Array(v) = deref(doc, s) {
                            let v: Vec<f32> = v.iter().take(MAX_NUMS).filter_map(|o| number(deref(doc, o))).filter(|v| v.is_finite()).collect();
                            let p = flat(&v);
                            if !p.is_empty() && it.points.len() + p.len() <= MAX_NUMS {
                                it.stroke_lens.push(p.len() as u32 / 2);
                                it.points.extend(p);
                            }
                        }
                    }
                }
                let w = n(b"VofficeWidths");
                if w.len() * 2 == it.points.len() {
                    it.widths = w.iter().map(|v| v / fr.sw).collect();
                }
            }
            b"Line" | b"PolyLine" => {
                it.kind = "line".into();
                it.points = flat(&n(if st == b"Line" { b"L" } else { b"Vertices" }));
            }
            b"Polygon" => {
                it.kind = "polygon".into();
                it.points = flat(&n(b"Vertices"));
            }
            b"Square" => it.kind = "rect".into(),
            b"Circle" => it.kind = "ellipse".into(),
            b"FreeText" => {
                let (c, s) = parse_da(&string_of(doc, &d, b"DA"));
                let cl = n(b"CL");
                let callout = name_of(doc, &d, b"IT") == b"FreeTextCallout" || cl.len() >= 4;
                it.kind = if callout { "callout" } else { "text" }.into();
                it.fill = to_rgb(&n(b"C")).or(to_rgb(&n(b"IC"))).map(|v| v as i64).unwrap_or(-1);
                it.rgb = c.unwrap_or(0);
                it.font_size = s.unwrap_or(12.0).max(0.0) / fr.sw;
                if callout {
                    it.points = flat(&cl[..cl.len().min(6) / 2 * 2]);
                }
                it.arrow_end = false;
            }
            b"Stamp" => {
                it.kind = "stamp".into();
                if it.text.is_empty() {
                    it.text = String::from_utf8_lossy(&name_of(doc, &d, b"Name")).into_owned();
                }
                it.has_picture = stamp_image(doc, &d).is_some();
            }
            b"Text" => {
                it.kind = "note".into();
                if it.rgb == 0 && n(b"C").is_empty() {
                    it.rgb = 0xFFD133;
                }
            }
            _ => continue,
        }
        out.push(it);
    }
    Ok((fr, out))
}

/// What the app draws for a page's annotations (also those other programs made), except text markup, links, form fields, pop-ups and
/// hidden ones.
pub fn page_display(bytes: &[u8], page: usize) -> Result<Vec<DrawItem>, String> {
    Ok(display(&load(bytes)?, page)?.1)
}

/// The image XObject of a stamp's appearance that can be decoded here: raw or Flate, 8-bit RGB or Gray.
fn stamp_image(doc: &Document, d: &Dictionary) -> Option<ObjectId> {
    fn find(doc: &Document, s: ObjectId, depth: usize) -> Option<ObjectId> {
        let Ok(Object::Stream(st)) = doc.get_object(s) else { return None };
        let Ok(Object::Dictionary(res)) = st.dict.get(b"Resources").map(|o| deref(doc, o)) else { return None };
        let Ok(Object::Dictionary(xo)) = res.get(b"XObject").map(|o| deref(doc, o)) else { return None };
        for (_, v) in xo.iter().take(64) {
            let Object::Reference(r) = v else { continue };
            let Ok(Object::Stream(x)) = doc.get_object(*r) else { continue };
            match name_of(doc, &x.dict, b"Subtype").as_slice() {
                b"Image" if decodable(doc, &x.dict) => return Some(*r),
                b"Form" if depth < 3 => {
                    if let Some(f) = find(doc, *r, depth + 1) {
                        return Some(f);
                    }
                }
                _ => {}
            }
        }
        None
    }
    find(doc, normal_ap(doc, d)?, 0)
}

fn decodable(doc: &Document, d: &Dictionary) -> bool {
    let flate = match d.get(b"Filter").map(|o| deref(doc, o)) {
        Err(_) => true,
        Ok(Object::Name(n)) => n == b"FlateDecode",
        Ok(Object::Array(a)) => a.iter().all(|o| o.as_name().map(|n| n == b"FlateDecode").unwrap_or(false)),
        _ => false,
    };
    let bpc = d.get(b"BitsPerComponent").ok().and_then(|o| number(deref(doc, o))) == Some(8.0);
    flate && bpc && matches!(name_of(doc, d, b"ColorSpace").as_slice(), b"DeviceRGB" | b"DeviceGray")
}

/// The picture of a stamp (straight RGBA, width, height) when its image is raw or Flate RGB/Gray 8-bit, with its soft mask.
pub fn annot_picture(bytes: &[u8], page: usize, index: usize) -> Result<Option<(Vec<u8>, u32, u32)>, String> {
    let doc = load(bytes)?;
    let pid = page_id(&doc, page)?;
    let annots = annots_of(&doc, pid);
    let Some(Object::Dictionary(d)) = annots.get(index).map(|a| deref(&doc, a)) else { return Ok(None) };
    if name_of(&doc, d, b"Subtype") != b"Stamp" {
        return Ok(None);
    }
    let Some(img) = stamp_image(&doc, d) else { return Ok(None) };
    let Ok(Object::Stream(s)) = doc.get_object(img) else { return Ok(None) };
    let dim = |k: &[u8]| s.dict.get(k).ok().and_then(|o| number(deref(&doc, o))).unwrap_or(0.0);
    let (w, h) = (dim(b"Width"), dim(b"Height"));
    if !(w >= 1.0 && h >= 1.0 && w * h <= 40e6) {
        return Ok(None);
    }
    let (w, h) = (w as u32, h as u32);
    let n = w as usize * h as usize;
    let comps = if name_of(&doc, &s.dict, b"ColorSpace") == b"DeviceRGB" { 3 } else { 1 };
    let Ok(px) = s.get_plain_content_with_limit(n * comps + 16) else { return Ok(None) };
    if px.len() < n * comps {
        return Ok(None);
    }
    let alpha = match s.dict.get(b"SMask") {
        Ok(Object::Reference(m)) => match doc.get_object(*m) {
            Ok(Object::Stream(ms)) if decodable(&doc, &ms.dict) && name_of(&doc, &ms.dict, b"ColorSpace") == b"DeviceGray" && ms.dict.get(b"Width").ok().and_then(number) == Some(w as f32) && ms.dict.get(b"Height").ok().and_then(number) == Some(h as f32) => {
                ms.get_plain_content_with_limit(n + 16).ok().filter(|a| a.len() >= n)
            }
            _ => None,
        },
        _ => None,
    };
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        let c = &px[i * comps..i * comps + comps];
        out.extend(if comps == 3 { [c[0], c[1], c[2]] } else { [c[0]; 3] });
        out.push(alpha.as_ref().map(|a| a[i]).unwrap_or(255));
    }
    Ok(Some((out, w, h)))
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn inside(p: (f32, f32), poly: &[(f32, f32)]) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            c = !c;
        }
    }
    c
}

/// Removes the Ink, Line, Square, Circle and Polygon annotations whose drawing passes within `radius` of (`x`, `y`) on the page as
/// displayed. Distances are measured in shown page widths (as `x` and `radius`). Returns the new file and how many were removed.
pub fn erase_at(bytes: &[u8], page: usize, x: f32, y: f32, radius: f32) -> Result<(Vec<u8>, usize), String> {
    let mut doc = load(bytes)?;
    let (fr, items) = display(&doc, page)?;
    let ar = fr.sh / fr.sw;
    let p = (x, y * ar);
    let pts = |v: &[f32]| -> Vec<(f32, f32)> { v.chunks_exact(2).map(|c| (c[0], c[1] * ar)).collect() };
    let mut hit = BTreeSet::new();
    for it in &items {
        let reach = radius.max(0.0) + it.stroke_width / 2.0;
        let near_path = |v: &[(f32, f32)], closed: bool| -> bool {
            match v.len() {
                0 => false,
                1 => seg_dist(p, v[0], v[0]) <= reach,
                n => (0..n - 1).any(|i| seg_dist(p, v[i], v[i + 1]) <= reach) || (closed && seg_dist(p, v[n - 1], v[0]) <= reach),
            }
        };
        let (l, t, r, b) = it.rect;
        let shape: Vec<(f32, f32)> = match it.kind.as_str() {
            "rect" => vec![(l, t * ar), (r, t * ar), (r, b * ar), (l, b * ar)],
            "ellipse" => (0..48).map(|i| { let a = i as f32 * std::f32::consts::TAU / 48.0; ((l + r) / 2.0 + (r - l) / 2.0 * a.cos(), ((t + b) / 2.0 + (b - t) / 2.0 * a.sin()) * ar) }).collect(),
            "polygon" => pts(&it.points),
            _ => vec![],
        };
        let found = match it.kind.as_str() {
            "ink" => {
                let mut start = 0;
                it.stroke_lens.iter().any(|&n| {
                    let s = pts(&it.points[start * 2..((start + n as usize) * 2).min(it.points.len())]);
                    start += n as usize;
                    near_path(&s, false)
                })
            }
            "line" => near_path(&pts(&it.points), false),
            "rect" | "ellipse" | "polygon" => near_path(&shape, true) || (it.fill >= 0 && shape.len() > 2 && inside(p, &shape)),
            _ => false,
        };
        if found {
            hit.insert(it.index);
        }
    }
    if hit.is_empty() {
        return Ok((bytes.to_vec(), 0));
    }
    let n = hit.len();
    let pid = page_id(&doc, page)?;
    remove_from_page(&mut doc, pid, &hit)?;
    Ok((save(doc)?, n))
}

// ---------------------------------------------------------------------------
// XFDF annotation interchange (Adobe's XML forms/annotation format).
//
// Export writes every shown annotation with its stored page-space geometry
// (bottom-left origin, unrotated), so a round trip is exact whatever the
// page rotation. Import is tolerant of namespaces, attribute order/quotes,
// entities and CDATA (via the crate's quick-xml DOM), skips annotations for
// pages outside the document and ones with unusable geometry, and replaces
// an existing annotation whose /NM matches an imported `name` (Acrobat's
// merge behaviour). Only malformed XML or a missing <annots> element errors.

use crate::xml::Node as XmlNode;

fn xf_num(v: f32) -> String {
    if v == v.trunc() && v.abs() < 1e7 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn xf_nums(v: &[f32]) -> String {
    v.iter().map(|x| xf_num(*x)).collect::<Vec<_>>().join(",")
}

fn xf_color(c: u32) -> String {
    format!("#{:06X}", c & 0xFF_FFFF)
}

const XF_FLAGS: [(i64, &str); 10] = [(1, "invisible"), (2, "hidden"), (4, "print"), (8, "nozoom"), (16, "norotate"), (32, "noview"), (64, "readonly"), (128, "locked"), (256, "togglenoview"), (512, "lockedcontents")];

fn xf_flag_names(f: i64) -> String {
    XF_FLAGS.iter().filter(|(b, _)| f & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(",")
}

fn xf_parse_flags(s: &str) -> Option<i64> {
    if let Ok(n) = s.trim().parse::<i64>() {
        return Some(n);
    }
    let mut f = 0i64;
    for part in s.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()) {
        match XF_FLAGS.iter().find(|(_, n)| n.eq_ignore_ascii_case(part)) {
            Some((b, _)) => f |= b,
            None => return None,
        }
    }
    Some(f)
}

/// Exports all shown annotations of the document as an XFDF string.
pub fn export_xfdf(bytes: &[u8]) -> Result<String, String> {
    let doc = load(bytes)?;
    let esc = crate::xml::esc;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n<annots>\n");
    for (page, pid) in doc.get_pages().values().enumerate() {
        for (_, d, st) in shown_annots(&doc, *pid) {
            let elem = match st.as_slice() {
                b"Text" => "text",
                b"Highlight" => "highlight",
                b"Underline" => "underline",
                b"StrikeOut" => "strikeout",
                b"Squiggly" => "squiggly",
                b"Ink" => "ink",
                b"Line" => "line",
                b"Square" => "square",
                b"Circle" => "circle",
                b"FreeText" => "freetext",
                b"Stamp" => "stamp",
                b"Polygon" => "polygon",
                b"PolyLine" => "polyline",
                b"Caret" => "caret",
                _ => continue,
            };
            let n = |key: &[u8]| nums(&doc, &d, key);
            let s = |key: &[u8]| string_of(&doc, &d, key);
            // Shapes/text/stamps export their own box (Rect minus /RD padding) so re-import rebuilds the same box;
            // everything else exports the stored Rect verbatim.
            let rect = if matches!(elem, "square" | "circle" | "freetext" | "stamp") { inner_rect(&doc, &d) } else { rect4(&n(b"Rect")) }
                .or_else(|| {
                    let g = [n(b"QuadPoints"), n(b"Vertices"), n(b"L")].into_iter().find(|v| v.len() >= 2)?;
                    let (mut a, mut b) = ([f32::MAX, f32::MAX], [f32::MIN, f32::MIN]);
                    for c in g.chunks_exact(2) {
                        a = [a[0].min(c[0]), a[1].min(c[1])];
                        b = [b[0].max(c[0]), b[1].max(c[1])];
                    }
                    Some([a[0], a[1], b[0], b[1]])
                });
            let Some(rect) = rect else { continue };
            let mut at = format!("page=\"{page}\" rect=\"{}\"", xf_nums(&rect));
            let da = s(b"DA");
            let color = if elem == "freetext" { parse_da(&da).0.or_else(|| to_rgb(&n(b"C"))) } else { to_rgb(&n(b"C")) };
            if let Some(c) = color {
                at += &format!(" color=\"{}\"", xf_color(c));
            }
            let interior = to_rgb(&n(b"IC")).or_else(|| (elem == "freetext").then(|| to_rgb(&n(b"C"))).flatten());
            if let Some(c) = interior {
                if elem != "freetext" || Some(c) != color {
                    at += &format!(" interior-color=\"{}\"", xf_color(c));
                }
            }
            if let Some(ca) = d.get(b"CA").ok().and_then(|o| number(deref(&doc, o))).filter(|v| v.is_finite()) {
                at += &format!(" opacity=\"{}\"", xf_num(ca.clamp(0.0, 1.0)));
            }
            let fl = xf_flag_names(flags(&doc, &d));
            if !fl.is_empty() {
                at += &format!(" flags=\"{fl}\"");
            }
            for (attr, key) in [("name", &b"NM"[..]), ("title", b"T"), ("subject", b"Subj"), ("date", b"M"), ("creationdate", b"CreationDate")] {
                let v = s(key);
                if !v.is_empty() {
                    at += &format!(" {attr}=\"{}\"", esc(&v));
                }
            }
            let width = d.get(b"BS").ok().map(|o| deref(&doc, o)).and_then(|o| o.as_dict().ok()).and_then(|bs| bs.get(b"W").ok()).and_then(|o| number(deref(&doc, o))).or_else(|| n(b"Border").get(2).copied());
            if let Some(w) = width.filter(|w| w.is_finite()) {
                if matches!(elem, "ink" | "line" | "square" | "circle" | "freetext" | "polygon" | "polyline") {
                    at += &format!(" width=\"{}\"", xf_num(w.max(0.0)));
                }
            }
            if matches!(elem, "text" | "stamp") {
                let icon = String::from_utf8_lossy(&name_of(&doc, &d, b"Name")).into_owned();
                if !icon.is_empty() {
                    at += &format!(" icon=\"{}\"", esc(&icon));
                }
            }
            let mut kids = String::new();
            match elem {
                "highlight" | "underline" | "strikeout" | "squiggly" => {
                    let q = n(b"QuadPoints");
                    if q.len() >= 8 {
                        at += &format!(" quads=\"{}\"", xf_nums(&q[..q.len() / 8 * 8]));
                    }
                }
                "line" => {
                    let l = n(b"L");
                    if l.len() >= 4 {
                        at += &format!(" start=\"{}\" end=\"{}\"", xf_nums(&l[..2]), xf_nums(&l[2..4]));
                    }
                    if let Ok(Object::Array(le)) = d.get(b"LE").map(|o| deref(&doc, o)) {
                        for (attr, i) in [("head", 0), ("tail", 1)] {
                            if let Some(Object::Name(v)) = le.get(i) {
                                at += &format!(" {attr}=\"{}\"", esc(&String::from_utf8_lossy(v)));
                            }
                        }
                    }
                }
                "ink" => {
                    if let Ok(Object::Array(strokes)) = d.get(b"InkList").map(|o| deref(&doc, o)) {
                        let mut gs = String::new();
                        for s in strokes.iter().take(1000) {
                            if let Object::Array(v) = deref(&doc, s) {
                                let v: Vec<f32> = v.iter().take(MAX_NUMS).filter_map(|o| number(deref(&doc, o))).filter(|x| x.is_finite()).collect();
                                if v.len() >= 2 {
                                    gs += &format!("<gesture>{}</gesture>", v.chunks_exact(2).map(|c| xf_nums(c)).collect::<Vec<_>>().join(";"));
                                }
                            }
                        }
                        if !gs.is_empty() {
                            kids += &format!("<inklist>{gs}</inklist>");
                        }
                    }
                }
                "polygon" | "polyline" => {
                    let v = n(b"Vertices");
                    if v.len() >= 4 {
                        kids += &format!("<vertices>{}</vertices>", v.chunks_exact(2).map(|c| xf_nums(c)).collect::<Vec<_>>().join(";"));
                    }
                    if let Ok(Object::Array(le)) = d.get(b"LE").map(|o| deref(&doc, o)) {
                        for (attr, i) in [("head", 0), ("tail", 1)] {
                            if let Some(Object::Name(v)) = le.get(i) {
                                at += &format!(" {attr}=\"{}\"", esc(&String::from_utf8_lossy(v)));
                            }
                        }
                    }
                }
                "freetext" => {
                    let cl = n(b"CL");
                    if name_of(&doc, &d, b"IT") == b"FreeTextCallout" || cl.len() >= 4 {
                        at += " intent=\"FreeTextCallout\"";
                        if cl.len() >= 4 {
                            at += &format!(" callout=\"{}\"", xf_nums(&cl[..cl.len().min(6) / 2 * 2]));
                        }
                    }
                    if let Some(q) = d.get(b"Q").ok().and_then(|o| number(deref(&doc, o))) {
                        at += &format!(" text-align=\"{}\"", ["left", "center", "right"][(q as i64).clamp(0, 2) as usize]);
                    }
                }
                _ => {}
            }
            let contents = s(b"Contents");
            if !contents.is_empty() {
                kids = format!("<contents>{}</contents>", esc(&contents)) + &kids;
            }
            if elem == "freetext" {
                if !da.is_empty() {
                    kids += &format!("<defaultappearance>{}</defaultappearance>", esc(&da));
                }
                let ds = s(b"DS");
                if !ds.is_empty() {
                    kids += &format!("<defaultstyle>{}</defaultstyle>", esc(&ds));
                }
            }
            if kids.is_empty() {
                out += &format!("  <{elem} {at}/>\n");
            } else {
                out += &format!("  <{elem} {at}>{kids}</{elem}>\n");
            }
        }
    }
    out += "</annots>\n</xfdf>\n";
    Ok(out)
}

/// One annotation parsed from XFDF, geometry still in page space.
#[derive(Default)]
struct XAnnot {
    kind: String,
    page: Option<usize>,
    rect: Option<[f32; 4]>,
    name: String,
    title: String,
    subject: String,
    date: String,
    creation: String,
    color: Option<u32>,
    interior: Option<u32>,
    opacity: Option<f32>,
    flags: Option<i64>,
    width: Option<f32>,
    icon: String,
    head: String,
    tail: String,
    contents: String,
    quads: Vec<f32>,
    start: Option<(f32, f32)>,
    end: Option<(f32, f32)>,
    callout: Vec<f32>,
    gestures: Vec<Vec<f32>>,
    vertices: Vec<f32>,
    da: String,
    font_size: Option<f32>,
    align: Option<u8>,
}

fn xf_local(n: &XmlNode) -> String {
    n.name.rsplit(':').next().unwrap_or(&n.name).to_ascii_lowercase()
}

fn xf_attr<'a>(n: &'a XmlNode, k: &str) -> Option<&'a str> {
    n.attrs.iter().find(|(name, _)| name.rsplit(':').next().unwrap_or(name).eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
}

fn xf_floats(s: &str) -> Vec<f32> {
    s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|p| !p.is_empty()).filter_map(|p| p.parse::<f32>().ok()).filter(|v| v.is_finite()).take(MAX_NUMS).collect()
}

fn xf_parse_color(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#').or_else(|| (s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())).then_some(s)) {
        return match hex.len() {
            6 => u32::from_str_radix(hex, 16).ok(),
            3 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some(((v >> 8 & 15) * 17) << 16 | ((v >> 4 & 15) * 17) << 8 | (v & 15) * 17)
            }
            _ => None,
        };
    }
    let v = xf_floats(s);
    (v.len() == 3).then(|| to_rgb(&v)).flatten()
}

fn xf_parse_annot(n: &XmlNode) -> XAnnot {
    let a = |k: &str| xf_attr(n, k).unwrap_or_default().to_string();
    let child = |k: &str| n.children.iter().find(|c| xf_local(c) == k).map(|c| c.text.clone()).unwrap_or_default();
    let mut x = XAnnot {
        kind: xf_local(n),
        page: xf_attr(n, "page").and_then(|v| v.trim().parse().ok()),
        rect: xf_attr(n, "rect").map(xf_floats).and_then(|v| rect4(&v)),
        name: a("name"),
        title: a("title"),
        subject: a("subject"),
        date: a("date"),
        creation: a("creationdate"),
        color: xf_attr(n, "color").and_then(xf_parse_color),
        interior: xf_attr(n, "interior-color").and_then(xf_parse_color),
        opacity: xf_attr(n, "opacity").and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0)),
        flags: xf_attr(n, "flags").and_then(xf_parse_flags),
        width: xf_attr(n, "width").and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()),
        icon: a("icon"),
        head: a("head"),
        tail: a("tail"),
        contents: child("contents"),
        quads: xf_attr(n, "quads").map(xf_floats).unwrap_or_default(),
        start: xf_attr(n, "start").map(xf_floats).and_then(|v| (v.len() >= 2).then(|| (v[0], v[1]))),
        end: xf_attr(n, "end").map(xf_floats).and_then(|v| (v.len() >= 2).then(|| (v[0], v[1]))),
        callout: xf_attr(n, "callout").map(xf_floats).unwrap_or_default(),
        da: child("defaultappearance"),
        ..Default::default()
    };
    if x.callout.len() < 2 && xf_attr(n, "intent").map(|v| v.eq_ignore_ascii_case("FreeTextCallout")).unwrap_or(false) && x.kind == "freetext" {
        // Intent without a leader line: point at the box's own corner so it still imports as a callout.
        if let Some(r) = x.rect {
            x.callout = vec![r[2], r[1]];
        }
    }
    for c in &n.children {
        match xf_local(c).as_str() {
            "inklist" => {
                for g in c.children.iter().filter(|g| xf_local(g) == "gesture") {
                    let v = xf_floats(&g.text);
                    if v.len() >= 2 {
                        x.gestures.push(v[..v.len() / 2 * 2].to_vec());
                    }
                }
            }
            "vertices" => x.vertices = xf_floats(&c.text),
            _ => {}
        }
    }
    if x.vertices.is_empty() {
        x.vertices = xf_attr(n, "vertices").map(xf_floats).unwrap_or_default();
    }
    let ds = child("defaultstyle");
    x.font_size = xf_attr(n, "font-size").and_then(|v| v.trim().trim_end_matches("pt").parse().ok()).or_else(|| parse_da(&x.da).1).or_else(|| {
        ds.split(';').find_map(|p| p.trim().strip_prefix("font-size:")).and_then(|v| v.trim().trim_end_matches("pt").trim().parse().ok())
    });
    let align_s = xf_attr(n, "text-align").or_else(|| xf_attr(n, "align")).map(|v| v.to_string()).or_else(|| ds.split(';').find_map(|p| p.trim().strip_prefix("text-align:")).map(|v| v.trim().to_string()));
    x.align = align_s.and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
        "left" | "0" => Some(0),
        "center" | "centre" | "1" => Some(1),
        "right" | "2" => Some(2),
        _ => None,
    });
    x
}

/// Stamps the common XFDF fields onto a built/direct annotation dictionary.
fn xf_stamp(d: &mut Dictionary, x: &XAnnot, now: &str) {
    if !x.name.is_empty() {
        d.set("NM", pdf_text(&x.name));
    } else if d.get(b"NM").is_err() {
        d.set("NM", pdf_text(&unique_id()));
    }
    d.set("T", pdf_text(&x.title));
    if !x.subject.is_empty() {
        d.set("Subj", pdf_text(&x.subject));
    }
    d.set("M", Object::string_literal(if x.date.is_empty() { now.to_string() } else { x.date.clone() }));
    d.set("CreationDate", Object::string_literal(if x.creation.is_empty() { if x.date.is_empty() { now.to_string() } else { x.date.clone() } } else { x.creation.clone() }));
    d.set("F", x.flags.unwrap_or(4));
}

fn xf_le_name(s: &str) -> Object {
    let clean: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    Object::Name(if clean.is_empty() { b"None".to_vec() } else { clean.into_bytes() })
}

/// Imports XFDF annotations into the document, replacing same-`name` (/NM) ones. Returns the new PDF.
pub fn import_xfdf(bytes: &[u8], xfdf: &str) -> Result<Vec<u8>, String> {
    Ok(import_xfdf_counted(bytes, xfdf)?.0)
}

/// Like [import_xfdf], also returning how many annotations were added.
pub fn import_xfdf_counted(bytes: &[u8], xfdf: &str) -> Result<(Vec<u8>, usize), String> {
    let root = crate::xml::parse(xfdf.trim_start_matches('\u{feff}').as_bytes()).map_err(|e| format!("Malformed XFDF: {e}"))?;
    let annots_node = if xf_local(&root) == "annots" { Some(&root) } else { root.all_local("annots").into_iter().next() };
    let Some(annots_node) = annots_node else {
        return Err("Not an XFDF file: no <annots> element".into());
    };
    const KINDS: [&str; 14] = ["text", "highlight", "underline", "strikeout", "squiggly", "ink", "line", "square", "circle", "freetext", "stamp", "polygon", "polyline", "caret"];
    let mut items: Vec<XAnnot> = annots_node.children.iter().filter(|c| KINDS.contains(&xf_local(c).as_str())).take(MAX_ANNOTS).map(xf_parse_annot).collect();
    // Within the file, a later annotation with the same name replaces an earlier one.
    let mut seen = BTreeSet::new();
    items.reverse();
    items.retain(|x| x.name.is_empty() || seen.insert(x.name.clone()));
    items.reverse();

    let mut doc = load(bytes)?;
    let page_ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    // Replace existing annotations whose /NM an imported one reuses.
    let names: BTreeSet<&str> = items.iter().map(|x| x.name.as_str()).filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        for pid in &page_ids {
            let gone: BTreeSet<usize> = annots_of(&doc, *pid)
                .iter()
                .enumerate()
                .filter(|(_, a)| matches!(deref(&doc, a), Object::Dictionary(d) if names.contains(string_of(&doc, d, b"NM").as_str())))
                .map(|(i, _)| i)
                .collect();
            if !gone.is_empty() {
                remove_from_page(&mut doc, *pid, &gone)?;
            }
        }
    }

    let now = pdf_date();
    let mut frames: BTreeMap<usize, Frame> = BTreeMap::new();
    let mut page_annots: BTreeMap<usize, Vec<Object>> = BTreeMap::new();
    let mut added = 0usize;
    for x in &items {
        let Some(page) = x.page.filter(|p| *p < page_ids.len()) else { continue };
        let pid = page_ids[page];
        if let std::collections::btree_map::Entry::Vacant(e) = frames.entry(page) {
            e.insert(Frame::of(&doc, &flat_page(&doc, pid)?));
        }
        let fr = frames[&page];
        let frac_rect = x.rect.map(|r| fr.shown_rect(r));
        let base = NewAnnot {
            width: x.width.unwrap_or(1.0),
            rgb: x.color.unwrap_or(0),
            fill: x.interior,
            opacity: x.opacity.unwrap_or(1.0),
            text: x.contents.clone(),
            ..Default::default()
        };
        let built: Option<Dictionary> = match x.kind.as_str() {
            "ink" | "line" | "square" | "circle" | "freetext" | "stamp" => {
                let mut n = base.clone();
                match x.kind.as_str() {
                    "ink" => {
                        n.kind = AnnotKind::Ink;
                        for g in &x.gestures {
                            n.stroke_lens.push((g.len() / 2) as u32);
                            for c in g.chunks_exact(2) {
                                let (fx, fy) = fr.frac(c[0], c[1]);
                                n.points.extend([fx, fy]);
                            }
                        }
                    }
                    "line" => {
                        n.kind = AnnotKind::Line;
                        let ends = match (x.start, x.end, x.rect) {
                            (Some(a), Some(b), _) => Some((a, b)),
                            (_, _, Some(r)) => Some(((r[0], r[1]), (r[2], r[3]))),
                            _ => None,
                        };
                        let Some((a, b)) = ends else { continue };
                        for p in [a, b] {
                            let (fx, fy) = fr.frac(p.0, p.1);
                            n.points.extend([fx, fy]);
                        }
                        n.arrow_start = x.head.to_ascii_lowercase().contains("arrow");
                        n.arrow_end = x.tail.to_ascii_lowercase().contains("arrow");
                    }
                    "square" | "circle" => {
                        n.kind = if x.kind == "square" { AnnotKind::Square } else { AnnotKind::Circle };
                        let Some(r) = frac_rect else { continue };
                        n.rect = r;
                    }
                    "freetext" => {
                        let Some(r) = frac_rect else { continue };
                        n.rect = r;
                        n.rgb = x.color.or_else(|| parse_da(&x.da).0).unwrap_or(0);
                        n.width = x.width.unwrap_or(if x.callout.len() >= 2 { 1.0 } else { 0.0 });
                        n.font_size = x.font_size.unwrap_or(12.0);
                        n.align = x.align.unwrap_or(0);
                        if x.callout.len() >= 2 {
                            n.kind = AnnotKind::Callout;
                            let (fx, fy) = fr.frac(x.callout[0], x.callout[1]);
                            n.points = vec![fx, fy];
                        } else {
                            n.kind = AnnotKind::FreeText;
                        }
                    }
                    _ => {
                        n.kind = AnnotKind::Stamp;
                        let Some(r) = frac_rect else { continue };
                        n.rect = r;
                        n.label = if !x.icon.is_empty() { x.icon.clone() } else if !x.contents.is_empty() { x.contents.clone() } else { "Draft".into() };
                    }
                }
                match build(&mut doc, &fr, &n, &x.title, &now) {
                    Ok(mut d) => {
                        if x.kind == "line" && (!x.head.is_empty() || !x.tail.is_empty()) {
                            d.set("LE", Object::Array(vec![xf_le_name(&x.head), xf_le_name(&x.tail)]));
                        }
                        Some(d)
                    }
                    Err(_) => None,
                }
            }
            _ => {
                // Markup, notes, polygons and carets: dictionary directly from page-space geometry (no appearance;
                // readers and our viewer draw these from QuadPoints/Vertices/Rect).
                let subtype = match x.kind.as_str() {
                    "text" => "Text",
                    "highlight" => "Highlight",
                    "underline" => "Underline",
                    "strikeout" => "StrikeOut",
                    "squiggly" => "Squiggly",
                    "polygon" => "Polygon",
                    "polyline" => "PolyLine",
                    _ => "Caret",
                };
                let bounds_of = |v: &[f32]| -> Option<[f32; 4]> {
                    if v.len() < 2 {
                        return None;
                    }
                    let (mut a, mut b) = ([f32::MAX, f32::MAX], [f32::MIN, f32::MIN]);
                    for c in v.chunks_exact(2) {
                        a = [a[0].min(c[0]), a[1].min(c[1])];
                        b = [b[0].max(c[0]), b[1].max(c[1])];
                    }
                    Some([a[0] - 1.0, a[1] - 1.0, b[0] + 1.0, b[1] + 1.0])
                };
                let rect = x.rect.or_else(|| bounds_of(&x.quads)).or_else(|| bounds_of(&x.vertices));
                let Some(rect) = rect else { continue };
                if matches!(x.kind.as_str(), "polygon" | "polyline") && x.vertices.len() < 4 {
                    continue;
                }
                let mut d = dictionary! { "Type" => "Annot", "Subtype" => subtype, "Rect" => arr(&rect) };
                let color = x.color.or(match x.kind.as_str() {
                    "highlight" => Some(0xFFD933),
                    "text" => Some(0xFFD133),
                    _ => None,
                });
                if let Some(c) = color {
                    d.set("C", col_obj(c));
                }
                if let Some(c) = x.interior {
                    d.set("IC", col_obj(c));
                }
                if let Some(op) = x.opacity {
                    d.set("CA", op);
                }
                if !x.contents.is_empty() {
                    d.set("Contents", pdf_text(&x.contents));
                }
                match x.kind.as_str() {
                    "highlight" | "underline" | "strikeout" | "squiggly" => {
                        let q = if x.quads.len() >= 8 {
                            x.quads[..x.quads.len() / 8 * 8].to_vec()
                        } else {
                            vec![rect[0], rect[3], rect[2], rect[3], rect[0], rect[1], rect[2], rect[1]]
                        };
                        d.set("QuadPoints", arr(&q));
                    }
                    "polygon" | "polyline" => {
                        d.set("Vertices", arr(&x.vertices[..x.vertices.len() / 2 * 2]));
                        d.set("BS", dictionary! { "W" => x.width.unwrap_or(1.0), "S" => "S" });
                        if x.kind == "polyline" && (!x.head.is_empty() || !x.tail.is_empty()) {
                            d.set("LE", Object::Array(vec![xf_le_name(&x.head), xf_le_name(&x.tail)]));
                        }
                    }
                    "text" => {
                        d.set("Name", Object::Name(if x.icon.is_empty() { b"Comment".to_vec() } else { x.icon.bytes().filter(|b| b.is_ascii_alphanumeric()).collect() }));
                        d.set("Open", false);
                    }
                    _ => {}
                }
                Some(d)
            }
        };
        let Some(mut d) = built else { continue };
        xf_stamp(&mut d, x, &now);
        d.set("P", Object::Reference(pid));
        let list = page_annots.entry(page).or_insert_with(|| annots_of(&doc, pid));
        if list.len() >= MAX_ANNOTS {
            continue;
        }
        list.push(Object::Reference(doc.add_object(d)));
        added += 1;
    }
    for (page, list) in page_annots {
        set_annots(&mut doc, page_ids[page], list);
    }
    Ok((save(doc)?, added))
}
