//! The objects of Excel for a macro: the state of the workbook, and how a macro names cells. `excel_book` has the members of the
//! workbook and its sheets, `excel_range` those of a range, `excel_look` those of fonts, borders and rules.

use super::excel_names::XL;
use super::excel_range::{Search, Sorter};
use super::run::{Args, Host, Machine, Obj, Thing};
use super::value::*;
use crate::cell_look::{self, More};
use crate::edit::sheet::{Clip, Range, SheetEdit};
use crate::sheet_grid::{COLS, ROWS};
use crate::{numfmt, refs, CellFmt, Sheet};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The workbook that a macro works on.
pub(super) struct State {
    pub ed: RefCell<Work>,
    /// A number for each sheet, in the order of the sheets: it stays when the sheet moves or gets another name.
    pub ids: RefCell<Vec<u32>>,
    pub next: Cell<u32>,
    /// A cell changed since the last look at a value.
    pub changed: Cell<bool>,
    /// The macro changed something in the workbook.
    pub touched: Cell<bool>,
    /// What was copied, from where, and whether it was cut.
    pub clip: RefCell<Option<(Clip, Cells, bool)>>,
    pub name: String,
    /// The module of the workbook: "ThisWorkbook", or its name in another language.
    pub module: String,
    /// The settings that have no effect here, as the macro left them.
    pub settings: RefCell<Vec<(String, Value)>>,
    /// The last Find, for FindNext.
    pub found: RefCell<Option<Search>>,
    /// What each `Worksheet.Sort` holds.
    pub sorts: RefCell<Vec<Sorter>>,
    /// The macro asked to save the workbook.
    pub save: Cell<bool>,
    pub alerts: Cell<bool>,
    /// The 56 colours that a macro can name by a number.
    pub colors: RefCell<Vec<u32>>,
    /// Where the window is split, when nothing is frozen.
    pub split: Cell<(u32, u32)>,
    /// The cells that came in or went away, in order: ranges that a macro holds move with them.
    pub moves: RefCell<Vec<Move>>,
    /// The selection when it has several blocks. The sheet itself keeps the first one.
    pub picked: RefCell<Option<Cells>>,
    /// The number formats that LibreOffice's macros made, by their number.
    pub codes: RefCell<Vec<String>>,
    /// A function of a cell works: the values of the cells that it got, and that it cannot change cells.
    pub given: RefCell<std::collections::HashMap<(u32, u32, u32), crate::Value>>,
    pub reads: Cell<bool>,
    pub caller: Cell<Option<(u32, u32, u32)>>,
    /// The button or the shape that started the macro.
    pub button: RefCell<Option<String>>,
    pub volatile: Cell<bool>,
    /// Whether the macros have procedures for events of cells and sheets.
    pub listens: Cell<Option<bool>>,
}

pub(super) struct Work(pub SheetEdit);

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("State")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum By {
    Cells,
    Rows,
    Cols,
}

/// Cells of one sheet.
#[derive(Clone, Debug)]
pub(super) struct Cells {
    pub sheet: u32,
    pub areas: Rc<[Range]>,
    pub by: By,
}

#[derive(Clone, Debug)]
pub(super) enum What {
    App,
    Books,
    Book,
    Sheets,
    Sheet(u32),
    Cells(Cells),
    Areas(Cells),
    Font(Cells),
    Interior(Cells),
    Borders(Cells),
    /// One side: 7 left, 8 top, 9 bottom, 10 right, 11 and 12 inside, 5 and 6 across.
    Border(Cells, i32),
    Function,
    /// The names of the workbook, or those of one sheet.
    Names(Option<u32>),
    Name(Option<u32>, String),
    Tab(u32),
    Note(Cells),
    Validation(Cells),
    Conditions(Cells),
    Links(u32),
    /// `Worksheet.Sort`; true: its `SortFields`.
    Sorter(u32, bool),
    Window,
    /// How a sheet is printed.
    Page(u32),
    /// The rows (true) or the columns that start a new page, and one of them.
    Breaks(u32, bool),
    Break(u32, bool, u32),
    Shapes(u32, &'static str),
    /// A thing whose settings are kept for the macro and have no effect.
    Quiet(&'static str),
}

/// Cells that came in (or went away) at a place of a sheet, and pushed the others down or to the right.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    pub sheet: u32,
    pub g: Range,
    pub insert: bool,
    pub down: bool,
}

impl Move {
    /// Where a range is afterwards. None: all its cells went away.
    fn of(&self, r: Range) -> Option<Range> {
        let g = self.g;
        let inside = if self.down { r.c1 >= g.c1 && r.c2 <= g.c2 } else { r.r1 >= g.r1 && r.r2 <= g.r2 };
        let (a, b, x, y, max) = if self.down { (g.r1, g.r2, r.r1, r.r2, ROWS - 1) } else { (g.c1, g.c2, r.c1, r.c2, COLS - 1) };
        if !inside || y < a || (x, y) == (0, max) {
            return Some(r);
        }
        let n = b - a + 1;
        let (x, y) = if self.insert {
            (if x >= a { x + n } else { x }, (y + n).min(max))
        } else {
            let end = if y > b { y - n + 1 } else { a };
            (if x > b { x - n } else { x.min(a) }, end.checked_sub(1)?)
        };
        (x <= y).then(|| if self.down { Range { r1: x, r2: y, ..r } } else { Range { c1: x, c2: y, ..r } })
    }
}

impl What {
    fn held(&mut self) -> Option<&mut Cells> {
        match self {
            What::Cells(c) | What::Areas(c) | What::Font(c) | What::Interior(c) | What::Borders(c) | What::Border(c, _) | What::Note(c) | What::Validation(c) | What::Conditions(c) => Some(c),
            _ => None,
        }
    }
}

/// One object.
#[derive(Clone, Debug)]
pub(super) struct Item {
    pub st: Rc<State>,
    pub what: What,
    /// How many of the moves are in `now`, and the cells after them. `NEW`: nobody used the object yet, as the next cells
    /// of a loop, which start where they are when their turn comes.
    pub at: Cell<usize>,
    pub now: RefCell<Option<What>>,
}

const NEW: usize = usize::MAX;

impl Item {
    pub fn new(st: &Rc<State>, what: What) -> Item {
        let at = Cell::new(st.moves.borrow().len());
        Item { st: st.clone(), what, at, now: RefCell::new(None) }
    }

    /// What the object is now, after all rows and cells that came in or went away.
    pub fn now(&self) -> What {
        let l = self.st.moves.borrow();
        if self.at.get() == NEW {
            self.at.set(l.len());
        }
        let mut now = self.now.borrow_mut();
        if let Some(new) = l.get(self.at.get()..).filter(|n| !n.is_empty()) {
            let mut w = now.take().unwrap_or_else(|| self.what.clone());
            if let Some(c) = w.held() {
                for m in new.iter().filter(|m| m.sheet == c.sheet) {
                    if c.areas.iter().any(|g| m.of(*g) != Some(*g)) {
                        c.areas = c.areas.iter().filter_map(|g| m.of(*g)).collect();
                    }
                }
            }
            *now = Some(w);
            self.at.set(l.len());
        }
        now.as_ref().unwrap_or(&self.what).clone()
    }

    /// As `now`, with an error when the cells do not exist any more.
    fn alive(&self) -> Res<What> {
        let mut w = self.now();
        if w.held().is_some_and(|c| c.areas.is_empty()) { fault(424) } else { Ok(w) }
    }
}

/// The program that the macros see.
pub(super) struct Excel(pub Rc<State>);

pub(super) fn thing(st: &Rc<State>, what: What) -> Value {
    Value::Object(Obj::Thing(Rc::new(Item::new(st, what))))
}

pub(super) fn fail<T>(text: impl Into<String>) -> Res<T> {
    fault_with(1004, text)
}

fn what_of(v: &Value) -> Option<What> {
    let Value::Object(Obj::Thing(t)) = v else { return None };
    Some(t.any().downcast_ref::<Item>()?.now())
}

/// The cells that a value is.
pub(super) fn cells_of(v: &Value) -> Option<Cells> {
    match what_of(v)? {
        What::Cells(c) if !c.areas.is_empty() => Some(c),
        _ => None,
    }
}

pub(super) fn need_cells(v: &Value) -> Res<Cells> {
    cells_of(v).ok_or(Fault { number: 13, text: error_text(13).into() })
}

pub(super) fn sheet_of(v: &Value) -> Option<u32> {
    match what_of(v)? {
        What::Sheet(c) => Some(c),
        _ => None,
    }
}

pub(super) fn error_number(e: &str) -> i32 {
    match e {
        "#NULL!" => 2000,
        "#DIV/0!" => 2007,
        "#REF!" => 2023,
        "#NAME?" => 2029,
        "#NUM!" => 2036,
        "#N/A" => 2042,
        _ => 2015,
    }
}

pub(super) fn error_name(n: i32) -> &'static str {
    match n {
        2000 => "#NULL!",
        2007 => "#DIV/0!",
        2023 => "#REF!",
        2029 => "#NAME?",
        2036 => "#NUM!",
        2042 => "#N/A",
        _ => "#VALUE!",
    }
}

impl State {
    pub fn new(ed: SheetEdit, name: &str, documents: &[String]) -> Rc<State> {
        let n = ed.wb.book.sheets.len() as u32;
        let module = documents.iter().find(|d| !ed.wb.book.sheets.iter().any(|s| s.code_name.eq_ignore_ascii_case(d))).cloned();
        Rc::new(State {
            ed: RefCell::new(Work(ed)),
            ids: RefCell::new((0..n).collect()),
            next: Cell::new(n),
            changed: Cell::new(true),
            touched: Cell::new(false),
            clip: RefCell::default(),
            name: name.into(),
            module: module.unwrap_or_else(|| "ThisWorkbook".into()),
            settings: RefCell::default(),
            found: RefCell::default(),
            sorts: RefCell::default(),
            save: Cell::new(false),
            alerts: Cell::new(true),
            colors: RefCell::new(crate::xls_look::PALETTE[8..].to_vec()),
            split: Cell::default(),
            moves: RefCell::default(),
            picked: RefCell::default(),
            codes: RefCell::default(),
            given: RefCell::default(),
            reads: Cell::new(false),
            caller: Cell::new(None),
            button: RefCell::default(),
            volatile: Cell::new(false),
            listens: Cell::default(),
        })
    }

    pub fn index(&self, id: u32) -> Res<usize> {
        self.ids.borrow().iter().position(|i| *i == id).ok_or(Fault { number: 424, text: "The sheet is not there any more".into() })
    }

    pub fn active(&self) -> u32 {
        let i = self.ed.borrow().0.wb.current;
        self.ids.borrow().get(i).copied().unwrap_or(0)
    }

    /// Reads a sheet.
    pub fn sheet<T>(&self, id: u32, f: impl FnOnce(&Sheet) -> T) -> Res<T> {
        let i = self.index(id)?;
        let ed = self.ed.borrow();
        ed.0.wb.book.sheets.get(i).map(f).ok_or(Fault { number: 9, text: error_text(9).into() })
    }

    pub fn touch(&self) {
        self.changed.set(true);
        self.touched.set(true);
    }

    /// Changes a sheet.
    pub fn change<T>(&self, id: u32, f: impl FnOnce(&mut Sheet) -> T) -> Res<T> {
        let i = self.index(id)?;
        if self.reads.get() {
            return fail("A function in a cell cannot change the sheet");
        }
        self.touch();
        let mut ed = self.ed.borrow_mut();
        ed.0.wb.book.sheets.get_mut(i).map(f).ok_or(Fault { number: 9, text: error_text(9).into() })
    }

    /// Lets the editor work on a selection of a sheet; the selection of the person stays.
    pub fn on<T>(&self, id: u32, g: Range, f: impl FnOnce(&mut SheetEdit) -> T) -> Res<T> {
        let i = self.index(id)?;
        self.fresh();
        self.touch();
        let mut ed = self.ed.borrow_mut();
        let ed = &mut ed.0;
        let old = (ed.wb.current, ed.active, ed.corner);
        ed.wb.current = i;
        (ed.active, ed.corner) = ((g.r1, g.c1), (g.r2, g.c2));
        let out = f(ed);
        (ed.wb.current, ed.active, ed.corner) = old;
        Ok(out)
    }

    /// Forgets values that a change made old.
    pub fn fresh(&self) {
        if self.changed.replace(false) {
            self.ed.borrow().0.wb.book.changed();
        }
    }

    pub fn raw_value(&self, id: u32, r: u32, c: u32) -> Res<crate::Value> {
        if let Some(v) = self.given.borrow().get(&(id, r, c)) {
            return Ok(v.clone());
        }
        let i = self.index(id)?;
        // A cell with a plain value does not change when other cells do.
        let plain = self.sheet(id, |s| {
            let t = s.raw(r, c);
            !t.is_empty() && !t.starts_with('=')
        })?;
        if !plain {
            self.fresh();
        }
        Ok(self.ed.borrow().0.wb.book.value(i, r, c))
    }

    /// The value of a cell; `plain`: a date is only a number, as Value2 gives it.
    pub fn value(&self, id: u32, r: u32, c: u32, plain: bool) -> Res<Value> {
        Ok(match self.raw_value(id, r, c)? {
            crate::Value::Number(n) => {
                let empty = n == 0.0 && self.sheet(id, |s| s.raw(r, c).is_empty())?;
                if empty && self.sheet(id, |s| s.array_start(r, c).is_none())? {
                    return Ok(Value::Empty);
                }
                if !plain {
                    let kind = self.sheet(id, |s| kind_at(s, r, c))?;
                    if kind == 1 {
                        // Excel counts a day that never was: 1 is 1 January 1900.
                        return Ok(Value::Date(if (1.0..60.0).contains(&n) { n + 1.0 } else { n }));
                    }
                    if kind == 2 && n.abs() < 9e14 {
                        return Ok(Value::Currency((n * 10_000.0).round() as i64));
                    }
                }
                Value::Double(n)
            }
            crate::Value::Text(t) => {
                if t.is_empty() && self.sheet(id, |s| s.raw(r, c).is_empty())? { Value::Empty } else { Value::text(t) }
            }
            crate::Value::Bool(b) => Value::Bool(b),
            crate::Value::Error(e) => Value::Error(error_number(&e)),
        })
    }

    pub fn put_raw(&self, id: u32, r: u32, c: u32, raw: &str, look: Option<(u8, Option<String>)>) -> Res<()> {
        self.change(id, |s| {
            s.set(r, c, raw);
            if let Some((num, code)) = look {
                let mut f = s.fmt_of(r, c);
                if f.num == 0 {
                    f.num = num;
                    set_format(s, r, c, f, code);
                }
            }
        })
    }

    /// Puts a value in a cell. A text works as if a person typed it.
    pub fn put(&self, id: u32, r: u32, c: u32, v: &Value) -> Res<()> {
        let number = |n: f64| format!("{}", n + 0.0);
        let (raw, look) = match v {
            Value::Empty | Value::Missing | Value::Null => (String::new(), None),
            Value::Bool(b) => (if *b { "TRUE" } else { "FALSE" }.into(), None),
            Value::Date(d) => {
                let code = match (d.trunc() != 0.0, d.fract() != 0.0) {
                    (true, true) => "dd/mm/yyyy hh:mm",
                    (false, true) => "hh:mm:ss",
                    _ => "dd/mm/yyyy",
                };
                let k = (1..=15u8).find(|k| numfmt::code_text(*k) == Some(code)).unwrap_or(16);
                (number(if (2.0..61.0).contains(d) { d - 1.0 } else { *d }), Some((k, (k == 16).then(|| code.to_string()))))
            }
            Value::Error(n) => (error_name(*n).into(), None),
            Value::Text(t) => {
                if self.sheet(id, |s| s.fmt_of(r, c).num == 12)? && !t.starts_with('=') { (crate::sheet::text_raw(t).into_owned(), None) } else { crate::typed::entry(t) }
            }
            Value::Object(_) | Value::Nothing | Value::Array(_) | Value::Fields(_) => return fault(13),
            v => {
                let n = v.to_f64()?;
                if !n.is_finite() {
                    return fault(6);
                }
                (number(n), None)
            }
        };
        self.put_raw(id, r, c, &raw, look)
    }

    /// The text that a cell shows.
    pub fn shown(&self, id: u32, r: u32, c: u32) -> Res<String> {
        self.fresh();
        let i = self.index(id)?;
        let ed = self.ed.borrow();
        let all = &ed.0.wb.book.sheets;
        Ok(all[i].shown_in(r, c, all))
    }

    pub fn name_text(&self, name: &str) -> Option<String> {
        let own = self.sheet(self.active(), |s| s.own_names.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.1.clone())).ok().flatten();
        own.or_else(|| self.ed.borrow().0.wb.book.names().iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.1.clone()))
    }

    pub fn sheet_named(&self, name: &str) -> Option<u32> {
        let ed = self.ed.borrow();
        let i = ed.0.wb.book.sheets.iter().position(|s| s.name.to_lowercase() == name.to_lowercase())?;
        self.ids.borrow().get(i).copied()
    }

    /// The sheet that the macros know by this name.
    pub fn coded(&self, name: &str) -> Option<u32> {
        let ed = self.ed.borrow();
        let i = ed.0.wb.book.sheets.iter().position(|s| !s.code_name.is_empty() && s.code_name.to_lowercase() == name.to_lowercase())?;
        self.ids.borrow().get(i).copied()
    }

    /// "Sheet1!" as a formula has it.
    pub fn prefix(&self, id: u32) -> Res<String> {
        self.sheet(id, |s| refs::sheet_ref_name(&s.name) + "!")
    }

    /// The cells that a text names: "A1:B2", "A:A", "Sheet1!A1", "A1,C3", "A1:B2 B1:C5", or a name.
    pub fn parse(&self, id: u32, text: &str) -> Res<Cells> {
        self.parse_to(id, text, 0)
    }

    fn parse_to(&self, id: u32, text: &str, deep: u8) -> Res<Cells> {
        let bad = || Fault { number: 1004, text: format!("\"{text}\" names no cells") };
        if deep > 8 {
            return Err(bad());
        }
        let mut sheet = id;
        let mut areas = Vec::new();
        for part in split_commas(text) {
            // " A2 : B4 " has no two ranges.
            let mut part = part.trim().trim_start_matches('=').to_string();
            for (a, b) in [(" :", ":"), (": ", ":"), ("! ", "!")] {
                while part.contains(a) {
                    part = part.replace(a, b);
                }
            }
            let part = part.as_str();
            let (of, rest) = match part.rfind('!') {
                Some(i) => {
                    let n = part[..i].trim_matches('\'').replace("''", "'");
                    let n = n.rsplit(']').next().unwrap_or(&n).to_string();
                    (Some(self.sheet_named(&n).ok_or_else(bad)?), &part[i + 1..])
                }
                None => (None, part),
            };
            sheet = of.unwrap_or(sheet);
            // Two ranges with a space between them: the cells that are in both.
            let mut both: Option<Range> = None;
            let mut rest_of_name = Vec::new();
            for one in rest.split(' ').filter(|p| !p.is_empty()) {
                let g = match range_of(one) {
                    Some(g) => g,
                    None => {
                        let t = self.name_text(one).ok_or_else(bad)?;
                        let c = self.parse_to(sheet, &t, deep + 1)?;
                        sheet = c.sheet;
                        rest_of_name.extend(c.areas.iter().skip(1).copied());
                        c.first()
                    }
                };
                both = Some(match both {
                    None => g,
                    Some(b) => cross(b, g).ok_or_else(bad)?,
                });
            }
            areas.push(both.ok_or_else(bad)?);
            areas.append(&mut rest_of_name);
        }
        Ok(Cells { sheet, areas: areas.into(), by: By::Cells })
    }

    pub fn selection(&self) -> Cells {
        let g = self.ed.borrow().0.range();
        let id = self.active();
        let all = self.picked.borrow().clone().filter(|c| c.sheet == id && c.first() == g);
        all.unwrap_or_else(|| Cells::one(id, g))
    }

    pub fn select(&self, c: &Cells) {
        let g = c.first();
        self.ed.borrow_mut().0.select((g.r1, g.c1), (g.r2, g.c2));
        *self.picked.borrow_mut() = (c.areas.len() > 1).then(|| c.clone());
    }

    /// Calculates a formula at a cell.
    pub fn calc(&self, id: u32, f: &str, r: u32, c: u32) -> Res<crate::Value> {
        self.fresh();
        let i = self.index(id)?;
        let ed = self.ed.borrow();
        let all = &ed.0.wb.book.sheets;
        Ok(all[i].calc(f, r, c, Some(all)))
    }

    /// The block with all used cells.
    pub fn used(&self, id: u32) -> Res<Range> {
        self.sheet(id, |s| {
            let all = s.used_cells();
            let (Some(a), Some(b)) = (all.keys().next(), all.keys().next_back()) else { return Range::cell(0, 0) };
            let l = all.values().filter_map(|v| v.first()).min().copied().unwrap_or(0);
            let r = all.values().filter_map(|v| v.last()).max().copied().unwrap_or(0);
            Range { r1: *a, c1: l, r2: *b, c2: r }
        })
    }

    /// A protected sheet refuses changes of its locked cells.
    pub fn guard(&self, c: &Cells) -> Res<()> {
        if !self.sheet(c.sheet, |s| s.protected)? {
            return Ok(());
        }
        let i = self.index(c.sheet)?;
        let mut ed = self.ed.borrow_mut();
        let old = std::mem::replace(&mut ed.0.wb.current, i);
        let locked = c.areas.iter().any(|g| ed.0.locked(*g));
        ed.0.wb.current = old;
        if locked { fail("The cell is on a protected sheet. The macro must remove the protection first") } else { Ok(()) }
    }
}

/// Changes the format of a cell.
pub(super) fn set_format(s: &mut Sheet, r: u32, c: u32, f: CellFmt, code: Option<String>) {
    match code.filter(|_| f.num == 16) {
        Some(t) => s.num_fmt_text.insert((r, c), t),
        None => s.num_fmt_text.remove(&(r, c)),
    };
    s.set_fmt(r, c, f);
}

/// Ranges that make one block together become one; a range inside another goes.
pub(super) fn tidy(mut l: Vec<Range>) -> Vec<Range> {
    let joined = |a: Range, b: Range| -> Option<Range> {
        let all = Range { r1: a.r1.min(b.r1), c1: a.c1.min(b.c1), r2: a.r2.max(b.r2), c2: a.c2.max(b.c2) };
        let rows = a.c1 == b.c1 && a.c2 == b.c2 && a.r1 <= b.r2 + 1 && b.r1 <= a.r2 + 1;
        let cols = a.r1 == b.r1 && a.r2 == b.r2 && a.c1 <= b.c2 + 1 && b.c1 <= a.c2 + 1;
        (rows || cols || all == a || all == b).then_some(all)
    };
    while l.len() < 2000 {
        let n = l.len();
        let hit = (0..n).flat_map(|i| (i + 1..n).map(move |k| (i, k))).find_map(|(i, k)| Some((i, k, joined(l[i], l[k])?)));
        let Some((i, k, g)) = hit else { break };
        l[i] = g;
        l.remove(k);
    }
    l
}

pub(super) fn kind_at(s: &Sheet, r: u32, c: u32) -> u8 {
    match s.fmt_of(r, c).num {
        0 => 0,
        16 => s.num_text(r, c).map_or(0, |t| kind_of(t)),
        k => numfmt::code_text(k).map_or(0, kind_of),
    }
}

/// 1: a date or a time, 2: money.
fn kind_of(code: &str) -> u8 {
    let plain = code.split('"').step_by(2).collect::<String>().to_ascii_lowercase();
    if numfmt::is_date_format(code) || plain.contains("h:mm") || plain.contains("mm:ss") {
        1
    } else if code.contains(['$', '\u{20b9}', '\u{20ac}', '\u{a3}', '\u{a5}']) {
        2
    } else {
        0
    }
}

fn split_commas(t: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = false;
    for c in t.chars() {
        quote ^= c == '\'';
        if c == ',' && !quote {
            out.push(String::new());
        } else if let Some(l) = out.last_mut() {
            l.push(c);
        }
    }
    out
}

/// "A1", "$A$1:B2", "A:C", "3:5".
fn range_of(t: &str) -> Option<Range> {
    let t = t.replace('$', "");
    let (a, b) = t.split_once(':').unwrap_or((&t, &t));
    let one = |s: &str| -> Option<(Option<u32>, Option<u32>)> {
        let k = s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len());
        let (l, n) = s.split_at(k);
        if l.len() > 3 || s.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let c = (!l.is_empty()).then(|| refs::col_index(l));
        let r = if n.is_empty() { None } else { Some(n.parse::<u32>().ok()?.checked_sub(1)?) };
        (c.is_none_or(|c| c < COLS) && r.is_none_or(|r| r < ROWS)).then_some((r, c))
    };
    match (one(a)?, one(b)?) {
        ((Some(r), Some(c)), (Some(s), Some(d))) => Some(Range::of((r, c), (s, d))),
        // A column or a row alone needs the ":".
        ((None, Some(c)), (None, Some(d))) if t.contains(':') => Some(Range { r1: 0, r2: ROWS - 1, c1: c.min(d), c2: c.max(d) }),
        ((Some(r), None), (Some(s), None)) if t.contains(':') => Some(Range { r1: r.min(s), r2: r.max(s), c1: 0, c2: COLS - 1 }),
        _ => None,
    }
}

pub(super) fn cross(a: Range, b: Range) -> Option<Range> {
    let g = Range { r1: a.r1.max(b.r1), c1: a.c1.max(b.c1), r2: a.r2.min(b.r2), c2: a.c2.min(b.c2) };
    (g.r1 <= g.r2 && g.c1 <= g.c2).then_some(g)
}

pub(super) fn rows_of(g: Range) -> u32 {
    g.r2 - g.r1 + 1
}

pub(super) fn cols_of(g: Range) -> u32 {
    g.c2 - g.c1 + 1
}

pub(super) fn count(g: Range) -> u64 {
    u64::from(rows_of(g)) * u64::from(cols_of(g))
}

/// Moves a range; None: it would leave the sheet.
pub(super) fn moved(g: Range, dr: i64, dc: i64) -> Option<Range> {
    let f = |v: u32, d: i64, max: u32| u32::try_from(i64::from(v) + d).ok().filter(|v| *v < max);
    // Whole columns stay whole when they move to the side.
    let (dr, dc) = (if g.whole_cols() { 0 } else { dr }, if g.whole_rows() { 0 } else { dc });
    Some(Range { r1: f(g.r1, dr, ROWS)?, r2: f(g.r2, dr, ROWS)?, c1: f(g.c1, dc, COLS)?, c2: f(g.c2, dc, COLS)? })
}

impl Cells {
    pub fn one(sheet: u32, g: Range) -> Cells {
        Cells { sheet, areas: [g].into(), by: By::Cells }
    }

    /// All cells of a sheet.
    pub fn all(sheet: u32) -> Cells {
        Cells::one(sheet, Range { r1: 0, c1: 0, r2: ROWS - 1, c2: COLS - 1 })
    }

    pub fn first(&self) -> Range {
        self.areas.first().copied().unwrap_or_default()
    }

    pub fn with(&self, areas: Vec<Range>) -> Cells {
        Cells { sheet: self.sheet, areas: areas.into(), by: By::Cells }
    }

    pub fn address(&self, rows: bool, cols: bool) -> String {
        let (r, c) = (if rows { "$" } else { "" }, if cols { "$" } else { "" });
        let cell = |a: u32, b: u32| format!("{c}{}{r}{}", refs::col_name(b), a + 1);
        let one = |g: &Range| {
            if g.whole_rows() {
                format!("{r}{}:{r}{}", g.r1 + 1, g.r2 + 1)
            } else if g.whole_cols() {
                format!("{c}{}:{c}{}", refs::col_name(g.c1), refs::col_name(g.c2))
            } else if g.one() {
                cell(g.r1, g.c1)
            } else {
                format!("{}:{}", cell(g.r1, g.c1), cell(g.r2, g.c2))
            }
        };
        self.areas.iter().map(one).collect::<Vec<_>>().join(",")
    }

    pub fn r1c1(&self) -> String {
        let one = |g: &Range| {
            if g.whole_rows() {
                if g.r1 == g.r2 { format!("R{}", g.r1 + 1) } else { format!("R{}:R{}", g.r1 + 1, g.r2 + 1) }
            } else if g.whole_cols() {
                if g.c1 == g.c2 { format!("C{}", g.c1 + 1) } else { format!("C{}:C{}", g.c1 + 1, g.c2 + 1) }
            } else if g.one() {
                format!("R{}C{}", g.r1 + 1, g.c1 + 1)
            } else {
                format!("R{}C{}:R{}C{}", g.r1 + 1, g.c1 + 1, g.r2 + 1, g.c2 + 1)
            }
        };
        self.areas.iter().map(one).collect::<Vec<_>>().join(",")
    }

    /// The part of the cells where something is, for work that goes over whole columns.
    pub fn worked(&self, st: &State) -> Res<Vec<Range>> {
        if self.areas.iter().all(|g| count(*g) <= 200_000) {
            return Ok(self.areas.to_vec());
        }
        let u = st.used(self.sheet)?;
        Ok(self.areas.iter().filter_map(|g| cross(*g, Range { r1: 0, c1: 0, r2: u.r2, c2: u.c2 })).collect())
    }

    /// Does something for each cell. Whole columns end where the sheet ends.
    pub fn each(&self, st: &State, mut f: impl FnMut(&mut Sheet, u32, u32)) -> Res<()> {
        for g in self.worked(st)? {
            if count(g) > 3_000_000 {
                return fail("The range is too large");
            }
            st.change(self.sheet, |s| (g.r1..=g.r2).for_each(|r| (g.c1..=g.c2).for_each(|c| f(s, r, c))))?;
        }
        Ok(())
    }

    pub fn format(&self, st: &State, f: impl Fn(&mut CellFmt)) -> Res<()> {
        st.guard(self)?;
        self.each(st, |s, r, c| {
            let code = s.num_text(r, c).cloned();
            let mut k = s.fmt_of(r, c);
            f(&mut k);
            set_format(s, r, c, k, code);
        })
    }

    /// Changes a part of the look that `CellFmt` has no field for.
    pub fn look(&self, st: &State, f: impl Fn(&mut More)) -> Res<()> {
        st.guard(self)?;
        self.each(st, |s, r, c| {
            let code = s.num_text(r, c).cloned();
            let mut k = s.drawn(s.fmt_of(r, c));
            let mut m = more_of(&k);
            f(&mut m);
            if m == More::default() {
                k.look = 0;
            }
            let usual = if s.usual_look != 0 { s.usual_look } else { cell_look::usual(&s.usual_font().0, s.usual_font().1) };
            set_format(s, r, c, cell_look::with(k, &code, &m, usual), code);
        })
    }

    /// The value that all cells share; Null when they differ.
    pub fn same<T: PartialEq>(&self, st: &State, get: impl Fn(&Sheet, u32, u32) -> T, value: impl Fn(T) -> Value) -> Res<Value> {
        let mut out: Option<T> = None;
        let mut list = self.worked(st)?;
        if list.is_empty() {
            list.push(Range::cell(self.first().r1, self.first().c1));
        }
        for g in list {
            let differs = st.sheet(self.sheet, |s| {
                (g.r1..=g.r2).any(|r| {
                    (g.c1..=g.c2).any(|c| {
                        let v = get(s, r, c);
                        match &out {
                            Some(o) => *o != v,
                            None => {
                                out = Some(v);
                                false
                            }
                        }
                    })
                })
            })?;
            if differs {
                return Ok(Value::Null);
            }
        }
        Ok(out.map_or(Value::Null, value))
    }
}

/// What the look of a cell has besides the plain format.
pub(super) fn more_of(k: &CellFmt) -> More {
    let Some(l) = cell_look::look(k.look) else { return More::default() };
    More {
        font: l.font_name().map(str::to_string),
        strike: l.strike(),
        double_underline: l.double_underline(),
        raised: l.raised(),
        indent: l.indent(),
        horizontal: ["justify", "fill", "centerContinuous", "distributed"].into_iter().find(|h| l.horizontal() == Some(h)),
        diagonal: l.diagonal(),
    }
}

/// A number or a text that names one of many.
pub(super) enum Which {
    Number(i32),
    Name(String),
}

pub(super) fn which(m: &mut Machine, v: &Value) -> Res<Which> {
    Ok(match m.plain(v.clone())? {
        Value::Text(t) => Which::Name(t.to_string()),
        v => Which::Number(v.to_i32()?),
    })
}

pub(super) fn plain_at(m: &mut Machine, a: &Args, i: usize, name: &str) -> Res<Option<Value>> {
    a.at(i, name).cloned().map(|v| m.plain(v)).transpose()
}

pub(super) fn int_at(m: &mut Machine, a: &Args, i: usize, name: &str) -> Res<Option<i32>> {
    plain_at(m, a, i, name)?.map(|v| v.to_i32()).transpose()
}

pub(super) fn text_at(m: &mut Machine, a: &Args, i: usize, name: &str) -> Res<Option<String>> {
    Ok(plain_at(m, a, i, name)?.map(|v| v.to_text()).transpose()?.map(|t| t.to_string()))
}

pub(super) fn bool_at(m: &mut Machine, a: &Args, i: usize, name: &str) -> Res<Option<bool>> {
    plain_at(m, a, i, name)?.map(|v| v.to_bool()).transpose()
}

/// Range(...) of a sheet.
pub(super) fn range(st: &Rc<State>, m: &mut Machine, id: u32, a: &Args) -> Res<Cells> {
    let end = |m: &mut Machine, v: &Value| -> Res<Cells> {
        match cells_of(v) {
            Some(c) => Ok(c),
            None => {
                let t = m.plain(v.clone())?.to_text()?;
                st.parse(id, &t)
            }
        }
    };
    let first = end(m, a.need(0, "cell1")?)?;
    let Some(b) = a.at(1, "cell2") else { return Ok(first) };
    let (x, y) = (first.first(), end(m, b)?);
    if y.sheet != first.sheet {
        return fail("The two cells of a range are on different sheets");
    }
    let y = y.first();
    Ok(Cells::one(first.sheet, Range::of((x.r1.min(y.r1), x.c1.min(y.c1)), (x.r2.max(y.r2), x.c2.max(y.c2)))))
}

/// Cells(row, column) inside a range. The numbers can go past its end.
pub(super) fn cell_at(m: &mut Machine, c: &Cells, a: &Args) -> Res<Cells> {
    let g = c.first();
    if a.is_empty() {
        return Ok(Cells { by: By::Cells, ..c.clone() });
    }
    let row = int_at(m, a, 0, "rowindex")?;
    let col = match plain_at(m, a, 1, "columnindex")? {
        None => None,
        Some(Value::Text(t)) => Some(match number_of(&t) {
            Some(n) => n as i32,
            None if !t.is_empty() && t.len() < 4 && t.chars().all(|c| c.is_ascii_alphabetic()) => refs::col_index(&t) as i32 + 1,
            None => return fault(13),
        }),
        Some(v) => Some(v.to_i32()?),
    };
    let bad = || Fault { number: 1004, text: "The cell is outside the sheet".into() };
    let g = match (c.by, row, col) {
        (By::Rows, Some(n), None) => moved(Range { r2: g.r1, ..g }, i64::from(n) - 1, 0).ok_or_else(bad)?,
        (By::Cols, Some(n), None) => moved(Range { c2: g.c1, ..g }, 0, i64::from(n) - 1).ok_or_else(bad)?,
        (_, row, col) => {
            let row = i64::from(row.unwrap_or(1)) - 1;
            let (dr, dc) = match col {
                Some(c) => (row, i64::from(c) - 1),
                // One number counts along the rows.
                None => (row.div_euclid(i64::from(cols_of(g))), row.rem_euclid(i64::from(cols_of(g)))),
            };
            moved(Range::cell(g.r1, g.c1), dr, dc).ok_or_else(bad)?
        }
    };
    Ok(Cells { sheet: c.sheet, areas: [g].into(), by: if col.is_some() { By::Cells } else { c.by } })
}

/// Rows(...) and Columns(...).
pub(super) fn lines(m: &mut Machine, c: &Cells, a: &Args, rows: bool) -> Res<Cells> {
    let g = c.first();
    let by = if rows { By::Rows } else { By::Cols };
    let Some(v) = plain_at(m, a, 0, "index")? else { return Ok(Cells { by, ..c.clone() }) };
    let bad = || Fault { number: 1004, text: error_text(1004).into() };
    let (x, y) = match v {
        Value::Text(t) => {
            // "2:5", "A:C", "B", or "3".
            let one = |s: &str| -> Option<u32> {
                let s = s.trim().trim_matches('$');
                match s.parse::<u32>() {
                    Ok(n) => n.checked_sub(1),
                    Err(_) => (!rows && !s.is_empty() && s.len() < 4 && s.chars().all(|c| c.is_ascii_alphabetic())).then(|| refs::col_index(s)),
                }
            };
            let (x, y) = t.split_once(':').unwrap_or((&t, &t));
            let (x, y) = (one(x).ok_or_else(bad)?, one(y).ok_or_else(bad)?);
            (x.min(y), x.max(y))
        }
        v => {
            // Rows(0) is the row before the first one.
            let n = i64::from(v.to_i32()?) - 1;
            let at = |first: u32, max: u32| u32::try_from(i64::from(first) + n).ok().filter(|k| *k < max).ok_or_else(bad);
            let g = if rows { (at(g.r1, ROWS)?, g) } else { (at(g.c1, COLS)?, g) };
            let g = if rows { Range { r1: g.0, r2: g.0, ..g.1 } } else { Range { c1: g.0, c2: g.0, ..g.1 } };
            return Ok(Cells { sheet: c.sheet, areas: [g].into(), by });
        }
    };
    let far = |a: u32, b: u32, max: u32| a.checked_add(b).filter(|n| *n < max).ok_or_else(bad);
    let g = if rows { Range { r1: g.r1 + x, r2: far(g.r1, y, ROWS)?, ..g } } else { Range { c1: g.c1 + x, c2: far(g.c1, y, COLS)?, ..g } };
    Ok(Cells { sheet: c.sheet, areas: [g].into(), by })
}

/// The members of the application that need no object before them.
const APP: &[&str] = &[
    "application", "activesheet", "activeworkbook", "thisworkbook", "activecell", "selection", "sheets", "worksheets", "charts", "workbooks", "range", "cells", "rows", "columns", "worksheetfunction", "names", "union",
    "intersect", "evaluate", "calculate", "activewindow", "windows", "activechart", "run", "commandbars",
];

impl Host for Excel {
    fn knows(&self, n: &str) -> bool {
        APP.contains(&n) || XL.binary_search_by(|x| x.0.cmp(n)).is_ok() || self.0.coded(n).is_some()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if let Ok(i) = XL.binary_search_by(|x| x.0.cmp(n)) {
            return Ok(Value::Long(XL[i].1));
        }
        if n == "application" {
            return Ok(thing(&self.0, What::App));
        }
        if let Some(id) = self.0.coded(n).filter(|_| !APP.contains(&n)) {
            return Ok(thing(&self.0, What::Sheet(id)));
        }
        Item::new(&self.0, What::App).app(m, n, a)
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let o = self.get(m, n, a)?;
        m.set_member(&o, "", &Args::default(), v, false)
    }

    fn own(&self, module: &str, name: &str) -> bool {
        const SHEET: [&str; 14] = ["range", "cells", "rows", "columns", "usedrange", "shapes", "hyperlinks", "pagesetup", "listobjects", "chartobjects", "oleobjects", "protect", "unprotect", "calculate"];
        self.0.coded(module).is_some() && SHEET.contains(&name)
    }

    fn module(&self, name: &str) -> Option<Value> {
        match self.0.coded(name) {
            Some(id) => Some(thing(&self.0, What::Sheet(id))),
            None => (name.eq_ignore_ascii_case("thisworkbook") || name.to_lowercase() == self.0.module.to_lowercase()).then(|| thing(&self.0, What::Book)),
        }
    }

    fn square(&self, m: &mut Machine, text: &str) -> Res<Value> {
        let _ = m;
        Item::new(&self.0, What::App).evaluate(self.0.active(), text)
    }
}

impl Thing for Item {
    fn type_name(&self) -> String {
        match &self.what {
            What::App => "Application",
            What::Books => "Workbooks",
            What::Book => "Workbook",
            What::Sheets => "Sheets",
            What::Sheet(_) => "Worksheet",
            What::Cells(_) => "Range",
            What::Areas(_) => "Areas",
            What::Font(_) => "Font",
            What::Interior(_) => "Interior",
            What::Borders(_) => "Borders",
            What::Border(..) => "Border",
            What::Function => "WorksheetFunction",
            What::Names(_) => "Names",
            What::Name(..) => "Name",
            What::Tab(_) => "Tab",
            What::Note(_) => "Comment",
            What::Validation(_) => "Validation",
            What::Conditions(_) => "FormatConditions",
            What::Links(_) => "Hyperlinks",
            What::Window => "Window",
            What::Page(_) => "PageSetup",
            What::Breaks(_, true) => "HPageBreaks",
            What::Breaks(_, false) => "VPageBreaks",
            What::Break(_, true, _) => "HPageBreak",
            What::Break(_, false, _) => "VPageBreak",
            What::Sorter(_, false) => "Sort",
            What::Sorter(_, true) => "SortFields",
            What::Shapes(_, n) | What::Quiet(n) => n,
        }
        .into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if n == "application" {
            return Ok(self.give(What::App));
        }
        match &self.alive()? {
            What::App => self.app(m, n, a),
            What::Books => self.books(m, n, a),
            What::Book => self.book(m, n, a),
            What::Sheets => self.sheets(m, n, a),
            What::Sheet(id) => self.sheet(m, *id, n, a),
            What::Cells(c) => {
                let v = self.range(m, c, n, a)?;
                self.after(m, c, n, a)?;
                Ok(v)
            }
            What::Areas(c) => match n {
                "count" => Ok(Value::Long(c.areas.len() as i32)),
                "" | "item" => {
                    let i = int_at(m, a, 0, "index")?.unwrap_or(1);
                    usize::try_from(i64::from(i) - 1).ok().and_then(|i| c.areas.get(i)).map_or_else(|| fault(9), |g| Ok(self.cells(Cells::one(c.sheet, *g))))
                }
                _ => fault(438),
            },
            What::Font(c) => self.font(c, n),
            What::Interior(c) => self.interior(c, n),
            What::Borders(c) => match n {
                "" | "item" if !a.is_empty() => Ok(self.give(What::Border(c.clone(), int_at(m, a, 0, "index")?.unwrap_or(0)))),
                "count" => Ok(Value::Long(6)),
                _ => Item::new(&self.st, What::Border(c.clone(), 9)).get(m, n, a),
            },
            What::Border(c, side) => self.border(c, *side, n),
            What::Function => self.function(m, n, a, true),
            What::Names(of) => self.names(m, *of, n, a),
            What::Name(of, name) => self.name(*of, name, n),
            What::Page(id) => self.page(*id, n),
            What::Breaks(id, rows) => self.breaks(m, *id, *rows, n, a),
            What::Break(id, rows, at) => self.one_break(*id, *rows, *at, n),
            What::Tab(id) => self.tab(*id, n),
            What::Note(c) => self.note(m, c, n, a),
            What::Validation(c) => self.validation(m, c, n, a),
            What::Conditions(c) => self.conditions(c, n),
            What::Links(id) => self.links(m, *id, n, a),
            What::Window => self.window(n),
            What::Sorter(id, fields) => self.sort_object(m, *id, *fields, n, a),
            What::Shapes(id, _) => match n {
                "count" => Ok(Value::Long(self.st.sheet(*id, |s| s.objects.len() + s.pictures.len() + s.charts.len())? as i32)),
                _ => fail("Macros in Voffice cannot change shapes, pictures, charts and tables yet"),
            },
            What::Quiet(_) => self.quiet(n),
        }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let st = &self.st;
        let what = self.alive()?;
        if let What::Cells(c) = &what {
            self.set_range(m, c, n, a, v)?;
            return if n.is_empty() || n.contains("value") || n.contains("formula") || n == "cells" { self.fire(m, c.sheet, "change", Some(c)) } else { Ok(()) };
        }
        if let What::Window = &what {
            return self.set_window(m, n, v);
        }
        // Cells(1, 2) = 5: the value goes to what the member gives.
        if !matches!(&what, What::Validation(_)) && (!a.is_empty() && n != "colors" || matches!(n, "range" | "cells" | "rows" | "columns" | "activecell" | "selection" | "usedrange")) {
            let o = self.get(m, n, a)?;
            if matches!(o, Value::Object(_)) {
                return m.set_member(&o, "", &Args::default(), v, false);
            }
            return fault(438);
        }
        let v = m.plain(v)?;
        match &what {
            What::App if n == "displayalerts" => st.alerts.set(v.to_bool()?),
            What::App if n == "statusbar" => {
                let t = if let Value::Text(t) = &v { t.to_string() } else { String::new() };
                m.screen.status(&t);
                self.keep(n, v);
            }
            What::Book if n == "saved" => {}
            What::Book if n == "colors" => {
                let i = usize::try_from(i64::from(int_at(m, a, 0, "index")?.unwrap_or(0)) - 1).unwrap_or(99);
                let c = super::excel_look::to_argb(v.to_i32()?) & 0xFF_FFFF;
                match st.colors.borrow_mut().get_mut(i) {
                    Some(x) => *x = c,
                    None => return fault(9),
                }
            }
            What::App | What::Book | What::Sheets | What::Books | What::Shapes(..) | What::Note(_) | What::Quiet(_) => self.keep(n, v),
            What::Sheet(id) => return self.set_sheet(*id, n, v),
            What::Font(c) => return self.set_font(c, n, v),
            What::Interior(c) => return self.set_interior(c, n, v),
            What::Borders(c) => {
                for side in [7, 8, 9, 10] {
                    self.set_border(c, side, true, n, &v)?;
                }
            }
            What::Border(c, side) => return self.set_border(c, *side, false, n, &v),
            What::Tab(id) => return self.set_tab(*id, n, v),
            What::Name(of, name) => return self.change_name(*of, name, n, v),
            What::Page(id) => return self.set_page(m, *id, n, v),
            What::Validation(c) => return self.set_validation(c, n, v),
            What::Sorter(id, false) => return self.set_sort_object(*id, n, v),
            _ => return fault(438),
        }
        Ok(())
    }

    fn each(&self, _m: &mut Machine) -> Res<Vec<Value>> {
        let st = &self.st;
        Ok(match &self.alive()? {
            What::Cells(c) => {
                let mut out = Vec::new();
                let part = |g: Range, by: By| {
                    let i = Item::new(st, What::Cells(Cells { sheet: c.sheet, areas: [g].into(), by }));
                    i.at.set(NEW);
                    Value::Object(Obj::Thing(Rc::new(i)))
                };
                for g in c.areas.iter() {
                    match c.by {
                        By::Rows => out.extend((g.r1..=g.r2).map(|r| part(Range { r1: r, r2: r, ..*g }, By::Rows))),
                        By::Cols => out.extend((g.c1..=g.c2).map(|k| part(Range { c1: k, c2: k, ..*g }, By::Cols))),
                        By::Cells if count(*g) > 2_000_000 => return fail("The range has too many cells for a loop"),
                        By::Cells => out.extend((g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |k| (r, k))).map(|(r, k)| part(Range::cell(r, k), By::Cells))),
                    }
                }
                out
            }
            What::Areas(c) => c.areas.iter().map(|g| self.cells(Cells::one(c.sheet, *g))).collect(),
            What::Sheets => st.ids.borrow().iter().map(|i| self.give(What::Sheet(*i))).collect(),
            What::Books => vec![self.give(What::Book)],
            What::Names(of) => self.name_list(*of)?.into_iter().map(|(of, n)| self.give(What::Name(of, n))).collect(),
            What::Breaks(id, rows) => self.break_list(*id, *rows)?.into_iter().map(|at| self.give(What::Break(*id, *rows, at))).collect(),
            What::Borders(c) => [7, 10, 8, 9].iter().map(|k| self.give(What::Border(c.clone(), *k))).collect(),
            What::Shapes(..) | What::Links(_) | What::Quiet(_) => Vec::new(),
            _ => return fault(438),
        })
    }

    fn over(&self, i: usize) -> bool {
        // Rows that a loop deletes make the range shorter, and the loop ends sooner.
        if self.at.get() == self.st.moves.borrow().len() && self.now.borrow().is_none() {
            return false;
        }
        match self.now() {
            What::Cells(c) => {
                let n = c.areas.iter().map(|g| match c.by { By::Rows => rows_of(*g).into(), By::Cols => cols_of(*g).into(), By::Cells => count(*g) }).sum::<u64>();
                i as u64 >= n
            }
            _ => false,
        }
    }

    fn identity(&self) -> String {
        match &self.what {
            // Two Range objects are not the same object, also with the same cells; a macro compares their addresses.
            What::Cells(c) => format!("{:p}", Rc::as_ptr(&c.areas).cast::<u8>()),
            What::Sheet(id) => format!("sheet {id}"),
            w => format!("{w:?}"),
        }
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Item {
    pub fn give(&self, what: What) -> Value {
        thing(&self.st, what)
    }

    pub fn cells(&self, c: Cells) -> Value {
        self.give(What::Cells(c))
    }

    /// Keeps a setting that has no effect here, so that the macro can read it again.
    pub fn keep(&self, n: &str, v: Value) {
        let key = format!("{}.{n}", self.type_name());
        let mut l = self.st.settings.borrow_mut();
        l.retain(|x| x.0 != key);
        l.push((key, v));
    }

    pub fn kept(&self, n: &str) -> Option<Value> {
        let key = format!("{}.{n}", self.type_name());
        self.st.settings.borrow().iter().find(|x| x.0 == key).map(|x| x.1.clone())
    }

    pub fn quiet(&self, n: &str) -> Res<Value> {
        Ok(match self.kept(n) {
            Some(v) => v,
            None if self.type_name() == "PageSetup" => Value::text(""),
            None => self.give(What::Quiet("Object")),
        })
    }

    /// A list, or one of its items when the call has values.
    pub fn list(&self, m: &mut Machine, what: What, a: &Args) -> Res<Value> {
        let l = self.give(what);
        if a.is_empty() { Ok(l) } else { m.member(&l, "", a) }
    }

    /// Tells the modules of the sheet and of the workbook that something happened, as Excel does while a macro runs.
    pub fn fire(&self, m: &mut Machine, id: u32, what: &str, target: Option<&Cells>) -> Res<()> {
        let st = &self.st;
        let subs = [super::syntax::ProcKind::Sub];
        let listens = st.listens.get().unwrap_or_else(|| {
            let any = ["change", "selectionchange", "activate", "deactivate"].iter().any(|w| (0..m.units.len()).any(|u| m.find(u, &format!("worksheet_{w}"), &subs).or_else(|| m.find(u, &format!("workbook_sheet{w}"), &subs)).is_some()));
            st.listens.set(Some(any));
            any
        });
        let off = |n: &str| st.settings.borrow().iter().any(|x| x.0 == n && matches!(x.1, Value::Bool(false)));
        if !listens || off("Application.enableevents") {
            return Ok(());
        }
        let name = st.sheet(id, |s| s.code_name.clone())?;
        let target: Vec<Value> = target.map(|c| self.cells(c.clone())).into_iter().collect();
        let sheet = std::iter::once(self.give(What::Sheet(id)));
        for (module, proc, args) in [(name.as_str(), format!("worksheet_{what}"), target.clone()), (st.module.as_str(), format!("workbook_sheet{what}"), sheet.chain(target).collect())] {
            let u = m.units.iter().position(|u| !module.is_empty() && u.name.eq_ignore_ascii_case(module));
            if let Some((u, p)) = u.and_then(|u| Some((u, m.find(u, &proc, &subs)?))) {
                m.call_in(u, p, args)?;
            }
        }
        Ok(())
    }

    /// The events of a member that was called.
    fn after(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<()> {
        match n {
            "clear" | "clearcontents" | "filldown" | "fillup" | "fillleft" | "fillright" | "pastespecial" | "insert" | "delete" | "sort" | "texttocolumns" | "removeduplicates" => self.fire(m, c.sheet, "change", Some(c)),
            "autofill" | "copy" | "cut" => match a.at(0, "destination").and_then(cells_of) {
                Some(c) => self.fire(m, c.sheet, "change", Some(&c)),
                None => Ok(()),
            },
            "select" | "activate" | "goto" => self.fire(m, c.sheet, "selectionchange", Some(c)),
            _ => Ok(()),
        }
    }

    pub fn evaluate(&self, id: u32, t: &str) -> Res<Value> {
        if let Ok(c) = self.st.parse(id, t) {
            return Ok(self.cells(c));
        }
        let f = if t.starts_with('=') { t.to_string() } else { format!("={t}") };
        Ok(result(self.st.calc(id, &f, 0, 0)?))
    }
}

/// The value of a formula.
pub(super) fn result(v: crate::Value) -> Value {
    match v {
        crate::Value::Number(n) => Value::Double(n),
        crate::Value::Text(t) => Value::text(t),
        crate::Value::Bool(b) => Value::Bool(b),
        crate::Value::Error(e) => Value::Error(error_number(&e)),
    }
}
