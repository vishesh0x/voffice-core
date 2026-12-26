//! Editing of workbooks: cells, formats, rows and columns, sheets, and undo.

use crate::core_more::{self, CellWrite};
use crate::sheet_analysis::{self, Agg, PivotSpec};
use crate::{numfmt, refs, AutoFilter, Border, CellFmt, ChartSpec, CondRule, Place, Sheet, SheetPic, Validation, Value};
use std::collections::BTreeMap;
use crate::sheet_grid::{self, Grid, Measure, COLS, ROWS};
use crate::file::workbook::Workbook;

/// A block of cells, with its corners in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Range {
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
}

impl Range {
    pub fn cell(r: u32, c: u32) -> Range {
        Range { r1: r, c1: c, r2: r, c2: c }
    }
    pub fn of(a: (u32, u32), b: (u32, u32)) -> Range {
        Range { r1: a.0.min(b.0), c1: a.1.min(b.1), r2: a.0.max(b.0), c2: a.1.max(b.1) }
    }
    pub fn has(&self, r: u32, c: u32) -> bool {
        (self.r1..=self.r2).contains(&r) && (self.c1..=self.c2).contains(&c)
    }
    pub fn one(&self) -> bool {
        self.r1 == self.r2 && self.c1 == self.c2
    }
    pub fn whole_cols(&self) -> bool {
        self.r1 == 0 && self.r2 == ROWS - 1
    }
    pub fn whole_rows(&self) -> bool {
        self.c1 == 0 && self.c2 == COLS - 1
    }
    pub fn name(&self) -> String {
        if self.whole_cols() {
            return format!("{}:{}", refs::col_name(self.c1), refs::col_name(self.c2));
        }
        if self.whole_rows() {
            return format!("{}:{}", self.r1 + 1, self.r2 + 1);
        }
        if self.one() { refs::ref_name(self.r1, self.c1) } else { format!("{}:{}", refs::ref_name(self.r1, self.c1), refs::ref_name(self.r2, self.c2)) }
    }
}

/// All that belongs to one cell and that an edit can change.
#[derive(Clone, PartialEq, Debug, Default)]
struct CellState {
    raw: String,
    fmt: CellFmt,
    code: Option<String>,
    note: Option<String>,
    /// What another program calculated for a formula that Voffice cannot.
    saved: Option<crate::Value>,
    fixed: Option<(u32, u32)>,
    extra: Option<crate::sheet_extra::Extra>,
}

enum Change {
    Cells { sheet: usize, old: Vec<(u32, u32, CellState)>, new: Vec<(u32, u32, CellState)> },
    /// The whole workbook on the other side of the step, for changes of the structure: undo and redo swap it.
    Book(Box<Workbook>),
}

struct Step {
    change: Change,
    before: (usize, (u32, u32), (u32, u32)),
    after: (usize, (u32, u32), (u32, u32)),
    revs: (u64, u64),
    /// Changes of the same control in a row are one step.
    live: u32,
    weight: usize,
}

pub struct SheetEdit {
    pub wb: Workbook,
    /// The cell where the selection started: typed text goes here.
    pub active: (u32, u32),
    /// The opposite corner.
    pub corner: (u32, u32),
    undo: Vec<Step>,
    redo: Vec<Step>,
    rev: u64,
    count: u64,
}

const MAX_WEIGHT: usize = 4_000_000;
/// A command on whole columns works on the used part of the sheet, and at most on this many cells.
const MAX_CELLS: u64 = 2_000_000;

/// What is on the clipboard after a copy in Voffice.
#[derive(Clone)]
pub struct Clip {
    pub text: String,
    raw: Vec<Vec<String>>,
    cells: Vec<Vec<CellState>>,
    from: (u32, u32),
    merges: Vec<[u32; 4]>,
    /// The sheet and block that a cut takes away when it is pasted.
    cut: Option<(usize, Range)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paste {
    All,
    Values,
    Formats,
    Transposed,
}

/// Numbers that a person writes: "5%", "₹1,200.50", "24/12/2026", "24 Dec 2026", "14:30", "1 200,5" stays text.
/// Returns the raw cell text and the number format that fits it, when the cell has none yet.
pub fn typed(t: &str) -> (String, Option<u8>) {
    let s = t.trim();
    if s.is_empty() || s.starts_with(['=', '\'']) {
        return (t.to_string(), None);
    }
    let plain = |x: &str| -> Option<f64> {
        // Commas only as thousands (also the Indian grouping 1,20,000).
        let ok = x.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')) && x.chars().any(|c| c.is_ascii_digit());
        let whole = x.split('.').next().unwrap_or("");
        let groups: Vec<&str> = whole.trim_start_matches(['-', '+']).split(',').collect();
        let good = groups.len() == 1 || (groups[0].len() <= 3 && !groups[0].is_empty() && groups[groups.len() - 1].len() == 3 && groups[1..].iter().all(|g| (2..=3).contains(&g.len())));
        let tail_ok = x.split('.').nth(1).is_none_or(|d| !d.contains(','));
        (ok && good && tail_ok).then(|| x.replace(',', "").parse().ok()).flatten()
    };
    let num = |v: f64| format!("{v}");
    if let Some(v) = s.strip_suffix('%').and_then(|x| plain(x.trim())) {
        // 7 % as 0.07 and not 0.07000000000000001.
        let v = (v * 1e10).round() / 1e12;
        return (num(v), Some(if s.contains('.') { 13 } else { 2 }));
    }
    for (sign, code) in [("₹", 6u8), ("$", 7), ("Rs.", 6), ("Rs", 6)] {
        let (neg, x) = s.strip_prefix('-').map_or((false, s), |x| (true, x));
        if let Some(v) = x.strip_prefix(sign).and_then(|x| plain(x.trim())) {
            return (num(if neg { -v } else { v }), Some(code));
        }
    }
    if s.contains(',') {
        if let Some(v) = plain(s) {
            return (num(v), Some(if s.contains('.') { 4 } else { 3 }));
        }
    }
    if let Some(v) = date(s) {
        return (num(v), Some(5));
    }
    if let Some(v) = time(s) {
        return (num(v), Some(8));
    }
    (t.to_string(), None)
}

/// A date as a day number: 2026-12-24, 24/12/2026, 24.12.26, 24 Dec 2026, Dec 24, 2026. Day first, as in most countries;
/// month first only when the other way is no date.
fn date(s: &str) -> Option<f64> {
    let full = |y: i64, m: i64, d: i64| -> Option<f64> {
        let y = if y < 100 { y + if y < 30 { 2000 } else { 1900 } } else { y };
        let long = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        let ok = (if numfmt::has_excel_days() { 1900 } else { 1 }..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= *long.get(m as usize - 1)?;
        ok.then(|| numfmt::date_serial(&format!("{y:04}-{m:02}-{d:02}"))).flatten()
    };
    let p: Vec<&str> = s.split(['/', '-', '.']).collect();
    if p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.len() <= 4 && x.chars().all(|c| c.is_ascii_digit())) {
        let n: Vec<i64> = p.iter().filter_map(|x| x.parse().ok()).collect();
        if p[0].len() == 4 {
            return full(n[0], n[1], n[2]);
        }
        if p[2].len() == 2 || p[2].len() == 4 {
            return full(n[2], n[1], n[0]).or_else(|| full(n[2], n[0], n[1]));
        }
        return None;
    }
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    const LONG: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let w: Vec<String> = s.split([' ', ',', '-']).filter(|x| !x.is_empty()).map(str::to_lowercase).collect();
    if w.len() != 3 {
        return None;
    }
    let month = |x: &str| M.iter().position(|m| *m == x).or(LONG.iter().position(|m| *m == x)).or((x == "sept").then_some(8)).map(|m| m as i64 + 1);
    let n = |x: &str| x.parse::<i64>().ok();
    match (month(&w[1]), month(&w[0])) {
        (Some(m), _) => full(n(&w[2])?, m, n(&w[0])?),
        (_, Some(m)) => full(n(&w[2])?, m, n(&w[1])?),
        _ => None,
    }
}

/// "14:30", "2:30 pm", "14:30:15" as a part of a day.
fn time(s: &str) -> Option<f64> {
    let low = s.to_lowercase();
    let (t, add) = match (low.strip_suffix("am"), low.strip_suffix("pm")) {
        (Some(t), _) => (t.trim(), Some(0)),
        (_, Some(t)) => (t.trim(), Some(12)),
        _ => (low.as_str(), None),
    };
    let p: Vec<&str> = t.split(':').collect();
    if !(2..=3).contains(&p.len()) || p.iter().any(|x| x.is_empty() || x.len() > 2 || !x.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n: Vec<u32> = p.iter().filter_map(|x| x.parse().ok()).collect();
    let (mut h, m, sec) = (n[0], n[1], n.get(2).copied().unwrap_or(0));
    if let Some(a) = add {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + a;
    }
    (h < 24 && m < 60 && sec < 60).then(|| f64::from(h * 3600 + m * 60 + sec) / 86400.0)
}

impl SheetEdit {
    pub fn new(wb: Workbook) -> SheetEdit {
        SheetEdit { wb, active: (0, 0), corner: (0, 0), undo: Vec::new(), redo: Vec::new(), rev: 0, count: 0 }
    }

    pub fn sheet(&self) -> &Sheet {
        self.wb.sheet()
    }

    fn sheet_mut(&mut self) -> &mut Sheet {
        let i = self.wb.current.min(self.wb.book.sheets.len() - 1);
        &mut self.wb.book.sheets[i]
    }

    // ---------------------------------------------------------------- selection

    /// The merged cell over a cell, or the cell itself.
    pub fn area(&self, r: u32, c: u32) -> Range {
        self.sheet().merges.iter().find(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c)).map_or(Range::cell(r, c), |m| Range { r1: m[0], c1: m[1], r2: m[2], c2: m[3] })
    }

    /// The selection, grown so that it cuts no merged cell.
    pub fn range(&self) -> Range {
        let mut g = Range::of(self.active, self.corner);
        if g.whole_cols() || g.whole_rows() {
            return g;
        }
        let m = &self.sheet().merges;
        loop {
            let old = g;
            for m in m {
                if m[0] <= g.r2 && m[2] >= g.r1 && m[1] <= g.c2 && m[3] >= g.c1 {
                    g = Range { r1: g.r1.min(m[0]), c1: g.c1.min(m[1]), r2: g.r2.max(m[2]), c2: g.c2.max(m[3]) };
                }
            }
            if g == old {
                return g;
            }
        }
    }

    /// The part of the selection that a command works on: whole rows and columns stop at the end of the used cells.
    pub fn used(&self) -> Range {
        let g = self.range();
        let s = self.sheet();
        let (rows, cols) = (s.rows().max(1), s.cols().max(1));
        Range { r2: if g.whole_cols() { rows - 1 } else { g.r2 }, c2: if g.whole_rows() { (cols - 1).max(g.c1) } else { g.c2 }, ..g }
    }

    pub fn select(&mut self, a: (u32, u32), b: (u32, u32)) {
        let fit = |p: (u32, u32)| (p.0.min(ROWS - 1), p.1.min(COLS - 1));
        self.active = fit(a);
        self.corner = fit(b);
    }

    /// The next cell in a direction. `far` goes to the end of the data, as Ctrl and an arrow do.
    pub fn step(&self, from: (u32, u32), dr: i32, dc: i32, far: bool) -> (u32, u32) {
        let s = self.sheet();
        let g = Grid::plain(s);
        let hop = |r: u32, c: u32| -> (u32, u32) {
            let a = self.area(r, c);
            match (dr, dc) {
                (1, _) => (g.rows.step(a.r2, true), c),
                (-1, _) => (g.rows.step(a.r1, false), c),
                (_, 1) => (r, g.cols.step(a.c2, true)),
                (_, -1) => (r, g.cols.step(a.c1, false)),
                _ => (r, c),
            }
        };
        if !far {
            let (r, c) = hop(from.0, from.1);
            let a = self.area(r, c);
            return (a.r1, a.c1);
        }
        let full = |p: (u32, u32)| !s.raw(p.0, p.1).is_empty();
        let (rows, cols) = (s.rows(), s.cols());
        let mut at = from;
        let next = hop(at.0, at.1);
        if next == at {
            return at;
        }
        let run = full(at) && full(next);
        loop {
            let n = hop(at.0, at.1);
            if n == at {
                return at;
            }
            if run {
                if !full(n) {
                    return at;
                }
            } else if full(n) {
                return n;
            }
            // Nothing more in this direction: the edge of the sheet.
            if (dr > 0 && n.0 >= rows) || (dc > 0 && n.1 >= cols) {
                if run {
                    return at;
                }
                return if dr > 0 { (ROWS - 1, at.1) } else { (at.0, COLS - 1) };
            }
            at = n;
        }
    }

    /// The block of full cells around a cell, for sorting, filters and charts.
    pub fn region(&self, r: u32, c: u32) -> Range {
        let s = self.sheet();
        let (rows, cols) = (s.rows().max(1), s.cols().max(1));
        let mut g = Range::cell(r.min(rows - 1), c.min(cols - 1));
        let full = |a: std::ops::RangeInclusive<u32>, b: std::ops::RangeInclusive<u32>| a.clone().any(|r| b.clone().any(|c| !s.raw(r, c).is_empty()));
        loop {
            let old = g;
            let (c1, c2) = (g.c1.saturating_sub(1), (g.c2 + 1).min(cols - 1));
            if g.r1 > 0 && full(g.r1 - 1..=g.r1 - 1, c1..=c2) {
                g.r1 -= 1;
            }
            if g.r2 + 1 < rows && full(g.r2 + 1..=g.r2 + 1, c1..=c2) {
                g.r2 += 1;
            }
            let (r1, r2) = (g.r1.saturating_sub(1), (g.r2 + 1).min(rows - 1));
            if g.c1 > 0 && full(r1..=r2, g.c1 - 1..=g.c1 - 1) {
                g.c1 -= 1;
            }
            if g.c2 + 1 < cols && full(r1..=r2, g.c2 + 1..=g.c2 + 1) {
                g.c2 += 1;
            }
            if g == old {
                return g;
            }
        }
    }

    // ---------------------------------------------------------------- steps

    pub fn revision(&self) -> u64 {
        self.rev
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn state(&self, i: usize, r: u32, c: u32) -> CellState {
        let s = &self.wb.book.sheets[i];
        CellState { raw: s.raw(r, c), fmt: s.fmt_of(r, c), code: s.num_text(r, c).cloned(), note: s.comments.get(&(r, c)).cloned(), saved: s.saved_values.get(&(r, c)).cloned(), fixed: s.fixed.get(&(r, c)).copied(), extra: s.extras.get(&(r, c)).cloned() }
    }

    fn put(&mut self, i: usize, l: &[(u32, u32, CellState)]) {
        let Some(s) = self.wb.book.sheets.get_mut(i) else { return };
        for (r, c, k) in l {
            if s.raw(*r, *c) != k.raw {
                s.set(*r, *c, &k.raw);
            }
            s.set_fmt(*r, *c, k.fmt);
            let at = (*r, *c);
            match &k.code {
                Some(t) => s.num_fmt_text.insert(at, t.clone()),
                None => s.num_fmt_text.remove(&at),
            };
            match &k.note {
                Some(t) => s.comments.insert(at, t.clone()),
                None => s.comments.remove(&at),
            };
            match &k.saved {
                Some(v) => s.saved_values.insert(at, v.clone()),
                None => s.saved_values.remove(&at),
            };
            match k.fixed {
                Some(v) => s.fixed.insert(at, v),
                None => s.fixed.remove(&at),
            };
            match &k.extra {
                Some(v) => s.extras.insert(at, v.clone()),
                None => s.extras.remove(&at),
            };
        }
        self.wb.book.changed();
    }

    fn place(&self) -> (usize, (u32, u32), (u32, u32)) {
        (self.wb.current, self.active, self.corner)
    }

    fn push(&mut self, change: Change, before: (usize, (u32, u32), (u32, u32)), live: u32, weight: usize) {
        self.count += 1;
        let old = std::mem::replace(&mut self.rev, self.count);
        self.redo.clear();
        let after = self.place();
        if let (Some(last), true) = (self.undo.last_mut(), live > 0) {
            if last.live == live && last.after == before {
                let joined = match (&mut last.change, &change) {
                    (Change::Cells { sheet: a, new: x, .. }, Change::Cells { sheet: b, new: y, old: z }) if a == b && x.len() == y.len() && x.iter().zip(z).all(|(p, q)| p == q) => {
                        *x = y.clone();
                        true
                    }
                    (Change::Book(_), Change::Book(_)) => true,
                    _ => false,
                };
                if joined {
                    last.after = after;
                    last.revs.1 = self.rev;
                    return;
                }
            }
        }
        self.undo.push(Step { change, before, after, revs: (old, self.rev), live, weight });
        let mut sum: usize = self.undo.iter().map(|s| s.weight).sum();
        while sum > MAX_WEIGHT && self.undo.len() > 1 {
            sum -= self.undo.remove(0).weight;
        }
    }

    /// Changes cells one by one. `f` gets each cell and returns it changed, or None to leave it.
    fn cells(&mut self, list: Vec<(u32, u32, CellState)>, live: u32) -> bool {
        let i = self.wb.current;
        let before = self.place();
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for (r, c, k) in list {
            if r >= ROWS || c >= COLS {
                continue;
            }
            let o = self.state(i, r, c);
            if o != k {
                old.push((r, c, o));
                new.push((r, c, k));
            }
        }
        if new.is_empty() {
            return false;
        }
        self.put(i, &new);
        let w = new.len() * 2;
        self.push(Change::Cells { sheet: i, old, new }, before, live, w);
        true
    }

    /// Changes the structure: whole sheets are kept for undo.
    pub fn book<T>(&mut self, live: u32, f: impl FnOnce(&mut SheetEdit) -> T) -> T {
        let before = self.place();
        let old = self.wb.clone();
        let steps = self.undo.len();
        let out = f(self);
        // Steps that `f` made on the way are part of this one.
        self.undo.truncate(steps);
        self.wb.book.changed();
        let w = self.wb.book.sheets.iter().map(|s| (s.rows() as usize * s.cols() as usize).min(500_000) / 4 + 100 + s.pictures.iter().map(|p| p.data.len() / 64).sum::<usize>()).sum();
        self.push(Change::Book(Box::new(old)), before, live, w);
        out
    }

    /// Adds a sheet after the open one and goes to it.
    pub fn add_sheet(&mut self) {
        self.book(0, |e| {
            e.wb.add_sheet();
            e.select((0, 0), (0, 0));
        });
    }

    pub fn duplicate_sheet(&mut self, i: usize) {
        if i < self.wb.book.sheets.len() {
            self.book(0, |e| e.wb.duplicate_sheet(i));
        }
    }

    /// Deletes a sheet. The last one in view stays: false.
    pub fn delete_sheet(&mut self, i: usize) -> bool {
        let sheets = &self.wb.book.sheets;
        if sheets.get(i).is_none_or(|s| !s.hidden && sheets.iter().filter(|s| !s.hidden).count() < 2) {
            return false;
        }
        self.book(0, |e| {
            let same = e.wb.current != i;
            let done = e.wb.delete_sheet(i);
            if !same {
                e.select((0, 0), (0, 0));
            }
            done
        })
    }

    /// Renames a sheet. A name that a sheet cannot have changes nothing: false.
    pub fn rename_sheet(&mut self, i: usize, name: &str) -> bool {
        i < self.wb.book.sheets.len() && self.wb.can_rename(i, name) && self.book(0, |e| e.wb.rename_sheet(i, name))
    }

    pub fn move_sheet(&mut self, from: usize, to: usize) {
        let n = self.wb.book.sheets.len();
        if from < n && to < n && from != to {
            self.book(0, |e| e.wb.move_sheet(from, to));
        }
    }

    fn go(&mut self, p: (usize, (u32, u32), (u32, u32))) {
        self.wb.current = p.0.min(self.wb.book.sheets.len() - 1);
        self.active = p.1;
        self.corner = p.2;
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut s) = self.undo.pop() else { return false };
        match &mut s.change {
            Change::Cells { sheet, old, .. } => self.put(*sheet, old),
            Change::Book(b) => std::mem::swap(&mut self.wb, b),
        }
        self.wb.book.changed();
        self.rev = s.revs.0;
        self.go(s.before);
        self.redo.push(s);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut s) = self.redo.pop() else { return false };
        match &mut s.change {
            Change::Cells { sheet, new, .. } => self.put(*sheet, new),
            Change::Book(b) => std::mem::swap(&mut self.wb, b),
        }
        self.wb.book.changed();
        self.rev = s.revs.1;
        self.go(s.after);
        self.undo.push(s);
        true
    }

    // ---------------------------------------------------------------- cells

    /// The rule for entries of a cell that this text breaks, if any.
    pub fn refused(&self, r: u32, c: u32, text: &str) -> Option<String> {
        let s = self.sheet();
        let v = s.validations.iter().find(|v| (v.r1..=v.r2).contains(&r) && (v.c1..=v.c2).contains(&c))?;
        let (raw, _) = typed(text);
        let book = &self.wb.book.sheets;
        let ok = if v.kind == 6 {
            // The formula looks at the cell with the new value in it.
            let mut all = book.clone();
            let i = self.wb.current.min(all.len().saturating_sub(1));
            all[i].set(r, c, &raw);
            all.iter().for_each(Sheet::forget);
            let f = refs::offset(&v.v1, i64::from(r) - i64::from(v.r1), i64::from(c) - i64::from(v.c1));
            raw.trim().is_empty()
                || match all[i].calc(&f, r, c, Some(&all)) {
                    Value::Bool(b) => b,
                    Value::Number(n) => n != 0.0,
                    _ => false,
                }
        } else {
            // A limit can come from a cell.
            let limit = |t: &str| match t.starts_with('=') && v.kind != 0 {
                true => match s.calc(&refs::offset(t, i64::from(r) - i64::from(v.r1), i64::from(c) - i64::from(v.c1)), r, c, Some(book)) {
                    Value::Number(n) => n.to_string(),
                    _ => t.to_string(),
                },
                false => t.to_string(),
            };
            core_more::validation_ok(i32::from(v.kind), i32::from(v.op), &limit(&v.v1), &limit(&v.v2), &raw, &self.choices(v))
        };
        if ok || v.only_warns() {
            return None;
        }
        Some(if v.error.is_empty() { "This cell does not take this value.".into() } else { v.error.clone() })
    }

    /// The choices of a list rule.
    pub fn choices(&self, v: &Validation) -> Vec<String> {
        if v.kind != 0 {
            return Vec::new();
        }
        if !v.items.is_empty() {
            return v.items.clone();
        }
        let s = self.sheet();
        match core_more::choices_range(&v.v1)[..] {
            [r1, c1, r2, c2] => (r1..=r2).flat_map(|r| (c1..=c2).map(move |c| (r as u32, c as u32))).map(|(r, c)| s.shown_in(r, c, &self.wb.book.sheets)).filter(|t| !t.is_empty()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn rule_at(&self, r: u32, c: u32) -> Option<&Validation> {
        self.sheet().validations.iter().find(|v| (v.r1..=v.r2).contains(&r) && (v.c1..=v.c2).contains(&c))
    }

    /// Whether the sheet is protected and one of these cells is locked.
    pub fn locked(&self, g: Range) -> bool {
        let s = self.sheet();
        s.protected && (g.r1..=g.r2.min(g.r1 + 2000)).any(|r| (g.c1..=g.c2.min(g.c1 + 200)).any(|c| !s.fmt_of(r, c).unlocked))
    }

    /// Puts what the user typed into a cell, or into every cell of `g`.
    pub fn enter(&mut self, text: &str, g: Range) {
        let (raw, num) = typed(text);
        let i = self.wb.current;
        let first = (g.r1, g.c1);
        let list = (g.r1..=g.r2)
            .flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c)))
            .map(|(r, c)| {
                let mut k = self.state(i, r, c);
                // The same text again keeps what the file had calculated.
                if k.raw != raw {
                    k.saved = None;
                }
                k.raw = if raw.starts_with('=') && !g.one() { refs::offset(&raw, i64::from(r) - i64::from(first.0), i64::from(c) - i64::from(first.1)) } else { raw.clone() };
                if let (Some(n), 0) = (num, k.fmt.num) {
                    k.fmt.num = n;
                }
                (r, c, k)
            })
            .collect();
        self.cells(list, 0);
    }

    /// The text to edit: dates and percents as a person writes them.
    pub fn editable(&self, r: u32, c: u32) -> String {
        let s = self.sheet();
        let raw = s.raw(r, c);
        if let Ok(v) = raw.parse::<f64>() {
            match s.fmt_of(r, c).num {
                2 | 13 => return format!("{}%", numfmt::fmt(v * 100.0)),
                5 => return numfmt::date_text(v).unwrap_or(raw),
                _ => {}
            }
        }
        raw
    }

    fn list(&self, g: Range, f: impl Fn(u32, u32, &mut CellState)) -> Vec<(u32, u32, CellState)> {
        let i = self.wb.current;
        let n = u64::from(g.r2 - g.r1 + 1) * u64::from(g.c2 - g.c1 + 1);
        if n > MAX_CELLS {
            return Vec::new();
        }
        (g.r1..=g.r2)
            .flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c)))
            .map(|(r, c)| {
                let mut k = self.state(i, r, c);
                f(r, c, &mut k);
                (r, c, k)
            })
            .collect()
    }

    /// Empties the selected cells and keeps their look.
    pub fn clear(&mut self) {
        let l = self.list(self.used(), |_, _, k| {
            k.raw.clear();
            k.saved = None;
        });
        self.cells(l, 0);
    }

    pub fn clear_formats(&mut self) {
        let g = self.used();
        let l = self.list(g, |_, _, k| {
            k.fmt = CellFmt::default();
            k.code = None;
        });
        self.cells(l, 0);
    }

    /// Turns a look on or off for the whole selection: the other way than the active cell has it.
    pub fn flip(&mut self, live: u32, get: fn(&CellFmt) -> bool, set: fn(&mut CellFmt, bool)) {
        let on = !get(&self.sheet().fmt_of(self.active.0, self.active.1));
        self.format(live, |f| set(f, on));
    }

    pub fn format(&mut self, live: u32, f: impl Fn(&mut CellFmt)) {
        let l = self.list(self.used(), |_, _, k| f(&mut k.fmt));
        self.cells(l, live);
    }

    /// The number format of the selection; `code` is the text of an own format.
    pub fn number_format(&mut self, num: u8, code: Option<&str>) {
        let l = self.list(self.used(), |_, _, k| {
            k.fmt.num = num;
            k.code = code.filter(|_| num == 16).map(Into::into);
        });
        self.cells(l, 0);
    }

    /// More or fewer digits after the point.
    pub fn decimals(&mut self, more: bool) {
        let l = self.list(self.used(), |_, _, k| {
            let now = k.code.clone().filter(|_| k.fmt.num == 16).or_else(|| numfmt::code_text(k.fmt.num).map(Into::into)).unwrap_or_else(|| {
                let d = k.raw.split_once('.').map_or(0, |x| x.1.len().min(8));
                if d == 0 { "0".into() } else { format!("0.{}", "0".repeat(d)) }
            });
            if numfmt::is_date_format(&now) || now == "@" || now.contains('/') {
                return;
            }
            // Each part of the format (above and below zero) changes in the same way.
            let new: Vec<String> = now
                .split(';')
                .map(|p| {
                    let Some(z) = p.rfind(['0', '#']) else { return p.to_string() };
                    match (p.find('.'), more) {
                        (Some(_), true) => format!("{}0{}", &p[..=z], &p[z + 1..]),
                        (None, true) => format!("{}.0{}", &p[..=z], &p[z + 1..]),
                        (Some(d), false) if z > d + 1 => format!("{}{}", &p[..z], &p[z + 1..]),
                        (Some(d), false) => format!("{}{}", &p[..d], &p[z + 1..]),
                        (None, false) => p.to_string(),
                    }
                })
                .collect();
            let new = new.join(";");
            let n = (1..=15u8).find(|n| numfmt::code_text(*n) == Some(new.as_str()));
            k.fmt.num = n.unwrap_or(16);
            k.code = n.is_none().then_some(new);
        });
        self.cells(l, 0);
    }

    /// Lines around or inside the selection. 0 none, 1 all, 2 outside, 3 under, 4 over, 5 thick outside, 6 double under.
    pub fn borders(&mut self, what: u8, color: u32) {
        let g = self.used();
        let b = |style| Border { style, color };
        let l = self.list(g, |r, c, k| {
            // [left, right, top, bottom]
            let edge = [c == g.c1, c == g.c2, r == g.r1, r == g.r2];
            for (s, at_edge) in edge.iter().enumerate() {
                let on = match what {
                    0 => Some(Border::default()),
                    1 => Some(b(1)),
                    2 if *at_edge => Some(b(1)),
                    5 if *at_edge => Some(b(2)),
                    3 if s == 3 && *at_edge => Some(b(1)),
                    6 if s == 3 && *at_edge => Some(b(4)),
                    4 if s == 2 && *at_edge => Some(b(1)),
                    _ => None,
                };
                if let Some(x) = on {
                    k.fmt.border[s] = x;
                }
            }
        });
        self.cells(l, 0);
    }

    pub fn set_note(&mut self, text: &str) {
        let (r, c) = self.active;
        let g = Range::cell(r, c);
        let t = text.trim().to_string();
        let l = self.list(g, |_, _, k| k.note = (!t.is_empty()).then(|| t.clone()));
        self.cells(l, 0);
    }

    fn write(&mut self, w: Vec<CellWrite>, base: Range) {
        let i = self.wb.current;
        let l = w
            .into_iter()
            .map(|x| (base.r1 + x.r.max(0) as u32, base.c1 + x.c.max(0) as u32, x.value))
            .map(|(r, c, v)| {
                let mut k = self.state(i, r, c);
                k.raw = v;
                k.saved = None;
                (r, c, k)
            })
            .collect();
        self.cells(l, 0);
    }

    /// Fills the selection from its first row (or column): a series goes on, a formula moves with its cells.
    pub fn fill(&mut self, down: bool) {
        let g = self.used();
        if if down { g.r1 == g.r2 } else { g.c1 == g.c2 } {
            return;
        }
        let i = self.wb.current;
        // Ctrl+D copies the first row; the handle makes a series (see `fill_to`).
        let l = (g.r1..=g.r2)
            .flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c)))
            .filter(|(r, c)| if down { *r > g.r1 } else { *c > g.c1 })
            .map(|(r, c)| {
                let from = if down { (g.r1, c) } else { (r, g.c1) };
                let mut k = self.state(i, from.0, from.1);
                k.saved = None;
                k.note = self.state(i, r, c).note;
                if k.raw.starts_with('=') {
                    k.raw = refs::offset(&k.raw, i64::from(r - from.0), i64::from(c - from.1));
                }
                (r, c, k)
            })
            .collect();
        self.cells(l, 0);
    }

    /// Drags the corner of the selection to `to`: the first cells are the start of a series.
    pub fn fill_to(&mut self, to: (u32, u32)) {
        let g = self.used();
        let (down, right) = (to.0.saturating_sub(g.r2), to.1.saturating_sub(g.c2));
        let (up, left) = (g.r1.saturating_sub(to.0), g.c1.saturating_sub(to.1));
        let most = down.max(right).max(up).max(left);
        if most == 0 {
            return;
        }
        let i = self.wb.current;
        let rows = down.max(up) == most;
        let back = most == if rows { up } else { left } && if rows { up > down } else { left > right };
        let seeds = if rows { g.r2 - g.r1 + 1 } else { g.c2 - g.c1 + 1 };
        let mut l = Vec::new();
        for line in if rows { g.c1..=g.c2 } else { g.r1..=g.r2 } {
            let cell = |k: u32| -> (u32, u32) { if rows { (g.r1 + k, line) } else { (line, g.c1 + k) } };
            let mut src: Vec<CellState> = (0..seeds).map(cell).map(|(r, c)| self.state(i, r, c)).collect();
            if back {
                src.reverse();
            }
            let raws: Vec<String> = src.iter().map(|k| k.raw.clone()).collect();
            let formulas = raws.iter().any(|r| r.starts_with('='));
            // One number alone is copied; two or more make a series.
            let copy = formulas || (raws.len() == 1 && raws[0].parse::<f64>().is_ok() && src[0].fmt.num != 5);
            // A single date that is dragged up or left counts back.
            let day = raws[0].parse::<f64>().ok().filter(|_| back && seeds == 1 && src[0].fmt.num == 5);
            let given = day.map_or_else(|| raws.clone(), |d| vec![raws[0].clone(), numfmt::fmt(d - 1.0)]);
            let made = if copy { Vec::new() } else { core_more::fill_series_exact(&given, (seeds + most) as i32) };
            for n in 0..most {
                let from = (n % seeds) as usize;
                let mut k = src[from].clone();
                k.saved = None;
                k.note = None;
                let d = i64::from(n + seeds) - from as i64;
                let (r, c) = if back {
                    if rows { (g.r1 - 1 - n, line) } else { (line, g.c1 - 1 - n) }
                } else if rows {
                    (g.r2 + 1 + n, line)
                } else {
                    (line, g.c2 + 1 + n)
                };
                if k.raw.starts_with('=') {
                    let d = if back { -d } else { d };
                    k.raw = refs::offset(&k.raw, if rows { d } else { 0 }, if rows { 0 } else { d });
                } else if let Some(v) = made.get((seeds + n) as usize) {
                    k.raw = v.clone();
                }
                l.push((r, c, k));
            }
        }
        let before = self.place();
        let done = self.cells(l, 0);
        self.active = (g.r1.min(if back && rows { g.r1 - most } else { g.r1 }), if back && !rows { g.c1 - most } else { g.c1 });
        self.corner = if back { (g.r2, g.c2) } else if rows { (g.r2 + most, g.c2) } else { (g.r2, g.c2 + most) };
        let after = self.place();
        if let (Some(s), true) = (self.undo.last_mut(), done) {
            s.before = before;
            s.after = after;
        }
    }

    // ---------------------------------------------------------------- clipboard

    pub fn copy(&self, cut: bool) -> Clip {
        let g = self.used();
        let s = self.sheet();
        let i = self.wb.current;
        let rows: Vec<u32> = (g.r1..=g.r2).filter(|r| s.row_visible(*r)).collect();
        let grid = |f: &dyn Fn(u32, u32) -> String| -> Vec<Vec<String>> { rows.iter().map(|r| (g.c1..=g.c2).map(|c| f(*r, c)).collect()).collect() };
        // Hidden rows stay behind, so the references of a formula move from its own row.
        let raw = rows
            .iter()
            .enumerate()
            .map(|(k, r)| {
                (g.c1..=g.c2)
                    .map(|c| {
                        let v = s.raw(*r, c);
                        let up = i64::from(g.r1 + k as u32) - i64::from(*r);
                        if v.starts_with('=') && up != 0 { refs::offset(&v, up, 0) } else { v }
                    })
                    .collect()
            })
            .collect();
        let all = rows.len() as u32 == g.r2 - g.r1 + 1;
        Clip {
            text: core_more::clip_text(&grid(&|r, c| s.shown_in(r, c, &self.wb.book.sheets))),
            raw,
            cells: rows.iter().map(|r| (g.c1..=g.c2).map(|c| self.state(i, *r, c)).collect()).collect(),
            from: (g.r1, g.c1),
            merges: if all { s.merges.iter().filter(|m| m[0] >= g.r1 && m[2] <= g.r2 && m[1] >= g.c1 && m[3] <= g.c2).copied().collect() } else { Vec::new() },
            cut: cut.then_some((i, g)),
        }
    }

    /// Pastes text from another program, or `own` when the clipboard still holds a copy from Voffice.
    pub fn paste(&mut self, text: &str, own: Option<&Clip>, how: Paste) {
        let at = self.range();
        let own = own.filter(|o| o.text == text || text.trim_end_matches(['\n', '\r']) == o.text.trim_end_matches(['\n', '\r']));
        let Some(clip) = own else {
            let cells = core_more::clip_parse(text);
            let cells = if how == Paste::Transposed { crate::sheet_tools::transpose(&cells) } else { cells };
            let i = self.wb.current;
            let mut l = Vec::new();
            for (a, row) in cells.iter().enumerate() {
                for (b, v) in row.iter().enumerate() {
                    let (r, c) = (at.r1 + a as u32, at.c1 + b as u32);
                    if r < ROWS && c < COLS {
                        let mut k = self.state(i, r, c);
                        // Text from outside never becomes a formula that nobody typed.
                        let (raw, num) = if v.starts_with('=') { (format!("'{v}"), None) } else { typed(v) };
                        k.raw = raw;
                        k.saved = None;
                        if let (Some(n), 0) = (num, k.fmt.num) {
                            k.fmt.num = n;
                        }
                        l.push((r, c, k));
                    }
                }
            }
            let (h, w) = (cells.len() as u32, cells.iter().map(Vec::len).max().unwrap_or(0) as u32);
            if h == 0 || w == 0 {
                return;
            }
            self.cells(l, 0);
            self.select((at.r1, at.c1), (at.r1 + h - 1, at.c1 + w - 1));
            return;
        };
        let turn = how == Paste::Transposed;
        let (h, w) = (clip.raw.len() as u32, clip.raw.first().map_or(0, Vec::len) as u32);
        if h == 0 || w == 0 {
            return;
        }
        let (ph, pw) = if turn { (w, h) } else { (h, w) };
        // A larger selection that the copy fits into a whole number of times is filled with it.
        let (nh, nw) = (at.r2 - at.r1 + 1, at.c2 - at.c1 + 1);
        let times = if clip.cut.is_none() && nh % ph == 0 && nw % pw == 0 && u64::from(nh) * u64::from(nw) < MAX_CELLS { (nh / ph, nw / pw) } else { (1, 1) };
        let shown: Vec<Vec<String>> = core_more::clip_parse(&clip.text);
        let clip = clip.clone();
        let structure = !clip.merges.is_empty() || clip.cut.is_some();
        let go = move |e: &mut SheetEdit| {
            let i = e.wb.current;
            if let Some((sheet, g)) = clip.cut {
                // A cut moves: formulas anywhere that read the moved cells keep reading them.
                let l: Vec<(u32, u32, CellState)> = (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c, CellState::default()))).collect();
                e.put(sheet, &l);
                e.wb.book.sheets[sheet].merges.retain(|m| !(m[0] >= g.r1 && m[2] <= g.r2 && m[1] >= g.c1 && m[3] <= g.c2));
            }
            let mut l = Vec::new();
            for (tr, tc) in (0..times.0).flat_map(|a| (0..times.1).map(move |b| (a, b))) {
                for a in 0..h {
                    for b in 0..w {
                        let (dr, dc) = if turn { (b, a) } else { (a, b) };
                        let (r, c) = (at.r1 + tr * ph + dr, at.c1 + tc * pw + dc);
                        if r >= ROWS || c >= COLS {
                            continue;
                        }
                        let src = &clip.cells[a as usize][b as usize];
                        let mut k = e.state(i, r, c);
                        if how != Paste::Formats {
                            let v = &clip.raw[a as usize][b as usize];
                            k.saved = None;
                            k.raw = if how == Paste::Values {
                                match src.raw.starts_with('=') {
                                    // The value as it was shown when it was copied; a number keeps all of its digits.
                                    true => src.saved_text(&shown, a, b),
                                    false => src.raw.clone(),
                                }
                            } else if v.starts_with('=') && clip.cut.is_none() {
                                refs::offset(v, i64::from(r) - i64::from(clip.from.0 + a), i64::from(c) - i64::from(clip.from.1 + b))
                            } else {
                                src.raw.clone()
                            };
                        }
                        if how != Paste::Values {
                            k.fmt = src.fmt;
                            k.code = src.code.clone();
                        }
                        if how == Paste::All {
                            k.note = src.note.clone();
                        }
                        l.push((r, c, k));
                    }
                }
            }
            e.cells(l, 0);
            if !turn && how == Paste::All && times == (1, 1) {
                let s = e.sheet_mut();
                for m in &clip.merges {
                    let n = [m[0] - clip.from.0 + at.r1, m[1] - clip.from.1 + at.c1, m[2] - clip.from.0 + at.r1, m[3] - clip.from.1 + at.c1];
                    s.merges.retain(|o| o[2] < n[0] || o[0] > n[2] || o[3] < n[1] || o[1] > n[3]);
                    s.merges.push(n);
                }
            }
            if let Some((sheet, g)) = clip.cut {
                e.moved(sheet, g, i, (at.r1, at.c1));
            }
        };
        if structure {
            self.book(0, go);
        } else {
            go(self);
        }
        self.select((at.r1, at.c1), (at.r1 + ph * times.0 - 1, at.c1 + pw * times.1 - 1));
        let after = self.place();
        if let Some(s) = self.undo.last_mut() {
            s.after = after;
        }
    }

    /// After a cut and paste: every reference to a cell inside the moved block goes to its new place.
    fn moved(&mut self, from: usize, g: Range, to: usize, at: (u32, u32)) {
        let names = self.wb.names();
        let (dr, dc) = (i64::from(at.0) - i64::from(g.r1), i64::from(at.1) - i64::from(g.c1));
        let inside = |r1, c1, r2, c2| r1 >= g.r1 && r2 <= g.r2 && c1 >= g.c1 && c2 <= g.c2;
        let mv = |r1: u32, c1: u32, r2: u32, c2: u32| -> Option<[u32; 4]> {
            if !inside(r1, c1, r2, c2) {
                return Some([r1, c1, r2, c2]);
            }
            let f = |v: u32, d: i64| u32::try_from(i64::from(v) + d).ok();
            Some([f(r1, dr)?, f(c1, dc)?, f(r2, dr)?, f(c2, dc)?])
        };
        // Between two sheets only the values and formulas move: references to the old sheet stay as they are.
        if from != to {
            return;
        }
        for (i, s) in self.wb.book.sheets.iter_mut().enumerate() {
            for (r, c, raw) in s.entries() {
                if raw.starts_with('=') {
                    let mut new = refs::rewrite_sheet_refs(&raw, &names[from], mv);
                    if i == from {
                        new = refs::rewrite_refs(&new, mv);
                    }
                    if new != raw {
                        s.set(r, c, &new);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- rows, columns, sheets

    fn many(&mut self, n: u32, live: u32, f: impl Fn(&mut SheetEdit)) {
        self.book(live, |e| (0..n).for_each(|_| f(e)));
    }

    pub fn insert_rows(&mut self) {
        let g = self.range();
        let (i, at) = (self.wb.current, g.r1);
        self.many((g.r2 - g.r1 + 1).min(1000), 0, |e| e.wb.book.insert_row(i, at));
    }
    pub fn insert_cols(&mut self) {
        let g = self.range();
        let (i, at) = (self.wb.current, g.c1);
        self.many((g.c2 - g.c1 + 1).min(200), 0, |e| e.wb.book.insert_col(i, at));
    }
    pub fn delete_rows(&mut self) {
        let g = self.range();
        let last = g.r2.min(self.sheet().rows().max(g.r1 + 1) - 1);
        let (i, at) = (self.wb.current, g.r1);
        self.many(last - g.r1 + 1, 0, |e| e.wb.book.delete_row(i, at));
        self.select((at, self.active.1), (at, self.active.1));
    }
    pub fn delete_cols(&mut self) {
        let g = self.range();
        let last = g.c2.min(self.sheet().cols().max(g.c1 + 1) - 1);
        let (i, at) = (self.wb.current, g.c1);
        self.many(last - g.c1 + 1, 0, |e| e.wb.book.delete_col(i, at));
        self.select((self.active.0, at), (self.active.0, at));
    }

    pub fn hide(&mut self, rows: bool, on: bool) {
        let g = self.range();
        self.book(0, |e| {
            let s = e.sheet_mut();
            let (set, a, b) = if rows { (&mut s.hidden_rows, g.r1, g.r2) } else { (&mut s.hidden_cols, g.c1, g.c2) };
            if on {
                set.extend(a..=b.min(a + 100_000));
            } else {
                // Also the hidden ones just beside the selection, which nobody can select.
                let mut lo = a;
                while lo > 0 && set.contains(&(lo - 1)) {
                    lo -= 1;
                }
                let mut hi = b;
                while set.contains(&(hi + 1)) {
                    hi += 1;
                }
                set.retain(|v| !(lo..=hi).contains(v));
            }
        });
    }

    /// Column widths in characters, for every column of the selection when `c` is in it.
    pub fn set_width(&mut self, c: u32, w: Option<f32>, live: u32) {
        let g = self.range();
        let (a, b) = if g.whole_cols() && (g.c1..=g.c2).contains(&c) { (g.c1, g.c2.min(g.c1 + 2000)) } else { (c, c) };
        self.book(live, |e| (a..=b).for_each(|c| e.sheet_mut().set_col_width(c, w)));
    }

    /// Makes columns as wide as their text.
    pub fn fit_width(&mut self, c: u32, measure: Measure) {
        let g = self.range();
        let last = self.sheet().cols().max(c + 1) - 1;
        let (a, b) = if g.whole_cols() && (g.c1..=g.c2).contains(&c) { (g.c1, g.c2.min(last)) } else { (c, c) };
        let i = self.wb.current;
        let w: Vec<(u32, f32)> = (a..=b).map(|c| (c, sheet_grid::px_col(self.sheet(), sheet_grid::fit_col(&self.wb.book, i, c, &mut *measure)))).collect();
        self.book(0, |e| w.into_iter().for_each(|(c, w)| e.sheet_mut().set_col_width(c, Some(w))));
    }

    /// Row heights in points; None: as high as the text.
    pub fn set_height(&mut self, r: u32, h: Option<f32>, live: u32) {
        let g = self.range();
        let (a, b) = if g.whole_rows() && (g.r1..=g.r2).contains(&r) { (g.r1, g.r2.min(g.r1 + 10_000)) } else { (r, r) };
        self.book(live, |e| {
            let s = e.sheet_mut();
            for r in a..=b {
                match h {
                    Some(h) => s.row_heights.insert(r, h.clamp(0.0, 409.0)),
                    None => s.row_heights.remove(&r),
                };
            }
        });
    }

    /// Freezes the rows over and the columns left of the active cell, or everything free again.
    pub fn freeze(&mut self, rows: u32, cols: u32) {
        self.book(0, |e| {
            let s = e.sheet_mut();
            s.freeze_rows = rows.min(100);
            s.freeze_cols = cols.min(50);
        });
    }

    pub fn merge(&mut self) {
        let g = self.used();
        if g.one() {
            return;
        }
        self.book(0, |e| {
            // The first cell with text gives the text.
            let i = e.wb.current;
            let first = (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c))).find(|(r, c)| !e.sheet().raw(*r, *c).is_empty());
            let k = first.map(|(r, c)| e.state(i, r, c));
            let l: Vec<(u32, u32, CellState)> = e
                .list(g, |_, _, k| {
                    k.raw.clear();
                    k.saved = None;
                })
                .into_iter()
                .map(|(r, c, o)| if (r, c) == (g.r1, g.c1) { (r, c, k.clone().unwrap_or(o)) } else { (r, c, o) })
                .collect();
            e.put(i, &l);
            let s = e.sheet_mut();
            s.merges.retain(|m| m[2] < g.r1 || m[0] > g.r2 || m[3] < g.c1 || m[1] > g.c2);
            s.merges.push([g.r1, g.c1, g.r2, g.c2]);
        });
        self.select((g.r1, g.c1), (g.r1, g.c1));
    }

    /// How many cells with text a merge would empty.
    pub fn merge_loses(&self) -> usize {
        let g = self.used();
        let s = self.sheet();
        (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |c| (r, c))).filter(|(r, c)| !s.raw(*r, *c).is_empty()).count().saturating_sub(1)
    }

    pub fn unmerge(&mut self) {
        let g = self.range();
        self.book(0, |e| e.sheet_mut().merges.retain(|m| m[2] < g.r1 || m[0] > g.r2 || m[3] < g.c1 || m[1] > g.c2));
    }

    /// The block that a sort or a filter works on, and whether its first row looks like titles.
    pub fn table(&self) -> (Range, bool) {
        let g = self.used();
        let g = if g.r1 == g.r2 { self.region(self.active.0, self.active.1) } else { g };
        let s = self.sheet();
        let num = |r: u32, c: u32| s.raw(r, c).parse::<f64>().is_ok() || s.raw(r, c).starts_with('=');
        let head = g.r2 > g.r1 && (g.c1..=g.c2).all(|c| !num(g.r1, c)) && ((g.c1..=g.c2).any(|c| num(g.r1 + 1, c)) || (g.c1..=g.c2).all(|c| s.fmt_of(g.r1, c).bold));
        (g, head)
    }

    /// Sorts rows of the block by a column. Formulas, formats and notes move with their row.
    /// False when merged cells in the block make a sort impossible.
    pub fn sort(&mut self, g: Range, head: bool, c: u32, up: bool) -> bool {
        let from = g.r1 + u32::from(head);
        if from >= g.r2 {
            return true;
        }
        let i = self.wb.current;
        let key = |r: u32| {
            use crate::Value as V;
            match self.wb.book.value(i, r, c) {
                V::Number(n) => core_more::SortValue { number: Some(n), blank: false, text: String::new() },
                v => {
                    let text = v.display();
                    core_more::SortValue { number: None, blank: text.is_empty(), text }
                }
            }
        };
        let keys: Vec<Vec<core_more::SortValue>> = (from..=g.r2).map(|r| vec![key(r)]).collect();
        let merges: Vec<i32> = self.sheet().merges.iter().filter(|m| m[1] <= g.c2 && m[3] >= g.c1).flat_map(|m| m.map(|v| v as i32)).collect();
        let order = core_more::sort_rows_order(&keys, &[up], &merges, from as i32, g.r2 as i32);
        if order.is_empty() {
            return false;
        }
        let order: Vec<u32> = order.into_iter().map(|r| r as u32).collect();
        let mut l = Vec::new();
        for (k, r) in order.iter().enumerate() {
            let to = from + k as u32;
            for c in g.c1..=g.c2 {
                let mut s = self.state(i, *r, c);
                if s.raw.starts_with('=') && to != *r {
                    s.raw = refs::offset(&s.raw, i64::from(to) - i64::from(*r), 0);
                    s.saved = None;
                }
                l.push((to, c, s));
            }
        }
        self.cells(l, 0);
        true
    }

    pub fn toggle_filter(&mut self) {
        if self.sheet().filter.is_some() {
            self.book(0, |e| e.sheet_mut().filter = None);
            return;
        }
        let (g, _) = self.table();
        self.book(0, |e| e.sheet_mut().filter = Some(AutoFilter { row: g.r1, c1: g.c1, c2: g.c2, last: Some(g.r2), ..Default::default() }));
    }

    /// The texts of a filtered column, with how many rows have each, and whether they show now.
    pub fn filter_values(&self, c: u32) -> Vec<(String, usize, bool)> {
        let s = self.sheet();
        let Some(f) = &s.filter else { return Vec::new() };
        let mut f = f.clone();
        f.grow(s);
        let end = f.last.map_or(s.rows(), |l| (l + 1).min(s.rows()));
        // Only the filter of this column says which of its texts show.
        f.cols.retain(|x| x.0 == c);
        f.more.retain(|x| x.0 == c);
        f.color_cols.retain(|x| x.0 == c);
        let mut m: BTreeMap<String, (usize, bool)> = BTreeMap::new();
        for r in f.row + 1..end {
            let e = m.entry(s.shown_in(r, c, &self.wb.book.sheets)).or_default();
            e.0 += 1;
            e.1 |= f.passes(s, r);
        }
        let mut v: Vec<(String, usize, bool)> = m.into_iter().map(|(t, (n, on))| (t, n, on)).collect();
        v.sort_by(|a, b| match (a.0.replace(',', "").parse::<f64>(), b.0.replace(',', "").parse::<f64>()) {
            (Ok(x), Ok(y)) => x.total_cmp(&y),
            _ => a.0.to_lowercase().cmp(&b.0.to_lowercase()),
        });
        v
    }

    /// Shows only rows with these texts in a column; None shows all.
    pub fn set_filter(&mut self, c: u32, texts: Option<Vec<String>>) {
        self.book(0, |e| {
            let s = e.sheet_mut();
            if let Some(mut f) = s.filter.take() {
                f.grow(s);
                f.clear(c);
                if let Some(t) = texts {
                    f.cols.push((c, t));
                    f.cols.sort_by_key(|x| x.0);
                }
                s.filter = Some(f);
            }
        });
    }

    pub fn add_rule(&mut self, r: CondRule) {
        self.book(0, |e| e.sheet_mut().cond.insert(0, r));
    }

    pub fn clear_rules(&mut self) {
        let g = self.range();
        self.book(0, |e| e.sheet_mut().cond.retain(|r| r.r2 < g.r1 || r.r1 > g.r2 || r.c2 < g.c1 || r.c1 > g.c2));
    }

    /// A rule for what the selected cells take, or none.
    pub fn set_validation(&mut self, v: Option<Validation>) {
        let g = self.range();
        self.book(0, |e| {
            let l = &mut e.sheet_mut().validations;
            l.retain(|r| r.r2 < g.r1 || r.r1 > g.r2 || r.c2 < g.c1 || r.c1 > g.c2);
            if let Some(v) = v {
                l.push(Validation { r1: g.r1, c1: g.c1, r2: g.r2, c2: g.c2, ..v });
            }
        });
    }

    /// A chart of the table around the active cell.
    pub fn add_chart(&mut self, kind: u8, title: &str, place: Option<Place>) {
        let (g, head) = self.table();
        self.book(0, |e| e.sheet_mut().charts.push(ChartSpec { kind, r1: g.r1, c1: g.c1, r2: g.r2, c2: g.c2, header: head, title: title.into(), place, ..Default::default() }));
    }

    pub fn change_chart(&mut self, k: usize, f: impl FnOnce(&mut ChartSpec)) {
        self.book(0, |e| {
            if let Some(c) = e.sheet_mut().charts.get_mut(k) {
                f(c);
            }
        });
    }

    pub fn title_chart(&mut self, k: usize, title: &str) {
        self.book(0, |e| {
            if let Some(c) = e.sheet_mut().charts.get_mut(k) {
                c.retitle(title);
            }
        });
    }

    /// Moves chart `k` or gives it another size. `now`: where it is, for a chart that has no place yet.
    pub fn place_chart(&mut self, k: usize, live: u32, now: Place, f: impl FnOnce(&mut Place)) {
        self.book(live, |e| {
            let s = e.sheet_mut();
            let n = s.charts.len();
            if let Some(c) = s.charts.get_mut(k) {
                f(c.place.get_or_insert(now));
            } else if let Some(c) = s.kept_charts.get_mut(k - n) {
                f(&mut c.place);
            }
        });
    }

    pub fn delete_chart(&mut self, k: usize) {
        self.book(0, |e| {
            let s = e.sheet_mut();
            let n = s.charts.len();
            if k < n {
                s.charts.remove(k);
            } else if k < s.chart_count() {
                s.kept_charts.remove(k - n);
            }
        });
    }

    pub fn add_picture(&mut self, data: Vec<u8>, ext: &str, w: i32, h: i32) {
        let (row, col) = self.active;
        // At most 480 pixels wide at first.
        let k = (480.0 / f64::from(w.max(1))).min(1.0) * 9525.0;
        let p = SheetPic { row, col, dx: 0, dy: 0, cx: (f64::from(w) * k) as i64, cy: (f64::from(h) * k) as i64, data, ext: ext.into(), file: None };
        self.book(0, |e| e.sheet_mut().pictures.push(p));
    }

    pub fn change_picture(&mut self, k: usize, live: u32, f: impl FnOnce(&mut SheetPic)) {
        self.book(live, |e| {
            if let Some(p) = e.sheet_mut().pictures.get_mut(k) {
                f(p);
            }
        });
    }

    pub fn delete_picture(&mut self, k: usize) {
        self.book(0, |e| {
            let l = &mut e.sheet_mut().pictures;
            if k < l.len() {
                l.remove(k);
            }
        });
    }

    /// A sum (or another total) of each value of a column, on a new sheet.
    pub fn pivot(&mut self, row: usize, col: Option<usize>, value: usize, agg: Agg) -> bool {
        let (g, _) = self.table();
        if g.r2 <= g.r1 {
            return false;
        }
        let i = self.wb.current;
        let headers: Vec<String> = (g.c1..=g.c2).map(|c| self.wb.shown(i, g.r1, c)).collect();
        let rows: Vec<Vec<crate::Value>> = (g.r1 + 1..=g.r2).map(|r| (g.c1..=g.c2).map(|c| self.wb.book.value(i, r, c)).collect()).collect();
        let spec = PivotSpec::new(vec![row], col.into_iter().collect(), value, agg);
        let t = sheet_analysis::pivot_values(&headers, &rows, &spec).to_string_grid(&headers, &spec);
        self.book(0, |e| {
            e.wb.add_sheet();
            let s = e.sheet_mut();
            for (r, line) in t.iter().enumerate() {
                for (c, v) in line.iter().enumerate() {
                    s.set(r as u32, c as u32, v);
                    if r == 0 {
                        s.set_fmt(r as u32, c as u32, CellFmt { bold: true, ..Default::default() });
                    }
                }
            }
            e.active = (0, 0);
            e.corner = (0, 0);
        });
        true
    }

    /// Splits the texts of the first selected column at a sign.
    pub fn split_column(&mut self, sign: char) {
        let g = self.used();
        let s = self.sheet();
        let raws: Vec<String> = (g.r1..=g.r2).map(|r| s.raw(r, g.c1)).collect();
        let merged: Vec<bool> = (g.r1..=g.r2).map(|r| !self.area(r, g.c1).one()).collect();
        let (w, _) = core_more::text_to_columns_plan(&raws, &merged, sign);
        self.write(w, Range { r1: g.r1, c1: g.c1, ..g });
    }

    /// Takes out rows that are the same as a row before them. Returns how many went.
    pub fn remove_duplicates(&mut self) -> usize {
        let (g, head) = self.table();
        let from = g.r1 + u32::from(head);
        let i = self.wb.current;
        let mut seen = std::collections::HashSet::new();
        let keep: Vec<u32> = (from..=g.r2).filter(|r| seen.insert((g.c1..=g.c2).map(|c| self.wb.shown(i, *r, c).to_lowercase()).collect::<Vec<_>>())).collect();
        let gone = (g.r2 - from + 1) as usize - keep.len();
        if gone > 0 {
            let mut l = Vec::new();
            for (k, to) in (from..=g.r2).enumerate() {
                for c in g.c1..=g.c2 {
                    let s = keep.get(k).map_or_else(CellState::default, |r| {
                        let mut s = self.state(i, *r, c);
                        if s.raw.starts_with('=') && *r != to {
                            s.raw = refs::offset(&s.raw, i64::from(to) - i64::from(*r), 0);
                            s.saved = None;
                        }
                        s
                    });
                    l.push((to, c, s));
                }
            }
            self.cells(l, 0);
        }
        gone
    }

    /// A SUM (or another function) under or beside the numbers, as the Σ button does. Returns the formula and its cell.
    pub fn auto_sum(&self, name: &str) -> Option<((u32, u32), String)> {
        let g = self.used();
        let s = self.sheet();
        let num = |r: u32, c: u32| matches!(self.wb.book.value(self.wb.current, r, c), crate::Value::Number(_)) && !s.raw(r, c).is_empty();
        if !g.one() {
            let (r, c) = if g.c1 == g.c2 || g.r1 != g.r2 { (g.r2 + 1, g.c1) } else { (g.r1, g.c2 + 1) };
            return Some(((r, c), format!("={name}({})", g.name())));
        }
        let (r, c) = self.active;
        let up = (0..r).rev().take_while(|k| num(*k, c)).last();
        let left = (0..c).rev().take_while(|k| num(r, *k)).last();
        let range = match (up, left) {
            (Some(a), _) => Range { r1: a, c1: c, r2: r - 1, c2: c },
            (_, Some(a)) => Range { r1: r, c1: a, r2: r, c2: c - 1 },
            _ => return Some(((r, c), format!("={name}()"))),
        };
        Some(((r, c), format!("={name}({})", range.name())))
    }

    /// (count of full cells, count of numbers, sum, least, most) of the selection.
    pub fn totals(&self) -> (usize, usize, f64, f64, f64) {
        let g = self.used();
        let i = self.wb.current;
        let s = self.sheet();
        let mut t = (0, 0, 0.0, f64::INFINITY, f64::NEG_INFINITY);
        if u64::from(g.r2 - g.r1 + 1) * u64::from(g.c2 - g.c1 + 1) > 300_000 {
            return t;
        }
        for r in (g.r1..=g.r2).filter(|r| s.row_visible(*r)) {
            for c in g.c1..=g.c2 {
                if s.raw(r, c).is_empty() {
                    continue;
                }
                t.0 += 1;
                if let crate::Value::Number(n) = self.wb.book.value(i, r, c) {
                    t.1 += 1;
                    t.2 += n;
                    t.3 = t.3.min(n);
                    t.4 = t.4.max(n);
                }
            }
        }
        t
    }

    // ---------------------------------------------------------------- find

    /// Cells with a text, in their value or their formula: (sheet, row, column).
    pub fn find(&self, what: &str, case: bool, whole: bool) -> Vec<(usize, u32, u32)> {
        let mut out = Vec::new();
        for (i, s) in self.wb.book.sheets.iter().enumerate().filter(|x| !x.1.hidden) {
            let mut l: Vec<(u32, u32)> = s.entries().into_iter().filter(|(r, c, raw)| !super::text::find(raw, what, case, whole).is_empty() || !super::text::find(&s.shown_in(*r, *c, &self.wb.book.sheets), what, case, whole).is_empty()).map(|(r, c, _)| (r, c)).collect();
            l.sort_unstable();
            out.extend(l.into_iter().map(|(r, c)| (i, r, c)));
        }
        out
    }

    /// Replaces a text in the given cells of the current sheet. Formulas change too; the shown text of a number format does not.
    pub fn replace(&mut self, cells: &[(u32, u32)], what: &str, with: &str, case: bool, whole: bool) -> usize {
        let i = self.wb.current;
        let mut n = 0;
        let l = cells
            .iter()
            .filter_map(|(r, c)| {
                let mut k = self.state(i, *r, *c);
                let hits = super::text::find(&k.raw, what, case, whole);
                if hits.is_empty() {
                    return None;
                }
                n += hits.len();
                for (a, b) in hits.into_iter().rev() {
                    k.raw.replace_range(a..b, with);
                }
                k.saved = None;
                Some((*r, *c, k))
            })
            .collect();
        self.cells(l, 0);
        n
    }
}

impl CellState {
    fn saved_text(&self, shown: &[Vec<String>], a: u32, b: u32) -> String {
        let t = shown.get(a as usize).and_then(|r| r.get(b as usize)).cloned().unwrap_or_default();
        let (raw, _) = typed(&t);
        raw
    }
}
