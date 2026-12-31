//! Functions of the person in the formulas of cells: `=Discount(B2, 5)`, where a macro module has "Function Discount".
//!
//! The engine of the macros works on a thread of its own, with a copy of the sheets: a function can read cells and cannot
//! change them. As in Excel, a function counts again when the cells in its brackets change, and at each change when it says
//! `Application.Volatile`.

use super::excel::{self, Cells, State, What};
use super::run::Machine;
use super::syntax::{low, ProcKind, Type};
use super::value::{fault, Array, Res, Value};
use super::{policy, units, Answer, Language, Limits, Message, ModuleKind, Project, Screen, STACK};
use crate::edit::sheet::{Range, SheetEdit};
use crate::file::workbook::Workbook;
use crate::parser::{Area, Grid, Val};
use crate::sheet::Sheet;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};

/// How long one call may work, and how many calls may take too long before the functions stop.
const SECONDS: u32 = 3;
const SLOW: u32 = 3;
/// The most results that are kept.
const KEPT: usize = 100_000;

/// The functions that the formulas of a workbook can use. See [`Workbook::use_functions`].
pub struct Functions {
    /// Small letters, with the words that are functions of the engine itself left out.
    names: HashSet<String>,
    project: Project,
    file: String,
    /// The sheets changed since the engine got its copy.
    stale: AtomicBool,
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for Functions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Functions({})", self.names.len())
    }
}

#[derive(Default)]
struct Inner {
    link: Option<(Sender<Ask>, Receiver<Told>)>,
    kept: HashMap<(u64, u64), Val>,
    slow: u32,
}

struct Call {
    name: String,
    args: Vec<Given>,
    at: (u32, u32, u32),
}

enum Given {
    Value(Val),
    /// Cells: the sheet, the area and the values.
    Cells(u32, Range, Val),
}

enum Ask {
    Sheets(Vec<Sheet>),
    Call(Call),
}

struct Told {
    value: Result<Val, String>,
    volatile: bool,
    slow: bool,
}

/// A function shows no messages.
struct Quiet;

impl Screen for Quiet {
    fn message(&mut self, _: &Message) -> Answer {
        Answer::Ok
    }
    fn ask(&mut self, _: &str, _: &str, _: &str) -> Option<String> {
        None
    }
}

impl Functions {
    /// The functions of a project. None: it has none that a formula can use, or the yes is for other macros.
    pub fn new(p: &Project, permit: &policy::Permit, file: &str) -> Option<Functions> {
        if !permit.covers(p) {
            return None;
        }
        let code = |i: &usize| p.modules[*i].kind == ModuleKind::Code;
        let all = units(p).ok()?;
        let names: HashSet<String> = (0..all.len())
            .filter(code)
            .flat_map(|i| all[i].procs.iter().filter(|q| q.kind == ProcKind::Function && q.public).map(|q| q.name.to_string()))
            .filter(|n| !crate::funcs::known(&n.to_uppercase()))
            .collect();
        (!names.is_empty()).then(|| Functions { names, project: p.clone(), file: file.into(), stale: AtomicBool::new(true), inner: Mutex::default() })
    }

    /// The part of a name that is a function here: "Module1.Tax" and "[0]!Tax" are the same as "Tax".
    fn known(&self, name: &str) -> Option<String> {
        let n = name.to_lowercase();
        let n = n.rsplit('.').next().unwrap_or(&n);
        self.names.contains(n).then(|| n.to_string())
    }

    /// A cell changed.
    pub(crate) fn changed(&self) {
        self.stale.store(true, Ordering::Relaxed);
    }

    /// Calculates a function for the cell `at`. None: there is no such function.
    pub(crate) fn call(&self, name: &str, args: &[Val], refs: &[Option<Area>], at: (&Sheet, u32, u32), book: Option<&[Sheet]>) -> Option<Result<Val, String>> {
        let name = self.known(name)?;
        let own = std::slice::from_ref(at.0);
        let book = book.unwrap_or(own);
        let index = |n: &str| book.iter().position(|s| s.name.eq_ignore_ascii_case(n)).map(|i| i as u32);
        let here = book.iter().position(|s| std::ptr::eq(s, at.0)).map_or_else(|| index(&at.0.name), |i| Some(i as u32)).unwrap_or(0);
        let given = |(v, a): (&Val, &Option<Area>)| match a {
            Some(a) => match a.sheet.as_deref().map_or(Some(here), index) {
                Some(i) => Given::Cells(i, Range { r1: a.r1, c1: a.c1, r2: a.r2, c2: a.c2 }, v.clone()),
                None => Given::Value(Val::Err("#REF!".into())),
            },
            None => Given::Value(v.clone()),
        };
        let args: Vec<Given> = args.iter().zip(refs).map(given).collect();
        let key = key(&name, &args);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(v) = inner.kept.get(&key) {
            return Some(shown(v.clone()));
        }
        if inner.slow >= SLOW {
            return Some(Err("#VALUE!".into()));
        }
        if inner.link.is_none() {
            inner.link = self.start();
            self.changed();
        }
        let ask = |l: &(Sender<Ask>, Receiver<Told>)| {
            if self.stale.swap(false, Ordering::Relaxed) {
                l.0.send(Ask::Sheets(book.iter().map(Sheet::for_functions).collect())).ok()?;
            }
            l.0.send(Ask::Call(Call { name, args, at: (here, at.1, at.2) })).ok()?;
            l.1.recv().ok()
        };
        let Some(told) = inner.link.as_ref().and_then(ask) else {
            // The engine ended with a fault: the next call starts it again.
            inner.link = None;
            inner.slow += 1;
            return Some(Err("#VALUE!".into()));
        };
        inner.slow += u32::from(told.slow);
        let v = told.value.unwrap_or_else(Val::Err);
        if !told.volatile {
            if inner.kept.len() >= KEPT {
                inner.kept.clear();
            }
            inner.kept.insert(key, v.clone());
        }
        Some(shown(v))
    }

    fn start(&self) -> Option<(Sender<Ask>, Receiver<Told>)> {
        let (ask, asked) = channel();
        let (tell, told) = channel();
        let (p, file) = (self.project.clone(), self.file.clone());
        std::thread::Builder::new().name("functions".into()).stack_size(STACK).spawn(move || work(&p, &file, &asked, &tell)).ok()?;
        Some((ask, told))
    }
}

/// An error is no value of a formula: IFERROR and others look at it.
fn shown(v: Val) -> Result<Val, String> {
    if let Val::Err(e) = v { Err(e) } else { Ok(v) }
}

/// A number for a call and all that it gets.
fn key(name: &str, args: &[Given]) -> (u64, u64) {
    fn val(v: &Val, h: &mut impl Hasher) {
        match v {
            Val::Num(n) => (0u8, n.to_bits()).hash(h),
            Val::Text(t) => (1u8, t).hash(h),
            Val::Bool(b) => (2u8, b).hash(h),
            Val::Err(e) => (3u8, e).hash(h),
            Val::Blank => 4u8.hash(h),
            Val::Lambda(_) => 5u8.hash(h),
            Val::Grid(g) => {
                (6u8, g.rows, g.cols).hash(h);
                g.cells.iter().for_each(|c| if let Some(v) = c { val(v, h) } else { 7u8.hash(h) });
            }
        }
    }
    let one = |seed: u64| {
        let mut h = std::hash::DefaultHasher::new();
        (seed, name).hash(&mut h);
        for a in args {
            match a {
                Given::Value(v) => val(v, &mut h),
                Given::Cells(s, g, v) => {
                    (8u8, s, g.r1, g.c1, g.r2, g.c2).hash(&mut h);
                    val(v, &mut h);
                }
            }
        }
        h.finish()
    };
    (one(1), one(2))
}

/// The thread of the engine. It ends when the workbook closes.
fn work(p: &Project, file: &str, asked: &Receiver<Ask>, tell: &Sender<Told>) {
    let Ok(units) = units(p) else { return };
    let limits = Limits { seconds: SECONDS, ..Default::default() };
    let mut m = Machine::new(units, &p.name, limits, Box::new(Quiet));
    m.libraries = super::libraries(p);
    let documents: Vec<String> = p.modules.iter().filter(|m| m.kind == ModuleKind::Document).map(|m| m.name.clone()).collect();
    let mut state: Option<Rc<State>> = None;
    let mut started = false;
    for a in asked {
        match a {
            Ask::Sheets(l) => {
                let st = State::new(SheetEdit::new(Workbook::from_sheets(l)), file, &documents);
                st.reads.set(true);
                m.host = Some(super::calc::host(p.language, &st));
                state = Some(st);
            }
            Ask::Call(c) => {
                let Some(st) = &state else { return };
                m.again();
                let mut done = Ok(());
                if !started {
                    done = m.start();
                    started = true;
                }
                st.volatile.set(false);
                let v = done.and_then(|()| one(&mut m, st, p.language, c));
                let slow = v.as_ref().is_err_and(|e| e.number == super::value::STOPPED);
                let value = match v {
                    Ok(v) => Ok(v),
                    Err(_) => Err("#VALUE!".to_string()),
                };
                m.err = Default::default();
                if tell.send(Told { value, volatile: st.volatile.get(), slow }).is_err() {
                    return;
                }
            }
        }
    }
}

fn one(m: &mut Machine, st: &Rc<State>, language: Language, c: Call) -> Res<Val> {
    let kinds = [ProcKind::Function];
    let name = low(&c.name);
    let Some((u, p)) = (0..m.units.len()).filter(|u| !m.units[*u].class).find_map(|u| m.find(u, &name, &kinds).map(|p| (u, p))) else { return fault(35) };
    let mut over = st.given.borrow_mut();
    over.clear();
    let mut args = Vec::new();
    for a in c.args {
        args.push(match a {
            // F(1;;3): nothing between the signs.
            Given::Value(Val::Blank) => Value::Missing,
            Given::Value(v) => given(v)?,
            Given::Cells(id, g, v) => {
                match &v {
                    Val::Grid(k) => {
                        for (i, x) in k.cells.iter().enumerate() {
                            let at = (id, g.r1 + (i / k.cols.max(1)) as u32, g.c1 + (i % k.cols.max(1)) as u32);
                            if let Some(x) = x {
                                over.insert(at, x.clone().into_value());
                            }
                        }
                    }
                    Val::Blank => {}
                    v => _ = over.insert((id, g.r1, g.c1), v.clone().into_value()),
                }
                // LibreOffice Basic gets the values, Visual Basic the cells.
                if language == Language::Vba { excel::thing(st, What::Cells(Cells::one(id, g))) } else { given(v)? }
            }
        });
    }
    drop(over);
    st.caller.set(Some(c.at));
    let v = m.call_in(u, p, args)?;
    let v = result(m, v)?;
    st.caller.set(None);
    Ok(v)
}

/// A value of a formula for the macro.
fn given(v: Val) -> Res<Value> {
    Ok(match v {
        Val::Blank => Value::Empty,
        Val::Grid(g) => {
            let mut out = Array::new(Type::Variant, vec![(1, g.rows as i32), (1, g.cols as i32)], || Value::Empty)?;
            for (i, v) in g.cells.iter().enumerate() {
                // The first index runs fastest.
                out.items[i % g.cols * g.rows + i / g.cols] = v.clone().map_or(Ok(Value::Empty), given)?;
            }
            Value::array(out)
        }
        v => excel::result(v.into_value()),
    })
}

/// What the function gave, for the formula.
fn result(m: &mut Machine, v: Value) -> Res<Val> {
    let one = |v: &Value| -> Res<Option<Val>> {
        Ok(match v {
            Value::Empty | Value::Missing => None,
            Value::Bool(b) => Some(Val::Bool(*b)),
            Value::Text(t) => Some(Val::Text(t.to_string())),
            Value::Error(n) => Some(Val::Err(excel::error_name(*n).into())),
            Value::Null | Value::Nothing | Value::Object(_) => Some(Val::Err("#VALUE!".into())),
            v => Some(Val::Num(v.to_f64()?)),
        })
    };
    let v = if v.is_object() { m.plain(v)? } else { v };
    let Value::Array(l) = &v else { return Ok(one(&v)?.unwrap_or(Val::Blank)) };
    let l = l.borrow();
    let size = |d: &(i32, i32)| (i64::from(d.1) - i64::from(d.0) + 1).max(0) as usize;
    let (rows, cols) = match l.dims.as_slice() {
        [d] => (1, size(d)),
        [d, e] => (size(d), size(e)),
        _ => return fault(13),
    };
    if rows * cols == 0 || rows * cols > 1_000_000 {
        return fault(13);
    }
    let cells = (0..rows * cols).map(|i| one(&l.items[i % cols * rows + i / cols])).collect::<Res<Vec<_>>>()?;
    Ok(Val::Grid(Grid { rows, cols, cells: cells.into() }))
}
