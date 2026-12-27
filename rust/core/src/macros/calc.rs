//! The objects that macros in LibreOffice Basic work with in a spreadsheet: `ThisComponent`, its sheets and cells, the
//! cursor, the names, the number formats and the recorded commands (`.uno:Bold`). The work itself is in the objects of Excel:
//! here are the names, numbers and units of LibreOffice.

use super::excel::{cells_of, cols_of, count, cross, fail, more_of, rows_of, By, Cells, Excel, Item, State, What};
use super::excel_range::{guess, Search, Sorter};
use super::run::{no_files, Args, Host, Machine, Obj, Thing};
use super::uno::{Path, ROOT};
use super::value::{self, fault, fault_with, Array, Fault, Fields, Res, Value};
use super::syntax::{ProcKind, Type};
use super::{Answer, Buttons, Language, Message, Sign};
use crate::edit::sheet::Range;
use crate::funcs::text_regex::Regex;
use crate::numfmt;
use crate::sheet::Border;
use crate::sheet_grid::{Grid, COLS, ROWS};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The names that need no object before them.
const NAMES: [&str; 14] = [
    "thiscomponent", "stardesktop", "createunoservice", "createunostruct", "createunovalue", "createunolistener", "createunodialog", "basiclibraries", "dialoglibraries", "globalscope", "com", "thisdatabasedocument", "getprocessservicemanager", "isunostruct",
];

/// A point is 1/72 inch, and LibreOffice measures in 1/100 mm.
pub(super) const MM: f64 = 2540.0 / 72.0;

struct Calc(Rc<State>);

/// What the macros of a language see around them.
pub(super) fn host(l: Language, st: &Rc<State>) -> Rc<dyn Host> {
    if l == Language::Vba { Rc::new(Excel(st.clone())) } else { Rc::new(Calc(st.clone())) }
}

#[derive(Clone, Debug)]
enum Kind {
    Doc,
    Sheets,
    Sheet(u32),
    Cells(Cells),
    /// Blocks that the macro collects.
    Group(Rc<RefCell<Cells>>),
    /// Some rows (true) or columns.
    Lines(Cells, bool),
    /// A range that the macro moves.
    Cursor(u32, Rc<Cell<Range>>),
    Controller,
    Frame,
    Desktop,
    Names,
    Name(String),
    Notes(u32),
    Note(u32, u32, u32),
    Formats,
    Format(i32),
    Finder(Rc<RefCell<Finder>>),
    Functions,
    Dispatcher,
    Libraries,
    Toolkit,
    /// A macro of this document: its module and its name.
    Script(String, String),
    /// Title, text, buttons and kind.
    Box(Rc<Message>),
    /// A thing whose settings are kept and have no effect.
    Quiet(&'static str),
}

/// What `createSearchDescriptor` gives.
#[derive(Clone, Debug, Default)]
struct Finder {
    what: String,
    with: String,
    words: bool,
    case: bool,
    back: bool,
    by_cols: bool,
    /// 0 formulas, 1 values, 2 notes.
    place: i32,
    regular: bool,
}

#[derive(Clone, Debug)]
struct Uno {
    st: Rc<State>,
    kind: Kind,
}

pub(super) fn unknown<T>(kind: &str, n: &str) -> Res<T> {
    fault_with(423, format!("Voffice does not know \"{kind}.{n}\""))
}

pub(super) fn long(n: impl Into<i64>) -> Value {
    let n = n.into();
    i32::try_from(n).map_or(Value::LongLong(n), Value::Long)
}

/// A list that starts at 0.
pub(super) fn list(l: Vec<Value>) -> Value {
    Value::array(Array::list(Type::Variant, 0, l))
}

pub(super) fn field_of(v: &Value, n: &str) -> Option<Value> {
    let Value::Fields(f) = v else { return None };
    let f = f.borrow();
    f.kind.fields.iter().position(|x| &*x.name == n).and_then(|i| f.values.get(i).cloned())
}

pub(super) fn number_of(v: &Value, n: &str) -> Res<i64> {
    field_of(v, n).map_or_else(|| fault(13), |v| Ok(v.to_f64()? as i64))
}

/// A structure with some of its fields filled.
pub(super) fn made(m: &Machine, name: &str, l: &[(&str, Value)]) -> Value {
    let v = m.structure(name).unwrap_or(Value::Nothing);
    if let Value::Fields(f) = &v {
        let f: &mut Fields = &mut f.borrow_mut();
        for (n, x) in l {
            if let Some(i) = f.kind.fields.iter().position(|k| &*k.name == *n) {
                f.values[i] = x.clone();
            }
        }
    }
    v
}

pub(super) fn at(m: &mut Machine, a: &Args, i: usize) -> Res<Value> {
    m.plain(a.need(i, "")?.clone())
}

pub(super) fn whole(m: &mut Machine, a: &Args, i: usize) -> Res<i32> {
    at(m, a, i)?.to_i32()
}

pub(super) fn words(m: &mut Machine, a: &Args, i: usize) -> Res<String> {
    Ok(at(m, a, i)?.to_text()?.to_string())
}

pub(super) fn yes(m: &mut Machine, a: &Args, i: usize) -> Res<bool> {
    if a.items.len() > i { at(m, a, i)?.to_bool() } else { Ok(false) }
}

/// A row or a column of a macro.
fn line(n: i32, end: u32) -> Res<u32> {
    u32::try_from(n).ok().filter(|n| *n < end).ok_or_else(outside)
}

pub(super) fn outside() -> Fault {
    Fault { number: 9, text: "The number is outside the sheet or the list".into() }
}

/// LibreOffice counts from 0. The colour of a macro is red * 65536 + green * 256 + blue; -1 is no colour.
pub(super) fn color(argb: u32) -> Value {
    if argb == 0 { Value::Long(-1) } else { Value::Long((argb & 0xFF_FFFF) as i32) }
}

pub(super) fn argb(v: &Value) -> Res<u32> {
    let n = v.to_i32()?;
    Ok(if n < 0 { 0 } else { 0xFF00_0000 | n as u32 & 0xFF_FFFF })
}

impl Calc {
    fn give(&self, kind: Kind) -> Value {
        Uno { st: self.0.clone(), kind }.value()
    }
}

impl Host for Calc {
    fn knows(&self, n: &str) -> bool {
        NAMES.contains(&n) || value::vba() && Excel(self.0.clone()).knows(n)
    }

    fn first(&self, n: &str) -> bool {
        NAMES.contains(&n)
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if let Some(v) = super::uno_dialog::name(m, n, a)? {
            return Ok(v);
        }
        Ok(match n {
            "thiscomponent" | "thisdatabasedocument" => self.give(Kind::Doc),
            "stardesktop" => self.give(Kind::Desktop),
            "getprocessservicemanager" => self.give(Kind::Quiet("ServiceManager")),
            "com" => Path::start(),
            "createunostruct" => {
                let name = words(m, a, 0)?.to_lowercase();
                let known = m.structure(&name);
                return known.map_or_else(|| fault_with(429, format!("Voffice does not know the structure \"{name}\"")), Ok);
            }
            "createunovalue" => at(m, a, 1)?,
            "isunostruct" => Value::Bool(matches!(a.items.first(), Some(Value::Fields(_)))),
            "createunoservice" => {
                let name = words(m, a, 0)?;
                if let Some(v) = super::uno_dialog::service(m, &name) {
                    return Ok(v);
                }
                return Uno { st: self.0.clone(), kind: Kind::Doc }.service(&name);
            }
            _ => return Excel(self.0.clone()).get(m, n, a),
        })
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        Excel(self.0.clone()).set(m, n, a, v)
    }

    fn module(&self, name: &str) -> Option<Value> {
        if value::vba() { Excel(self.0.clone()).module(name) } else { None }
    }

    fn square(&self, m: &mut Machine, text: &str) -> Res<Value> {
        Excel(self.0.clone()).square(m, text)
    }
}

impl Uno {
    fn value(self) -> Value {
        Value::Object(Obj::Thing(Rc::new(self)))
    }

    fn give(&self, kind: Kind) -> Value {
        Uno { st: self.st.clone(), kind }.value()
    }

    fn cells(&self, id: u32, g: Range) -> Value {
        self.give(Kind::Cells(Cells::one(id, g)))
    }

    /// Lets the objects of Excel do the work.
    fn xl(&self, m: &mut Machine, c: &Cells, n: &str, l: Vec<Value>) -> Res<Value> {
        self.item(c).range(m, c, n, &Args::of(l))
    }

    fn item(&self, c: &Cells) -> Item {
        Item::new(&self.st, What::Cells(c.clone()))
    }

    fn id_at(&self, i: i64) -> Res<u32> {
        usize::try_from(i).ok().and_then(|i| self.st.ids.borrow().get(i).copied()).ok_or_else(outside)
    }

    fn named(&self, name: &str) -> Res<u32> {
        self.st.sheet_named(name).ok_or_else(|| Fault { number: 1, text: format!("There is no sheet \"{name}\"") })
    }

    /// The block with all cells that hold something. A look alone does not count in LibreOffice.
    fn filled(&self, id: u32) -> Res<Range> {
        self.st.sheet(id, |s| {
            let mut g: Option<Range> = None;
            for ((r, c), _) in s.filled() {
                g = Some(g.map_or(Range::cell(r, c), |g| Range { r1: g.r1.min(r), c1: g.c1.min(c), r2: g.r2.max(r), c2: g.c2.max(c) }));
            }
            g.unwrap_or(Range::cell(0, 0))
        })
    }

    /// The cells of an address structure.
    fn address(&self, v: &Value) -> Res<(u32, Range)> {
        let id = self.id_at(number_of(v, "sheet")?)?;
        let one = |n: &str, end: u32| line(number_of(v, n)? as i32, end);
        let g = if field_of(v, "startrow").is_some() {
            Range { r1: one("startrow", ROWS)?, c1: one("startcolumn", COLS)?, r2: one("endrow", ROWS)?, c2: one("endcolumn", COLS)? }
        } else {
            Range::cell(one("row", ROWS)?, one("column", COLS)?)
        };
        Ok((id, g))
    }

    fn range_address(&self, m: &Machine, id: u32, g: Range) -> Res<Value> {
        let i = self.st.index(id)?;
        Ok(made(m, "cellrangeaddress", &[("sheet", long(i as i64)), ("startcolumn", long(g.c1)), ("startrow", long(g.r1)), ("endcolumn", long(g.c2)), ("endrow", long(g.r2))]))
    }

    /// The cells that an object is: a sheet is all its cells.
    fn cells_in(&self, v: &Value) -> Option<Cells> {
        let Value::Object(Obj::Thing(t)) = v else { return None };
        match &t.any().downcast_ref::<Uno>()?.kind {
            Kind::Cells(c) | Kind::Lines(c, _) => Some(c.clone()),
            Kind::Cursor(id, g) => Some(Cells::one(*id, g.get())),
            Kind::Group(c) => Some(c.borrow().clone()),
            Kind::Sheet(id) => Some(Cells::all(*id)),
            _ => None,
        }
        .or_else(|| cells_of(v))
    }

    /// An object that `createUnoService` or `createInstance` makes.
    fn service(&self, name: &str) -> Res<Value> {
        let n = name.to_lowercase();
        Ok(self.give(match n.strip_prefix(ROOT).unwrap_or(&n) {
            "sheet.functionaccess" => Kind::Functions,
            "frame.dispatchhelper" => Kind::Dispatcher,
            "frame.desktop" => Kind::Desktop,
            "sheet.sheetcellranges" => Kind::Group(Rc::new(RefCell::new(Cells::one(self.st.active(), Range::cell(0, 0)).with(Vec::new())))),
            "awt.toolkit" => Kind::Toolkit,
            "util.numberformatter" => Kind::Formats,
            "ucb.simplefileaccess" | "system.systemshellexecute" | "system.simplesystemmail" | "script.provider.masterscriptproviderfactory" | "io.textinputstream" | "io.textoutputstream" | "configuration.configurationprovider" | "ui.dialogs.filepicker" | "ui.dialogs.folderpicker" | "util.pathsettings" | "util.pathsubstitution" | "bridge.oleobjectfactory" | "sdb.databasecontext" => return no_files(name),
            _ => return fault_with(429, format!("Voffice does not know the service \"{name}\"")),
        }))
    }

    // ------------------------------------------------------------ the document

    fn doc(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        Ok(match n {
            "sheets" => return self.of_list(m, Kind::Sheets, a),
            "currentcontroller" => self.give(Kind::Controller),
            "currentselection" | "selection" => self.give(Kind::Cells(st.selection())),
            "namedranges" => return self.of_list(m, Kind::Names, a),
            "numberformats" | "numberformatsettings" => self.give(Kind::Formats),
            "title" => Value::text(&*st.name),
            "url" | "location" => Value::text(format!("file:///{}", st.name)),
            "haslocation" | "isautomaticcalculationenabled" => Value::Bool(true),
            "isreadonly" | "hascontrollerslocked" | "isactionlocked" | "isprotected" => Value::Bool(false),
            "ismodified" | "modified" => Value::Bool(true),
            "store" => {
                st.save.set(true);
                Value::Empty
            }
            "calculate" | "calculateall" => {
                st.changed.set(true);
                Value::Empty
            }
            "addactionlock" | "removeactionlock" | "lockcontrollers" | "unlockcontrollers" | "setactionlocks" | "resetactionlocks" | "enableautomaticcalculation" | "connectcontroller" | "reformat" | "updatelinks" => Value::Empty,
            "nulldate" => made(m, "date", &[("day", Value::Long(30)), ("month", Value::Long(12)), ("year", Value::Long(1899))]),
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(["sheet.spreadsheetdocument", "document.officedocument", "sheet.spreadsheetdocumentsettings"].iter().any(|s| t == format!("{ROOT}{s}")))
            }
            "implementationname" => Value::text("ScModelObj"),
            "createinstance" => return self.service(&words(m, a, 0)?),
            "scriptprovider" => self.give(Kind::Quiet("ScriptProvider")),
            "undomanager" => self.give(Kind::Quiet("UndoManager")),
            "documentproperties" | "documentinfo" => self.give(Kind::Quiet("DocumentProperties")),
            "charlocale" => made(m, "locale", &[("language", Value::text("en")), ("country", Value::text("US"))]),
            "basiclibraries" | "dialoglibraries" => self.give(Kind::Libraries),
            "storetourl" | "storeasurl" | "print" | "printer" | "close" | "dispose" | "load" => return no_files(&format!("ThisComponent.{n}")),
            "drawpages" | "drawpage" | "stylefamilies" | "databaseranges" | "links" | "externaldoclinks" | "areanames" => return fail(format!("Macros in Voffice cannot use \"ThisComponent.{n}\" yet")),
            _ => return unknown("ThisComponent", n),
        })
    }

    /// `Sheets` alone, or `Sheets(0)`.
    fn of_list(&self, m: &mut Machine, kind: Kind, a: &Args) -> Res<Value> {
        let u = Uno { st: self.st.clone(), kind };
        if a.is_empty() { Ok(u.value()) } else { u.get(m, "", a) }
    }

    fn sheets(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let all = Item::new(st, What::Sheets);
        // LibreOffice puts a sheet before the one that has the number now.
        let place = |i: i32| -> Res<Args> {
            let ids = st.ids.borrow();
            let last = *ids.last().ok_or_else(outside)?;
            Ok(match usize::try_from(i).ok().and_then(|i| ids.get(i)) {
                Some(id) => Args { items: Vec::new(), names: vec![("before".into(), all.give(What::Sheet(*id)))] },
                None => Args { items: Vec::new(), names: vec![("after".into(), all.give(What::Sheet(last)))] },
            })
        };
        Ok(match n {
            "count" => long(st.ids.borrow().len() as i64),
            "haselements" => Value::Bool(true),
            "" | "getbyindex" | "getbyname" => match at(m, a, 0)? {
                Value::Text(t) if n != "getbyindex" => self.give(Kind::Sheet(self.named(&t)?)),
                v if n != "getbyname" => self.give(Kind::Sheet(self.id_at(i64::from(v.to_i32()?))?)),
                _ => return fault(13),
            },
            "hasbyname" => Value::Bool(st.sheet_named(&words(m, a, 0)?).is_some()),
            "elementnames" => list(st.ed.borrow().0.wb.book.sheets.iter().map(|s| Value::text(&*s.name)).collect()),
            "insertnewbyname" | "insertbyname" => {
                let name = words(m, a, 0)?;
                if st.sheet_named(&name).is_some() {
                    return fault_with(1, format!("There is a sheet \"{name}\" already"));
                }
                let old = st.active();
                let to = place(if n == "insertbyname" { i32::MAX } else { whole(m, a, 1)? })?;
                let new = all.sheets(m, "add", &to)?;
                if let Some(id) = super::excel::sheet_of(&new) {
                    all.set_sheet(id, "name", Value::text(name))?;
                }
                // The sheet that shows stays.
                all.open_sheet(old)?;
                Value::Empty
            }
            "copybyname" | "movebyname" => {
                let id = self.named(&words(m, a, 0)?)?;
                let old = st.active();
                let copy = n == "copybyname";
                let to = whole(m, a, if copy { 2 } else { 1 })?;
                let before = st.ids.borrow().clone();
                all.sheet(m, id, if copy { "copy" } else { "move" }, &place(to)?)?;
                if copy {
                    let name = words(m, a, 1)?;
                    let new = st.ids.borrow().iter().copied().find(|i| !before.contains(i));
                    if let Some(new) = new {
                        all.set_sheet(new, "name", Value::text(name))?;
                    }
                }
                all.open_sheet(old)?;
                Value::Empty
            }
            "removebyname" => {
                let id = self.named(&words(m, a, 0)?)?;
                // LibreOffice does not ask here.
                let ask = st.alerts.replace(false);
                let done = all.sheet(m, id, "delete", &Args::default());
                st.alerts.set(ask);
                done?;
                Value::Empty
            }
            "getcellbyposition" | "getcellrangebyposition" => {
                let last = a.items.len().saturating_sub(1);
                let id = self.id_at(i64::from(whole(m, a, last)?))?;
                return self.range(m, &Cells::all(id), n, &Args::of(a.items[..last].to_vec()));
            }
            "getcellrangesbyname" => {
                let c = st.parse(st.active(), &words(m, a, 0)?.replace(';', ","))?;
                list(c.areas.iter().map(|g| self.cells(c.sheet, *g)).collect())
            }
            _ => return unknown("Sheets", n),
        })
    }

    fn sheet(&self, m: &mut Machine, id: u32, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let all = Cells::all(id);
        let x = Item::new(st, What::Sheet(id));
        Ok(match n {
            "name" => st.sheet(id, |s| Value::text(&*s.name))?,
            "codename" => st.sheet(id, |s| Value::text(&*s.code_name))?,
            "isvisible" => st.sheet(id, |s| Value::Bool(!s.hidden))?,
            "isprotected" => st.sheet(id, |s| Value::Bool(s.protected))?,
            "protect" | "unprotect" => return x.sheet(m, id, n, &Args::default()),
            "tabcolor" => st.sheet(id, |s| color(s.tab_color))?,
            "createcursor" => self.give(Kind::Cursor(id, Rc::new(Cell::new(all.first())))),
            "createcursorbyrange" => {
                let c = self.cells_in(a.need(0, "")?).map_or_else(|| fault(13), Ok)?;
                self.give(Kind::Cursor(id, Rc::new(Cell::new(c.first()))))
            }
            "annotations" => return self.of_list(m, Kind::Notes(id), a),
            "insertcells" | "removerange" => {
                let (of, g) = self.address(a.need(0, "")?)?;
                let way = whole(m, a, 1)?;
                let (g, way) = match way {
                    1 => (g, -4121),
                    2 => (g, -4161),
                    3 => (Range { c1: 0, c2: COLS - 1, ..g }, -4121),
                    4 => (Range { r1: 0, r2: ROWS - 1, ..g }, -4161),
                    _ => return Ok(Value::Empty),
                };
                let name = if n == "insertcells" { "insert" } else { "delete" };
                self.xl(m, &Cells::one(of, g), name, vec![Value::Long(way)])?;
                Value::Empty
            }
            "copyrange" | "moverange" => {
                let (to, t) = self.address(a.need(0, "")?)?;
                let (of, g) = self.address(a.need(1, "")?)?;
                let to = self.item(&all).cells(Cells::one(to, Range::cell(t.r1, t.c1)));
                self.xl(m, &Cells::one(of, g), if n == "copyrange" { "copy" } else { "cut" }, vec![to])?;
                Value::Empty
            }
            "printareas" => {
                let t = x.page(id, "printarea")?.to_text()?.to_string();
                let c = if t.is_empty() { all.with(Vec::new()) } else { st.parse(id, &t)? };
                let l = c.areas.iter().map(|g| self.range_address(m, id, *g)).collect::<Res<Vec<_>>>()?;
                list(l)
            }
            "charts" | "drawpage" | "scenarios" | "datapilottables" | "ddelinks" | "sheetannotationshapes" => return fail(format!("Macros in Voffice cannot use \"Sheet.{n}\" yet")),
            "hasprinttitles" | "printtitlerows" | "printtitlecolumns" => Value::Bool(false),
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(["sheet.spreadsheet", "sheet.sheetcellrange", "table.cellrange"].iter().any(|s| t == format!("{ROOT}{s}")))
            }
            "implementationname" => Value::text("ScTableSheetObj"),
            "querycontentcells" | "clearcontents" | "queryvisiblecells" | "queryemptycells" | "queryformulacells" => {
                let g = if n == "queryemptycells" { Range { r1: 0, c1: 0, ..self.filled(id)? } } else { all.first() };
                return self.range(m, &Cells::one(id, g), n, a);
            }
            _ => return self.range(m, &all, n, a),
        })
    }

    // ------------------------------------------------------------ cells

    /// The number of a format, for `NumberFormat` and `queryKey`.
    fn key_of(&self, num: u8, code: Option<&str>) -> i32 {
        match code {
            Some(c) if num == 16 => self.key(c),
            _ => i32::from(num),
        }
    }

    fn key(&self, code: &str) -> i32 {
        if let Some(k) = (0..=15u8).find(|k| numfmt::code_text(*k).is_some_and(|c| c.eq_ignore_ascii_case(code))) {
            return i32::from(k);
        }
        let mut l = self.st.codes.borrow_mut();
        let i = l.iter().position(|c| c == code).unwrap_or_else(|| {
            l.push(code.into());
            l.len() - 1
        });
        i as i32 + 1000
    }

    fn code(&self, key: i32) -> Option<String> {
        if key >= 1000 {
            return self.st.codes.borrow().get(key as usize - 1000).cloned();
        }
        u8::try_from(key).ok().and_then(numfmt::code_text).map(str::to_string)
    }

    fn data(&self, c: &Cells, of: impl Fn(u32, u32) -> Res<Value>) -> Res<Value> {
        let g = c.first();
        if count(g) > 5_000_000 {
            return fail("The range is too large");
        }
        let mut rows = Vec::new();
        for r in g.r1..=g.r2 {
            rows.push(list((g.c1..=g.c2).map(|k| of(r, k)).collect::<Res<Vec<_>>>()?));
        }
        Ok(list(rows))
    }

    /// The value of a cell as LibreOffice gives it: a number or a text.
    fn plain_value(&self, id: u32, r: u32, c: u32) -> Res<Value> {
        Ok(match self.st.raw_value(id, r, c)? {
            crate::Value::Number(_) if self.st.sheet(id, |s| s.raw(r, c).is_empty() && s.array_start(r, c).is_none())? => Value::text(""),
            crate::Value::Number(n) => Value::Double(n),
            crate::Value::Bool(b) => Value::Double(f64::from(u8::from(b))),
            crate::Value::Text(t) => Value::text(t),
            crate::Value::Error(_) => Value::Empty,
        })
    }

    fn formula(&self, id: u32, r: u32, c: u32) -> Res<Value> {
        self.st.sheet(id, |s| Value::text(s.raw(r, c)))
    }

    fn border_line(&self, m: &Machine, b: Border, two: bool) -> Value {
        // Widths in 1/100 mm.
        let wide = match b.style {
            0 => 0,
            7 => 2,
            2 => 62,
            3 => 88,
            4 => 35,
            _ => 26,
        };
        let double = b.style == 4;
        let mut l = vec![("color", Value::Long((b.color & 0xFF_FFFF) as i32)), ("outerlinewidth", Value::Long(wide)), ("innerlinewidth", Value::Long(if double { wide } else { 0 })), ("linedistance", Value::Long(if double { wide } else { 0 }))];
        if two {
            l.push(("linewidth", Value::Long(if double { wide * 3 } else { wide })));
            l.push((
                "linestyle",
                Value::Long(match b.style {
                    4 => 3,
                    5 => 2,
                    6 => 1,
                    _ => 0,
                }),
            ));
        }
        made(m, if two { "borderline2" } else { "borderline" }, &l)
    }

    fn line_of(v: &Value) -> Res<Border> {
        let n = |k: &str| number_of(v, k).unwrap_or(0);
        let wide = n("outerlinewidth").max(n("linewidth"));
        let style = match (wide, n("innerlinewidth"), n("linestyle")) {
            (0, 0, _) => 0,
            (_, _, 3) | (_, 1.., _) => 4,
            (_, _, 2) => 5,
            (_, _, 1) => 6,
            (..=9, ..) => 7,
            (..=44, ..) => 1,
            (..=75, ..) => 2,
            _ => 3,
        };
        if field_of(v, "color").is_none() {
            return fault(13);
        }
        Ok(if style == 0 { Border::default() } else { Border { style, color: 0xFF00_0000 | n("color") as u32 & 0xFF_FFFF } })
    }

    fn sides(&self, c: &Cells, b: Border, on: [bool; 4], all: bool) -> Res<()> {
        self.st.guard(c)?;
        for g in c.areas.iter() {
            Cells::one(c.sheet, *g).each(&self.st, |s, r, k| {
                // [left, right, top, bottom]
                let edge = [all || k == g.c1, all || k == g.c2, all || r == g.r1, all || r == g.r2];
                if (0..4).any(|i| on[i] && edge[i]) {
                    let code = s.num_text(r, k).cloned();
                    let mut f = s.fmt_of(r, k);
                    (0..4).filter(|i| on[*i] && edge[*i]).for_each(|i| f.border[i] = b);
                    super::excel::set_format(s, r, k, f, code);
                }
            })?;
        }
        Ok(())
    }

    fn range(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let id = c.sheet;
        if c.areas.is_empty() && !matches!(n, "count" | "addrangeaddress" | "addrangeaddresses" | "haselements" | "rangeaddresses" | "rangeaddressesasstring" | "elementnames" | "cells" | "supportsservice") {
            return fault_with(91, "The object holds no cells");
        }
        let g = c.areas.first().copied().unwrap_or(Range::cell(0, 0));
        let look = Item::new(st, What::Font(c.clone()));
        // A place in the range, from its first cell.
        let inside = |r: i32, k: i32| -> Res<(u32, u32)> {
            let (r, k) = (line(r, rows_of(g))?, line(k, cols_of(g))?);
            Ok((g.r1 + r, g.c1 + k))
        };
        Ok(match n {
            "string" => Value::text(st.shown(id, g.r1, g.c1)?),
            "value" => match self.plain_value(id, g.r1, g.c1)? {
                v @ Value::Double(_) => v,
                _ => Value::Double(0.0),
            },
            "formula" | "formulalocal" => self.formula(id, g.r1, g.c1)?,
            "type" | "formularesulttype" | "formularesulttype2" => {
                let raw = st.sheet(id, |s| s.raw(g.r1, g.c1))?;
                let v = st.raw_value(id, g.r1, g.c1)?;
                let own = n != "type";
                Value::Long(match v {
                    _ if raw.is_empty() => 0,
                    _ if raw.starts_with('=') && !own => 3,
                    crate::Value::Text(_) => 2,
                    crate::Value::Error(_) if own => 4,
                    _ => 1,
                })
            }
            "error" => match st.raw_value(id, g.r1, g.c1)? {
                crate::Value::Error(e) => long(match e.as_str() {
                    "#DIV/0!" => 532,
                    "#VALUE!" => 519,
                    "#REF!" => 524,
                    "#NAME?" => 525,
                    "#NUM!" => 503,
                    "#N/A" => 32767,
                    "#NULL!" => 521,
                    _ => 502,
                }),
                _ => Value::Long(0),
            },
            "celladdress" => made(m, "celladdress", &[("sheet", long(st.index(id)? as i64)), ("column", long(g.c1)), ("row", long(g.r1))]),
            "rangeaddress" => self.range_address(m, id, g)?,
            "rangeaddresses" => list(c.areas.iter().map(|g| self.range_address(m, id, *g)).collect::<Res<Vec<_>>>()?),
            "rangeaddressesasstring" => {
                let p = if c.areas.is_empty() { String::new() } else { st.prefix(id)?.replace('!', ".") };
                Value::text(c.areas.iter().map(|g| format!("{p}{}", g.name())).collect::<Vec<_>>().join(";"))
            }
            "absolutename" => Value::text(format!("${}.{}", st.prefix(id)?.trim_end_matches('!'), Cells::one(id, g).address(true, true))),
            "spreadsheet" | "sheet" => self.give(Kind::Sheet(id)),
            "dataarray" => self.data(c, |r, k| self.plain_value(id, r, k))?,
            "formulaarray" => self.data(c, |r, k| self.formula(id, r, k))?,
            "data" => self.data(c, |r, k| Ok(if let v @ Value::Double(_) = self.plain_value(id, r, k)? { v } else { Value::Double(f64::MIN_POSITIVE) }))?,
            "columns" | "rows" => return self.of_list(m, Kind::Lines(c.clone(), n == "rows"), a),
            "getcellbyposition" => {
                let (r, k) = inside(whole(m, a, 1)?, whole(m, a, 0)?)?;
                self.cells(id, Range::cell(r, k))
            }
            "getcellrangebyposition" => {
                let (p, q) = (inside(whole(m, a, 1)?, whole(m, a, 0)?)?, inside(whole(m, a, 3)?, whole(m, a, 2)?)?);
                if q.0 < p.0 || q.1 < p.1 {
                    return Err(outside());
                }
                self.cells(id, Range::of(p, q))
            }
            "getcellrangebyname" => {
                let t = words(m, a, 0)?;
                // "$Sheet1.$A$1:$B$2" as LibreOffice writes it.
                let c = st.parse(id, &excel_name(&t)).map_err(|_| Fault { number: 1, text: format!("\"{t}\" names no cells") })?;
                self.give(Kind::Cells(c))
            }
            "count" => long(c.areas.len() as i64),
            "haselements" => Value::Bool(!c.areas.is_empty()),
            "" | "getbyindex" => {
                let i = whole(m, a, 0)?;
                let g = usize::try_from(i).ok().and_then(|i| c.areas.get(i)).copied().ok_or_else(outside)?;
                self.cells(id, g)
            }
            "cells" | "createenumeration" => self.give(Kind::Cells(c.clone())),
            "createcursor" => self.give(Kind::Cursor(id, Rc::new(Cell::new(g)))),

            "cellbackcolor" => return c.same(st, |s, r, k| s.fmt_of(r, k).fill, color),
            "iscellbackgroundtransparent" => return c.same(st, |s, r, k| s.fmt_of(r, k).fill == 0, Value::Bool),
            "charcolor" => return c.same(st, |s, r, k| s.fmt_of(r, k).color, color),
            "charheight" | "charheightasian" | "charheightcomplex" => look.font(c, "size")?,
            "charweight" | "charweightasian" | "charweightcomplex" => return c.same(st, |s, r, k| s.fmt_of(r, k).bold, |b| Value::Single(if b { 150.0 } else { 100.0 })),
            "charposture" | "charpostureasian" | "charposturecomplex" => return c.same(st, |s, r, k| s.fmt_of(r, k).italic, |b| Value::Long(if b { 2 } else { 0 })),
            "charunderline" => return c.same(st, |s, r, k| (s.fmt_of(r, k).underline, more_of(&s.fmt_of(r, k)).double_underline), |v| Value::Long(i32::from(v.0) + i32::from(v.0 && v.1))),
            "charstrikeout" | "charcrossedout" => {
                let word = n == "charcrossedout";
                return c.same(st, |s, r, k| more_of(&s.fmt_of(r, k)).strike, move |b| if word { Value::Bool(b) } else { Value::Long(i32::from(b)) });
            }
            "charfontname" | "charfontnameasian" | "charfontnamecomplex" => look.font(c, "name")?,
            "istextwrapped" => return self.xl(m, c, "wraptext", Vec::new()),
            "shrinktofit" => return self.xl(m, c, "shrinktofit", Vec::new()),
            "horijustify" => {
                return Ok(match self.xl(m, c, "horizontalalignment", Vec::new())?.to_i32() {
                    Ok(-4131) => Value::Long(1),
                    Ok(-4108 | 7) => Value::Long(2),
                    Ok(-4152) => Value::Long(3),
                    Ok(-4130) => Value::Long(4),
                    Ok(5) => Value::Long(5),
                    Ok(_) => Value::Long(0),
                    Err(_) => Value::Null,
                })
            }
            "vertjustify" => {
                return Ok(match self.xl(m, c, "verticalalignment", Vec::new())?.to_i32() {
                    Ok(-4160) => Value::Long(1),
                    Ok(-4108) => Value::Long(2),
                    Ok(-4107) => Value::Long(0),
                    Ok(_) => Value::Long(4),
                    Err(_) => Value::Null,
                })
            }
            "rotateangle" => return c.same(st, |s, r, k| s.fmt_of(r, k).rotation, |v| Value::Long(if v == 255 { 0 } else { (i32::from(v) * 100).rem_euclid(36_000) })),
            "paraindent" => return Ok(Value::Long(self.xl(m, c, "indentlevel", Vec::new())?.to_i32()? * 353)),
            "numberformat" => return c.same(st, |s, r, k| (s.fmt_of(r, k).num, s.num_text(r, k).cloned()), |v| Value::Long(self.key_of(v.0, v.1.as_deref()))),
            "cellprotection" => {
                let f = st.sheet(id, |s| s.fmt_of(g.r1, g.c1))?;
                made(m, "cellprotection", &[("islocked", Value::Bool(!f.unlocked))])
            }
            "topborder" | "bottomborder" | "leftborder" | "rightborder" | "topborder2" | "bottomborder2" | "leftborder2" | "rightborder2" => {
                let b = st.sheet(id, |s| s.fmt_of(g.r1, g.c1).border[side_of(n)])?;
                self.border_line(m, b, n.ends_with('2'))
            }
            "tableborder" | "tableborder2" => {
                let (b, e) = st.sheet(id, |s| (s.fmt_of(g.r1, g.c1).border, s.fmt_of(g.r2.min(ROWS - 1), g.c2).border))?;
                let two = n.ends_with('2');
                let l = |b| self.border_line(m, b, two);
                made(m, n, &[("leftline", l(b[0])), ("topline", l(b[2])), ("rightline", l(e[1])), ("bottomline", l(e[3])), ("isleftlinevalid", Value::Bool(true)), ("istoplinevalid", Value::Bool(true)), ("isrightlinevalid", Value::Bool(true)), ("isbottomlinevalid", Value::Bool(true))])
            }
            "cellstyle" => Value::text("Default"),
            "ismerged" => return self.xl(m, c, "mergecells", Vec::new()),
            "merge" => {
                let on = yes(m, a, 0)?;
                return self.xl(m, c, if on { "merge" } else { "unmerge" }, Vec::new());
            }
            "size" | "position" => {
                let (x, y) = if n == "size" { ("width", "height") } else { ("x", "y") };
                let (p, q) = if n == "size" { ("width", "height") } else { ("left", "top") };
                let (p, q) = (self.xl(m, c, p, Vec::new())?.to_f64()?, self.xl(m, c, q, Vec::new())?.to_f64()?);
                made(m, if n == "size" { "size" } else { "point" }, &[(x, long((p * MM).round() as i64)), (y, long((q * MM).round() as i64))])
            }
            "annotation" => self.give(Kind::Note(id, g.r1, g.c1)),
            "clearcontents" => {
                let k = whole(m, a, 0)?;
                self.clear(m, c, k)?;
                Value::Empty
            }
            "computefunction" => {
                let f = match whole(m, a, 0)? {
                    1 | 2 => "sum",
                    3 => "counta",
                    4 => "average",
                    5 => "max",
                    6 => "min",
                    7 => "product",
                    8 => "count",
                    9 => "stdev",
                    10 => "stdevp",
                    11 => "var",
                    12 => "varp",
                    _ => return Ok(Value::Double(0.0)),
                };
                let x = self.item(c);
                x.function(m, f, &Args::of(vec![x.cells(c.clone())]), true)?
            }
            "fillauto" => {
                let (way, n) = (whole(m, a, 0)?, whole(m, a, 1)?.max(1) as u32);
                self.fill(c, way, n)?;
                Value::Empty
            }
            "fillseries" => {
                let (way, mode, date) = (whole(m, a, 0)?, whole(m, a, 1)?, whole(m, a, 2)?);
                let (step, end) = (at(m, a, 3)?.to_f64()?, at(m, a, 4)?.to_f64()?);
                self.series(c, way, mode, date, step, end)?;
                Value::Empty
            }
            "queryemptycells" => return self.special(m, c, 4, Vec::new()),
            "queryvisiblecells" => return self.special(m, c, 12, Vec::new()),
            "queryformulacells" => {
                let k = whole(m, a, 0)?;
                return self.special(m, c, -4123, vec![Value::Long((k & 1) * 5 | k & 2 | (k & 4) * 4)]);
            }
            "querycontentcells" => {
                let k = whole(m, a, 0)?;
                let mut all = Vec::new();
                for (kind, l) in [(2, (k & 3 != 0).then_some(5)), (2, (k & 4 != 0).then_some(2)), (-4123, (k & 16 != 0).then_some(23)), (-4144, (k & 8 != 0).then_some(0))] {
                    if let Some(v) = l {
                        let v = if v == 0 { Vec::new() } else { vec![Value::Long(v)] };
                        if let Some(c) = self.cells_in(&self.special(m, c, kind, v)?) {
                            all.extend(c.areas.iter().copied());
                        }
                    }
                }
                self.give(Kind::Cells(c.with(super::excel::tidy(all))))
            }
            "queryintersection" => {
                let (of, x) = self.address(a.need(0, "")?)?;
                self.give(Kind::Cells(c.with(c.areas.iter().filter(|_| of == id).filter_map(|g| cross(*g, x)).collect())))
            }
            "createsortdescriptor" | "createfilterdescriptor" | "createsubtotaldescriptor" | "createfilterdescriptorbyobject" => list(Vec::new()),
            "sort" => {
                self.sort(m, c, a.need(0, "")?)?;
                Value::Empty
            }
            "filter" => {
                self.filter(m, c, a.need(0, "")?)?;
                Value::Empty
            }
            "createsearchdescriptor" | "createreplacedescriptor" => self.give(Kind::Finder(Rc::default())),
            "findfirst" | "findnext" | "findall" | "replaceall" => return self.find(m, c, n, a),
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                let t = t.strip_prefix(ROOT).unwrap_or(&t);
                Value::Bool(match t {
                    "sheet.sheetcell" | "table.cell" => c.areas.len() == 1 && g.one(),
                    "sheet.sheetcellrange" | "table.cellrange" => c.areas.len() == 1,
                    "sheet.sheetcellranges" => c.areas.len() != 1,
                    "table.cellproperties" | "style.characterproperties" => true,
                    _ => false,
                })
            }
            "implementationname" => Value::text(if c.areas.len() != 1 { "ScCellRangesObj" } else if g.one() { "ScCellObj" } else { "ScCellRangeObj" }),
            "text" | "start" | "end" | "createtextcursor" | "insertstring" | "conditionalformat" | "validation" | "autoformat" | "tablecolumns" | "charts" => return fail(format!("Macros in Voffice cannot use \"Cell.{n}\" yet")),
            _ => return unknown("Cell", n),
        })
    }

    /// `SpecialCells` gives an error when it finds nothing; LibreOffice gives an empty object.
    fn special(&self, m: &mut Machine, c: &Cells, kind: i32, mut l: Vec<Value>) -> Res<Value> {
        l.insert(0, Value::Long(kind));
        // One cell means the whole sheet in Excel.
        if c.areas.len() == 1 && c.first().one() {
            let all = self.xl(m, c, "specialcells", l);
            let hit = all.ok().and_then(|v| cells_of(&v)).is_some_and(|x| x.areas.iter().any(|g| cross(*g, c.first()).is_some()));
            return Ok(self.give(Kind::Cells(if hit { c.clone() } else { c.with(Vec::new()) })));
        }
        match self.xl(m, c, "specialcells", l) {
            Ok(v) => Ok(self.give(Kind::Cells(cells_of(&v).unwrap_or_else(|| c.with(Vec::new()))))),
            Err(e) if e.number == 1004 => Ok(self.give(Kind::Cells(c.with(Vec::new())))),
            Err(e) => Err(e),
        }
    }

    /// The flags of `clearContents`.
    fn clear(&self, m: &mut Machine, c: &Cells, k: i32) -> Res<()> {
        let st = &self.st;
        st.guard(c)?;
        if k & 23 == 23 {
            self.xl(m, c, "clearcontents", Vec::new())?;
        } else if k & 23 != 0 {
            let id = c.sheet;
            let mut gone = Vec::new();
            for g in c.worked(st)? {
                let cells: Vec<(u32, u32, String)> = st.sheet(id, |s| s.filled().filter(|x| g.has(x.0 .0, x.0 .1)).map(|x| (x.0 .0, x.0 .1, s.raw(x.0 .0, x.0 .1))).collect())?;
                for (r, col, t) in cells {
                    let kind = if t.starts_with('=') {
                        16
                    } else if let crate::Value::Text(_) = st.raw_value(id, r, col)? {
                        4
                    } else {
                        let date = st.sheet(id, |s| super::excel::kind_at(s, r, col) == 1)?;
                        if date { 2 } else { 1 }
                    };
                    if k & kind != 0 {
                        gone.push((r, col));
                    }
                }
            }
            st.change(id, |s| gone.iter().for_each(|(r, c)| s.set(*r, *c, "")))?;
        }
        if k & 8 != 0 {
            self.xl(m, c, "clearcomments", Vec::new())?;
        }
        if k & (32 | 64) != 0 {
            self.xl(m, c, "clearformats", Vec::new())?;
        }
        Ok(())
    }

    /// The first `n` lines of the range fill the others.
    fn fill(&self, c: &Cells, way: i32, n: u32) -> Res<()> {
        let g = c.first();
        let from = match way {
            0 => Range { r2: (g.r1 + n - 1).min(g.r2), ..g },
            1 => Range { c2: (g.c1 + n - 1).min(g.c2), ..g },
            2 => Range { r1: g.r2.saturating_sub(n - 1).max(g.r1), ..g },
            _ => Range { c1: g.c2.saturating_sub(n - 1).max(g.c1), ..g },
        };
        if from == g {
            return Ok(());
        }
        // LibreOffice counts on also from one number.
        self.item(c).auto_fill(&Cells::one(c.sheet, from), c, 2)
    }

    fn series(&self, c: &Cells, way: i32, mode: i32, date: i32, step: f64, end: f64) -> Res<()> {
        let (st, g, id) = (&self.st, c.first(), c.sheet);
        if mode == 0 || mode == 4 {
            return self.fill(c, way, 1);
        }
        if count(g) > 2_000_000 {
            return fail("The range is too large");
        }
        st.guard(c)?;
        let down = way == 0 || way == 2;
        let (lines, len) = if down { (cols_of(g), rows_of(g)) } else { (rows_of(g), cols_of(g)) };
        for l in 0..lines {
            let at = |k: u32| match way {
                0 => (g.r1 + k, g.c1 + l),
                1 => (g.r1 + l, g.c1 + k),
                2 => (g.r2 - k, g.c1 + l),
                _ => (g.r1 + l, g.c2 - k),
            };
            let p = at(0);
            let crate::Value::Number(first) = st.raw_value(id, p.0, p.1)? else { continue };
            let mut v = first;
            for k in 1..len {
                v = match (mode, date) {
                    (2, _) => v * step,
                    (3, 1) => {
                        let mut d = v;
                        for _ in 0..(step.abs() as u32).min(100_000) {
                            d += step.signum();
                            while matches!(d.floor().rem_euclid(7.0) as u32, 0 | 1) {
                                d += step.signum();
                            }
                        }
                        d
                    }
                    (3, 2) => crate::funcs::date::add_months(first.floor() as i64, step as i64 * i64::from(k), false) as f64,
                    (3, 3) => crate::funcs::date::add_months(first.floor() as i64, step as i64 * 12 * i64::from(k), false) as f64,
                    _ => first + step * f64::from(k),
                };
                let p = at(k);
                if step >= 0.0 && v > end || step < 0.0 && v < end {
                    st.put(id, p.0, p.1, &Value::Empty)?;
                    continue;
                }
                st.put(id, p.0, p.1, &Value::Double(v))?;
            }
        }
        Ok(())
    }

    /// The values of an array of PropertyValue, by their names in small letters.
    fn properties(&self, m: &mut Machine, v: &Value) -> Res<Vec<(String, Value)>> {
        let l = match v {
            Value::Array(l) => l.borrow().items.clone(),
            Value::Fields(_) => vec![v.clone()],
            _ => return Ok(Vec::new()),
        };
        let mut out = Vec::new();
        for p in l {
            if let (Some(n), Some(v)) = (field_of(&p, "name"), field_of(&p, "value")) {
                out.push((n.to_text()?.to_lowercase(), v));
            }
        }
        let _ = m;
        Ok(out)
    }

    fn sort(&self, m: &mut Machine, c: &Cells, d: &Value) -> Res<()> {
        let l = self.properties(m, d)?;
        let get = |n: &str| l.iter().find(|x| x.0 == n).map(|x| &x.1);
        let on = |n: &str| get(n).and_then(|v| v.to_bool().ok());
        let g = c.first();
        let mut keys = Vec::new();
        if let Some(Value::Array(f)) = get("sortfields") {
            for f in &f.borrow().items {
                let up = field_of(f, "isascending").or_else(|| field_of(f, "sortascending")).map_or(Ok(true), |v| v.to_bool())?;
                let k = line(number_of(f, "field")? as i32, cols_of(g))?;
                keys.push((Cells::one(c.sheet, Range::cell(g.r1, g.c1 + k)), up));
            }
        }
        let sideways = on("issortcolumns").unwrap_or(false);
        let header = if on("containsheader").unwrap_or(false) { 1 } else { 2 };
        self.item(c).sort(&Sorter { sheet: c.sheet, keys, cells: Some(c.clone()), header, sideways })
    }

    /// Rows that do not meet the conditions of a filter descriptor are hidden.
    fn filter(&self, m: &mut Machine, c: &Cells, d: &Value) -> Res<()> {
        let g = c.first();
        let st = &self.st;
        let l = self.properties(m, d)?;
        let fields = match d {
            Value::Object(Obj::Thing(_)) => None,
            _ => l.iter().find(|x| x.0 == "filterfields").map(|x| x.1.clone()),
        };
        st.change(c.sheet, |s| s.filter = None)?;
        let Some(Value::Array(f)) = fields else { return Ok(()) };
        for f in &f.borrow().items {
            let k = number_of(f, "field")?;
            let v = if field_of(f, "isnumeric").is_some_and(|v| v.to_bool().unwrap_or(false)) { field_of(f, "numericvalue") } else { field_of(f, "stringvalue") };
            let v = v.map_or(Ok("".into()), |v| v.to_text())?.to_string();
            let (sign, op) = match number_of(f, "operator")? {
                0 => ("=".to_string(), 1),
                1 => ("<>".to_string(), 1),
                2 => (format!("={v}"), 1),
                3 => (format!("<>{v}"), 1),
                4 => (format!(">{v}"), 1),
                5 => (format!(">={v}"), 1),
                6 => (format!("<{v}"), 1),
                7 => (format!("<={v}"), 1),
                8 => (v, 3),
                9 => (v, 5),
                10 => (v, 4),
                11 => (v, 6),
                12 => (format!("=*{v}*"), 1),
                13 => (format!("<>*{v}*"), 1),
                14 => (format!("={v}*"), 1),
                15 => (format!("<>{v}*"), 1),
                16 => (format!("=*{v}"), 1),
                _ => (format!("<>*{v}"), 1),
            };
            self.xl(m, &Cells::one(c.sheet, g), "autofilter", vec![long(k + 1), Value::text(sign), Value::Long(op)])?;
        }
        Ok(())
    }

    fn find(&self, m: &mut Machine, c: &Cells, n: &str, a: &Args) -> Res<Value> {
        let d = a.need(usize::from(n == "findnext"), "")?;
        let Value::Object(Obj::Thing(t)) = d else { return fault(13) };
        let Some(Uno { kind: Kind::Finder(f), .. }) = t.any().downcast_ref::<Uno>() else { return fault(13) };
        let f = f.borrow().clone();
        if n == "replaceall" {
            return Ok(long(self.replace_all(m, c, &f)? as i64));
        }
        let hits = self.hits(c, &f)?;
        if n == "findall" {
            let l: Vec<Range> = hits.iter().map(|h| Range::cell(h.0, h.1)).collect();
            return Ok(if l.is_empty() { Value::Nothing } else { self.give(Kind::Cells(c.with(super::excel::tidy(l)))) });
        }
        let order = |p: &(u32, u32)| if f.by_cols { (p.1, p.0) } else { *p };
        let hit = if n == "findnext" {
            let from = self.cells_in(a.need(0, "")?).map_or_else(|| fault(13), Ok)?.first();
            let from = order(&(from.r1, from.c1));
            hits.iter().find(|h| if f.back { order(h) < from } else { order(h) > from })
        } else {
            hits.first()
        };
        Ok(hit.map_or(Value::Nothing, |h| self.cells(c.sheet, Range::cell(h.0, h.1))))
    }

    fn hits(&self, c: &Cells, f: &Finder) -> Res<Vec<(u32, u32)>> {
        if f.what.is_empty() {
            return Ok(Vec::new());
        }
        let order = |p: &(u32, u32)| if f.by_cols { (p.1, p.0) } else { *p };
        let sorted = |mut l: Vec<(u32, u32)>| {
            l.sort_by_key(order);
            if f.back {
                l.reverse();
            }
            l
        };
        if f.regular {
            let re = Self::pattern(f)?;
            let mut out = Vec::new();
            for (r, k, t) in self.texts(c, f.place)? {
                let l: Vec<char> = t.chars().collect();
                let all = re.find_all(&l).map_err(|()| Fault { number: 5, text: "The regular expression needs too much time".into() })?;
                if all.iter().any(|h| h[0].is_some_and(|h| !f.words || h == (0, l.len()))) {
                    out.push((r, k));
                }
            }
            return Ok(sorted(out));
        }
        let place = match f.place {
            1 => -4163,
            2 => -4144,
            _ => -4123,
        };
        self.item(c).hits(c, &Search { what: f.what.clone(), place, whole: f.words, by_cols: f.by_cols, back: f.back, case: f.case }).map(sorted)
    }

    fn pattern(f: &Finder) -> Res<Regex> {
        Regex::new(&f.what, !f.case).ok_or_else(|| Fault { number: 5, text: "The regular expression has a fault".into() })
    }

    /// The texts of the cells of a range: formulas, shown texts or notes.
    fn texts(&self, c: &Cells, place: i32) -> Res<Vec<(u32, u32, String)>> {
        let (st, id) = (&self.st, c.sheet);
        let inside = |r: u32, k: u32| c.areas.iter().any(|g| g.has(r, k));
        if place == 2 {
            return st.sheet(id, |s| s.comments.iter().filter(|x| inside(x.0 .0, x.0 .1)).map(|x| (x.0 .0, x.0 .1, x.1.clone())).collect());
        }
        let l: Vec<(u32, u32)> = st.sheet(id, |s| s.filled().map(|x| x.0).filter(|x| inside(x.0, x.1)).collect())?;
        l.into_iter()
            .map(|(r, k)| {
                let t = if place == 1 { st.shown(id, r, k)? } else { st.sheet(id, |s| s.raw(r, k))? };
                Ok((r, k, t.strip_prefix('\'').map_or_else(|| t.clone(), str::to_string)))
            })
            .collect()
    }

    fn replace_all(&self, m: &mut Machine, c: &Cells, f: &Finder) -> Res<usize> {
        let hits = self.hits(c, f)?;
        if !f.regular {
            self.item(c).replace(m, c, &f.what, &f.with, f.words, f.case)?;
            return Ok(hits.len());
        }
        self.st.guard(c)?;
        let re = Self::pattern(f)?;
        for (r, k) in &hits {
            let (r, k) = (*r, *k);
            let raw = self.st.sheet(c.sheet, |s| s.raw(r, k))?;
            let l: Vec<char> = raw.strip_prefix('\'').unwrap_or(&raw).chars().collect();
            let new = re.replaced(&l, &f.with).map_err(|()| Fault { number: 5, text: "The regular expression needs too much time".into() })?;
            let new = if raw.starts_with('=') || new.parse::<f64>().is_ok() { new } else { crate::sheet::text_raw(&new).into_owned() };
            self.st.put_raw(c.sheet, r, k, &new, None)?;
        }
        Ok(hits.len())
    }

    // ------------------------------------------------------------ rows and columns

    fn lines(&self, m: &mut Machine, c: &Cells, rows: bool, n: &str, a: &Args) -> Res<Value> {
        let (st, id, g) = (&self.st, c.sheet, c.first());
        let (first, last) = if rows { (g.r1, g.r2) } else { (g.c1, g.c2) };
        let full = |x: u32, y: u32| if rows { Range { r1: x, r2: y, c1: 0, c2: COLS - 1 } } else { Range { c1: x, c2: y, r1: 0, r2: ROWS - 1 } };
        let part = |x: u32| Kind::Lines(Cells::one(id, if rows { Range { r1: x, r2: x, ..g } } else { Range { c1: x, c2: x, ..g } }), rows);
        let whole_lines = Cells { by: if rows { By::Rows } else { By::Cols }, ..Cells::one(id, full(first, last)) };
        Ok(match n {
            "count" => long(last - first + 1),
            "" | "getbyindex" | "getbyname" => match at(m, a, 0)? {
                Value::Text(t) if !rows => {
                    let k = crate::col_index(&t.to_uppercase());
                    self.give(part(line(k as i32, last + 1)?))
                }
                v => self.give(part(first + line(v.to_i32()?, last - first + 1)?)),
            },
            "hasbyname" => Value::Bool(crate::col_index(&words(m, a, 0)?.to_uppercase()) <= last),
            "elementnames" => list((first..=last).map(|k| Value::text(crate::col_name(k))).collect()),
            "name" => Value::text(crate::col_name(first)),
            "insertbyindex" | "removebyindex" => {
                let (i, k) = (whole(m, a, 0)?, whole(m, a, 1)?);
                let i = first + line(i, last - first + 1)?;
                if k < 1 {
                    return fault(5);
                }
                let c = Cells::one(id, full(i, (i + k as u32 - 1).min(if rows { ROWS } else { COLS } - 1)));
                self.xl(m, &c, if n == "insertbyindex" { "insert" } else { "delete" }, Vec::new())?;
                Value::Empty
            }
            "width" => long((self.xl(m, &Cells::one(id, full(first, first)), "width", Vec::new())?.to_f64()? * MM).round() as i64),
            "height" => {
                let h = st.sheet(id, |s| Grid::of(s, &mut guess).rows.size(first))?;
                long((h * 0.75 * MM).round() as i64)
            }
            "optimalwidth" => Value::Bool(st.sheet(id, |s| s.col_width(first).is_none())?),
            "optimalheight" => Value::Bool(st.sheet(id, |s| !s.row_heights.contains_key(&first))?),
            "isvisible" => Value::Bool(!self.xl(m, &whole_lines, "hidden", Vec::new())?.to_bool()?),
            "isfiltered" => Value::Bool(st.sheet(id, |s| !s.row_visible(first) && !s.hidden_rows.contains(&first))?),
            "isstartofnewpage" | "ismanualpagebreak" => Value::Bool(self.item(c).break_list(id, rows)?.contains(&first)),
            "supportsservice" => Value::Bool(words(m, a, 0)?.to_lowercase().starts_with(&format!("{ROOT}table.table"))),
            _ => return self.range(m, c, n, a),
        })
    }

    fn set_lines(&self, m: &mut Machine, c: &Cells, rows: bool, n: &str, v: &Value) -> Res<bool> {
        let (st, id, g) = (&self.st, c.sheet, c.first());
        let (first, last) = if rows { (g.r1, g.r2) } else { (g.c1, g.c2) };
        let full = Cells { by: if rows { By::Rows } else { By::Cols }, ..Cells::one(id, if rows { Range { c1: 0, c2: COLS - 1, ..g } } else { Range { r1: 0, r2: ROWS - 1, ..g } }) };
        let x = self.item(&full);
        match n {
            "width" => {
                // 1/100 mm in the letters of the usual font: a pixel is 1/96 inch, and a letter 7 pixels and 5 more at the end.
                let px = f64::from(v.to_i32()?.max(0)) / 2540.0 * 96.0;
                let w = (px / 7.0) as f32;
                st.change(id, |s| (first..=last).for_each(|k| s.set_col_width(k, Some(w))))?;
            }
            "height" => {
                let h = (f64::from(v.to_i32()?.max(0)) / MM * 4.0).round() / 4.0;
                x.set_range(m, &full, "rowheight", &Args::default(), Value::Double(h.min(409.5)))?;
            }
            "optimalwidth" | "optimalheight" => {
                if v.to_bool()? {
                    x.range(m, &full, "autofit", &Args::default())?;
                }
            }
            "isvisible" => x.set_range(m, &full, "hidden", &Args::default(), Value::Bool(!v.to_bool()?))?,
            "isstartofnewpage" => {
                let mut l = x.break_list(id, rows)?;
                l.retain(|k| *k != first);
                if v.to_bool()? && first > 0 {
                    l.push(first);
                }
                x.set_breaks(id, rows, l)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    // ------------------------------------------------------------ the cursor

    fn cursor(&self, m: &mut Machine, id: u32, k: &Rc<Cell<Range>>, n: &str, a: &Args) -> Res<Value> {
        let (st, g) = (&self.st, k.get());
        let new = match n {
            "gotostartofusedarea" | "gotoendofusedarea" => {
                // The end counts looks too, the start does not.
                let u = if n == "gotoendofusedarea" { st.used(id)? } else { self.filled(id)? };
                let to = if n == "gotoendofusedarea" { (u.r2, u.c2) } else { (u.r1, u.c1) };
                if yes(m, a, 0)? {
                    Range { r1: g.r1.min(to.0), c1: g.c1.min(to.1), r2: if g == Cells::all(id).first() { to.0 } else { g.r2.max(to.0) }, c2: if g == Cells::all(id).first() { to.1 } else { g.c2.max(to.1) } }
                } else {
                    Range::cell(to.0, to.1)
                }
            }
            "gotostart" | "gotoend" => {
                let u = st.on(id, Range::cell(g.r1, g.c1), |e| e.region(g.r1, g.c1))?;
                if n == "gotostart" { Range::cell(u.r1, u.c1) } else { Range::cell(u.r2, u.c2) }
            }
            "gotonext" => Range::cell(g.r1, (g.c1 + 1).min(COLS - 1)),
            "gotoprevious" => Range::cell(g.r1, g.c1.saturating_sub(1)),
            "gotooffset" => super::excel::moved(g, i64::from(whole(m, a, 1)?), i64::from(whole(m, a, 0)?)).ok_or_else(outside)?,
            "collapsetocurrentregion" => st.on(id, Range::cell(g.r1, g.c1), |e| e.region(g.r1, g.c1))?,
            "collapsetomergedarea" => st.sheet(id, |s| s.merges.iter().map(|x| Range { r1: x[0], c1: x[1], r2: x[2], c2: x[3] }).find(|x| cross(*x, g).is_some()))?.unwrap_or(g),
            "expandtoentirecolumns" => Range { r1: 0, r2: ROWS - 1, ..g },
            "expandtoentirerows" => Range { c1: 0, c2: COLS - 1, ..g },
            "collapsetosize" => {
                let (w, h) = (whole(m, a, 0)?.max(1) as u32, whole(m, a, 1)?.max(1) as u32);
                Range { r2: (g.r1 + h - 1).min(ROWS - 1), c2: (g.c1 + w - 1).min(COLS - 1), ..g }
            }
            _ => return self.range(m, &Cells::one(id, g), n, a),
        };
        k.set(new);
        Ok(Value::Empty)
    }

    // ------------------------------------------------------------ the window

    fn controller(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        Ok(match n {
            "activesheet" => self.give(Kind::Sheet(st.active())),
            "selection" => self.give(Kind::Cells(st.selection())),
            "select" => {
                let Some(c) = self.cells_in(a.need(0, "")?) else { return Ok(Value::Bool(false)) };
                if c.areas.is_empty() {
                    return Ok(Value::Bool(false));
                }
                self.item(&c).open_sheet(c.sheet)?;
                st.select(&c);
                Value::Bool(true)
            }
            "frame" => self.give(Kind::Frame),
            "model" => self.give(Kind::Doc),
            "freezeatposition" => {
                let (k, r) = (whole(m, a, 0)?.max(0) as u32, whole(m, a, 1)?.max(0) as u32);
                st.change(st.active(), |s| (s.freeze_rows, s.freeze_cols) = (r, k))?;
                Value::Empty
            }
            "hasfrozenpanes" => Value::Bool(st.sheet(st.active(), |s| s.freeze_rows + s.freeze_cols > 0)?),
            "firstvisiblerow" | "firstvisiblecolumn" => Item::new(st, What::Window).kept(n).unwrap_or(Value::Long(0)),
            "zoomvalue" => Item::new(st, What::Window).kept(n).unwrap_or(Value::Long(100)),
            "statusindicator" => self.give(Kind::Quiet("StatusIndicator")),
            "supportsservice" => Value::Bool(false),
            _ => return Item::new(st, What::Window).kept(n).map_or_else(|| unknown("CurrentController", n), Ok),
        })
    }

    // ------------------------------------------------------------ names and formats

    fn names(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let x = Item::new(&self.st, What::Names(None));
        let all = x.name_list(None)?;
        let find = |t: &str| all.iter().find(|x| x.1.eq_ignore_ascii_case(t)).map(|x| x.1.clone());
        Ok(match n {
            "count" => long(all.len() as i64),
            "haselements" => Value::Bool(!all.is_empty()),
            "elementnames" => list(all.iter().map(|x| Value::text(&*x.1)).collect()),
            "hasbyname" => Value::Bool(find(&words(m, a, 0)?).is_some()),
            "" | "getbyname" | "getbyindex" => match at(m, a, 0)? {
                Value::Text(t) => match find(&t) {
                    Some(t) => self.give(Kind::Name(t)),
                    None => return fault_with(1, format!("There is no name \"{}\"", &*t)),
                },
                v => match usize::try_from(v.to_i32()?).ok().and_then(|i| all.get(i)) {
                    Some(t) => self.give(Kind::Name(t.1.clone())),
                    None => return Err(outside()),
                },
            },
            "addnewbyname" => {
                let (name, to) = (words(m, a, 0)?, words(m, a, 1)?);
                if find(&name).is_some() {
                    return fault_with(1, format!("There is a name \"{name}\" already"));
                }
                x.add_name(None, &name, excel_name(to.trim_start_matches('=')))?;
                Value::Empty
            }
            "removebyname" => {
                let name = words(m, a, 0)?;
                let Some(t) = find(&name) else { return fault_with(1, format!("There is no name \"{name}\"")) };
                x.set_name(None, &t, None)?;
                Value::Empty
            }
            _ => return unknown("NamedRanges", n),
        })
    }

    fn formats(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "querykey" => {
                let code = words(m, a, 0)?;
                let known = (0..=15u8).any(|k| numfmt::code_text(k).is_some_and(|c| c.eq_ignore_ascii_case(&code))) || self.st.codes.borrow().contains(&code);
                Value::Long(if known { self.key(&code) } else { -1 })
            }
            "addnew" | "addnewconverted" => {
                let code = words(m, a, 0)?;
                if code.is_empty() || code.len() > 500 {
                    return fault(5);
                }
                Value::Long(self.key(&code))
            }
            "" | "getbykey" => {
                let k = whole(m, a, 0)?;
                if self.code(k).is_none() && k != 0 {
                    return Err(outside());
                }
                self.give(Kind::Format(k))
            }
            "removebykey" | "attachnumberformatssupplier" => Value::Empty,
            "standardindex" | "getstandardindex" => Value::Long(0),
            "getstandardformat" | "getformatforlocale" => Value::Long(match whole(m, a, 0)? {
                2 => self.key("dd/mm/yyyy"),
                4 => self.key("hh:mm:ss"),
                6 => self.key("dd/mm/yyyy hh:mm"),
                16 => self.key("0.00"),
                32 => self.key("0.00E+00"),
                128 => self.key("0.00%"),
                256 => self.key("@"),
                _ => 0,
            }),
            "convertnumbertostring" => {
                let (k, v) = (whole(m, a, 0)?, at(m, a, 1)?.to_f64()?);
                Value::text(self.code(k).map_or_else(|| numfmt::fmt(v), |c| numfmt::fmt_custom(v, &c)))
            }
            _ => return unknown("NumberFormats", n),
        })
    }

    // ------------------------------------------------------------ recorded commands

    /// `dispatcher.executeDispatch(frame, ".uno:Bold", "", 0, args)`.
    fn dispatch(&self, m: &mut Machine, a: &Args) -> Res<Value> {
        let url = words(m, a, 1)?;
        let name = url.strip_prefix(".uno:").unwrap_or(&url).to_lowercase();
        let l = match a.items.get(4) {
            Some(v) => self.properties(m, v)?,
            None => Vec::new(),
        };
        let st = self.st.clone();
        let get = |n: &str| l.iter().find(|x| x.0 == n || x.0.rsplit('.').next() == Some(n)).map(|x| x.1.clone());
        let first = l.first().map(|x| x.1.clone());
        let on = |n: &str, now: bool| get(n).or_else(|| first.clone()).map_or(Ok(!now), |v| v.to_bool());
        let c = st.selection();
        let id = c.sheet;
        let g = c.first();
        let cell = {
            let ed = st.ed.borrow();
            ed.0.active
        };
        let font = Item::new(&st, What::Font(c.clone()));
        let x = self.item(&c);
        let look = st.sheet(id, |s| s.fmt_of(cell.0, cell.1))?;
        let rows = Cells { by: By::Rows, ..c.with(c.areas.iter().map(|g| Range { c1: 0, c2: COLS - 1, ..*g }).collect()) };
        let cols = Cells { by: By::Cols, ..c.with(c.areas.iter().map(|g| Range { r1: 0, r2: ROWS - 1, ..*g }).collect()) };
        let go = |g: Range| st.select(&Cells::one(id, g));
        match name.as_str() {
            "gotocell" => {
                let t = get("topoint").map_or_else(|| fault(5), |v| v.to_text())?;
                let to = st.parse(id, &excel_name(&t))?;
                x.open_sheet(to.sheet)?;
                st.select(&to);
            }
            "enterstring" => {
                let t = get("stringname").or(first).map_or_else(|| fault(5), |v| v.to_text())?;
                st.guard(&Cells::one(id, Range::cell(cell.0, cell.1)))?;
                st.put(id, cell.0, cell.1, &Value::Text(t))?;
            }
            "bold" => font.set_font(&c, "bold", Value::Bool(on("bold", look.bold)?))?,
            "italic" => font.set_font(&c, "italic", Value::Bool(on("italic", look.italic)?))?,
            "underline" => {
                let k = get("underlinestyle").map_or(Ok(i32::from(!look.underline)), |v| v.to_i32())?;
                font.set_font(&c, "underline", Value::Long(if k == 0 { -4142 } else { 2 }))?;
            }
            "strikeout" => font.set_font(&c, "strikethrough", Value::Bool(on("strikeout", more_of(&look).strike)?))?,
            "fontheight" => {
                let v = get("height").or(first).map_or_else(|| fault(5), Ok)?;
                font.set_font(&c, "size", v)?;
            }
            "charfontname" => {
                let v = get("familyname").or(first).map_or_else(|| fault(5), Ok)?;
                font.set_font(&c, "name", v)?;
            }
            "color" | "fontcolor" | "backgroundcolor" => {
                let v = argb(&first.map_or_else(|| fault(5), Ok)?)?;
                st.guard(&c)?;
                c.format(&st, |f| if name == "backgroundcolor" { f.fill = v } else { f.color = v })?;
            }
            "alignleft" | "commonalignleft" | "leftpara" | "commonalignhorizontaldefault" | "alignhorizontalcenter" | "commonalignhorizontalcenter" | "centerpara" | "alignright" | "commonalignright" | "rightpara" | "alignblock" | "commonalignjustified" | "justifypara" => {
                let v = if name.contains("default") {
                    1
                } else if name.contains("left") {
                    -4131
                } else if name.contains("center") {
                    -4108
                } else if name.contains("right") {
                    -4152
                } else {
                    -4130
                };
                x.set_range(m, &c, "horizontalalignment", &Args::default(), Value::Long(v))?;
            }
            "aligntop" | "commonaligntop" | "alignverticalcenter" | "commonalignverticalcenter" | "alignbottom" | "commonalignbottom" | "cellvertctr" | "cellvertbottom" | "cellverttop" => {
                let v = if name.ends_with("top") {
                    -4160
                } else if name.ends_with("bottom") {
                    -4107
                } else {
                    -4108
                };
                x.set_range(m, &c, "verticalalignment", &Args::default(), Value::Long(v))?;
            }
            "wraptext" => {
                let v = on("wraptext", look.wrap)?;
                x.set_range(m, &c, "wraptext", &Args::default(), Value::Bool(v))?;
            }
            "togglemergecells" | "mergecells" | "splitcells" | "splitcell" => {
                let merged = x.range(m, &c, "mergecells", &Args::default())?.to_bool().unwrap_or(true);
                let n = if name.starts_with("split") || merged && name == "togglemergecells" { "unmerge" } else { "merge" };
                x.range(m, &c, n, &Args::default())?;
                if n == "merge" && name == "togglemergecells" {
                    x.set_range(m, &c, "horizontalalignment", &Args::default(), Value::Long(-4108))?;
                }
            }
            "numberformatvalue" => {
                let k = first.map_or_else(|| fault(5), |v| v.to_i32())?;
                self.set_range(m, &c, "numberformat", Value::Long(k))?;
            }
            "numberformatstandard" | "numberformatpercent" | "numberformatcurrency" | "numberformatdate" | "numberformatscientific" | "numberformattime" | "numberformatdecimal" => {
                let code = match name.trim_start_matches("numberformat") {
                    "percent" => "0.00%",
                    "currency" => "$#,##0.00",
                    "date" => "dd/mm/yyyy",
                    "scientific" => "0.00E+00",
                    "time" => "hh:mm:ss",
                    "decimal" => "#,##0.00",
                    _ => "General",
                };
                x.set_range(m, &c, "numberformat", &Args::default(), Value::text(code))?;
            }
            "copy" | "cut" => {
                x.range(m, &c, &name, &Args::default())?;
            }
            "paste" | "pasteonlyvalue" | "pasteonlytext" | "pasteonlyformula" | "pastespecial" => {
                let how = match name.as_str() {
                    "pasteonlyvalue" | "pasteonlytext" => -4163,
                    "pasteonlyformula" => -4123,
                    _ => -4104,
                };
                x.range(m, &c, "pastespecial", &Args::of(vec![Value::Long(how)]))?;
            }
            "insertcontents" => {
                let flags = get("flags").map_or(Ok("A".into()), |v| v.to_text())?.to_uppercase();
                let op = match get("formulacommand").map_or(Ok(0), |v| v.to_i32())? {
                    1 => 2,
                    2 => 3,
                    3 => 4,
                    4 => 5,
                    _ => -4142,
                };
                let (skip, turn) = (get("skipemptycells").map_or(Ok(false), |v| v.to_bool())?, get("transpose").map_or(Ok(false), |v| v.to_bool())?);
                let has = |c: char| flags.contains('A') || flags.contains(c);
                let how = match (has('S') || has('V') || has('D'), has('F'), has('T')) {
                    (_, true, true) => -4104,
                    (_, true, false) => -4123,
                    (true, false, true) => 12,
                    (true, false, false) => -4163,
                    (false, false, true) => -4122,
                    _ => return Ok(Value::Empty),
                };
                x.range(m, &c, "pastespecial", &Args::of(vec![Value::Long(how), Value::Long(op), Value::Bool(skip), Value::Bool(turn)]))?;
            }
            "clearcontents" => {
                self.clear(m, &c, 23)?;
            }
            "clear" | "delete" => {
                let flags = get("flags").map_or(Ok("SVDFN".into()), |v| v.to_text())?.to_uppercase();
                let bit = |c: char, b: i32| if flags.contains('A') || flags.contains(c) { b } else { 0 };
                self.clear(m, &c, bit('V', 1) | bit('D', 2) | bit('S', 4) | bit('N', 8) | bit('F', 16) | bit('T', 32))?;
            }
            "insertrows" | "insertrowsbefore" | "insertcolumns" | "insertcolumnsbefore" => {
                let c = if name.contains("rows") { &rows } else { &cols };
                x.range(m, c, "insert", &Args::default())?;
            }
            "insertrowsafter" | "insertcolumnsafter" => {
                let (c, by) = if name.contains("rows") { (&rows, (rows_of(g), 0)) } else { (&cols, (0, cols_of(g))) };
                let l = c.areas.iter().filter_map(|g| super::excel::moved(*g, i64::from(by.0), i64::from(by.1))).collect();
                x.range(m, &c.with(l), "insert", &Args::default())?;
            }
            "deleterows" | "deletecolumns" => {
                let c = if name.contains("rows") { &rows } else { &cols };
                x.range(m, c, "delete", &Args::default())?;
            }
            "insertcell" | "deletecell" => {
                let f = get("flags").map_or(Ok("V".into()), |v| v.to_text())?.to_uppercase();
                let (c, way) = match f.chars().next() {
                    Some('R') if name == "insertcell" => (&rows, -4121),
                    Some('R') => (&rows, -4162),
                    Some('C') => (&cols, -4161),
                    Some('>' | 'L') => (&c, -4159),
                    _ => (&c, -4162),
                };
                x.range(m, c, if name == "insertcell" { "insert" } else { "delete" }, &Args::of(vec![Value::Long(way)]))?;
            }
            "hiderow" | "showrow" => x.set_range(m, &rows, "hidden", &Args::default(), Value::Bool(name == "hiderow"))?,
            "hidecolumn" | "showcolumn" => x.set_range(m, &cols, "hidden", &Args::default(), Value::Bool(name == "hidecolumn"))?,
            "setoptimalcolumnwidth" | "setoptimalcolumnwidthdirect" => {
                x.range(m, &cols, "autofit", &Args::default())?;
            }
            "setoptimalrowheight" => {
                x.range(m, &rows, "autofit", &Args::default())?;
            }
            "columnwidth" => {
                let v = first.map_or_else(|| fault(5), Ok)?;
                self.set_lines(m, &cols, false, "width", &v)?;
            }
            "rowheight" => {
                let v = first.map_or_else(|| fault(5), Ok)?;
                self.set_lines(m, &rows, true, "height", &v)?;
            }
            "selectall" => go(Cells::all(id).first()),
            "selectrow" => go(rows.first()),
            "selectcolumn" => go(cols.first()),
            "goright" | "goleft" | "godown" | "goup" | "gorightsel" | "goleftsel" | "godownsel" | "goupsel" => {
                let by = i64::from(get("by").map_or(Ok(1), |v| v.to_i32())?);
                let keep = name.ends_with("sel") || get("sel").map_or(Ok(false), |v| v.to_bool())?;
                let (dr, dc) = match name.trim_end_matches("sel") {
                    "goright" => (0, by),
                    "goleft" => (0, -by),
                    "godown" => (by, 0),
                    _ => (-by, 0),
                };
                let corner = st.ed.borrow().0.corner;
                let from = if keep { corner } else { cell };
                let to = ((i64::from(from.0) + dr).clamp(0, i64::from(ROWS) - 1) as u32, (i64::from(from.1) + dc).clamp(0, i64::from(COLS) - 1) as u32);
                if keep { st.ed.borrow_mut().0.select(cell, to) } else { go(Range::cell(to.0, to.1)) }
            }
            "gotostart" => go(Range::cell(0, 0)),
            "gotoendofdata" | "gotoend" => {
                let u = self.filled(id)?;
                go(Range::cell(u.r2, u.c2));
            }
            "gotostartofrow" => go(Range::cell(cell.0, 0)),
            "gotoendofrow" => go(Range::cell(cell.0, self.filled(id)?.c2)),
            "godowntoendofdata" | "gouptostartofdata" | "gorighttoendofdata" | "golefttostartofdata" | "godowntoendofdatasel" | "gorighttoendofdatasel" | "gouptostartofdatasel" | "golefttostartofdatasel" => {
                let way = if name.starts_with("godown") {
                    -4121
                } else if name.starts_with("goup") {
                    -4162
                } else if name.starts_with("goright") {
                    -4161
                } else {
                    -4159
                };
                let one = Cells::one(id, Range::cell(cell.0, cell.1));
                let to = x.range(m, &one, "end", &Args::of(vec![Value::Long(way)]))?;
                let to = cells_of(&to).map_or(one.first(), |c| c.first());
                if name.ends_with("sel") { st.ed.borrow_mut().0.select(cell, (to.r1, to.c1)) } else { go(to) }
            }
            "jumptotable" => {
                let n = get("nr").or(first).map_or_else(|| fault(5), |v| v.to_i32())?;
                x.open_sheet(self.id_at(i64::from(n) - 1)?)?;
            }
            "jumptonexttable" | "jumptoprevtable" => {
                let i = st.index(id)? as i64;
                if let Ok(id) = self.id_at(if name == "jumptonexttable" { i + 1 } else { i - 1 }) {
                    x.open_sheet(id)?;
                }
            }
            "insert" | "insertsheet" => {
                let n = get("index").map_or(Ok(i32::MAX), |v| v.to_i32())?;
                let title = get("name").map_or_else(|| fault(5), |v| v.to_text())?;
                self.sheets(m, "insertnewbyname", &Args::of(vec![Value::Text(title.clone()), Value::Long(n.saturating_sub(1))]))?;
                x.open_sheet(self.named(&title)?)?;
            }
            "remove" => {
                let i = get("index").map_or(Ok(st.index(id)? as i32 + 1), |v| v.to_i32())?;
                let name = st.sheet(self.id_at(i64::from(i) - 1)?, |s| s.name.clone())?;
                self.sheets(m, "removebyname", &Args::of(vec![Value::text(name)]))?;
            }
            "renametable" | "name" => {
                let t = get("name").map_or_else(|| fault(5), Ok)?;
                x.set_sheet(id, "name", t)?;
            }
            "filldown" | "fillup" | "fillright" | "fillleft" => {
                x.range(m, &c, &name, &Args::default())?;
            }
            "autofill" => {
                let to = st.parse(id, &excel_name(&get("endcell").map_or_else(|| fault(5), |v| v.to_text())?))?.first();
                let all = Range { r1: g.r1.min(to.r1), c1: g.c1.min(to.c1), r2: g.r2.max(to.r2), c2: g.c2.max(to.c2) };
                x.auto_fill(&c, &Cells::one(id, all), 2)?;
            }
            "datasort" => {
                let head = get("hasheader").or_else(|| get("header")).map_or(Ok(false), |v| v.to_bool())?;
                let mut keys = Vec::new();
                for i in 1..=3 {
                    if let Some(k) = get(&format!("col{i}")) {
                        let up = get(&format!("ascending{i}")).map_or(Ok(true), |v| v.to_bool())?;
                        let k = k.to_i32()?;
                        if k > 0 {
                            keys.push((Cells::one(id, Range::cell(g.r1, line(k - 1, COLS)?)), up));
                        }
                    }
                }
                x.sort(&Sorter { sheet: id, keys, cells: Some(c.clone()), header: if head { 1 } else { 2 }, sideways: false })?;
            }
            "sortascending" | "sortdescending" => {
                let keys = vec![(Cells::one(id, Range::cell(g.r1, cell.1)), name == "sortascending")];
                x.sort(&Sorter { sheet: id, keys, cells: Some(c.clone()), header: 0, sideways: false })?;
            }
            "datafilterautofilter" | "datafilterremovefilter" => {
                let on = st.sheet(id, |s| s.filter.is_some())?;
                if on || name == "datafilterautofilter" {
                    x.range(m, &c, "autofilter", &Args::default())?;
                }
            }
            "executesearch" => {
                let get = |n: &str| l.iter().find(|x| x.0 == format!("searchitem.{n}")).map(|x| x.1.clone());
                let int = |n: &str, or: i32| get(n).map_or(Ok(or), |v| v.to_i32());
                let on = |n: &str| get(n).map_or(Ok(false), |v| v.to_bool());
                let text = |n: &str| get(n).map_or(Ok(String::new()), |v| Ok(v.to_text()?.to_string()));
                let kind = int("algorithmtype2", int("algorithmtype", 0)? + 1)?;
                if kind > 2 || on("pattern")? {
                    return fail("Voffice cannot search in this way in a macro yet");
                }
                let f = Finder {
                    what: text("searchstring")?,
                    with: text("replacestring")?,
                    words: int("searchflags", 0)? & 16 != 0,
                    case: int("transliterateflags", 256)? & 256 == 0,
                    back: on("backward")?,
                    by_cols: !get("rowdirection").map_or(Ok(true), |v| v.to_bool())?,
                    place: int("celltype", 0)?,
                    regular: kind == 2,
                };
                let within = if on("selection")? { c.clone() } else { Cells::all(id) };
                match int("command", 0)? {
                    3 => {
                        let ids = if on("alltables")? { st.ids.borrow().clone() } else { vec![id] };
                        for i in ids {
                            self.replace_all(m, &if i == id { within.clone() } else { Cells::all(i) }, &f)?;
                        }
                    }
                    1 => {
                        let l: Vec<Range> = self.hits(&within, &f)?.iter().map(|h| Range::cell(h.0, h.1)).collect();
                        if !l.is_empty() {
                            st.select(&within.with(super::excel::tidy(l)));
                        }
                    }
                    k => {
                        // Replace works on the found cell that is selected, and goes to the next one.
                        let hits = self.hits(&within, &f)?;
                        if k == 2 && hits.contains(&cell) {
                            self.replace_all(m, &Cells::one(id, Range::cell(cell.0, cell.1)), &f)?;
                        }
                        let order = |p: &(u32, u32)| if f.by_cols { (p.1, p.0) } else { *p };
                        let next = hits.iter().find(|h| if f.back { order(h) < order(&cell) } else { order(h) > order(&cell) }).or(hits.first());
                        if let Some(h) = next {
                            go(Range::cell(h.0, h.1));
                        }
                    }
                }
            }
            "calculate" | "calculatehard" => st.changed.set(true),
            "insertannotation" => {
                let t = get("text").or(first).map_or_else(|| fault(5), Ok)?.to_text()?.to_string();
                st.change(id, |s| _ = s.comments.insert(cell, t))?;
            }
            "deletenote" => {
                st.change(id, |s| _ = s.comments.remove(&cell))?;
            }
            "save" => st.save.set(true),
            "deselect" | "cancel" | "automaticcalculation" | "zoomslider" | "zoom" | "togglesheetgrid" | "sidebar" | "escape" | "scrolltoactivecell" => {}
            "open" | "saveas" | "print" | "printdefault" | "exportto" | "exporttopdf" | "exportdirecttopdf" | "closedoc" | "closewin" | "quit" | "sendmail" | "openurl" | "hyperlinkdialog" | "sethyperlink" => return no_files(&url),
            _ => return fail(format!("Macros in Voffice cannot use the command \"{url}\" yet")),
        }
        Ok(Value::Empty)
    }

    // ------------------------------------------------------------ settings

    fn set_range(&self, m: &mut Machine, c: &Cells, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let id = c.sheet;
        if c.areas.is_empty() {
            return fault_with(91, "The object holds no cells");
        }
        let g = c.first();
        let x = self.item(c);
        let font = Item::new(st, What::Font(c.clone()));
        let none = Args::default();
        let one = |m: &mut Machine| m.plain(v.clone());
        st.guard(c)?;
        match n {
            "string" | "value" | "formula" | "formulalocal" => {
                let v = one(m)?;
                for g in c.areas.iter() {
                    for (r, k) in (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |k| (r, k))).take(2_000_000) {
                        match n {
                            "string" => {
                                let t = v.to_text()?;
                                st.put_raw(id, r, k, &crate::sheet::text_raw(&t), None)?;
                            }
                            "value" => st.put(id, r, k, &Value::Double(v.to_f64()?))?,
                            _ => {
                                let t = v.to_text()?;
                                // "'5" is the text 5.
                                let raw = if t.starts_with('=') || t.starts_with('\'') || t.trim().parse::<f64>().is_ok() { t.trim().to_string() } else { crate::sheet::text_raw(&t).into_owned() };
                                st.put_raw(id, r, k, &raw, None)?;
                            }
                        }
                    }
                }
            }
            "dataarray" | "formulaarray" | "data" => {
                let Value::Array(rows) = &v else {
                    if n == "formulaarray" {
                        return x.set_range(m, c, "formulaarray", &none, v);
                    }
                    return fault(13);
                };
                let rows = rows.borrow().items.clone();
                let bad = || Fault { number: 5, text: "The array and the range do not have the same size".into() };
                if rows.len() != rows_of(g) as usize {
                    return Err(bad());
                }
                for (r, l) in (g.r1..).zip(&rows) {
                    let Value::Array(l) = l else { return fault(13) };
                    let l = l.borrow();
                    if l.items.len() != cols_of(g) as usize {
                        return Err(bad());
                    }
                    for (k, v) in (g.c1..).zip(&l.items) {
                        match v {
                            Value::Text(t) if n == "formulaarray" && (t.starts_with('=') || t.parse::<f64>().is_ok()) => st.put_raw(id, r, k, t, None)?,
                            Value::Text(t) => st.put_raw(id, r, k, &crate::sheet::text_raw(t), None)?,
                            Value::Bool(b) => st.put(id, r, k, &Value::Double(f64::from(u8::from(*b))))?,
                            Value::Date(d) => st.put(id, r, k, &Value::Double(*d))?,
                            v => st.put(id, r, k, v)?,
                        }
                    }
                }
            }
            "cellbackcolor" => {
                let k = argb(&one(m)?)?;
                c.format(st, |f| f.fill = k)?;
            }
            "iscellbackgroundtransparent" => {
                if one(m)?.to_bool()? {
                    c.format(st, |f| f.fill = 0)?;
                }
            }
            "charcolor" => {
                let k = argb(&one(m)?)?;
                c.format(st, |f| f.color = k)?;
            }
            "charheight" => font.set_font(c, "size", one(m)?)?,
            "charweight" => font.set_font(c, "bold", Value::Bool(v.to_f64()? > 100.0))?,
            "charposture" => font.set_font(c, "italic", Value::Bool(v.to_i32()? != 0))?,
            "charunderline" => {
                let k = v.to_i32()?;
                font.set_font(c, "underline", Value::Long(match k {
                    0 | 4 => -4142,
                    2 | 11 => -4119,
                    _ => 2,
                }))?;
            }
            "charstrikeout" | "charcrossedout" => font.set_font(c, "strikethrough", Value::Bool(v.to_i32()? != 0))?,
            "charfontname" => font.set_font(c, "name", one(m)?)?,
            "charheightasian" | "charheightcomplex" | "charweightasian" | "charweightcomplex" | "charpostureasian" | "charposturecomplex" | "charfontnameasian" | "charfontnamecomplex" | "charlocale" | "asianverticalmode" | "writingmode" | "charunderlinecolor" | "charunderlinehascolor" => {}
            "istextwrapped" | "shrinktofit" => {
                let v = one(m)?;
                x.set_range(m, c, if n == "shrinktofit" { n } else { "wraptext" }, &none, v)?;
            }
            "horijustify" => {
                let k = match v.to_i32()? {
                    1 => -4131,
                    2 => -4108,
                    3 => -4152,
                    4 => -4130,
                    5 => 5,
                    _ => 1,
                };
                x.set_range(m, c, "horizontalalignment", &none, Value::Long(k))?;
            }
            "vertjustify" => {
                let k = match v.to_i32()? {
                    1 => -4160,
                    2 => -4108,
                    4 => -4130,
                    _ => -4107,
                };
                x.set_range(m, c, "verticalalignment", &none, Value::Long(k))?;
            }
            "rotateangle" => {
                let d = (f64::from(v.to_i32()?) / 100.0).round() as i32 % 360;
                let d = if d > 180 { d - 360 } else { d };
                x.set_range(m, c, "orientation", &none, Value::Long(d.clamp(-90, 90)))?;
            }
            "paraindent" => x.set_range(m, c, "indentlevel", &none, long((v.to_f64()? / 353.0).round() as i64))?,
            "numberformat" => {
                let k = one(m)?.to_i32()?;
                let Some(code) = self.code(k).or((k == 0).then(|| "General".into())) else { return Err(outside()) };
                x.set_range(m, c, "numberformat", &none, Value::text(code))?;
            }
            "cellprotection" => {
                let locked = field_of(&v, "islocked").map_or_else(|| fault(13), |v| v.to_bool())?;
                x.set_range(m, c, "locked", &none, Value::Bool(locked))?;
            }
            "topborder" | "bottomborder" | "leftborder" | "rightborder" | "topborder2" | "bottomborder2" | "leftborder2" | "rightborder2" => {
                let mut on = [false; 4];
                on[side_of(n)] = true;
                self.sides(c, Self::line_of(&v)?, on, true)?;
            }
            "tableborder" | "tableborder2" => {
                for (k, side) in [("leftline", 0), ("rightline", 1), ("topline", 2), ("bottomline", 3)] {
                    if field_of(&v, &format!("is{k}valid")).is_some_and(|v| v.to_bool().unwrap_or(false)) {
                        let mut on = [false; 4];
                        on[side] = true;
                        self.sides(c, Self::line_of(&field_of(&v, k).unwrap_or_default())?, on, false)?;
                    }
                }
                for (k, a, b) in [("horizontalline", 2usize, 3usize), ("verticalline", 0, 1)] {
                    if field_of(&v, &format!("is{k}valid")).is_some_and(|v| v.to_bool().unwrap_or(false)) {
                        let line = Self::line_of(&field_of(&v, k).unwrap_or_default())?;
                        let flat = a == 2;
                        for g in c.areas.iter() {
                            let (p, q) = if flat { (Range { r1: g.r1 + 1, ..*g }, Range { r2: g.r2.wrapping_sub(1), ..*g }) } else { (Range { c1: g.c1 + 1, ..*g }, Range { c2: g.c2.wrapping_sub(1), ..*g }) };
                            if if flat { g.r2 > g.r1 } else { g.c2 > g.c1 } {
                                for (part, side) in [(p, a), (q, b)] {
                                    let mut on = [false; 4];
                                    on[side] = true;
                                    self.sides(&Cells::one(id, part), line, on, true)?;
                                }
                            }
                        }
                    }
                }
            }
            "cellstyle" | "tablelayout" | "shadowformat" | "userdefinedattributes" => return fail(format!("Macros in Voffice cannot change \"Cell.{n}\" yet")),
            _ => return unknown("Cell", n),
        }
        Ok(())
    }

    fn set_finder(f: &mut Finder, n: &str, v: &Value) -> Res<()> {
        match n {
            "searchstring" => f.what = v.to_text()?.to_string(),
            "replacestring" => f.with = v.to_text()?.to_string(),
            "searchwords" => f.words = v.to_bool()?,
            "searchcasesensitive" => f.case = v.to_bool()?,
            "searchbackwards" => f.back = v.to_bool()?,
            "searchbyrow" => f.by_cols = !v.to_bool()?,
            "searchtype" => f.place = v.to_i32()?,
            "searchregularexpression" => f.regular = v.to_bool()?,
            "searchstyles" | "searchsimilarity" | "searchwildcard" => {}
            _ => return unknown("SearchDescriptor", n),
        }
        Ok(())
    }
}

/// Shows a message box, and gives the number of the answer.
pub(super) fn ask(m: &mut Machine, q: &Message) -> i32 {
    let start = std::time::Instant::now();
    let a = m.screen.message(q);
    m.waited += start.elapsed();
    match a {
        Answer::Ok => 1,
        Answer::Yes => 2,
        Answer::No => 3,
        Answer::Retry => 4,
        Answer::Ignore => 5,
        _ => 0,
    }
}

/// The box that `createMessageBox` describes.
pub(super) fn box_of(m: &mut Machine, a: &Args) -> Res<Message> {
    let (kind, k) = (whole(m, a, 1)?, whole(m, a, 2)?);
    let (title, text) = (words(m, a, 3)?, words(m, a, 4)?);
    let buttons = match k & 0xFF {
        2 => Buttons::OkCancel,
        3 => Buttons::YesNo,
        4 => Buttons::YesNoCancel,
        5 => Buttons::RetryCancel,
        6 => Buttons::AbortRetryIgnore,
        _ => Buttons::Ok,
    };
    let sign = match kind {
        1 => Sign::Info,
        2 => Sign::Warning,
        3 => Sign::Stop,
        4 => Sign::Question,
        _ => Sign::None,
    };
    Ok(Message { text, title, buttons, sign, first: 0 })
}

fn side_of(n: &str) -> usize {
    match n.as_bytes().first() {
        Some(b'l') => 0,
        Some(b'r') => 1,
        Some(b't') => 2,
        _ => 3,
    }
}

/// "$Sheet1.$A$1:$Sheet1.$B$2" or "$'My sheet'.A1" as Excel writes it.
fn excel_name(t: &str) -> String {
    let mut out = String::new();
    for (k, part) in t.split(':').enumerate() {
        let part = part.trim();
        let dot = if let Some(q) = part.trim_start_matches('$').strip_prefix('\'') { q.rfind("'.").map(|i| (part.len() - q.len()) + i + 1) } else { part.find('.') };
        let (sheet, cell) = match dot {
            Some(i) => (part[..i].trim_start_matches('$'), &part[i + 1..]),
            None => ("", part),
        };
        if k > 0 {
            out.push(':');
        } else if !sheet.is_empty() {
            out.push_str(sheet);
            out.push('!');
        }
        out.push_str(cell);
    }
    out
}

/// "getValue" without values is "Value".
pub(super) fn property<'a>(n: &'a str, a: &Args) -> &'a str {
    match n.strip_prefix("get") {
        Some(p) if a.is_empty() && !p.is_empty() => p,
        _ => n,
    }
}

impl Thing for Uno {
    fn type_name(&self) -> String {
        "Object".into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if n.is_empty() && a.is_empty() {
            return fault_with(13, "The macro uses an object where a value must be");
        }
        let n = property(n, a);
        // setValue(5) is Value = 5.
        if let Some(p) = n.strip_prefix("set").filter(|p| !p.is_empty() && a.items.len() == 1) {
            self.set(m, p, &Args::default(), a.items[0].clone())?;
            return Ok(Value::Empty);
        }
        // ElementNames(2) is an item of the list.
        if !a.is_empty() && matches!(n, "elementnames" | "getelementnames" | "dataarray" | "formulaarray" | "rangeaddresses" | "printareas") {
            let l = self.get(m, n.strip_prefix("get").unwrap_or(n), &Args::default())?;
            return m.item(&l, a);
        }
        match n {
            "setpropertyvalue" => {
                let p = words(m, a, 0)?.to_lowercase();
                self.set(m, &p, &Args::default(), a.need(1, "")?.clone())?;
                return Ok(Value::Empty);
            }
            "getpropertyvalue" => {
                let p = words(m, a, 0)?.to_lowercase();
                return self.get(m, &p, &Args::default());
            }
            "addeventlistener" | "removeeventlistener" | "addmodifylistener" | "removemodifylistener" => return Ok(Value::Empty),
            _ => {}
        }
        match &self.kind {
            Kind::Doc => self.doc(m, n, a),
            Kind::Sheets => self.sheets(m, n, a),
            Kind::Sheet(id) => self.sheet(m, *id, n, a),
            Kind::Cells(c) => self.range(m, c, n, a),
            Kind::Group(c) => {
                let now = c.borrow().clone();
                match n {
                    "addrangeaddress" | "addrangeaddresses" | "removerangeaddress" | "removerangeaddresses" => {
                        let l = match a.need(0, "")? {
                            Value::Array(l) => l.borrow().items.clone(),
                            v => vec![v.clone()],
                        };
                        let mut areas = now.areas.to_vec();
                        let mut id = now.sheet;
                        for v in &l {
                            let (of, g) = self.address(v)?;
                            if !areas.is_empty() && of != id {
                                return fail("Voffice cannot collect cells of many sheets in one object");
                            }
                            id = of;
                            if n.starts_with("add") { areas.push(g) } else { areas.retain(|x| *x != g) }
                        }
                        *c.borrow_mut() = Cells { sheet: id, ..now.with(super::excel::tidy(areas)) };
                        Ok(Value::Empty)
                    }
                    _ => self.range(m, &now, n, a),
                }
            }
            Kind::Lines(c, rows) => self.lines(m, c, *rows, n, a),
            Kind::Cursor(id, k) => self.cursor(m, *id, k, n, a),
            Kind::Controller => self.controller(m, n, a),
            Kind::Frame => match n {
                "controller" => Ok(self.give(Kind::Controller)),
                "title" | "name" => Ok(Value::text(&*self.st.name)),
                "containerwindow" | "componentwindow" => Ok(self.give(Kind::Quiet("Window"))),
                "activate" | "setfocus" => Ok(Value::Empty),
                "close" | "dispose" => no_files("Frame.close"),
                _ => unknown("Frame", n),
            },
            Kind::Desktop => match n {
                "currentcomponent" => Ok(self.give(Kind::Doc)),
                "currentframe" | "activeframe" => Ok(self.give(Kind::Frame)),
                _ => no_files(&format!("StarDesktop.{n}")),
            },
            Kind::Names => self.names(m, n, a),
            Kind::Name(t) => {
                let x = Item::new(&self.st, What::Name(None, t.clone()));
                match n {
                    "name" => Ok(Value::text(&**t)),
                    "content" => {
                        let f = self.st.name_text(t).unwrap_or_default();
                        let f = f.trim_start_matches('=');
                        // "Sheet1!$A$1" is "$Sheet1.$A$1" in LibreOffice.
                        Ok(Value::text(match f.split_once('!') {
                            Some((s, c)) if self.st.parse(self.st.active(), f).is_ok() => format!("${s}.{c}"),
                            _ => f.to_string(),
                        }))
                    }
                    "referredcells" => Ok(cells_of(&x.name(None, t, "referstorange")?).map_or(Value::Nothing, |c| self.give(Kind::Cells(c)))),
                    "type" => Ok(Value::Long(0)),
                    _ => unknown("NamedRange", n),
                }
            }
            Kind::Notes(id) => {
                let keys: Vec<(u32, u32)> = self.st.sheet(*id, |s| s.comments.keys().copied().collect())?;
                match n {
                    "count" => Ok(long(keys.len() as i64)),
                    "" | "getbyindex" => {
                        let i = whole(m, a, 0)?;
                        let k = usize::try_from(i).ok().and_then(|i| keys.get(i)).ok_or_else(outside)?;
                        Ok(self.give(Kind::Note(*id, k.0, k.1)))
                    }
                    "insertnew" => {
                        let (id, g) = self.address(a.need(0, "")?)?;
                        let t = words(m, a, 1)?;
                        self.st.change(id, |s| _ = s.comments.insert((g.r1, g.c1), t))?;
                        Ok(Value::Empty)
                    }
                    "removebyindex" => {
                        let i = whole(m, a, 0)?;
                        let k = usize::try_from(i).ok().and_then(|i| keys.get(i)).copied().ok_or_else(outside)?;
                        self.st.change(*id, |s| _ = s.comments.remove(&k))?;
                        Ok(Value::Empty)
                    }
                    _ => unknown("Annotations", n),
                }
            }
            Kind::Note(id, r, c) => match n {
                "string" => self.st.sheet(*id, |s| Value::text(s.comments.get(&(*r, *c)).cloned().unwrap_or_default())),
                "position" => Ok(made(m, "celladdress", &[("sheet", long(self.st.index(*id)? as i64)), ("column", long(*c)), ("row", long(*r))])),
                "isvisible" => Ok(Value::Bool(false)),
                "author" | "date" => Ok(Value::text("")),
                "parent" => Ok(self.cells(*id, Range::cell(*r, *c))),
                _ => unknown("Annotation", n),
            },
            Kind::Formats => self.formats(m, n, a),
            Kind::Format(k) => match n {
                "formatstring" => Ok(Value::text(self.code(*k).unwrap_or_else(|| "General".into()))),
                "type" => {
                    let c = self.code(*k).unwrap_or_default();
                    Ok(Value::Long(if numfmt::is_date_format(&c) {
                        if c.contains(['d', 'y', 'D', 'Y']) { 2 } else { 4 }
                    } else if c.contains('%') {
                        128
                    } else if c == "@" {
                        256
                    } else {
                        16
                    }))
                }
                _ => unknown("NumberFormat", n),
            },
            Kind::Finder(f) => {
                let f = f.borrow();
                Ok(match n {
                    "searchstring" => Value::text(&*f.what),
                    "replacestring" => Value::text(&*f.with),
                    "searchwords" => Value::Bool(f.words),
                    "searchcasesensitive" => Value::Bool(f.case),
                    "searchbackwards" => Value::Bool(f.back),
                    "searchbyrow" => Value::Bool(!f.by_cols),
                    "searchtype" => Value::Long(f.place),
                    "searchregularexpression" => Value::Bool(f.regular),
                    _ => return unknown("SearchDescriptor", n),
                })
            }
            Kind::Functions => match n {
                "callfunction" => {
                    let name = words(m, a, 0)?.to_lowercase();
                    let l = match a.need(1, "")? {
                        Value::Array(l) => l.borrow().items.clone(),
                        v => vec![v.clone()],
                    };
                    let x = Item::new(&self.st, What::App);
                    let l = l.into_iter().map(|v| Ok(self.cells_in(&v).map_or(grid(&v)?, |c| x.cells(c)))).collect::<Res<Vec<_>>>()?;
                    x.function(m, &name, &Args::of(l), true)
                }
                _ => unknown("FunctionAccess", n),
            },
            Kind::Dispatcher => match n {
                "executedispatch" => self.dispatch(m, a),
                _ => unknown("DispatchHelper", n),
            },
            Kind::Libraries => match n {
                "loadlibrary" => Ok(Value::Empty),
                "islibraryloaded" | "hasbyname" | "islibrarypasswordverified" => Ok(Value::Bool(true)),
                "islibrarypasswordprotected" | "islibraryreadonly" | "islibrarylink" => Ok(Value::Bool(false)),
                "basiclibraries" | "dialoglibraries" => Ok(self.give(Kind::Libraries)),
                _ => fault_with(70, format!("\"BasicLibraries.{n}\" is not allowed: macros in Voffice cannot change macros")),
            },
            Kind::Toolkit => match n {
                "createmessagebox" => {
                    Ok(self.give(Kind::Box(Rc::new(box_of(m, a)?))))
                }
                _ => Ok(self.give(Kind::Quiet("Toolkit"))),
            },
            Kind::Box(q) => match n {
                "execute" => Ok(Value::Long(ask(m, q))),
                "messagetext" => Ok(Value::text(&*q.text)),
                "captiontext" => Ok(Value::text(&*q.title)),
                _ => Ok(Value::Empty),
            },
            Kind::Script(module, name) => match n {
                "invoke" => {
                    let l = match a.items.first() {
                        Some(Value::Array(l)) => l.borrow().items.clone(),
                        _ => Vec::new(),
                    };
                    let kinds = [ProcKind::Function, ProcKind::Sub];
                    let hit = (0..m.units.len()).filter(|u| module.is_empty() || m.units[*u].name.eq_ignore_ascii_case(module)).find_map(|u| m.find(u, name, &kinds).map(|p| (u, p)));
                    match hit {
                        Some((u, p)) => m.call_in(u, p, l),
                        None => fault_with(35, format!("There is no macro with the name \"{name}\"")),
                    }
                }
                _ => unknown("Script", n),
            },
            Kind::Quiet("ScriptProvider") => {
                let url = words(m, a, 0)?;
                // "vnd.sun.star.script:Library.Module.Macro?language=Basic&location=document"
                let low = url.to_lowercase();
                let own = low.contains("language=basic") && low.contains("location=document");
                let Some(path) = low.strip_prefix("vnd.sun.star.script:").filter(|_| own && n == "getscript") else { return no_files(&url) };
                let mut l = path.split('?').next().unwrap_or("").rsplit('.');
                let (name, module) = (l.next().unwrap_or("").to_string(), l.next().unwrap_or("").to_string());
                Ok(self.give(Kind::Script(module, name)))
            }
            Kind::Quiet("StatusIndicator") if matches!(n, "start" | "settext") => {
                let t = words(m, a, 0)?;
                m.screen.status(&t);
                Ok(Value::Empty)
            }
            Kind::Quiet(k) => {
                let x = Item::new(&self.st, What::Quiet(k));
                match x.kept(n) {
                    Some(v) => Ok(v),
                    None if *k == "Window" && n == "toolkit" => Ok(self.give(Kind::Toolkit)),
                    None if *k == "ServiceManager" && n.starts_with("createinstance") => self.service(&words(m, a, 0)?),
                    None if *k == "DocumentProperties" => Ok(Value::text("")),
                    None => Ok(Value::Empty),
                }
            }
        }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let st = &self.st;
        if n.is_empty() && !a.is_empty() {
            return fault(423);
        }
        match &self.kind {
            Kind::Sheet(id) => {
                let x = Item::new(st, What::Sheet(*id));
                match n {
                    "name" => x.set_sheet(*id, "name", v),
                    "isvisible" => {
                        let on = v.to_bool()?;
                        x.set_sheet(*id, "visible", Value::Long(if on { -1 } else { 0 }))
                    }
                    "tabcolor" => {
                        let k = argb(&v)?;
                        st.change(*id, |s| s.tab_color = k)
                    }
                    "pagestyle" => fail("Macros in Voffice cannot change \"Sheet.PageStyle\" yet"),
                    "printareas" => {
                        let l = if let Value::Array(l) = &v { l.borrow().items.clone() } else { return fault(13) };
                        let t = l.iter().map(|a| Ok(self.address(a)?.1.name())).collect::<Res<Vec<_>>>()?.join(",");
                        x.set_page(m, *id, "printarea", Value::text(t))
                    }
                    n => self.set_range(m, &Cells::all(*id), n, v),
                }
            }
            Kind::Cells(c) => self.set_range(m, c, n, v),
            Kind::Group(c) => {
                let c = c.borrow().clone();
                self.set_range(m, &c, n, v)
            }
            Kind::Lines(c, rows) => {
                if self.set_lines(m, c, *rows, n, &v)? {
                    return Ok(());
                }
                self.set_range(m, c, n, v)
            }
            Kind::Cursor(id, k) => self.set_range(m, &Cells::one(*id, k.get()), n, v),
            Kind::Controller => match n {
                "activesheet" => match self.cells_in(&v) {
                    Some(c) => Item::new(st, What::App).open_sheet(c.sheet),
                    None => fault(13),
                },
                _ => {
                    Item::new(st, What::Window).keep(n, v);
                    Ok(())
                }
            },
            Kind::Name(t) => match n {
                "content" => {
                    let f = v.to_text()?;
                    Item::new(st, What::App).set_name(None, t, Some(excel_name(f.trim_start_matches('='))))
                }
                _ => unknown("NamedRange", n),
            },
            Kind::Note(id, r, c) => match n {
                "string" => {
                    let t = v.to_text()?.to_string();
                    st.change(*id, |s| if t.is_empty() { _ = s.comments.remove(&(*r, *c)) } else { _ = s.comments.insert((*r, *c), t) })
                }
                "isvisible" => Ok(()),
                _ => unknown("Annotation", n),
            },
            Kind::Finder(f) => {
                let v = m.plain(v)?;
                Uno::set_finder(&mut f.borrow_mut(), n, &v)
            }
            Kind::Doc if n == "modified" => Ok(()),
            Kind::Doc if n == "currentcontroller" => Ok(()),
            Kind::Quiet(k) => {
                if *k == "StatusIndicator" && n == "text" {
                    m.screen.status(&v.to_text()?);
                }
                Item::new(st, What::Quiet(k)).keep(n, v);
                Ok(())
            }
            Kind::Doc | Kind::Frame | Kind::Desktop => {
                Item::new(st, What::Quiet("Document")).keep(n, v);
                Ok(())
            }
            _ => fault(423),
        }
    }

    fn each(&self, m: &mut Machine) -> Res<Vec<Value>> {
        Ok(match &self.kind {
            Kind::Sheets => self.st.ids.borrow().iter().map(|i| self.give(Kind::Sheet(*i))).collect(),
            Kind::Cells(c) if c.areas.len() == 1 => {
                let g = c.first();
                if count(g) > 2_000_000 {
                    return fail("The range has too many cells for a loop");
                }
                (g.r1..=g.r2).flat_map(|r| (g.c1..=g.c2).map(move |k| (r, k))).map(|(r, k)| self.cells(c.sheet, Range::cell(r, k))).collect()
            }
            Kind::Cells(c) => c.areas.iter().map(|g| self.cells(c.sheet, *g)).collect(),
            Kind::Group(c) => c.borrow().areas.iter().map(|g| self.cells(c.borrow().sheet, *g)).collect(),
            Kind::Lines(..) | Kind::Names | Kind::Notes(_) => {
                let n = self.get(m, "count", &Args::default())?.to_i32()?;
                (0..n.min(1_100_000)).map(|i| self.get(m, "getbyindex", &Args::of(vec![Value::Long(i)]))).collect::<Res<Vec<_>>>()?
            }
            _ => return fault(423),
        })
    }

    fn identity(&self) -> String {
        match &self.kind {
            Kind::Doc => "doc".into(),
            Kind::Sheet(id) => format!("sheet {id}"),
            Kind::Cells(c) => format!("{} {}", c.sheet, c.address(false, false)),
            k => format!("{k:?}"),
        }
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

/// An array of arrays as one array with two directions.
fn grid(v: &Value) -> Res<Value> {
    let Value::Array(l) = v else { return Ok(v.clone()) };
    let rows = l.borrow().items.clone();
    let Some(Value::Array(first)) = rows.first() else { return Ok(v.clone()) };
    let cols = first.borrow().items.len();
    let mut out = Array::new(Type::Variant, vec![(1, rows.len() as i32), (1, cols as i32)], || Value::Empty)?;
    for (r, l) in rows.iter().enumerate() {
        let Value::Array(l) = l else { return fault(13) };
        for (c, v) in l.borrow().items.iter().enumerate().take(cols) {
            out.items[c * rows.len() + r] = v.clone();
        }
    }
    Ok(Value::array(out))
}
