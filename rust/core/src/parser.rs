//! Formula parser + evaluator (port of the Kotlin `Parser`). Evaluation is eager: IF evaluates every argument.

use crate::numfmt;
use crate::refs::parse_ref;
use crate::sheet::Sheet;
use crate::value::Value;
use std::cell::Cell;
use std::cmp::Ordering;

/// How many cells one recalculation of a sheet may read from big ranges, make in big arrays and spill. Each range or array
/// costs its size, also where it is empty, so a few short formulas such as `=N:INL="x"` (1.6 million cells each) could keep
/// the app busy for seconds, and a file of many such lines for minutes. Past the limit, a formula that needs another big
/// range or array is `#CALC!`, as Excel shows when a calculation is past its limits; the other formulas keep their values.
pub(crate) const WORK_BUDGET: u64 = 10_000_000;

/// Ranges and arrays smaller than this do not count against [WORK_BUDGET]: a sheet of ordinary formulas (running totals,
/// SUMIF over the data's columns) uses many of them, and they cost little each.
pub(crate) const WORK_FREE: u64 = 65_536;

thread_local! {
    /// Cells that this recalculation can still use; u64::MAX outside a recalculation (no limit).
    static WORK_LEFT: Cell<u64> = const { Cell::new(u64::MAX) };
    /// How many times a range or an array was refused because the limit was used up.
    static WORK_REFUSED: Cell<u64> = const { Cell::new(0) };
}

/// Uses `n` cells of the recalculation's limit (nothing when `n` is below [WORK_FREE]); false when that is more than is left.
pub(crate) fn work_charge(n: u64) -> bool {
    if n < WORK_FREE {
        return true;
    }
    WORK_LEFT.with(|w| {
        let left = w.get();
        if left == u64::MAX || n <= left {
            if left != u64::MAX {
                w.set(left - n);
            }
            true
        } else {
            w.set(0);
            WORK_REFUSED.with(|x| x.set(x.get() + 1));
            false
        }
    })
}

/// The count of refusals so far: when it changes while a formula runs, that formula did not get all it needed.
pub(crate) fn work_refused() -> u64 {
    WORK_REFUSED.with(Cell::get)
}

/// Starts a recalculation with the full limit, or keeps the limit of the recalculation that is already running. The old
/// limit comes back when the guard is dropped, also when the recalculation panics (the FFI edge catches panics, and the
/// thread must not keep a used-up limit).
pub(crate) fn work_begin() -> WorkGuard {
    WorkGuard(WORK_LEFT.with(|w| {
        let old = w.get();
        if old == u64::MAX {
            w.set(WORK_BUDGET);
        }
        old
    }))
}

pub(crate) struct WorkGuard(u64);

impl Drop for WorkGuard {
    fn drop(&mut self) {
        WORK_LEFT.with(|w| w.set(self.0));
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Val {
    Num(f64),
    Text(String),
    Bool(bool),
    Err(String),
    /// A reference to an empty cell: 0 in arithmetic, "" in text, equal to both in comparisons (as in Excel).
    Blank,
    /// A range argument with its shape (rows x cols, row by row); None is an empty cell.
    Grid(Grid),
    /// A function made with LAMBDA, to be called by MAP, REDUCE, BYROW... or by name.
    Lambda(std::sync::Arc<Lambda>),
}

/// A LAMBDA: its parameter names, its body as written and the LET / LAMBDA names in reach where it was made.
#[derive(Debug)]
pub(crate) struct Lambda {
    pub(crate) params: Vec<String>,
    pub(crate) body: String,
    pub(crate) vars: Vec<(String, Val)>,
}

/// Aggregate functions that may be written bare, without parentheses, where a function value is wanted
/// (GROUPBY / PIVOTBY), as in Excel.
const ETA: &[&str] = &[
    "SUM", "AVERAGE", "COUNT", "COUNTA", "MIN", "MAX", "PRODUCT", "MEDIAN", "STDEV", "STDEV.S", "STDEV.P", "VAR", "VAR.S",
    "VAR.P", "PERCENTOF",
];


/// A cell or range a formula wrote (A1, B2:C9, Sales!A1:A9), for functions that need the place and not only the values (ROW,
/// OFFSET, CELL...). `sheet` None is the formula's own sheet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Area {
    pub(crate) sheet: Option<String>,
    pub(crate) r1: u32,
    pub(crate) c1: u32,
    pub(crate) r2: u32,
    pub(crate) c2: u32,
    /// Rows and columns of a whole column or row that stand behind the data of the sheet. They are empty, so nothing reads them.
    pub(crate) beyond: (u32, u32),
}

#[derive(Clone, Debug)]
pub(crate) struct Grid {
    pub(crate) rows: usize,
    pub(crate) cols: usize,
    /// Shared, because many formulas look in the same area.
    pub(crate) cells: std::sync::Arc<[Option<Val>]>,
}

impl Grid {
    pub(crate) fn at(&self, r: usize, c: usize) -> &Option<Val> {
        &self.cells[r * self.cols + c]
    }
    pub(crate) fn is_line(&self) -> bool {
        self.rows == 1 || self.cols == 1
    }
    /// A grid of `rows` x `cols` filled by `f(r, c)`.
    /// Past the recalculation's limit ([work_charge]) it is one `#CALC!` and `f` does not run.
    pub(crate) fn build(rows: usize, cols: usize, mut f: impl FnMut(usize, usize) -> Val) -> Grid {
        if !work_charge(rows as u64 * cols as u64) {
            return Grid { rows: 1, cols: 1, cells: vec![Some(Val::Err("#CALC!".into()))].into() };
        }
        // Collected in place: a list that is copied to its shared memory afterwards costs twice.
        Grid { rows, cols, cells: (0..rows * cols).map(|i| Some(f(i / cols, i % cols))).collect() }
    }
    /// Cell (r, c) as a value: an empty cell is Blank.
    pub(crate) fn get(&self, r: usize, c: usize) -> Val {
        self.cells[r * self.cols + c].clone().unwrap_or(Val::Blank)
    }
}

/// The element of `v` at (r, c) when `v` is spread to a bigger array: a single value is the same everywhere, a single row or column
/// repeats, and a place outside a bigger grid is #N/A (as in Excel).
pub(crate) fn spread(v: &Val, r: usize, c: usize) -> Val {
    match v {
        Val::Grid(g) => {
            let rr = if g.rows == 1 { 0 } else { r };
            let cc = if g.cols == 1 { 0 } else { c };
            if rr >= g.rows || cc >= g.cols { Val::Err("#N/A".into()) } else { g.get(rr, cc) }
        }
        x => x.clone(),
    }
}

/// The size of the array that `vals` spread to (None when none of them is a grid).
pub(crate) fn spread_size(vals: &[&Val]) -> Option<(usize, usize)> {
    let mut out: Option<(usize, usize)> = None;
    for v in vals {
        if let Val::Grid(g) = v {
            let (r, c) = out.unwrap_or((1, 1));
            out = Some((r.max(g.rows), c.max(g.cols)));
        }
    }
    out
}

/// Applies `f` to `a` and `b`, element by element when either is a grid (array arithmetic: =A1:A3*B1:B3). An error from one element
/// is that element's value.
pub(crate) fn lift2(a: &Val, b: &Val, f: &dyn Fn(&Val, &Val) -> R<Val>) -> R<Val> {
    match spread_size(&[a, b]) {
        None => f(a, b),
        Some((rows, cols)) => {
            // The elements are borrowed, not cloned: a range compared with one text ("=A:Z=\"x\"") would otherwise copy that
            // text once per cell, which made a 1.6 million cell comparison take 0.4 s.
            // Most cells of a whole column are empty, and next to one value they all give the same: that is calculated once.
            let (blank, na) = (Val::Blank, Val::Err("#N/A".into()));
            let single = |v: &Val| !matches!(v, Val::Grid(_));
            let mut empty = Same::default();
            let out = Grid::build(rows, cols, |r, c| {
                let (x, y) = (spread_ref(a, r, c, &blank, &na), spread_ref(b, r, c, &blank, &na));
                let all = || f(x, y).unwrap_or_else(Val::Err);
                if (matches!(x, Val::Blank) || single(a)) && (matches!(y, Val::Blank) || single(b)) { empty.get(rows * cols, all) } else { all() }
            });
            Ok(Val::Grid(empty.end(out)))
        }
    }
}

/// The result that all empty cells of an array give: it is calculated once.
#[derive(Default)]
struct Same {
    value: Option<Val>,
    refused: bool,
}

impl Same {
    fn get(&mut self, cells: usize, f: impl FnOnce() -> Val) -> Val {
        if let Some(v) = &self.value {
            return v.clone();
        }
        let v = f();
        // A text or an error in each cell takes about three times the work of a number.
        if matches!(&v, Val::Text(t) if !t.is_empty()) || matches!(v, Val::Err(_)) {
            self.refused = !work_charge(cells as u64 * 2);
        }
        let v = if self.refused { Val::Blank } else { v };
        self.value.insert(v).clone()
    }

    fn end(self, g: Grid) -> Grid {
        if self.refused { Grid { rows: 1, cols: 1, cells: vec![Some(Val::Err("#CALC!".into()))].into() } } else { g }
    }
}

/// [spread] without a copy: `blank` stands for an empty cell and `na` for a place outside a bigger grid.
fn spread_ref<'v>(v: &'v Val, r: usize, c: usize, blank: &'v Val, na: &'v Val) -> &'v Val {
    match v {
        Val::Grid(g) => {
            let rr = if g.rows == 1 { 0 } else { r };
            let cc = if g.cols == 1 { 0 } else { c };
            if rr >= g.rows || cc >= g.cols {
                na
            } else {
                g.at(rr, cc).as_ref().unwrap_or(blank)
            }
        }
        x => x,
    }
}

/// Applies `f` to `a`, element by element when it is a grid.
pub(crate) fn lift1(a: &Val, f: &dyn Fn(&Val) -> R<Val>) -> R<Val> {
    match a {
        Val::Grid(g) => {
            let mut empty = Same::default();
            let out = Grid::build(g.rows, g.cols, |r, c| match g.at(r, c) {
                Some(v) => f(v).unwrap_or_else(Val::Err),
                None => empty.get(g.rows * g.cols, || f(&Val::Blank).unwrap_or_else(Val::Err)),
            });
            Ok(Val::Grid(empty.end(out)))
        }
        x => f(x),
    }
}

const MAX_RANGE: u64 = 4_000_000;
/// The last row and column of a sheet, from 0.
const LAST_ROW: u32 = 1_048_575;
const LAST_COL: u32 = 16_383;

impl Val {
    pub(crate) fn from_value(v: Value) -> Val {
        match v {
            Value::Number(n) => Val::Num(n),
            Value::Text(t) => Val::Text(t),
            Value::Bool(b) => Val::Bool(b),
            Value::Error(e) => Val::Err(e),
        }
    }

    pub(crate) fn into_value(self) -> Value {
        match self {
            Val::Num(n) => Value::Number(n),
            Val::Text(t) => Value::Text(t),
            Val::Bool(b) => Value::Bool(b),
            Val::Err(e) => Value::Error(e),
            Val::Grid(g) => match g.cells.first() {
                Some(Some(v)) => v.clone().into_value(),
                Some(None) => Value::Number(0.0),
                None => Value::Error("#CALC!".into()),
            },
            Val::Lambda(_) => Value::Error("#CALC!".into()),
            Val::Blank => Value::Number(0.0),
        }
    }
}

pub(crate) type R<T> = Result<T, String>;
const MAX_NESTING: u32 = 200;

fn err<T>(code: &str) -> R<T> {
    Err(code.to_string())
}

/// x^y as spreadsheets give it: 0 to a negative power is #DIV/0!; no real result or too large a number is #NUM! (never NaN or inf).
/// Whether two numbers are the same in the about 14 digits that calculations keep: 0.1 + 0.2 is 0.3. Whole numbers are
/// exact.
pub(crate) fn same_number(a: f64, b: f64) -> bool {
    let d = (a - b).abs();
    a == b || (d < a.abs().min(b.abs()) * (0.5f64).powi(48) && !(a.fract() == 0.0 && b.fract() == 0.0 && a.abs() < 9e15))
}

pub(crate) fn power(x: f64, y: f64) -> R<f64> {
    if x == 0.0 && y < 0.0 {
        return err("#DIV/0!");
    }
    let r = x.powf(y);
    if !r.is_finite() {
        return err("#NUM!");
    }
    Ok(r)
}

pub(crate) struct Parser<'a> {
    s: Vec<char>,
    i: usize,
    nest: u32,
    pub(crate) sheet: &'a Sheet,
    pub(crate) book: Option<&'a [Sheet]>,
    /// The cell the formula is in (ROW(), COLUMN() and relative names need it).
    pub(crate) row: u32,
    pub(crate) col: u32,
    /// Names made by LET and LAMBDA parameters, newest last.
    vars: Vec<(String, Val)>,
    /// The last reference read: its area, and where it starts and ends in the formula (see `call`).
    last_ref: Option<(Area, usize, usize)>,
    /// The next reference gives only its cell in the row or column of the formula (after "@").
    one: bool,
    /// References only say where they are: their cells are not calculated (see `place_only`).
    still: bool,
    /// The value that CURRENT() gives.
    pub(crate) current: Val,
    /// The last joined references read, as (A1:A3,C1:C3), and where they end.
    last_union: Option<(Vec<Area>, usize)>,
    /// Where the value of a function is, when the function gives a reference (INDEX, OFFSET, INDIRECT, CHOOSE).
    pub(crate) place: std::cell::RefCell<Option<Area>>,
}

thread_local! {
    /// LAMBDA calls in progress on this thread: a function that calls itself without end stops here.
    static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Functions that look only at the place of their first argument, or at a part of it. Its cells are not calculated then: one of them
/// can hold this very formula, or an error.
fn place_only(name: &str) -> bool {
    matches!(name, "INDEX" | "ROWS" | "COLUMNS" | "ROW" | "COLUMN" | "OFFSET" | "AREAS" | "ISREF" | "ISFORMULA" | "FORMULATEXT")
}

/// Whether the next argument of a function does not count, because the ones before it say so: IF(TRUE, 1, *not this one*).
fn unused(name: &str, args: &[(Val, Option<Area>, Option<Vec<Area>>)]) -> bool {
    let k = args.len();
    let Some(first) = args.first().map(|a| &a.0) else { return false };
    // An array can need all of them.
    let one = |v: &Val| !matches!(v, Val::Grid(_) | Val::Lambda(_));
    let holds = |v: &Val| crate::funcs::base::boolean(v);
    match name {
        "IF" if k < 3 && one(first) => holds(first).is_ok_and(|yes| yes == (k == 2)),
        "IFERROR" if k == 1 && one(first) => !matches!(first, Val::Err(_)),
        "IFNA" if k == 1 && one(first) => !matches!(first, Val::Err(c) if c == "#N/A"),
        "CHOOSE" => matches!(first, Val::Num(n) if *n >= 1.0 && n.trunc() != k as f64),
        "IFS" => {
            let tests: Vec<&Val> = args.iter().step_by(2).map(|a| &a.0).collect();
            if !tests.iter().all(|v| one(v)) {
                return false;
            }
            // The value behind a test that is not true, and all behind the first one that is.
            let before = tests.len() - usize::from(k % 2 == 1);
            tests[..before].iter().any(|v| holds(v) == Ok(true)) || k % 2 == 1 && holds(tests[before]) == Ok(false)
        }
        "SWITCH" if one(first) && !matches!(first, Val::Err(_)) => {
            let same = |v: &Val| matches!(Parser::compare(first, v, "="), Ok(Val::Bool(true)));
            let cases: Vec<&Val> = args[1..].iter().step_by(2).map(|a| &a.0).collect();
            if !cases.iter().all(|v| one(v) && !matches!(v, Val::Err(_))) {
                return false;
            }
            let value = k % 2 == 0;
            let before = cases.len() - usize::from(value);
            cases[..before].iter().any(|v| same(v)) || value && !same(cases[before])
        }
        _ => false,
    }
}

impl<'a> Parser<'a> {

    pub(crate) fn at(src: &str, sheet: &'a Sheet, book: Option<&'a [Sheet]>, row: u32, col: u32) -> Self {
        Parser { s: src.chars().collect(), i: 0, nest: 0, sheet, book, row, col, vars: Vec::new(), last_ref: None, one: false, still: false, current: Val::Num(0.0), last_union: None, place: Default::default() }
    }

    /// The sheet called `name` in the workbook (any case).
    pub(crate) fn find_sheet(&self, name: &str) -> Option<&'a Sheet> {
        let low = name.to_lowercase();
        self.book.and_then(|b| b.iter().find(|s| s.name.to_lowercase() == low))
    }

    fn read_ref_word(&mut self) -> String {
        let st = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_alphanumeric() || self.s[self.i] == '$') {
            self.i += 1;
        }
        self.s[st..self.i].iter().collect()
    }

    /// A reference after "Sheet!": a cell or a range on that sheet of the workbook (#REF! when there is no such sheet).
    fn sheet_ref(&mut self, name: &str, start: usize) -> R<Val> {
        if name.contains('[') && self.find_sheet(name).is_none() {
            return self.linked_ref(name);
        }
        if let (None, Some((first, last))) = (self.find_sheet(name), name.split_once(':')) {
            return self.sheets_ref(first, last);
        }
        // A name of that sheet: Sales!Rate.
        let len = self.s[self.i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$')).count();
        let word: String = self.s[self.i..self.i + len].iter().collect();
        if self.s.get(self.i + len) != Some(&':') {
            if let Some(target) = self.find_sheet(name).filter(|t| t.named_like_cell(&word) || parse_ref(&word).is_none() && t.name_text(&word).is_some()) {
                self.i += len;
                let mut p = Parser::at("", target, self.book, self.row, self.col);
                p.nest = self.nest;
                let v = p.lookup(&word);
                self.last_ref = p.last_ref.map(|(a, s, e)| (Area { sheet: a.sheet.or(Some(target.name.clone())), ..a }, s, e));
                return v.map_or_else(|| err("#NAME?"), Ok);
            }
        }
        let a = self.read_ref_word();
        let Some(target) = self.find_sheet(name) else { return err("#REF!") };
        let b = if self.s.get(self.i) == Some(&':') && !self.function_at(self.i + 1) && self.s.get(self.i + 1) != Some(&'(') {
            self.i += 1;
            Some(self.read_ref_word())
        } else {
            None
        };
        let area = Self::area_of(&a, b.as_deref(), target)?;
        let area = Area { sheet: Some(target.name.clone()), ..area };
        self.last_ref = Some((area.clone(), start, self.i));
        if self.s.get(self.i) == Some(&'#') && b.is_none() {
            self.i += 1;
            return Ok(self.spill_ref(target, area, start));
        }
        self.area_val(&area)
    }

    /// A reference to another workbook: the values that the file has of it.
    fn linked_ref(&mut self, name: &str) -> R<Val> {
        self.last_ref = None;
        let linked = self.sheet.linked.clone();
        let len = self.s[self.i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$')).count();
        let word: String = self.s[self.i..self.i + len].iter().collect();
        if let Some(text) = linked.name(name, &word).filter(|_| self.s.get(self.i + len) != Some(&':')) {
            self.i += len;
            self.enter()?;
            let mut p = Parser::at(text, self.sheet, self.book, self.row, self.col);
            p.nest = self.nest;
            let v = p.cmp_all();
            self.nest -= 1;
            return v;
        }
        let a = self.read_ref_word();
        let b = (self.s.get(self.i) == Some(&':')).then(|| {
            self.i += 1;
            self.read_ref_word()
        });
        let Some(on) = linked.sheet(name) else { return err("#REF!") };
        let area = Self::area_in(&a, b.as_deref(), &|| (on.rows(), on.cols()))?;
        let value = |r: u32, c: u32| on.cells.get(&(r, c)).map(|v| Val::from_value(v.clone()));
        if self.one || (area.r1, area.c1) == (area.r2, area.c2) {
            // The cell in the row or column of this formula.
            let (r, c) = match (area.r1 == area.r2, area.c1 == area.c2) {
                (true, true) => (area.r1, area.c1),
                (_, true) if self.row >= area.r1 => (self.row, area.c1),
                (true, _) if self.col >= area.c1 => (area.r1, self.col),
                _ => return err("#VALUE!"),
            };
            return Ok(value(r, c).unwrap_or(Val::Blank));
        }
        let (rows, cols) = ((area.r2 - area.r1 + 1) as usize, (area.c2 - area.c1 + 1) as usize);
        if rows as u64 * cols as u64 > MAX_RANGE {
            return err("#REF!");
        }
        if !work_charge(rows as u64 * cols as u64) {
            return err("#CALC!");
        }
        let cells: Vec<Option<Val>> = (area.r1..=area.r2).flat_map(|r| (area.c1..=area.c2).map(move |c| (r, c))).map(|(r, c)| value(r, c)).collect();
        Ok(Val::Grid(Grid { rows, cols, cells: cells.into() }))
    }

    /// The same cells on a row of sheets (Jan:Dec!B4), under each other.
    fn sheets_ref(&mut self, first: &str, last: &str) -> R<Val> {
        let a = self.read_ref_word();
        let b = (self.s.get(self.i) == Some(&':')).then(|| {
            self.i += 1;
            self.read_ref_word()
        });
        self.last_ref = None;
        let at = |n: &str| self.book.and_then(|b| b.iter().position(|s| s.name.to_lowercase() == n.to_lowercase()));
        let (Some(book), Some(x), Some(y)) = (self.book, at(first), at(last)) else { return err("#REF!") };
        let mut out = Grid { rows: 0, cols: 0, cells: Vec::new().into() };
        for s in &book[x.min(y)..=x.max(y)] {
            let area = Area { sheet: Some(s.name.clone()), ..Self::area_of(&a, b.as_deref(), s)? };
            let g = match self.area_val(&area)? {
                Val::Grid(g) => g,
                Val::Blank => Grid { rows: 1, cols: 1, cells: [None].into() },
                v => Grid { rows: 1, cols: 1, cells: [Some(v)].into() },
            };
            // Whole rows and columns end where the data of each sheet ends.
            let cols = out.cols.max(g.cols);
            let mut cells = Vec::with_capacity((out.rows + g.rows) * cols);
            for part in [&out, &g] {
                for r in 0..part.rows {
                    cells.extend((0..cols).map(|c| if c < part.cols { part.at(r, c).clone() } else { None }));
                }
            }
            if cells.len() as u64 > MAX_RANGE {
                return err("#REF!");
            }
            out = Grid { rows: out.rows + g.rows, cols, cells: cells.into() };
        }
        Ok(Val::Grid(out))
    }

    /// The area of "A1", "A1:B9", "A:C" (whole columns) or "2:5" (whole rows) on sheet `on`; whole columns and rows stop at the
    /// sheet's last used row / column, so they cost no more than the data.
    pub(crate) fn area_of(a: &str, b: Option<&str>, on: &Sheet) -> R<Area> {
        Self::area_in(a, b, &|| (on.rows(), on.cols()))
    }

    /// [`Self::area_of`] with the used rows and columns of the sheet.
    fn area_in(a: &str, b: Option<&str>, size: &dyn Fn() -> (u32, u32)) -> R<Area> {
        let letters = |t: &str| { let u = t.trim_start_matches('$'); !u.is_empty() && u.len() <= 3 && u.chars().all(|c| c.is_ascii_alphabetic()) };
        let digits = |t: &str| { let u = t.trim_start_matches('$'); !u.is_empty() && u.len() <= 7 && u.chars().all(|c| c.is_ascii_digit()) && u != "0".repeat(u.len()) };
        let refe = || "#REF!".to_string();
        match b {
            None => {
                let (r, c) = parse_ref(a).ok_or_else(refe)?;
                Ok(Area { sheet: None, r1: r, c1: c, r2: r, c2: c, beyond: (0, 0) })
            }
            Some(b) if letters(a) && letters(b) => {
                let (x, y) = (crate::refs::col_index(&a.trim_start_matches('$').to_uppercase()), crate::refs::col_index(&b.trim_start_matches('$').to_uppercase()));
                let r2 = size().0.max(1) - 1;
                    Ok(Area { sheet: None, r1: 0, c1: x.min(y), r2, c2: x.max(y), beyond: (LAST_ROW.saturating_sub(r2), 0) })
            }
            Some(b) if digits(a) && digits(b) => {
                let x: u32 = a.trim_start_matches('$').parse().map_err(|_| refe())?;
                let y: u32 = b.trim_start_matches('$').parse().map_err(|_| refe())?;
                let c2 = size().1.max(1) - 1;
                Ok(Area { sheet: None, r1: x.min(y) - 1, c1: 0, r2: x.max(y) - 1, c2, beyond: (0, LAST_COL.saturating_sub(c2)) })
            }
            Some(b) => {
                let (r1, c1) = parse_ref(a).ok_or_else(refe)?;
                let (r2, c2) = parse_ref(b).ok_or_else(refe)?;
                let (r1, end) = (r1.min(r2), r1.max(r2));
                // $A$2:$A$1048576 is a whole column too, and so is one that ends with the last row of an old file.
                let r2 = if matches!(end, 65_535 | LAST_ROW) { end.min(size().0.max(1) - 1).max(r1) } else { end };
                Ok(Area { sheet: None, r1, c1: c1.min(c2), r2, c2: c1.max(c2), beyond: (end - r2, 0) })
            }
        }
    }

    /// A1#: the whole array that the formula in `from` (on sheet `on`) made. The array is a reference too.
    fn spill_ref(&mut self, on: &Sheet, from: Area, start: usize) -> Val {
        let v = on.spill_of(from.r1, from.c1, self.book);
        let (rows, cols) = if let Val::Grid(g) = &v { (g.rows as u32, g.cols as u32) } else { (1, 1) };
        self.last_ref = Some((Area { r2: from.r1 + rows.max(1) - 1, c2: from.c1 + cols.max(1) - 1, ..from }, start, self.i));
        v
    }

    /// The sheet an area is on.
    pub(crate) fn area_sheet(&self, a: &Area) -> R<&'a Sheet> {
        match &a.sheet {
            None => Ok(self.sheet),
            Some(n) => self.find_sheet(n).ok_or_else(|| "#REF!".to_string()),
        }
    }

    /// The values in an area: one cell is its value (Blank when empty), more cells are a grid.
    pub(crate) fn area_val(&self, a: &Area) -> R<Val> {
        if self.one {
            return self.crossing(a);
        }
        let on = self.area_sheet(a)?;
        if self.still {
            return Ok(Val::Blank);
        }
        if a.r1 == a.r2 && a.c1 == a.c2 {
            return Ok(on.cell_val(a.r1, a.c1, self.book));
        }
        let rows = (a.r2 - a.r1 + 1) as usize;
        let cols = (a.c2 - a.c1 + 1) as usize;
        if let Some(cells) = on.area_kept(a) {
            // The time to look through it still counts, but little.
            return if work_charge((rows as u64 * cols as u64).div_ceil(16)) { Ok(Val::Grid(Grid { rows, cols, cells })) } else { err("#CALC!") };
        }
        if rows as u64 * cols as u64 > MAX_RANGE {
            return err("#REF!");
        }
        if !work_charge(rows as u64 * cols as u64) {
            return err("#CALC!");
        }
        let value = |r: u32, c: u32| match on.cell_val(r, c, self.book) {
            Val::Blank => None,
            v => Some(v),
        };
        let cells: std::sync::Arc<[Option<Val>]> = if let Some(filled) = on.filled_in(a) {
            // A big area with few filled cells: only those are looked at.
            let filled: Vec<(usize, Option<Val>)> = filled.into_iter().map(|(r, c)| ((r - a.r1) as usize * cols + (c - a.c1) as usize, value(r, c))).collect();
            let mut cells: std::sync::Arc<[Option<Val>]> = std::iter::repeat_n(None, rows * cols).collect();
            if let Some(room) = std::sync::Arc::get_mut(&mut cells) {
                filled.into_iter().for_each(|(i, v)| room[i] = v);
            }
            cells
        } else {
            (a.r1..=a.r2).flat_map(|r| (a.c1..=a.c2).map(move |c| (r, c))).map(|(r, c)| value(r, c)).collect()
        };
        on.keep_area(a, &cells);
        Ok(Val::Grid(Grid { rows, cols, cells }))
    }

    /// The cell of a one-row or one-column area in the row or column of this formula (Excel's implicit intersection).
    pub(crate) fn crossing(&self, a: &Area) -> R<Val> {
        let on = self.area_sheet(a)?;
        let (r, c) = match (a.r1 == a.r2, a.c1 == a.c2) {
            (true, true) => (a.r1, a.c1),
            // A whole column stops at the last used row; below it there are only empty cells.
            (_, true) if self.row >= a.r1 && (self.row <= a.r2 + a.beyond.0 || a.r1 == 0 && a.r2 + 1 >= on.rows()) => (self.row, a.c1),
            (true, _) if self.col >= a.c1 && (self.col <= a.c2 || a.c1 == 0 && a.c2 + 1 >= on.cols()) => (a.r1, self.col),
            _ => return err("#VALUE!"),
        };
        Ok(on.cell_val(r, c, self.book))
    }

    /// The place that the text names, when it is one reference.
    pub(crate) fn reference(&mut self) -> Option<Area> {
        self.still = true;
        self.cmp_all().ok()?;
        self.area_read(0)
    }

    pub(crate) fn run(&mut self) -> R<Val> {
        crate::funcs::search::set_rules(self.sheet.rules.search);
        let v = self.cmp()?;
        self.ws();
        if self.i < self.s.len() {
            return err("#ERR!");
        }
        match v {
            Val::Grid(g) if g.rows == 1 && g.cols == 1 => Ok(g.get(0, 0)).map(|v| if matches!(v, Val::Blank) { Val::Num(0.0) } else { v }),
            Val::Blank => Ok(Val::Num(0.0)),
            Val::Lambda(_) => err("#CALC!"),
            v => Ok(v),
        }
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], ' ' | '\n' | '\r' | '\t') {
            self.i += 1;
        }
    }

    fn starts(&self, op: &str) -> bool {
        op.chars().enumerate().all(|(k, c)| self.s.get(self.i + k) == Some(&c))
    }

    fn peek(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        self.ws();
        ops.iter().copied().find(|op| self.starts(op))
    }

    pub(crate) fn num(v: &Val) -> R<f64> {
        match v {
            Val::Num(n) => Ok(*n),
            Val::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            // Text that is a number, also "50%", "$1,200" or a date, counts as that number; other text, "" included, is #VALUE!
            // as in Excel.
            Val::Text(t) => crate::funcs::text::text_to_number(t).ok_or_else(|| "#VALUE!".to_string()),
            Val::Err(c) => Err(c.clone()),
            Val::Grid(g) if g.rows == 1 && g.cols == 1 => Self::num(&g.get(0, 0)),
            Val::Grid(_) | Val::Lambda(_) => err("#VALUE!"),
            Val::Blank => Ok(0.0),
        }
    }

    pub(crate) fn text(v: &Val) -> R<String> {
        match v {
            Val::Err(c) => Err(c.clone()),
            Val::Num(n) => Ok(numfmt::fmt_full(*n)),
            Val::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_string()),
            Val::Text(t) => Ok(t.clone()),
            Val::Grid(g) if g.rows == 1 && g.cols == 1 => Self::text(&g.get(0, 0)),
            Val::Grid(_) | Val::Lambda(_) => err("#VALUE!"),
            Val::Blank => Ok(String::new()),
        }
    }

    /// a = b, a < b... as formulas compare: an empty cell is 0 next to a number, FALSE next to TRUE / FALSE and "" next to text;
    /// numbers sort before text and text before TRUE / FALSE; text without case. Same as Kotlin.
    pub(crate) fn compare(l: &Val, r: &Val, op: &str) -> R<Val> {
        // Borrowed, not cloned: this runs once per cell when a range is compared.
        fn side<'v>(v: &'v Val, o: &Val) -> std::borrow::Cow<'v, Val> {
            use std::borrow::Cow;
            match (v, o) {
                (Val::Blank, Val::Num(_)) => Cow::Owned(Val::Num(0.0)),
                (Val::Blank, Val::Bool(_)) => Cow::Owned(Val::Bool(false)),
                (Val::Blank, _) => Cow::Owned(Val::Text(String::new())),
                _ => Cow::Borrowed(v),
            }
        }
        let (a, b) = (side(l, r), side(r, l));
        let (a, b) = (a.as_ref(), b.as_ref());
        let rank = |v: &Val| -> R<u8> {
            match v {
                Val::Num(_) => Ok(0),
                Val::Bool(_) => Ok(2),
                Val::Err(c) => Err(c.clone()),
                Val::Grid(_) | Val::Lambda(_) => err("#VALUE!"),
                _ => Ok(1),
            }
        };
        let (ra, rb) = (rank(a)?, rank(b)?);
        let c = match (a, b) {
            _ if ra != rb => ra.cmp(&rb),
            (Val::Num(x), Val::Num(y)) if same_number(*x, *y) => Ordering::Equal,
            (Val::Num(x), Val::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
            (Val::Bool(x), Val::Bool(y)) => x.cmp(y),
            (Val::Text(x), Val::Text(y)) if x != y && crate::funcs::search::rules().case && x.to_lowercase() == y.to_lowercase() => {
                // A workbook in which "a" is not "A": the small letter comes first.
                y.cmp(x)
            }
            // ASCII text needs no lower-case copies (the same order as to_lowercase gives).
            (Val::Text(x), Val::Text(y)) if x.is_ascii() && y.is_ascii() => {
                x.bytes().map(|b| b.to_ascii_lowercase()).cmp(y.bytes().map(|b| b.to_ascii_lowercase()))
            }
            _ => Self::text(a)?.to_lowercase().cmp(&Self::text(b)?.to_lowercase()),
        };
        Ok(Val::Bool(match op {
            "=" => c == Ordering::Equal,
            "<>" => c != Ordering::Equal,
            "<" => c == Ordering::Less,
            ">" => c == Ordering::Greater,
            "<=" => c != Ordering::Greater,
            _ => c != Ordering::Less,
        }))
    }

    fn cmp(&mut self) -> R<Val> {
        let mut l = self.cat()?;
        loop {
            let Some(op) = self.peek(&["<>", "<=", ">=", "=", "<", ">"]) else {
                // LibreOffice also takes AND and OR between two values: (A1=B1)AND(A2=B2).
                let Some(op) = ["AND", "OR"].into_iter().find(|w| self.starts(w) && self.s.get(self.i + w.len()) == Some(&'(')) else { return Ok(l) };
                self.i += op.len();
                let r = self.cat()?;
                l = lift2(&l, &r, &|a, b| {
                    let (a, b) = (Self::num(a)? != 0.0, Self::num(b)? != 0.0);
                    Ok(Val::Bool(if op == "AND" { a && b } else { a || b }))
                })?;
                continue;
            };
            self.i += op.len();
            self.keep_current(&l);
            let r = self.cat()?;
            l = lift2(&l, &r, &|a, b| Self::compare(a, b, op))?;
        }
    }

    /// CURRENT() gives what the formula has so far: =A1+STYLE(IF(CURRENT()>3,"Red","Green")).
    fn keep_current(&mut self, v: &Val) {
        if self.sheet.rules.search.odf {
            self.current = v.clone();
        }
    }

    fn cat(&mut self) -> R<Val> {
        let mut l = self.add()?;
        while self.peek(&["&"]).is_some() {
            self.i += 1;
            self.keep_current(&l);
            let r = self.add()?;
            l = lift2(&l, &r, &|a, b| Ok(Val::Text(Self::text(a)? + &Self::text(b)?)))?;
        }
        Ok(l)
    }

    fn add(&mut self) -> R<Val> {
        let mut l = self.mul()?;
        loop {
            let Some(op) = self.peek(&["+", "-"]) else { return Ok(l) };
            self.i += 1;
            self.keep_current(&l);
            let r = self.mul()?;
            l = lift2(&l, &r, &|a, b| {
                let (a, b) = (Self::num(a)?, Self::num(b)?);
                let b = if op == "+" { b } else { -b };
                // 1.1 - 1 - 0.1 is 0, not the rounding rest.
                Ok(Val::Num(if a != 0.0 && same_number(a, -b) { 0.0 } else { a + b }))
            })?;
        }
    }

    fn mul(&mut self) -> R<Val> {
        let mut l = self.pow()?;
        loop {
            let Some(op) = self.peek(&["*", "/"]) else { return Ok(l) };
            self.i += 1;
            self.keep_current(&l);
            let r = self.pow()?;
            l = lift2(&l, &r, &|a, b| {
                if op == "*" {
                    Ok(Val::Num(Self::num(a)? * Self::num(b)?))
                } else {
                    // The left side is read first, so ="a"/0 is #VALUE! as in Excel. Same as Kotlin.
                    let n = Self::num(a)?;
                    let d = Self::num(b)?;
                    if d == 0.0 {
                        return err("#DIV/0!");
                    }
                    Ok(Val::Num(n / d))
                }
            })?;
        }
    }

    fn pow(&mut self) -> R<Val> {
        let mut l = self.unary()?;
        while self.peek(&["^"]).is_some() {
            self.i += 1;
            let r = self.unary()?;
            l = lift2(&l, &r, &|a, b| Ok(Val::Num(power(Self::num(a)?, Self::num(b)?)?)))?;
        }
        Ok(l)
    }

    fn unary(&mut self) -> R<Val> {
        self.ws();
        if self.peek(&["-"]).is_some() {
            self.i += 1;
            self.enter()?;
            let v = self.unary();
            self.nest -= 1;
            return lift1(&v?, &|x| Ok(Val::Num(-Self::num(x)?)));
        }
        if self.peek(&["+"]).is_some() {
            self.i += 1;
            self.enter()?;
            let v = self.unary();
            self.nest -= 1;
            return v;
        }
        let mut v = self.prim()?;
        // 50% is 0.5.
        while self.s.get(self.i) == Some(&'%') || self.peek(&["%"]).is_some() {
            self.i += 1;
            v = lift1(&v, &|x| Ok(Val::Num(Self::num(x)? / 100.0)))?;
        }
        Ok(v)
    }

    fn enter(&mut self) -> R<()> {
        self.nest += 1;
        if self.nest > MAX_NESTING || crate::stack::deep() {
            self.nest -= 1;
            return err("#ERR!");
        }
        Ok(())
    }

    /// An array written in the formula: {1,2,3} is a row, {1;2;3} a column, {1,2;3,4} two rows. Items are numbers (with a sign),
    /// "text", TRUE / FALSE or errors.
    fn array(&mut self) -> R<Val> {
        self.i += 1; // {
        let mut rows: Vec<Vec<Val>> = vec![Vec::new()];
        loop {
            self.ws();
            // {1,,3} has an empty place.
            if let Some(end) = self.peek(&[",", ";", "}"]) {
                self.i += 1;
                if let Some(row) = rows.last_mut() {
                    row.push(Val::Blank);
                }
                match end {
                    "," => continue,
                    ";" => {
                        rows.push(Vec::new());
                        continue;
                    }
                    _ => break,
                }
            }
            let neg = if self.s.get(self.i) == Some(&'-') { self.i += 1; true } else { if self.s.get(self.i) == Some(&'+') { self.i += 1; } false };
            let v = self.prim()?;
            let v = match v {
                Val::Num(n) => Val::Num(if neg { -n } else { n }),
                Val::Text(_) | Val::Bool(_) | Val::Err(_) if !neg => v,
                _ => return err("#ERR!"),
            };
            let v = if self.peek(&["%"]).is_some() { self.i += 1; Val::Num(Self::num(&v)? / 100.0) } else { v };
            if let Some(row) = rows.last_mut() {
                row.push(v);
            }
            match self.peek(&[",", ";", "}"]) {
                Some(",") => self.i += 1,
                Some(";") => { self.i += 1; rows.push(Vec::new()); }
                Some(_) => { self.i += 1; break; }
                None => return err("#ERR!"),
            }
        }
        let cols = rows[0].len();
        if rows.iter().any(|r| r.len() != cols) {
            return err("#ERR!");
        }
        let n = rows.len();
        Ok(Val::Grid(Grid { rows: n, cols, cells: rows.into_iter().flatten().map(|v| if matches!(v, Val::Blank) { None } else { Some(v) }).collect() }))
    }

    /// A value, or references with a space between them: B2:D4 A3:C3 is the cells that both have.
    fn prim(&mut self) -> R<Val> {
        self.ws();
        let start = self.i;
        if self.one {
            return self.single();
        }
        let mut v = self.span()?;
        while self.s.get(self.i) == Some(&' ') {
            let Some(a) = self.area_read(start) else { break };
            let save = self.i;
            self.ws();
            if !self.starts_a_reference() {
                self.i = save;
                break;
            }
            let b = self.second(&a, false)?;
            let both = Area { sheet: a.sheet.clone(), r1: a.r1.max(b.r1), c1: a.c1.max(b.c1), r2: a.r2.min(b.r2), c2: a.c2.min(b.c2), beyond: (0, 0) };
            if both.r1 > both.r2 || both.c1 > both.c2 {
                self.last_ref = None;
                v = Val::Err("#NULL!".into());
            } else {
                v = self.area_val(&both)?;
                self.last_ref = Some((both, start, self.i));
            }
        }
        Ok(v)
    }

    /// A value, or references with ":" between them: A1:INDEX(A:A,9) is all the cells from one to the other.
    fn span(&mut self) -> R<Val> {
        self.ws();
        let start = self.i;
        let mut v = self.single()?;
        while self.s.get(self.i) == Some(&':') {
            let Some(a) = self.area_read(start) else { break };
            self.i += 1;
            self.ws();
            let b = self.second(&a, true)?;
            let both = Area { sheet: a.sheet.clone(), r1: a.r1.min(b.r1), c1: a.c1.min(b.c1), r2: a.r2.max(b.r2), c2: a.c2.max(b.c2), beyond: (0, 0) };
            v = self.area_val(&both)?;
            self.last_ref = Some((both, start, self.i));
        }
        Ok(v)
    }

    /// The reference after ":" (`to`) or a space, on the same sheet as `a`.
    fn second(&mut self, a: &Area, to: bool) -> R<Area> {
        let from = self.i;
        let v = if to { self.single() } else { self.span() };
        let Some(b) = self.area_read(from) else {
            return match v? {
                Val::Err(e) => Err(e),
                _ => err("#VALUE!"),
            };
        };
        let on = |a: &Area| a.sheet.clone().unwrap_or_else(|| self.sheet.name.clone()).to_lowercase();
        // Data!A1:B2 has the sheet only once.
        if on(a) != on(&b) && !(to && b.sheet.is_none()) {
            return err("#VALUE!");
        }
        Ok(b)
    }

    /// The area of the reference that was read from `start` to here.
    pub(crate) fn area_read(&self, start: usize) -> Option<Area> {
        match &self.last_ref {
            Some((a, s, e)) if (*s == start && *e == self.i) || (*s == usize::MAX && self.arg_is_word(start, self.i)) => Some(a.clone()),
            _ => None,
        }
    }

    /// Whether a reference stands here, and not another word or sign.
    fn starts_a_reference(&self) -> bool {
        let rest = &self.s[self.i..];
        match rest.first() {
            Some('\'' | '$') => true,
            Some(c) if c.is_alphabetic() => {
                let word: String = rest.iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$')).collect();
                match rest.get(word.chars().count()) {
                    Some('(') => matches!(word.to_uppercase().as_str(), "INDEX" | "OFFSET" | "INDIRECT" | "CHOOSE" | "IF" | "IFS" | "SWITCH" | "XLOOKUP"),
                    Some('!') => true,
                    _ => parse_ref(&word).is_some() || self.sheet.name_text(&word).is_some(),
                }
            }
            _ => false,
        }
    }

    /// Whether the word at `i` is a function.
    fn function_at(&self, i: usize) -> bool {
        let n = self.s[i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.')).count();
        n > 0 && self.s.get(i + n) == Some(&'(')
    }

    fn single(&mut self) -> R<Val> {
        self.ws();
        let start = self.i;
        let Some(&ch) = self.s.get(self.i) else { return err("#ERR!") };
        if ch == '@' {
            // The one cell of a range that stands in the row or column of the formula (=@A:A), or the first item of an array.
            self.i += 1;
            self.last_ref = None;
            if self.peek(&["-", "+"]).is_some() {
                let v = self.unary()?;
                self.last_ref = None;
                return Ok(if let Val::Grid(g) = v { g.get(0, 0) } else { v });
            }
            self.one = true;
            let v = self.prim();
            self.one = false;
            let v = v?;
            // A function's result is no reference, though its last argument can be one.
            let area = self.last_ref.take().filter(|(_, s, e)| *s == usize::MAX || *e == self.i);
            return match (v, area) {
                (Val::Grid(_), Some((a, _, _))) => self.crossing(&a),
                (Val::Grid(g), None) => Ok(g.get(0, 0)),
                (v, _) => Ok(v),
            };
        }
        if ch == '(' {
            self.one = false;
            self.i += 1;
            self.enter()?;
            let v = self.cmp();
            self.nest -= 1;
            let v = v?;
            let inner = start + 1 + self.s[start + 1..].iter().take_while(|c| c.is_whitespace()).count();
            let area = self.area_read(inner);
            self.ws();
            if let (Some(a), Some(&(',' | ';' | '~'))) = (&area, self.s.get(self.i)) {
                return self.union(a.clone(), v);
            }
            if self.peek(&[")"]).is_none() {
                return err("#ERR!");
            }
            self.i += 1;
            if let Some(a) = area {
                self.last_ref = Some((a, start, self.i));
            }
            return self.maybe_invoke(v);
        }
        if ch == '{' {
            return self.array();
        }
        if ch == '[' {
            // [2]Sales!B2 is in another workbook.
            if let Some(close) = self.s[self.i..].iter().position(|c| *c == ']').map(|k| self.i + k + 1) {
                let end = close + self.s[close..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '?' | '\\')).count();
                if self.s.get(end) == Some(&'!') {
                    let name: String = self.s[self.i..end].iter().collect();
                    self.i = end + 1;
                    return self.sheet_ref(&name, start);
                }
            }
            return self.table_ref("", start);
        }
        if ch == '"' {
            // "" inside text is one quote mark.
            let mut t = String::new();
            let mut j = self.i + 1;
            loop {
                match self.s.get(j) {
                    None => return err("#ERR!"),
                    Some('"') if self.s.get(j + 1) == Some(&'"') => { t.push('"'); j += 2; }
                    Some('"') => break,
                    Some(&c) => { t.push(c); j += 1; }
                }
            }
            self.i = j + 1;
            return Ok(Val::Text(t));
        }
        if ch == '#' {
            // An error typed in the formula, as a deleted reference leaves it ("=#REF!+1"): that error, as in other spreadsheets.
            const CODES: [&str; 10] = ["#REF!", "#DIV/0!", "#VALUE!", "#NAME?", "#N/A", "#NUM!", "#NULL!", "#SPILL!", "#CALC!", "#GETTING_DATA"];
            let rest: String = self.s[self.i..].iter().take(13).collect::<String>().to_uppercase();
            if let Some(code) = CODES.iter().find(|c| rest.starts_with(*c)) {
                self.i += code.chars().count();
                return Ok(Val::Err((*code).to_string()));
            }
            return err("#ERR!");
        }
        if ch.is_ascii_digit() || ch == '.' {
            let st = self.i;
            while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == '.') {
                self.i += 1;
            }
            // Whole rows: 2:5.
            if self.s.get(self.i) == Some(&':') && self.s[st..self.i].iter().all(|c| c.is_ascii_digit()) {
                let save = self.i;
                self.i += 1;
                let b = self.read_ref_word();
                let a: String = self.s[st..save].iter().collect();
                if !b.is_empty() && b.trim_start_matches('$').chars().all(|c| c.is_ascii_digit()) {
                    let area = Self::area_of(&a, Some(&b), self.sheet)?;
                    self.last_ref = Some((area.clone(), start, self.i));
                    return self.area_val(&area);
                }
                self.i = save;
            }
            if self.i < self.s.len() && (self.s[self.i] == 'e' || self.s[self.i] == 'E') && self.i + 1 < self.s.len() && (self.s[self.i + 1].is_ascii_digit() || self.s[self.i + 1] == '-' || self.s[self.i + 1] == '+') {
                self.i += 2;
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
            }
            let t: String = self.s[st..self.i].iter().collect();
            return t.parse::<f64>().map(Val::Num).or_else(|_| err("#ERR!"));
        }
        if ch == '\'' {
            // 'Sheet name'!A1
            let mut name = String::new();
            self.i += 1;
            loop {
                let Some(&c) = self.s.get(self.i) else { return err("#ERR!") };
                if c == '\'' {
                    if self.s.get(self.i + 1) == Some(&'\'') {
                        name.push('\'');
                        self.i += 2;
                        continue;
                    }
                    self.i += 1;
                    break;
                }
                name.push(c);
                self.i += 1;
            }
            // 'Q 1':'Q 4'!B4 is a cell on each sheet from the one to the other.
            if self.s.get(self.i) == Some(&':') {
                let quoted = self.s.get(self.i + 1) == Some(&'\'');
                let from = self.i + 1 + usize::from(quoted);
                let rest = self.s.get(from..).unwrap_or(&[]);
                let len = rest.iter().position(|c| if quoted { *c == '\'' } else { !(c.is_alphanumeric() || matches!(c, '_' | '.')) }).unwrap_or(rest.len());
                let end = from + len + usize::from(quoted);
                if len > 0 && self.s.get(end) == Some(&'!') {
                    let last: String = rest[..len].iter().collect();
                    self.i = end + 1;
                    return self.sheets_ref(&name, &last);
                }
            }
            if self.s.get(self.i) != Some(&'!') {
                return err("#ERR!");
            }
            self.i += 1;
            return self.sheet_ref(&name, start);
        }
        if ch.is_alphabetic() || ch == '$' || ch == '_' {
            let st = self.i;
            while self.i < self.s.len() && (self.s[self.i].is_alphanumeric() || matches!(self.s[self.i], '$' | '_' | '.')) {
                self.i += 1;
            }
            let word: String = self.s[st..self.i].iter().collect();
            if self.s.get(self.i) == Some(&'[') {
                return self.table_ref(&word, start);
            }
            if self.s.get(self.i) == Some(&'!') {
                self.i += 1;
                return self.sheet_ref(&word, start);
            }
            if self.peek(&["("]).is_some() {
                self.one = false;
                self.i += 1;
                // A LAMBDA kept under a LET name or a workbook name is called like a function.
                // SUM( is always the function, also in a workbook with a name SUM.
                let own = self.vars.iter().any(|(n, _)| n.eq_ignore_ascii_case(&word));
                if let Some(Val::Lambda(l)) = if own || !crate::funcs::known(&word.to_uppercase()) { self.lookup(&word) } else { None } {
                    let args = self.args()?;
                    let v = self.invoke(&l, &args)?;
                    return self.maybe_invoke(v);
                }
                self.enter()?;
                let v = self.call(&word.to_uppercase());
                self.nest -= 1;
                let place = self.place.take();
                let v = v?;
                self.last_ref = place.map(|a| (a, start, self.i));
                self.last_union = None;
                return self.maybe_invoke(v);
            }
            if self.s.get(self.i) == Some(&':') && !self.function_at(self.i + 1) {
                let save = self.i;
                self.i += 1;
                // Jan:Dec!B4 is a cell on each sheet from Jan to Dec.
                let len = self.s[self.i..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.')).count();
                if len > 0 && self.s.get(self.i + len) == Some(&'!') {
                    let last: String = self.s[self.i..self.i + len].iter().collect();
                    self.i += len + 1;
                    return self.sheets_ref(&word, &last);
                }
                let b = self.read_ref_word();
                if !b.is_empty() {
                    let area = Self::area_of(&word, Some(&b), self.sheet)?;
                    self.last_ref = Some((area.clone(), start, self.i));
                    return self.area_val(&area);
                }
                self.i = save;
            }
            let up = word.to_uppercase();
            if up == "TRUE" {
                return Ok(Val::Bool(true));
            }
            if up == "FALSE" {
                return Ok(Val::Bool(false));
            }
            if let Some((r, c)) = parse_ref(&word).filter(|_| !self.sheet.named_like_cell(&word)) {
                let area = Area { sheet: None, r1: r, c1: c, r2: r, c2: c, beyond: (0, 0) };
                if self.s.get(self.i) == Some(&'#') {
                    // A1# is the whole array that A1's formula spilled.
                    self.i += 1;
                    return Ok(self.spill_ref(self.sheet, area, start));
                }
                self.last_ref = Some((area.clone(), start, self.i));
                return self.area_val(&area);
            }
            return match self.lookup(&word) {
                Some(v) => Ok(v),
                // An eta-reduced aggregate (GROUPBY(..., SUM), PIVOTBY(..., AVERAGE)) is a one-argument LAMBDA.
                None if ETA.contains(&up.as_str()) => Ok(Val::Lambda(std::sync::Arc::new(Lambda {
                    params: if up == "PERCENTOF" { vec!["_x".into(), "_y".into()] } else { vec!["_x".into()] },
                    body: if up == "PERCENTOF" { "PERCENTOF(_x,_y)".into() } else { format!("{up}(_x)") },
                    vars: Vec::new(),
                }))),
                None => match self.table_area(&word, &Default::default()) {
                    // The name of a table alone is its data.
                    Some(a) => {
                        let area = a?;
                        self.last_ref = Some((area.clone(), start, self.i));
                        self.area_val(&area)
                    }
                    None => err("#NAME?"),
                },
            };
        }
        err("#ERR!")
    }

    /// The area of a reference to a table; None when there is no such table.
    fn table_area(&self, table: &str, spec: &crate::table_formula::Spec) -> Option<R<Area>> {
        let found = crate::sheet_parts::table_cells(self.book.unwrap_or(&[]), self.sheet, (self.row, self.col), table, spec)?;
        Some(found.map_err(str::to_string).map(|(s, a)| {
            let sheet = (!std::ptr::eq(s, self.sheet) && s.name != self.sheet.name).then(|| s.name.clone());
            Area { sheet, r1: a[0], c1: a[1], r2: a[2], c2: a[3], beyond: (0, 0) }
        }))
    }

    /// A reference to an Excel table, from the bracket after its name: Sales[Amount], or [@Amount] in the table itself.
    fn table_ref(&mut self, table: &str, start: usize) -> R<Val> {
        let Some(end) = crate::table_formula::close(&self.s, self.i) else { return err("#ERR!") };
        // [1]Sheet1!A1 is a cell of another workbook.
        if table.is_empty() && self.s.get(end).is_some_and(|c| c.is_alphanumeric()) {
            return err("#ERR!");
        }
        let Some(spec) = crate::table_formula::Spec::read(&self.s[self.i + 1..end - 1]) else { return err("#ERR!") };
        self.i = end;
        let area = self.table_area(table, &spec).unwrap_or_else(|| err(if table.is_empty() { "#ERR!" } else { "#REF!" }))?;
        self.last_ref = Some((area.clone(), start, self.i));
        self.area_val(&area)
    }

    /// The value of a LET name, a LAMBDA parameter or a workbook name (any case); None when there is none.
    fn lookup(&mut self, word: &str) -> Option<Val> {
        if let Some((_, v)) = self.vars.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(word)) {
            return Some(v.clone());
        }
        let text = self.sheet.name_for(word, self.row, self.col)?;
        if self.enter().is_err() {
            return Some(Val::Err("#ERR!".into()));
        }
        let mut p = Parser::at(text.strip_prefix('=').unwrap_or(&text), self.sheet, self.book, self.row, self.col);
        p.nest = self.nest;
        p.still = self.still;
        let v = p.cmp_all();
        self.nest -= 1;
        // A name that is one reference keeps its place for ROW(), OFFSET()...
        if let (Ok(_), Some((a, 0, end))) = (&v, &p.last_ref) {
            if *end == p.s.len() {
                self.last_ref = Some((a.clone(), usize::MAX, usize::MAX));
            }
        }
        Some(v.unwrap_or_else(Val::Err))
    }

    /// The whole text as one expression (for names and LAMBDA bodies).
    fn cmp_all(&mut self) -> R<Val> {
        let v = self.cmp()?;
        self.ws();
        if self.i < self.s.len() {
            return err("#ERR!");
        }
        Ok(v)
    }

    /// LAMBDA(x, x*2)(5): a value followed by "(" is called when it is a LAMBDA.
    fn maybe_invoke(&mut self, v: Val) -> R<Val> {
        let mut v = v;
        while let Val::Lambda(l) = &v {
            if self.peek(&["("]).is_none() {
                break;
            }
            self.i += 1;
            let l = l.clone();
            let args = self.args()?;
            v = self.invoke(&l, &args)?;
        }
        Ok(v)
    }

    /// Calls a LAMBDA with `args` (missing ones are Blank, extra ones are #VALUE!).
    pub(crate) fn invoke(&self, l: &Lambda, args: &[Val]) -> R<Val> {
        if args.len() > l.params.len() {
            return err("#VALUE!");
        }
        let depth = CALLS.with(|c| c.get());
        if depth >= 200 || crate::stack::deep() {
            return err("#NUM!");
        }
        CALLS.with(|c| c.set(depth + 1));
        let mut p = Parser::at(&l.body, self.sheet, self.book, self.row, self.col);
        p.vars = l.vars.clone();
        for (k, name) in l.params.iter().enumerate() {
            p.vars.push((name.clone(), args.get(k).cloned().unwrap_or(Val::Blank)));
        }
        let out = p.cmp_all();
        CALLS.with(|c| c.set(depth));
        out
    }

    /// After an error inside an argument, moves to the end of that argument (the next top-level "," / ";" / ")") from its `start`.
    fn skip_arg(&mut self, start: usize) {
        self.i = start;
        let mut depth = 0;
        while self.i < self.s.len() {
            let ch = self.s[self.i];
            if ch == '"' {
                match self.s[self.i + 1..].iter().position(|&c| c == '"') {
                    Some(rel) => self.i += rel + 2,
                    None => self.i = self.s.len(),
                }
                continue;
            }
            // The name of a sheet ('a, b'!A1) and a part of a table (Sales[[#All],[a, b]]) can have the same signs.
            if ch == '\'' {
                self.i += 1;
                self.i += self.s[self.i..].iter().position(|c| *c == '\'').map_or(self.s.len() - self.i, |n| n + 1);
                continue;
            }
            if ch == '[' {
                if let Some(end) = crate::table_formula::close(&self.s, self.i) {
                    self.i = end;
                    continue;
                }
            }
            if ch == '(' || ch == '{' {
                depth += 1;
            } else if ch == ')' || ch == '}' {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            } else if (ch == ',' || ch == ';') && depth == 0 {
                return;
            }
            self.i += 1;
        }
    }

    /// Reads a name for LET / LAMBDA ("x", "_total").
    fn ident(&mut self) -> R<String> {
        self.ws();
        let st = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_alphanumeric() || matches!(self.s[self.i], '_' | '.')) {
            self.i += 1;
        }
        let w: String = self.s[st..self.i].iter().collect();
        if w.is_empty() || !w.chars().next().is_some_and(char::is_alphabetic) && !w.starts_with('_') {
            return err("#ERR!");
        }
        Ok(w)
    }

    /// Expects "," or ";" (true) or ")" (false).
    fn sep(&mut self) -> R<bool> {
        match self.peek(&[",", ";", ")"]) {
            Some(")") => { self.i += 1; Ok(false) }
            Some(_) => { self.i += 1; Ok(true) }
            None => err("#ERR!"),
        }
    }

    /// LET(name1, value1, [name2, value2, ...], result).
    fn let_call(&mut self) -> R<Val> {
        let base = self.vars.len();
        let out = (|| -> R<Val> {
            loop {
                self.ws();
                // The last argument is the result: an expression, not a name followed by ",".
                let save = self.i;
                if let Ok(name) = self.ident() {
                    if self.peek(&[",", ";"]).is_some() {
                        self.i += 1;
                        let start = self.i;
                        let v = match self.cmp() {
                            Ok(v) => v,
                            Err(c) if c == "#ERR!" => return Err(c),
                            Err(c) => { self.skip_arg(start); Val::Err(c) }
                        };
                        self.vars.push((name, v));
                        if !self.sep()? {
                            return err("#ERR!");
                        }
                        continue;
                    }
                }
                self.i = save;
                let v = self.cmp();
                if self.sep()? {
                    return err("#ERR!");
                }
                return v;
            }
        })();
        self.vars.truncate(base);
        out
    }

    /// LAMBDA(param1, ..., body): the body is kept as text and evaluated when the LAMBDA is called.
    fn lambda_call(&mut self) -> R<Val> {
        let mut params = Vec::new();
        loop {
            self.ws();
            let save = self.i;
            if let Ok(name) = self.ident() {
                if self.peek(&[",", ";"]).is_some() {
                    self.i += 1;
                    params.push(name);
                    continue;
                }
            }
            self.i = save;
            let start = self.i;
            self.skip_arg(start);
            let body: String = self.s[start..self.i].iter().collect();
            if self.sep()? {
                return err("#ERR!");
            }
            if body.trim().is_empty() {
                return err("#ERR!");
            }
            return Ok(Val::Lambda(std::sync::Arc::new(Lambda { params, body, vars: self.vars.clone() })));
        }
    }

    /// The arguments of a call, after its "(", up to and with its ")".
    fn args(&mut self) -> R<Vec<Val>> {
        Ok(self.args_refs("")?.into_iter().map(|a| a.0).collect())
    }

    /// References joined with commas, from the first comma to the ")": all their cells below each other.
    fn union(&mut self, first: Area, v: Val) -> R<Val> {
        let mut areas = vec![first];
        let mut cells = Vec::new();
        let mut add = |v: Val| match v {
            Val::Grid(g) => cells.extend(g.cells.iter().cloned()),
            Val::Blank => cells.push(None),
            v => cells.push(Some(v)),
        };
        add(v);
        loop {
            match self.peek(&[",", ";", "~", ")"]) {
                Some(")") => {
                    self.i += 1;
                    break;
                }
                Some(_) => self.i += 1,
                None => return err("#ERR!"),
            }
            self.ws();
            let from = self.i;
            let v = self.prim()?;
            // A list of other values is no value.
            let Some(a) = self.area_read(from) else { return err("#ERR!") };
            areas.push(a);
            add(v);
        }
        self.last_ref = None;
        self.last_union = Some((areas, self.i));
        Ok(Val::Grid(Grid { rows: cells.len(), cols: 1, cells: cells.into() }))
    }

    /// The arguments of a call with, for each one that is a plain reference, its area, and for joined references all of theirs.
    #[allow(clippy::type_complexity)]
    fn args_refs(&mut self, name: &str) -> R<Vec<(Val, Option<Area>, Option<Vec<Area>>)>> {
        let mut args = Vec::new();
        self.ws();
        if self.peek(&[")"]).is_some() {
            self.i += 1;
            return Ok(args);
        }
        loop {
            // An error in one argument is that argument's value (IF / IFERROR / ISERROR can use it); a syntax error stays fatal.
            self.ws();
            let start = self.i;
            if matches!(self.s.get(self.i), Some(',' | ';' | ')')) {
                // An empty argument (=IF(A1,,2)) is Blank.
                args.push((Val::Blank, None, None));
            } else if unused(name, &args) {
                // Only the part that counts is calculated: the other one can go round in a circle, or be long.
                self.skip_arg(start);
                args.push((Val::Blank, None, None));
            } else {
                self.last_ref = None;
                self.last_union = None;
                // Inside a function the cells count again, and so it is with a sum of references: only a plain reference is a place.
                let still = args.is_empty() && place_only(name) && self.plain_arg();
                let outer = std::mem::replace(&mut self.still, still);
                let v = self.cmp();
                self.still = outer;
                let v = match v {
                    Ok(v) => v,
                    Err(c) if c == "#ERR!" => return Err(c),
                    Err(c) => {
                        self.skip_arg(start);
                        Val::Err(c)
                    }
                };
                // Spaces after a reference do not belong to it.
                let mut end = self.i;
                while end > start && self.s[end - 1].is_whitespace() {
                    end -= 1;
                }
                self.ws();
                let area = match &self.last_ref {
                    Some((a, s, e)) if (*s == start && *e == end) || (*s == usize::MAX && self.arg_is_word(start, end)) => Some(a.clone()),
                    _ => None,
                };
                let union = self.last_union.take().filter(|u| u.1 == end).map(|u| u.0);
                args.push((v, area, union));
            }
            let Some(op) = self.peek(&[",", ";", ")"]) else { return err("#ERR!") };
            self.i += 1;
            if op == ")" {
                break;
            }
        }
        Ok(args)
    }

    /// Whether the argument that starts here is one reference: words, "Sheet!", "$" and ":" alone.
    fn plain_arg(&self) -> bool {
        let mut quoted = false;
        let mut len = 0;
        for c in &self.s[self.i..] {
            match c {
                '\'' => quoted = !quoted,
                _ if quoted => {}
                ',' | ';' | ')' => break,
                ' ' if len == 0 => {}
                ':' | '!' | '$' | '_' | '.' => {}
                c if c.is_alphanumeric() => {}
                _ => return false,
            }
            len += 1;
        }
        let word: String = self.s[self.i..self.i + len].iter().collect();
        match word.rsplit_once('!') {
            // Jan:Dec!B4 is a cell on each sheet from Jan to Dec, and no place.
            Some((sheet, _)) => !sheet.contains(':'),
            None if word.contains(':') || parse_ref(&word).is_some() && !self.sheet.named_like_cell(&word) => true,
            // The name of a list or of a calculation has a value, and no place.
            None => {
                !self.vars.iter().any(|(n, _)| n.eq_ignore_ascii_case(&word))
                    && self.sheet.name_for(&word, self.row, self.col).is_some_and(|t| {
                        let t = t.strip_prefix('=').unwrap_or(&t);
                        (t.contains('!') || t.contains(':')) && Parser::at(t, self.sheet, self.book, self.row, self.col).plain_arg()
                    })
            }
        }
    }

    /// Whether the text from `a` to `b` is one word (a name).
    fn arg_is_word(&self, a: usize, b: usize) -> bool {
        b > a && self.s[a..b].iter().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
    }

    fn call(&mut self, name: &str) -> R<Val> {
        match name {
            "LET" => return self.let_call(),
            "LAMBDA" => return self.lambda_call(),
            "TRUE" | "FALSE" if self.peek(&[")"]).is_some() => {
                self.i += 1;
                return Ok(Val::Bool(name == "TRUE"));
            }
            _ => {}
        }
        // An empty argument list "()" stays empty; "SUM( )" too.
        let save = self.i;
        let list = match self.args_refs(name) {
            Ok(l) => l,
            Err(e) => {
                self.i = save;
                return Err(e);
            }
        };
        let (mut args, mut refs, mut unions) = (Vec::with_capacity(list.len()), Vec::with_capacity(list.len()), Vec::new());
        for (k, (v, area, union)) in list.into_iter().enumerate() {
            args.push(v);
            refs.push(area);
            unions.extend(union.map(|u| (k, u)));
        }
        self.place.take();
        // A function of the macros in the file. Those of the engine come first.
        if !crate::funcs::known(name) {
            let own = self.sheet.functions.as_ref().or_else(|| self.book?.iter().find_map(|s| s.functions.as_ref()));
            if let Some(v) = own.and_then(|f| f.call(name, &args, &refs, (self.sheet, self.row, self.col), self.book)) {
                return v;
            }
        }
        let cx = crate::funcs::Ctx { p: self, refs: &refs, unions: &unions };
        let v = crate::funcs::call(name, &args, &cx)?;
        // The value of IF(yes, A1:A9, B1:B9) is a reference too. Of the values only the one that counts was read (see `unused`).
        let first: Option<usize> = match name {
            "IF" | "IFS" => Some(1),
            "SWITCH" => Some(2),
            _ => None,
        };
        if let Some(first) = first.filter(|_| !matches!(args.first(), Some(Val::Grid(_) | Val::Err(_)))) {
            let step = if name == "IF" { 1 } else { 2 };
            let last = if name == "SWITCH" && args.len() % 2 == 0 { Some(args.len() - 1) } else { None };
            let mut places = (first..args.len()).step_by(step).chain(last).filter_map(|k| refs[k].as_ref());
            if let (Some(a), None) = (places.next(), places.next()) {
                cx.gives(a.clone());
            }
        }
        Ok(v)
    }
}
