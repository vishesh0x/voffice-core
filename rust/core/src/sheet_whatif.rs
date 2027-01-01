//! What-if tables: one formula calculated again and again with other values in one or two of its cells. Excel has them as
//! "data tables", LibreOffice as MULTIPLE.OPERATIONS(formula, cell, value, ...). Here each cell has that function; an Excel
//! file gets the table back.

use crate::funcs::Ctx;
use crate::parser::{Area, Val};
use crate::sheet::Sheet;
use crate::xml::Node;
use crate::{parse_ref, ref_name, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const NAME: &str = "MULTIPLE.OPERATIONS";

thread_local! {
    /// The cells that have another value now: sheet, row, column, value.
    static OTHER: RefCell<Vec<(String, u32, u32, Val)>> = const { RefCell::new(Vec::new()) };
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Whether some cells have other values than their own now.
pub(crate) fn on() -> bool {
    ON.with(Cell::get)
}

/// The value that a cell has in the calculation of a what-if table, when that is another one.
pub(crate) fn other(s: &Sheet, r: u32, c: u32) -> Option<Val> {
    if !ON.with(Cell::get) {
        return None;
    }
    OTHER.with(|o| o.borrow().iter().rev().find(|x| (x.1, x.2) == (r, c) && x.0 == s.name).map(|x| x.3.clone()))
}

/// MULTIPLE.OPERATIONS(formula, cell, value [, cell, value]...): the formula of a cell with other values in other cells.
pub(crate) fn operations(args: &[Val], cx: &Ctx) -> Result<Val, String> {
    if args.len() < 3 || args.len().is_multiple_of(2) {
        return Err("#ERR!".into());
    }
    let one = |k: usize| -> Result<(&Sheet, &Area), String> {
        let a = cx.area(k).ok_or_else(|| "#REF!".to_string())?;
        Ok((cx.area_sheet(a)?, a))
    };
    let (on, formula) = one(0)?;
    let mut new = Vec::new();
    for k in (1..args.len()).step_by(2) {
        let (s, cell) = one(k)?;
        let v = match &args[k + 1] {
            Val::Grid(g) => g.get(0, 0),
            v => v.clone(),
        };
        new.push((s.name.clone(), cell.r1, cell.c1, v));
    }
    let alone = [on];
    let all: Vec<&Sheet> = match cx.book() {
        Some(b) => b.iter().collect(),
        None => alone.to_vec(),
    };
    let kept: Vec<_> = all.iter().map(|s| s.cache_out()).collect();
    let (was, count) = (ON.with(|o| o.replace(true)), new.len());
    OTHER.with(|o| o.borrow_mut().extend(new));
    let v = on.cell_val(formula.r1, formula.c1, cx.book());
    OTHER.with(|o| {
        let mut o = o.borrow_mut();
        let n = o.len().saturating_sub(count);
        o.truncate(n);
    });
    ON.with(|o| o.set(was));
    for (s, k) in all.iter().zip(kept) {
        s.cache_in(k);
    }
    match v {
        Val::Err(e) => Err(e),
        Val::Blank => Ok(Val::Num(0.0)),
        v => Ok(v),
    }
}

// ------------------------------------------------------------------ Excel files

/// A data table of an Excel file: its cells, and the cells that get the values at its left and above it.
#[derive(Debug, Clone, PartialEq)]
struct Table {
    area: [u32; 4],
    /// Gets the values of the column at the left.
    left: Option<(u32, u32)>,
    /// Gets the values of the row above.
    above: Option<(u32, u32)>,
}

fn table_of(f: &Node) -> Option<Table> {
    let on = |k: &str| matches!(f.attr(k), Some("1" | "true"));
    let at = |k: &str| f.attr(k).and_then(|r| parse_ref(r.trim()));
    let (a, b) = f.attr("ref").map(|r| r.split_once(':').unwrap_or((r, r)))?;
    let ((r1, c1), (r2, c2)) = (parse_ref(a)?, parse_ref(b)?);
    if on("del1") || on("del2") || r1 == 0 || c1 == 0 || r2 < r1 || c2 < c1 || u64::from(r2 - r1 + 1) * u64::from(c2 - c1 + 1) > 100_000 {
        return None;
    }
    let (left, above) = if on("dt2D") { (at("r2"), at("r1")) } else if on("dtr") { (None, at("r1")) } else { (at("r1"), None) };
    if left.is_none() && above.is_none() || on("dt2D") && (left.is_none() || above.is_none()) {
        return None;
    }
    Some(Table { area: [r1, c1, r2, c2], left, above })
}

impl Table {
    fn formula(&self, r: u32, c: u32) -> String {
        let [r1, c1, ..] = self.area;
        let fixed = |(r, c): (u32, u32)| format!("${}${}", crate::refs::col_name(c), r + 1);
        let (head, side) = (format!("{}${r1}", crate::refs::col_name(c)), format!("${}{}", crate::refs::col_name(c1 - 1), r + 1));
        match (self.left, self.above) {
            (Some(l), Some(a)) => format!("={NAME}({},{},{side},{},{head})", fixed((r1 - 1, c1 - 1)), fixed(l), fixed(a)),
            (Some(l), None) => format!("={NAME}({head},{},{side})", fixed(l)),
            (None, Some(a)) => format!("={NAME}({side},{},{head})", fixed(a)),
            (None, None) => String::new(),
        }
    }

    /// The table that a formula of a cell is a part of, without its end.
    fn guess(f: &str, r: u32, c: u32) -> Option<Table> {
        let inner = f.strip_prefix('=')?;
        let inner = inner.get(..NAME.len()).filter(|n| n.eq_ignore_ascii_case(NAME)).map(|_| inner[NAME.len()..].trim())?;
        let args: Vec<(u32, u32)> = inner.strip_prefix('(')?.strip_suffix(')')?.split(',').map(|a| parse_ref(&a.trim().replace('$', ""))).collect::<Option<_>>()?;
        let open = |r1: u32, c1: u32, left, above| (r1 <= r && c1 <= c).then_some(Table { area: [r1, c1, 0, 0], left, above });
        match args[..] {
            // The formula stands above, the value at the left.
            [(fr, fc), cell, (vr, vc)] if fc == c && vr == r && vc < c => open(fr + 1, vc + 1, Some(cell), None),
            [(fr, fc), cell, (vr, vc)] if fr == r && vc == c && vr < r => open(vr + 1, fc + 1, None, Some(cell)),
            [(fr, fc), a, va, b, vb] => {
                let (left, above) = if va == (r, fc) && vb == (fr, c) { (a, b) } else if vb == (r, fc) && va == (fr, c) { (b, a) } else { return None };
                open(fr + 1, fc + 1, Some(left), Some(above))
            }
            _ => None,
        }
    }
}

/// Puts the function in the cells of the data tables. `list`: the `f` elements. The values of the file are in the cells.
pub(crate) fn read(s: &mut Sheet, list: &[Node]) {
    for t in list.iter().filter_map(table_of) {
        for r in t.area[0]..=t.area[2] {
            for c in t.area[1]..=t.area[3] {
                let old = s.value(r, c);
                let had = s.has(r, c);
                s.set(r, c, &t.formula(r, c));
                if had && !matches!(old, Value::Error(_)) {
                    s.saved_values.insert((r, c), old);
                }
            }
        }
    }
}

/// The data tables that the formulas of a sheet make: for each cell of one, the `f` element of the first cell, else nothing.
pub(crate) fn tables(s: &Sheet) -> BTreeMap<(u32, u32), Option<String>> {
    let mut groups: Vec<(Table, Vec<(u32, u32)>)> = Vec::new();
    for (r, c) in s.formula_cells() {
        let raw = s.raw(r, c);
        let Some(t) = raw.get(1..).filter(|f| f.get(..NAME.len()).is_some_and(|n| n.eq_ignore_ascii_case(NAME))).and_then(|_| Table::guess(&raw, r, c)) else { continue };
        match groups.iter_mut().find(|g| g.0 == t) {
            Some(g) => g.1.push((r, c)),
            None => groups.push((t, vec![(r, c)])),
        }
    }
    let mut out = BTreeMap::new();
    for (t, cells) in groups {
        let [r1, c1, ..] = t.area;
        let (Some(r2), Some(c2)) = (cells.iter().map(|k| k.0).max(), cells.iter().map(|k| k.1).max()) else { continue };
        // Only a full table is one for Excel.
        if cells.len() as u64 != u64::from(r2 - r1 + 1) * u64::from(c2 - c1 + 1) {
            continue;
        }
        let name = |k: Option<(u32, u32)>| k.map(|k| ref_name(k.0, k.1)).unwrap_or_default();
        let kind = match (t.left, t.above) {
            (Some(_), Some(_)) => format!("dt2D=\"1\" dtr=\"1\" r1=\"{}\" r2=\"{}\"", name(t.above), name(t.left)),
            (Some(_), None) => format!("dt2D=\"0\" dtr=\"0\" r1=\"{}\"", name(t.left)),
            _ => format!("dt2D=\"0\" dtr=\"1\" r1=\"{}\"", name(t.above)),
        };
        let first = format!("<f t=\"dataTable\" ref=\"{}:{}\" {kind}/>", ref_name(r1, c1), ref_name(r2, c2));
        out.extend(cells.into_iter().map(|k| (k, (k == (r1, c1)).then(|| first.clone()))));
    }
    out
}

/// Looks for the number in the cell `x` that makes the formula in the cell `f` give `goal`. The cell keeps the number that was
/// found; without one it keeps what it had.
pub fn goal_seek(book: &mut crate::Book, i: usize, f: (u32, u32), goal: f64, x: (u32, u32)) -> Option<f64> {
    let old = book.sheets.get(i)?.raw(x.0, x.1);
    let start = old.parse::<f64>().unwrap_or(0.0);
    let near = 1e-9 * goal.abs().max(1.0);
    let best: std::cell::Cell<Option<(f64, f64)>> = Default::default();
    let gap = |book: &mut crate::Book, v: f64| -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        book.sheets[i].set(x.0, x.1, &format!("{}", v + 0.0));
        book.changed();
        let crate::Value::Number(n) = book.value(i, f.0, f.1) else { return None };
        let d = n - goal;
        if d.is_finite() && best.get().is_none_or(|b| d.abs() < b.1.abs()) {
            best.set(Some((v, d)));
        }
        d.is_finite().then_some(d)
    };
    let done = |d: f64| d.abs() <= near;
    // The line through the last two points shows where to look next.
    let step = (start.abs() * 0.01).max(0.01);
    let (mut a, mut b) = (start, start + step);
    let (mut fa, mut fb) = (gap(book, a), gap(book, b));
    for _ in 0..100 {
        let (Some(p), Some(q)) = (fa, fb) else { break };
        if done(p) || done(q) || p == q {
            break;
        }
        let c = b - q * (b - a) / (q - p);
        (a, fa) = (b, fb);
        (b, fb) = (c, gap(book, c));
    }
    if best.get().is_none_or(|b| !done(b.1)) {
        // Two points around the goal, farther and farther from the start; then the half between them again and again.
        let mut pair = None;
        let mut last = [(start, gap(book, start)); 2];
        'far: for k in 0..60 {
            for (side, sign) in [(0, 1.0), (1, -1.0)] {
                let v = start + sign * step * 2f64.powi(k);
                let d = gap(book, v);
                if let (Some(p), Some(q)) = (last[side].1, d) {
                    if p.signum() != q.signum() {
                        pair = Some((last[side].0, p, v));
                        break 'far;
                    }
                }
                last[side] = (v, d);
            }
        }
        if let Some((mut a, p, mut b)) = pair {
            for _ in 0..200 {
                let c = a + (b - a) / 2.0;
                match gap(book, c) {
                    Some(d) if done(d) => break,
                    Some(d) if d.signum() == p.signum() => a = c,
                    Some(_) => b = c,
                    None => break,
                }
            }
        }
    }
    let found = best.get().filter(|b| done(b.1)).map(|b| b.0);
    // 14.999999999998 is 15.
    let found = found.map(|v| {
        let short = format!("{v:.11e}").parse().unwrap_or(v);
        if gap(book, short).is_some_and(done) { short } else { v }
    });
    book.sheets[i].set(x.0, x.1, &found.map_or(old, |v| format!("{}", v + 0.0)));
    book.changed();
    found
}
