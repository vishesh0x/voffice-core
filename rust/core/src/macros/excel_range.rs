//! The members of a range of cells for a macro.

use super::excel::*;
use super::run::{no_files, Args, Machine};
use super::syntax::Type;
use super::value::*;
use crate::edit::sheet::{Paste, Range};
use crate::sheet_filter::{Is, Test};
use crate::sheet_grid::{Grid, COLS, ROWS, USUAL_COL};
use crate::{numfmt, refs, AutoFilter, CellFmt, Sheet};
use std::sync::Arc;

/// What a search looks for.
#[derive(Clone, Debug)]
pub(super) struct Search {
    pub what: String,
    pub place: i32,
    pub whole: bool,
    pub by_cols: bool,
    pub back: bool,
    pub case: bool,
}

/// The sort order that `Worksheet.Sort` collects before it works.
#[derive(Clone, Debug, Default)]
pub(super) struct Sorter {
    pub sheet: u32,
    pub keys: Vec<(Cells, bool)>,
    pub cells: Option<Cells>,
    pub header: i32,
    pub sideways: bool,
}

/// The most cells that one statement fills.
const MOST: u64 = 2_000_000;

fn not_known<T>(n: &str) -> Res<T> {
    fault_with(438, format!("Voffice does not know \"Range.{n}\""))
}

fn too_large<T>() -> Res<T> {
    fail("The range is too large")
}

fn up_from(n: i32) -> Option<bool> {
    match n {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The text of a cell as a formula has it: constants as a person would type them.
fn formula_text(s: &Sheet, r: u32, c: u32) -> String {
    let raw = s.raw(r, c);
    match raw.strip_prefix('\'') {
        Some(t) => t.to_string(),
        None => raw,
    }
}

impl Item {
    // ------------------------------------------------------------ reading

    /// One value for one cell; an array for more.
    fn read(&self, c: &Cells, one: impl Fn(&State, u32, u32) -> Res<Value>) -> Res<Value> {
        let (st, g) = (&*self.st, c.first());
        if g.one() {
            return one(st, g.r1, g.c1);
        }
        let mut out = Array::new(Type::Variant, vec![(1, rows_of(g) as i32), (1, cols_of(g) as i32)], || Value::Empty)?;
        // Whole columns have values only where the sheet has cells.
        if let Some(w) = Cells::one(c.sheet, g).worked(st)?.first() {
            for r in w.r1..=w.r2 {
                for k in w.c1..=w.c2 {
                    out.items[(k - g.c1) as usize * rows_of(g) as usize + (r - g.r1) as usize] = one(st, r, k)?;
                }
            }
        }
        Ok(Value::array(out))
    }

    pub fn range(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = c.first();
        let id = c.sheet;
        let one = |g: Range| self.cells(Cells::one(id, g));
        let nothing = Ok(Value::Empty);
        match n {
            "" | "item" | "_default" if !a.is_empty() => Ok(self.cells(cell_at(m, c, a)?)),
            "" | "value" | "_default" => self.read(c, |st, r, c| st.value(id, r, c, false)),
            "value2" => self.read(c, |st, r, c| st.value(id, r, c, true)),
            "formula" | "formula2" | "formulalocal" | "formula2local" | "formulaarray" => {
                if n == "formulaarray" && !g.one() {
                    return self.range(m, &Cells::one(id, Range::cell(g.r1, g.c1)), n, a);
                }
                self.read(c, |st, r, c| st.sheet(id, |s| Value::text(formula_text(s, r, c))))
            }
            "formular1c1" | "formular1c1local" | "formula2r1c1" => self.read(c, |st, r, c| {
                st.sheet(id, |s| {
                    let t = formula_text(s, r, c);
                    Value::text(if t.starts_with('=') { to_r1c1(&t, r, c) } else { t })
                })
            }),
            "text" => {
                st.fresh();
                let i = st.index(id)?;
                let shown = |r: u32, c: u32| {
                    let ed = st.ed.borrow();
                    let all = &ed.0.wb.book.sheets;
                    all[i].shown_in(r, c, all)
                };
                let first = shown(g.r1, g.c1);
                let same = c.worked(st)?.iter().all(|g| (g.r1..=g.r2).all(|r| (g.c1..=g.c2).all(|c| shown(r, c) == first)));
                Ok(if same { Value::text(first) } else { Value::Null })
            }
            "hasformula" => c.same(st, |s, r, c| s.raw(r, c).starts_with('='), Value::Bool),
            "hasarray" => c.same(st, |s, r, c| s.fixed.get(&(r, c)).is_some_and(|f| f.0 > 0), Value::Bool),
            "address" | "addresslocal" => {
                let (rows, cols) = (bool_at(m, a, 0, "rowabsolute")?.unwrap_or(true), bool_at(m, a, 1, "columnabsolute")?.unwrap_or(true));
                let r1c1 = int_at(m, a, 2, "referencestyle")? == Some(-4150);
                let t = if r1c1 { c.r1c1() } else { c.address(rows, cols) };
                if bool_at(m, a, 3, "external")?.unwrap_or(false) {
                    let name = st.sheet(id, |s| s.name.clone())?;
                    let plain = |t: &str| t.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) && !t.starts_with(|c: char| c.is_ascii_digit());
                    let book = format!("[{}]{}", st.name, name);
                    return Ok(Value::text(if plain(&st.name) && plain(&name) { format!("{book}!{t}") } else { format!("'{}'!{t}", book.replace('\'', "''")) }));
                }
                Ok(Value::text(t))
            }
            "row" => Ok(Value::Long(g.r1 as i32 + 1)),
            "column" => Ok(Value::Long(g.c1 as i32 + 1)),
            "rows" | "columns" => Ok(self.cells(lines(m, c, a, n == "rows")?)),
            "count" | "countlarge" | "cellscount" => {
                let k = match c.by {
                    By::Rows => u64::from(rows_of(g)),
                    By::Cols => u64::from(cols_of(g)),
                    By::Cells => c.areas.iter().map(|g| count(*g)).sum(),
                };
                match i32::try_from(k) {
                    Ok(k) => Ok(Value::Long(k)),
                    Err(_) if n == "count" => fault(6),
                    Err(_) => Ok(Value::Double(k as f64)),
                }
            }
            "cells" => {
                let all = Cells { by: By::Cells, ..c.clone() };
                Ok(self.cells(cell_at(m, &all, a)?))
            }
            "range" => {
                // The address counts from the first cell of this range.
                let x = range(st, m, id, a)?;
                let areas: Option<Vec<Range>> = x.areas.iter().map(|x| moved(*x, i64::from(g.r1), i64::from(g.c1))).collect();
                areas.map_or_else(|| fail("The cell is outside the sheet"), |l| Ok(self.cells(c.with(l))))
            }
            "offset" => {
                let dr = i64::from(int_at(m, a, 0, "rowoffset")?.unwrap_or(0));
                let dc = i64::from(int_at(m, a, 1, "columnoffset")?.unwrap_or(0));
                if (dr != 0 && g.whole_cols() && !g.whole_rows()) || (dc != 0 && g.whole_rows() && !g.whole_cols()) {
                    return fail("The range would leave the sheet");
                }
                let l: Option<Vec<Range>> = c.areas.iter().map(|g| moved(*g, dr, dc)).collect();
                l.map_or_else(|| fail("The range would leave the sheet"), |l| Ok(self.cells(Cells { sheet: id, areas: l.into(), by: c.by })))
            }
            "resize" => {
                let h = int_at(m, a, 0, "rowsize")?.map_or(i64::from(rows_of(g)), i64::from);
                let w = int_at(m, a, 1, "columnsize")?.map_or(i64::from(cols_of(g)), i64::from);
                if h < 1 || w < 1 || i64::from(g.r1) + h > i64::from(ROWS) || i64::from(g.c1) + w > i64::from(COLS) {
                    return fail("The range cannot have this size");
                }
                Ok(one(Range { r2: g.r1 + h as u32 - 1, c2: g.c1 + w as u32 - 1, ..g }))
            }
            "end" => {
                let to = int_at(m, a, 0, "direction")?.unwrap_or(0);
                let (rows, back) = match to {
                    -4162 | 3 => (true, true),
                    -4121 | 4 => (true, false),
                    -4159 | 1 => (false, true),
                    -4161 | 2 => (false, false),
                    _ => return fault(1004),
                };
                let at = st.sheet(id, |s| end_of(s, g.r1, g.c1, rows, back))?;
                Ok(one(Range::cell(at.0, at.1)))
            }
            "currentregion" => Ok(one(st.on(id, Range::cell(g.r1, g.c1), |e| e.region(g.r1, g.c1))?)),
            "entirerow" => Ok(self.cells(Cells { sheet: id, areas: joined_rows(c, true), by: By::Rows })),
            "entirecolumn" => Ok(self.cells(Cells { sheet: id, areas: joined_rows(c, false), by: By::Cols })),
            "areas" => self.list(m, What::Areas(c.clone()), a),
            "worksheet" | "parent" => Ok(self.give(What::Sheet(id))),
            "next" | "previous" => {
                let g = moved(Range::cell(g.r1, g.c1), 0, if n == "next" { 1 } else { -1 });
                g.map_or_else(|| fail("The cell is outside the sheet"), |g| Ok(one(g)))
            }
            "font" => Ok(self.give(What::Font(c.clone()))),
            "interior" => Ok(self.give(What::Interior(c.clone()))),
            "borders" => self.list(m, What::Borders(c.clone()), a),
            "borderaround" => {
                let line = int_at(m, a, 0, "linestyle")?;
                let weight = int_at(m, a, 1, "weight")?;
                let index = int_at(m, a, 2, "colorindex")?;
                let color = int_at(m, a, 3, "color")?;
                for side in [7, 8, 9, 10] {
                    self.set_border(c, side, false, "linestyle", &Value::Long(line.unwrap_or(1)))?;
                    for (n, v) in [("weight", weight), ("colorindex", index.filter(|i| *i > 0)), ("color", color)] {
                        if let Some(v) = v {
                            self.set_border(c, side, false, n, &Value::Long(v))?;
                        }
                    }
                }
                nothing
            }
            "numberformat" | "numberformatlocal" => c.same(
                st,
                |s, r, c| match s.fmt_of(r, c).num {
                    16 => s.num_text(r, c).cloned().unwrap_or_default(),
                    k => numfmt::code_text(k).unwrap_or("General").to_string(),
                },
                Value::text,
            ),
            "horizontalalignment" => c.same(
                st,
                |s, r, c| {
                    let f = s.fmt_of(r, c);
                    match more_of(&f).horizontal {
                        Some("justify") => -4130,
                        Some("fill") => 5,
                        Some("centerContinuous") => 7,
                        Some("distributed") => -4117,
                        _ => [1, -4131, -4108, -4152][usize::from(f.align.min(3))],
                    }
                },
                Value::Long,
            ),
            "verticalalignment" => c.same(st, |s, r, c| [-4107, -4160, -4108, -4107][usize::from(s.fmt_of(r, c).valign.min(3))], Value::Long),
            "wraptext" => c.same(st, |s, r, c| s.fmt_of(r, c).wrap, Value::Bool),
            "shrinktofit" => c.same(st, |s, r, c| s.fmt_of(r, c).shrink, Value::Bool),
            "locked" => c.same(st, |s, r, c| !s.fmt_of(r, c).unlocked, Value::Bool),
            "formulahidden" => c.same(st, |s, r, c| crate::cell_look::look(s.fmt_of(r, c).look).is_some_and(|l| l.hides_formula()), Value::Bool),
            "orientation" => c.same(
                st,
                |s, r, c| s.fmt_of(r, c).rotation,
                |v| {
                    Value::Long(match v {
                        0 => -4128,
                        90 => -4171,
                        -90 => -4170,
                        255 => -4166,
                        v => i32::from(v),
                    })
                },
            ),
            "indentlevel" => c.same(st, |s, r, c| more_of(&s.fmt_of(r, c)).indent, |v| Value::Long(v as i32)),
            "rowheight" => {
                let at = |r: u32| st.sheet(id, |s| if !s.row_visible(r) { 0.0 } else { Grid::of(s, &mut guess).rows.size(r) * 0.75 });
                same(c.areas.iter().map(|g| (g.r1, g.r2)), at)
            }
            "columnwidth" => {
                let at = |c: u32| {
                    st.sheet(id, |s| match s.col_width(c) {
                        _ if s.hidden_cols.contains(&c) => 0.0,
                        Some(w) => shown_width(w),
                        None => s.usual_col.map_or(8.43, shown_width),
                    })
                };
                same(c.areas.iter().map(|g| (g.c1, g.c2)), at)
            }
            "width" | "height" | "left" | "top" => {
                let v = st.sheet(id, |s| {
                    let k = Grid::of(s, &mut guess);
                    match n {
                        "left" => k.cols.pos(g.c1),
                        "top" => k.rows.pos(g.r1),
                        "width" => k.cols.pos(g.c2) + k.cols.size(g.c2) - k.cols.pos(g.c1),
                        _ => k.rows.pos(g.r2) + k.rows.size(g.r2) - k.rows.pos(g.r1),
                    }
                })?;
                Ok(Value::Double(v * 0.75))
            }
            "hidden" => {
                let (rows, cols) = (g.whole_rows() || c.by == By::Rows, g.whole_cols() || c.by == By::Cols);
                if !rows && !cols {
                    return fail("\"Hidden\" needs whole rows or columns");
                }
                st.sheet(id, |s| Value::Bool(if rows { !s.row_visible(g.r1) } else { s.hidden_cols.contains(&g.c1) }))
            }
            "autofit" => self.fit(c).map(|()| Value::Empty),
            "mergecells" => {
                let i = st.sheet(id, |s| s.merges.iter().any(|x| cross(Range { r1: x[0], c1: x[1], r2: x[2], c2: x[3] }, g).is_some()))?;
                if !i {
                    return Ok(Value::Bool(false));
                }
                let whole = st.sheet(id, |s| s.merges.iter().any(|x| cross(Range { r1: x[0], c1: x[1], r2: x[2], c2: x[3] }, g) == Some(g)))?;
                Ok(if whole { Value::Bool(true) } else { Value::Null })
            }
            "mergearea" => Ok(one(st.on(id, Range::cell(g.r1, g.c1), |e| e.area(g.r1, g.c1))?)),
            "merge" => {
                st.guard(c)?;
                let across = bool_at(m, a, 0, "across")?.unwrap_or(false);
                for g in c.areas.iter() {
                    let l: Vec<Range> = if across { (g.r1..=g.r2).map(|r| Range { r1: r, r2: r, ..*g }).collect() } else { vec![*g] };
                    if l.len() > 100_000 {
                        return too_large();
                    }
                    for g in l {
                        st.on(id, g, |e| e.merge())?;
                    }
                }
                nothing
            }
            "unmerge" => {
                st.guard(c)?;
                for g in c.areas.iter() {
                    st.on(id, *g, |e| e.unmerge())?;
                }
                nothing
            }
            "clearoutline" => {
                st.change(id, |s| {
                    if !g.whole_cols() {
                        s.row_outline.retain(|k, _| !(g.r1..=g.r2).contains(k));
                    }
                    if !g.whole_rows() && c.by != By::Rows {
                        s.col_outline.retain(|k, _| !(g.c1..=g.c2).contains(k));
                    }
                })?;
                nothing
            }
            "clear" | "clearcontents" | "clearformats" | "clearcomments" | "clearnotes" | "clearhyperlinks" => {
                st.guard(c)?;
                let hit = |r: u32, k: u32| c.areas.iter().any(|g| g.has(r, k));
                if n == "clear" || n == "clearcontents" {
                    for g in c.areas.iter() {
                        st.on(id, *g, |e| e.clear())?;
                    }
                }
                if n == "clear" || n == "clearformats" {
                    for g in c.areas.iter() {
                        st.on(id, *g, |e| e.clear_formats())?;
                    }
                    st.change(id, |s| {
                        s.cond.retain(|v| !hit(v.r1, v.c1));
                        s.merges.retain(|x| !hit(x[0], x[1]));
                    })?;
                }
                if matches!(n, "clear" | "clearcomments" | "clearnotes") {
                    st.change(id, |s| s.comments.retain(|k, _| !hit(k.0, k.1)))?;
                }
                if n == "clear" {
                    st.change(id, |s| s.validations.retain(|v| !hit(v.r1, v.c1)))?;
                }
                nothing
            }
            "copy" | "cut" => {
                if c.areas.len() > 1 {
                    return fail("Voffice cannot copy many areas at one time");
                }
                self.take(c, n == "cut")?;
                if let Some(to) = a.at(0, "destination") {
                    let to = need_cells(to)?;
                    self.paste(&to, Paste::All)?;
                    st.clip.replace(None);
                }
                nothing
            }
            "pastespecial" => {
                let what = int_at(m, a, 0, "paste")?.unwrap_or(-4104);
                let op = int_at(m, a, 1, "operation")?.unwrap_or(-4142);
                let skip = bool_at(m, a, 2, "skipblanks")?.unwrap_or(false);
                let turn = bool_at(m, a, 3, "transpose")?.unwrap_or(false);
                self.paste_part(c, what, op, skip, turn)?;
                nothing
            }
            "insert" | "delete" => {
                let shift = int_at(m, a, 0, "shift")?;
                self.shift(c, n == "insert", shift)?;
                nothing
            }
            "select" | "activate" | "show" => {
                if id != st.active() {
                    return fail("The sheet of these cells is not the active sheet");
                }
                let now = st.selection();
                let keep = n == "activate" && g.one() && now.areas.iter().any(|x| x.has(g.r1, g.c1) && !x.one());
                if !keep {
                    st.select(c);
                }
                nothing
            }
            "goto" => {
                self.open_sheet(id)?;
                st.select(c);
                nothing
            }
            "filldown" | "fillup" | "fillright" | "fillleft" => {
                st.guard(c)?;
                for g in c.areas.iter() {
                    let (from, to) = match n {
                        "filldown" => (Range { r2: g.r1, ..*g }, Range { r1: g.r1 + 1, ..*g }),
                        "fillup" => (Range { r1: g.r2, ..*g }, Range { r2: g.r2.wrapping_sub(1), ..*g }),
                        "fillright" => (Range { c2: g.c1, ..*g }, Range { c1: g.c1 + 1, ..*g }),
                        _ => (Range { c1: g.c2, ..*g }, Range { c2: g.c2.wrapping_sub(1), ..*g }),
                    };
                    let many = if matches!(n, "filldown" | "fillup") { g.r2 > g.r1 } else { g.c2 > g.c1 };
                    if many {
                        self.copy_to(&Cells::one(id, from), &Cells::one(id, to), Paste::All)?;
                    }
                }
                nothing
            }
            "autofill" => {
                let to = need_cells(a.need(0, "destination")?)?;
                let kind = int_at(m, a, 1, "type")?.unwrap_or(0);
                self.auto_fill(c, &to, kind)?;
                nothing
            }
            "removeduplicates" => {
                st.guard(c)?;
                let g = c.worked(st)?.first().copied().unwrap_or(g);
                let cols: Vec<u32> = match plain_at(m, a, 0, "columns")? {
                    None => (g.c1..=g.c2).collect(),
                    Some(Value::Array(l)) => l.borrow().items.iter().map(|v| v.to_i32().map(|n| (g.c1 + n.max(1) as u32 - 1).min(g.c2))).collect::<Res<_>>()?,
                    Some(v) => vec![(g.c1 + v.to_i32()?.max(1) as u32 - 1).min(g.c2)],
                };
                let head = self.has_head(id, g, int_at(m, a, 1, "header")?.unwrap_or(2))?;
                st.on(id, g, |e| e.remove_same(g, head, &cols))?;
                nothing
            }
            "sort" => {
                let mut s = Sorter { sheet: id, cells: Some(c.clone()), header: int_at(m, a, 7, "header")?.unwrap_or(2), ..Default::default() };
                for (i, key, j, order) in [(0, "key1", 1, "order1"), (2, "key2", 4, "order2"), (5, "key3", 6, "order3")] {
                    let Some(k) = a.at(i, key) else { continue };
                    let k = match cells_of(k) {
                        Some(k) => k,
                        None => st.parse(id, &m.plain(k.clone())?.to_text()?)?,
                    };
                    s.keys.push((k, int_at(m, a, j, order)?.and_then(up_from).unwrap_or(true)));
                }
                s.sideways = int_at(m, a, 10, "orientation")? == Some(2);
                self.sort(&s)?;
                Ok(Value::Bool(true))
            }
            "autofilter" => self.filter(m, c, a),
            "find" => {
                let what = m.plain(a.need(0, "what")?.clone())?;
                let what = match &what {
                    Value::Date(d) => format!("{}", if (2.0..61.0).contains(d) { d - 1.0 } else { *d }),
                    v => v.to_text()?.to_string(),
                };
                let old = st.found.borrow().clone();
                let of = |v: Option<i32>, old: Option<bool>, yes: i32| v.map_or(old.unwrap_or(false), |v| v == yes);
                let s = Search {
                    what,
                    place: int_at(m, a, 2, "lookin")?.or(old.as_ref().map(|o| o.place)).unwrap_or(-4123),
                    whole: of(int_at(m, a, 3, "lookat")?, old.as_ref().map(|o| o.whole), 1),
                    by_cols: of(int_at(m, a, 4, "searchorder")?, old.as_ref().map(|o| o.by_cols), 2),
                    back: int_at(m, a, 5, "searchdirection")? == Some(2),
                    case: bool_at(m, a, 6, "matchcase")?.unwrap_or(false),
                };
                st.found.replace(Some(s.clone()));
                let after = a.at(1, "after").map(need_cells).transpose()?;
                self.search(c, &s, after)
            }
            "findnext" | "findprevious" => {
                let Some(mut s) = st.found.borrow().clone() else { return Ok(Value::Nothing) };
                s.back = n == "findprevious";
                let after = a.at(0, "after").map(need_cells).transpose()?;
                self.search(c, &s, after)
            }
            "replace" => {
                st.guard(c)?;
                let what = text_at(m, a, 0, "what")?.unwrap_or_default();
                let with = text_at(m, a, 1, "replacement")?.unwrap_or_default();
                let whole = int_at(m, a, 2, "lookat")? == Some(1);
                let case = bool_at(m, a, 4, "matchcase")?.unwrap_or(false);
                self.replace(m, c, &what, &with, whole, case)
            }
            "specialcells" => {
                let kind = int_at(m, a, 0, "type")?.unwrap_or(0);
                let value = int_at(m, a, 1, "value")?.unwrap_or(23);
                self.special(c, kind, value)
            }
            "texttocolumns" => self.split(m, c, a),
            "name" => {
                let t = self.full_address(c)?;
                let ed = st.ed.borrow();
                let hit = ed.0.wb.book.names().iter().find(|x| x.1.replace('\'', "").eq_ignore_ascii_case(&t.replace('\'', ""))).map(|x| x.0.clone());
                hit.map_or_else(|| fail("These cells have no name"), |n| Ok(self.give(What::Name(None, n))))
            }
            "comment" => {
                let is = st.sheet(id, |s| s.comments.contains_key(&(g.r1, g.c1)))?;
                Ok(if is { self.give(What::Note(c.clone())) } else { Value::Nothing })
            }
            "addcomment" => {
                st.guard(c)?;
                let t = text_at(m, a, 0, "text")?.unwrap_or_default();
                if st.sheet(id, |s| s.comments.contains_key(&(g.r1, g.c1)))? {
                    return fail("The cell already has a comment");
                }
                st.change(id, |s| s.comments.insert((g.r1, g.c1), t))?;
                Ok(self.give(What::Note(c.clone())))
            }
            "notetext" => {
                if let Some(t) = text_at(m, a, 0, "text")? {
                    st.change(id, |s| if t.is_empty() { s.comments.remove(&(g.r1, g.c1)) } else { s.comments.insert((g.r1, g.c1), t) })?;
                }
                Ok(Value::text(st.sheet(id, |s| s.comments.get(&(g.r1, g.c1)).cloned().unwrap_or_default())?))
            }
            "validation" => Ok(self.give(What::Validation(c.clone()))),
            "formatconditions" => Ok(self.give(What::Conditions(c.clone()))),
            "hyperlinks" => Ok(self.give(What::Links(id))),
            "autooutline" => {
                let all = g.one();
                let (rows, cols) = st.sheet(id, |s| groups(s, &|r, k| all || c.areas.iter().any(|g| g.has(r, k))))?;
                if rows.is_empty() && cols.is_empty() {
                    return fail("No formula here adds up the rows or columns beside it");
                }
                st.change(id, |s| {
                    for (l, new) in [(&mut s.row_outline, rows), (&mut s.col_outline, cols)] {
                        if !new.is_empty() {
                            l.extend(new);
                        }
                    }
                })?;
                nothing
            }
            "group" | "ungroup" => {
                let on = n == "group";
                let rows = g.whole_rows() || !g.whole_cols() && c.by != By::Cols;
                let (x, y) = if rows { (g.r1, g.r2) } else { (g.c1, g.c2) };
                if y - x > 100_000 {
                    return too_large();
                }
                st.change(id, |s| {
                    let l = if rows { &mut s.row_outline } else { &mut s.col_outline };
                    for k in x..=y {
                        let v = l.get(&k).copied().unwrap_or(0);
                        let v = if on { (v + 1).min(7) } else { v.saturating_sub(1) };
                        if v == 0 { l.remove(&k) } else { l.insert(k, v) };
                    }
                })?;
                nothing
            }
            "outlinelevel" => st.sheet(id, |s| Value::Long(i32::from(if g.whole_cols() { s.col_outline.get(&g.c1) } else { s.row_outline.get(&g.r1) }.copied().unwrap_or(0)) + 1)),
            "calculate" | "dirty" => {
                st.changed.set(true);
                nothing
            }
            "goalseek" => {
                st.guard(c)?;
                let goal = m.plain(a.need(0, "goal")?.clone())?.to_f64()?;
                let x = need_cells(a.need(1, "changingcell")?)?;
                if x.sheet != id {
                    return fail("The two cells must be on the same sheet");
                }
                st.guard(&x)?;
                let i = st.index(id)?;
                st.changed.set(true);
                let mut ed = st.ed.borrow_mut();
                let x = x.first();
                let found = crate::sheet_whatif::goal_seek(&mut ed.0.wb.book, i, (g.r1, g.c1), goal, (x.r1, x.c1));
                Ok(Value::Bool(found.is_some()))
            }
            "showdetail" => {
                let (rows, l) = self.detail(c)?;
                st.sheet(id, |s| Value::Bool(!l.iter().any(|k| if rows { s.hidden_rows.contains(k) } else { s.hidden_cols.contains(k) })))
            }
            "pagebreak" => {
                let rows = !g.whole_cols();
                let is = self.break_list(id, rows)?.contains(if rows { &g.r1 } else { &g.c1 });
                Ok(Value::Long(if is { -4135 } else { -4142 }))
            }
            "style" => Ok(Value::text("Normal")),
            "addindent" => Ok(self.kept(n).unwrap_or(Value::Bool(false))),
            "prefixcharacter" => st.sheet(id, |s| Value::text(if s.raw(g.r1, g.c1).starts_with('\'') { "'" } else { "" })),
            "errors" | "characters" | "displayformat" | "listobject" | "pivottable" | "sparklinegroups" => fail(format!("Macros in Voffice cannot use \"Range.{n}\" yet")),
            "printout" | "printpreview" | "exportasfixedformat" => no_files(&format!("Range.{n}")),
            _ => not_known(n),
        }
    }

    // ------------------------------------------------------------ writing

    pub fn set_range(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args, v: Value) -> Res<()> {
        let st = &self.st;
        if !a.is_empty() && matches!(n, "" | "item" | "_default" | "cells") {
            let c = cell_at(m, c, a)?;
            return self.set_range(m, &c, "", &Args::default(), v);
        }
        let g = c.first();
        let id = c.sheet;
        match n {
            "" | "value" | "value2" | "_default" | "cells" | "formula" | "formula2" | "formulalocal" | "formular1c1" | "formular1c1local" | "formula2r1c1" => {
                let v = m.plain(v)?;
                self.write(m, c, &v, n.contains("r1c1"))
            }
            "formulaarray" => {
                st.guard(c)?;
                let t = m.plain(v)?.to_text()?;
                let t = crate::spreadsheetml::r1c1_to_a1(&t, g.r1, g.c1).filter(|_| has_r1c1(&t)).unwrap_or_else(|| t.to_string());
                if count(g) > 100_000 {
                    return too_large();
                }
                st.change(id, |s| {
                    (g.r1..=g.r2).for_each(|r| (g.c1..=g.c2).for_each(|c| s.set(r, c, "")));
                    s.set_array_formula(g.r1, g.c1, &t, rows_of(g), cols_of(g));
                })
            }
            "numberformat" | "numberformatlocal" => {
                st.guard(c)?;
                let t = m.plain(v)?.to_text()?.to_string();
                let k = if t.eq_ignore_ascii_case("general") || t.is_empty() { 0 } else { (1..=15u8).find(|k| numfmt::code_text(*k) == Some(t.as_str())).unwrap_or(16) };
                c.each(st, |s, r, c| {
                    let mut f = s.fmt_of(r, c);
                    f.num = k;
                    set_format(s, r, c, f, Some(t.clone()));
                })
            }
            "horizontalalignment" => {
                let v = m.plain(v)?.to_i32()?;
                let (align, more) = match v {
                    -4131 | 2 => (1, None),
                    -4108 | 3 => (2, None),
                    -4152 | 4 => (3, None),
                    -4130 => (0, Some("justify")),
                    5 => (0, Some("fill")),
                    7 => (0, Some("centerContinuous")),
                    -4117 => (0, Some("distributed")),
                    _ => (0, None),
                };
                c.format(st, |f| f.align = align)?;
                c.look(st, |m| m.horizontal = more)
            }
            "verticalalignment" => {
                let v = match m.plain(v)?.to_i32()? {
                    -4160 | 1 => 1,
                    -4108 | 2 => 2,
                    _ => 3,
                };
                c.format(st, |f| f.valign = v)
            }
            "wraptext" | "shrinktofit" | "locked" => {
                let v = m.plain(v)?.to_bool()?;
                let set: fn(&mut CellFmt, bool) = match n {
                    "wraptext" => |f, v| f.wrap = v,
                    "locked" => |f, v| f.unlocked = !v,
                    _ => |f, v| f.shrink = v,
                };
                c.format(st, |f| set(f, v))
            }
            "orientation" => {
                let v = match m.plain(v)?.to_i32()? {
                    -4128 => 0,
                    -4171 => 90,
                    -4170 => -90,
                    -4166 => 255,
                    v if (-90..=90).contains(&v) => v as i16,
                    _ => return fail("The angle must be -90 to 90"),
                };
                c.format(st, |f| f.rotation = v)
            }
            "indentlevel" => {
                let v = m.plain(v)?.to_i32()?.clamp(0, 250) as u32;
                c.look(st, |m| m.indent = v)
            }
            "rowheight" => {
                let v = m.plain(v)?.to_f64()?;
                if !(0.0..=409.5).contains(&v) {
                    return fail("The height of a row must be 0 to 409");
                }
                for g in c.areas.iter() {
                    if g.r1 == 0 && g.r2 == ROWS - 1 {
                        st.change(id, |s| {
                            s.usual_row = Some(v as f32);
                            s.row_heights.clear();
                        })?;
                        continue;
                    }
                    if g.r2 - g.r1 > 200_000 {
                        return too_large();
                    }
                    st.change(id, |s| (g.r1..=g.r2).for_each(|r| if v == 0.0 { _ = s.hidden_rows.insert(r) } else { _ = s.row_heights.insert(r, v as f32) }))?;
                }
                Ok(())
            }
            "columnwidth" => {
                let v = m.plain(v)?.to_f64()?;
                if !(0.0..=255.0).contains(&v) {
                    return fail("The width of a column must be 0 to 255");
                }
                for g in c.areas.iter() {
                    st.change(id, |s| {
                        (g.c1..=g.c2).for_each(|c| if v == 0.0 { _ = s.hidden_cols.insert(c) } else { s.set_col_width(c, Some(file_width(v))) });
                    })?;
                }
                Ok(())
            }
            "hidden" => {
                let v = m.plain(v)?.to_bool()?;
                for g in c.areas.iter() {
                    let rows = g.whole_rows() || c.by == By::Rows;
                    if !rows && !g.whole_cols() && c.by != By::Cols {
                        return fail("\"Hidden\" needs whole rows or columns");
                    }
                    if v && rows && g.r2 - g.r1 > 200_000 {
                        return too_large();
                    }
                    st.change(id, |s| {
                        let (l, x, y) = if rows { (&mut s.hidden_rows, g.r1, g.r2) } else { (&mut s.hidden_cols, g.c1, g.c2) };
                        if v { l.extend(x..=y) } else { l.retain(|k| !(x..=y).contains(k)) }
                    })?;
                }
                Ok(())
            }
            "mergecells" => {
                let on = m.plain(v)?.to_bool()?;
                self.range(m, c, if on { "merge" } else { "unmerge" }, &Args::default()).map(|_| ())
            }
            "name" => {
                let t = m.plain(v)?.to_text()?;
                let to = self.full_address(c)?;
                self.add_name(None, &t, to)
            }
            "font" | "interior" | "borders" => {
                let o = self.range(m, c, n, &Args::default())?;
                m.set_member(&o, "", a, v, false)
            }
            "addindent" => {
                self.keep(n, v);
                Ok(())
            }
            "outlinelevel" => {
                let k = (m.plain(v)?.to_i32()? - 1).clamp(0, 7) as u8;
                let rows = !g.whole_cols();
                let (x, y) = if rows { (g.r1, g.r2) } else { (g.c1, g.c2) };
                if y - x > 100_000 {
                    return too_large();
                }
                st.change(id, |s| {
                    let l = if rows { &mut s.row_outline } else { &mut s.col_outline };
                    (x..=y).for_each(|i| if k == 0 { _ = l.remove(&i) } else { _ = l.insert(i, k) });
                })
            }
            "showdetail" => {
                let on = m.plain(v)?.to_bool()?;
                let (rows, l) = self.detail(c)?;
                st.change(id, |s| {
                    let set = if rows { &mut s.hidden_rows } else { &mut s.hidden_cols };
                    if on { set.retain(|k| !l.contains(k)) } else { set.extend(l) }
                })
            }
            "pagebreak" => {
                let on = m.plain(v)?.to_i32()? != -4142;
                let rows = !g.whole_cols();
                let at = if rows { g.r1 } else { g.c1 };
                let mut l = self.break_list(id, rows)?;
                l.retain(|k| *k != at);
                if on && at > 0 {
                    l.push(at);
                }
                self.set_breaks(id, rows, l)
            }
            "style" | "readingorder" | "formulahidden" | "id" => Ok(()),
            _ => not_known(n),
        }
    }

    /// Puts a value, an array or a formula in all cells of a range.
    fn write(&self, m: &mut Machine, c: &Cells, v: &Value, r1c1: bool) -> Res<()> {
        let st = &self.st;
        st.guard(c)?;
        let formula = |t: &str, r: u32, k: u32| {
            if r1c1 { crate::spreadsheetml::r1c1_to_a1(t, r, k).ok_or(Fault { number: 1004, text: format!("Voffice cannot read the formula \"{t}\"") }) } else { Ok(t.to_string()) }
        };
        for g in c.areas.iter() {
            if matches!(v, Value::Empty) || matches!(v, Value::Text(t) if t.is_empty()) {
                st.on(c.sheet, *g, |e| e.clear())?;
                continue;
            }
            if count(*g) > MOST {
                return too_large();
            }
            if let Value::Array(l) = v {
                let l = l.borrow();
                let size = |d: &(i32, i32)| (d.1 - d.0 + 1).max(0) as u32;
                let (rows, cols, row) = match l.dims.as_slice() {
                    [] => return fault(13),
                    // A list is a row; more rows get the same.
                    [d] => (1, size(d), true),
                    [d, e] => (size(d), size(e), size(d) == 1),
                    _ => return fault(13),
                };
                for r in g.r1..=g.r2 {
                    for k in g.c1..=g.c2 {
                        let (x, y) = (if row { 0 } else { r - g.r1 }, if cols == 1 && !row { 0 } else { k - g.c1 });
                        // Past the end of the array the cells get #N/A.
                        let v = if x < rows && y < cols { m.plain(l.items[(y * rows + x) as usize].clone())? } else { Value::Error(2042) };
                        match &v {
                            Value::Text(t) if t.starts_with('=') && t.len() > 1 => st.put_raw(c.sheet, r, k, &formula(t, r, k)?, None)?,
                            v => st.put(c.sheet, r, k, v)?,
                        }
                    }
                }
                continue;
            }
            for r in g.r1..=g.r2 {
                for k in g.c1..=g.c2 {
                    match v {
                        Value::Text(t) if t.starts_with('=') && t.len() > 1 => {
                            let f = if r1c1 { formula(t, r, k)? } else { refs::offset(t, i64::from(r - g.r1), i64::from(k - g.c1)) };
                            st.put_raw(c.sheet, r, k, &f, None)?;
                        }
                        v => st.put(c.sheet, r, k, v)?,
                    }
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ copy and paste

    /// Rows that a person hid come along; only a filter leaves rows out.
    fn take(&self, c: &Cells, cut: bool) -> Res<()> {
        let st = &self.st;
        let hidden = st.change(c.sheet, |s| if s.filter.is_none() { std::mem::take(&mut s.hidden_rows) } else { Default::default() })?;
        let clip = st.on(c.sheet, c.first(), |e| e.copy(cut));
        st.change(c.sheet, |s| {
            if s.filter.is_none() {
                s.hidden_rows = hidden;
            }
        })?;
        st.clip.replace(Some((clip?, c.clone(), cut)));
        Ok(())
    }

    pub fn paste(&self, to: &Cells, how: Paste) -> Res<()> {
        let st = &self.st;
        st.guard(to)?;
        let Some((clip, _, cut)) = st.clip.borrow().clone() else { return fail("There is nothing to paste: copy cells first") };
        for g in to.areas.iter() {
            st.on(to.sheet, *g, |e| e.paste(&clip.text.clone(), Some(&clip), how))?;
        }
        if cut {
            st.clip.replace(None);
        }
        Ok(())
    }

    fn copy_to(&self, from: &Cells, to: &Cells, how: Paste) -> Res<()> {
        let old = self.st.clip.take();
        self.take(from, false)?;
        let done = self.paste(to, how);
        self.st.clip.replace(old);
        done
    }

    fn paste_part(&self, to: &Cells, what: i32, op: i32, skip: bool, turn: bool) -> Res<()> {
        let st = &self.st;
        let how = match what {
            -4104 | 13 | 14 => Paste::All,
            7 => Paste::All,
            -4163 | 12 => Paste::Values,
            -4122 => Paste::Formats,
            -4123 | 11 => Paste::Formulas,
            8 | -4144 | 6 => Paste::Formats,
            _ => return fail("Voffice does not know this kind of paste"),
        };
        let Some((_, from, _)) = st.clip.borrow().clone() else { return fail("There is nothing to paste: copy cells first") };
        let (f, t) = (from.first(), to.first());
        match what {
            // Only the widths of the columns.
            8 => {
                let l = st.sheet(from.sheet, |s| (f.c1..=f.c2).map(|c| s.col_width(c)).collect::<Vec<_>>())?;
                return st.change(to.sheet, |s| l.iter().enumerate().for_each(|(i, w)| s.set_col_width((t.c1 + i as u32).min(COLS - 1), *w)));
            }
            -4144 => {
                let l: Vec<_> = st.sheet(from.sheet, |s| s.comments.iter().filter(|(k, _)| f.has(k.0, k.1)).map(|(k, v)| ((k.0 - f.r1 + t.r1, k.1 - f.c1 + t.c1), v.clone())).collect())?;
                return st.change(to.sheet, |s| s.comments.extend(l));
            }
            6 => {
                let l: Vec<_> = st.sheet(from.sheet, |s| s.validations.iter().filter(|v| v.r1 <= f.r1 && v.c1 <= f.c1 && v.r2 >= f.r2 && v.c2 >= f.c2).cloned().collect())?;
                return st.change(to.sheet, |s| {
                    s.validations.retain(|v| cross(Range { r1: v.r1, c1: v.c1, r2: v.r2, c2: v.c2 }, t).is_none());
                    s.validations.extend(l.into_iter().map(|v| crate::Validation { r1: t.r1, c1: t.c1, r2: t.r2.max(t.r1 + rows_of(f) - 1), c2: t.c2.max(t.c1 + cols_of(f) - 1), ..v }));
                });
            }
            _ => {}
        }
        if turn && op == -4142 && !skip && how == Paste::All {
            return self.paste(to, Paste::Transposed);
        }
        if turn || op != -4142 || skip {
            return self.paste_cells(&from, to, how, op, skip, turn);
        }
        self.paste(to, how)?;
        if what == 11 || what == 12 {
            // The number formats come along.
            self.formats_only(&from, to, turn)?;
        }
        Ok(())
    }

    /// Gives the number formats of the source to the target.
    fn formats_only(&self, from: &Cells, to: &Cells, turn: bool) -> Res<()> {
        let st = &self.st;
        let Some(f) = from.worked(st)?.first().copied() else { return Ok(()) };
        for (r, c, x, y) in places(f, to.first(), turn)? {
            let (num, code) = st.sheet(from.sheet, |s| (s.fmt_of(x, y).num, s.num_text(x, y).cloned()))?;
            st.change(to.sheet, |s| {
                let mut k = s.fmt_of(r, c);
                k.num = num;
                set_format(s, r, c, k, code);
            })?;
        }
        Ok(())
    }

    /// Pastes cell by cell: with a calculation, without empty cells, or turned.
    fn paste_cells(&self, from: &Cells, to: &Cells, how: Paste, op: i32, skip: bool, turn: bool) -> Res<()> {
        let st = &self.st;
        st.guard(to)?;
        let Some(f) = from.worked(st)?.first().copied() else { return Ok(()) };
        let mut l = Vec::new();
        for (r, c, x, y) in places(f, to.first(), turn)? {
            let (raw, k, code) = st.sheet(from.sheet, |s| (s.raw(x, y), s.fmt_of(x, y), s.num_text(x, y).cloned()))?;
            l.push((r, c, x, y, raw, st.value(from.sheet, x, y, true)?, k, code));
        }
        for (r, c, x, y, raw, v, k, code) in l {
            if skip && raw.is_empty() {
                continue;
            }
            if how != Paste::Formats {
                if op != -4142 {
                    let old = st.value(to.sheet, r, c, true)?;
                    let (Ok(a), Ok(b)) = (old.to_f64(), v.to_f64()) else { continue };
                    let n = match op {
                        2 => a + b,
                        3 => a - b,
                        4 => a * b,
                        _ if b == 0.0 => {
                            st.put(to.sheet, r, c, &Value::Error(2007))?;
                            continue;
                        }
                        _ => a / b,
                    };
                    st.put(to.sheet, r, c, &Value::Double(n))?;
                } else if how == Paste::Values || !raw.starts_with('=') {
                    match &v {
                        Value::Text(t) => st.put_raw(to.sheet, r, c, &crate::sheet::text_raw(t), None)?,
                        v => st.put(to.sheet, r, c, v)?,
                    }
                } else {
                    st.put_raw(to.sheet, r, c, &refs::offset(&raw, i64::from(r) - i64::from(x), i64::from(c) - i64::from(y)), None)?;
                }
            }
            if matches!(how, Paste::All | Paste::Formats) {
                st.change(to.sheet, |s| set_format(s, r, c, k, code))?;
            }
        }
        Ok(())
    }

    pub fn auto_fill(&self, c: &Cells, to: &Cells, kind: i32) -> Res<()> {
        let st = &self.st;
        st.guard(to)?;
        let (g, t) = (c.first(), to.first());
        if t.r1 > g.r1 || t.r2 < g.r2 || t.c1 > g.c1 || t.c2 < g.c2 || c.sheet != to.sheet || (rows_of(t) != rows_of(g) && cols_of(t) != cols_of(g)) {
            return fail("The target must hold the source, and grow in one direction");
        }
        if count(t) > MOST {
            return too_large();
        }
        let down = rows_of(t) != rows_of(g);
        let after = if down { Range { r1: g.r2 + 1, ..t } } else { Range { c1: g.c2 + 1, ..t } };
        match kind {
            1 if t.r1 == g.r1 && t.c1 == g.c1 && t != g => self.copy_to(&Cells::one(c.sheet, g), &Cells::one(c.sheet, after), Paste::All),
            3 if t.r1 == g.r1 && t.c1 == g.c1 && t != g => self.copy_to(&Cells::one(c.sheet, g), &Cells::one(c.sheet, after), Paste::Formats),
            0 | 1 | 2 | 4 | 5 => {
                // One number alone counts up only when the macro asks for a series.
                let one = (if down { rows_of(g) } else { cols_of(g) }) == 1;
                let last = if t.r1 < g.r1 || t.c1 < g.c1 { (t.r1, t.c1) } else { (t.r2, t.c2) };
                let to = if down { (last.0, g.c2) } else { (g.r2, last.1) };
                st.on(c.sheet, g, |e| e.fill_to(to))?;
                if kind == 2 && one {
                    for (x, y) in (after.r1..=after.r2).flat_map(|r| (after.c1..=after.c2).map(move |k| (r, k))) {
                        let from = if down { (g.r1, y) } else { (x, g.c1) };
                        if let Ok(n) = st.sheet(c.sheet, |s| s.raw(from.0, from.1))?.parse::<f64>() {
                            st.put(c.sheet, x, y, &Value::Double(n + f64::from(x - from.0 + y - from.1)))?;
                        }
                    }
                }
                Ok(())
            }
            _ => fail("Voffice does not know this kind of series"),
        }
    }

    // ------------------------------------------------------------ rows and columns

    /// Makes columns as wide, and rows as high, as their text.
    fn fit(&self, c: &Cells) -> Res<()> {
        let st = &self.st;
        for g in c.areas.iter() {
            if g.whole_rows() || c.by == By::Rows {
                st.change(c.sheet, |s| s.row_heights.retain(|r, _| !(g.r1..=g.r2).contains(r)))?;
                if !g.whole_cols() {
                    continue;
                }
            }
            let last = st.sheet(c.sheet, |s| s.cols().max(1) - 1)?;
            for k in g.c1..=g.c2.min(last) {
                st.on(c.sheet, Range { r1: 0, c1: k, r2: ROWS - 1, c2: k }, |e| e.fit_width(k, &mut guess))?;
            }
        }
        Ok(())
    }

    /// Insert and Delete: whole rows and columns, or cells that push the others aside.
    fn shift(&self, c: &Cells, insert: bool, way: Option<i32>) -> Res<()> {
        let st = &self.st;
        st.guard(c)?;
        let mut areas = c.areas.to_vec();
        // From the end, so that the others stay where they are.
        areas.sort_by(|a, b| (b.r1, b.c1).cmp(&(a.r1, a.c1)));
        areas.dedup();
        for g in areas {
            if g.whole_rows() || g.whole_cols() {
                let rows = g.whole_rows();
                st.moves.borrow_mut().push(super::excel::Move { sheet: c.sheet, g, insert, down: rows });
                let last = st.sheet(c.sheet, |s| if rows { s.rows() } else { s.cols() })?;
                let (first, end) = if rows { (g.r1, g.r2) } else { (g.c1, g.c2) };
                let n = if insert { end - first + 1 } else { end.min(last.max(first + 1) - 1) - first + 1 };
                if n > 20_000 {
                    return too_large();
                }
                let step = if rows { 1000 } else { 200 };
                let mut left = n;
                while left > 0 {
                    let k = left.min(step);
                    let g = if rows { Range { r1: first, r2: first + k - 1, ..g } } else { Range { c1: first, c2: first + k - 1, ..g } };
                    st.on(c.sheet, g, |e| match (rows, insert) {
                        (true, true) => e.insert_rows(),
                        (true, false) => e.delete_rows(),
                        (false, true) => e.insert_cols(),
                        (false, false) => e.delete_cols(),
                    })?;
                    left -= k;
                }
                continue;
            }
            let down = match way {
                Some(-4121 | -4162) => true,
                Some(-4161 | -4159) => false,
                // Without a word, a high block goes to the side.
                _ => rows_of(g) <= cols_of(g),
            };
            st.moves.borrow_mut().push(super::excel::Move { sheet: c.sheet, g, insert, down });
            let u = st.used(c.sheet)?;
            let rest = match (down, insert) {
                (true, true) => Range { r2: u.r2.max(g.r1), ..g },
                (true, false) => Range { r1: g.r2 + 1, r2: u.r2.max(g.r2 + 1), ..g },
                (false, true) => Range { c2: u.c2.max(g.c1), ..g },
                (false, false) => Range { c1: g.c2 + 1, c2: u.c2.max(g.c2 + 1), ..g },
            };
            let to = match (down, insert) {
                (true, true) => Range::cell(g.r2 + 1, g.c1),
                (false, true) => Range::cell(g.r1, g.c2 + 1),
                _ => Range::cell(g.r1, g.c1),
            };
            if !insert {
                let k = Cells::one(c.sheet, g);
                k.each(st, |s, r, c| {
                    s.set(r, c, "");
                    set_format(s, r, c, CellFmt::default(), None);
                    s.comments.remove(&(r, c));
                })?;
            }
            if rest.r2 >= ROWS || rest.c2 >= COLS || rest.r1 >= ROWS || rest.c1 >= COLS {
                continue;
            }
            if to.r1 + (rest.r2 - rest.r1) >= ROWS || to.c1 + (rest.c2 - rest.c1) >= COLS {
                return fail("Cells would go past the end of the sheet");
            }
            let old = st.clip.take();
            self.take(&Cells::one(c.sheet, rest), true)?;
            self.paste(&Cells::one(c.sheet, to), Paste::All)?;
            st.clip.replace(old);
        }
        Ok(())
    }

    /// The rows (true) or columns that a summary line opens and closes: those beside it with a deeper level.
    fn detail(&self, c: &Cells) -> Res<(bool, Vec<u32>)> {
        let g = c.first();
        let rows = !g.whole_cols() || g.whole_rows();
        let at = if rows { g.r1 } else { g.c1 };
        let l = self.st.sheet(c.sheet, |s| {
            let levels = if rows { &s.row_outline } else { &s.col_outline };
            let level = |k: u32| levels.get(&k).copied().unwrap_or(0);
            let own = level(at);
            let before: Vec<u32> = (0..at).rev().take_while(|k| level(*k) > own).collect();
            if before.is_empty() { (at + 1..at + 100_000).take_while(|k| level(*k) > own).collect() } else { before }
        })?;
        Ok((rows, l))
    }

    // ------------------------------------------------------------ sort and filter

    /// Whether the first row is a head: 1 yes, 2 no, 0 as it looks.
    fn has_head(&self, id: u32, g: Range, header: i32) -> Res<bool> {
        match header {
            1 => Ok(true),
            2 => Ok(false),
            _ => self.st.on(id, g, |e| e.table().1),
        }
    }

    pub fn sort(&self, s: &Sorter) -> Res<()> {
        let st = &self.st;
        let Some(c) = &s.cells else { return fail("The macro gave no cells to sort") };
        st.guard(c)?;
        if s.sideways {
            return fail("Voffice cannot sort columns from left to right yet");
        }
        let mut g = c.first();
        if g.one() {
            g = st.on(c.sheet, g, |e| e.region(g.r1, g.c1))?;
        }
        let Some(g) = Cells::one(c.sheet, g).worked(st)?.first().copied() else { return Ok(()) };
        let used = st.used(c.sheet)?;
        let g = Range { r2: g.r2.min(used.r2.max(g.r1)), c2: g.c2.min(used.c2.max(g.c1)), ..g };
        let head = self.has_head(c.sheet, g, s.header)?;
        let mut keys: Vec<(u32, bool)> = s.keys.iter().map(|k| (k.0.first().c1, k.1)).collect();
        if keys.is_empty() {
            keys.push((g.c1, true));
        }
        if keys.iter().any(|k| k.0 < g.c1 || k.0 > g.c2) {
            return fail("The sort key is outside the cells");
        }
        // The last key first: rows that are the same keep their order.
        for (k, up) in keys.into_iter().rev() {
            if !st.on(c.sheet, g, |e| e.sort(g, head, k, up))? {
                return fail("Merged cells in the block make a sort impossible");
            }
        }
        Ok(())
    }

    fn filter(&self, m: &mut Machine, c: &Cells, a: &Args) -> Res<Value> {
        let st = &self.st;
        let id = c.sheet;
        let mut g = c.first();
        if g.one() {
            g = st.on(id, g, |e| e.region(g.r1, g.c1))?;
        }
        let used = st.used(id)?;
        let new = AutoFilter { row: g.r1, c1: g.c1, c2: g.c2.min(used.c2.max(g.c1)), last: Some(g.r2.min(used.r2.max(g.r1))), ..Default::default() };
        let Some(field) = int_at(m, a, 0, "field")? else {
            // Without a field it goes on or off.
            st.change(id, |s| s.filter = if s.filter.is_some() { None } else { Some(new) })?;
            return Ok(Value::Bool(true));
        };
        let op = int_at(m, a, 2, "operator")?.unwrap_or(1);
        let one = plain_at(m, a, 1, "criteria1")?;
        let two = plain_at(m, a, 3, "criteria2")?;
        st.change(id, |s| {
            if s.filter.as_ref().is_none_or(|f| f.row != new.row || f.c1 > new.c1 || f.c2 < new.c1) {
                s.filter = Some(new);
            }
        })?;
        let first = st.sheet(id, |s| s.filter.as_ref().map(|f| (f.c1, f.c2, f.row, f.last)))?.unwrap_or_default();
        let col = first.0 + field.max(1) as u32 - 1;
        if col > first.1 {
            return fail("The filter has no such column");
        }
        let test = match (&one, op) {
            (None, 1 | 2 | 7) => None,
            (Some(Value::Array(l)), _) => {
                let mut texts = Vec::new();
                for v in &l.borrow().items {
                    texts.push(v.to_text()?.trim_start_matches('=').to_string());
                }
                Some(Test::In { texts, dates: Vec::new() })
            }
            (n, 3..=6) => {
                let n = n.as_ref().map_or(Ok(10.0), Value::to_f64)?;
                let (top, percent) = (op == 3 || op == 5, op > 4);
                let end = first.3.unwrap_or(used.r2);
                let mut l = Vec::new();
                for r in first.2 + 1..=end {
                    if let crate::Value::Number(x) = st.raw_value(id, r, col)? {
                        if !st.sheet(id, |s| s.raw(r, col).is_empty())? {
                            l.push(x);
                        }
                    }
                }
                l.sort_by(|a, b| if top { b.total_cmp(a) } else { a.total_cmp(b) });
                let k = if percent { (l.len() as f64 * n / 100.0).floor().max(1.0) } else { n } as usize;
                let limit = l.get(k.clamp(1, l.len().max(1)) - 1).copied().unwrap_or(0.0);
                Some(Test::Top { top, percent, count: n, limit })
            }
            (Some(v), 1 | 2 | 7) => {
                let mut list = vec![condition(v)?];
                if let Some(v) = two.as_ref().filter(|_| !matches!(one, Some(Value::Array(_)))) {
                    list.push(condition(v)?);
                }
                Some(Test::Custom { all: op != 2, list })
            }
            (Some(v), 8 | 9) => {
                let c = v.to_i32()? as u32;
                let argb = 0xFF00_0000 | (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF;
                st.change(id, |s| {
                    if let Some(f) = &mut s.filter {
                        f.clear(col);
                        f.color_cols.push((col, argb, op == 9));
                    }
                })?;
                return Ok(Value::Bool(true));
            }
            _ => return fail("Voffice does not know this kind of filter"),
        };
        st.change(id, |s| {
            if let Some(f) = &mut s.filter {
                f.clear(col);
                if let Some(t) = test {
                    f.more.push((col, Arc::new(t)));
                }
            }
        })?;
        Ok(Value::Bool(true))
    }

    // ------------------------------------------------------------ find and replace

    /// The text of a cell that a search looks at.
    fn text_for(&self, id: u32, r: u32, c: u32, place: i32) -> Res<String> {
        let st = &self.st;
        match place {
            -4144 => st.sheet(id, |s| s.comments.get(&(r, c)).cloned().unwrap_or_default()),
            -4163 => {
                st.fresh();
                let i = st.index(id)?;
                let ed = st.ed.borrow();
                let all = &ed.0.wb.book.sheets;
                Ok(all[i].shown_in(r, c, all))
            }
            _ => st.sheet(id, |s| formula_text(s, r, c)),
        }
    }

    fn search(&self, c: &Cells, s: &Search, after: Option<Cells>) -> Res<Value> {
        // One cell stands for the whole sheet.
        let c = if c.areas.len() == 1 && c.first().one() { Cells::all(c.sheet) } else { c.clone() };
        let st = &self.st;
        let mut hits = Vec::new();
        if s.what.is_empty() {
            // The empty cells, as far as the sheet is used and one more.
            let u = st.used(c.sheet)?;
            let near = Range { r1: 0, c1: 0, r2: (u.r2 + 1).min(ROWS - 1), c2: u.c2 };
            for g in c.areas.iter().filter_map(|g| cross(*g, near)) {
                if count(g) > MOST {
                    return too_large();
                }
                st.sheet(c.sheet, |s| hits.extend((g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |k| (r, k))).filter(|(r, k)| s.raw(*r, *k).is_empty())))?;
            }
        }
        hits.extend(self.hits(&c, s)?.into_iter().filter(|_| !s.what.is_empty()));
        let order = |p: &(u32, u32)| if s.by_cols { (p.1, p.0) } else { *p };
        hits.sort_by_key(order);
        // The search starts after the first cell, which comes last.
        let start = after.map_or_else(|| (c.first().r1, c.first().c1), |a| (a.first().r1, a.first().c1));
        let start = order(&start);
        let hit = if s.back { hits.iter().rev().find(|h| order(h) < start).or(hits.last()) } else { hits.iter().find(|h| order(h) > start).or(hits.first()) };
        Ok(hit.map_or(Value::Nothing, |h| self.cells(Cells::one(c.sheet, Range::cell(h.0, h.1)))))
    }

    /// The cells that a search finds, in no order.
    pub fn hits(&self, c: &Cells, s: &Search) -> Res<Vec<(u32, u32)>> {
        let st = &self.st;
        let cells: Vec<(u32, u32)> = if s.place == -4144 { st.sheet(c.sheet, |s| s.comments.keys().copied().collect())? } else { st.sheet(c.sheet, |s| s.filled().map(|x| x.0).collect())? };
        let mut out = Vec::new();
        for (r, k) in cells.into_iter().filter(|(r, k)| c.areas.iter().any(|g| g.has(*r, *k))) {
            if matches(&self.text_for(c.sheet, r, k, s.place)?, &s.what, s.whole, s.case) {
                out.push((r, k));
            }
        }
        Ok(out)
    }

    pub fn replace(&self, m: &mut Machine, c: &Cells, what: &str, with: &str, whole: bool, case: bool) -> Res<Value> {
        let st = &self.st;
        let c = if c.areas.len() == 1 && c.first().one() { Cells::all(c.sheet) } else { c.clone() };
        let mut cells: Vec<(u32, u32)> = st.sheet(c.sheet, |s| s.filled().map(|x| x.0).collect())?;
        cells.retain(|(r, k)| c.areas.iter().any(|g| g.has(*r, *k)));
        if what.is_empty() {
            // An empty search text fills the empty cells.
            for g in c.worked(st)? {
                for (r, k) in (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |k| (r, k))) {
                    if st.sheet(c.sheet, |s| s.raw(r, k).is_empty())? {
                        st.put(c.sheet, r, k, &Value::text(with))?;
                    }
                }
            }
            return Ok(Value::Bool(true));
        }
        cells.sort_unstable();
        for (r, k) in cells {
            let old = st.sheet(c.sheet, |s| formula_text(s, r, k))?;
            let new = if whole { matches(&old, what, true, case).then(|| with.to_string()) } else { replaced(&old, what, with, case) };
            match new {
                Some(t) if t.starts_with('=') && t.len() > 1 => st.put_raw(c.sheet, r, k, &t, None)?,
                Some(t) => st.put(c.sheet, r, k, &Value::text(t))?,
                None => continue,
            }
            // Each cell has an event of its own.
            self.fire(m, c.sheet, "change", Some(&Cells::one(c.sheet, Range::cell(r, k))))?;
        }
        Ok(Value::Bool(true))
    }

    fn special(&self, c: &Cells, kind: i32, value: i32) -> Res<Value> {
        let st = &self.st;
        let used = st.used(c.sheet)?;
        if kind == 11 {
            return Ok(self.cells(Cells::one(c.sheet, Range::cell(used.r2, used.c2))));
        }
        let from = if c.areas.len() == 1 && c.first().one() { Cells::one(c.sheet, used) } else { c.clone() };
        // Empty and visible cells count as far as the sheet is used.
        let areas: Vec<Range> = if kind == 12 { from.worked(st)? } else { from.areas.iter().filter_map(|g| cross(*g, used)).collect() };
        let ok = |r: u32, k: u32| -> Res<bool> {
            let raw = st.sheet(c.sheet, |s| s.raw(r, k))?;
            Ok(match kind {
                2 | -4123 => {
                    if raw.is_empty() || raw.starts_with('=') != (kind == -4123) {
                        return Ok(false);
                    }
                    let bit = match st.raw_value(c.sheet, r, k)? {
                        crate::Value::Number(_) => 1,
                        crate::Value::Text(_) => 2,
                        crate::Value::Bool(_) => 4,
                        crate::Value::Error(_) => 16,
                    };
                    value & bit != 0
                }
                4 => raw.is_empty() && st.sheet(c.sheet, |s| s.array_start(r, k).is_none())?,
                12 => st.sheet(c.sheet, |s| s.row_visible(r) && !s.hidden_cols.contains(&k))?,
                -4144 => st.sheet(c.sheet, |s| s.comments.contains_key(&(r, k)))?,
                -4174 => st.sheet(c.sheet, |s| s.validations.iter().any(|v| (v.r1..=v.r2).contains(&r) && (v.c1..=v.c2).contains(&k)))?,
                -4172 => st.sheet(c.sheet, |s| s.cond.iter().any(|v| (v.r1..=v.r2).contains(&r) && (v.c1..=v.c2).contains(&k)))?,
                _ => return fail("Voffice does not know this kind of cells"),
            })
        };
        let mut out: Vec<Range> = Vec::new();
        for g in areas {
            if count(g) > MOST {
                return too_large();
            }
            let mut open: Vec<Range> = Vec::new();
            for r in g.r1..=g.r2 {
                let mut runs: Vec<(u32, u32)> = Vec::new();
                for k in g.c1..=g.c2 {
                    if ok(r, k)? {
                        match runs.last_mut().filter(|x| x.1 + 1 == k) {
                            Some(x) => x.1 = k,
                            None => runs.push((k, k)),
                        }
                    }
                }
                // Rows with the same cells become one block.
                let mut now = Vec::new();
                for (x, y) in runs {
                    match open.iter().position(|o| o.c1 == x && o.c2 == y) {
                        Some(i) => {
                            let mut o = open.remove(i);
                            o.r2 = r;
                            now.push(o);
                        }
                        None => now.push(Range { r1: r, c1: x, r2: r, c2: y }),
                    }
                }
                out.append(&mut open);
                open = now;
            }
            out.append(&mut open);
        }
        if out.is_empty() {
            return fail("No cells were found");
        }
        out.sort_by_key(|g| (g.r1, g.c1));
        Ok(self.cells(c.with(out)))
    }

    /// TextToColumns with signs between the parts.
    fn split(&self, m: &mut Machine, c: &Cells, a: &Args) -> Res<Value> {
        let st = &self.st;
        st.guard(c)?;
        if int_at(m, a, 1, "datatype")? == Some(2) {
            return fail("Voffice cannot split texts at fixed places yet");
        }
        let to = a.at(0, "destination").map(need_cells).transpose()?.unwrap_or_else(|| c.clone());
        let quote = match int_at(m, a, 2, "textqualifier")?.unwrap_or(1) {
            1 => Some('"'),
            2 => Some('\''),
            _ => None,
        };
        let join = bool_at(m, a, 3, "consecutivedelimiter")?.unwrap_or(false);
        let mut signs = Vec::new();
        for (i, n, sign) in [(4, "tab", '\t'), (5, "semicolon", ';'), (6, "comma", ','), (7, "space", ' ')] {
            if bool_at(m, a, i, n)?.unwrap_or(false) {
                signs.push(sign);
            }
        }
        if bool_at(m, a, 8, "other")?.unwrap_or(false) {
            signs.extend(text_at(m, a, 9, "otherchar")?.unwrap_or_default().chars().next());
        }
        let Some(g) = c.worked(st)?.first().copied() else { return Ok(Value::Empty) };
        let t = to.first();
        for r in g.r1..=g.r2 {
            let text = st.sheet(c.sheet, |s| formula_text(s, r, g.c1))?;
            if text.is_empty() {
                continue;
            }
            let mut parts = vec![String::new()];
            let (mut inside, mut last) = (false, false);
            for ch in text.chars() {
                if Some(ch) == quote {
                    inside = !inside;
                } else if !inside && signs.contains(&ch) {
                    if !(join && last) {
                        parts.push(String::new());
                    }
                    last = true;
                    continue;
                } else if let Some(p) = parts.last_mut() {
                    p.push(ch);
                }
                last = false;
            }
            for (i, p) in parts.iter().enumerate() {
                let k = t.c1 + i as u32;
                if k < COLS && t.r1 + r - g.r1 < ROWS {
                    st.put(to.sheet, t.r1 + r - g.r1, k, &Value::text(p.as_str()))?;
                }
            }
        }
        Ok(Value::Bool(true))
    }

    // ------------------------------------------------------------ Worksheet.Sort

    fn sorter<T>(&self, id: u32, f: impl FnOnce(&mut Sorter) -> T) -> T {
        let mut l = self.st.sorts.borrow_mut();
        let i = l.iter().position(|s| s.sheet == id).unwrap_or_else(|| {
            l.push(Sorter { sheet: id, header: 2, ..Default::default() });
            l.len() - 1
        });
        f(&mut l[i])
    }

    /// The members of `Worksheet.Sort`, and of its `SortFields`.
    pub fn sort_object(&self, m: &mut Machine, id: u32, fields: bool, n: &str, a: &Args) -> Res<Value> {
        match (fields, n) {
            (false, "sortfields") => self.list(m, What::Sorter(id, true), a),
            (false, "setrange") => {
                let c = need_cells(a.need(0, "rng")?)?;
                self.sorter(id, |s| s.cells = Some(c));
                Ok(Value::Empty)
            }
            (false, "apply") => {
                let s = self.sorter(id, |s| s.clone());
                self.sort(&s)?;
                Ok(Value::Empty)
            }
            (false, "header") => Ok(Value::Long(self.sorter(id, |s| s.header))),
            (true, "clear") => {
                self.sorter(id, |s| s.keys.clear());
                Ok(Value::Empty)
            }
            (true, "count") => Ok(Value::Long(self.sorter(id, |s| s.keys.len()) as i32)),
            (true, "add" | "add2") => {
                let k = need_cells(a.need(0, "key")?)?;
                if int_at(m, a, 1, "sorton")?.unwrap_or(0) != 0 {
                    return fail("Voffice sorts by values only");
                }
                let up = int_at(m, a, 2, "order")?.and_then(up_from).unwrap_or(true);
                self.sorter(id, |s| s.keys.push((k, up)));
                Ok(self.give(What::Quiet("SortField")))
            }
            (_, "parent") => Ok(self.give(What::Sheet(id))),
            _ => fault(438),
        }
    }

    pub fn set_sort_object(&self, id: u32, n: &str, v: Value) -> Res<()> {
        match n {
            "header" => {
                let v = v.to_i32()?;
                self.sorter(id, |s| s.header = v);
            }
            "orientation" => {
                let v = v.to_i32()? == 2;
                self.sorter(id, |s| s.sideways = v);
            }
            "matchcase" | "sortmethod" => {}
            _ => return fault(438),
        }
        Ok(())
    }
}

/// The target cells of a paste, each with its source: (row, column, source row, source column). A larger target that the source
/// fits into a whole number of times is filled with it.
fn places(f: Range, t: Range, turn: bool) -> Res<Vec<(u32, u32, u32, u32)>> {
    let (h, w) = if turn { (cols_of(f), rows_of(f)) } else { (rows_of(f), cols_of(f)) };
    let fits = |n: u32, k: u32| if n % k == 0 { n } else { k };
    let (rows, cols) = if t.whole_cols() || t.whole_rows() { (h, w) } else { (fits(rows_of(t), h), fits(cols_of(t), w)) };
    if u64::from(rows) * u64::from(cols) > MOST {
        return too_large();
    }
    let mut out = Vec::new();
    for (i, j) in (0..rows).flat_map(|i| (0..cols).map(move |j| (i, j))) {
        let (r, c) = (t.r1 + i, t.c1 + j);
        let (x, y) = if turn { (j % w, i % h) } else { (i % h, j % w) };
        if r < ROWS && c < COLS {
            out.push((r, c, f.r1 + x, f.c1 + y));
        }
    }
    Ok(out)
}

/// The one size of all rows or columns; Null when they differ. Of many, the first and the last count.
fn same(l: impl Iterator<Item = (u32, u32)>, at: impl Fn(u32) -> Res<f64>) -> Res<Value> {
    let mut all: Option<f64> = None;
    for (a, b) in l {
        for k in (a..=b.min(a + 300)).chain([b]) {
            let v = at(k)?;
            if all.is_some_and(|x| (x - v).abs() > 1e-9) {
                return Ok(Value::Null);
            }
            all = Some(v);
        }
    }
    Ok(all.map_or(Value::Null, Value::Double))
}

/// The groups of rows and of columns that the formulas make: what a formula adds up is one level under the row or column of
/// the formula.
type Levels = Vec<(u32, u8)>;
fn groups(s: &Sheet, here: &dyn Fn(u32, u32) -> bool) -> (Levels, Levels) {
    use std::collections::BTreeMap;
    // For each row or column with a sum: what it adds up, from and to.
    let mut spans: [BTreeMap<u32, (u32, u32)>; 2] = Default::default();
    for (r, c) in s.formula_cells().into_iter().filter(|k| here(k.0, k.1)) {
        let mut found: Vec<[u32; 4]> = Vec::new();
        crate::refs::rewrite_refs(&s.raw(r, c), |a, b, x, y| {
            found.push([a, b, x, y]);
            None
        });
        for [r1, c1, r2, c2] in found {
            for (m, at, across, (a, b), (x, y)) in [(0, r, c, (r1, r2), (c1, c2)), (1, c, r, (c1, c2), (r1, r2))] {
                if b - a > 100_000 || !(x..=y).contains(&across) || (a..=b).contains(&at) {
                    continue;
                }
                let e = spans[m].entry(at).or_insert((a, b));
                *e = (e.0.min(a), e.1.max(b));
            }
        }
    }
    let levels = |l: &BTreeMap<u32, (u32, u32)>| -> Levels {
        let mut out: BTreeMap<u32, u8> = BTreeMap::new();
        for (at, (a, b)) in l {
            // A total of subtotals has all their rows under it.
            let (mut a, mut b) = (*a, *b);
            for _ in 0..8 {
                let more = l.range(a..=b).fold((a, b), |q, (_, s)| (q.0.min(s.0), q.1.max(s.1)));
                if more == (a, b) || (more.0..=more.1).contains(at) {
                    break;
                }
                (a, b) = more;
            }
            if (a..=b).contains(at) || b - a > 100_000 {
                continue;
            }
            for k in a..=b {
                let v = out.entry(k).or_insert(0);
                *v = (*v + 1).min(7);
            }
        }
        out.into_iter().collect()
    };
    (levels(&spans[0]), levels(&spans[1]))
}

/// The size of a text, without fonts: the usual width of each kind of letter.
pub(super) fn guess(t: &str, f: &CellFmt, wrap: Option<f64>) -> (f64, f64) {
    let wide = |c: char| match c {
        'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.26,
        ' ' | 'f' | 't' | 'r' | '(' | ')' | '-' => 0.35,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.86,
        'A'..='Z' => 0.63,
        c if (c as u32) < 0x2E80 => 0.52,
        _ => 1.0,
    };
    let px = crate::sheet_grid::font_px(f) * if f.bold { 1.07 } else { 1.0 };
    let l: Vec<f64> = t.lines().map(|l| l.chars().map(wide).sum::<f64>() * px).collect();
    let lines: f64 = l.iter().map(|w| wrap.map_or(1.0, |k| (w / k.max(1.0)).ceil().max(1.0))).sum();
    (l.iter().copied().fold(0.0, f64::max), lines.max(1.0) * px * 1.36)
}

/// The width that a macro sees leaves out the space around the text.
fn shown_width(w: f32) -> f64 {
    let extra = f64::from(USUAL_COL) - 8.43;
    let w = f64::from(w);
    if w > 1.0 + extra { ((w - extra) * 100.0).round() / 100.0 } else { ((w / (1.0 + extra)) * 100.0).round() / 100.0 }
}

fn file_width(v: f64) -> f32 {
    let extra = f64::from(USUAL_COL) - 8.43;
    (if v >= 1.0 { v + extra } else { v * (1.0 + extra) }).min(255.0) as f32
}

/// Whole rows (or columns) through the areas; the same ones only once.
fn joined_rows(c: &Cells, rows: bool) -> std::rc::Rc<[Range]> {
    let mut l: Vec<Range> = Vec::new();
    for g in c.areas.iter() {
        let g = if rows { Range { c1: 0, c2: COLS - 1, ..*g } } else { Range { r1: 0, r2: ROWS - 1, ..*g } };
        if !l.contains(&g) {
            l.push(g);
        }
    }
    l.into()
}

/// Where Ctrl and an arrow go.
fn end_of(s: &Sheet, r: u32, c: u32, rows: bool, back: bool) -> (u32, u32) {
    let (start, fix) = if rows { (r, c) } else { (c, r) };
    let cell = |k: u32| if rows { (k, fix) } else { (fix, k) };
    let seen = |k: u32| if rows { s.row_visible(k) } else { !s.hidden_cols.contains(&k) };
    let full = |k: u32| {
        let (r, c) = cell(k);
        !s.raw(r, c).is_empty()
    };
    let used = if rows { s.rows() } else { s.cols() };
    let last = if rows { ROWS } else { COLS } - 1;
    let next = |k: u32| -> Option<u32> {
        let mut k = k;
        loop {
            k = if back { k.checked_sub(1)? } else { Some(k + 1).filter(|k| *k <= last)? };
            if seen(k) || k > used {
                return Some(k);
            }
        }
    };
    // Nothing is past the used cells.
    let mut at = if back { start.min(used) } else { start };
    if !back && start >= used {
        return cell(last);
    }
    let Some(n) = next(at) else { return cell(at) };
    let run = at == start && full(at) && full(n);
    loop {
        let Some(n) = next(at) else { return cell(at) };
        match (run, full(n)) {
            (true, false) => return cell(at),
            (false, true) => return cell(n),
            _ => at = n,
        }
        if !back && at >= used {
            return cell(last);
        }
    }
}

/// Whether a text fits the words of a search. `*` and `?` stand for other letters.
fn matches(text: &str, what: &str, whole: bool, case: bool) -> bool {
    if what.is_empty() {
        return text.is_empty();
    }
    let (text, what) = if case { (text.to_string(), what.to_string()) } else { (text.to_lowercase(), what.to_lowercase()) };
    if !what.contains(['*', '?', '~']) {
        return if whole { text == what } else { text.contains(&what) };
    }
    crate::funcs::base::wild(&if whole { what } else { format!("*{what}*") }, &text)
}

/// The text with every hit replaced; None without a hit.
fn replaced(text: &str, what: &str, with: &str, case: bool) -> Option<String> {
    if !what.contains(['*', '?', '~']) {
        let hits = crate::edit::text::find(text, what, case, false);
        if hits.is_empty() {
            return None;
        }
        let mut out = text.to_string();
        for (a, b) in hits.into_iter().rev() {
            out.replace_range(a..b, with);
        }
        return Some(out);
    }
    let l: Vec<char> = text.chars().take(2000).collect();
    let (mut out, mut i, mut hit) = (String::new(), 0, false);
    while i < l.len() {
        let end = (i + 1..=l.len()).rev().find(|e| matches(&l[i..*e].iter().collect::<String>(), what, true, case));
        match end {
            Some(e) => {
                out.push_str(with);
                (i, hit) = (e, true);
            }
            None => {
                out.push(l[i]);
                i += 1;
            }
        }
    }
    hit.then_some(out)
}

/// ">=5", "<>x", "x*" as a condition of a filter.
fn condition(v: &Value) -> Res<(Is, String)> {
    // Of a list only the last text counts here.
    let last = if let Value::Array(l) = v { l.borrow().items.last().cloned() } else { None };
    let t = last.as_ref().unwrap_or(v).to_text()?;
    let (is, rest) = [("<>", Is::Not), (">=", Is::MoreEqual), ("<=", Is::LessEqual), (">", Is::More), ("<", Is::Less), ("=", Is::Equal)].into_iter().find_map(|(s, is)| t.strip_prefix(s).map(|r| (is, r))).unwrap_or((Is::Equal, &t));
    let mut rest = rest.to_string();
    // A date counts as its number.
    if rest.parse::<f64>().is_err() && rest.contains(['/', '-']) {
        if let Some(d) = date_of(&rest) {
            rest = format!("{d}");
        }
    }
    if matches!(is, Is::Equal | Is::Not) && rest.is_empty() {
        rest = " ".into();
    }
    Ok((is, rest))
}

fn has_r1c1(t: &str) -> bool {
    let up = t.to_ascii_uppercase();
    let b = up.as_bytes();
    (0..b.len()).any(|i| b[i] == b'R' && matches!(b.get(i + 1), Some(b'[' | b'C' | b'0'..=b'9')) && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) && up[i..].contains('C'))
}

/// "=A1+$B$2" at C3 -> "=R[-2]C[-2]+R2C2".
pub(super) fn to_r1c1(f: &str, r: u32, c: u32) -> String {
    let l: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let row = |abs: bool, n: u32| {
        if abs {
            format!("R{}", n + 1)
        } else if n == r {
            "R".into()
        } else {
            format!("R[{}]", i64::from(n) - i64::from(r))
        }
    };
    let col = |abs: bool, n: u32| {
        if abs {
            format!("C{}", n + 1)
        } else if n == c {
            "C".into()
        } else {
            format!("C[{}]", i64::from(n) - i64::from(c))
        }
    };
    // One end of a reference: ($)A($)1, ($)A or ($)1, and where it stops.
    let part = |mut i: usize| -> Option<(Option<(bool, u32)>, Option<(bool, u32)>, usize)> {
        let abs = l.get(i) == Some(&'$');
        i += usize::from(abs);
        let s = i;
        while l.get(i).is_some_and(char::is_ascii_alphabetic) {
            i += 1;
        }
        let letters: String = l[s..i].iter().collect();
        let k = if letters.is_empty() { None } else { Some((abs, refs::col_index(&letters))).filter(|k| letters.len() < 4 && k.1 < COLS) };
        if !letters.is_empty() && k.is_none() {
            return None;
        }
        let row_abs = if k.is_some() { l.get(i) == Some(&'$') } else { abs };
        let mut j = i + usize::from(k.is_some() && row_abs);
        let s = j;
        while l.get(j).is_some_and(char::is_ascii_digit) {
            j += 1;
        }
        let digits: String = l[s..j].iter().collect();
        if digits.is_empty() {
            return k.map(|k| (None, Some(k), i));
        }
        let n = digits.parse::<u32>().ok()?.checked_sub(1).filter(|n| *n < ROWS)?;
        Some((Some((row_abs, n)), k, j))
    };
    let ends = |i: usize| l.get(i).is_none_or(|c| !c.is_alphanumeric() && !matches!(c, '_' | '.' | '(' | '!' | '$'));
    while i < l.len() {
        let ch = l[i];
        if ch == '"' || ch == '\'' {
            let mut j = i + 1;
            while j < l.len() && l[j] != ch {
                j += 1;
            }
            out.extend(&l[i..(j + 1).min(l.len())]);
            i = j + 1;
            continue;
        }
        let starts = i == 0 || !(l[i - 1].is_alphanumeric() || matches!(l[i - 1], '_' | '.' | '$'));
        if starts && (ch == '$' || ch.is_ascii_alphanumeric()) {
            let a = part(i);
            // "A:C" and "2:3" need both ends; "A1" stands alone.
            if let Some((x, y, e)) = a {
                let both = if l.get(e) == Some(&':') { part(e + 1).filter(|b| b.0.is_some() == x.is_some() && b.1.is_some() == y.is_some() && ends(b.2)) } else { None };
                if (x.is_none() || y.is_none()) && both.is_some() {
                    let one = |x: Option<(bool, u32)>, y: Option<(bool, u32)>| x.map(|x| row(x.0, x.1)).or(y.map(|y| col(y.0, y.1))).unwrap_or_default();
                    if let Some((v, w, e)) = both {
                        let (a, b) = (one(x, y), one(v, w));
                        out.push_str(&if a == b { a } else { format!("{a}:{b}") });
                        i = e;
                        continue;
                    }
                }
                if let (Some(x), Some(y), true) = (x, y, ends(e)) {
                    out.push_str(&row(x.0, x.1));
                    out.push_str(&col(y.0, y.1));
                    i = e;
                    continue;
                }
            }
            // A number, a name or a function.
            while i < l.len() && (l[i].is_alphanumeric() || matches!(l[i], '_' | '.' | '$')) {
                out.push(l[i]);
                i += 1;
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}
