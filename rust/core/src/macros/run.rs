//! Runs the procedures of a project.

use super::builtins;
use super::objects::{Collection, Dictionary, Instance};
use super::syntax::*;
use super::value::{self, *};
use super::{Failure, Limits, Screen};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;

/// The stack that a macro may use, of a thread with `super::STACK` bytes.
const DEEPEST: usize = super::STACK - 8 * 1024 * 1024;

/// An object that a variable can hold.
#[derive(Clone, Debug)]
pub(super) enum Obj {
    Class(Rc<Instance>),
    List(Rc<RefCell<Collection>>),
    Map(Rc<RefCell<Dictionary>>),
    Err,
    Debug,
    /// A module, which LibreOffice also takes as an object.
    Unit(u32),
    /// An object of the document.
    Thing(Rc<dyn Thing>),
}

/// An object that the document gives.
pub(super) trait Thing: std::fmt::Debug {
    fn type_name(&self) -> String;
    /// Reads or calls a member. An empty name is the member that counts when none is named.
    fn get(&self, m: &mut Machine, member: &str, a: &Args) -> Res<Value>;
    fn set(&self, m: &mut Machine, member: &str, a: &Args, v: Value) -> Res<()>;
    /// What For Each goes through.
    fn each(&self, m: &mut Machine) -> Res<Vec<Value>>;
    /// Whether the list became shorter in the loop and has no item `i` (from 0) now.
    fn over(&self, _i: usize) -> bool {
        false
    }
    /// Two values that are the same object have the same text here.
    fn identity(&self) -> String;
    fn any(&self) -> &dyn std::any::Any;
}

/// The program that the macros see: its names that need no object before them.
pub(super) trait Host {
    fn knows(&self, name: &str) -> bool;
    /// A name that counts before the functions of the language.
    fn first(&self, _name: &str) -> bool {
        false
    }
    fn get(&self, m: &mut Machine, name: &str, a: &Args) -> Res<Value>;
    fn set(&self, m: &mut Machine, name: &str, a: &Args, v: Value) -> Res<()>;
    /// The object of a module that belongs to a sheet or to the document.
    fn module(&self, name: &str) -> Option<Value>;
    /// [A1]
    fn square(&self, m: &mut Machine, text: &str) -> Res<Value>;
    /// Whether the object of a module (a sheet, the document) has this member, so that its macros need no object before it.
    fn own(&self, _module: &str, _name: &str) -> bool {
        false
    }
    /// An object that `New` makes.
    fn make(&self, _name: &str) -> Option<Value> {
        None
    }
}

impl Obj {
    pub fn type_name(&self) -> String {
        match self {
            Obj::Class(i) => i.name.to_string(),
            Obj::List(_) => "Collection".into(),
            Obj::Map(_) => "Dictionary".into(),
            Obj::Err => "ErrObject".into(),
            Obj::Debug => "Debug".into(),
            Obj::Unit(_) => "Object".into(),
            Obj::Thing(t) => t.type_name(),
        }
    }

    pub fn same(&self, o: &Obj) -> bool {
        match (self, o) {
            (Obj::Class(a), Obj::Class(b)) => Rc::ptr_eq(a, b),
            (Obj::List(a), Obj::List(b)) => Rc::ptr_eq(a, b),
            (Obj::Map(a), Obj::Map(b)) => Rc::ptr_eq(a, b),
            (Obj::Err, Obj::Err) | (Obj::Debug, Obj::Debug) => true,
            (Obj::Unit(a), Obj::Unit(b)) => a == b,
            (Obj::Thing(a), Obj::Thing(b)) => a.identity() == b.identity(),
            _ => false,
        }
    }
}

/// The values of a call.
#[derive(Clone, Debug, Default)]
pub(super) struct Args {
    pub items: Vec<Value>,
    pub names: Vec<(Rc<str>, Value)>,
}

impl Args {
    pub fn of(items: Vec<Value>) -> Args {
        Args { items, names: Vec::new() }
    }

    /// A value by its place or its name. None: the call left it out.
    pub fn at(&self, i: usize, name: &str) -> Option<&Value> {
        self.items.get(i).or_else(|| self.names.iter().find(|n| &*n.0 == name).map(|n| &n.1)).filter(|v| !matches!(v, Value::Missing))
    }

    pub fn need(&self, i: usize, name: &str) -> Res<&Value> {
        self.at(i, name).ok_or_else(|| Fault { number: 449, text: error_text(449).into() })
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.names.is_empty()
    }
}

/// Something that takes a value.
#[derive(Clone)]
enum Place {
    Item(ArrayRef, usize),
    Field(Rc<RefCell<Fields>>, usize),
}

/// One value for a parameter.
#[derive(Default)]
struct Passed {
    name: Option<Rc<str>>,
    value: Value,
    slot: Option<Slot>,
    back: Option<Place>,
}

impl Passed {
    /// What stays in the list when a parameter took its value.
    fn gone() -> Passed {
        Passed { name: Some("".into()), ..Default::default() }
    }
}

enum Hold {
    None,
    Count { to: Value, step: Value, down: bool },
    /// The items that are left, the object that they came from, and how many had their turn.
    List(std::vec::IntoIter<Value>, Option<Rc<dyn Thing>>, usize),
    Value(Value),
}

#[derive(Clone, Copy, PartialEq)]
enum Handler {
    None,
    Next,
    At(usize),
}

struct Frame {
    unit: usize,
    proc: Rc<Proc>,
    locals: Vec<Slot>,
    holds: Vec<Hold>,
    me: Option<Rc<Instance>>,
    handler: Handler,
    /// The step whose error a handler works on.
    failed: Option<usize>,
    back: Vec<usize>,
    at: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ErrState {
    pub number: i32,
    pub text: String,
    pub source: String,
    pub line: u32,
}

pub(super) struct Machine {
    pub units: Vec<Rc<Unit>>,
    globals: Vec<Vec<Slot>>,
    /// The one object of each class that has one from the start.
    ready: Vec<Option<Rc<Instance>>>,
    pub project: Rc<str>,
    /// The libraries that hold the modules of LibreOffice Basic.
    pub libraries: Vec<Rc<str>>,
    pub err: ErrState,
    pub screen: Box<dyn Screen>,
    pub host: Option<Rc<dyn Host>>,
    pub printed: Vec<String>,
    line: String,
    limits: Limits,
    steps: u64,
    start: Instant,
    /// The time that messages were open does not count.
    pub waited: std::time::Duration,
    asked: Instant,
    base: usize,
    pub random: u32,
    failure: Option<Failure>,
    living: Vec<Weak<Instance>>,
    /// The dialog of each module that is the code of one.
    pub dialogs: Vec<Option<Rc<super::dialog::Dialog>>>,
    pub last_form: u32,
    /// The dialogs in the libraries of LibreOffice.
    pub library_dialogs: Vec<super::dialog::Dialog>,
    /// The dialogs that show, the newest last.
    pub open_forms: Vec<Rc<dyn super::forms::Hears>>,
    lists: Vec<Weak<RefCell<Collection>>>,
    /// The structures of LibreOffice that the macro used.
    structures: RefCell<Vec<Rc<Record>>>,
    maps: Vec<Weak<RefCell<Dictionary>>>,
    /// Texts compare without their letter case.
    pub text_compare: bool,
    /// The first index of the lists that Array makes.
    pub array_base: i32,
}

#[inline(never)]
fn here() -> usize {
    let x = 0u8;
    std::hint::black_box(&x) as *const u8 as usize
}

impl Machine {
    pub fn new(units: Vec<Unit>, project: &str, limits: Limits, screen: Box<dyn Screen>) -> Machine {
        let now = Instant::now();
        value::set_limit(limits.memory);
        value::set_vba(units.first().is_none_or(|u| u.vba));
        Machine {
            ready: vec![None; units.len()],
            globals: Vec::new(),
            units: units.into_iter().map(Rc::new).collect(),
            project: low(project),
            libraries: Vec::new(),
            err: ErrState::default(),
            screen,
            host: None,
            printed: Vec::new(),
            line: String::new(),
            limits,
            steps: 0,
            start: now,
            waited: Default::default(),
            asked: now,
            base: here(),
            random: 0x50000,
            failure: None,
            living: Vec::new(),
            dialogs: Vec::new(),
            last_form: 0,
            library_dialogs: Vec::new(),
            open_forms: Vec::new(),
            lists: Vec::new(),
            structures: RefCell::default(),
            maps: Vec::new(),
            text_compare: false,
            array_base: 0,
        }
    }

    pub fn failure(&mut self, f: Fault) -> Failure {
        let mut out = self.failure.take().unwrap_or_default();
        (out.number, out.text) = (f.number, f.text);
        out
    }

    /// Gives the variables of all modules their first values.
    pub fn start(&mut self) -> Res<()> {
        for u in 0..self.units.len() {
            let unit = self.units[u].clone();
            self.globals.push(if unit.class { Vec::new() } else { self.fresh(u, &unit.vars) });
        }
        // A constant can use one of a later module, so what does not work the first time is tried again.
        for round in 0..3 {
            for u in 0..self.units.len() {
                if self.units[u].class {
                    continue;
                }
                let slots = self.globals[u].clone();
                self.first_values(u, &slots, None).or_else(|e| if round < 2 { Ok(()) } else { Err(e) })?;
            }
        }
        Ok(())
    }

    fn fresh(&self, unit: usize, vars: &[Var]) -> Vec<Slot> {
        vars.iter().map(|v| Rc::new(RefCell::new(self.empty(unit, v)))).collect()
    }

    /// The constants and the arrays with bounds of a module.
    fn first_values(&mut self, u: usize, slots: &[Slot], me: Option<Rc<Instance>>) -> Res<()> {
        let unit = self.units[u].clone();
        let mut f = self.plain_frame(u, me);
        for (v, s) in unit.vars.iter().zip(slots) {
            if let Some(e) = &v.constant {
                let x = self.eval(&mut f, e)?;
                let x = x.to_type(&v.ty)?;
                *s.borrow_mut() = x;
            } else if v.dims.as_ref().is_some_and(|d| !d.is_empty()) && matches!(*s.borrow(), Value::Empty) {
                let a = self.array(&mut f, v)?;
                *s.borrow_mut() = a;
            }
        }
        Ok(())
    }

    /// A frame for expressions outside procedures.
    fn plain_frame(&self, unit: usize, me: Option<Rc<Instance>>) -> Frame {
        let proc = Rc::new(Proc {
            name: "".into(),
            kind: ProcKind::Sub,
            public: false,
            params: Vec::new(),
            steps: Vec::new(),
            lines: Vec::new(),
            names: RefCell::default(),
            vars: Vec::new(),
            places: 0,
            statics: RefCell::default(),
        });
        Frame { unit, proc, locals: Vec::new(), holds: Vec::new(), me, handler: Handler::None, failed: None, back: Vec::new(), at: 0 }
    }

    /// The first value of a variable.
    fn empty(&self, unit: usize, v: &Var) -> Value {
        match &v.dims {
            Some(d) if d.is_empty() => Array::new(v.ty.clone(), Vec::new(), || Value::Empty).map_or(Value::Empty, Value::array),
            Some(_) => Value::Empty,
            None => self.first_of(unit, &v.ty),
        }
    }

    fn record(&self, unit: usize, name: &str) -> Option<Rc<Record>> {
        let of = |u: &Rc<Unit>| u.records.iter().find(|r| &*r.name == name).cloned();
        if let Some(n) = name.strip_prefix(super::uno::ROOT) {
            let mut l = self.structures.borrow_mut();
            if let Some(r) = l.iter().find(|r| &*r.name == n.rsplit('.').next().unwrap_or(n)) {
                return Some(r.clone());
            }
            let r = Rc::new(super::uno::record(n)?);
            l.push(r.clone());
            return Some(r);
        }
        self.units.get(unit).and_then(of).or_else(|| self.units.iter().find_map(of))
    }

    /// An empty structure of LibreOffice, by its name with or without the start.
    pub fn structure(&self, name: &str) -> Option<Value> {
        let name: Rc<str> = format!("{}{}", super::uno::ROOT, name.strip_prefix(super::uno::ROOT).unwrap_or(name)).into();
        self.record(0, &name)?;
        Some(self.first_of(0, &Type::Named(name)))
    }

    fn first_of(&self, unit: usize, ty: &Type) -> Value {
        match ty {
            Type::Variant => Value::Empty,
            Type::Bool => Value::Bool(false),
            Type::Byte => Value::Byte(0),
            Type::Int => Value::Int(0),
            Type::Long => Value::Long(0),
            Type::LongLong => Value::LongLong(0),
            Type::Single => Value::Single(0.0),
            Type::Double => Value::Double(0.0),
            Type::Currency => Value::Currency(0),
            Type::Date => Value::Date(0.0),
            Type::Text => Value::text(""),
            Type::Fixed(n) => Value::text("\0".repeat(*n as usize)),
            Type::Object => Value::Nothing,
            Type::Named(n) => match self.record(unit, n) {
                Some(kind) => {
                    let mut f = self.plain_frame(unit, None);
                    let values = kind
                        .fields
                        .iter()
                        .map(|v| match &v.dims {
                            Some(d) if !d.is_empty() => self.bounds_of_numbers(d).and_then(|d| Array::new(v.ty.clone(), d, || self.first_of(unit, &v.ty)).ok()).map_or(Value::Empty, Value::array),
                            _ => self.empty(unit, v),
                        })
                        .collect();
                    f.at = 0;
                    Value::Fields(Rc::new(RefCell::new(Fields { kind, values })))
                }
                None if self.units.iter().any(|u| u.enum_names.contains(n)) || ["xl", "vb", "mso", "wd"].iter().any(|p| n.starts_with(p)) => Value::Long(0),
                None => Value::Nothing,
            },
        }
    }

    /// Bounds that are plain numbers or constants of the modules.
    fn bounds_of_numbers(&self, d: &[(Option<Expr>, Expr)]) -> Option<Vec<(i32, i32)>> {
        let num = |e: &Expr| match e {
            Expr::Const(v) => v.to_i32().ok(),
            Expr::Name(n, _) => self.units.iter().zip(&self.globals).find_map(|(u, g)| u.vars.iter().position(|v| v.name == *n).and_then(|i| g.get(i)?.borrow().to_i32().ok())),
            _ => None,
        };
        d.iter().map(|(a, b)| Some((a.as_ref().map_or(Some(0), num)?, num(b)?))).collect()
    }

    /// The array that Dim or ReDim makes.
    fn array(&mut self, f: &mut Frame, v: &Var) -> Res<Value> {
        let dims = self.bounds(f, v)?;
        let unit = f.unit;
        let mut a = Array::new(v.ty.clone(), dims, || self.first_of(unit, &v.ty))?;
        a.fixed = true;
        self.memory()?;
        Ok(Value::array(a))
    }

    fn bounds(&mut self, f: &mut Frame, v: &Var) -> Res<Vec<(i32, i32)>> {
        let base = self.units[f.unit].base;
        let more = !value::vba() && !self.units[f.unit].compatible && base == 1;
        let mut out = Vec::new();
        for (a, b) in v.dims.iter().flatten() {
            let a = match a {
                Some(a) => self.number(f, a)?,
                None => base,
            };
            let b = self.number(f, b)?;
            // "Dim a(2)" with Option Base 1 has three items in LibreOffice.
            out.push((a, if more && a == 1 { b.saturating_add(1) } else { b }));
        }
        Ok(out)
    }

    /// A new call from outside: its time starts now.
    pub fn again(&mut self) {
        self.start = Instant::now();
        self.waited = Default::default();
        self.printed.clear();
    }

    fn number(&mut self, f: &mut Frame, e: &Expr) -> Res<i32> {
        self.value(f, e)?.to_i32()
    }

    pub fn memory(&self) -> Res<()> {
        room(0)
    }

    /// The time that the macro has worked.
    fn worked(&self) -> std::time::Duration {
        self.start.elapsed().saturating_sub(self.waited)
    }

    #[cold]
    #[inline(never)]
    fn check(&mut self) -> Res<()> {
        self.memory()?;
        if self.asked.elapsed().as_millis() < 100 {
            return Ok(());
        }
        self.asked = Instant::now();
        if !self.screen.go_on() {
            return fault_with(STOPPED, "The macro was stopped");
        }
        if !self.open_forms.is_empty() {
            let l: Vec<_> = self.open_forms.iter().map(|h| h.form()).collect();
            l.iter().for_each(|f| f.tell(self));
        }
        if self.worked().as_secs() >= u64::from(self.limits.seconds) {
            return fault_with(STOPPED, "The macro took too long");
        }
        Ok(())
    }

    /// The error of a macro that the person stopped.
    pub fn stopped<T>(&self) -> Res<T> {
        fault_with(STOPPED, "The macro was stopped")
    }

    // -------------------------------------------------------- procedures

    /// Calls a procedure for an event, when the module has it. The values come back as the procedure left them.
    pub fn of_instance(&mut self, unit: usize, me: Option<Rc<Instance>>, name: &str, args: &[Value]) -> Res<Option<Vec<Value>>> {
        let Some(p) = self.find(unit, name, &[ProcKind::Sub, ProcKind::Function]) else { return Ok(None) };
        let n = self.units[unit].procs[p].params.len();
        let slots: Vec<Slot> = args.iter().take(n).map(|v| Rc::new(RefCell::new(v.clone()))).collect();
        let passed = slots.iter().map(|s| Passed { value: s.borrow().clone(), slot: Some(s.clone()), ..Default::default() }).collect();
        self.run(unit, p, me, passed)?;
        Ok(Some(slots.iter().map(|s| s.borrow().clone()).collect()))
    }

    /// The name of a form means a new object after the form unloaded.
    pub fn forget_ready(&mut self, i: &Rc<Instance>) {
        if self.ready[i.unit].as_ref().is_some_and(|r| Rc::ptr_eq(r, i)) {
            self.ready[i.unit] = None;
        }
    }

    pub fn find(&self, unit: usize, name: &str, kinds: &[ProcKind]) -> Option<usize> {
        self.units[unit].procs.iter().position(|p| &*p.name == name && kinds.contains(&p.kind))
    }

    /// Calls a procedure from outside a macro.
    pub fn call(&mut self, unit: usize, index: usize, me: Option<Rc<Instance>>, args: Vec<Value>) -> Res<Value> {
        self.run(unit, index, me, args.into_iter().map(|value| Passed { value, ..Default::default() }).collect())
    }

    /// The same for a procedure of any module; one of a sheet or a class works for the object of its module.
    pub fn call_in(&mut self, unit: usize, index: usize, args: Vec<Value>) -> Res<Value> {
        let me = if self.units[unit].class { Some(self.one(unit)?) } else { None };
        self.call(unit, index, me, args)
    }

    fn run(&mut self, unit: usize, index: usize, me: Option<Rc<Instance>>, mut args: Vec<Passed>) -> Res<Value> {
        if self.base.saturating_sub(here()) > DEEPEST {
            return fault(28);
        }
        let proc = self.units[unit].procs[index].clone();
        let mut f = Frame {
            unit,
            locals: Vec::with_capacity(proc.vars.len()),
            holds: std::iter::repeat_with(|| Hold::None).take(proc.places as usize).collect(),
            me,
            handler: Handler::None,
            failed: None,
            back: Vec::new(),
            at: 0,
            proc,
        };
        let proc = f.proc.clone();
        let mut backs: Vec<(usize, Passed)> = Vec::new();
        for (i, p) in proc.params.iter().enumerate() {
            if p.rest {
                let rest: Vec<Value> = args.drain(i.min(args.len())..).map(|a| a.slot.map_or(a.value, |s| s.borrow().clone())).collect();
                let base = 0;
                f.locals.push(Rc::new(RefCell::new(Value::array(Array::list(Type::Variant, base, rest)))));
                continue;
            }
            let given = match args.get_mut(i).filter(|a| a.name.is_none()) {
                Some(a) => Some(std::mem::replace(a, Passed::gone())),
                None => args.iter().position(|a| a.name.as_ref() == Some(&p.name)).map(|k| std::mem::replace(&mut args[k], Passed::gone())),
            };
            let given = given.filter(|g| g.slot.is_some() || !matches!(g.value, Value::Missing));
            let Some(g) = given else {
                let v = if let Some(e) = &p.default {
                    self.value(&mut f, e)?.to_type(&p.ty)?
                } else if p.optional || !self.units[unit].vba {
                    if p.ty == Type::Variant || !self.units[unit].vba && !self.units[unit].compatible { Value::Missing } else { self.first_of(unit, &p.ty) }
                } else {
                    return fault(449);
                };
                f.locals.push(Rc::new(RefCell::new(v)));
                continue;
            };
            if let Some(s) = g.slot.as_ref().filter(|_| p.by_ref) {
                let v = s.borrow();
                if p.ty == Type::Variant || p.array || fits(&v, &p.ty) {
                    drop(v);
                    f.locals.push(s.clone());
                    continue;
                }
            }
            let v = g.slot.as_ref().map_or_else(|| g.value.clone(), |s| s.borrow().clone());
            let v = if p.array { v } else { self.fitting(v, &p.ty)? };
            f.locals.push(Rc::new(RefCell::new(if p.by_ref { v } else { v.copied() })));
            if p.by_ref && (g.back.is_some() || g.slot.is_some()) {
                backs.push((i, g));
            }
        }
        // LibreOffice takes no notice of values that nobody wants.
        if value::vba() && args.len() > proc.params.len() && !proc.params.last().is_some_and(|p| p.rest) && args[proc.params.len()..].iter().any(|a| a.name.is_none()) {
            return fault(450);
        }
        for (i, v) in proc.vars.iter().enumerate().skip(proc.params.len()) {
            let slot = if v.fixed {
                let first = self.empty(unit, v);
                proc.statics.borrow_mut().entry(i as u32).or_insert_with(|| Rc::new(RefCell::new(first))).clone()
            } else {
                Rc::new(RefCell::new(self.empty(unit, v)))
            };
            f.locals.push(slot);
        }
        let old = std::mem::replace(&mut self.text_compare, self.units[unit].text_compare);
        let base = std::mem::replace(&mut self.array_base, self.units[unit].base);
        let done = self.go(&mut f);
        (self.text_compare, self.array_base) = (old, base);
        done?;
        for (i, g) in backs {
            let v = f.locals[i].borrow().clone();
            match (g.slot, g.back) {
                (Some(s), _) => {
                    let ty = kind_of(&s.borrow());
                    let v = ty.map_or(Ok(v.clone()), |t| v.to_type(&t))?;
                    *s.borrow_mut() = v;
                }
                (None, Some(p)) => self.put(&p, v)?,
                _ => {}
            }
        }
        if matches!(proc.kind, ProcKind::Function | ProcKind::Get) {
            return Ok(f.locals[proc.params.len()].borrow().clone());
        }
        Ok(Value::Empty)
    }

    fn put(&mut self, p: &Place, v: Value) -> Res<()> {
        match p {
            Place::Item(a, i) => {
                let ty = a.borrow().ty.clone();
                let v = self.fitting(v, &ty)?.copied();
                if let Some(x) = a.borrow_mut().items.get_mut(*i) {
                    *x = v;
                }
            }
            Place::Field(r, i) => {
                let var = r.borrow().kind.clone();
                let ty = &var.fields[*i];
                let v = if ty.dims.is_some() { v.copied() } else { self.fitting(v, &ty.ty)?.copied() };
                r.borrow_mut().values[*i] = v;
            }
        }
        Ok(())
    }

    /// A value for a variable of a type; an object gives the value that it stands for.
    fn fitting(&mut self, v: Value, ty: &Type) -> Res<Value> {
        match (&v, ty) {
            (_, Type::Variant) => Ok(v),
            (Value::Object(_), Type::Object | Type::Named(_)) => Ok(v),
            (Value::Object(_), _) => self.plain(v)?.to_type(ty),
            (Value::Array(a), Type::Text) if a.borrow().ty == Type::Byte => {
                let b: Vec<u8> = a.borrow().items.iter().filter_map(|v| v.whole().map(|n| n as u8)).collect();
                let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Ok(Value::text(String::from_utf16_lossy(&w)))
            }
            _ => v.to_type(ty),
        }
    }

    fn go(&mut self, f: &mut Frame) -> Res<()> {
        let proc = f.proc.clone();
        loop {
            self.steps += 1;
            if self.steps & 0xFF == 0 {
                self.check()?;
            }
            let Some(step) = proc.steps.get(f.at) else { return Ok(()) };
            let at = f.at;
            f.at += 1;
            match self.step(f, step) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(e) if e.number <= STOPPED => return Err(e),
                Err(e) => {
                    let line = proc.lines.get(at).copied().unwrap_or_default();
                    if self.failure.is_none() {
                        self.failure = Some(Failure { module: self.units[f.unit].name.to_string(), procedure: proc.name.to_string(), line: line.0, ..Default::default() });
                    }
                    if f.failed.is_some() || f.handler == Handler::None {
                        return Err(e);
                    }
                    self.failure = None;
                    if self.err.number != e.number || self.err.text != e.text {
                        self.err.source = self.project.to_string();
                    }
                    (self.err.number, self.err.text, self.err.line) = (e.number, e.text, if value::vba() { line.1 } else { line.0 });
                    match f.handler {
                        Handler::At(to) => {
                            f.failed = Some(at);
                            f.at = to;
                        }
                        _ => f.at = at + 1,
                    }
                }
            }
            if super::objects::has_ended() {
                self.end_objects()?;
            }
        }
    }

    /// Runs Class_Terminate of the objects that nobody holds any more.
    fn end_objects(&mut self) -> Res<()> {
        while let Some(i) = super::objects::next_ended() {
            if let Some(p) = self.find(i.unit, "class_terminate", &[ProcKind::Sub]) {
                let unit = i.unit;
                self.run(unit, p, Some(Rc::new(i)), Vec::new())?;
            }
        }
        Ok(())
    }

    /// One step. False: the procedure is over.
    fn step(&mut self, f: &mut Frame, step: &Step) -> Res<bool> {
        match step {
            Step::Let(to, e) => {
                let v = self.eval(f, e)?;
                self.assign(f, to, v, false)?;
            }
            Step::Set(to, e) => {
                let v = self.eval(f, e)?;
                if !v.is_object() && !matches!(v, Value::Fields(_)) {
                    return fault(424);
                }
                self.assign(f, to, v, true)?;
            }
            Step::Do(e) => {
                self.eval(f, e)?;
            }
            Step::Unless(e, to) => {
                let v = self.value(f, e)?;
                // Null is not true.
                if matches!(v, Value::Null) || !v.to_bool()? {
                    f.at = *to;
                }
            }
            Step::Jump(to) => f.at = *to,
            Step::For { var, from, to, step, place, end } => {
                let from = self.value(f, from)?;
                let to = self.value(f, to)?;
                let step = match step {
                    Some(s) => self.value(f, s)?,
                    None => Value::Int(1),
                };
                let down = step.to_f64()? < 0.0;
                self.assign(f, var, from.clone(), false)?;
                let over = compare(if down { Op2::Lt } else { Op2::Gt }, &from, &to, false)?.to_bool()?;
                // An end in words counts as its number.
                let to = if let Value::Text(_) = to { Value::Double(to.to_f64()?) } else { to };
                f.holds[*place as usize] = Hold::Count { to, step, down };
                if over {
                    f.at = *end;
                }
            }
            Step::Next { var, place, body } => {
                let now = self.value(f, var)?;
                let Some(Hold::Count { to, step, down }) = f.holds.get(*place as usize) else { return fault(92) };
                let next = arithmetic(Op2::Add, &now, step)?;
                let go = !order(&next, to, false)?.is_some_and(|o| if *down { o.is_lt() } else { o.is_gt() });
                self.assign(f, var, next, false)?;
                if go {
                    f.at = *body;
                }
            }
            Step::Each { var, list, place, end } => {
                let l = self.eval(f, list)?;
                let of = if let Value::Object(Obj::Thing(t)) = &l { Some(t.clone()) } else { None };
                let l = self.each(l)?;
                f.holds[*place as usize] = Hold::List(l.into_iter(), of, 0);
                if !self.next_of(f, var, *place)? {
                    f.at = *end;
                }
            }
            Step::EachNext { var, place, body } => {
                if self.next_of(f, var, *place)? {
                    f.at = *body;
                }
            }
            Step::Select(e, place) => {
                let v = self.value(f, e)?;
                f.holds[*place as usize] = Hold::Value(v);
            }
            Step::Case(place, tests, to) => {
                let Some(Hold::Value(v)) = f.holds.get(*place as usize) else { return Ok(true) };
                let v = v.clone();
                let mut hit = tests.is_empty();
                for t in tests {
                    hit = match t {
                        Test::Is(op, e) => {
                            let x = self.value(f, e)?;
                            is_true(&compare(*op, &v, &x, self.text_compare)?)
                        }
                        Test::Range(a, b) => {
                            let (a, b) = (self.value(f, a)?, self.value(f, b)?);
                            is_true(&compare(Op2::Ge, &v, &a, self.text_compare)?) && is_true(&compare(Op2::Le, &v, &b, self.text_compare)?)
                        }
                    };
                    if hit {
                        break;
                    }
                }
                if !hit {
                    f.at = *to;
                }
            }
            Step::With(e, place) => {
                let v = self.eval(f, e)?;
                f.holds[*place as usize] = Hold::Value(v);
            }
            Step::Dim(vars) => {
                for v in vars {
                    let Some(i) = f.proc.names.borrow().get(&v.name).copied() else { continue };
                    if v.dims.as_ref().is_some_and(|d| !d.is_empty()) {
                        if matches!(*f.locals[i as usize].borrow(), Value::Empty) || !value::vba() {
                            let a = self.array(f, v)?;
                            *f.locals[i as usize].borrow_mut() = a;
                        }
                    } else if !value::vba() && !v.fixed {
                        // LibreOffice empties a variable at each Dim that it meets.
                        let x = self.empty(f.unit, v);
                        *f.locals[i as usize].borrow_mut() = x;
                    }
                }
            }
            Step::ReDim(keep, vars) => {
                for (to, v) in vars {
                    self.redim(f, *keep, to, v)?;
                }
            }
            Step::Erase(l) => {
                for e in l {
                    let v = self.eval(f, e)?;
                    if let Value::Array(a) = &v {
                        let mut a = a.borrow_mut();
                        if a.fixed {
                            let first = self.first_of(f.unit, &a.ty);
                            a.items.iter_mut().for_each(|x| *x = first.copied());
                        } else {
                            *a = Array::new(a.ty.clone(), Vec::new(), || Value::Empty)?;
                        }
                    } else {
                        return fault(13);
                    }
                }
            }
            Step::Align(right, to, e) => {
                let len = self.value(f, to)?.to_text()?.chars().count();
                let t = self.value(f, e)?.to_text()?;
                let t: String = t.chars().take(len).collect();
                let pad = " ".repeat(len - t.chars().count());
                self.assign(f, to, Value::text(if *right { pad + &t } else { t + &pad }), false)?;
            }
            Step::Mid(to, start, len, e) => {
                let old: Vec<char> = self.value(f, to)?.to_text()?.chars().collect();
                let start = self.number(f, start)?;
                if start < 1 || start as usize > old.len() {
                    return fault(5);
                }
                let new: Vec<char> = self.value(f, e)?.to_text()?.chars().collect();
                if !value::vba() {
                    // LibreOffice takes out as many letters as the length says, also when the new text is shorter.
                    let from = start as usize - 1;
                    let n = match len {
                        Some(l) => usize::try_from(self.number(f, l)?).unwrap_or(0).min(old.len() - from),
                        None => old.len() - from,
                    };
                    let out: String = old[..from].iter().chain(new.iter().take(n)).chain(&old[from + n..]).collect();
                    self.assign(f, to, Value::text(out), false)?;
                    return Ok(true);
                }
                let mut n = new.len().min(old.len() + 1 - start as usize);
                if let Some(l) = len {
                    n = n.min(usize::try_from(self.number(f, l)?).or_else(|_| fault(5))?);
                }
                let mut out = old;
                out[start as usize - 1..start as usize - 1 + n].copy_from_slice(&new[..n]);
                self.assign(f, to, Value::text(out.into_iter().collect::<String>()), false)?;
            }
            Step::OnError(to) => {
                f.handler = Handler::At(*to);
                self.err = ErrState::default();
            }
            Step::OnErrorNext => {
                f.handler = Handler::Next;
                self.err = ErrState::default();
            }
            Step::OnErrorOff => {
                f.handler = Handler::None;
                self.err = ErrState::default();
            }
            Step::OnErrorClear => {
                f.failed = None;
                self.err = ErrState::default();
            }
            Step::Resume(to) => {
                let Some(at) = f.failed.take() else { return fault(20) };
                self.err = ErrState::default();
                f.at = to.unwrap_or(at);
            }
            Step::ResumeNext => {
                let Some(at) = f.failed.take() else { return fault(20) };
                self.err = ErrState::default();
                f.at = at + 1;
            }
            Step::GoSub(to) => {
                if f.back.len() > 10_000 {
                    return fault(28);
                }
                f.back.push(f.at);
                f.at = *to;
            }
            Step::Return => match f.back.pop() {
                Some(at) => f.at = at,
                None => return fault(3),
            },
            Step::OnValue(e, to, sub) => {
                let n = self.number(f, e)?;
                if !(0..=255).contains(&n) {
                    return fault(5);
                }
                if let Some(to) = (n as usize).checked_sub(1).and_then(|n| to.get(n)) {
                    if *sub {
                        f.back.push(f.at);
                    }
                    f.at = *to;
                }
            }
            Step::Exit => {
                if f.handler != Handler::None {
                    self.err = ErrState::default();
                }
                return Ok(false);
            }
            Step::End => return fault_with(ENDED, ""),
            Step::Raise(e) => {
                let n = self.number(f, e)?;
                return fault(n);
            }
            Step::Event(name, args) => self.event(f, name, args)?,
            Step::Print(l, goes_on) => {
                let mut s = std::mem::take(&mut self.line);
                for e in l {
                    let v = self.value(f, e)?;
                    match &v {
                        Value::Text(t) => s.push_str(t),
                        Value::Null => s.push_str("Null"),
                        Value::Empty | Value::Missing => {}
                        Value::Nothing => return fault(91),
                        Value::Error(n) => s.push_str(&format!("Error {n}")),
                        v => {
                            let t = v.to_text()?;
                            // Numbers have a place for the sign and a space after them.
                            if matches!(v, Value::Bool(_) | Value::Date(_)) || l.len() == 1 { s.push_str(&t) } else { s.push_str(&format!("{}{} ", if t.starts_with('-') { "" } else { " " }, &*t)) }
                        }
                    }
                }
                if *goes_on { self.line = s } else { self.print(s.trim_end().to_string()) }
            }
            Step::Files(what) => return no_files(what),
        }
        Ok(true)
    }

    pub fn print(&mut self, s: String) {
        self.screen.print(&s);
        if self.printed.len() < 10_000 {
            self.printed.push(s);
        }
    }

    fn redim(&mut self, f: &mut Frame, keep: bool, to: &Expr, v: &Var) -> Res<()> {
        let dims = self.bounds(f, v)?;
        let now = match self.eval(f, to)? {
            Value::Array(a) => Some(a),
            Value::Empty => None,
            _ => return fault(13),
        };
        let ty = now.as_ref().map_or(v.ty.clone(), |a| a.borrow().ty.clone());
        let unit = f.unit;
        let mut a = match &now {
            Some(a) if keep => {
                let mut b = a.borrow().copy();
                // Only the last bound can change, but the first ones may be given again.
                let n = b.dims.len();
                if n > 0 && value::vba() && (n != dims.len() || b.dims[..n - 1] != dims[..n - 1] || b.dims[n - 1].0 != dims[n - 1].0) {
                    return fault(9);
                }
                b.resize(dims, || self.first_of(unit, &ty))?;
                b
            }
            _ => Array::new(ty.clone(), dims, || self.first_of(unit, &ty))?,
        };
        a.fixed = false;
        match to {
            Expr::Name(n, at) => {
                let w = self.found(f, n, at)?;
                let s = self.slot(f, w)?;
                *s.borrow_mut() = Value::array(a);
            }
            // The list of a field or an object stays the same one.
            _ => match now {
                Some(now) => *now.borrow_mut() = a,
                None => return self.assign(f, to, Value::array(a), false),
            },
        }
        Ok(())
    }

    fn next_of(&mut self, f: &mut Frame, var: &Expr, place: u32) -> Res<bool> {
        let v = match f.holds.get_mut(place as usize) {
            Some(Hold::List(l, of, i)) => {
                *i += 1;
                l.next().filter(|_| !of.as_ref().is_some_and(|o| o.over(*i - 1)))
            }
            _ => return fault(92),
        };
        let Some(v) = v else { return Ok(false) };
        let set = v.is_object();
        self.assign(f, var, v, set)?;
        Ok(true)
    }

    pub fn each(&mut self, l: Value) -> Res<Vec<Value>> {
        Ok(match l {
            Value::Array(a) => a.borrow().items.clone(),
            Value::Object(Obj::List(l)) => l.borrow().values(),
            Value::Object(Obj::Map(l)) => l.borrow().keys(),
            Value::Object(Obj::Thing(t)) => t.each(self)?,
            Value::Object(Obj::Class(i)) => match self.find(i.unit, "newenum", &[ProcKind::Get, ProcKind::Function]) {
                Some(p) => {
                    let v = self.run(i.unit, p, Some(i), Vec::new())?;
                    self.each(v)?
                }
                None => return fault(438),
            },
            Value::Nothing => return fault(91),
            _ => return fault(13),
        })
    }

    fn event(&mut self, f: &mut Frame, name: &Rc<str>, args: &[Arg]) -> Res<()> {
        let Some(me) = f.me.clone() else { return Ok(()) };
        let listeners = me.listeners();
        for (owner, unit, var) in listeners {
            let Some(p) = self.find(unit, &format!("{var}_{name}"), &[ProcKind::Sub]) else { continue };
            let mut passed = Vec::new();
            for a in args {
                passed.push(self.passed(f, a)?);
            }
            self.run(unit, p, owner, passed)?;
        }
        Ok(())
    }

    // -------------------------------------------------------- names

    fn where_is(&mut self, f: &mut Frame, n: &Rc<str>) -> Res<Where> {
        if let Some(i) = f.proc.names.borrow().get(n) {
            return Ok(Where::Local(*i));
        }
        let of = |u: usize, unit: &Unit| -> Option<Where> {
            if let Some(i) = unit.vars.iter().position(|v| v.name == *n) {
                return Some(Where::Global(u as u32, i as u32));
            }
            if let Some(i) = unit.procs.iter().position(|p| p.name == *n && matches!(p.kind, ProcKind::Sub | ProcKind::Function | ProcKind::Get)).or_else(|| unit.procs.iter().position(|p| p.name == *n)) {
                return Some(Where::Proc(u as u32, i as u32));
            }
            unit.enums.iter().find(|e| e.0 == *n).map(|e| Where::Number(e.1))
        };
        if let Some(w) = of(f.unit, &self.units[f.unit]) {
            return Ok(w);
        }
        if &**n == "me" {
            return Ok(Where::Me);
        }
        if self.dialogs.get(f.unit).and_then(|d| d.as_ref()).is_some_and(|d| super::forms::knows(d, n)) {
            return Ok(Where::Own);
        }
        if self.units[f.unit].class && self.host.as_ref().is_some_and(|h| h.own(&self.units[f.unit].name, n)) {
            return Ok(Where::Own);
        }
        for (u, unit) in self.units.iter().enumerate() {
            if !unit.class {
                if let Some(w) = of(u, unit) {
                    return Ok(w);
                }
            } else if let Some(e) = unit.enums.iter().find(|e| e.0 == *n) {
                return Ok(Where::Number(e.1));
            }
        }
        if let Some(u) = self.units.iter().position(|u| *low(&u.name) == **n) {
            return Ok(Where::Unit(u as u32));
        }
        if self.host.as_ref().is_some_and(|h| h.first(n)) {
            return Ok(Where::Host);
        }
        if builtins::known(n) {
            return Ok(Where::Builtin);
        }
        if self.host.as_ref().is_some_and(|h| h.knows(n)) {
            return Ok(Where::Host);
        }
        if self.units.iter().any(|u| u.declared.contains(n)) {
            return fault_with(453, format!("\"{n}\" is a function of the system. Macros in Voffice cannot use it"));
        }
        if self.units[f.unit].explicit || ["vb", "xl", "wd", "mso"].iter().any(|p| n.starts_with(p) && n.len() > 4) {
            return fault_with(35, format!("The name \"{n}\" is not known"));
        }
        let i = f.locals.len() as u32;
        f.proc.names.borrow_mut().insert(n.clone(), i);
        f.locals.push(Rc::default());
        Ok(Where::Local(i))
    }

    /// The object of the module that runs.
    fn eval_own(&mut self, f: &Frame) -> Res<Value> {
        if let Some(i) = f.me.as_ref().filter(|i| i.form.borrow().is_some()) {
            return Ok(Value::Object(Obj::Class(i.clone())));
        }
        let name = self.units[f.unit].name.clone();
        self.host.as_ref().and_then(|h| h.module(&name)).map_or_else(|| fault(91), Ok)
    }

    fn found(&mut self, f: &mut Frame, n: &Rc<str>, at: &Cell<Where>) -> Res<Where> {
        let w = at.get();
        if w != Where::Unknown {
            return Ok(w);
        }
        let w = self.where_is(f, n)?;
        // Expressions of modules have no procedure of their own that keeps the places.
        if !f.proc.name.is_empty() || !matches!(w, Where::Local(_)) {
            at.set(w);
        }
        Ok(w)
    }

    fn slot(&mut self, f: &mut Frame, w: Where) -> Res<Slot> {
        match w {
            Where::Local(i) => {
                while f.locals.len() <= i as usize {
                    f.locals.push(Rc::default());
                }
                Ok(f.locals[i as usize].clone())
            }
            Where::Global(u, i) => {
                let u = u as usize;
                if self.units[u].class {
                    let me = match f.me.as_ref().filter(|m| m.unit == u) {
                        Some(m) => m.clone(),
                        None => self.one(u)?,
                    };
                    return me.slots.get(i as usize).cloned().ok_or(Fault { number: 51, text: error_text(51).into() });
                }
                Ok(self.globals[u][i as usize].clone())
            }
            _ => fault(51),
        }
    }

    fn var_of<'a>(&'a self, f: &'a Frame, w: Where) -> Option<&'a Var> {
        match w {
            Where::Local(i) => f.proc.vars.get(i as usize),
            Where::Global(u, i) => self.units[u as usize].vars.get(i as usize),
            _ => None,
        }
    }

    /// The object that a class module has from the start (a sheet, the workbook, a form).
    fn one(&mut self, u: usize) -> Res<Rc<Instance>> {
        if let Some(i) = &self.ready[u] {
            return Ok(i.clone());
        }
        let i = self.instance(u)?;
        self.ready[u] = Some(i.clone());
        Ok(i)
    }

    fn instance(&mut self, u: usize) -> Res<Rc<Instance>> {
        let unit = self.units[u].clone();
        let slots = self.fresh(u, &unit.vars);
        let ends = unit.procs.iter().any(|p| &*p.name == "class_terminate");
        let i = Rc::new(Instance::new(u, unit.name.clone(), slots.clone(), ends));
        self.living.push(Rc::downgrade(&i));
        if self.living.len() % 4096 == 0 {
            self.living.retain(|w| w.strong_count() > 0);
        }
        self.first_values(u, &slots, Some(i.clone()))?;
        let dialog = self.dialogs.get(u).cloned().flatten();
        if let Some(d) = &dialog {
            super::forms::attach(self, &i, d)?;
        }
        if let Some(p) = self.find(u, if dialog.is_some() { "userform_initialize" } else { "class_initialize" }, &[ProcKind::Sub]) {
            self.run(u, p, Some(i.clone()), Vec::new())?;
        }
        Ok(i)
    }

    pub fn new_object(&mut self, name: &str) -> Res<Value> {
        if let Some(v) = self.host.as_ref().and_then(|h| h.make(name)) {
            return Ok(v);
        }
        Ok(Value::Object(match name {
            "collection" => self.collection(),
            "dictionary" | "scripting.dictionary" => self.dictionary(),
            _ => match self.units.iter().position(|u| u.class && *low(&u.name) == *name) {
                Some(u) => Obj::Class(self.instance(u)?),
                None if self.record(0, name).is_some() => return Ok(self.first_of(0, &Type::Named(name.into()))),
                None => return fault_with(429, format!("Macros in Voffice cannot make an object of the kind \"{name}\"")),
            },
        }))
    }

    /// `Application.Run "Module1.Name", 1, 2`
    pub fn run_by_name(&mut self, a: &Args) -> Res<Value> {
        let name = self.plain(a.items.first().or(a.names.first().map(|n| &n.1)).cloned().unwrap_or_default())?.to_text()?;
        let name = low(name.rsplit('!').next().unwrap_or(&name));
        let (module, name) = name.rsplit_once('.').map_or((None, &*name), |(x, n)| (x.rsplit('.').next(), n));
        let kinds = [ProcKind::Sub, ProcKind::Function];
        let of = |u: &usize| module.is_none_or(|x| self.units[*u].name.eq_ignore_ascii_case(x));
        match (0..self.units.len()).filter(of).find_map(|u| self.find(u, name, &kinds).map(|p| (u, p))) {
            Some((u, p)) => self.call_in(u, p, a.items.get(1..).unwrap_or(&[]).to_vec()),
            None => fault_with(1004, format!("There is no macro with the name \"{name}\"")),
        }
    }

    /// A function of the language.
    pub fn builtin(&mut self, n: &str, a: &Args) -> Res<Value> {
        builtins::call(self, n, a.clone())
    }

    pub fn collection(&mut self) -> Obj {
        let l = Rc::new(RefCell::new(Collection::default()));
        self.lists.push(Rc::downgrade(&l));
        if self.lists.len() % 4096 == 0 {
            self.lists.retain(|w| w.strong_count() > 0);
        }
        Obj::List(l)
    }

    fn dictionary(&mut self) -> Obj {
        let l = Rc::new(RefCell::new(Dictionary::default()));
        self.maps.push(Rc::downgrade(&l));
        if self.maps.len() % 4096 == 0 {
            self.maps.retain(|w| w.strong_count() > 0);
        }
        Obj::Map(l)
    }

    /// Lets go of objects that hold each other.
    pub fn finish(&mut self) {
        if !self.line.is_empty() {
            let s = std::mem::take(&mut self.line);
            self.print(s);
        }
        self.living.drain(..).filter_map(|w| w.upgrade()).for_each(|i| i.clear());
        self.lists.drain(..).filter_map(|w| w.upgrade()).for_each(|l| drop(std::mem::take(&mut *l.borrow_mut())));
        self.maps.drain(..).filter_map(|w| w.upgrade()).for_each(|l| drop(std::mem::take(&mut *l.borrow_mut())));
        while super::objects::next_ended().is_some() {}
    }

    // -------------------------------------------------------- values

    /// The value of an expression; an object gives the value that it stands for.
    fn value(&mut self, f: &mut Frame, e: &Expr) -> Res<Value> {
        let v = self.eval(f, e)?;
        self.plain(v)
    }

    pub fn plain(&mut self, mut v: Value) -> Res<Value> {
        for _ in 0..16 {
            let Value::Object(_) = v else { return Ok(v) };
            v = self.member(&v, "", &Args::default())?;
        }
        fault(13)
    }

    fn eval(&mut self, f: &mut Frame, e: &Expr) -> Res<Value> {
        match e {
            Expr::Const(v) => Ok(v.clone()),
            Expr::Name(n, at) => {
                let w = self.found(f, n, at)?;
                match w {
                    Where::Local(_) | Where::Global(..) => {
                        if let Where::Local(i) = w {
                            if let Some(s) = f.locals.get(i as usize) {
                                let v = s.borrow();
                                if !matches!(*v, Value::Nothing) {
                                    return Ok(v.clone());
                                }
                            }
                        }
                        self.read(f, w)
                    }
                    _ => self.named(f, n, w, &[]),
                }
            }
            Expr::Two(op, a, b) => {
                if *op == Op2::Is {
                    let (a, b) = (self.eval(f, a)?, self.eval(f, b)?);
                    return Ok(Value::Bool(match (&a, &b) {
                        (Value::Nothing, Value::Nothing) => true,
                        (Value::Object(a), Value::Object(b)) => a.same(b),
                        (Value::Object(_), Value::Nothing) | (Value::Nothing, Value::Object(_)) => false,
                        _ => return fault(424),
                    }));
                }
                let a = self.value(f, a)?;
                let b = self.value(f, b)?;
                match op {
                    Op2::Join => join(&a, &b),
                    Op2::Like => {
                        if matches!(a, Value::Null) || matches!(b, Value::Null) {
                            return Ok(Value::Null);
                        }
                        Ok(Value::Bool(like(&*a.to_text()?, &*b.to_text()?, self.text_compare)?))
                    }
                    Op2::Eq | Op2::Ne | Op2::Lt | Op2::Gt | Op2::Le | Op2::Ge => compare(*op, &a, &b, self.text_compare),
                    Op2::And | Op2::Or | Op2::Xor | Op2::Eqv | Op2::Imp => bits(*op, &a, &b),
                    _ => arithmetic(*op, &a, &b),
                }
            }
            Expr::Call(head, args) => self.call_of(f, head, args),
            Expr::Member(..) => self.call_of(f, e, &[]),
            Expr::With(p) => match f.holds.get(*p as usize) {
                Some(Hold::Value(v)) => Ok(v.clone()),
                _ => fault(91),
            },
            Expr::Key(o, name) => {
                let o = self.eval(f, o)?;
                let v = self.member(&o, "", &Args::of(vec![Value::text(&**name)]))?;
                Ok(v)
            }
            Expr::Neg(a) => negative(&self.value(f, a)?),
            Expr::Not(a) => not(&self.value(f, a)?),
            Expr::New(n) => self.new_object(n),
            Expr::TypeOf(a, n) => {
                let v = self.eval(f, a)?;
                Ok(Value::Bool(match &v {
                    Value::Object(o) => &**n == "object" || *low(&o.type_name()) == **n,
                    Value::Nothing => false,
                    _ => return fault(424),
                }))
            }
            Expr::Square(t) => match self.host.clone() {
                Some(h) => h.square(self, t),
                None => fault(424),
            },
            Expr::Group(a) => self.value(f, a).or_else(|e| if e.number == 438 { self.eval(f, a) } else { Err(e) }),
        }
    }

    /// The value of a variable. A variable with "New" gets its object when it is used.
    fn read(&mut self, f: &mut Frame, w: Where) -> Res<Value> {
        let s = self.slot(f, w)?;
        let v = s.borrow().clone();
        if matches!(v, Value::Nothing) {
            if let Some(Type::Named(n)) = self.var_of(f, w).filter(|v| v.new).map(|v| v.ty.clone()) {
                let v = self.new_object(&n)?;
                *s.borrow_mut() = v.clone();
                return Ok(v);
            }
        }
        Ok(v)
    }

    fn args(&mut self, f: &mut Frame, args: &[Arg]) -> Res<Args> {
        let mut out = Args::default();
        for a in args {
            let v = match &a.value {
                Some(e) => self.eval(f, e)?,
                None => Value::Missing,
            };
            match &a.name {
                Some(n) => out.names.push((n.clone(), v)),
                None => out.items.push(v),
            }
        }
        Ok(out)
    }

    /// A value for a parameter, with the place that takes it back.
    fn passed(&mut self, f: &mut Frame, a: &Arg) -> Res<Passed> {
        let mut out = Passed { name: a.name.clone(), value: Value::Missing, ..Default::default() };
        let Some(e) = &a.value else { return Ok(out) };
        match e {
            Expr::Name(n, at) => {
                let w = self.found(f, n, at)?;
                if let Where::Local(_) | Where::Global(..) = w {
                    self.read(f, w)?;
                    if self.var_of(f, w).is_none_or(|v| v.constant.is_none()) {
                        out.slot = Some(self.slot(f, w)?);
                        return Ok(out);
                    }
                }
                out.value = self.eval(f, e)?;
            }
            Expr::Call(head, args) if !args.is_empty() => {
                // An item of an array.
                if let Expr::Name(n, at) = &**head {
                    let w = self.found(f, n, at)?;
                    if let Where::Local(_) | Where::Global(..) = w {
                        if let Value::Array(x) = self.read(f, w)? {
                            let i = self.args(f, args)?;
                            let k = index(&x, &i)?;
                            out.value = x.borrow().items[k].clone();
                            out.back = Some(Place::Item(x, k));
                            return Ok(out);
                        }
                    }
                }
                out.value = self.eval(f, e)?;
            }
            Expr::Member(o, n) if !matches!(&**o, Expr::Name(n, at) if !matches!(self.found(f, n, at), Ok(Where::Local(_) | Where::Global(..)))) => {
                let o = self.eval(f, o)?;
                if let Value::Fields(r) = &o {
                    let k = field(r, n)?;
                    out.value = r.borrow().values[k].clone();
                    out.back = Some(Place::Field(r.clone(), k));
                } else {
                    out.value = self.member_or_call(f, &o, n, &[])?;
                }
            }
            e => out.value = self.eval(f, e)?,
        }
        Ok(out)
    }

    fn call_proc(&mut self, f: &mut Frame, unit: usize, index: usize, me: Option<Rc<Instance>>, args: &[Arg]) -> Res<Value> {
        let p = self.units[unit].procs[index].clone();
        // A function without values that gives a list: the values are the index.
        if p.params.is_empty() && !args.is_empty() && p.kind != ProcKind::Sub {
            let v = self.run(unit, index, me, Vec::new())?;
            let a = self.args(f, args)?;
            return self.item(&v, &a);
        }
        let mut l = Vec::with_capacity(args.len());
        for a in args {
            l.push(self.passed(f, a)?);
        }
        self.run(unit, index, me, l)
    }

    /// The object that a procedure of a module works for.
    fn me_for(&mut self, f: &Frame, unit: usize) -> Res<Option<Rc<Instance>>> {
        if !self.units[unit].class {
            return Ok(None);
        }
        match f.me.as_ref().filter(|m| m.unit == unit) {
            Some(m) => Ok(Some(m.clone())),
            None => Ok(Some(self.one(unit)?)),
        }
    }

    /// A name with values, which is no variable without them.
    fn named(&mut self, f: &mut Frame, n: &Rc<str>, w: Where, args: &[Arg]) -> Res<Value> {
        match w {
            Where::Local(_) | Where::Global(..) => {
                let v = self.read(f, w)?;
                let own = matches!(w, Where::Local(_)) && *n == f.proc.name;
                if own && !matches!(v, Value::Array(_) | Value::Object(_)) {
                    if let Some(p) = self.find(f.unit, n, &[f.proc.kind]) {
                        let me = f.me.clone();
                        return self.call_proc(f, f.unit, p, me, args);
                    }
                }
                if args.is_empty() {
                    return Ok(v);
                }
                let a = self.args(f, args)?;
                self.item(&v, &a)
            }
            Where::Proc(u, i) => {
                let me = self.me_for(f, u as usize)?;
                self.call_proc(f, u as usize, i as usize, me, args)
            }
            Where::Number(n) => Ok(i32::try_from(n).map_or(Value::LongLong(n), Value::Long)),
            Where::Unit(u) => {
                let u = u as usize;
                let name = self.units[u].name.clone();
                if let Some(v) = self.host.clone().and_then(|h| h.module(&name)) {
                    return Ok(v);
                }
                if self.units[u].class { Ok(Value::Object(Obj::Class(self.one(u)?))) } else { Ok(Value::Object(Obj::Unit(u as u32))) }
            }
            Where::Me => {
                let name = self.units[f.unit].name.clone();
                if let Some(v) = self.host.clone().and_then(|h| h.module(&name)) {
                    return Ok(v);
                }
                match &f.me {
                    Some(m) => Ok(Value::Object(Obj::Class(m.clone()))),
                    None => fault(91),
                }
            }
            Where::Builtin => {
                let a = self.args(f, args)?;
                if &**n == "erl" {
                    return Ok(Value::Long(self.err.line as i32));
                }
                builtins::call(self, n, a)
            }
            Where::Own => {
                let me = self.eval_own(f)?;
                self.member_or_call(f, &me, n, args)
            }
            Where::Host => {
                let a = self.args(f, args)?;
                match self.host.clone() {
                    Some(h) => h.get(self, n, &a),
                    None => fault(51),
                }
            }
            Where::Unknown => fault(51),
        }
    }

    /// Whether the words before a dot only say where a name is ("VBA.Left", "Color.Red", "XlDirection.xlUp").
    fn only_place(&self, n: &str) -> bool {
        matches!(n, "vba" | "strings" | "math" | "conversion" | "interaction" | "information" | "datetime" | "constants" | "excel" | "word" | "office" | "scripting")
            || *n == *self.project
            || self.libraries.iter().any(|l| **l == *n)
            || ["xl", "wd", "mso", "vb"].iter().any(|p| n.starts_with(p))
            || self.units.iter().any(|u| u.enum_names.iter().any(|e| **e == *n))
    }

    fn call_of(&mut self, f: &mut Frame, head: &Expr, args: &[Arg]) -> Res<Value> {
        match head {
            Expr::Name(n, at) => {
                let w = self.found(f, n, at)?;
                self.named(f, n, w, args)
            }
            Expr::Member(o, n) => {
                if let Expr::Name(o, at) = &**o {
                    let w = if at.get() == Where::Unknown && !f.proc.names.borrow().contains_key(o) && self.only_place(o) {
                        let w = self.where_is(f, n)?;
                        return self.named(f, n, w, args);
                    } else {
                        self.found(f, o, at)?
                    };
                    let own = match w {
                        Where::Unit(u) => Some(u as usize),
                        Where::Me => Some(f.unit),
                        _ => None,
                    };
                    if let Some(u) = own {
                        if let Some(v) = self.of_unit(f, u, n, args)? {
                            return Ok(v);
                        }
                    }
                }
                let o = self.eval(f, o)?;
                self.member_or_call(f, &o, n, args)
            }
            e => {
                let v = self.eval(f, e)?;
                if args.is_empty() {
                    return Ok(v);
                }
                let a = self.args(f, args)?;
                self.item(&v, &a)
            }
        }
    }

    /// A member of a module.
    fn of_unit(&mut self, f: &mut Frame, u: usize, n: &str, args: &[Arg]) -> Res<Option<Value>> {
        let me = self.me_for(f, u)?;
        if let Some(p) = self.find(u, n, &[ProcKind::Sub, ProcKind::Function, ProcKind::Get]) {
            return self.call_proc(f, u, p, me, args).map(Some);
        }
        if let Some(i) = self.units[u].vars.iter().position(|v| &*v.name == n) {
            let s = match &me {
                Some(m) => m.slots[i].clone(),
                None => self.globals[u][i].clone(),
            };
            let v = s.borrow().clone();
            if args.is_empty() {
                return Ok(Some(v));
            }
            let a = self.args(f, args)?;
            return self.item(&v, &a).map(Some);
        }
        Ok(self.units[u].enums.iter().find(|e| &*e.0 == n).map(|e| Value::Long(e.1 as i32)))
    }

    /// A member of an object, where the call can change the variables that it gets.
    fn member_or_call(&mut self, f: &mut Frame, o: &Value, n: &str, args: &[Arg]) -> Res<Value> {
        if let Value::Object(Obj::Class(i)) = o {
            if let Some(p) = self.find(i.unit, n, &[ProcKind::Sub, ProcKind::Function, ProcKind::Get]) {
                return self.call_proc(f, i.unit, p, Some(i.clone()), args);
            }
        }
        let a = self.args(f, args)?;
        self.member(o, n, &a)
    }

    /// An item of an array or a list.
    pub fn item(&mut self, v: &Value, a: &Args) -> Res<Value> {
        match v {
            Value::Array(x) => {
                if a.is_empty() {
                    return Ok(v.clone());
                }
                let mut flat = Args::default();
                for i in &a.items {
                    flat.items.push(self.plain(i.clone())?);
                }
                let k = index(x, &flat)?;
                let v = x.borrow().items[k].clone();
                Ok(v)
            }
            Value::Object(_) => self.member(v, "", a),
            Value::Nothing => fault(91),
            _ if a.is_empty() => Ok(v.clone()),
            _ => fault(13),
        }
    }

    /// Reads or calls a member of an object.
    pub fn member(&mut self, o: &Value, n: &str, a: &Args) -> Res<Value> {
        match o {
            Value::Object(Obj::Class(i)) => {
                let name: Rc<str> = if n.is_empty() {
                    match self.units[i.unit].default.clone() {
                        Some(d) => d,
                        None => return fault(438),
                    }
                } else {
                    n.into()
                };
                if let Some(p) = self.find(i.unit, &name, &[ProcKind::Sub, ProcKind::Function, ProcKind::Get]) {
                    let params = self.units[i.unit].procs[p].params.len();
                    if params == 0 && !a.is_empty() {
                        let v = self.run(i.unit, p, Some(i.clone()), Vec::new())?;
                        return self.item(&v, a);
                    }
                    let l = a.items.iter().map(|v| Passed { value: v.clone(), ..Default::default() }).chain(a.names.iter().map(|(n, v)| Passed { name: Some(n.clone()), value: v.clone(), ..Default::default() })).collect();
                    return self.run(i.unit, p, Some(i.clone()), l);
                }
                match self.units[i.unit].vars.iter().position(|v| v.name == name) {
                    Some(k) => {
                        let v = i.slots.get(k).map(|s| s.borrow().clone()).unwrap_or_default();
                        self.item(&v, a)
                    }
                    None => {
                        let form = i.form.borrow().clone();
                        form.map_or_else(|| fault(438), |f| super::forms::get(self, i, &f, &name, a))
                    }
                }
            }
            Value::Object(Obj::List(l)) => Collection::get(l, self, n, a),
            Value::Object(Obj::Map(l)) => Dictionary::get(l, self, n, a),
            Value::Object(Obj::Unit(u)) => {
                let u = *u as usize;
                if let Some(p) = self.find(u, n, &[ProcKind::Sub, ProcKind::Function, ProcKind::Get]) {
                    let l = a.items.iter().map(|v| Passed { value: v.clone(), ..Default::default() }).collect();
                    return self.run(u, p, None, l);
                }
                match self.units[u].vars.iter().position(|v| &*v.name == n) {
                    Some(k) => {
                        let v = self.globals[u][k].borrow().clone();
                        self.item(&v, a)
                    }
                    None => fault(438),
                }
            }
            Value::Object(Obj::Err) => self.err_get(n, a),
            Value::Object(Obj::Debug) => match n {
                "assert" => Ok(Value::Empty),
                "print" => {
                    let mut s = String::new();
                    for v in &a.items {
                        s.push_str(&self.plain(v.clone())?.to_text()?);
                    }
                    self.print(s);
                    Ok(Value::Empty)
                }
                _ => fault(438),
            },
            Value::Object(Obj::Thing(t)) => t.clone().get(self, n, a),
            Value::Fields(r) => {
                let v = {
                    let k = field(r, n)?;
                    r.borrow().values[k].clone()
                };
                self.item(&v, a)
            }
            Value::Nothing => fault(91),
            _ => fault(424),
        }
    }

    fn err_get(&mut self, n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "" | "number" => Value::Long(self.err.number),
            "description" => Value::text(&*self.err.text),
            "source" => Value::text(&*self.err.source),
            "helpfile" => Value::text(""),
            "helpcontext" | "lastdllerror" => Value::Long(0),
            "clear" => {
                self.err = ErrState::default();
                Value::Empty
            }
            "raise" => {
                let number = self.plain(a.need(0, "number")?.clone())?.to_i32()?;
                let source = match a.at(1, "source") {
                    Some(v) => self.plain(v.clone())?.to_text()?.to_string(),
                    None => self.project.to_string(),
                };
                let text = match a.at(2, "description") {
                    Some(v) => self.plain(v.clone())?.to_text()?.to_string(),
                    None => error_text(number).to_string(),
                };
                if number == 0 {
                    return fault(5);
                }
                self.err = ErrState { number, text: text.clone(), source, line: 0 };
                return fault_with(number, text);
            }
            _ => return fault(438),
        })
    }

    // -------------------------------------------------------- a new value

    fn assign(&mut self, f: &mut Frame, to: &Expr, v: Value, set: bool) -> Res<()> {
        match to {
            Expr::Name(n, at) => {
                let w = self.found(f, n, at)?;
                match w {
                    Where::Local(_) | Where::Global(..) => self.store(f, w, v, set),
                    Where::Proc(u, _) => {
                        let me = self.me_for(f, u as usize)?;
                        self.property(u as usize, me, n, Args::default(), v, set)
                    }
                    Where::Host => match self.host.clone() {
                        Some(h) => {
                            let v = if set { v } else { self.let_value(v)? };
                            h.set(self, n, &Args::default(), v)
                        }
                        None => fault(51),
                    },
                    Where::Own => {
                        let me = self.eval_own(f)?;
                        self.set_member(&me, n, &Args::default(), v, set)
                    }
                    Where::Builtin => builtins::assign(self, n, v),
                    Where::Unit(_) | Where::Me => {
                        let o = self.eval(f, to)?;
                        self.set_member(&o, "", &Args::default(), v, set)
                    }
                    _ => fault_with(450, format!("\"{n}\" cannot take a value")),
                }
            }
            Expr::Call(head, args) => match &**head {
                Expr::Name(n, at) => {
                    let w = self.found(f, n, at)?;
                    match w {
                        Where::Local(_) | Where::Global(..) => {
                            let x = self.read(f, w)?;
                            let a = self.args(f, args)?;
                            self.set_item(&x, &a, v, set)
                        }
                        Where::Host => {
                            let a = self.args(f, args)?;
                            let h = self.host.clone().ok_or(Fault { number: 51, text: String::new() })?;
                            // The thing that the name gives takes the value.
                            let o = h.get(self, n, &a)?;
                            self.set_item(&o, &Args::default(), v, set)
                        }
                        Where::Proc(u, _) => {
                            let u = u as usize;
                            let a = self.args(f, args)?;
                            let me = self.me_for(f, u)?;
                            if self.find(u, n, &[ProcKind::Let, ProcKind::Set]).is_some() {
                                return self.property(u, me, n, a, v, set);
                            }
                            let l = a.items.into_iter().map(|value| Passed { value, ..Default::default() }).collect();
                            let i = self.find(u, n, &[ProcKind::Function, ProcKind::Get]).ok_or(Fault { number: 450, text: error_text(450).into() })?;
                            let x = self.run(u, i, me, l)?;
                            self.set_item(&x, &Args::default(), v, set)
                        }
                        _ => {
                            let o = self.eval(f, to)?;
                            self.set_item(&o, &Args::default(), v, set)
                        }
                    }
                }
                Expr::Member(o, n) => {
                    if let Some(u) = self.unit_before(f, o)? {
                        if let Some(i) = self.units[u].vars.iter().position(|v| v.name == *n) {
                            let x = match self.me_for(f, u)? {
                                Some(m) => m.slots[i].borrow().clone(),
                                None => self.globals[u][i].borrow().clone(),
                            };
                            let a = self.args(f, args)?;
                            return self.set_item(&x, &a, v, set);
                        }
                    }
                    let o = self.eval(f, o)?;
                    let a = self.args(f, args)?;
                    if let Value::Fields(r) = &o {
                        let x = {
                            let k = field(r, n)?;
                            r.borrow().values[k].clone()
                        };
                        return self.set_item(&x, &a, v, set);
                    }
                    self.set_member(&o, n, &a, v, set)
                }
                e => {
                    let x = self.eval(f, e)?;
                    let a = self.args(f, args)?;
                    self.set_item(&x, &a, v, set)
                }
            },
            Expr::Member(o, n) => {
                if let Some(u) = self.unit_before(f, o)? {
                    let me = self.me_for(f, u)?;
                    if self.find(u, n, &[ProcKind::Let, ProcKind::Set]).is_some() {
                        return self.property(u, me, n, Args::default(), v, set);
                    }
                    if let Some(i) = self.units[u].vars.iter().position(|v| v.name == *n) {
                        let s = match me {
                            Some(m) => m.slots[i].clone(),
                            None => self.globals[u][i].clone(),
                        };
                        let var = self.units[u].clone();
                        let v = self.kept(&var.vars[i], v, set)?;
                        *s.borrow_mut() = v;
                        return Ok(());
                    }
                }
                let o = self.eval(f, o)?;
                self.set_member(&o, n, &Args::default(), v, set)
            }
            Expr::Key(o, n) => {
                let o = self.eval(f, o)?;
                self.set_member(&o, "", &Args::of(vec![Value::text(&**n)]), v, set)
            }
            Expr::Group(e) => self.assign(f, e, v, set),
            e => {
                let o = self.eval(f, e)?;
                self.set_item(&o, &Args::default(), v, set)
            }
        }
    }

    /// The module that stands before a dot.
    fn unit_before(&mut self, f: &mut Frame, o: &Expr) -> Res<Option<usize>> {
        let Expr::Name(n, at) = o else { return Ok(None) };
        Ok(match self.found(f, n, at)? {
            Where::Unit(u) => Some(u as usize),
            Where::Me => Some(f.unit),
            _ => None,
        })
    }

    /// What a Let takes from an object: the value that it stands for, or the object itself when it has none.
    fn let_value(&mut self, v: Value) -> Res<Value> {
        match v {
            Value::Object(_) if value::vba() => self.plain(v.clone()).or_else(|e| if e.number == 438 { Ok(v) } else { Err(e) }),
            v => Ok(v),
        }
    }

    /// The value as the variable keeps it.
    fn kept(&mut self, var: &Var, v: Value, set: bool) -> Res<Value> {
        if set {
            return if matches!(var.ty, Type::Variant | Type::Object | Type::Named(_)) { Ok(v) } else { fault(13) };
        }
        if var.dims.is_some() {
            return match (&v, &var.ty) {
                (Value::Array(_), _) => {
                    let v = v.copied();
                    if let Value::Array(a) = &v {
                        a.borrow_mut().ty = var.ty.clone();
                    }
                    Ok(v)
                }
                (Value::Text(t), Type::Byte) => Ok(Value::array(Array::list(Type::Byte, 0, t.encode_utf16().flat_map(u16::to_le_bytes).map(Value::Byte).collect()))),
                _ if !value::vba() => Ok(v),
                _ => fault(13),
            };
        }
        let v = if matches!(var.ty, Type::Object | Type::Named(_)) { v } else { self.let_value(v)? };
        Ok(self.fitting(v, &var.ty)?.copied())
    }

    fn store(&mut self, f: &mut Frame, w: Where, v: Value, set: bool) -> Res<()> {
        // The common case: a variable without a type, or a number of the same kind.
        let s = self.slot(f, w)?;
        let Some(var) = self.var_of(f, w) else {
            let v = if set { v } else { self.let_value(v)?.copied() };
            *s.borrow_mut() = v;
            return Ok(());
        };
        if var.constant.is_some() {
            return fault_with(450, "A constant cannot change");
        }
        if !set && var.dims.is_none() {
            match (&var.ty, &v) {
                (Type::Long, Value::Int(n)) => {
                    *s.borrow_mut() = Value::Long(i32::from(*n));
                    return Ok(());
                }
                (Type::Long, Value::Long(_)) | (Type::Int, Value::Int(_)) | (Type::Double, Value::Double(_)) | (Type::Text, Value::Text(_)) | (Type::Bool, Value::Bool(_)) => {
                    *s.borrow_mut() = v;
                    return Ok(());
                }
                _ => {}
            }
        }
        let object = matches!(var.ty, Type::Object | Type::Named(_));
        if !set && object && value::vba() && !matches!(v, Value::Fields(_)) {
            // "r = 5" with an object in r: the object takes the value.
            let now = self.read(f, w)?;
            if now.is_object() {
                return self.set_member(&now, "", &Args::default(), v, false);
            }
        }
        let var = self.var_of(f, w).cloned();
        let Some(var) = var else { return fault(51) };
        let v = self.kept(&var, v, set)?;
        if var.events {
            listen(&s.borrow(), &v, f.me.as_ref(), f.unit, &var.name);
        }
        // The old value can be the last holder of an object whose end runs a procedure, so it goes when the place is free again.
        let old = std::mem::replace(&mut *s.borrow_mut(), v);
        drop(old);
        Ok(())
    }

    /// Gives a value to an item of an array or a list.
    fn set_item(&mut self, x: &Value, a: &Args, v: Value, set: bool) -> Res<()> {
        match x {
            Value::Array(r) => {
                let mut flat = Args::default();
                for i in &a.items {
                    flat.items.push(self.plain(i.clone())?);
                }
                let k = index(r, &flat)?;
                let ty = r.borrow().ty.clone();
                let v = if set { v } else { self.let_value(v)? };
                let v = self.fitting(v, &ty)?.copied();
                let old = std::mem::replace(&mut r.borrow_mut().items[k], v);
                drop(old);
                Ok(())
            }
            Value::Object(_) => self.set_member(x, "", a, v, set),
            Value::Nothing => fault(91),
            _ => fault(13),
        }
    }

    fn property(&mut self, unit: usize, me: Option<Rc<Instance>>, n: &str, a: Args, v: Value, set: bool) -> Res<()> {
        let first = if set { [ProcKind::Set] } else { [ProcKind::Let] };
        let p = self.find(unit, n, &first).or_else(|| self.find(unit, n, &[ProcKind::Let, ProcKind::Set]));
        let Some(p) = p else {
            // The value goes to the object that the property gives.
            if let Some(g) = self.find(unit, n, &[ProcKind::Get, ProcKind::Function]) {
                let x = self.run(unit, g, me, a.items.into_iter().map(|value| Passed { value, ..Default::default() }).collect())?;
                if matches!(x, Value::Object(_)) && !set {
                    return self.set_member(&x, "", &Args::default(), v, false);
                }
            }
            // LibreOffice lets a value for a function outside it go nowhere.
            if !value::vba() {
                return Ok(());
            }
            return fault_with(451, "The property cannot take a value");
        };
        let v = if set { v } else { self.let_value(v)? };
        let mut l: Vec<Passed> = a.items.into_iter().map(|value| Passed { value, ..Default::default() }).collect();
        let want = self.units[unit].procs[p].params.len();
        // Values that were left out stand before the new value.
        while l.len() + 1 < want {
            l.push(Passed { value: Value::Missing, ..Default::default() });
        }
        l.push(Passed { value: v, ..Default::default() });
        self.run(unit, p, me, l)?;
        Ok(())
    }

    /// Gives a value to a member of an object.
    pub fn set_member(&mut self, o: &Value, n: &str, a: &Args, v: Value, set: bool) -> Res<()> {
        match o {
            Value::Object(Obj::Class(i)) => {
                let name: Rc<str> = if n.is_empty() { self.units[i.unit].default.clone().ok_or(Fault { number: 438, text: error_text(438).into() })? } else { n.into() };
                if let Some(k) = self.units[i.unit].vars.iter().position(|v| v.name == name) {
                    if !a.is_empty() {
                        let x = i.slots[k].borrow().clone();
                        return self.set_item(&x, a, v, set);
                    }
                    let unit = self.units[i.unit].clone();
                    let v = self.kept(&unit.vars[k], v, set)?;
                    if unit.vars[k].events {
                        listen(&i.slots[k].borrow(), &v, Some(i), i.unit, &name);
                    }
                    let old = std::mem::replace(&mut *i.slots[k].borrow_mut(), v);
                    drop(old);
                    return Ok(());
                }
                if self.find(i.unit, &name, &[ProcKind::Let, ProcKind::Set, ProcKind::Get]).is_none() {
                    let form = i.form.borrow().clone();
                    let Some(f) = form else { return fault(438) };
                    return super::forms::set(self, i, &f, &name, a, v);
                }
                self.property(i.unit, Some(i.clone()), &name, a.clone(), v, set)
            }
            Value::Object(Obj::Map(l)) => {
                let v = if set { v } else { self.let_value(v)? };
                Dictionary::set(l, self, n, a, v)
            }
            Value::Object(Obj::Err) => {
                let v = self.plain(v)?;
                match n {
                    "" | "number" => self.err.number = v.to_i32()?,
                    "description" => self.err.text = v.to_text()?.to_string(),
                    "source" => self.err.source = v.to_text()?.to_string(),
                    _ => return fault(438),
                }
                Ok(())
            }
            Value::Object(Obj::Thing(t)) => {
                let v = if set { v } else { self.let_value(v)? };
                t.clone().set(self, n, a, v)
            }
            Value::Fields(r) => {
                let k = field(r, n)?;
                let p = Place::Field(r.clone(), k);
                let v = if set { v } else { self.let_value(v)? };
                self.put(&p, v)
            }
            Value::Object(_) => fault(438),
            Value::Nothing => fault(91),
            _ => fault(424),
        }
    }
}

/// A variable "WithEvents" gets another object: it hears that one from now on.
fn listen(old: &Value, new: &Value, me: Option<&Rc<Instance>>, unit: usize, name: &Rc<str>) {
    match old {
        Value::Object(Obj::Class(i)) => i.no_longer(name, unit),
        Value::Object(Obj::Thing(t)) => super::forms::listen(t, false, None, unit, name),
        _ => {}
    }
    match new {
        Value::Object(Obj::Class(i)) => i.listen(me.cloned(), unit, name.clone()),
        Value::Object(Obj::Thing(t)) => super::forms::listen(t, true, me.cloned(), unit, name),
        _ => {}
    }
}

pub(super) fn no_files<T>(what: &str) -> Res<T> {
    fault_with(70, format!("\"{what}\" is not allowed: macros in Voffice cannot use files or other programs"))
}

fn is_true(v: &Value) -> bool {
    matches!(v, Value::Bool(true))
}

fn index(a: &ArrayRef, i: &Args) -> Res<usize> {
    let a = a.borrow();
    match i.items.as_slice() {
        [x] => a.at(&[x.to_i32()?]),
        [x, y] => a.at(&[x.to_i32()?, y.to_i32()?]),
        l => a.at(&l.iter().map(Value::to_i32).collect::<Res<Vec<_>>>()?),
    }
}

fn field(r: &Rc<RefCell<Fields>>, n: &str) -> Res<usize> {
    r.borrow().kind.fields.iter().position(|f| &*f.name == n).ok_or_else(|| Fault { number: 438, text: error_text(438).into() })
}

/// The type of a plain value.
fn kind_of(v: &Value) -> Option<Type> {
    Some(match v {
        Value::Bool(_) => Type::Bool,
        Value::Byte(_) => Type::Byte,
        Value::Int(_) => Type::Int,
        Value::Long(_) => Type::Long,
        Value::LongLong(_) => Type::LongLong,
        Value::Single(_) => Type::Single,
        Value::Double(_) => Type::Double,
        Value::Currency(_) => Type::Currency,
        Value::Date(_) => Type::Date,
        Value::Text(_) => Type::Text,
        _ => return None,
    })
}

fn fits(v: &Value, ty: &Type) -> bool {
    match ty {
        Type::Object | Type::Named(_) => v.is_object() || matches!(v, Value::Fields(_)),
        t => kind_of(v).as_ref() == Some(t),
    }
}
