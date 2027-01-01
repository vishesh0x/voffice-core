//! Draws the charts of documents, sheets and slides as lines, areas and text ([`Op`]), so that a chart looks the same in each of
//! them and in each app. An app only says how wide and how high its letters are, and draws the commands.

use crate::metafile::{Fill, Line, Op, Words as Letter};
use crate::plot::{shown, Axis, Group, Ink, Kind, Labels, Legend, Letters, Mark, Plot, Series, Stroke};
use crate::slides::geom::PathCmd;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};

/// The letters of one piece of text. An empty name is the usual font of the app.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Font {
    pub name: String,
    /// Points.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
}

/// What an app knows of its letters, in points.
pub trait Measure {
    /// The width of each text in one line.
    fn widths(&self, texts: &[String], f: &Font) -> Vec<f64>;
    /// The height of a line.
    fn height(&self, f: &Font) -> f64;
}

/// Text in its lines, with the width of each.
#[derive(Clone, Debug)]
struct Layout {
    lines: Vec<(String, f64)>,
    font: Font,
    w: f64,
    h: f64,
    /// Each line stands in the middle of this width.
    center: Option<f64>,
}

/// How text goes on more lines: at most so many, and also inside of a word.
#[derive(Clone, Copy)]
struct Fold {
    width: f64,
    lines: usize,
    letters: bool,
}

fn size_of(l: &Layout) -> (f64, f64) {
    (l.w, l.h)
}

fn mix(a: u32, b: u32, t: f64) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (f64::from((a >> s) & 0xFF), f64::from((b >> s) & 0xFF));
        ((x + (y - x) * t.clamp(0.0, 1.0)).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Collects the commands. It works as the drawing tools of most systems do: a path, then its area or its line.
struct Pen<'a> {
    measure: &'a dyn Measure,
    ops: RefCell<Vec<Op>>,
    path: RefCell<Vec<PathCmd>>,
    color: Cell<u32>,
    width: Cell<f64>,
    dash: RefCell<Vec<f32>>,
    round: Cell<bool>,
    clips: RefCell<Vec<Vec<PathCmd>>>,
    known: RefCell<HashMap<(String, String, u64, bool, bool), f64>>,
}

impl<'a> Pen<'a> {
    fn new(measure: &'a dyn Measure) -> Pen<'a> {
        Pen { measure, ops: Default::default(), path: Default::default(), color: Cell::new(0xFF00_0000), width: Cell::new(1.0), dash: Default::default(), round: Cell::new(false), clips: Default::default(), known: Default::default() }
    }

    fn color(&self, c: u32) {
        self.color.set(c);
    }

    fn set_line_width(&self, w: f64) {
        self.width.set(w);
    }

    fn set_dash(&self, d: &[f64], _from: f64) {
        *self.dash.borrow_mut() = d.iter().map(|d| *d as f32).collect();
    }

    fn round(&self, on: bool) {
        self.round.set(on);
    }

    fn new_path(&self) {
        self.path.borrow_mut().clear();
    }

    fn step(&self, c: PathCmd) {
        self.path.borrow_mut().push(c);
    }

    fn move_to(&self, x: f64, y: f64) {
        self.step(PathCmd::Move(x as f32, y as f32));
    }

    /// A line; the first step of a figure only goes there.
    fn line_to(&self, x: f64, y: f64) {
        let start = matches!(self.path.borrow().last(), None | Some(PathCmd::Close));
        self.step(if start { PathCmd::Move(x as f32, y as f32) } else { PathCmd::Line(x as f32, y as f32) });
    }

    fn curve_to(&self, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) {
        self.step(PathCmd::Cubic(a as f32, b as f32, c as f32, d as f32, x as f32, y as f32));
    }

    fn close_path(&self) {
        self.step(PathCmd::Close);
    }

    fn rectangle(&self, x: f64, y: f64, w: f64, h: f64) {
        self.move_to(x, y);
        self.line_to(x + w, y);
        self.line_to(x + w, y + h);
        self.line_to(x, y + h);
        self.close_path();
    }

    /// An arc from one angle to another, in parts of at most a quarter of a turn.
    fn bend(&self, x: f64, y: f64, r: f64, from: f64, to: f64) {
        self.line_to(x + r * from.cos(), y + r * from.sin());
        let n = ((to - from).abs() / FRAC_PI_2 - 1e-9).ceil().clamp(1.0, 64.0);
        let step = (to - from) / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan() * r;
        for i in 0..n as usize {
            let (a, b) = (from + i as f64 * step, from + (i + 1) as f64 * step);
            let (p, q) = ((x + r * a.cos(), y + r * a.sin()), (x + r * b.cos(), y + r * b.sin()));
            self.curve_to(p.0 - k * a.sin(), p.1 + k * a.cos(), q.0 + k * b.sin(), q.1 - k * b.cos(), q.0, q.1);
        }
    }

    fn arc(&self, x: f64, y: f64, r: f64, from: f64, to: f64) {
        self.bend(x, y, r, from, to);
    }

    fn arc_negative(&self, x: f64, y: f64, r: f64, from: f64, to: f64) {
        self.bend(x, y, r, from, to);
    }

    fn fill_preserve(&self) {
        let path = self.path.borrow().clone();
        if self.color.get() >> 24 != 0 && !path.is_empty() {
            self.ops.borrow_mut().push(Op::Shape { path, even_odd: false, fill: Some(Fill::Solid(self.color.get())), line: None });
        }
    }

    fn fill(&self) {
        self.fill_preserve();
        self.new_path();
    }

    fn stroke(&self) {
        let path = self.path.take();
        if self.color.get() >> 24 != 0 && !path.is_empty() {
            let line = Line { color: self.color.get(), width: self.width.get() as f32, dash: self.dash.borrow().clone(), round: self.round.get() };
            self.ops.borrow_mut().push(Op::Shape { path, even_odd: false, fill: None, line: Some(line) });
        }
    }

    fn fill_rect(&self, x: f64, y: f64, w: f64, h: f64, c: u32) {
        if w > 0.0 && h > 0.0 {
            self.new_path();
            self.color(c);
            self.rectangle(x, y, w, h);
            self.fill();
        }
    }

    fn frame_rect(&self, x: f64, y: f64, w: f64, h: f64, width: f64, c: u32) {
        self.new_path();
        self.color(c);
        self.set_line_width(width);
        self.rectangle(x, y, w, h);
        self.stroke();
    }

    fn segment(&self, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, c: u32) {
        self.new_path();
        self.color(c);
        self.set_line_width(width);
        self.move_to(x0, y0);
        self.line_to(x1, y1);
        self.stroke();
    }

    /// Runs `f`, and takes the clip areas that it made away.
    fn saved(&self, f: impl FnOnce(&Pen)) {
        let n = self.clips.borrow().len();
        f(self);
        let mut clips = self.clips.borrow_mut();
        if clips.len() > n {
            clips.truncate(n);
            let mut ops = self.ops.borrow_mut();
            ops.push(Op::Unclip);
            ops.extend(clips.iter().map(|p| Op::Clip { path: p.clone(), even_odd: false }));
        }
    }

    fn clip(&self) {
        let path = self.path.take();
        self.clips.borrow_mut().push(path.clone());
        self.ops.borrow_mut().push(Op::Clip { path, even_odd: false });
    }

    /// The widths of texts; the app is asked only for those that are new, all at once.
    fn widths(&self, texts: &[String], f: &Font) -> Vec<f64> {
        let key = |t: &String| (t.clone(), f.name.clone(), f.size.to_bits(), f.bold, f.italic);
        let mut known = self.known.borrow_mut();
        let new: Vec<String> = texts.iter().filter(|t| !t.is_empty() && !known.contains_key(&key(t))).cloned().collect();
        if !new.is_empty() {
            for (t, w) in new.iter().zip(self.measure.widths(&new, f)) {
                known.insert(key(t), if w.is_finite() { w.max(0.0) } else { 0.0 });
            }
        }
        texts.iter().map(|t| known.get(&key(t)).copied().unwrap_or(0.0)).collect()
    }

    fn width(&self, t: &str, f: &Font) -> f64 {
        self.widths(&[t.to_string()], f).first().copied().unwrap_or(0.0)
    }

    /// The first letters of `t` that are not wider than `max`.
    fn fits<'t>(&self, t: &'t str, end: &str, f: &Font, max: f64) -> &'t str {
        let cuts: Vec<usize> = t.char_indices().map(|c| c.0).chain([t.len()]).collect();
        let n = cuts.partition_point(|c| self.width(&format!("{}{end}", &t[..*c]), f) <= max);
        &t[..cuts[n.saturating_sub(1)]]
    }

    fn layout(&self, text: &str, f: &Font, fold: Option<Fold>) -> Layout {
        let mut lines: Vec<String> = Vec::new();
        // More words than a chart can show do not need a place.
        let text: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).take(2000).collect();
        for part in text.split('\n') {
            let Some(fold) = fold.filter(|o| o.lines > 1 && self.width(part, f) > o.width) else {
                lines.push(part.to_string());
                continue;
            };
            let mut line = String::new();
            for word in part.split(' ') {
                let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.width(&next, f) <= fold.width {
                    line = next;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let mut rest = word;
                while fold.letters && self.width(rest, f) > fold.width && lines.len() <= fold.lines {
                    let first = rest.chars().next().map_or(0, char::len_utf8);
                    let n = self.fits(rest, "", f, fold.width).len().max(first);
                    lines.push(rest[..n].to_string());
                    rest = &rest[n..];
                }
                line = rest.to_string();
            }
            lines.push(line);
        }
        if let Some(o) = fold {
            let more = lines.len() > o.lines;
            lines.truncate(o.lines.max(1));
            let n = lines.len();
            for (i, l) in lines.iter_mut().enumerate() {
                if (more && i + 1 == n) || self.width(l, f) > o.width {
                    *l = format!("{}…", self.fits(l, "…", f, o.width).trim_end());
                }
            }
        }
        let widths = self.widths(&lines, f);
        let w = widths.iter().copied().fold(0.0, f64::max);
        let h = self.measure.height(f).clamp(0.0, 10_000.0) * lines.len() as f64;
        Layout { lines: lines.into_iter().zip(widths).collect(), font: f.clone(), w, h, center: fold.filter(|o| o.lines > 1).map(|o| o.width) }
    }

    /// Shows text with its corner at (x, y).
    fn text(&self, x: f64, y: f64, l: &Layout) {
        self.text_turned(x, y, 0.0, 0.0, 0.0, l);
    }

    /// Shows text whose corner is (dx, dy) from the point (x, y), turned around that point.
    fn text_turned(&self, x: f64, y: f64, dx: f64, dy: f64, turn: f64, l: &Layout) {
        let (s, c) = turn.to_radians().sin_cos();
        let high = l.h / l.lines.len().max(1) as f64;
        for (i, (t, w)) in l.lines.iter().enumerate().filter(|(_, l)| !l.0.trim().is_empty()) {
            let (dx, dy) = (dx + l.center.map_or(0.0, |m| (m - w) / 2.0), dy + i as f64 * high);
            self.ops.borrow_mut().push(Op::Text(Letter {
                text: t.clone(),
                x: (x + dx * c - dy * s) as f32,
                y: (y + dx * s + dy * c) as f32,
                align: 0,
                hold: 1,
                size: l.font.size as f32,
                stretch: 1.0,
                turn: turn as f32,
                font: l.font.name.clone(),
                bold: l.font.bold,
                italic: l.font.italic,
                underline: false,
                strike: false,
                color: self.color.get(),
                steps: Vec::new(),
            }));
        }
    }
}

/// What the place of a chart gives to it.
#[derive(Clone, Copy)]
pub struct Style<'a> {
    /// The colour of text, and of lines (lighter) that have none of their own.
    pub ink: u32,
    pub font: Option<&'a str>,
    /// The size of text without one of its own, in points. None: it follows the size of the chart.
    pub size: Option<f64>,
    /// The ground and the line around a chart that says nothing about them.
    pub back: Option<u32>,
    pub frame: Option<u32>,
}

/// The series colours that Office uses.
const COLORS: [u32; 6] = [0xFF44_72C4, 0xFFED_7D31, 0xFFA5_A5A5, 0xFFFF_C000, 0xFF5B_9BD5, 0xFF70_AD47];
/// More places than this have no marks.
const MANY: usize = 60;

/// Round steps for an axis: about `n` of them over the range.
pub fn ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let span = (hi - lo).max(f64::MIN_POSITIVE);
    if !span.is_finite() {
        return vec![lo, hi];
    }
    let raw = span / n.max(1) as f64;
    let p = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * p).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * p);
    let (a, b) = ((lo / step + 1e-9).floor(), (hi / step - 1e-9).ceil());
    (0..=((b - a) as usize).min(50)).map(|i| (a + i as f64) * step).collect()
}

fn number(v: f64, step: f64) -> String {
    let a = v.abs();
    if a >= 1e9 {
        format!("{}B", crate::numfmt::fmt(v / 1e9))
    } else if a >= 1e6 {
        format!("{}M", crate::numfmt::fmt(v / 1e6))
    } else {
        let d = if step >= 1.0 { 0 } else { (-step.log10()).ceil().clamp(0.0, 8.0) as usize + usize::from((step * 10f64.powf((-step.log10()).ceil())).fract() > 0.01) };
        let t = crate::numfmt::fixed(v, d);
        // 0, 0.5, 1: no zeros that say nothing.
        if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t }
    }
}

/// Where each value starts and ends on the axis, series by series.
fn spans(series: &[Vec<f64>], stack: u8, n: usize) -> Vec<Vec<(f64, f64)>> {
    if stack == 0 {
        return series.iter().map(|s| s.iter().map(|v| (0.0, *v)).collect()).collect();
    }
    let mut up = vec![0.0; n];
    let mut down = vec![0.0; n];
    let whole: Vec<f64> = (0..n).map(|i| series.iter().filter_map(|s| s.get(i)).filter(|v| v.is_finite()).map(|v| v.abs()).sum()).collect();
    let mut out = Vec::new();
    for vals in series {
        let one = |(i, v): (usize, &f64)| {
            let v = if !v.is_finite() { 0.0 } else if stack == 2 { if whole[i] > 0.0 { v / whole[i] } else { 0.0 } } else { *v };
            let e = if v < 0.0 { &mut down[i] } else { &mut up[i] };
            let from = *e;
            *e += v;
            (from, *e)
        };
        out.push(vals.iter().enumerate().map(one).collect());
    }
    out
}

/// The scale of a value axis: its ends and its marks.
#[derive(Clone, Debug)]
struct Scale {
    lo: f64,
    hi: f64,
    marks: Vec<f64>,
    log: Option<f64>,
    turned: bool,
}

impl Scale {
    fn new(a: &Axis, lo: f64, hi: f64, n: usize) -> Scale {
        if let Some(b) = a.log {
            let low = a.min.filter(|v| *v > 0.0).unwrap_or(if lo > 0.0 { lo } else { 1.0 }).log(b).floor();
            let top = a.max.filter(|v| *v > 0.0).unwrap_or(hi.max(1.0)).log(b).ceil().max(low + 1.0);
            return Scale { lo: low, hi: top, marks: (0..=((top - low) as usize).min(60)).map(|i| b.powf(low + i as f64)).collect(), log: Some(b), turned: a.reversed };
        }
        // Values that are all far from 0 have an axis that starts near them, as in Office.
        let lo = if lo > 0.0 && hi > lo && (hi - lo) / hi.max(f64::MIN_POSITIVE) < 1.0 / 6.0 { lo - (hi - lo) / 2.0 } else { lo.min(0.0) };
        let hi = if hi < 0.0 && hi > lo && (hi - lo) / lo.abs().max(f64::MIN_POSITIVE) < 1.0 / 6.0 { hi - (lo - hi) / 2.0 } else { hi.max(0.0) };
        let (lo, hi) = (a.min.unwrap_or(lo), a.max.unwrap_or(hi));
        let hi = if hi <= lo { lo + 1.0 } else { hi };
        // A little room over the highest value.
        let room = if a.max.is_none() && hi > 0.0 { (hi - lo) * 0.05 } else { 0.0 };
        let mut marks = match a.step.filter(|s| (hi - lo) / s < 200.0) {
            Some(s) => {
                let from = if a.min.is_some() { lo } else { (lo / s).floor() * s };
                (0..=((hi + room - from) / s - 1e-9).ceil().max(1.0) as usize).map(|i| from + i as f64 * s).collect()
            }
            None => ticks(lo, hi + room, n),
        };
        if a.min.is_some() {
            marks.retain(|m| *m >= lo - 1e-9);
        }
        if a.max.is_some() {
            marks.retain(|m| *m <= hi + 1e-9);
        }
        let first = marks.first().copied().unwrap_or(lo);
        let last = marks.last().copied().unwrap_or(hi);
        Scale { lo: if a.min.is_some() { lo } else { first }, hi: if a.max.is_some() { hi } else { last.max(first + f64::MIN_POSITIVE) }, marks, log: None, turned: a.reversed }
    }

    /// The share of the axis (0 to 1) for a value.
    fn at(&self, v: f64) -> f64 {
        let v = match self.log { Some(b) => v.max(f64::MIN_POSITIVE).log(b), None => v };
        let s = ((v - self.lo) / (self.hi - self.lo)).clamp(-0.02, 1.02);
        if self.turned { 1.0 - s } else { s }
    }

    fn step(&self) -> f64 {
        self.marks.get(1).map_or(1.0, |t| (t - self.marks[0]).abs())
    }

    /// The value where the other axis stands.
    fn base(&self) -> f64 {
        if self.log.is_some() { self.marks[0] } else { 0f64.clamp(self.lo.min(self.hi), self.hi.max(self.lo)) }
    }
}

struct Painter<'a> {
    cr: &'a Pen<'a>,
    p: &'a Plot,
    s: Style<'a>,
    /// The size of text in points.
    size: f64,
    soft: u32,
}

/// The box of the plot.
#[derive(Clone, Copy, Debug)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Painter<'_> {
    fn font(&self, l: &Letters, usual: f64, bold: bool) -> Font {
        let all = &self.p.letters;
        let size = if l.size > 0.0 { f64::from(l.size) } else { usual };
        let name = l.font.as_deref().or(all.font.as_deref()).or(self.s.font).unwrap_or("");
        Font { name: name.to_string(), size, bold: l.bold.unwrap_or(bold), italic: l.italic }
    }

    fn lay(&self, text: &str, f: &Font) -> Layout {
        self.cr.layout(text, f, None)
    }

    /// One line of text, cut with "…" when it is wider than `max`.
    fn one_line(&self, text: &str, f: &Font, max: f64) -> Layout {
        let t = text.replace(['\n', '\r'], " ");
        let l = self.cr.layout(&t, f, None);
        if l.w > max { self.cr.layout(&t, f, Some(Fold { width: max.max(1.0), lines: 1, letters: false })) } else { l }
    }

    fn ink(&self, l: &Letters) -> u32 {
        l.color.or(self.p.letters.color).unwrap_or(self.s.ink)
    }

    fn usual(&self, i: usize) -> u32 {
        let l: &[u32] = if self.p.accents.is_empty() { &COLORS } else { &self.p.accents };
        let c = l[i % l.len()];
        // Each further round of colours is darker, then lighter.
        match i / l.len() % 4 {
            0 => c,
            1 => mix(c, 0xFF00_0000, 0.4),
            2 => mix(c, 0xFFFF_FFFF, 0.4),
            _ => mix(c, 0xFF00_0000, 0.2),
        }
    }

    fn area_color(&self, g: &Group, s: &Series, i: usize) -> Option<u32> {
        if let Some(c) = s.points.iter().find(|p| p.0 == i) {
            return Some(c.1);
        }
        if g.vary && (g.series.len() == 1 || matches!(g.kind, Kind::Pie | Kind::Doughnut)) && s.fill == Ink::Usual {
            return Some(self.usual(i));
        }
        s.fill.or(Some(self.usual(s.order)))
    }

    fn line_of(&self, s: &Series, width: f64) -> Option<Stroke> {
        s.line.or(Some(Stroke::default())).map(|l| Stroke { color: if l.color == 0 { self.usual(s.order) } else { l.color }, width: if l.width > 0.0 { l.width } else { width as f32 }, dash: l.dash })
    }

    fn stroke(&self, l: &Stroke) {
        let cr = self.cr;
        let w = f64::from(l.width).max(0.2);
        cr.color(l.color);
        cr.set_line_width(w);
        cr.set_dash(&l.dash.iter().map(|d| f64::from(*d) * w).collect::<Vec<_>>(), 0.0);
        cr.stroke();
        cr.set_dash(&[], 0.0);
    }

    /// A line of the frame or the axes; `color` when the file says nothing.
    fn rule(&self, l: &Ink<Stroke>, color: Option<u32>, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
        let usual = color.map(|color| Stroke { color, width: 0.75, dash: Vec::new() });
        if let Some(mut l) = l.or(usual) {
            if l.color == 0 {
                l.color = color.unwrap_or(self.soft);
            }
            if l.width == 0.0 {
                l.width = 0.75;
            }
            self.cr.move_to(x0, y0);
            self.cr.line_to(x1, y1);
            self.stroke(&l);
        }
    }

    /// Text turned by `turn` degrees whose middle is at (x, y).
    fn turned(&self, l: &Layout, x: f64, y: f64, turn: f64, color: u32) {
        self.cr.color(color);
        self.cr.text_turned(x, y, -l.w / 2.0, -l.h / 2.0, turn, l);
    }

    fn mark(&self, s: &Series, i: usize, x: f64, y: f64, color: u32, usual: Mark, size: f64) {
        let kind = if s.mark == Mark::Usual { usual } else { s.mark };
        let r = if s.mark_size > 0.0 { f64::from(s.mark_size) } else { size } / 2.0;
        let color = s.points.iter().find(|p| p.0 == i).map(|p| p.1).or(s.mark_fill.or(Some(color)));
        let Some(color) = color.filter(|_| kind != Mark::None) else { return };
        let cr = self.cr;
        cr.new_path();
        cr.color(color);
        match kind {
            Mark::Square => cr.rectangle(x - r, y - r, 2.0 * r, 2.0 * r),
            Mark::Diamond | Mark::Triangle => {
                cr.move_to(x, y - r);
                cr.line_to(x + r, if kind == Mark::Diamond { y } else { y + r });
                if kind == Mark::Diamond {
                    cr.line_to(x, y + r);
                }
                cr.line_to(x - r, if kind == Mark::Diamond { y } else { y + r });
                cr.close_path();
            }
            Mark::Cross | Mark::Plus | Mark::Dash => {
                if kind == Mark::Cross {
                    cr.segment(x - r, y - r, x + r, y + r, r * 0.35, color);
                    cr.segment(x - r, y + r, x + r, y - r, r * 0.35, color);
                } else {
                    cr.segment(x - r, y, x + r, y, r * 0.35, color);
                    if kind == Mark::Plus {
                        cr.segment(x, y - r, x, y + r, r * 0.35, color);
                    }
                }
                return;
            }
            _ => cr.arc(x, y, r, 0.0, TAU),
        }
        cr.fill();
    }

    /// The words of a data label.
    fn label(&self, l: &Labels, s: &Series, i: usize, v: f64, share: f64) -> String {
        let mut out: Vec<String> = Vec::new();
        if l.series {
            out.extend(s.name.texts().into_iter().next());
        }
        if l.category {
            out.extend(s.cats.texts().get(i).cloned());
        }
        if l.value {
            out.push(shown(v, if l.format.is_empty() || l.percent { &s.vals.format } else { &l.format }));
        }
        if l.percent {
            out.push(shown(share, if l.format.contains('%') { &l.format } else { "0%" }));
        }
        out.join("; ")
    }

    fn name(&self, s: &Series, k: usize) -> String {
        s.name.texts().into_iter().next().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Series {}", k + 1))
    }

    /// Draws the title, and gives the room under it.
    fn title(&self, mut a: Area, whole: Area) -> Area {
        let Some(t) = self.p.title.as_ref().filter(|t| !t.text.trim().is_empty()) else { return a };
        let d = self.font(&t.letters, self.size * if self.s.size.is_some() { 1.2 } else { 1.35 }, true);
        let mut l = self.cr.layout(t.text.trim(), &d, Some(Fold { width: whole.w * 0.9, lines: 3, letters: true }));
        let (_, h) = size_of(&l);
        self.cr.color(self.ink(&t.letters));
        match t.at {
            Some((x, y)) => {
                l.center = None;
                self.cr.text(whole.x + f64::from(x) * whole.w, whole.y + f64::from(y) * whole.h, &l);
            }
            None => self.cr.text(whole.x + whole.w * 0.05, a.y, &l),
        }
        a.y += h + self.size * 0.6;
        a.h -= h + self.size * 0.6;
        a
    }

    /// The names of the legend, with their colour, a line in place of a box, and the mark on it.
    fn names(&self) -> Vec<(String, Option<u32>, Option<Stroke>, Option<(&Series, Mark)>)> {
        let mut out = Vec::new();
        for g in &self.p.groups {
            if g.kind == Kind::Pie || g.kind == Kind::Doughnut || (g.vary && g.series.len() == 1 && matches!(g.kind, Kind::Column | Kind::Bar)) {
                let Some(s) = g.series.first() else { continue };
                let cats = s.cats.texts();
                let n = cats.len().max(s.vals.values.len());
                out.extend((0..n).map(|i| (cats.get(i).cloned().unwrap_or_else(|| (i + 1).to_string()), self.area_color(g, s, i), None, None)));
                continue;
            }
            let mut rows: Vec<_> = g
                .series
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let name = self.name(s, k);
                    if matches!(g.kind, Kind::Line | Kind::Scatter | Kind::Stock) || (g.kind == Kind::Radar && !g.filled) {
                        let usual = if g.kind == Kind::Stock { Mark::None } else { Mark::Circle };
                        let line = if g.kind == Kind::Stock && s.line == Ink::Usual { None } else { self.line_of(s, 2.25) };
                        (name, None, line, Some((s, usual)))
                    } else {
                        (name, s.fill.or(Some(self.usual(s.order))), None, None)
                    }
                })
                .collect();
            // Bars that lie on their side have their names in the order in which they stand.
            if g.kind == Kind::Bar && g.stack == 0 && !self.p.cat.reversed && self.p.legend.as_ref().is_some_and(|l| matches!(l.side.as_str(), "r" | "l" | "tr")) {
                rows.reverse();
            }
            out.extend(rows);
        }
        if let Some(l) = &self.p.legend {
            let mut i = 0;
            out.retain(|_| {
                i += 1;
                !l.gone.contains(&(i - 1))
            });
        }
        out
    }

    /// Draws the legend, and gives the room that is left.
    fn legend(&self, l: &Legend, mut a: Area, whole: Area) -> Area {
        let d = self.font(&l.letters, self.size, false);
        let em = if l.letters.size > 0.0 { f64::from(l.letters.size) } else { self.size };
        let names = self.names();
        if names.is_empty() {
            return a;
        }
        let beside = matches!(l.side.as_str(), "r" | "l" | "tr" | "");
        let key = em * if names.iter().any(|n| n.2.is_some() || n.3.is_some()) { 2.4 } else { 0.9 };
        let most = if beside { whole.w * 0.4 } else { whole.w * 0.9 };
        let step = em * 1.55;
        let layouts: Vec<_> = names.iter().map(|n| self.one_line(&n.0, &d, (most - key - em).max(em))).collect();
        let widths: Vec<f64> = layouts.iter().map(|l| size_of(l).0 + key + em * 0.5).collect();
        let mut at: Vec<(f64, f64)> = Vec::new();
        let ink = self.ink(&l.letters);
        let (bw, bh);
        if beside {
            let room = l.place.map_or(a.h, |p| (f64::from(p[3]) * whole.h).max(step));
            let show = ((room / step + 0.2) as usize).clamp(1, names.len());
            (bw, bh) = (widths.iter().take(show).fold(0.0, |a: f64, b| a.max(*b)), show as f64 * step);
            at.extend((0..show).map(|i| (0.0, i as f64 * step)));
        } else {
            let room = l.place.map_or(whole.w - self.size, |p| (f64::from(p[2]) * whole.w).max(em * 4.0));
            // As many rows as it needs, but at most a third of the chart.
            let mut rows: Vec<(Vec<usize>, f64)> = vec![(Vec::new(), 0.0)];
            for (i, w) in widths.iter().enumerate() {
                let w = w + em;
                if rows.last().is_some_and(|r| r.1 + w > room + em && r.1 > 0.0) {
                    rows.push((Vec::new(), 0.0));
                }
                if let Some(r) = rows.last_mut() {
                    r.0.push(i);
                    r.1 += w;
                }
            }
            rows.truncate(((whole.h / 3.0 / step) as usize).max(1));
            let wide = rows.iter().map(|r| r.1).fold(0.0, f64::max);
            (bw, bh) = (wide, rows.len() as f64 * step);
            for (r, (list, w)) in rows.iter().enumerate() {
                let mut x = (wide - w) / 2.0 + em * 0.5;
                for i in list {
                    at.push((x, r as f64 * step));
                    x += widths[*i] + em;
                }
            }
        }
        let gap = self.size * 0.7;
        let (mut x, mut y) = match l.side.as_str() {
            "l" => (a.x, a.y + (a.h - bh) / 2.0),
            "t" => (whole.x + (whole.w - bw) / 2.0, a.y),
            "b" => (whole.x + (whole.w - bw) / 2.0, a.y + a.h - bh),
            "tr" => (a.x + a.w - bw, a.y),
            _ => (a.x + a.w - bw, a.y + (a.h - bh) / 2.0),
        };
        if let Some(p) = l.place {
            (x, y) = (whole.x + f64::from(p[0]) * whole.w, whole.y + f64::from(p[1]) * whole.h);
        } else if !l.over {
            match l.side.as_str() {
                "l" => (a.x, a.w) = (a.x + bw + gap, a.w - bw - gap),
                "t" => (a.y, a.h) = (a.y + bh + gap, a.h - bh - gap),
                "b" => a.h -= bh + gap,
                _ => a.w -= bw + gap,
            }
        }
        for ((n, layout), (dx, dy)) in names.iter().zip(&layouts).zip(&at) {
            let (kx, ky) = (x + dx, y + dy + step / 2.0);
            if let Some(line) = &n.2 {
                self.cr.move_to(kx, ky);
                self.cr.line_to(kx + key - em * 0.4, ky);
                self.stroke(line);
            }
            if let Some((s, usual)) = &n.3 {
                let c = n.2.as_ref().map_or_else(|| self.usual(s.order), |l| l.color);
                self.mark(s, usize::MAX, kx + (key - em * 0.4) / 2.0, ky, c, *usual, 5.0f64.min(em * 0.6));
            } else if let Some(c) = n.1 {
                self.cr.fill_rect(kx, ky - em * 0.3, em * 0.6, em * 0.6, c);
            }
            self.cr.color(ink);
            self.cr.text(kx + key, ky - size_of(layout).1 / 2.0, layout);
        }
        a
    }

    fn pies(&self, a: Area) {
        let cr = self.cr;
        let rings: Vec<(&Group, &Series)> = self.p.groups.iter().filter(|g| matches!(g.kind, Kind::Pie | Kind::Doughnut)).flat_map(|g| g.series.iter().take(if g.kind == Kind::Pie { 1 } else { 12 }).map(move |s| (g, s))).collect();
        let Some((g, _)) = rings.first() else { return };
        let outside = rings.iter().any(|(_, s)| s.labels.as_ref().is_some_and(|l| l.at == "outEnd"));
        let out = rings.iter().flat_map(|(_, s)| [s.explode]).fold(0.0f32, f32::max).min(100.0);
        let r = (a.w.min(a.h) / 2.0 - if outside { self.size * 2.0 } else { 0.0 }).max(2.0) / (1.0 + f64::from(out) / 100.0);
        let (cx, cy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let hole = if g.kind == Kind::Doughnut { r * f64::from(g.hole) / 100.0 } else { 0.0 };
        let ring = (r - hole) / rings.len() as f64;
        for (k, (g, s)) in rings.iter().enumerate() {
            let vals = s.vals.numbers();
            let sum: f64 = vals.iter().map(|v| v.abs()).filter(|v| v.is_finite()).sum();
            if sum <= 0.0 {
                continue;
            }
            let (r0, r1) = if g.kind == Kind::Doughnut { (hole + ring * k as f64, hole + ring * (k + 1) as f64) } else { (0.0, r) };
            let mut start = f64::from(g.angle).to_radians() - FRAC_PI_2;
            for (i, v) in vals.iter().enumerate().filter(|(_, v)| v.is_finite()) {
                let next = start + v.abs() / sum * if g.ccw { -TAU } else { TAU };
                let (from, to) = (start.min(next), start.max(next));
                let mid = (from + to) / 2.0;
                let push = r * f64::from(s.explode) / 100.0;
                let (x, y) = (cx + push * mid.cos(), cy + push * mid.sin());
                cr.new_path();
                if r0 > 0.0 {
                    cr.arc(x, y, r1, from, to);
                    cr.arc_negative(x, y, r0, to, from);
                } else {
                    if to - from < TAU - 1e-6 {
                        cr.move_to(x, y);
                    }
                    cr.arc(x, y, r1, from, to);
                }
                cr.close_path();
                if let Some(c) = self.area_color(g, s, i) {
                    cr.color(c);
                    cr.fill_preserve();
                }
                // A thin gap between the parts, also for people who do not see the colours apart.
                match &s.line {
                    Ink::Own(l) => self.stroke(&Stroke { color: if l.color == 0 { 0xFFFF_FFFF } else { l.color }, ..l.clone() }),
                    Ink::Usual if vals.len() > 1 => self.stroke(&Stroke { color: 0xFFFF_FFFF, width: (self.size * 0.1) as f32, dash: Vec::new() }),
                    _ => cr.new_path(),
                }
                if let Some(l) = &s.labels {
                    let t = self.label(l, s, i, *v, v.abs() / sum);
                    let lay = self.lay(&t, &self.font(&l.letters, self.size, false));
                    let (w, h) = size_of(&lay);
                    let outer = l.at == "outEnd" || (matches!(l.at.as_str(), "" | "bestFit") && r0 == 0.0 && (to - from) * r1 * 0.6 < w.max(h));
                    let d = if outer { r1 + h * 0.5 + w * 0.5 * mid.cos().abs() } else if l.at == "inEnd" { r1 - h * 0.8 - w * 0.3 * mid.cos().abs() } else { (r0 + r1) / 2.0 * if r0 > 0.0 { 1.0 } else { 1.2 } };
                    self.turned(&lay, x + d * mid.cos(), y + d * mid.sin(), 0.0, self.ink(&l.letters));
                }
                start = next;
            }
        }
    }

    /// `inner`: the area is the circle itself, without its labels.
    fn radar(&self, a: Area, inner: bool) {
        let cr = self.cr;
        let groups: Vec<&Group> = self.p.groups.iter().filter(|g| g.kind == Kind::Radar).collect();
        let cats = groups.iter().flat_map(|g| &g.series).map(|s| s.cats.texts()).max_by_key(Vec::len).unwrap_or_default();
        let vals: Vec<Vec<f64>> = groups.iter().flat_map(|g| &g.series).map(|s| s.vals.numbers()).collect();
        let n = vals.iter().map(Vec::len).max().unwrap_or(0).max(cats.len());
        if n < 2 {
            return;
        }
        let all = || vals.iter().flatten().copied().filter(|v| v.is_finite());
        let d = self.font(&self.p.cat.letters, self.size, false);
        let r = if inner { a.h.min(a.w) / 2.0 } else { (a.h / 2.0 - self.size * 1.4).min(a.w / 2.0 - self.size * 3.0) }.max(4.0);
        // The numbers stand over each other on the way to the top.
        let marks = (r / (self.p.val.letters.size.max(self.size as f32) as f64 * 1.8)) as usize;
        let sc = Scale::new(&self.p.val, all().fold(f64::MAX, f64::min).min(0.0), all().fold(f64::MIN, f64::max), marks.clamp(1, 5));
        let (cx, cy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let at = |i: usize, s: f64| {
            let w = i as f64 / n as f64 * TAU - FRAC_PI_2;
            (cx + r * s * w.cos(), cy + r * s * w.sin())
        };
        let ring = |points: &mut dyn Iterator<Item = (f64, f64)>| {
            cr.new_path();
            points.for_each(|p| cr.line_to(p.0, p.1));
            cr.close_path();
        };
        for m in &sc.marks {
            ring(&mut (0..n).map(|i| at(i, sc.at(*m))));
            let usual = Stroke { color: self.soft, width: 0.5, dash: Vec::new() };
            match self.p.val.grid.as_ref().map_or(Some(usual.clone()), |g| g.or(Some(usual))) {
                Some(l) => self.stroke(&l),
                None => cr.new_path(),
            }
        }
        for i in 0..n {
            let e = at(i, 1.0);
            cr.segment(cx, cy, e.0, e.1, 0.5, self.soft);
            if let Some(c) = cats.get(i).filter(|_| !self.p.cat.hidden) {
                let l = self.one_line(c, &d, a.w * 0.3);
                let (w, h) = size_of(&l);
                let dir = (e.0 - cx, e.1 - cy);
                self.turned(&l, e.0 + dir.0 / r * (w / 2.0 + 3.0), e.1 + dir.1 / r * (h / 2.0 + 2.0), 0.0, self.ink(&self.p.cat.letters));
            }
        }
        for g in &groups {
            for s in &g.series {
                let v = s.vals.numbers();
                let pts: Vec<(f64, f64)> = v.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| at(i, sc.at(*v))).collect();
                ring(&mut pts.iter().copied());
                if g.filled {
                    if let Some(c) = s.fill.or(Some(self.usual(s.order))) {
                        cr.color(c);
                        cr.fill();
                    }
                    continue;
                }
                let line = self.line_of(s, 2.25);
                match &line {
                    Some(l) => self.stroke(l),
                    None => cr.new_path(),
                }
                for (i, p) in pts.iter().enumerate() {
                    self.mark(s, i, p.0, p.1, line.as_ref().map_or_else(|| self.usual(s.order), |l| l.color), Mark::Circle, 5.0);
                }
            }
        }
        if !self.p.val.hidden {
            let d = self.font(&self.p.val.letters, self.size * 0.85, false);
            cr.color(self.ink(&self.p.val.letters));
            for m in &sc.marks {
                let l = self.lay(&self.value(*m, &self.p.val, &sc, 0, ""), &d);
                let (w, h) = size_of(&l);
                cr.text(cx - w - 3.0, cy - r * sc.at(*m) - h / 2.0, &l);
            }
        }
    }

    /// A number on a value axis.
    fn value(&self, v: f64, a: &Axis, sc: &Scale, stack: u8, cells: &str) -> String {
        if stack == 2 && !a.format.contains('%') {
            return shown(v, "0%");
        }
        let f = if a.format.is_empty() { cells } else { &a.format };
        if f.is_empty() || f.eq_ignore_ascii_case("general") { number(v, sc.step()) } else { shown(v, f) }
    }

    /// Columns, bars, lines, areas and points on two axes.
    fn axes(&self, a: Area, whole: Area) {
        let cr = self.cr;
        let p = self.p;
        let groups: Vec<&Group> = p.groups.iter().filter(|g| !matches!(g.kind, Kind::Pie | Kind::Doughnut | Kind::Radar)).collect();
        // Everything lies on its side when there are bars.
        let side = groups.iter().any(|g| g.kind == Kind::Bar);
        let xy = groups.iter().all(|g| matches!(g.kind, Kind::Scatter | Kind::Bubble));
        let vals: Vec<Vec<Vec<f64>>> = groups.iter().map(|g| g.series.iter().map(|s| s.vals.numbers()).collect()).collect();
        let cats = groups.iter().flat_map(|g| &g.series).map(|s| s.cats.texts()).max_by_key(Vec::len).unwrap_or_default();
        let n = if xy { 0 } else { vals.iter().flatten().map(Vec::len).max().unwrap_or(0).max(cats.len()) };
        if (n == 0 && !xy) || a.w < 8.0 || a.h < 8.0 {
            return;
        }
        let stands: Vec<Vec<Vec<(f64, f64)>>> = groups.iter().zip(&vals).map(|(g, v)| spans(v, g.stack, v.iter().map(Vec::len).max().unwrap_or(0))).collect();
        let ends = |second: bool| {
            let l: Vec<f64> = groups.iter().zip(&stands).filter(|(g, _)| g.second == second).flat_map(|(g, s)| s.iter().flatten().flat_map(move |v| if g.stack > 0 { [v.0, v.1] } else { [v.1, v.1] })).filter(|v| v.is_finite()).collect();
            (l.iter().copied().fold(f64::MAX, f64::min), l.iter().copied().fold(f64::MIN, f64::max))
        };
        let long = if side { a.w } else { a.h };
        let count = (long / (self.size * if side { 2.4 } else { 1.05 })) as usize;
        let scale = |ax: &Axis, second: bool| {
            let (lo, hi) = ends(second);
            if lo > hi { Scale::new(ax, 0.0, 1.0, 5) } else if groups.iter().any(|g| g.second == second && g.stack == 2) && ax.max.is_none() { Scale::new(&Axis { min: Some(lo.min(0.0)), max: Some(1.0f64.min(hi.max(0.0))), ..ax.clone() }, lo, hi, 10) } else { Scale::new(ax, lo, hi, count.clamp(2, 10)) }
        };
        let sc = scale(&p.val, false);
        let two = groups.iter().any(|g| g.second);
        let sc2 = two.then(|| scale(&p.val2, true));
        let xsc = xy.then(|| {
            let l: Vec<f64> = groups.iter().flat_map(|g| &g.series).flat_map(|s| self.xs(s)).filter(|v| v.is_finite()).collect();
            let (lo, hi) = (l.iter().copied().fold(f64::MAX, f64::min), l.iter().copied().fold(f64::MIN, f64::max));
            if lo > hi { Scale::new(&p.cat, 0.0, 1.0, 5) } else { Scale::new(&p.cat, lo, hi, ((a.w / (self.size * 3.2)) as usize).clamp(2, 10)) }
        });
        let stack = groups.iter().find(|g| !g.second).map_or(0, |g| g.stack);
        let first = |second: bool| groups.iter().filter(|g| g.second == second).flat_map(|g| &g.series).next();
        let format = |second: bool| first(second).map_or("", |s| s.vals.format.as_str());
        let vd = self.font(&p.val.letters, self.size, false);
        let marks: Vec<Layout> = if p.val.hidden || p.val.no_text { Vec::new() } else { sc.marks.iter().map(|m| self.lay(&self.value(*m, &p.val, &sc, stack, format(false)), &vd)).collect() };
        let marks2: Vec<Layout> = match &sc2 {
            Some(s) if !p.val2.hidden && !p.val2.no_text => s.marks.iter().map(|m| self.lay(&self.value(*m, &p.val2, s, 0, format(true)), &self.font(&p.val2.letters, self.size, false))).collect(),
            _ => Vec::new(),
        };
        let cd = self.font(&p.cat.letters, self.size, false);
        let words: Vec<String> = match &xsc {
            Some(s) => s.marks.iter().map(|m| self.value(*m, &p.cat, s, 0, first(false).map_or("", |s| s.xs.format.as_str()))).collect(),
            None => (0..n).map(|i| cats.get(i).cloned().unwrap_or_else(|| (i + 1).to_string())).collect(),
        };
        let shown_cats = !p.cat.hidden && !p.cat.no_text;
        let gap = self.size * 0.5;
        let widest = |l: &[Layout]| l.iter().map(|l| size_of(l).0).fold(0.0, f64::max);
        let tall = |d: &Font| size_of(&self.lay("0", d)).1;
        // The titles of the axes, then the room for the texts along them.
        let mut b = a;
        let caption = |t: &Option<crate::plot::Words>| {
            t.as_ref().filter(|t| !t.text.trim().is_empty()).map(|t| {
                let l = self.lay(t.text.trim(), &self.font(&t.letters, self.size, false));
                let c = self.ink(&t.letters);
                (l, c)
            })
        };
        let (down, across) = if side { (caption(&p.cat.title), caption(&p.val.title)) } else { (caption(&p.val.title), caption(&p.cat.title)) };
        let room = |l: &Layout| size_of(l).1 + gap * 0.6;
        let inner = p.place.filter(|p| p.1);
        let left_text = if side { if shown_cats { words.iter().take(80).map(|c| size_of(&self.one_line(c, &cd, a.w * 0.35)).0).fold(0.0, f64::max) + gap } else { 0.0 } } else if marks.is_empty() { 0.0 } else { widest(&marks) + gap };
        b.x += left_text + down.as_ref().map_or(0.0, |d| room(&d.0));
        b.w -= left_text + down.as_ref().map_or(0.0, |d| room(&d.0)) + if marks2.is_empty() || side { 0.0 } else { widest(&marks2) + gap } + if side { widest(&marks) / 2.0 } else { 0.0 };
        // Category names that are too wide for their place lie on more lines, else they are turned.
        let slot_w = if xy { b.w / (words.len().max(2) - 1) as f64 } else { b.w / n as f64 };
        let wide = if side || !shown_cats { 0.0 } else { words.iter().map(|w| size_of(&self.lay(w, &cd)).0).fold(0.0, f64::max) };
        let longest_word = if side || !shown_cats { 0.0 } else { words.iter().flat_map(|w| w.split_whitespace()).map(|w| size_of(&self.lay(w, &cd)).0).fold(0.0, f64::max) };
        let own_turn = p.cat.letters.turn.filter(|t| t.abs() > 1.0);
        let wraps = !xy && wide > slot_w * 0.95 && longest_word <= slot_w * 0.95 && own_turn.is_none() && n <= MANY;
        let turn = if side || xy { 0.0 } else { own_turn.map_or(if wide > slot_w * 0.95 && !wraps && wide > self.size * 2.0 { -45.0 } else { 0.0 }, f64::from) };
        let names: Vec<Layout> = if side || !shown_cats {
            Vec::new()
        } else {
            words
                .iter()
                .map(|w| {
                    if wraps {
                        self.cr.layout(w, &cd, Some(Fold { width: slot_w * 0.95, lines: 4, letters: false }))
                    } else {
                        self.one_line(w, &cd, a.h * 0.45)
                    }
                })
                .collect()
        };
        let (ts, tc) = (turn.to_radians().sin().abs(), turn.to_radians().cos().abs());
        let under = if side {
            if marks.is_empty() { 0.0 } else { tall(&vd) + gap * 0.6 }
        } else {
            names.iter().map(size_of).map(|(w, h)| w * ts + h * tc).fold(0.0, f64::max) + if names.is_empty() { 0.0 } else { gap * 0.6 }
        };
        let foot = under + across.as_ref().map_or(0.0, |c| room(&c.0));
        b.h -= foot;
        if !side && !marks.is_empty() {
            // Half of the highest number is over the axis.
            b.y += tall(&vd) / 2.0;
            b.h -= tall(&vd) / 2.0;
        }
        if let Some((q, _)) = inner {
            let q = q.map(f64::from);
            b = Area { x: whole.x + q[0] * whole.w, y: whole.y + q[1] * whole.h, w: q[2] * whole.w, h: q[3] * whole.h };
        }
        if b.w < 6.0 || b.h < 6.0 {
            return;
        }
        if let Some(c) = p.area_back.or(None) {
            cr.fill_rect(b.x, b.y, b.w, b.h, c);
        }
        // Places on the paper: along the categories (0 to 1) and along the values.
        let point = |c: f64, v: f64| if side { (b.x + v * b.w, b.y + (1.0 - c) * b.h) } else { (b.x + c * b.w, b.y + (1.0 - v) * b.h) };
        let turned_cats = p.cat.reversed;
        let on_place = p.cat.on_place && !groups.iter().any(|g| matches!(g.kind, Kind::Column | Kind::Bar)) && n > 1;
        let slot = if on_place { 1.0 / (n - 1) as f64 } else { 1.0 / n.max(1) as f64 };
        let cat_at = |i: f64| {
            let c = if on_place { i * slot } else { (i + 0.5) * slot };
            if turned_cats { 1.0 - c } else { c }
        };
        // The grid and the numbers.
        let line = |a: (f64, f64), b: (f64, f64)| (a.0, a.1, b.0, b.1);
        for m in &sc.marks {
            if let Some(g) = &p.val.grid {
                self.rule(g, Some(self.soft), line(point(0.0, sc.at(*m)), point(1.0, sc.at(*m))));
            }
        }
        if let Some(g) = &p.cat.grid {
            match &xsc {
                Some(s) => s.marks.iter().for_each(|m| self.rule(g, Some(self.soft), line(point(s.at(*m), 0.0), point(s.at(*m), 1.0)))),
                None => (0..=n).for_each(|i| self.rule(g, Some(self.soft), line(point((i as f64 * slot).min(1.0), 0.0), point((i as f64 * slot).min(1.0), 1.0)))),
            }
        }
        cr.color(self.ink(&p.val.letters));
        for (m, l) in sc.marks.iter().zip(&marks) {
            let (w, h) = size_of(l);
            let q = point(if turned_cats && !xy { 1.0 } else { 0.0 }, sc.at(*m));
            if side {
                cr.text(q.0 - w / 2.0, b.y + b.h + gap * 0.5, l);
            } else {
                cr.text(b.x - w - gap * 0.7, q.1 - h / 2.0, l);
            }
        }
        if let Some(s) = &sc2 {
            cr.color(self.ink(&p.val2.letters));
            for (m, l) in s.marks.iter().zip(&marks2) {
                let q = point(1.0, s.at(*m));
                cr.text(b.x + b.w + gap * 0.7, q.1 - size_of(l).1 / 2.0, l);
            }
        }
        // The names of the places.
        let ink = self.ink(&p.cat.letters);
        if side && shown_cats {
            let every = ((tall(&cd) / (b.h * slot)).ceil() as usize).max(1);
            for (i, w) in words.iter().enumerate().step_by(every) {
                let l = self.one_line(w, &cd, a.w * 0.35);
                let (w, h) = size_of(&l);
                cr.color(ink);
                cr.text(b.x - w - gap * 0.7, point(cat_at(i as f64), 0.0).1 - h / 2.0, &l);
            }
        } else {
            let need = if turn == 0.0 { names.iter().map(|l| size_of(l).0).fold(0.0, f64::max) + if wraps { 0.0 } else { gap } } else { tall(&cd) * 1.1 };
            let every = if xy { 1 } else { ((need / (b.w * slot)).ceil() as usize).max(1) };
            for (i, l) in names.iter().enumerate().step_by(every) {
                let (w, h) = size_of(l);
                let x = match &xsc { Some(s) => point(s.at(s.marks[i]), 0.0).0, None => point(cat_at(i as f64), 0.0).0 };
                let y = b.y + b.h + gap * 0.5;
                if turn == 0.0 {
                    cr.color(ink);
                    let wide = if wraps { b.w * slot * 0.95 } else { w };
                    cr.text(x - wide / 2.0, y, l);
                } else {
                    // The end of the word is at its place, or its start when it goes down.
                    let along = if turn < 0.0 { -w / 2.0 * tc } else { w / 2.0 * tc };
                    let along = if ts > 0.98 { 0.0 } else { along };
                    self.turned(l, x + along, y + (w * ts + h * tc) / 2.0, turn, ink);
                }
            }
        }
        if let Some((l, c)) = &down {
            self.turned(l, b.x - left_text - size_of(l).1 / 2.0 - gap * 0.3, b.y + b.h / 2.0, -90.0, *c);
        }
        if let Some((l, c)) = &across {
            self.turned(l, b.x + b.w / 2.0, b.y + b.h + under + size_of(l).1 / 2.0 + gap * 0.3, 0.0, *c);
        }
        cr.saved(|cr| {
            // Values beyond the ends that the file gives stay in the plot.
            cr.rectangle(b.x - 6.0, b.y - 6.0, b.w + 12.0, b.h + 12.0);
            cr.clip();
            for area in [true, false] {
                // Areas stand behind, then bars, then lines.
                for ((g, st), raw) in groups.iter().zip(&stands).zip(&vals) {
                    if (g.kind == Kind::Area) != area {
                        continue;
                    }
                    let s = sc2.as_ref().filter(|_| g.second).unwrap_or(&sc);
                    match g.kind {
                        Kind::Column | Kind::Bar => self.bars(g, st, raw, s, slot, &point, &cat_at, side),
                        Kind::Scatter | Kind::Bubble => self.dots(g, raw, xsc.as_ref().unwrap_or(&sc), s, &point, b),
                        Kind::Stock => self.stock(g, raw, s, slot * b.w, &point, &cat_at),
                        _ => self.lines(g, st, raw, s, &point, &cat_at, n),
                    }
                }
            }
        });
        // The axes themselves.
        let base = sc.at(sc.base());
        if !p.cat.hidden {
            self.rule(&p.cat.line, Some(mix(self.soft | 0xFF00_0000, 0xFFFF_FFFF, 0.0)), line(point(0.0, base), point(1.0, base)));
        }
        if !p.val.hidden {
            let at = match &xsc { Some(s) => s.at(s.base()), None => 0.0 };
            let usual = xy.then_some(self.soft | 0xFF00_0000);
            self.rule(&p.val.line, usual, line(point(at, 0.0), point(at, 1.0)));
        }
        if two && !p.val2.hidden {
            self.rule(&p.val2.line, None, line(point(1.0, 0.0), point(1.0, 1.0)));
        }
        // Small lines at the marks of the axes.
        let len = (self.size * 0.35).clamp(1.5, 5.0);
        let tick = |ax: &Axis, at: (f64, f64), out: (f64, f64)| {
            let (o, i) = (if ax.ticks & 1 != 0 { len } else { 0.0 }, if ax.ticks & 2 != 0 { len } else { 0.0 });
            if ax.ticks != 0 && !ax.hidden {
                self.rule(&ax.line, None, (at.0 + out.0 * o, at.1 + out.1 * o, at.0 - out.0 * i, at.1 - out.1 * i));
            }
        };
        let (cat_out, val_out) = if side { ((-1.0, 0.0), (0.0, 1.0)) } else { ((0.0, 1.0), (-1.0, 0.0)) };
        let val_at = xsc.as_ref().map_or(0.0, |s| s.at(s.base()));
        sc.marks.iter().for_each(|m| tick(&p.val, point(val_at, sc.at(*m)), val_out));
        if let Some(s) = &sc2 {
            s.marks.iter().for_each(|m| tick(&p.val2, point(1.0, s.at(*m)), (-val_out.0, -val_out.1)));
        }
        match &xsc {
            Some(s) => s.marks.iter().for_each(|m| tick(&p.cat, point(s.at(*m), base), cat_out)),
            None if n <= MANY => (0..if on_place { n } else { n + 1 }).for_each(|i| tick(&p.cat, point((i as f64 * slot).min(1.0), base), cat_out)),
            None => {}
        }
    }

    fn xs(&self, s: &Series) -> Vec<f64> {
        let n = s.vals.values.len();
        let x = s.xs.numbers();
        // Without numbers the points stand at 1, 2, 3...
        if x.iter().all(|v| !v.is_finite()) { (1..=n).map(|i| i as f64).collect() } else { x }
    }

    #[allow(clippy::too_many_arguments)]
    fn bars(&self, g: &Group, st: &[Vec<(f64, f64)>], raw: &[Vec<f64>], sc: &Scale, slot: f64, point: &dyn Fn(f64, f64) -> (f64, f64), cat_at: &dyn Fn(f64) -> f64, side: bool) {
        let cr = self.cr;
        let k = g.series.len().max(1) as f64;
        // Bars and gaps in parts of a place: the first bar, then each next one that goes over it by `overlap`.
        let over = f64::from(g.overlap) / 100.0;
        let bar = slot / (k - (k - 1.0) * over + f64::from(g.gap) / 100.0);
        let all = bar * (k - (k - 1.0) * over);
        let base = sc.base();
        for (si, (s, l)) in g.series.iter().zip(st).enumerate() {
            for (i, v) in l.iter().enumerate().filter(|(i, v)| v.1.is_finite() && raw[si].get(*i).is_some_and(|r| r.is_finite())) {
                let mid = cat_at(i as f64);
                let dir = if cat_at(1.0) < cat_at(0.0) { -1.0 } else { 1.0 };
                let from = mid + dir * (-all / 2.0 + bar * (1.0 - over) * si as f64);
                let v0 = if g.stack > 0 { v.0 } else { base };
                let (p0, p1) = (point(from, sc.at(v0)), point(from + dir * bar, sc.at(v.1)));
                let (x, y, w, h) = (p0.0.min(p1.0), p0.1.min(p1.1), (p0.0 - p1.0).abs(), (p0.1 - p1.1).abs());
                let (w, h) = if side { (w.max(0.3), h) } else { (w, h.max(0.3)) };
                if let Some(c) = self.area_color(g, s, i) {
                    cr.fill_rect(x, y, w, h, c);
                }
                if let Ink::Own(l) = &s.line {
                    cr.rectangle(x, y, w, h);
                    self.stroke(&Stroke { color: if l.color == 0 { self.usual(s.order) } else { l.color }, width: l.width.max(0.5), dash: l.dash.clone() });
                }
                if let Some(l) = &s.labels {
                    let lay = self.lay(&self.label(l, s, i, raw[si][i], v.1 - v.0), &self.font(&l.letters, self.size, false));
                    let (tw, th) = size_of(&lay);
                    let end = point(mid, sc.at(v.1));
                    let up = if v.1 < v0 { -1.0 } else { 1.0 } * if sc.turned { -1.0 } else { 1.0 };
                    let place = if l.at.is_empty() { if g.stack > 0 { "ctr" } else { "outEnd" } } else { l.at.as_str() };
                    let half = if side { tw / 2.0 } else { th / 2.0 };
                    let off = match place { "outEnd" => half + 2.0, "inEnd" => -half - 2.0, _ => 0.0 };
                    let (mx, my) = (x + w / 2.0, y + h / 2.0);
                    let (x, y) = match (place, side) {
                        ("outEnd" | "inEnd", true) => (end.0 + up * off, my),
                        ("outEnd" | "inEnd", false) => (mx, end.1 - up * off),
                        ("inBase", true) => (p0.0 + up * (half + 2.0), my),
                        ("inBase", false) => (mx, p0.1 - up * (half + 2.0)),
                        _ => (mx, my),
                    };
                    self.turned(&lay, x, y, 0.0, self.ink(&l.letters));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lines(&self, g: &Group, st: &[Vec<(f64, f64)>], raw: &[Vec<f64>], sc: &Scale, point: &dyn Fn(f64, f64) -> (f64, f64), cat_at: &dyn Fn(f64) -> f64, n: usize) {
        let cr = self.cr;
        let area = g.kind == Kind::Area;
        for (si, (s, l)) in g.series.iter().zip(st).enumerate() {
            let there = |i: usize| raw[si].get(i).is_some_and(|v| v.is_finite());
            let mut runs: Vec<Vec<(usize, (f64, f64))>> = vec![Vec::new()];
            for (i, v) in l.iter().enumerate() {
                if there(i) || (area && g.stack > 0) {
                    if let Some(r) = runs.last_mut() {
                        r.push((i, point(cat_at(i as f64), sc.at(v.1))));
                    }
                } else if runs.last().is_some_and(|r| !r.is_empty()) {
                    runs.push(Vec::new());
                }
            }
            if area {
                for r in runs.iter().filter(|r| r.len() > 1) {
                    cr.new_path();
                    r.iter().for_each(|q| cr.line_to(q.1 .0, q.1 .1));
                    for q in r.iter().rev() {
                        let v0 = if g.stack > 0 { l[q.0].0 } else { sc.base() };
                        let b = point(cat_at(q.0 as f64), sc.at(v0));
                        cr.line_to(b.0, b.1);
                    }
                    cr.close_path();
                    if let Some(c) = s.fill.or(Some(self.usual(s.order))) {
                        cr.color(c);
                        cr.fill();
                    }
                }
                continue;
            }
            let line = self.line_of(s, 2.25);
            cr.round(true);
            if let Some(line) = &line {
                for r in &runs {
                    let pts: Vec<(f64, f64)> = r.iter().map(|q| q.1).collect();
                    path(cr, &pts, s.smooth);
                    self.stroke(line);
                }
            }
            cr.round(false);
            let color = line.as_ref().map_or_else(|| self.usual(s.order), |l| l.color);
            for (i, q) in runs.iter().flatten() {
                if n <= MANY || s.mark != Mark::Usual {
                    self.mark(s, *i, q.0, q.1, color, Mark::Circle, 5.0);
                }
                self.beside(s, *i, raw[si].get(*i).copied().unwrap_or(0.0), *q);
            }
            self.trend(s, &raw[si].iter().enumerate().map(|(i, v)| (i as f64, *v)).collect::<Vec<_>>(), &|x, y| point(cat_at(x), sc.at(y)));
        }
    }

    /// The label of a point.
    fn beside(&self, s: &Series, i: usize, v: f64, (x, y): (f64, f64)) {
        let Some(l) = &s.labels else { return };
        let lay = self.lay(&self.label(l, s, i, v, 0.0), &self.font(&l.letters, self.size, false));
        let (w, h) = size_of(&lay);
        let (dx, dy) = match l.at.as_str() {
            "t" => (0.0, -h / 2.0 - 4.0),
            "b" => (0.0, h / 2.0 + 4.0),
            "l" => (-w / 2.0 - 5.0, 0.0),
            "ctr" => (0.0, 0.0),
            _ => (w / 2.0 + 5.0, 0.0),
        };
        self.turned(&lay, x + dx, y + dy, 0.0, self.ink(&l.letters));
    }

    /// The straight line that is nearest to the points.
    fn trend(&self, s: &Series, pts: &[(f64, f64)], at: &dyn Fn(f64, f64) -> (f64, f64)) {
        let Some(t) = &s.trend else { return };
        let l: Vec<&(f64, f64)> = pts.iter().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        let n = l.len() as f64;
        let (mx, my) = (l.iter().map(|p| p.0).sum::<f64>() / n, l.iter().map(|p| p.1).sum::<f64>() / n);
        let d: f64 = l.iter().map(|p| (p.0 - mx).powi(2)).sum();
        if l.len() < 2 || d <= 0.0 {
            return;
        }
        let k = l.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / d;
        let (a, b) = (l.iter().map(|p| p.0).fold(f64::MAX, f64::min), l.iter().map(|p| p.0).fold(f64::MIN, f64::max));
        let (p, q) = (at(a, my + k * (a - mx)), at(b, my + k * (b - mx)));
        self.cr.move_to(p.0, p.1);
        self.cr.line_to(q.0, q.1);
        if let Some(l) = t.or(Some(Stroke { color: self.usual(s.order), width: 1.5, dash: vec![1.0, 1.5] })) {
            self.stroke(&Stroke { color: if l.color == 0 { self.usual(s.order) } else { l.color }, ..l });
        }
    }

    fn dots(&self, g: &Group, raw: &[Vec<f64>], xs: &Scale, sc: &Scale, point: &dyn Fn(f64, f64) -> (f64, f64), b: Area) {
        let cr = self.cr;
        let biggest = g.series.iter().flat_map(|s| s.sizes.numbers()).filter(|v| v.is_finite()).fold(0.0, f64::max);
        for (s, vals) in g.series.iter().zip(raw) {
            let x = self.xs(s);
            let pts: Vec<(usize, f64, (f64, f64))> = x.iter().zip(vals).enumerate().filter(|(_, (x, y))| x.is_finite() && y.is_finite()).map(|(i, (x, y))| (i, *y, point(xs.at(*x), sc.at(*y)))).collect();
            if g.kind == Kind::Bubble {
                let sizes = s.sizes.numbers();
                for (i, y, q) in &pts {
                    let v = sizes.get(*i).copied().filter(|v| v.is_finite()).unwrap_or(1.0).max(0.0);
                    let r = b.w.min(b.h) / 8.0 * if biggest > 0.0 { (v / biggest).sqrt() } else { 0.5 };
                    if let Some(c) = self.area_color(g, s, *i) {
                        cr.new_path();
                        cr.arc(q.0, q.1, r, 0.0, TAU);
                        cr.color(c);
                        cr.fill();
                    }
                    self.beside(s, *i, *y, *q);
                }
                continue;
            }
            let line = self.line_of(s, 2.25);
            if let Some(l) = &line {
                cr.round(true);
                path(cr, &pts.iter().map(|p| p.2).collect::<Vec<_>>(), s.smooth);
                self.stroke(l);
            }
            let color = line.as_ref().map_or_else(|| self.usual(s.order), |l| l.color);
            for (i, y, q) in &pts {
                self.mark(s, *i, q.0, q.1, color, Mark::Circle, 5.0);
                self.beside(s, *i, *y, *q);
            }
            let list: Vec<(f64, f64)> = x.iter().zip(vals).map(|(a, b)| (*a, *b)).collect();
            self.trend(s, &list, &|a, b| point(xs.at(a), sc.at(b)));
        }
    }

    /// Open, high, low, close: a line from low to high; with four series a box from open to close.
    fn stock(&self, g: &Group, raw: &[Vec<f64>], sc: &Scale, slot: f64, point: &dyn Fn(f64, f64) -> (f64, f64), cat_at: &dyn Fn(f64) -> f64) {
        let ink = self.s.ink;
        for i in 0..raw.iter().map(Vec::len).max().unwrap_or(0) {
            let v: Vec<f64> = raw.iter().filter_map(|r| r.get(i)).copied().filter(|v| v.is_finite()).collect();
            if v.is_empty() {
                continue;
            }
            let at = |v: f64| point(cat_at(i as f64), sc.at(v));
            let (lo, hi) = (at(v.iter().copied().fold(f64::MAX, f64::min)), at(v.iter().copied().fold(f64::MIN, f64::max)));
            self.cr.segment(lo.0, lo.1, hi.0, hi.1, 0.75, ink);
            if raw.len() == 4 && v.len() == 4 {
                let (a, b) = (at(v[0]), at(v[3]));
                let w = slot * 0.4;
                self.cr.fill_rect(a.0 - w / 2.0, a.1.min(b.1), w, (a.1 - b.1).abs().max(0.5), if v[3] >= v[0] { 0xFFFF_FFFF } else { 0xFF40_4040 });
                self.cr.frame_rect(a.0 - w / 2.0, a.1.min(b.1), w, (a.1 - b.1).abs().max(0.5), 0.5, ink);
            } else if let Some(s) = g.series.last() {
                let q = at(v[v.len() - 1]);
                self.mark(s, i, q.0, q.1, self.usual(s.order), Mark::Dash, 5.0);
            }
        }
    }
}

/// A line through points, with curves when `smooth`.
fn path(cr: &Pen, p: &[(f64, f64)], smooth: bool) {
    cr.new_path();
    for (i, q) in p.iter().enumerate() {
        if i == 0 || !smooth {
            cr.line_to(q.0, q.1);
            continue;
        }
        let at = |k: isize| p[(i as isize + k).clamp(0, p.len() as isize - 1) as usize];
        let (a, b, c, d) = (at(-2), at(-1), at(0), at(1));
        cr.curve_to(b.0 + (c.0 - a.0) / 6.0, b.1 + (c.1 - a.1) / 6.0, c.0 - (d.0 - b.0) / 6.0, c.1 - (d.1 - b.1) / 6.0, c.0, c.1);
    }
}

/// The chart in a box as commands in points. `measure` knows the letters of the app.
pub fn play(p: &Plot, s: Style, (x, y, w, h): (f64, f64, f64, f64), measure: &dyn Measure) -> Vec<Op> {
    let pen = Pen::new(measure);
    // Parts of 100 % and plain values cannot share an axis: the parts show their values then.
    let mixed = |g: &Group| g.stack == 2 && p.groups.iter().any(|o| o.second == g.second && o.stack != 2 && !o.series.is_empty());
    if p.groups.iter().any(mixed) {
        let mut own = p.clone();
        own.groups.iter_mut().zip(&p.groups).filter(|(_, g)| mixed(g)).for_each(|(o, _)| o.stack = 1);
        draw(&pen, &own, s, x, y, w, h);
    } else {
        draw(&pen, p, s, x, y, w, h);
    }
    pen.ops.into_inner()
}

fn draw(cr: &Pen, p: &Plot, s: Style, x: f64, y: f64, w: f64, h: f64) {
    if w < 10.0 || h < 10.0 || !(w.is_finite() && h.is_finite()) {
        return;
    }
    if let Some(c) = p.back.or(s.back) {
        cr.fill_rect(x, y, w, h, c);
    }
    let own = f64::from(p.letters.size);
    let size = if own > 0.0 { own } else { s.size.unwrap_or_else(|| (h * 0.045).clamp(5.0, 14.0).min(w * 0.05).max(4.0)) };
    let me = Painter { cr, p, s, size, soft: (s.ink & 0x00FF_FFFF) | 0x3000_0000 };
    let whole = Area { x, y, w, h };
    cr.saved(|cr| {
        cr.rectangle(x, y, w, h);
        cr.clip();
        let pad = size * 0.8;
        let mut a = me.title(Area { x: x + pad, y: y + pad, w: w - 2.0 * pad, h: h - 2.0 * pad }, whole);
        if let Some(l) = &p.legend {
            a = me.legend(l, a, whole);
        }
        if let Some((q, _)) = p.place.filter(|q| !q.1 || p.groups.iter().any(|g| matches!(g.kind, Kind::Pie | Kind::Doughnut | Kind::Radar))) {
            let q = q.map(f64::from);
            a = Area { x: x + q[0] * w, y: y + q[1] * h, w: q[2] * w, h: q[3] * h };
        }
        if p.groups.iter().any(|g| matches!(g.kind, Kind::Pie | Kind::Doughnut)) {
            me.pies(a);
        } else if p.groups.iter().any(|g| g.kind == Kind::Radar) {
            me.radar(a, p.place.is_some_and(|q| q.1));
        } else if !p.groups.is_empty() {
            me.axes(a, whole);
        }
    });
    let usual = s.frame.map(|color| Stroke { color, width: 0.75, dash: Vec::new() });
    if let Some(l) = p.frame.or(usual) {
        let l = Stroke { color: if l.color == 0 { s.frame.unwrap_or(me.soft) } else { l.color }, width: if l.width > 0.0 { l.width } else { 0.75 }, dash: l.dash };
        let d = f64::from(l.width) / 2.0;
        cr.rectangle(x + d, y + d, w - 2.0 * d, h - 2.0 * d);
        me.stroke(&l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_values_stand_on_each_other() {
        let l = [vec![1.0, -2.0], vec![3.0, 4.0], vec![f64::NAN, -2.0]];
        assert_eq!(spans(&l, 1, 2), [[(0.0, 1.0), (0.0, -2.0)], [(1.0, 4.0), (0.0, 4.0)], [(4.0, 4.0), (-2.0, -4.0)]]);
        assert_eq!(spans(&l, 2, 2)[1], [(0.25, 1.0), (0.0, 0.5)]);
    }

    #[test]
    fn an_axis_starts_at_0_unless_the_file_or_the_values_say_another_start() {
        let s = Scale::new(&Axis::default(), 2.0, 9.0, 5);
        assert_eq!((s.lo, s.hi), (0.0, 10.0));
        // One value alone: its bar needs the 0.
        assert_eq!(Scale::new(&Axis::default(), 3.2, 3.2, 5).lo, 0.0);
        assert_eq!(Scale::new(&Axis::default(), -3.2, -3.2, 5).hi, 0.0);
        let s = Scale::new(&Axis::default(), 100.0, 104.0, 5);
        assert!(s.lo > 90.0 && s.hi >= 104.0, "{s:?}");
        let s = Scale::new(&Axis { min: Some(1.0), max: Some(3.0), step: Some(1.0), ..Axis::default() }, 0.0, 9.0, 5);
        assert_eq!((s.lo, s.hi, s.marks), (1.0, 3.0, vec![1.0, 2.0, 3.0]));
        let s = Scale::new(&Axis { log: Some(10.0), ..Axis::default() }, 3.0, 900.0, 5);
        assert_eq!((s.at(10.0) * 3.0, s.marks.len()), (1.0, 4));
    }
}
