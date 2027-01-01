//! The arithmetic of a sheet on the screen or on paper: sizes and places of rows and columns, frozen parts, which cell is
//! at a point, how far to scroll, how a sheet is cut into printed pages, and what conditional formats do to a cell.
//! Lengths are pixels of 1/96 inch at 100 % zoom, as Excel counts them. Only the app can measure text, so it gives a
//! function for that.

use crate::sheet_analysis as an;
use crate::{Book, CellFmt, Place, Sheet, SheetPic, Value};
use std::collections::HashMap;

pub const ROWS: u32 = 1_048_576;
pub const COLS: u32 = 16_384;
const COL_W: f64 = 64.0;
const ROW_H: f64 = 20.0;

/// The sizes of the rows or columns: a default, and the ones that differ.
#[derive(Clone, Debug)]
pub struct Axis {
    pub default: f64,
    pub count: u32,
    /// (index, size, how much all special ones before this one add to the default)
    special: Vec<(u32, f64, f64)>,
}

impl Axis {
    pub fn new(default: f64, count: u32, sizes: impl IntoIterator<Item = (u32, f64)>) -> Axis {
        let map: std::collections::BTreeMap<u32, f64> = sizes.into_iter().filter(|(i, _)| *i < count).collect();
        let mut add = 0.0;
        let special = map
            .into_iter()
            .map(|(i, s)| {
                let e = (i, s, add);
                add += s - default;
                e
            })
            .collect();
        Axis { default, count, special }
    }

    pub fn size(&self, i: u32) -> f64 {
        self.special.binary_search_by_key(&i, |e| e.0).map_or(self.default, |k| self.special[k].1)
    }

    /// Where row or column `i` starts.
    pub fn pos(&self, i: u32) -> f64 {
        let k = self.special.partition_point(|e| e.0 < i);
        let add = k.checked_sub(1).map_or(0.0, |k| self.special[k].2 + self.special[k].1 - self.default);
        f64::from(i) * self.default + add
    }

    /// The row or column at a place (the last one past the end). Hidden ones are never the answer.
    pub fn at(&self, p: f64) -> u32 {
        let (mut lo, mut hi) = (0u32, self.count - 1);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if self.pos(mid) <= p { lo = mid } else { hi = mid - 1 }
        }
        lo
    }

    pub fn total(&self) -> f64 {
        self.pos(self.count)
    }

    pub fn hidden(&self, i: u32) -> bool {
        self.size(i) <= 0.0
    }

    /// The next one that shows from `i` in a direction, or `i` when there is none.
    pub fn step(&self, i: u32, forward: bool) -> u32 {
        let mut k = i;
        loop {
            k = match (forward, k) {
                (true, k) if k + 1 < self.count => k + 1,
                (false, k) if k > 0 => k - 1,
                _ => return i,
            };
            if !self.hidden(k) {
                return k;
            }
        }
    }
}

/// The width of a digit in the usual font of a sheet, in pixels: the unit of the column widths. The digits here are as wide as
/// the drawn ones, and not rounded to pixels as on the screen in Excel, so a column holds the same text.
pub fn digit_px(s: &Sheet) -> f64 {
    let (name, size) = s.usual_font();
    let part = match name.to_lowercase().as_str() {
        "calibri" | "carlito" => 0.5068,
        "cambria" | "caladea" => 0.5542,
        "times new roman" | "liberation serif" | "times" | "garamond" => 0.5,
        "verdana" | "dejavu sans" => 0.6357,
        "tahoma" => 0.5459,
        "segoe ui" | "aptos narrow" | "aptos" => 0.539,
        "courier new" | "courier" | "liberation mono" | "consolas" => 0.6001,
        "arial narrow" | "liberation sans narrow" => 0.456,
        "georgia" => 0.6138,
        _ => 0.5562,
    };
    f64::from(size) / 2.0 * 4.0 / 3.0 * part
}

/// The width in pixels of a column of so many characters. The number of a file has the space around the text in it.
pub fn col_px(s: &Sheet, chars: f32) -> f64 {
    f64::from(chars.clamp(0.0, 255.0)) * digit_px(s)
}

pub fn px_col(s: &Sheet, px: f64) -> f32 {
    (px / digit_px(s)).clamp(0.0, 255.0) as f32
}

/// The width of a column when the file gives none: 8.43 characters and the space around them.
pub const USUAL_COL: f32 = 9.140_625;

/// Measures a text in the look of a cell, in pixels: (text, format, width to wrap at or None) gives (width, height).
pub type Measure<'a> = &'a mut dyn FnMut(&str, &CellFmt, Option<f64>) -> (f64, f64);

/// The size of the letters of a cell, in pixels. See [`Sheet::drawn`].
pub fn font_px(f: &CellFmt) -> f64 {
    f64::from(if f.size > 0 { f.size } else { 22 }) / 2.0 * 4.0 / 3.0
}

/// The column widths and row heights of a sheet.
#[derive(Clone, Debug)]
pub struct Grid {
    pub cols: Axis,
    pub rows: Axis,
}

/// The least height of a row of LibreOffice (256 twips), and the room over and under its letters, in pixels.
const LIBRE_ROW: f64 = 12.8 * 4.0 / 3.0;
const LIBRE_ROOM: f64 = 0.35 * 4.0 / 3.0;

impl Grid {
    /// The grid without the growth of rows that wrap their text: enough to know what is hidden and what comes next.
    pub fn plain(s: &Sheet) -> Grid {
        Grid::of(s, &mut |_, _, _| (0.0, 0.0))
    }

    pub fn of(s: &Sheet, measure: Measure) -> Grid {
        let digit = digit_px(s);
        let usual = s.usual_font().1;
        let mut cw: HashMap<u32, f64> = s.col_width_entries().into_iter().map(|(c, w)| (c, f64::from(w.clamp(0.0, 255.0)) * digit)).collect();
        s.hidden_cols.iter().for_each(|c| _ = cw.insert(*c, 0.0));
        let cols = Axis::new(f64::from(s.usual_col.unwrap_or(USUAL_COL)) * digit, COLS, cw);
        let mut row_h = s.usual_row.map_or(ROW_H, |h| f64::from(h) * 4.0 / 3.0);
        // The height of a line in each look of the letters, for rows that LibreOffice fits.
        let mut tall: HashMap<(u32, u16, bool, bool, u32), f64> = HashMap::new();
        // `t`: the text; the fonts of its letters can be taller.
        let mut line = |f: &CellFmt, t: &str, measure: &mut dyn FnMut(&str, &CellFmt, Option<f64>) -> (f64, f64)| {
            let far = t.chars().find(|c| *c as u32 >= 0x590 && c.is_alphanumeric());
            *tall.entry((f.look, f.size, f.bold, f.italic, far.map_or(0, |c| c as u32 >> 8))).or_insert_with(|| {
                let sample: String = "Xg".chars().chain(far).collect();
                measure(&sample, f, None).1 + LIBRE_ROOM
            })
        };
        if s.libre {
            row_h = line(&s.drawn(CellFmt::default()), "", measure).max(LIBRE_ROW);
        }
        let mut rh: HashMap<u32, f64> = s.row_heights.iter().map(|(r, h)| (*r, f64::from(*h) * 4.0 / 3.0)).collect();
        // Rows without a height of their own grow with their text, as in Excel.
        let mut need: HashMap<u32, f64> = HashMap::new();
        for (r, c, f) in s.fmt_entries() {
            if rh.contains_key(&r) || (!f.wrap && !s.libre && f.size <= usual.max(22) + 2) || need.len() > if s.libre { 100_000 } else { 5000 } {
                continue;
            }
            let f = s.drawn(f);
            let mut h = if s.libre { line(&f, &s.raw(r, c), measure) } else { font_px(&f) * 1.36 };
            // Excel leaves merged cells out when it fits a row.
            if f.wrap && !s.merges.iter().any(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c)) {
                let t = s.raw(r, c);
                if t.len() > 3 && t.len() < 20_000 && !t.starts_with('=') {
                    h = h.max(measure(&t, &f, Some((cols.size(c) - 8.0).max(8.0))).1 + if s.libre { LIBRE_ROOM } else { 4.0 });
                }
            }
            let e = need.entry(r).or_insert(0.0);
            *e = e.max(h);
        }
        if s.libre {
            for ((r, c), t) in s.filled().filter(|(k, t)| !t.is_ascii() && !rh.contains_key(&k.0)) {
                let h = line(&s.drawn(s.fmt_of(r, c)), t, measure);
                let e = need.entry(r).or_insert(0.0);
                *e = e.max(h);
            }
        }
        rh.extend(need.into_iter().filter(|(_, h)| *h > row_h).map(|(r, h)| (r, h.min(546.0))));
        s.hidden_rows.iter().for_each(|r| _ = rh.insert(*r, 0.0));
        if let Some(f) = &s.filter {
            (f.row + 1..s.rows()).filter(|r| !s.row_visible(*r)).for_each(|r| _ = rh.insert(r, 0.0));
        }
        Grid { cols, rows: Axis::new(row_h, ROWS, rh) }
    }
}

/// The part of a sheet that a widget shows. `x` and `y` are how far the moving part is scrolled, in sheet pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub zoom: f64,
    pub headers: bool,
}

impl View {
    pub fn head(&self) -> (f64, f64) {
        if self.headers { ((46.0 * self.zoom).max(34.0).round(), (22.0 * self.zoom).max(18.0).round()) } else { (0.0, 0.0) }
    }

    /// Where a place `p` of an axis is on the widget: `head` is the header, and the first `frozen` ones do not scroll.
    pub fn place(a: &Axis, frozen: u32, scroll: f64, zoom: f64, head: f64, p: f64) -> f64 {
        head + if p < a.pos(frozen) { p } else { p - scroll } * zoom
    }

    /// The box of a range of cells on the widget. A range over the frozen edge gets its whole box.
    pub fn rect(&self, g: &Grid, s: &Sheet, r1: u32, c1: u32, r2: u32, c2: u32) -> (f64, f64, f64, f64) {
        let (hw, hh) = self.head();
        let px = |c: u32, p: f64| if c < s.freeze_cols { hw + p * self.zoom } else { hw + (p - self.x) * self.zoom };
        let py = |r: u32, p: f64| if r < s.freeze_rows { hh + p * self.zoom } else { hh + (p - self.y) * self.zoom };
        let (x0, y0) = (px(c1, g.cols.pos(c1)), py(r1, g.rows.pos(r1)));
        let (x1, y1) = (px(c2, g.cols.pos(c2 + 1)), py(r2, g.rows.pos(r2 + 1)));
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// The cell at a place of the widget.
    pub fn cell_at(&self, g: &Grid, s: &Sheet, x: f64, y: f64) -> (u32, u32) {
        let (hw, hh) = self.head();
        let un = |a: &Axis, frozen: u32, scroll: f64, p: f64| {
            let p = p.max(0.0) / self.zoom;
            a.at(if p < a.pos(frozen) { p } else { p + scroll })
        };
        (un(&g.rows, s.freeze_rows, self.y, y - hh), un(&g.cols, s.freeze_cols, self.x, x - hw))
    }

    /// The scroll that brings a cell into view, or the current one.
    pub fn reveal(&self, g: &Grid, s: &Sheet, r: u32, c: u32) -> (f64, f64) {
        let (hw, hh) = self.head();
        let fit = |a: &Axis, frozen: u32, i: u32, scroll: f64, room: f64| {
            if i < frozen {
                return scroll;
            }
            let edge = a.pos(frozen);
            let (p0, p1) = (a.pos(i), a.pos(i + 1));
            let room = room / self.zoom - edge;
            if p0 - scroll < edge { p0 - edge } else if p1 - scroll > edge + room { (p1 - edge - room).min(p0 - edge) } else { scroll }
        };
        (fit(&g.cols, s.freeze_cols, c, self.x, self.w - hw), fit(&g.rows, s.freeze_rows, r, self.y, self.h - hh))
    }
}

/// Where a picture is on the sheet: (x, y, width, height).
pub fn picture_box(g: &Grid, p: &SheetPic) -> (f64, f64, f64, f64) {
    let px = |emu: i64| emu as f64 / 9525.0;
    (g.cols.pos(p.col) + px(p.dx), g.rows.pos(p.row) + px(p.dy), px(p.cx).max(1.0), px(p.cy).max(1.0))
}

/// Where an object is on the sheet: (x, y, width, height).
pub fn place_box(g: &Grid, p: &Place) -> (f64, f64, f64, f64) {
    let px = |emu: i64| emu as f64 / 9525.0;
    (g.cols.pos(p.col) + px(p.dx), g.rows.pos(p.row) + px(p.dy), px(p.cx).max(1.0), px(p.cy).max(1.0))
}

/// The cells where an object starts and ends, [top, left, bottom, right], and how far into those cells, as shares of them: it covers
/// the same cells in an app with other sizes of rows and columns.
pub fn place_cells(s: &Sheet, p: &Place) -> ([u32; 4], [f32; 4]) {
    // In the sizes that the readers of files use, so that an object that ends with a cell in the file ends with it here.
    let walk = |from: u32, d: i64, last: u32, size: &dyn Fn(u32) -> i64| {
        let (mut k, mut rest) = (from.min(last), d.max(0));
        while k < last && rest >= size(k) {
            rest -= size(k);
            k += 1;
        }
        (k, if size(k) > 0 { (rest as f64 / size(k) as f64).min(1.0) as f32 } else { 0.0 })
    };
    let (col, row) = (|c| crate::xlsx::col_emu(s, c), |r| crate::xlsx::row_emu(s, r));
    let ((r1, y1), (c1, x1)) = (walk(p.row, p.dy, ROWS - 1, &row), walk(p.col, p.dx, COLS - 1, &col));
    let ((r2, y2), (c2, x2)) = (walk(p.row, p.dy.saturating_add(p.cy), ROWS - 1, &row), walk(p.col, p.dx.saturating_add(p.cx), COLS - 1, &col));
    ([r1, c1, r2, c2], [y1, x1, y2, x2])
}

/// The place that has this box.
pub fn box_place(g: &Grid, (x, y, w, h): (f64, f64, f64, f64)) -> Place {
    let emu = |v: f64| (v * 9525.0).round() as i64;
    let (x, y) = (x.max(0.0), y.max(0.0));
    let (row, col) = (g.rows.at(y), g.cols.at(x));
    Place { row, col, dx: emu(x - g.cols.pos(col)), dy: emu(y - g.rows.pos(row)), cx: emu(w), cy: emu(h) }
}

/// Where chart `k` floats (see [`Sheet::chart_count`]). A chart without a place is on the right of the cells, and the next ones
/// under it.
pub fn chart_box(g: &Grid, s: &Sheet, k: usize) -> (f64, f64, f64, f64) {
    let place = s.charts.get(k).map_or_else(|| s.kept_charts.get(k.wrapping_sub(s.charts.len())).map(|c| c.place), |c| c.place);
    if let Some(p) = place {
        return place_box(g, &p);
    }
    usual_box(g, s, k)
}

/// Where a new chart goes: on the right of the cells, under the charts that are there.
pub fn new_chart_box(g: &Grid, s: &Sheet) -> (f64, f64, f64, f64) {
    let mut b = usual_box(g, s, 0);
    for k in 0..s.chart_count() {
        let o = chart_box(g, s, k);
        if o.0 < b.0 + b.2 && b.0 < o.0 + o.2 {
            b.1 = b.1.max(o.1 + o.3 + 20.0);
        }
    }
    b
}

fn usual_box(g: &Grid, s: &Sheet, k: usize) -> (f64, f64, f64, f64) {
    let (w, h) = (460.0, 280.0);
    let right = s.cols().min(COLS - 1);
    (g.cols.pos(right) + g.cols.default, 20.0 + k as f64 * (h + 20.0), w, h)
}

/// How wide a column must be to show all its text, in pixels.
pub fn fit_col(book: &Book, i: usize, c: u32, measure: Measure) -> f64 {
    let Some(s) = book.sheets.get(i) else { return COL_W };
    let mut w: f64 = 0.0;
    for r in (0..s.rows()).take(20_000) {
        let t = s.shown_in(r, c, &book.sheets);
        if !t.is_empty() && !s.merges.iter().any(|m| m[0] <= r && r <= m[2] && m[1] <= c && c <= m[3] && m[1] != m[3]) {
            w = w.max(measure(&t, &s.drawn(s.fmt_of(r, c)), None).0);
        }
    }
    if w == 0.0 { COL_W } else { (w + 10.0).clamp(20.0, 700.0) }
}

/// How a cell looks after its conditional formats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellLook {
    pub fmt: CellFmt,
    /// The background, 0 for none.
    pub fill: u32,
    /// A data bar: where it starts and ends as a part of the width, and its colour.
    pub bar: Option<(f64, f64, u32)>,
    /// (icon set, which of its three icons)
    pub icon: Option<(u8, usize)>,
    /// Only the bar or the icon shows and not the value.
    pub alone: bool,
    pub strike: bool,
}

/// The conditional formats of a sheet. It keeps the sorted numbers of each rule between two cells.
#[derive(Default)]
pub struct CondLooks {
    facts: crate::sheet_rules::Facts,
}

impl CondLooks {
    /// Call after a change of cells or rules.
    pub fn clear(&mut self) {
        self.facts.clear();
    }

    /// The format of a cell with its conditional formats applied. The first rule that gives a part of the look wins.
    pub fn look(&mut self, book: &Book, i: usize, r: u32, c: u32, v: &Value, shown: &str) -> CellLook {
        let Some(s) = book.sheets.get(i) else { return CellLook { fmt: CellFmt::default(), fill: 0, bar: None, icon: None, alone: false, strike: false } };
        let mut fmt = s.fmt_of(r, c);
        // LibreOffice gives the look of a link itself, whatever the cell says.
        if s.libre && s.extras.get(&(r, c)).is_some_and(|e| e.link.is_some()) {
            (fmt.color, fmt.underline) = (0xFF00_0080, true);
        }
        let mut out = CellLook { fill: fmt.fill, fmt, bar: None, icon: None, alone: false, strike: fmt.look != 0 && crate::cell_look::look(fmt.look).is_some_and(|l| l.strike()) };
        let num = if let Value::Number(n) = v { Some(*n).filter(|n| n.is_finite()) } else { None };
        let all = &book.sheets;
        let (mut filled, mut inked) = (false, false);
        for (k, rule) in s.cond.iter().enumerate() {
            if r < rule.r1 || r > rule.r2 || c < rule.c1 || c > rule.c2 {
                continue;
            }
            if !(1..=3).contains(&rule.kind) {
                if !self.facts.meets(i, k, (r, c), v, shown, all) {
                    continue;
                }
                if rule.fill != 0 && !filled {
                    out.fill = rule.fill;
                    filled = true;
                }
                if rule.color != 0 && !inked {
                    out.fmt.color = rule.color;
                    inked = true;
                }
                let more = rule.more();
                out.fmt.bold |= rule.bold;
                out.fmt.italic |= more.italic;
                out.fmt.underline |= more.underline;
                out.strike |= more.strike;
                for (side, b) in out.fmt.border.iter_mut().zip(more.border).filter(|(_, b)| b.style != 0) {
                    *side = b;
                }
                if rule.stops() {
                    break;
                }
                continue;
            }
            let Some(n) = num else { continue };
            let vals = self.facts.numbers(i, k, all);
            let (Some(&lo), Some(&hi)) = (vals.first(), vals.last()) else { continue };
            let limits: Vec<Option<(f64, bool)>> = (0..rule.limits()).map(|at| self.facts.limit(i, k, at, all)).collect();
            let limit = |at: usize| limits.get(at).copied().flatten().map(|l| l.0);
            match rule.kind {
                1 if out.bar.is_none() => {
                    let lo = limit(0).or(rule.v1.trim().parse().ok()).unwrap_or(lo);
                    let hi = limit(1).or(rule.v2.trim().parse().ok()).unwrap_or(hi);
                    // Bars start at zero when the numbers are all on one side of it.
                    let (lo, hi) = if rule.v1.trim().is_empty() && lo > 0.0 { (0.0, hi) } else { (lo, hi) };
                    let f = |v: f64| if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.5 };
                    let zero = f(0.0f64.clamp(lo.min(hi), hi.max(lo)));
                    out.bar = Some((zero.min(f(n)), zero.max(f(n)), rule.fill));
                    out.alone |= rule.alone();
                }
                2 if !filled => {
                    let rgb = an::Rgb::from_argb;
                    let col = if rule.color2 == 0 {
                        an::color_scale_2(n, limit(0).unwrap_or(lo), limit(1).unwrap_or(hi), rgb(rule.fill), rgb(rule.color3))
                    } else {
                        let p = rule.v1.trim().parse::<f64>().ok().filter(|p| (0.0..=100.0).contains(p)).unwrap_or(50.0);
                        let mid = limit(1).or(an::percentile(&vals, p)).unwrap_or((lo + hi) / 2.0);
                        an::color_scale_3(n, limit(0).unwrap_or(lo), mid, limit(2).unwrap_or(hi), rgb(rule.fill), rgb(rule.color2), rgb(rule.color3))
                    };
                    out.fill = col.to_argb() | 0xFF00_0000;
                    filled = true;
                }
                3 if out.icon.is_none() => {
                    let (step, steps) = if limits.len() > 2 {
                        let over = |l: &Option<(f64, bool)>| l.is_some_and(|(v, with)| n > v || with && n == v);
                        (limits[1..].iter().filter(|l| over(l)).count(), limits.len() - 1)
                    } else {
                        let at = if hi > lo { (n - lo) / (hi - lo) * 100.0 } else { 50.0 };
                        let own: Vec<f64> = rule.v1.split(',').filter_map(|t| t.trim().parse().ok()).collect();
                        let own = if own.is_empty() { vec![33.0, 67.0] } else { own };
                        (own.iter().filter(|t| at >= **t).count(), own.len())
                    };
                    let step = if rule.turned() { steps - step } else { step };
                    // The apps have three icons for each set.
                    out.icon = Some((rule.op, (step * 2 + steps / 2) / steps.max(1)));
                    out.alone |= rule.alone();
                }
                _ => {}
            }
        }
        out
    }
}
