//! Dialogs for macros in LibreOffice Basic: `CreateUnoDialog(DialogLibraries.Standard.Dialog1)`, its controls and their models,
//! listeners, and dialogs that a macro makes from nothing.

use super::calc::{at, field_of, list, long, made, unknown, whole, words, yes};
use super::dialog::{Act, Control, Dialog, Event, Kind as Is, ACROSS, DOWN};
use super::excel::fail;
use super::forms::{alone, events, shut, work, Form, Hears};
use super::run::{Args, Machine, Obj, Thing};
use super::uno::ROOT;
use super::value::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The name of a control that a macro made and did not put in the dialog yet.
const NEW: &str = "\u{1}new";

/// Who wants an event: the control (None: the dialog), the method, and the start of the names of the procedures.
type Listener = (Option<usize>, String, String);

/// A dialog that a macro holds.
#[derive(Debug)]
struct Shell {
    form: Rc<Form>,
    over: Cell<bool>,
    /// What `execute` gives.
    result: Cell<i32>,
    listeners: RefCell<Vec<Listener>>,
}

#[derive(Clone, Debug)]
enum What {
    /// All libraries with dialogs, or those with the text of macros, which no macro can read.
    Libraries(bool),
    Library(String),
    /// A dialog in the file, by its place in the list.
    Plan(usize),
    /// What shows: the dialog or a control of it.
    View(Rc<Shell>, Option<usize>),
    /// The settings behind it.
    Model(Rc<Shell>, Option<usize>),
    /// A dialog without its model.
    Bare(Rc<RefCell<Option<Rc<Shell>>>>),
    Provider,
    Listener(String),
    /// What an event says: its control, and whether a choice is on.
    Said(Rc<Shell>, Option<usize>, i32),
    Quiet,
}

#[derive(Clone, Debug)]
struct Part(What);

fn give(w: What) -> Value {
    Value::Object(Obj::Thing(Rc::new(Part(w))))
}

/// The event of a press on a button in a document, for the macro that it starts.
pub(super) fn pressed(m: &mut Machine, name: &str, text: &str) -> Value {
    let button = Control { text: text.into(), ..Control::new(name, Is::Button) };
    let s = Shell::new(m, Dialog { controls: vec![button], ..Default::default() });
    give(What::Said(s, Some(0), 0))
}

/// The names of Basic that lead to dialogs. None: another name.
pub(super) fn name(m: &mut Machine, n: &str, a: &Args) -> Res<Option<Value>> {
    Ok(Some(match n {
        "dialoglibraries" | "globalscope" => give(What::Libraries(true)),
        "basiclibraries" => give(What::Libraries(false)),
        "createunodialog" => {
            let v = a.need(0, "")?;
            let plan = part(v).and_then(|p| if let What::Plan(i) = p.0 { m.library_dialogs.get(i).cloned() } else { None });
            let Some(d) = plan else { return fault_with(5, "CreateUnoDialog needs a dialog of a library") };
            give(What::View(Shell::new(m, d), None))
        }
        "createunolistener" => give(What::Listener(words(m, a, 0)?.to_lowercase())),
        _ => return Ok(None),
    }))
}

/// The services that make dialogs.
pub(super) fn service(m: &mut Machine, name: &str) -> Option<Value> {
    let n = name.to_lowercase();
    Some(match n.strip_prefix(ROOT).unwrap_or(&n) {
        "awt.unocontroldialogmodel" => give(What::Model(Shell::new(m, Dialog { w: 8000, h: 5000, ..Default::default() }), None)),
        "awt.unocontroldialog" => give(What::Bare(Rc::default())),
        "awt.dialogprovider" | "awt.dialogprovider2" => give(What::Provider),
        _ => return None,
    })
}

fn part(v: &Value) -> Option<Part> {
    if let Value::Object(Obj::Thing(t)) = v { t.any().downcast_ref::<Part>().cloned() } else { None }
}

impl Shell {
    fn new(m: &mut Machine, d: Dialog) -> Rc<Shell> {
        Rc::new(Shell { form: Form::new(m, d), over: Cell::new(false), result: Cell::new(0), listeners: RefCell::default() })
    }

    fn end(self: &Rc<Shell>, m: &mut Machine, result: i32) {
        self.over.set(true);
        self.result.set(result);
        shut(m, self.form.id);
    }

    fn open(self: &Rc<Shell>, m: &mut Machine) -> Res<()> {
        if !self.form.shows() {
            self.over.set(false);
            self.result.set(0);
            self.form.open(m)?;
            m.open_forms.push(Rc::new(Listens(self.clone())));
        }
        Ok(())
    }

    /// Calls what listens to an event of a control.
    fn fire(self: &Rc<Shell>, m: &mut Machine, control: Option<usize>, method: &str, data: i32) -> Res<()> {
        let bound: Vec<(String, String)> = {
            let d = self.form.dialog.borrow();
            let l = control.map_or(Some(&d.events), |i| d.controls.get(i).map(|c| &c.events));
            l.into_iter().flatten().filter(|e| method_of(&e.0).eq_ignore_ascii_case(method)).filter_map(|e| macro_of(&e.1)).collect()
        };
        let said = give(What::Said(self.clone(), control, data));
        for (module, name) in bound {
            let of = |m: &Machine, u: usize| module.is_empty() || m.units[u].name.eq_ignore_ascii_case(&module);
            let Some(u) = (0..m.units.len()).find(|u| of(m, *u) && m.units[*u].procs.iter().any(|p| *p.name == *name)) else {
                return fault_with(35, format!("There is no macro with the name \"{name}\""));
            };
            m.of_instance(u, None, &name, std::slice::from_ref(&said))?;
        }
        let l: Vec<String> = self.listeners.borrow().iter().filter(|l| l.0 == control && l.1.eq_ignore_ascii_case(method)).map(|l| format!("{}{}", l.2, method.to_lowercase())).collect();
        for name in l {
            if let Some(u) = (0..m.units.len()).find(|u| m.units[*u].procs.iter().any(|p| *p.name == *name)) {
                m.of_instance(u, None, &name, std::slice::from_ref(&said))?;
            }
        }
        Ok(())
    }
}

/// The method of a listener that an event of the XML means.
fn method_of(event: &str) -> &str {
    match event {
        "on-performaction" => "actionPerformed",
        "on-itemstatechange" => "itemStateChanged",
        "on-textchange" => "textChanged",
        "on-adjustmentvaluechange" => "adjustmentValueChanged",
        "on-focus" => "focusGained",
        "on-blur" => "focusLost",
        "on-mousedown" => "mousePressed",
        "on-mouseup" => "mouseReleased",
        n => n,
    }
}

/// "vnd.sun.star.script:Standard.Module1.Name?language=Basic&location=document", or only the name: the module and the macro.
fn macro_of(t: &str) -> Option<(String, String)> {
    let t = t.strip_prefix("vnd.sun.star.script:").unwrap_or(t).split('?').next()?;
    let mut l = t.rsplit(['.', ':']);
    let name = l.next()?.to_lowercase();
    Some((l.next().unwrap_or("").to_string(), name))
}

struct Listens(Rc<Shell>);

impl Hears for Listens {
    fn form(&self) -> Rc<Form> {
        self.0.form.clone()
    }

    fn hear(&self, m: &mut Machine, e: &Event) -> Res<()> {
        let s = &self.0;
        let Some(i) = e.control else {
            if e.act == Act::Close {
                s.fire(m, None, "windowClosing", 0)?;
                s.end(m, 0);
            }
            return Ok(());
        };
        let c = s.form.read(i, Control::clone)?;
        match e.act {
            Act::Click => {
                for method in ["mousePressed", "mouseReleased", "actionPerformed"] {
                    s.fire(m, Some(i), method, 0)?;
                }
                match c.closes {
                    1 => s.end(m, 1),
                    2 => s.end(m, 0),
                    _ => {}
                }
                Ok(())
            }
            Act::Double => s.fire(m, Some(i), "actionPerformed", 0),
            Act::Enter => s.fire(m, Some(i), "focusGained", 0),
            Act::Leave => s.fire(m, Some(i), "focusLost", 0),
            Act::Up | Act::Down => {
                let d = if e.act == Act::Up { c.step } else { -c.step };
                s.form.change(i, |c| c.now = (c.now + d).clamp(c.min.min(c.max), c.max.max(c.min)))?;
                s.fire(m, Some(i), "adjustmentValueChanged", 0)
            }
            Act::Change => changed(m, s, i),
            Act::Close => Ok(()),
        }
    }
}

/// The events after a new value.
fn changed(m: &mut Machine, s: &Rc<Shell>, i: usize) -> Res<()> {
    let c = s.form.read(i, Control::clone)?;
    match c.kind {
        Is::Check | Is::Radio | Is::Toggle => s.fire(m, Some(i), "itemStateChanged", state(c.on)),
        Is::List => s.fire(m, Some(i), "itemStateChanged", c.picked.first().map_or(-1, |p| *p as i32)),
        Is::Combo => {
            if let (Some(p), _) | (None, Some(p)) = (c.picked.first(), None) {
                s.fire(m, Some(i), "itemStateChanged", *p as i32)?;
            }
            s.fire(m, Some(i), "textChanged", 0)
        }
        Is::Text => s.fire(m, Some(i), "textChanged", 0),
        Is::Scroll | Is::Spin => s.fire(m, Some(i), "adjustmentValueChanged", 0),
        _ => Ok(()),
    }
}

fn state(on: Option<bool>) -> i32 {
    on.map_or(2, i32::from)
}

fn texts(c: &Control) -> Vec<Value> {
    c.items.iter().map(|r| Value::text(r.first().map_or("", |t| &**t))).collect()
}

/// The words of an array of texts.
fn strings(v: &Value) -> Res<Vec<Vec<String>>> {
    match v {
        Value::Array(a) => a.borrow().items.iter().map(|v| Ok(vec![v.to_text()?.to_string()])).collect(),
        Value::Empty | Value::Null | Value::Missing => Ok(Vec::new()),
        v => Ok(vec![vec![v.to_text()?.to_string()]]),
    }
}

fn numbers(v: &Value) -> Res<Vec<i64>> {
    match v {
        Value::Array(a) => a.borrow().items.iter().map(Value::to_i64).collect(),
        Value::Empty | Value::Null | Value::Missing => Ok(Vec::new()),
        v => Ok(vec![v.to_i64()?]),
    }
}

/// The settings of a control. None: this control has no such setting that Voffice knows.
fn read(m: &Machine, c: &Control, n: &str) -> Option<Value> {
    let is_text = matches!(c.kind, Is::Text | Is::Combo);
    Some(match n {
        "label" => Value::text(&*c.text),
        "text" if is_text => Value::text(&*c.value),
        "text" if c.kind == Is::Label => Value::text(&*c.text),
        "state" => Value::Int(state(c.on) as i16),
        "stringitemlist" | "items" => list(texts(c)),
        "itemcount" => long(c.items.len() as i64),
        "selecteditem" => Value::text(c.picked.first().and_then(|i| c.items.get(*i)?.first()).map_or("", |t| &**t)),
        "selecteditempos" => Value::Int(c.picked.first().map_or(-1, |i| *i as i16)),
        "selecteditems" if c.kind == Is::List || c.kind == Is::Combo => list(c.picked.iter().map(|i| Value::Int(*i as i16)).collect()),
        "selecteditemspos" => list(c.picked.iter().map(|i| Value::Int(*i as i16)).collect()),
        "value" | "effectivevalue" if is_text => c.value.trim().parse::<f64>().map_or(Value::Empty, Value::Double),
        "value" | "scrollvalue" | "progressvalue" | "spinvalue" => Value::Long(c.now),
        "valuemin" | "scrollvaluemin" | "progressvaluemin" | "spinvaluemin" | "min" | "minimum" => Value::Long(c.min),
        "valuemax" | "scrollvaluemax" | "progressvaluemax" | "spinvaluemax" | "max" | "maximum" => Value::Long(c.max),
        "lineincrement" | "spinincrement" | "valuestep" => Value::Long(c.step),
        "blockincrement" => Value::Long(c.big_step),
        "date" | "time" if is_text => {
            let l: Vec<i32> = c.value.split([':', '-']).filter_map(|p| p.trim().parse().ok()).collect();
            match l.as_slice() {
                [y, mo, d] if n == "date" => made(m, "util.date", &[("year", long(*y)), ("month", long(*mo)), ("day", long(*d))]),
                [h, mi, rest @ ..] if n == "time" => made(m, "util.time", &[("hours", long(*h)), ("minutes", long(*mi)), ("seconds", long(rest.first().copied().unwrap_or(0)))]),
                _ => Value::Empty,
            }
        }
        "enabled" | "enable" => Value::Bool(c.enabled),
        "enablevisible" | "visible" => Value::Bool(c.visible),
        "readonly" => Value::Bool(c.locked),
        "editable" => Value::Bool(!c.locked),
        "multiline" => Value::Bool(c.lines),
        "multiselection" | "mutiplemode" | "multiplemode" => Value::Bool(c.many),
        "tristate" => Value::Bool(c.three),
        "dropdown" => Value::Bool(c.kind == Is::Combo),
        "step" => long(c.page),
        "tabindex" => long(c.order),
        "name" => Value::text(if c.name == NEW { "" } else { &*c.name }),
        "tag" => Value::text(&*c.tag),
        "helptext" => Value::text(&*c.tip),
        "groupname" => Value::text(c.group.strip_prefix('#').map_or(&*c.group, |_| "")),
        "positionx" => long((f64::from(c.x) / ACROSS).round() as i64),
        "positiony" => long((f64::from(c.y) / DOWN).round() as i64),
        "width" => long((f64::from(c.w) / ACROSS).round() as i64),
        "height" => long((f64::from(c.h) / DOWN).round() as i64),
        "possize" => pixels(m, c.x, c.y, c.w, c.h),
        "maxtextlen" => long(c.limit as i64),
        "echochar" => long(if c.password { 42 } else { 0 }),
        "defaultbutton" => Value::Bool(c.default),
        "pushbuttontype" => long(i32::from(c.closes)),
        "align" => Value::Int(i16::from(c.align)),
        "orientation" => long(i32::from(c.upright)),
        "backgroundcolor" => c.fill.map_or(Value::Empty, |v| long(v)),
        "textcolor" => c.ink.map_or(Value::Empty, |v| long(v)),
        "fontheight" => Value::Double(f64::from(c.size) / 20.0),
        "fontweight" => Value::Double(if c.bold { 150.0 } else { 100.0 }),
        "fontslant" => long(if c.italic { 2 } else { 0 }),
        _ => return None,
    })
}

/// A rectangle in pixels of a usual screen.
fn pixels(m: &Machine, x: i32, y: i32, w: i32, h: i32) -> Value {
    let p = |v: i32| long((f64::from(v) * 96.0 / 2540.0).round() as i64);
    made(m, "awt.rectangle", &[("x", p(x)), ("y", p(y)), ("width", p(w)), ("height", p(h))])
}

/// Changes a setting of a control. False: Voffice does not know it.
fn write(d: &mut Dialog, i: usize, n: &str, v: &Value) -> Res<bool> {
    let text = || Ok::<_, Fault>(if matches!(v, Value::Null | Value::Empty) { String::new() } else { v.to_text()?.to_string() });
    let measure = |by: f64| Ok::<_, Fault>((v.to_f64()?.clamp(-10_000.0, 10_000.0) * by) as i32);
    let c = &mut d.controls[i];
    let is_text = matches!(c.kind, Is::Text | Is::Combo);
    match n {
        "label" => c.text = text()?,
        "text" if c.kind == Is::Label => c.text = text()?,
        "text" => {
            c.value = text()?;
            c.picked = c.items.iter().position(|r| r.first() == Some(&c.value)).into_iter().collect();
        }
        "state" => {
            c.on = match v {
                Value::Bool(b) => Some(*b),
                v => match v.to_i32()? {
                    0 => Some(false),
                    2 => None,
                    _ => Some(true),
                },
            };
            if c.kind == Is::Radio && c.on == Some(true) {
                alone(d, i);
            }
        }
        "stringitemlist" => {
            c.items = strings(v)?;
            c.picked.clear();
        }
        "selecteditems" | "selecteditemspos" => {
            let len = c.items.len();
            c.picked = numbers(v)?.into_iter().filter_map(|n| usize::try_from(n).ok()).filter(|n| *n < len).collect();
            if c.kind == Is::Combo {
                c.value = c.picked.first().and_then(|k| c.items[*k].first()).cloned().unwrap_or_default();
            }
        }
        "value" | "effectivevalue" if is_text => c.value = if matches!(v, Value::Empty) { String::new() } else { number_text(v.to_f64()?, 15) },
        "value" | "scrollvalue" | "progressvalue" | "spinvalue" => c.now = v.to_i32()?.clamp(c.min.min(c.max), c.max.max(c.min)),
        "valuemin" | "scrollvaluemin" | "progressvaluemin" | "spinvaluemin" | "min" | "minimum" => c.min = v.to_f64()? as i32,
        "valuemax" | "scrollvaluemax" | "progressvaluemax" | "spinvaluemax" | "max" | "maximum" => c.max = v.to_f64()? as i32,
        "lineincrement" | "spinincrement" | "valuestep" => c.step = v.to_f64()? as i32,
        "blockincrement" => c.big_step = v.to_i32()?,
        "date" | "time" => {
            let f = |n: &str| field_of(v, n).and_then(|v| v.to_i32().ok()).unwrap_or(0);
            c.value = match v {
                Value::Fields(_) if n == "date" => format!("{:04}-{:02}-{:02}", f("year"), f("month"), f("day")),
                Value::Fields(_) => format!("{:02}:{:02}:{:02}", f("hours"), f("minutes"), f("seconds")),
                // Older macros give 20261224.
                v if n == "date" => {
                    let k = v.to_i32()?;
                    format!("{:04}-{:02}-{:02}", k / 10_000, k / 100 % 100, k % 100)
                }
                _ => text()?,
            }
        }
        "enabled" | "enable" => c.enabled = v.to_bool()?,
        "enablevisible" | "visible" => c.visible = v.to_bool()?,
        "readonly" => c.locked = v.to_bool()?,
        "editable" => c.locked = !v.to_bool()?,
        "multiline" => c.lines = v.to_bool()?,
        "multiselection" | "multiplemode" | "mutiplemode" => c.many = v.to_bool()?,
        "tristate" => c.three = v.to_bool()?,
        "dropdown" => {
            if matches!(c.kind, Is::List | Is::Combo) && !c.typed {
                c.kind = if v.to_bool()? { Is::Combo } else { Is::List };
            }
        }
        "step" => c.page = v.to_i32()?,
        "tabindex" => c.order = v.to_i32()?,
        "name" if c.name != NEW => c.name = text()?,
        "name" => {}
        "tag" => c.tag = text()?,
        "helptext" => c.tip = text()?,
        "groupname" => c.group = text()?,
        "positionx" => c.x = measure(ACROSS)?,
        "positiony" => c.y = measure(DOWN)?,
        "width" => c.w = measure(ACROSS)?.max(0),
        "height" => c.h = measure(DOWN)?.max(0),
        "maxtextlen" => c.limit = v.to_i32()?.max(0) as usize,
        "echochar" => c.password = v.to_f64().map_or(true, |n| n != 0.0),
        "defaultbutton" => c.default = v.to_bool()?,
        "pushbuttontype" => {
            c.closes = v.to_i32()?.clamp(0, 3) as u8 % 3;
            c.cancel = c.closes == 2;
        }
        "align" => c.align = v.to_i32()?.clamp(0, 2) as u8,
        "orientation" => c.upright = v.to_i32()? == 1,
        "backgroundcolor" => c.fill = v.to_i64().ok().filter(|v| (0..=0xFF_FFFF).contains(v)).map(|v| v as u32),
        "textcolor" => c.ink = v.to_i64().ok().filter(|v| (0..=0xFF_FFFF).contains(v)).map(|v| v as u32),
        "fontheight" => c.size = (v.to_f64()?.clamp(0.0, 400.0) * 20.0) as u32,
        "fontweight" => c.bold = v.to_f64()? > 100.0,
        "fontslant" => c.italic = matches!(v.to_i32()?, 1 | 2),
        _ => return Ok(false),
    }
    Ok(true)
}

fn kind_of(service: &str) -> Option<Control> {
    let n = service.to_lowercase();
    let short = n.strip_prefix(ROOT).unwrap_or(&n).strip_prefix("awt.").unwrap_or(&n);
    let short = short.strip_prefix("unocontrol").unwrap_or(short);
    let kind = match short.strip_suffix("model").unwrap_or(short) {
        "button" => Is::Button,
        "fixedtext" | "fixedhyperlink" => Is::Label,
        "edit" | "numericfield" | "currencyfield" | "datefield" | "timefield" | "formattedfield" | "patternfield" | "filecontrol" => Is::Text,
        "checkbox" => Is::Check,
        "radiobutton" => Is::Radio,
        "listbox" => Is::List,
        "combobox" => Is::Combo,
        "groupbox" => Is::Frame,
        "fixedline" => Is::Line,
        "imagecontrol" => Is::Picture,
        "progressbar" => Is::Progress,
        "scrollbar" => Is::Scroll,
        "spinbutton" => Is::Spin,
        _ => return None,
    };
    let mut c = Control::new(NEW, kind);
    c.order = -1;
    if kind == Is::Text {
        (c.min, c.max) = (-1_000_000, 1_000_000);
    }
    c.typed = kind == Is::Combo;
    if kind == Is::Radio {
        c.group = "#0".into();
    }
    Some(c)
}

impl Part {
    fn control(&self, m: &mut Machine, s: &Rc<Shell>, v: &Value, model: bool) -> Res<Value> {
        let t = m.plain(v.clone())?.to_text()?.to_string();
        let i = s.form.dialog.borrow().find(&t);
        match i {
            Some(i) => Ok(give(if model { What::Model(s.clone(), Some(i)) } else { What::View(s.clone(), Some(i)) })),
            None if model => fault_with(1, format!("The dialog has no control with the name \"{t}\"")),
            // The view says it with an empty object.
            None => Ok(Value::Nothing),
        }
    }

    fn controls(s: &Rc<Shell>, model: bool) -> Value {
        let n = s.form.dialog.borrow().controls.len();
        let live = (0..n).filter(|i| s.form.read(*i, |c| !c.name.starts_with('\u{1}')).unwrap_or(false));
        list(live.map(|i| give(if model { What::Model(s.clone(), Some(i)) } else { What::View(s.clone(), Some(i)) })).collect())
    }

    /// The dialog itself: what shows, or its settings.
    fn of_dialog(&self, m: &mut Machine, s: &Rc<Shell>, n: &str, a: &Args, model: bool) -> Res<Value> {
        let d = |f: fn(&Dialog) -> Value| f(&s.form.dialog.borrow());
        Ok(match n {
            "execute" => {
                s.open(m)?;
                let g = s.clone();
                work(m, move || g.over.get() || !g.form.shows())?;
                Value::Int(s.result.get() as i16)
            }
            "endexecute" => {
                s.end(m, 0);
                Value::Empty
            }
            "enddialog" => {
                let r = whole(m, a, 0)?;
                s.end(m, r);
                Value::Empty
            }
            "dispose" => {
                s.end(m, s.result.get());
                Value::Empty
            }
            "setvisible" => {
                let on = yes(m, a, 0)?;
                if on { s.open(m)? } else { shut(m, s.form.id) }
                Value::Empty
            }
            "visible" | "isvisible" => Value::Bool(s.form.shows()),
            "getcontrol" => {
                let v = a.need(0, "")?.clone();
                self.control(m, s, &v, false)?
            }
            "getbyname" if model => {
                let v = a.need(0, "")?.clone();
                self.control(m, s, &v, true)?
            }
            "getcontrols" | "controls" => {
                let l = Part::controls(s, false);
                if a.is_empty() { l } else { m.item(&l, a)? }
            }
            "getcontrolmodels" | "controlmodels" => Part::controls(s, true),
            "getmodel" | "model" => give(What::Model(s.clone(), None)),
            "hasbyname" => {
                let t = words(m, a, 0)?;
                // The letter case counts here.
                Value::Bool(s.form.dialog.borrow().controls.iter().any(|c| c.name == t))
            }
            "getelementnames" | "elementnames" => list(s.form.dialog.borrow().controls.iter().filter(|c| !c.name.starts_with('\u{1}')).map(|c| Value::text(&*c.name)).collect()),
            "createinstance" => {
                let t = words(m, a, 0)?;
                let Some(c) = kind_of(&t) else { return fault_with(429, format!("Voffice does not know the control \"{t}\"")) };
                let mut d = s.form.dialog.borrow_mut();
                if d.controls.len() >= 10_000 {
                    return fault(7);
                }
                d.controls.push(c);
                give(What::Model(s.clone(), Some(d.controls.len() - 1)))
            }
            "insertbyname" | "addcontrol" => {
                let t = words(m, a, 0)?;
                let Some(Part(What::Model(o, Some(i)) | What::View(o, Some(i)))) = a.at(1, "").and_then(part) else { return fault(13) };
                if !Rc::ptr_eq(&o, s) {
                    return fail("The control belongs to another dialog");
                }
                if s.form.dialog.borrow().find(&t).is_some() {
                    return fault_with(1, format!("The dialog has a control with the name \"{t}\" already"));
                }
                s.form.change(i, |c| c.name = t)?;
                Value::Empty
            }
            "removebyname" => {
                let t = words(m, a, 0)?;
                let i = s.form.dialog.borrow().find(&t);
                let Some(i) = i else { return fault_with(1, format!("The dialog has no control with the name \"{t}\"")) };
                s.form.change(i, |c| c.name = "\u{1}gone".into())?;
                Value::Empty
            }
            "title" => d(|d| Value::text(&*d.title)),
            "step" => d(|d| long(d.page)),
            "name" => d(|d| Value::text(&*d.name)),
            "width" => d(|d| long((f64::from(d.w) / ACROSS).round() as i64)),
            "height" => d(|d| long((f64::from(d.h) / DOWN).round() as i64)),
            "possize" | "size" => {
                let (w, h) = (s.form.dialog.borrow().w, s.form.dialog.borrow().h);
                pixels(m, 0, 0, w, h)
            }
            "backgroundcolor" => d(|d| d.fill.map_or(Value::Empty, |c| long(c))),
            "peer" | "context" | "accessiblecontext" | "toolkit" => give(What::Quiet),
            "createpeer" | "setpossize" | "setfocus" | "tofront" | "toback" | "setoutputsize" | "setenable" | "setdesignmode" | "invalidate" | "setzoom" => Value::Empty,
            _ => {
                if let Some(v) = s.form.kept.borrow().get(&(None, n.into())) {
                    return Ok(v.clone());
                }
                // "oDialog.Model.TextField1"
                let i = s.form.dialog.borrow().find(n).filter(|_| model);
                match i {
                    Some(i) => give(What::Model(s.clone(), Some(i))),
                    None => return unknown("Dialog", n),
                }
            }
        })
    }

    fn set_dialog(&self, m: &mut Machine, s: &Rc<Shell>, n: &str, v: Value) -> Res<()> {
        let mut d = s.form.dialog.borrow_mut();
        match n {
            "title" => d.title = v.to_text()?.to_string(),
            "step" => d.page = v.to_i32()?,
            "name" => d.name = v.to_text()?.to_string(),
            "width" => d.w = (v.to_f64()?.clamp(10.0, 5000.0) * ACROSS) as i32,
            "height" => d.h = (v.to_f64()?.clamp(5.0, 5000.0) * DOWN) as i32,
            "backgroundcolor" => d.fill = v.to_i64().ok().filter(|v| (0..=0xFF_FFFF).contains(v)).map(|v| v as u32),
            "visible" => {
                drop(d);
                if v.to_bool()? { s.open(m)? } else { shut(m, s.form.id) }
            }
            _ => drop(s.form.kept.borrow_mut().insert((None, n.into()), v)),
        }
        Ok(())
    }

    fn of_control(&self, m: &mut Machine, s: &Rc<Shell>, i: usize, n: &str, a: &Args, model: bool) -> Res<Value> {
        let c = s.form.read(i, Control::clone)?;
        Ok(match n {
            "getmodel" | "model" => give(What::Model(s.clone(), Some(i))),
            "context" | "parent" => give(if model { What::Model(s.clone(), None) } else { What::View(s.clone(), None) }),
            "peer" | "accessiblecontext" | "graphics" => give(What::Quiet),
            "setfocus" => {
                s.form.focus(i);
                Value::Empty
            }
            "additem" | "additems" => {
                let v = at(m, a, 0)?;
                let l = if n == "additem" { vec![vec![v.to_text()?.to_string()]] } else { strings(&v)? };
                let to = if a.items.len() > 1 { whole(m, a, 1)? } else { -1 };
                room(l.iter().map(|r| r[0].len() + 48).sum())?;
                s.form.change(i, |c| {
                    let to = usize::try_from(to).unwrap_or(usize::MAX).min(c.items.len());
                    c.picked.iter_mut().filter(|p| **p >= to).for_each(|p| *p += l.len());
                    c.items.splice(to..to, l);
                })?;
                Value::Empty
            }
            "removeitems" | "removeallitems" => {
                let (from, count) = if n == "removeitems" { (whole(m, a, 0)?.max(0) as usize, whole(m, a, 1)?.max(0) as usize) } else { (0, usize::MAX) };
                s.form.change(i, |c| {
                    let from = from.min(c.items.len());
                    let to = from.saturating_add(count).min(c.items.len());
                    c.items.drain(from..to);
                    c.picked.retain(|p| *p < from || *p >= to);
                    c.picked.iter_mut().filter(|p| **p >= to).for_each(|p| *p -= to - from);
                })?;
                Value::Empty
            }
            "getitem" => {
                let k = whole(m, a, 0)?;
                Value::text(usize::try_from(k).ok().and_then(|k| c.items.get(k)?.first().cloned()).unwrap_or_default())
            }
            "selectitem" | "selectitempos" | "selectitemspos" => {
                let v = at(m, a, 0)?;
                let on = yes(m, a, 1)?;
                let l: Vec<usize> = match n {
                    "selectitem" => {
                        let t = v.to_text()?;
                        c.items.iter().position(|r| r.first().is_some_and(|x| **x == *t)).into_iter().collect()
                    }
                    _ => numbers(&v)?.into_iter().filter_map(|k| usize::try_from(k).ok()).filter(|k| *k < c.items.len()).collect(),
                };
                let new = s.form.change(i, |c| {
                    let old = c.picked.clone();
                    if on && !c.many {
                        c.picked.clear();
                    }
                    c.picked.retain(|p| !l.contains(p));
                    if on {
                        c.picked.extend(l);
                        c.picked.sort_unstable();
                    }
                    if c.kind == Is::Combo {
                        c.value = c.picked.first().and_then(|k| c.items[*k].first()).cloned().unwrap_or_default();
                    }
                    old != c.picked
                })?;
                if new && s.form.shows() {
                    changed(m, s, i)?;
                }
                Value::Empty
            }
            "isitempossselected" | "isitemselected" => {
                let k = whole(m, a, 0)?;
                Value::Bool(usize::try_from(k).is_ok_and(|k| c.picked.contains(&k)))
            }
            "selectedtext" => Value::text(""),
            "inserttext" => {
                let t = words(m, a, 1)?;
                s.form.change(i, |c| c.value.push_str(&t))?;
                Value::Empty
            }
            "setpossize" => {
                let l: Vec<i32> = (0..5).map(|k| whole(m, a, k)).collect::<Res<_>>()?;
                let mm = |v: i32| (f64::from(v) * 2540.0 / 96.0) as i32;
                s.form.change(i, |c| {
                    for (bit, to, v) in [(1, &mut c.x, l[0]), (2, &mut c.y, l[1]), (4, &mut c.w, l[2]), (8, &mut c.h, l[3])] {
                        if l[4] & bit != 0 {
                            *to = mm(v);
                        }
                    }
                })?;
                Value::Empty
            }
            "makevisible" | "setselection" | "setdropdownlinecount" | "invalidate" | "draw" | "setdesignmode" | "setactioncommand" | "dispose" | "selection" => Value::Empty,
            _ => {
                if let Some(v) = read(m, &c, n) {
                    return if a.is_empty() { Ok(v) } else { m.item(&v, a) };
                }
                match s.form.kept.borrow().get(&(Some(i), n.into())) {
                    Some(v) => v.clone(),
                    None => match n {
                        "decimalaccuracy" => Value::Int(2),
                        "border" => Value::Int(1),
                        "tabstop" | "printable" => Value::Bool(true),
                        "defaultcontrol" | "helpurl" | "imageurl" | "fontname" | "currencysymbol" => Value::text(""),
                        "strictformat" | "showthousandsseparator" | "spin" | "repeat" | "toggle" | "autocomplete" | "hscroll" | "vscroll" => Value::Bool(false),
                        _ => return unknown("Control", n),
                    },
                }
            }
        })
    }

    fn set_control(&self, m: &mut Machine, s: &Rc<Shell>, i: usize, n: &str, v: Value, model: bool) -> Res<()> {
        let old = s.form.read(i, Control::clone)?;
        let known = write(&mut s.form.dialog.borrow_mut(), i, n, &v)?;
        if !known {
            s.form.kept.borrow_mut().insert((Some(i), n.into()), v);
            return Ok(());
        }
        let c = s.form.read(i, Control::clone)?;
        // A control that shows tells its listeners also what a macro changed.
        if !model && s.form.shows() && (&old.value, old.on, &old.picked, old.now) != (&c.value, c.on, &c.picked, c.now) {
            changed(m, s, i)?;
        }
        Ok(())
    }
}

impl Thing for Part {
    fn type_name(&self) -> String {
        "Object".into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        // "getText" is "Text", and "setText(x)" gives it a value.
        const WHOLE: &[&str] = &["getcontrol", "getcontrols", "getbyname", "getmodel", "getitem", "getcontrolmodels", "getelementnames", "setfocus", "setpossize", "setvisible", "getbyindex"];
        if !WHOLE.contains(&n) || n == "setvisible" && matches!(self.0, What::View(_, Some(_)) | What::Model(_, Some(_))) {
            if let (Some(k), true) = (n.strip_prefix("set"), !a.is_empty()) {
                match k {
                    "propertyvalue" => {
                        let (k, v) = (words(m, a, 0)?.to_lowercase(), at(m, a, 1)?);
                        self.set(m, &k, &Args::default(), v)?;
                        return Ok(Value::Empty);
                    }
                    "model" => {}
                    k => {
                        let v = at(m, a, 0)?;
                        self.set(m, k, &Args::default(), v)?;
                        return Ok(Value::Empty);
                    }
                }
            }
            match n.strip_prefix("get").filter(|k| !k.is_empty()) {
                Some("propertyvalue") => {
                    let k = words(m, a, 0)?.to_lowercase();
                    return self.get(m, &k, &Args::default());
                }
                Some(k) => return self.get(m, k, a),
                None => {}
            }
            if let Some(k) = n.strip_prefix("is").filter(|k| matches!(*k, "enabled" | "editable" | "mutiplemode" | "visible")) {
                return self.get(m, k, a);
            }
        }
        if let (What::View(s, i), Some(k)) = (&self.0, n.strip_prefix("add").filter(|k| k.ends_with("listener"))) {
            let Some(Part(What::Listener(p))) = a.at(0, "").and_then(part) else { return fault(13) };
            let methods: &[&str] = match k {
                "actionlistener" => &["actionPerformed"],
                "itemlistener" => &["itemStateChanged"],
                "textlistener" => &["textChanged"],
                "adjustmentlistener" => &["adjustmentValueChanged"],
                "focuslistener" => &["focusGained", "focusLost"],
                "mouselistener" => &["mousePressed", "mouseReleased"],
                "topwindowlistener" => &["windowClosing"],
                _ => &[],
            };
            s.listeners.borrow_mut().extend(methods.iter().map(|x| (*i, x.to_string(), p.clone())));
            return Ok(Value::Empty);
        }
        if n.starts_with("remove") && n.ends_with("listener") {
            if let (What::View(s, i), Some(Part(What::Listener(p)))) = (&self.0, a.at(0, "").and_then(part)) {
                s.listeners.borrow_mut().retain(|l| l.0 != *i || l.2 != p);
            }
            return Ok(Value::Empty);
        }
        match &self.0 {
            What::Libraries(dialogs) => match n {
                "loadlibrary" => Ok(Value::Empty),
                "basiclibraries" => Ok(give(What::Libraries(false))),
                "dialoglibraries" => Ok(give(What::Libraries(true))),
                "islibrarypasswordprotected" | "islibraryreadonly" | "islibrarylink" => Ok(Value::Bool(false)),
                "islibrarypasswordverified" => Ok(Value::Bool(true)),
                "insertbyname" | "removebyname" | "replacebyname" | "createlibrary" | "createlibrarylink" | "removelibrary" | "renamelibrary" | "storelibraries" | "storelibrariestostorage" | "changelibrarypassword" => {
                    fault_with(70, format!("\"BasicLibraries.{n}\" is not allowed: macros in Voffice cannot change macros"))
                }
                "islibraryloaded" => Ok(Value::Bool(true)),
                "hasbyname" => {
                    let t = words(m, a, 0)?;
                    Ok(Value::Bool(t.eq_ignore_ascii_case("standard") || m.library_dialogs.iter().any(|d| d.library.eq_ignore_ascii_case(&t)) || m.libraries.iter().any(|l| l.eq_ignore_ascii_case(&t))))
                }
                _ if !dialogs => fault_with(70, format!("\"BasicLibraries.{n}\" is not allowed: macros in Voffice cannot read or change macros")),
                "getbyname" => Ok(give(What::Library(words(m, a, 0)?))),
                "elementnames" => {
                    let mut l: Vec<String> = m.library_dialogs.iter().map(|d| d.library.clone()).collect();
                    l.dedup();
                    Ok(list(l.into_iter().map(Value::text).collect()))
                }
                n => Ok(give(What::Library(n.into()))),
            },
            What::Library(l) => {
                let find = |m: &Machine, n: &str| m.library_dialogs.iter().position(|d| d.library.eq_ignore_ascii_case(l) && d.name.eq_ignore_ascii_case(n));
                match n {
                    "hasbyname" => {
                        let t = words(m, a, 0)?;
                        Ok(Value::Bool(find(m, &t).is_some()))
                    }
                    "elementnames" => Ok(list(m.library_dialogs.iter().filter(|d| d.library.eq_ignore_ascii_case(l)).map(|d| Value::text(&*d.name)).collect())),
                    _ => {
                        let t = if n == "getbyname" { words(m, a, 0)? } else { n.to_string() };
                        find(m, &t).map_or_else(|| fault_with(1, format!("There is no dialog \"{t}\" in the library \"{l}\"")), |i| Ok(give(What::Plan(i))))
                    }
                }
            }
            What::Plan(_) | What::Quiet => match n {
                "dispose" | "createinputstream" | "addeventlistener" => Ok(Value::Empty),
                "windowpeer" | "toolkit" | "accessiblecontext" => Ok(give(What::Quiet)),
                _ => unknown("Dialog", n),
            },
            What::Provider => match n {
                "createdialog" => {
                    let t = words(m, a, 0)?;
                    let (l, d) = macro_of(&t).unwrap_or_default();
                    let plan = m.library_dialogs.iter().find(|x| x.library.eq_ignore_ascii_case(&l) && x.name.eq_ignore_ascii_case(&d)).cloned();
                    let Some(d) = plan else { return fault_with(1, format!("There is no dialog \"{t}\"")) };
                    Ok(give(What::View(Shell::new(m, d), None)))
                }
                _ => unknown("DialogProvider", n),
            },
            What::Bare(b) => {
                if n == "setmodel" {
                    let Some(Part(What::Model(s, None))) = a.at(0, "").and_then(part) else { return fault(13) };
                    *b.borrow_mut() = Some(s);
                    return Ok(Value::Empty);
                }
                let s = b.borrow().clone();
                match s {
                    Some(s) => Part(What::View(s, None)).get(m, n, a),
                    None => fault_with(91, "The dialog has no model yet"),
                }
            }
            What::Listener(_) => unknown("Listener", n),
            What::View(s, None) => self.of_dialog(m, s, n, a, false),
            What::Model(s, None) => self.of_dialog(m, s, n, a, true),
            What::View(s, Some(i)) => self.of_control(m, s, *i, n, a, false),
            What::Model(s, Some(i)) => self.of_control(m, s, *i, n, a, true),
            What::Said(s, i, data) => match n {
                "source" => Ok(give(What::View(s.clone(), *i))),
                "selected" | "value" => Ok(long(*data)),
                "actioncommand" => Ok(i.and_then(|i| s.form.read(i, |c| c.text.clone()).ok()).map_or(Value::text(""), Value::text)),
                "clickcount" | "buttons" => Ok(Value::Int(1)),
                "x" | "y" | "modifiers" | "highlighted" | "itemid" | "keycode" | "keychar" | "focusflags" | "type" => Ok(Value::Int(0)),
                "popuptrigger" | "temporary" => Ok(Value::Bool(false)),
                _ => unknown("Event", n),
            },
        }
    }

    fn set(&self, m: &mut Machine, n: &str, _a: &Args, v: Value) -> Res<()> {
        match &self.0 {
            What::View(s, None) | What::Model(s, None) => self.set_dialog(m, s, n, v),
            What::View(s, Some(i)) => self.set_control(m, s, *i, n, v, false),
            What::Model(s, Some(i)) => self.set_control(m, s, *i, n, v, true),
            What::Bare(b) => {
                if n == "model" {
                    let Some(Part(What::Model(s, None))) = part(&v) else { return fault(13) };
                    *b.borrow_mut() = Some(s);
                    return Ok(());
                }
                let s = b.borrow().clone();
                s.map_or_else(|| fault(91), |s| self.set_dialog(m, &s, n, v))
            }
            _ => unknown("Dialog", n),
        }
    }

    fn each(&self, m: &mut Machine) -> Res<Vec<Value>> {
        match &self.0 {
            What::View(s, None) | What::Model(s, None) => m.each(Part::controls(s, matches!(self.0, What::Model(..)))),
            _ => fault(438),
        }
    }

    fn identity(&self) -> String {
        match &self.0 {
            What::View(s, i) => format!("view{}.{i:?}", s.form.id),
            What::Model(s, i) => format!("model{}.{i:?}", s.form.id),
            w => format!("{w:?}"),
        }
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `Wait`: a macro that lets a dialog show in the meantime.
pub(super) fn wait(m: &mut Machine, ms: i64) -> Res<()> {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms.clamp(0, 60_000) as u64);
    while !m.open_forms.is_empty() {
        events(m)?;
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(std::time::Duration::from_millis(20)));
    }
    Ok(())
}
