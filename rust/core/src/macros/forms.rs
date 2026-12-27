//! Dialogs while a macro runs: what they show, what the person does in them, and the forms and controls of Visual Basic.
//!
//! A dialog lives here. The app gets a copy when it opens and then only what changed, so that a macro cannot undo the letters that
//! the person types in the meantime.

use super::calc::{long, MM};
use super::dialog::{Act, Change, Control, Dialog, Event, Given, Kind};
use super::excel::fail;
use super::objects::Instance;
use super::run::{Args, Machine, Obj, Thing};
use super::syntax::{low, Type};
use super::value::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

/// A dialog of a macro that runs.
#[derive(Debug)]
pub(super) struct Form {
    pub id: u32,
    pub dialog: RefCell<Dialog>,
    /// What the app knows of it; None: it does not show.
    sent: RefCell<Option<Dialog>>,
    focus: Cell<Option<usize>>,
    /// The macro let it go.
    pub gone: Cell<bool>,
    /// Settings without an effect here, for a macro that reads what it wrote.
    pub kept: RefCell<HashMap<(Option<usize>, String), Value>>,
    /// Fields that changed since the person came to them.
    fresh: RefCell<Vec<usize>>,
    /// Variables "WithEvents" that hold a control.
    listeners: RefCell<Vec<Listener>>,
}

#[derive(Debug)]
struct Listener {
    control: usize,
    owner: Option<Weak<Instance>>,
    unit: usize,
    var: Rc<str>,
}

/// Who gets what the person does in a dialog.
pub(super) trait Hears {
    fn hear(&self, m: &mut Machine, e: &Event) -> Res<()>;
    fn form(&self) -> Rc<Form>;
}

impl Form {
    pub fn new(m: &mut Machine, dialog: Dialog) -> Rc<Form> {
        m.last_form += 1;
        Rc::new(Form {
            id: m.last_form,
            dialog: RefCell::new(dialog),
            sent: RefCell::default(),
            focus: Cell::default(),
            gone: Cell::default(),
            kept: RefCell::default(),
            fresh: RefCell::default(),
            listeners: RefCell::default(),
        })
    }

    pub fn shows(&self) -> bool {
        self.sent.borrow().is_some()
    }

    pub fn open(&self, m: &mut Machine) -> Res<()> {
        if self.shows() {
            return Ok(());
        }
        let d = self.dialog.borrow().clone();
        if !m.screen.dialog_open(self.id, &d) {
            return fail("Dialogs of macros cannot show here");
        }
        *self.sent.borrow_mut() = Some(d);
        if self.focus.get().is_some() {
            self.tell(m);
        }
        Ok(())
    }

    pub fn close(&self, m: &mut Machine) {
        if self.sent.borrow_mut().take().is_some() {
            m.screen.dialog_close(self.id);
        }
    }

    /// Tells the app what the macro changed.
    pub fn tell(&self, m: &mut Machine) {
        let mut sent = self.sent.borrow_mut();
        let Some(old) = sent.as_mut() else { return };
        let d = self.dialog.borrow();
        let focus = self.focus.take();
        let controls: Vec<(usize, Control)> = d.controls.iter().enumerate().filter(|(i, c)| old.controls.get(*i) != Some(*c)).map(|(i, c)| (i, c.clone())).collect();
        let frame = (&old.title, old.w, old.h, old.page, old.fill) != (&d.title, d.w, d.h, d.page, d.fill);
        if controls.is_empty() && !frame && focus.is_none() {
            return;
        }
        let of = Dialog { controls: Vec::new(), ..d.clone() };
        m.screen.dialog_change(self.id, &Change { dialog: of, controls, focus });
        *old = d.clone();
    }

    /// Takes what the person did into the dialog. False: that control does not change.
    fn take(&self, e: &Event) -> bool {
        let Some(i) = e.control else { return false };
        let mut d = self.dialog.borrow_mut();
        let mut sent = self.sent.borrow_mut();
        for d in [Some(&mut *d), sent.as_mut()].into_iter().flatten() {
            let Some(c) = d.controls.get_mut(i) else { return false };
            if !c.enabled || c.locked && e.given.is_some() {
                return false;
            }
            match &e.given {
                Some(Given::Text(t)) => {
                    c.value = t.clone();
                    c.picked = c.items.iter().position(|r| r.first() == Some(t)).into_iter().collect();
                }
                Some(Given::On(on)) => {
                    c.on = *on;
                    if c.kind == Kind::Radio && *on == Some(true) {
                        alone(d, i);
                    }
                }
                Some(Given::Picked(l)) => {
                    c.picked = l.iter().copied().filter(|k| *k < c.items.len()).collect();
                    if c.kind == Kind::Combo {
                        c.value = c.picked.first().and_then(|k| c.items[*k].first()).cloned().unwrap_or_default();
                    }
                }
                Some(Given::Number(n)) => c.now = *n,
                None => {}
            }
        }
        true
    }

    pub fn focus(&self, i: usize) {
        self.focus.set(Some(i));
    }

    pub fn change<T>(&self, i: usize, f: impl FnOnce(&mut Control) -> T) -> Res<T> {
        self.dialog.borrow_mut().controls.get_mut(i).map(f).ok_or(Fault { number: 91, text: error_text(91).into() })
    }

    pub fn read<T>(&self, i: usize, f: impl FnOnce(&Control) -> T) -> Res<T> {
        self.dialog.borrow().controls.get(i).map(f).ok_or(Fault { number: 91, text: error_text(91).into() })
    }

    fn listen(&self, control: usize, owner: Option<Rc<Instance>>, unit: usize, var: Rc<str>) {
        self.listeners.borrow_mut().push(Listener { control, owner: owner.as_ref().map(Rc::downgrade), unit, var });
    }

    fn no_longer(&self, control: usize, unit: usize, var: &str) {
        self.listeners.borrow_mut().retain(|l| l.control != control || l.unit != unit || &*l.var != var);
    }
}

/// Only one radio button of a group is on.
pub(super) fn alone(d: &mut Dialog, i: usize) {
    let (group, parent) = (d.controls[i].group.clone(), d.controls[i].parent);
    for (k, c) in d.controls.iter_mut().enumerate() {
        if k != i && c.kind == Kind::Radio && c.group == group && c.parent == parent {
            c.on = Some(false);
        }
    }
}

/// Lets the person work in a dialog until `over` says that it is enough.
pub(super) fn work(m: &mut Machine, over: impl Fn() -> bool) -> Res<()> {
    while !over() {
        next(m, true)?;
    }
    Ok(())
}

/// Takes one thing that the person did. False: there was none.
fn next(m: &mut Machine, wait: bool) -> Res<bool> {
    let l: Vec<Rc<Form>> = m.open_forms.iter().map(|h| h.form()).collect();
    l.iter().for_each(|f| f.tell(m));
    let start = std::time::Instant::now();
    let e = m.screen.dialog_event(wait);
    m.waited += start.elapsed();
    let Some(e) = e else { return if wait { m.stopped() } else { Ok(false) } };
    let Some(h) = m.open_forms.iter().find(|h| h.form().id == e.dialog).cloned() else { return Ok(true) };
    let act = e.act;
    if !matches!(act, Act::Close | Act::Enter | Act::Leave) && !h.form().take(&e) {
        return Ok(true);
    }
    h.hear(m, &e)?;
    Ok(true)
}

/// What came in while the macro worked on (`DoEvents`), and the new look of open dialogs.
pub(super) fn events(m: &mut Machine) -> Res<()> {
    while !m.open_forms.is_empty() && next(m, false)? {}
    Ok(())
}

/// Dialogs that the macro left open stay until the person closes them.
pub(super) fn rest(m: &mut Machine) -> Res<()> {
    while !m.open_forms.is_empty() {
        next(m, true)?;
    }
    Ok(())
}

pub(super) fn shut(m: &mut Machine, id: u32) {
    let f = m.open_forms.iter().find(|h| h.form().id == id).map(|h| h.form());
    m.open_forms.retain(|h| h.form().id != id);
    if let Some(f) = f {
        f.close(m);
    }
}

// -------------------------------------------------------------------- forms of Visual Basic

struct UserForm(Rc<Instance>, Rc<Form>);

/// "Cancel" and "KeyAscii" of the events: a value that the procedure can change, although its parameter is ByVal.
#[derive(Debug)]
struct Back(RefCell<Value>);

impl Thing for Back {
    fn type_name(&self) -> String {
        "ReturnInteger".into()
    }
    fn get(&self, _m: &mut Machine, n: &str, _a: &Args) -> Res<Value> {
        if matches!(n, "" | "value") { Ok(self.0.borrow().clone()) } else { fault(438) }
    }
    fn set(&self, _m: &mut Machine, n: &str, _a: &Args, v: Value) -> Res<()> {
        if !matches!(n, "" | "value") {
            return fault(438);
        }
        *self.0.borrow_mut() = v;
        Ok(())
    }
    fn each(&self, _m: &mut Machine) -> Res<Vec<Value>> {
        fault(438)
    }
    fn identity(&self) -> String {
        format!("back{:p}", self)
    }
    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Calls the procedures of an event: those of the form and those of variables that hold the control.
fn fire(m: &mut Machine, i: &Rc<Instance>, f: &Rc<Form>, control: Option<usize>, event: &str, args: &[Value]) -> Res<()> {
    let name = match control {
        Some(c) => f.read(c, |c| low(&c.name))?,
        None => "userform".into(),
    };
    m.of_instance(i.unit, Some(i.clone()), &format!("{name}_{event}"), args)?;
    let Some(c) = control else { return Ok(()) };
    let l: Vec<(Option<Rc<Instance>>, usize, String)> = {
        let l = f.listeners.borrow();
        let of = |l: &Listener| match &l.owner {
            None => Some((None, l.unit, format!("{}_{event}", l.var))),
            Some(o) => Some((Some(o.upgrade()?), l.unit, format!("{}_{event}", l.var))),
        };
        l.iter().filter(|l| l.control == c).filter_map(of).collect()
    };
    for (owner, unit, name) in l {
        m.of_instance(unit, owner, &name, args)?;
    }
    Ok(())
}

/// An event that the procedure can refuse.
fn asks(m: &mut Machine, i: &Rc<Instance>, f: &Rc<Form>, control: usize, event: &str) -> Res<bool> {
    let back = Rc::new(Back(RefCell::new(Value::Bool(false))));
    fire(m, i, f, Some(control), event, &[Value::Object(Obj::Thing(back.clone()))])?;
    let v = back.0.borrow().to_bool();
    v
}

impl Hears for UserForm {
    fn form(&self) -> Rc<Form> {
        self.1.clone()
    }

    fn hear(&self, m: &mut Machine, e: &Event) -> Res<()> {
        let (i, f) = (&self.0, &self.1);
        let Some(c) = e.control else {
            if e.act == Act::Close {
                unload(m, i, 0)?;
            }
            return Ok(());
        };
        let Ok((kind, now)) = f.read(c, |c| (c.kind, c.value.clone())) else { return Ok(()) };
        match e.act {
            Act::Click => fire(m, i, f, Some(c), "click", &[]),
            Act::Double => asks(m, i, f, c, "dblclick").map(|_| ()),
            Act::Enter => {
                f.fresh.borrow_mut().retain(|x| *x != c);
                fire(m, i, f, Some(c), "enter", &[])
            }
            Act::Leave => {
                if f.fresh.borrow().contains(&c) {
                    if asks(m, i, f, c, "beforeupdate")? {
                        f.focus(c);
                        return Ok(());
                    }
                    f.fresh.borrow_mut().retain(|x| *x != c);
                    bound(m, f, c)?;
                    fire(m, i, f, Some(c), "afterupdate", &[])?;
                }
                if asks(m, i, f, c, "exit")? {
                    f.focus(c);
                }
                Ok(())
            }
            Act::Change => {
                if matches!(kind, Kind::Text | Kind::Combo) {
                    f.fresh.borrow_mut().push(c);
                    if let Some(k) = e.typed {
                        // The procedure can take the letter away.
                        let key = Rc::new(Back(RefCell::new(long(k as u32))));
                        fire(m, i, f, Some(c), "keypress", &[Value::Object(Obj::Thing(key.clone()))])?;
                        let to = key.0.borrow().to_i32()?;
                        if to != k as i32 {
                            let new = u32::try_from(to).ok().filter(|t| *t != 0).and_then(char::from_u32).map(String::from).unwrap_or_default();
                            let old = e.before.clone().unwrap_or_default();
                            let at = old.chars().zip(now.chars()).take_while(|(a, b)| a == b).count();
                            let text = old.chars().take(at).chain(new.chars()).chain(old.chars().skip(at)).collect::<String>();
                            let same = text == old;
                            f.change(c, |c| c.value = text)?;
                            if same {
                                return Ok(());
                            }
                        }
                    }
                } else {
                    bound(m, f, c)?;
                }
                changed(m, i, f, c, e.act)
            }
            Act::Up | Act::Down => {
                let up = e.act == Act::Up;
                f.change(c, |c| c.now = (c.now + if up == (c.min <= c.max) { c.step } else { -c.step }).clamp(c.min.min(c.max), c.min.max(c.max)))?;
                changed(m, i, f, c, e.act)?;
                fire(m, i, f, Some(c), if up { "spinup" } else { "spindown" }, &[])
            }
            Act::Close => Ok(()),
        }
    }
}

/// The events after a new value.
fn changed(m: &mut Machine, i: &Rc<Instance>, f: &Rc<Form>, c: usize, act: Act) -> Res<()> {
    let (kind, picked) = f.read(c, |c| (c.kind, !c.picked.is_empty()))?;
    fire(m, i, f, Some(c), "change", &[])?;
    match kind {
        Kind::Check | Kind::Toggle | Kind::Radio => fire(m, i, f, Some(c), "click", &[]),
        Kind::List | Kind::Combo if picked && act == Act::Change => fire(m, i, f, Some(c), "click", &[]),
        _ => Ok(()),
    }
}

/// A control can stand for a cell ("ControlSource").
fn bound(m: &mut Machine, f: &Rc<Form>, c: usize) -> Res<()> {
    let (cell, v) = f.read(c, |c| (c.cell.clone(), value_of(c)))?;
    if cell.is_empty() {
        return Ok(());
    }
    let Some(h) = m.host.clone() else { return Ok(()) };
    let r = h.square(m, &cell)?;
    m.set_member(&r, "value", &Args::default(), v, false)
}

/// Makes the form of a new object of a form module, before its first procedure runs.
pub(super) fn attach(m: &mut Machine, i: &Rc<Instance>, d: &Dialog) -> Res<()> {
    let f = Form::new(m, d.clone());
    *i.form.borrow_mut() = Some(f.clone());
    for c in 0..d.controls.len() {
        let (rows, cell) = (d.controls[c].rows.clone(), d.controls[c].cell.clone());
        if !rows.is_empty() {
            rows_from(m, &f, c, &rows)?;
        }
        if let (false, Some(h)) = (cell.is_empty(), m.host.clone()) {
            let r = h.square(m, &cell)?;
            let v = m.member(&r, "value", &Args::default())?;
            put_value(m, &f, c, v)?;
        }
    }
    Ok(())
}

/// Takes a form away. `why`: 0 the person closed it, 1 the macro did.
fn unload(m: &mut Machine, i: &Rc<Instance>, why: i32) -> Res<()> {
    let Some(f) = i.form.borrow().clone().filter(|f| !f.gone.get()) else { return Ok(()) };
    let cancel = m.of_instance(i.unit, Some(i.clone()), "userform_queryclose", &[Value::Int(0), Value::Int(why as i16)])?;
    if cancel.is_some_and(|l| l.first().is_some_and(|v| v.to_bool().unwrap_or(false))) {
        return Ok(());
    }
    f.gone.set(true);
    shut(m, f.id);
    m.forget_ready(i);
    m.of_instance(i.unit, Some(i.clone()), "userform_terminate", &[])?;
    Ok(())
}

/// `Load` and `Unload`.
pub(super) fn load(m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
    match a.need(0, "object")? {
        Value::Object(Obj::Class(i)) if i.form.borrow().is_some() => {
            if n == "unload" {
                unload(m, i, 1)?;
            }
            Ok(Value::Empty)
        }
        _ => fault_with(361, "Only a dialog can load or unload"),
    }
}

fn points(v: i32) -> Value {
    Value::Double((f64::from(v) / MM * 100.0).round() / 100.0)
}

fn metric(v: &Value) -> Res<i32> {
    Ok((v.to_f64()? * MM).round().clamp(-1e6, 1e6) as i32)
}

fn color(c: Option<u32>, or: i32) -> Value {
    Value::Long(c.map_or(or, |c| ((c & 0xFF) << 16 | c & 0xFF00 | c >> 16) as i32))
}

fn rgb(v: &Value) -> Res<Option<u32>> {
    let n = v.to_i64()?;
    Ok((0..=0xFF_FFFF).contains(&n).then_some((n as u32 & 0xFF) << 16 | n as u32 & 0xFF00 | n as u32 >> 16))
}

/// What only says how a control looks or feels in Windows.
const QUIET: &[&str] = &[
    "autosize", "backstyle", "borderstyle", "bordercolor", "specialeffect", "mousepointer", "mouseicon", "picture", "picturealignment", "picturesizemode", "pictureposition", "picturetiling", "wordwrap", "scrollbars",
    "enterkeybehavior", "tabkeybehavior", "autotab", "hideselection", "takefocusonclick", "accelerator", "imemode", "columnheads", "liststyle", "listwidth", "listrows", "showdropbuttonwhen", "dropbuttonstyle",
    "matchentry", "matchrequired", "matchfound", "dragbehavior", "selectionmargin", "integralheight", "alignment", "columnwidths", "boundcolumn", "textcolumn", "topindex", "delay", "proportionalthumb", "helpcontextid",
    "whatsthishelp", "whatsthisbutton", "startupposition", "zoom", "drawbuffer", "cycle", "keepscrollbarsvisible", "scrollheight", "scrollwidth", "scrolltop", "scrollleft", "righttoleft", "showmodal", "style", "fontbold2",
    "tabstop", "tabindex", "sellength", "selstart", "seltext", "curline", "curx", "layouteffect", "transitioneffect", "transitionperiod", "tabfixedheight", "tabfixedwidth", "taborientation", "multirow",
];

const FORM: &[&str] = &["show", "hide", "caption", "controls", "repaint", "width", "height", "insidewidth", "insideheight", "left", "top", "tag", "name", "backcolor", "forecolor", "visible", "enabled", "activecontrol", "printform", "move", "setdefaulttaborder", "font"];

/// Whether a name in the module of a form is a control or a member of the form.
pub(super) fn knows(d: &Dialog, n: &str) -> bool {
    FORM.contains(&n) || QUIET.contains(&n) || d.find(n).is_some()
}

/// A member of a form.
pub(super) fn get(m: &mut Machine, i: &Rc<Instance>, f: &Rc<Form>, n: &str, a: &Args) -> Res<Value> {
    if let Some(c) = f.dialog.borrow().find(n) {
        let v = Value::Object(Obj::Thing(Rc::new(Ctl { of: i.clone(), form: f.clone(), at: c })));
        return Ok(v).and_then(|v| if a.is_empty() { Ok(v) } else { m.item(&v, a) });
    }
    let d = |g: fn(&Dialog) -> Value| Ok(g(&f.dialog.borrow()));
    match n {
        "show" => {
            let modal = a.at(0, "modal").map_or(Ok(1), Value::to_i32)? != 0;
            if f.shows() {
                return fault_with(400, "The form is already displayed; it cannot be shown modally");
            }
            if f.gone.get() {
                return fault_with(91, "The dialog is unloaded");
            }
            f.open(m)?;
            m.open_forms.push(Rc::new(UserForm(i.clone(), f.clone())));
            fire(m, i, f, None, "activate", &[])?;
            if modal {
                let g = f.clone();
                work(m, move || !g.shows())?;
            }
            Ok(Value::Empty)
        }
        "hide" => {
            shut(m, f.id);
            Ok(Value::Empty)
        }
        "repaint" => {
            f.tell(m);
            Ok(Value::Empty)
        }
        "controls" => {
            let l = Value::Object(Obj::Thing(Rc::new(Controls { of: i.clone(), form: f.clone(), parent: None })));
            if a.is_empty() { Ok(l) } else { m.item(&l, a) }
        }
        "caption" => d(|d| Value::text(&*d.title)),
        "name" => d(|d| Value::text(&*d.name)),
        "width" | "insidewidth" => d(|d| points(d.w)),
        "height" | "insideheight" => d(|d| points(d.h)),
        "backcolor" => d(|d| color(d.fill, -2147483633)),
        "forecolor" => Ok(Value::Long(-2147483630)),
        "visible" => Ok(Value::Bool(f.shows())),
        "enabled" => Ok(Value::Bool(true)),
        "left" | "top" => Ok(f.kept.borrow().get(&(None, n.into())).cloned().unwrap_or(Value::Double(0.0))),
        "tag" => Ok(f.kept.borrow().get(&(None, n.into())).cloned().unwrap_or(Value::text(""))),
        "activecontrol" => Ok(Value::Nothing),
        "move" | "setdefaulttaborder" => Ok(Value::Empty),
        "printform" => super::run::no_files("PrintForm"),
        "font" => Ok(Value::Object(Obj::Thing(Rc::new(Font { form: f.clone(), at: None })))),
        _ if QUIET.contains(&n) => Ok(f.kept.borrow().get(&(None, n.into())).cloned().unwrap_or(Value::Long(0))),
        _ => fault(438),
    }
}

pub(super) fn set(m: &mut Machine, i: &Rc<Instance>, f: &Rc<Form>, n: &str, a: &Args, v: Value) -> Res<()> {
    let c = f.dialog.borrow().find(n);
    if let Some(at) = c {
        return Ctl { of: i.clone(), form: f.clone(), at }.set(m, "", a, v);
    }
    match n {
        "caption" => f.dialog.borrow_mut().title = v.to_text()?.to_string(),
        "width" => f.dialog.borrow_mut().w = metric(&v)?.max(500),
        "height" => f.dialog.borrow_mut().h = metric(&v)?.max(300),
        "backcolor" => f.dialog.borrow_mut().fill = rgb(&v)?,
        "left" | "top" | "tag" | "enabled" | "forecolor" => drop(f.kept.borrow_mut().insert((None, n.into()), v)),
        _ if QUIET.contains(&n) => drop(f.kept.borrow_mut().insert((None, n.into()), v)),
        _ => return fault(438),
    }
    Ok(())
}

/// A control of a form.
#[derive(Clone, Debug)]
struct Ctl {
    of: Rc<Instance>,
    form: Rc<Form>,
    at: usize,
}

/// A variable "WithEvents" got a control or lost it.
pub(super) fn listen(t: &Rc<dyn Thing>, on: bool, owner: Option<Rc<Instance>>, unit: usize, var: &Rc<str>) {
    if let Some(c) = t.any().downcast_ref::<Ctl>() {
        c.form.no_longer(c.at, unit, var);
        if on {
            c.form.listen(c.at, owner, unit, var.clone());
        }
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Label | Kind::Line => "Label",
        Kind::Text => "TextBox",
        Kind::Button => "CommandButton",
        Kind::Check => "CheckBox",
        Kind::Radio => "OptionButton",
        Kind::Toggle => "ToggleButton",
        Kind::List => "ListBox",
        Kind::Combo => "ComboBox",
        Kind::Frame => "Frame",
        Kind::Page => "Page",
        Kind::Tabs => "MultiPage",
        Kind::Picture => "Image",
        Kind::Spin => "SpinButton",
        Kind::Scroll => "ScrollBar",
        Kind::Progress => "ProgressBar",
    }
}

/// The value of a control: the member that counts when none is named.
fn value_of(c: &Control) -> Value {
    match c.kind {
        Kind::Label | Kind::Line | Kind::Frame | Kind::Page => Value::text(&*c.text),
        Kind::Button => Value::Bool(false),
        Kind::Check | Kind::Radio | Kind::Toggle => c.on.map_or(Value::Null, Value::Bool),
        Kind::Text | Kind::Combo | Kind::Picture => Value::text(&*c.value),
        Kind::List if c.many => Value::Null,
        Kind::List => c.picked.first().and_then(|i| c.items.get(*i)).and_then(|r| r.first()).map_or(Value::Null, |t| Value::text(&**t)),
        Kind::Tabs | Kind::Spin | Kind::Scroll | Kind::Progress => Value::Long(c.now),
    }
}

/// Gives a control a value. True: it is another one now.
fn put_value(_m: &mut Machine, f: &Rc<Form>, at: usize, v: Value) -> Res<bool> {
    let text = |v: &Value| Ok(if matches!(v, Value::Null | Value::Empty) { String::new() } else { v.to_text()?.to_string() });
    let old = f.read(at, Control::clone)?;
    let mut c = old.clone();
    match c.kind {
        Kind::Label | Kind::Line | Kind::Frame | Kind::Page => c.text = text(&v)?,
        Kind::Text | Kind::Picture => c.value = text(&v)?,
        Kind::Combo => {
            c.value = text(&v)?;
            c.picked = c.items.iter().position(|r| r.first() == Some(&c.value)).into_iter().collect();
        }
        Kind::List => {
            let t = text(&v)?;
            c.picked = c.items.iter().position(|r| r.first() == Some(&t)).into_iter().collect();
        }
        Kind::Check | Kind::Radio | Kind::Toggle => c.on = if matches!(v, Value::Null) { None } else { Some(v.to_bool()?) },
        Kind::Tabs | Kind::Progress => c.now = v.to_i32()?,
        Kind::Spin | Kind::Scroll => {
            let n = v.to_i32()?;
            if n < c.min.min(c.max) || n > c.min.max(c.max) {
                return fault_with(380, "The value is not between Min and Max");
            }
            c.now = n;
        }
        Kind::Button => return Ok(v.to_bool()?),
    }
    let new = c != old;
    let radio = c.kind == Kind::Radio && c.on == Some(true);
    f.change(at, |x| *x = c)?;
    if radio {
        alone(&mut f.dialog.borrow_mut(), at);
    }
    Ok(new)
}

/// A list of rows and columns from an array, a range or one value.
fn table(m: &mut Machine, v: Value) -> Res<Vec<Vec<String>>> {
    let v = if v.is_object() { m.member(&v, "value", &Args::default())? } else { v };
    let one = |v: &Value| Ok(if matches!(v, Value::Null | Value::Empty | Value::Error(_)) { String::new() } else { v.to_text()?.to_string() });
    let Value::Array(a) = v else { return Ok(vec![vec![one(&v)?]]) };
    let a = a.borrow();
    match a.dims.as_slice() {
        [(r0, r1), (c0, c1)] => (*r0..=*r1).map(|r| (*c0..=*c1).map(|c| one(&a.items[a.at(&[r, c])?])).collect()).collect(),
        _ => a.items.iter().map(|v| Ok(vec![one(v)?])).collect(),
    }
}

fn rows_from(m: &mut Machine, f: &Rc<Form>, at: usize, place: &str) -> Res<()> {
    let rows = match m.host.clone() {
        Some(h) if !place.is_empty() => {
            let r = h.square(m, place.trim_start_matches('='))?;
            table(m, r)?
        }
        _ => Vec::new(),
    };
    f.change(at, |c| {
        c.rows = place.into();
        c.items = rows;
        c.picked.clear();
    })
}

impl Ctl {
    fn name(&self) -> String {
        self.form.read(self.at, |c| c.name.clone()).unwrap_or_default()
    }

    /// A row that a macro names, from 0.
    fn row(&self, v: &Value) -> Res<usize> {
        let n = v.to_i64()?;
        let len = self.form.read(self.at, |c| c.items.len())?;
        usize::try_from(n).ok().filter(|n| *n < len).map_or_else(|| fault_with(381, "The list has no row with this number"), Ok)
    }

    fn after(&self, m: &mut Machine, new: bool) -> Res<()> {
        if new { changed(m, &self.of, &self.form, self.at, Act::Change) } else { Ok(()) }
    }

    fn cell(&self, r: usize, c: usize) -> Res<Value> {
        self.form.read(self.at, |x| x.items.get(r).and_then(|r| r.get(c)).map_or(Value::Null, |t| Value::text(&**t)))
    }

    fn pick(&self, m: &mut Machine, n: i64) -> Res<()> {
        let l: Vec<usize> = if n < 0 { Vec::new() } else { vec![self.row(&Value::of_whole(n))?] };
        let new = self.form.change(self.at, |c| {
            let new = c.picked != l;
            c.picked = l;
            if c.kind == Kind::Combo {
                c.value = c.picked.first().and_then(|k| c.items[*k].first()).cloned().unwrap_or_default();
            }
            new
        })?;
        self.after(m, new)
    }
}

impl Thing for Ctl {
    fn type_name(&self) -> String {
        self.form.read(self.at, |c| kind_name(c.kind)).unwrap_or("Control").into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let f = &self.form;
        let c = f.read(self.at, Control::clone)?;
        Ok(match n {
            "" if !a.is_empty() && matches!(c.kind, Kind::Tabs) => return self.get(m, "pages", a),
            "" | "value" => value_of(&c),
            "name" => Value::text(&*c.name),
            "caption" => Value::text(&*c.text),
            "text" => match c.kind {
                Kind::List => c.picked.first().and_then(|i| c.items.get(*i)?.first()).map_or(Value::text(""), |t| Value::text(&**t)),
                _ => Value::text(&*c.value),
            },
            "left" => points(c.x),
            "top" => points(c.y),
            "width" => points(c.w),
            "height" => points(c.h),
            "visible" => Value::Bool(c.visible),
            "enabled" => Value::Bool(c.enabled),
            "locked" => Value::Bool(c.locked),
            "tag" => Value::text(&*c.tag),
            "controltiptext" => Value::text(&*c.tip),
            "groupname" => Value::text(&*c.group),
            "triplestate" => Value::Bool(c.three),
            "multiline" => Value::Bool(c.lines),
            "maxlength" => long(c.limit as i64),
            "passwordchar" => Value::text(if c.password { "*" } else { "" }),
            "textlength" => long(c.value.encode_utf16().count() as i64),
            "linecount" => long(c.value.lines().count().max(1) as i64),
            "textalign" => Value::Long([1, 2, 3][usize::from(c.align.min(2))]),
            "default" => Value::Bool(c.default),
            "cancel" => Value::Bool(c.cancel),
            "backcolor" => color(c.fill, -2147483633),
            "forecolor" => color(c.ink, -2147483630),
            "min" => Value::Long(c.min),
            "max" => Value::Long(c.max),
            "smallchange" => Value::Long(c.step),
            "largechange" => Value::Long(c.big_step),
            "orientation" => Value::Long(i32::from(!c.upright)),
            "rowsource" => Value::text(&*c.rows),
            "controlsource" => Value::text(&*c.cell),
            "multiselect" => Value::Long(i32::from(c.many)),
            "columncount" => long(c.columns as i64),
            "listcount" => long(c.items.len() as i64),
            "listindex" => long(c.picked.first().map_or(-1, |i| *i as i64)),
            "selected" => {
                let r = self.row(&m.plain(a.need(0, "index")?.clone())?)?;
                Value::Bool(c.picked.contains(&r))
            }
            "list" | "column" => {
                let turned = n == "column";
                if a.is_empty() {
                    let cols = c.items.iter().map(Vec::len).max().unwrap_or(1).max(c.columns);
                    if c.items.is_empty() {
                        return Ok(Value::Null);
                    }
                    let (rows, cols) = (c.items.len() as i32 - 1, cols as i32 - 1);
                    let mut t = Array::new(Type::Variant, if turned { vec![(0, cols), (0, rows)] } else { vec![(0, rows), (0, cols)] }, || Value::Null)?;
                    for (r, row) in c.items.iter().enumerate() {
                        for (k, v) in row.iter().enumerate() {
                            let i = t.at(&if turned { [k as i32, r as i32] } else { [r as i32, k as i32] })?;
                            t.items[i] = Value::text(&**v);
                        }
                    }
                    return Ok(Value::array(t));
                }
                let first = m.plain(a.need(0, "index")?.clone())?;
                let second = a.at(1, "column").cloned().map(|v| m.plain(v)).transpose()?;
                if turned {
                    let r = match second {
                        Some(r) => self.row(&r)?,
                        None => match c.picked.first() {
                            Some(r) => *r,
                            None => return Ok(Value::Null),
                        },
                    };
                    return self.cell(r, first.to_i64()?.max(0) as usize);
                }
                let r = self.row(&first)?;
                return self.cell(r, second.map_or(Ok(0), |v| v.to_i64())?.max(0) as usize);
            }
            "additem" => {
                let v = match a.at(0, "item") {
                    Some(v) => m.plain(v.clone())?.to_text()?.to_string(),
                    None => String::new(),
                };
                let at = a.at(1, "index").map_or(Ok(c.items.len() as i64), Value::to_i64)?;
                let at = usize::try_from(at).ok().filter(|i| *i <= c.items.len()).ok_or(Fault { number: 5, text: error_text(5).into() })?;
                room(v.len() + 64)?;
                f.change(self.at, |c| {
                    let mut row = vec![String::new(); c.columns.clamp(1, 10)];
                    row[0] = v;
                    c.items.insert(at, row);
                    c.picked.iter_mut().filter(|p| **p >= at).for_each(|p| *p += 1);
                })?;
                Value::Empty
            }
            "removeitem" => {
                let r = self.row(&m.plain(a.need(0, "index")?.clone())?)?;
                f.change(self.at, |c| {
                    c.items.remove(r);
                    c.picked.retain(|p| *p != r);
                    c.picked.iter_mut().filter(|p| **p > r).for_each(|p| *p -= 1);
                })?;
                Value::Empty
            }
            "clear" => {
                f.change(self.at, |c| {
                    c.items.clear();
                    c.picked.clear();
                    if c.kind == Kind::Combo {
                        c.value.clear();
                    }
                })?;
                Value::Empty
            }
            "setfocus" => {
                f.focus(self.at);
                Value::Empty
            }
            "move" => {
                for (i, n) in ["left", "top", "width", "height"].iter().enumerate() {
                    if let Some(v) = a.at(i, n) {
                        self.set(m, n, &Args::default(), v.clone())?;
                    }
                }
                Value::Empty
            }
            "dropdown" | "zorder" | "copy" | "paste" | "cut" | "repaint" | "refresh" | "scroll" => Value::Empty,
            "font" => Value::Object(Obj::Thing(Rc::new(Font { form: f.clone(), at: Some(self.at) }))),
            "fontname" | "fontsize" | "fontbold" | "fontitalic" => return Font { form: f.clone(), at: Some(self.at) }.get(m, &n[4..], a),
            "object" => Value::Object(Obj::Thing(Rc::new(self.clone()))),
            "parent" => match c.parent {
                Some(at) => Value::Object(Obj::Thing(Rc::new(Ctl { at, ..self.clone() }))),
                None => Value::Object(Obj::Class(self.of.clone())),
            },
            "controls" | "pages" | "tabs" => {
                let l = Value::Object(Obj::Thing(Rc::new(Controls { of: self.of.clone(), form: f.clone(), parent: Some(self.at) })));
                return if a.is_empty() { Ok(l) } else { m.item(&l, a) };
            }
            "selecteditem" => {
                let d = f.dialog.borrow();
                let l = (0..d.controls.len()).filter(|i| d.controls[*i].parent == Some(self.at)).nth(c.now.max(0) as usize);
                l.map_or(Value::Nothing, |at| Value::Object(Obj::Thing(Rc::new(Ctl { at, ..self.clone() }))))
            }
            "index" => {
                let d = f.dialog.borrow();
                long((0..self.at).filter(|i| d.controls[*i].parent == c.parent && d.controls[*i].kind == c.kind).count() as i64)
            }
            _ if QUIET.contains(&n) => f.kept.borrow().get(&(Some(self.at), n.into())).cloned().unwrap_or(Value::Long(0)),
            _ => {
                // A page or a frame gives the controls on it by their names.
                let d = f.dialog.borrow();
                match d.find(n).filter(|i| d.controls[*i].parent == Some(self.at)) {
                    Some(at) => Value::Object(Obj::Thing(Rc::new(Ctl { at, ..self.clone() }))),
                    None => return fault(438),
                }
            }
        })
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let f = &self.form;
        let v = if n == "list" || n == "column" { v } else { m.plain(v)? };
        let text = |v: &Value| Ok::<_, Fault>(if matches!(v, Value::Null) { String::new() } else { v.to_text()?.to_string() });
        let kind = f.read(self.at, |c| c.kind)?;
        match n {
            "" | "value" | "text" => {
                let new = put_value(m, f, self.at, v)?;
                if kind == Kind::Button {
                    return if new { fire(m, &self.of, f, Some(self.at), "click", &[]) } else { Ok(()) };
                }
                return self.after(m, new && !matches!(kind, Kind::Label | Kind::Frame | Kind::Page));
            }
            "listindex" => return self.pick(m, v.to_i64()?),
            "selected" => {
                let r = self.row(&m.plain(a.need(0, "index")?.clone())?)?;
                let on = v.to_bool()?;
                let new = f.change(self.at, |c| {
                    let had = c.picked.contains(&r);
                    if !c.many {
                        c.picked.clear();
                    }
                    c.picked.retain(|p| *p != r);
                    if on {
                        c.picked.push(r);
                        c.picked.sort_unstable();
                    }
                    had != on
                })?;
                return self.after(m, new);
            }
            "list" | "column" => {
                if a.is_empty() {
                    let mut t = table(m, v)?;
                    if n == "column" {
                        let cols = t.iter().map(Vec::len).max().unwrap_or(0);
                        t = (0..cols).map(|c| t.iter().map(|r| r.get(c).cloned().unwrap_or_default()).collect()).collect();
                    }
                    return f.change(self.at, |c| {
                        c.items = t;
                        c.picked.clear();
                    });
                }
                let v = text(&m.plain(v)?)?;
                let first = m.plain(a.need(0, "index")?.clone())?;
                let second = a.at(1, "column").cloned().map(|v| m.plain(v)).transpose()?;
                let (r, k) = if n == "list" { (first, second.unwrap_or(Value::Long(0))) } else { (second.unwrap_or(Value::Long(f.read(self.at, |c| c.picked.first().map_or(-1, |p| *p as i32))?)), first) };
                let (r, k) = (self.row(&r)?, k.to_i64()?);
                if !(0..256).contains(&k) {
                    return fault(380);
                }
                let k = k as usize;
                return f.change(self.at, |c| {
                    let row = &mut c.items[r];
                    row.resize(row.len().max(k + 1), String::new());
                    row[k] = v;
                });
            }
            "rowsource" => {
                let t = text(&v)?;
                return rows_from(m, f, self.at, &t);
            }
            "forecolor" | "backcolor" => {
                let c = rgb(&v)?;
                return f.change(self.at, |x| if n == "forecolor" { x.ink = c } else { x.fill = c });
            }
            "fontname" | "fontsize" | "fontbold" | "fontitalic" => return Font { form: f.clone(), at: Some(self.at) }.set(m, &n[4..], a, v),
            _ => {}
        }
        if QUIET.contains(&n) {
            f.kept.borrow_mut().insert((Some(self.at), n.into()), v);
            return Ok(());
        }
        let mut c = f.read(self.at, Control::clone)?;
        match n {
            "caption" => c.text = text(&v)?,
            "name" => c.name = text(&v)?,
            "left" => c.x = metric(&v)?,
            "top" => c.y = metric(&v)?,
            "width" => c.w = metric(&v)?.max(0),
            "height" => c.h = metric(&v)?.max(0),
            "visible" => c.visible = v.to_bool()?,
            "enabled" => c.enabled = v.to_bool()?,
            "locked" => c.locked = v.to_bool()?,
            "tag" => c.tag = text(&v)?,
            "controltiptext" => c.tip = text(&v)?,
            "groupname" => c.group = text(&v)?,
            "triplestate" => c.three = v.to_bool()?,
            "multiline" => c.lines = v.to_bool()?,
            "maxlength" => c.limit = v.to_i64()?.max(0) as usize,
            "passwordchar" => c.password = !text(&v)?.is_empty(),
            "textalign" => {
                c.align = match v.to_i32()? {
                    2 => 1,
                    3 => 2,
                    _ => 0,
                }
            }
            "default" => c.default = v.to_bool()?,
            "cancel" => c.cancel = v.to_bool()?,
            "min" => c.min = v.to_i32()?,
            "max" => c.max = v.to_i32()?,
            "smallchange" => c.step = v.to_i32()?,
            "largechange" => c.big_step = v.to_i32()?,
            "orientation" => c.upright = v.to_i32()? == 0,
            "multiselect" => c.many = v.to_i32()? != 0,
            "columncount" => c.columns = v.to_i32()?.clamp(1, 256) as usize,
            "controlsource" => c.cell = text(&v)?,
            _ => return fault(438),
        }
        f.change(self.at, |x| *x = c)
    }

    fn each(&self, m: &mut Machine) -> Res<Vec<Value>> {
        Controls { of: self.of.clone(), form: self.form.clone(), parent: Some(self.at) }.each(m)
    }

    fn identity(&self) -> String {
        format!("form{}.{}", self.form.id, self.name())
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The letters of a control, or of the form.
#[derive(Debug)]
struct Font {
    form: Rc<Form>,
    at: Option<usize>,
}

impl Thing for Font {
    fn type_name(&self) -> String {
        "NewFont".into()
    }
    fn get(&self, _m: &mut Machine, n: &str, _a: &Args) -> Res<Value> {
        let c = self.at.map_or_else(|| Ok(Control::default()), |i| self.form.read(i, Control::clone))?;
        Ok(match n {
            "bold" => Value::Bool(c.bold),
            "italic" => Value::Bool(c.italic),
            "size" => Value::Currency(if c.size == 0 { 82_500 } else { i64::from(c.size) * 500 }),
            "" | "name" => self.form.kept.borrow().get(&(self.at, "font".into())).cloned().unwrap_or(Value::text("Tahoma")),
            "underline" | "strikethrough" => Value::Bool(false),
            _ => return fault(438),
        })
    }
    fn set(&self, _m: &mut Machine, n: &str, _a: &Args, v: Value) -> Res<()> {
        let Some(at) = self.at else { return Ok(()) };
        match n {
            "bold" => {
                let b = v.to_bool()?;
                self.form.change(at, |c| c.bold = b)
            }
            "italic" => {
                let b = v.to_bool()?;
                self.form.change(at, |c| c.italic = b)
            }
            "size" => {
                let s = (v.to_f64()?.clamp(1.0, 400.0) * 20.0) as u32;
                self.form.change(at, |c| c.size = s)
            }
            "" | "name" => {
                self.form.kept.borrow_mut().insert((self.at, "font".into()), v);
                Ok(())
            }
            "underline" | "strikethrough" | "weight" | "charset" => Ok(()),
            _ => fault(438),
        }
    }
    fn each(&self, _m: &mut Machine) -> Res<Vec<Value>> {
        fault(438)
    }
    fn identity(&self) -> String {
        format!("font{}.{:?}", self.form.id, self.at)
    }
    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The controls of a form, or of a frame on it.
#[derive(Debug)]
struct Controls {
    of: Rc<Instance>,
    form: Rc<Form>,
    parent: Option<usize>,
}

impl Controls {
    fn all(&self) -> Vec<usize> {
        let d = self.form.dialog.borrow();
        (0..d.controls.len()).filter(|i| !d.controls[*i].name.is_empty() && (self.parent.is_none() || d.controls[*i].parent == self.parent)).collect()
    }

    fn give(&self, at: usize) -> Value {
        Value::Object(Obj::Thing(Rc::new(Ctl { of: self.of.clone(), form: self.form.clone(), at })))
    }
}

impl Thing for Controls {
    fn type_name(&self) -> String {
        "Controls".into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        match n {
            "count" => Ok(long(self.all().len() as i64)),
            "" | "item" => {
                let k = m.plain(a.need(0, "index")?.clone())?;
                let at = match &k {
                    Value::Text(t) => self.form.dialog.borrow().find(t),
                    k => usize::try_from(k.to_i64()?).ok().and_then(|i| self.all().get(i).copied()),
                };
                at.map_or_else(|| fault_with(-2147024809, "Could not find the specified object."), |i| Ok(self.give(i)))
            }
            "add" => {
                let kind = m.plain(a.at(0, "progid").cloned().unwrap_or(Value::text("Forms.Page.1")))?.to_text()?;
                let kind = match kind.to_lowercase().split('.').nth(1) {
                    Some("label") => Kind::Label,
                    Some("textbox") => Kind::Text,
                    Some("commandbutton") => Kind::Button,
                    Some("checkbox") => Kind::Check,
                    Some("optionbutton") => Kind::Radio,
                    Some("togglebutton") => Kind::Toggle,
                    Some("listbox") => Kind::List,
                    Some("combobox") => Kind::Combo,
                    Some("frame") => Kind::Frame,
                    Some("image") => Kind::Picture,
                    Some("spinbutton") => Kind::Spin,
                    Some("scrollbar") => Kind::Scroll,
                    Some("multipage") => Kind::Tabs,
                    Some("page") => Kind::Page,
                    _ => return fault_with(-2147221005, "Invalid class string"),
                };
                let count = self.form.dialog.borrow().controls.len();
                if count >= 10_000 {
                    return fault(7);
                }
                let name = match a.at(1, "name") {
                    Some(v) => m.plain(v.clone())?.to_text()?.to_string(),
                    None => (1..).map(|i| format!("{}{i}", kind_name(kind))).find(|n| self.form.dialog.borrow().find(n).is_none()).unwrap_or_default(),
                };
                let mut c = Control::new(&name, kind);
                c.visible = a.at(2, "visible").map_or(Ok(true), Value::to_bool)?;
                c.parent = self.parent;
                c.typed = true;
                (c.w, c.h) = match kind {
                    Kind::Check | Kind::Radio | Kind::Toggle => (3810, 635),
                    Kind::Frame | Kind::Tabs => (7620, 5080),
                    _ => (2540, 635),
                };
                if matches!(kind, Kind::Label | Kind::Button | Kind::Check | Kind::Radio | Kind::Toggle | Kind::Frame) {
                    c.text = name;
                }
                c.order = count as i32;
                self.form.dialog.borrow_mut().controls.push(c);
                Ok(self.give(count))
            }
            "remove" => {
                let v = self.get(m, "item", a)?;
                if let Value::Object(Obj::Thing(t)) = &v {
                    if let Some(c) = t.any().downcast_ref::<Ctl>() {
                        // The place in the list stays, because others count from it.
                        return self.form.change(c.at, |c| (c.name, c.visible) = (String::new(), false)).map(|()| Value::Empty);
                    }
                }
                Ok(Value::Empty)
            }
            "clear" => {
                for i in self.all() {
                    self.form.change(i, |c| (c.name, c.visible) = (String::new(), false))?;
                }
                Ok(Value::Empty)
            }
            // "MultiPage1.Pages.Page1"
            _ => match self.form.dialog.borrow().find(n) {
                Some(i) => Ok(self.give(i)),
                None => fault(438),
            },
        }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let o = self.get(m, if n.is_empty() { "item" } else { n }, a)?;
        m.set_member(&o, "", &Args::default(), v, false)
    }

    fn each(&self, _m: &mut Machine) -> Res<Vec<Value>> {
        Ok(self.all().into_iter().map(|i| self.give(i)).collect())
    }

    fn identity(&self) -> String {
        format!("controls{}.{:?}", self.form.id, self.parent)
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}
