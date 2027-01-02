//! A workbook: the sheets of one file, evaluated together so that formulas can read other sheets ("Sales!B2"). This is the engine
//! the app's sheet editor calculates with: the app keeps its own editable copy of the cells and sends each change here.

use crate::macros::cells::Functions;
use crate::sheet::{Sheet, Validation};
use crate::value::Value;

/// Sheets evaluated together. A `standalone` book holds one sheet that belongs to no file yet; its references to other sheets are
/// #REF!, as they were in the Kotlin engine.
#[derive(Default, Clone)]
pub struct Book {
    pub sheets: Vec<Sheet>,
    pub standalone: bool,
    /// Workbook names (see `set_names`), given to every sheet.
    names: std::sync::Arc<Vec<(String, String)>>,
    /// The functions of the macros (see `use_functions`), given to every sheet.
    functions: Option<std::sync::Arc<Functions>>,
}

impl Book {
    pub fn new(standalone: bool) -> Self {
        Book { sheets: Vec::new(), standalone, names: Default::default(), functions: None }
    }

    /// Gives a sheet what all sheets of the book have.
    fn share(&self, s: &mut Sheet) {
        s.names = self.names.clone();
        s.functions = self.functions.clone();
    }

    /// Lets the formulas use the functions of the macros in the file, also those of the sheets that come later. None takes them
    /// away: the cells show the values that the file has for them.
    pub fn use_functions(&mut self, f: Option<std::sync::Arc<Functions>>) {
        for s in &mut self.sheets {
            s.functions = f.clone();
        }
        self.functions = f;
        self.changed();
    }

    fn ctx(&self) -> Option<&[Sheet]> {
        if self.standalone { None } else { Some(&self.sheets) }
    }

    /// Call after any change: a formula on one sheet may read another, so every cached value goes.
    /// Runs `f`, and runs it once more with a much bigger stack when a formula was too deep for the caller's stack (see `stack`).
    pub fn deep<T: Send>(&mut self, f: impl Fn(&mut Book) -> T + Sync) -> T {
        crate::stack::deep_run(self, Book::changed, f)
    }

    pub fn changed(&self) {
        for s in &self.sheets {
            s.forget();
        }
    }

    /// Replaces the sheets with empty ones called `names`.
    pub fn reset(&mut self, names: &[String]) {
        self.sheets = names.iter().map(|n| { let mut s = Sheet::named(n); self.share(&mut s); s }).collect();
    }

    /// Renames the sheets in order (extra names are ignored).
    pub fn rename(&mut self, names: &[String]) {
        for (s, n) in self.sheets.iter_mut().zip(names) {
            s.name = n.clone();
        }
        self.changed();
    }

    /// Puts `sheet` in slot `i` (slots up to `i` are created when missing).
    pub fn put(&mut self, i: usize, mut sheet: Sheet) {
        while self.sheets.len() <= i {
            { let mut s = Sheet::new(); self.share(&mut s); self.sheets.push(s); }
        }
        sheet.forget();
        self.share(&mut sheet);
        self.sheets[i] = sheet;
        self.changed();
    }

    /// Sets cells of sheet `i`; an empty text clears the cell.
    pub fn set_cells(&mut self, i: usize, cells: impl IntoIterator<Item = (u32, u32, String)>) {
        let Some(s) = self.sheets.get_mut(i) else { return };
        for (r, c, v) in cells {
            s.set(r, c, &v);
        }
        self.changed();
    }

    pub fn insert_row(&mut self, i: usize, at: u32) {
        self.shift(i, true, at, true);
    }

    pub fn delete_row(&mut self, i: usize, at: u32) {
        self.shift(i, true, at, false);
    }

    pub fn insert_col(&mut self, i: usize, at: u32) {
        self.shift(i, false, at, true);
    }

    pub fn delete_col(&mut self, i: usize, at: u32) {
        self.shift(i, false, at, false);
    }

    /// Inserts or deletes a row or column of sheet `i`. [`Sheet`]'s own functions move only the references inside that sheet; here
    /// the references to it from every sheet ("Sales!B2"), and the workbook names, keep pointing at the same cells too.
    fn shift(&mut self, i: usize, by_row: bool, at: u32, insert: bool) {
        let Some(name) = self.sheets.get(i).map(|s| s.name.clone()) else { return };
        self.sheets[i].shift(by_row, at, insert);
        if name.is_empty() {
            return self.changed();
        }
        let fix = |f: &str| {
            crate::refs::rewrite_sheet_refs(f, &name, |r1, c1, r2, c2| crate::sheet::moved_range(by_row, at, insert, [r1, c1, r2, c2]))
        };
        let fix_name = |f: &str| {
            crate::refs::rewrite_name_refs(f, &name, by_row, |r1, c1, r2, c2| crate::sheet::moved_range(by_row, at, insert, [r1, c1, r2, c2]))
        };
        for (k, s) in self.sheets.iter_mut().enumerate() {
            for (_, f) in s.print.names.iter_mut().chain(&mut s.own_names) {
                *f = fix_name(f);
            }
            // The charts of the sheet itself moved with it.
            if k != i {
                s.parts.formulas(&fix);
                for c in &mut s.kept_charts {
                    c.follow(fix);
                }
            }
            for (r, c, raw) in s.entries() {
                if raw.starts_with('=') && raw.contains('!') {
                    let new = fix(&raw);
                    if new != raw {
                        s.set(r, c, &new);
                    }
                }
            }
            s.validations.iter_mut().for_each(|v| v.fix(&fix));
            s.cond.iter_mut().for_each(|c| c.fix(&fix));
            s.rename_links(&fix);
        }
        if !self.names.is_empty() {
            let names = self.names.iter().map(|(n, f)| (n.clone(), fix_name(f))).collect();
            self.set_names(names);
        }
        self.changed();
    }

    /// Evaluated value of a cell of sheet `i`.
    pub fn value(&self, i: usize, r: u32, c: u32) -> Value {
        match self.sheets.get(i) {
            Some(s) => s.eval_in(r, c, self.ctx()).into_value(),
            None => Value::Text(String::new()),
        }
    }

    /// The value of every formula cell of sheet `i`, and of every empty cell an array formula spilled into, row by row.
    pub fn formula_values(&self, i: usize) -> Vec<(u32, u32, Value)> {
        let Some(s) = self.sheets.get(i) else { return Vec::new() };
        let mut keys = s.formula_cells();
        keys.sort_unstable();
        let mut out: Vec<(u32, u32, Value)> = keys.into_iter().map(|(r, c)| (r, c, s.eval_in(r, c, self.ctx()).into_value())).collect();
        let mut spilled = s.spilled_cells();
        spilled.sort_unstable();
        for (r, c) in spilled {
            if !s.has(r, c) {
                out.push((r, c, s.eval_in(r, c, self.ctx()).into_value()));
            }
        }
        out.sort_by_key(|e| (e.0, e.1));
        out
    }

    /// The workbook names with their formula texts.
    pub fn names(&self) -> &[(String, String)] {
        &self.names
    }

    /// Sets the workbook names (named ranges, constants, LAMBDAs) as (name, formula text), on every sheet.
    pub fn set_names(&mut self, names: Vec<(String, String)>) {
        self.names = std::sync::Arc::new(names);
        for s in &mut self.sheets {
            s.names = self.names.clone();
        }
        self.changed();
    }

    /// The rule for entries of a cell of sheet `i` that this text breaks, if any. A rule that only warns takes it.
    pub fn refused(&self, i: usize, r: u32, c: u32, text: &str) -> Option<Validation> {
        let s = self.sheets.get(i)?;
        let v = s.validations.iter().find(|v| (v.r1..=v.r2).contains(&r) && (v.c1..=v.c2).contains(&c))?;
        let (raw, _) = crate::typed::typed(text);
        let here = |f: &str| crate::refs::offset(f, i64::from(r) - i64::from(v.r1), i64::from(c) - i64::from(v.c1));
        let ok = if v.kind == 6 {
            // The formula looks at the cell with the new value in it.
            let mut all = self.sheets.clone();
            all[i].set(r, c, &raw);
            all.iter().for_each(Sheet::forget);
            raw.trim().is_empty()
                || match all[i].calc(&here(&v.v1), r, c, Some(&all)) {
                    Value::Bool(b) => b,
                    Value::Number(n) => n != 0.0,
                    _ => false,
                }
        } else {
            // A limit can come from a cell.
            let limit = |t: &str| match t.starts_with('=') && v.kind != 0 {
                true => match s.calc(&here(t), r, c, Some(&self.sheets)) {
                    Value::Number(n) => n.to_string(),
                    _ => t.to_string(),
                },
                false => t.to_string(),
            };
            crate::core_more::validation_ok(i32::from(v.kind), i32::from(v.op), &limit(&v.v1), &limit(&v.v2), &raw, &self.choices(i, v))
        };
        (!ok && !v.only_warns()).then(|| v.clone())
    }

    /// The choices of a list rule of sheet `i`.
    pub fn choices(&self, i: usize, v: &Validation) -> Vec<String> {
        if v.kind != 0 {
            return Vec::new();
        }
        if !v.items.is_empty() {
            return v.items.clone();
        }
        let Some(s) = self.sheets.get(i) else { return Vec::new() };
        match crate::core_more::choices_range(&v.v1)[..] {
            [r1, c1, r2, c2] => (r1..=r2).flat_map(|r| (c1..=c2).map(move |c| (r as u32, c as u32))).map(|(r, c)| s.shown_in(r, c, &self.sheets)).filter(|t| !t.is_empty()).collect(),
            _ => Vec::new(),
        }
    }

    /// Sorts sheet `i` by column `col` (see [`Sheet::sort_by`]); the keys are evaluated with the other sheets in reach.
    pub fn sort_by(&mut self, i: usize, col: u32, asc: bool, header: bool) {
        let Some(s) = self.sheets.get(i) else { return };
        let start = if header { 1 } else { 0 };
        let keys: Vec<Value> = (start..s.rows()).map(|r| self.value(i, r, col)).collect();
        self.sheets[i].sort_rows(start, keys, asc);
        self.changed();
    }
}
