//! The controls of a dialog in lines and columns.
//!
//! The places in a file are for a wide window and a mouse. On a narrow screen the controls stand under each other, each as high as a
//! finger needs, but those that stand side by side in the file (a name and its field, a list and its buttons) stay side by side.

use super::dialog::{Control, Dialog, Kind};

/// A control, or a group of some that stand side by side or under each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The piece that holds this one, by its place in the list; it comes before it.
    pub parent: Option<usize>,
    /// Of a group: its pieces stand side by side. A control that holds others has them under each other.
    pub across: bool,
    /// The left side and the width, as parts of the width of what holds it.
    pub from: f32,
    pub share: f32,
    pub control: Option<usize>,
}

#[derive(Clone, Copy)]
struct Box4 {
    i: usize,
    x: i64,
    y: i64,
    r: i64,
    b: i64,
}

impl Box4 {
    fn holds(&self, o: &Box4) -> bool {
        self.x <= o.x && self.y <= o.y && self.r >= o.r && self.b >= o.b && (self.r - self.x) * (self.b - self.y) > (o.r - o.x) * (o.b - o.y)
    }
}

/// The controls that show now.
pub fn flow(d: &Dialog) -> Vec<Piece> {
    let mut out = Vec::new();
    let l: Vec<usize> = (0..d.controls.len()).filter(|i| d.controls[*i].parent.is_none()).collect();
    place(d, &l, None, (0, i64::from(d.w)), &mut out, 0);
    out
}

/// What a control holds: its own controls, or those of its pages.
fn held(d: &Dialog, i: usize) -> Vec<usize> {
    let of = |p: usize| (0..d.controls.len()).filter(move |k| d.controls[*k].parent == Some(p) && *k != p);
    of(i).flat_map(|k| if d.controls[k].kind == Kind::Page { if d.shows(k) { of(k).collect() } else { vec![] } } else { vec![k] }).collect()
}

fn place(d: &Dialog, l: &[usize], parent: Option<usize>, span: (i64, i64), out: &mut Vec<Piece>, deep: u8) {
    let boxes: Vec<Box4> = l
        .iter()
        .filter(|i| d.shows(**i) && d.controls[**i].kind != Kind::Page)
        .map(|i| {
            let Control { x, y, w, h, .. } = &d.controls[*i];
            let (x, y) = (i64::from(*x), i64::from(*y));
            Box4 { i: *i, x, y, r: x + i64::from((*w).max(1)), b: y + i64::from((*h).max(1)) }
        })
        .collect();
    if boxes.is_empty() || deep > 16 {
        return;
    }
    // A control that goes over the side of the dialog makes it wider.
    let span = (boxes.iter().map(|b| b.x).min().unwrap_or(0).min(span.0), boxes.iter().map(|b| b.r).max().unwrap_or(1).max(span.1));
    rows(d, boxes, parent, span, out, deep);
}

/// Groups of boxes with a free line between them, in the order on the screen. Boxes that touch a little count as apart.
fn apart(mut l: Vec<Box4>, side: impl Fn(&Box4) -> (i64, i64)) -> Vec<Vec<Box4>> {
    l.sort_by_key(|b| (side(b).0, b.i));
    let mut out: Vec<Vec<Box4>> = Vec::new();
    let mut end = i64::MIN;
    for b in l {
        let (a, e) = side(&b);
        let free = end == i64::MIN || a >= end - (e - a) / 4;
        end = end.max(e);
        match out.last_mut() {
            Some(g) if !free => g.push(b),
            _ => out.push(vec![b]),
        }
    }
    out
}

fn put(out: &mut Vec<Piece>, parent: Option<usize>, span: (i64, i64), at: (i64, i64), control: Option<usize>, across: bool) -> usize {
    let wide = (span.1 - span.0).max(1) as f64;
    let from = (((at.0 - span.0) as f64) / wide).clamp(0.0, 1.0);
    let share = (((at.1 - at.0) as f64) / wide).clamp(0.01, 1.0);
    let from = from.min(1.0 - share);
    out.push(Piece { parent, across, from: from as f32, share: share as f32, control });
    out.len() - 1
}

/// Puts a control with what it holds.
fn leaf(d: &Dialog, b: &Box4, parent: Option<usize>, span: (i64, i64), out: &mut Vec<Piece>, deep: u8) -> usize {
    let at = put(out, parent, span, (b.x, b.r), Some(b.i), false);
    place(d, &held(d, b.i), Some(at), (0, b.r - b.x), out, deep + 1);
    at
}

fn rows(d: &Dialog, l: Vec<Box4>, parent: Option<usize>, span: (i64, i64), out: &mut Vec<Piece>, deep: u8) {
    for g in apart(l, |b| (b.y, b.b)) {
        if let [b] = g[..] {
            leaf(d, &b, parent, span, out, deep);
            continue;
        }
        let columns = apart(g.clone(), |b| (b.x, b.r));
        if columns.len() > 1 && deep < 16 {
            let row = put(out, parent, span, span, None, true);
            for c in columns {
                if let [b] = c[..] {
                    leaf(d, &b, Some(row), span, out, deep);
                } else {
                    group(d, c, Some(row), span, out, deep);
                }
            }
        } else if let Some(k) = g.iter().position(|a| matches!(d.controls[a.i].kind, Kind::Frame | Kind::Picture | Kind::Label) && g.iter().all(|o| o.i == a.i || a.holds(o))) {
            // One stands behind all of the others.
            let b = g[k];
            let at = leaf(d, &b, parent, span, out, deep);
            let rest = g.into_iter().filter(|o| o.i != b.i).collect();
            rows(d, rest, Some(at), (b.x, b.r), out, deep + 1);
        } else {
            // They stand over each other: one after the other, so that each can be used.
            let (x, r) = sides(&g);
            let at = put(out, parent, span, (x, r), None, false);
            let mut g = g;
            g.sort_by_key(|b| (b.y, b.x, b.i));
            for b in g {
                leaf(d, &b, Some(at), (x, r), out, deep);
            }
        }
    }
}

fn sides(l: &[Box4]) -> (i64, i64) {
    (l.iter().map(|b| b.x).min().unwrap_or(0), l.iter().map(|b| b.r).max().unwrap_or(1))
}

fn group(d: &Dialog, l: Vec<Box4>, parent: Option<usize>, span: (i64, i64), out: &mut Vec<Piece>, deep: u8) {
    let at = sides(&l);
    let g = put(out, parent, span, at, None, false);
    rows(d, l, Some(g), at, out, deep + 1);
}
