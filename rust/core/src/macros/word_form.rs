//! Content controls and form fields of a document for a macro. Their settings are the XML that the file has for them.

use super::excel::{int_at, plain_at, text_at};
use super::excel_look::{to_argb, to_long};
use super::run::{Args, Machine};
use super::value::*;
use super::word::{fail, missing, Held, Item, Span, State, What};
use crate::doc::{Code, Control, Run};
use crate::edit::word::Kind;
use crate::xml::{self, Node};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What has a list of choices: a control (by its number in `State::controls`) or a form field.
#[derive(Clone, Debug)]
pub(super) enum Form {
    Control(u32),
    Field(Rc<Held>),
}

/// The spaces that stand for an empty form field.
const EMPTY: &str = "\u{2002}\u{2002}\u{2002}\u{2002}\u{2002}";

fn read(x: &str) -> Node {
    xml::parse(format!("<r>{x}</r>").as_bytes()).unwrap_or_default()
}

fn written(n: &Node) -> String {
    let mut out = String::new();
    n.children.iter().for_each(|c| c.to_xml(&mut out));
    out
}

fn inner<'a>(n: &'a mut Node, name: &str, depth: usize) -> Option<&'a mut Node> {
    if n.name == name {
        return Some(n);
    }
    if depth > 30 {
        return None;
    }
    n.children.iter_mut().find_map(|c| inner(c, name, depth + 1))
}

fn val(n: Option<&Node>) -> Option<&str> {
    n.and_then(|n| n.attrs.iter().find(|a| a.0 == "w:val" || a.0 == "w14:val").map(|a| a.1.as_str()))
}

/// A setting that is there without a value, or with one that means yes.
fn on(n: Option<&Node>) -> bool {
    n.is_some() && !matches!(val(n), Some("0" | "false" | "off"))
}

/// Sets or takes away a child with one value.
fn set_val(n: &mut Node, name: &str, v: Option<&str>) {
    match v {
        Some(v) => n.child_or_insert(0, name).set_attr(if name.starts_with("w14:") { "w14:val" } else { "w:val" }, Some(v)),
        None => n.retain_children(|c| c.name != name),
    }
}

fn truth(v: &Value) -> Res<bool> {
    Ok(matches!(v, Value::Bool(true)) || v.to_i32()? != 0)
}

/// The kinds of controls: Word's number and the element.
const KINDS: [(i32, &str); 11] = [(1, "w:text"), (2, "w:picture"), (3, "w:comboBox"), (4, "w:dropDownList"), (5, "w:docPartList"), (5, "w:docPartObj"), (6, "w:date"), (7, "w:group"), (8, "w14:checkbox"), (9, "w15:repeatingSection"), (0, "w:richText")];

fn kind(pr: &Node) -> i32 {
    KINDS.iter().find(|k| pr.child(k.1).is_some()).map_or(0, |k| k.0)
}

/// What a check box shows here: a box, and after it the sign of the file where that is no box.
fn symbol(pr: &Node, checked: bool) -> String {
    let b = pr.child("w14:checkbox");
    let of = b.and_then(|b| val(b.child(if checked { "w14:checkedState" } else { "w14:uncheckedState" })));
    let own = of.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32).filter(|c| !"\u{2610}\u{2611}\u{2612}\u{25a1}\u{25a0}\u{2713}\u{2714}\u{2717}\u{0}".contains(*c) && !c.is_control());
    std::iter::once(if checked { '\u{2611}' } else { '\u{2610}' }).chain(own).collect()
}

impl State {
    /// The controls that touch a part of the text, each with its place, in the order of the text.
    pub fn controls_in(&self, g: Span) -> Vec<(u32, Span)> {
        let mut l: Vec<(Arc<Control>, Span)> = Vec::new();
        let mut put = |c: &Option<Arc<Control>>, g: Span| {
            let mut chain: Vec<Arc<Control>> = std::iter::successors(c.clone(), |c| c.parent.clone()).collect();
            chain.reverse();
            for c in chain {
                match l.iter_mut().find(|x| Arc::ptr_eq(&x.0, &c)) {
                    Some(x) => x.1.e = g.e,
                    None => l.push((c, g)),
                }
            }
        };
        self.look(Span { s: 0, e: self.total() }, &mut |p, _, _, _, u| {
            put(&p.control, u.inner());
            let mut at = u.at;
            for r in p.runs.iter().filter(|_| !p.is_block()) {
                let e = at + r.text.encode_utf16().count() as u32;
                put(&r.control, Span { s: at, e });
                at = e;
            }
            true
        });
        let mut known = self.controls.borrow_mut();
        l.into_iter()
            .filter(|(_, s)| s.s < g.e.max(g.s + 1) && s.e.max(s.s + 1) > g.s)
            .map(|(c, s)| {
                let i = known.iter().position(|k| Arc::ptr_eq(k, &c)).unwrap_or_else(|| {
                    known.push(c);
                    known.len() - 1
                });
                (i as u32, s)
            })
            .collect()
    }

    fn control(&self, i: u32) -> Arc<Control> {
        self.controls.borrow().get(i as usize).cloned().unwrap_or_default()
    }

    fn control_span(&self, i: u32) -> Option<Span> {
        self.controls_in(Span { s: 0, e: self.total() }).into_iter().find(|x| x.0 == i).map(|x| x.1)
    }

    /// Puts another control in place of one, on all that stands in it. None: the control goes, and its text stays.
    fn put_control(&self, i: u32, new: Option<Arc<Control>>) {
        let old = self.control(i);
        // The controls inside it are new ones too, because they know the one around them.
        fn swap(c: &Arc<Control>, old: &Arc<Control>, new: &Option<Arc<Control>>, done: &mut HashMap<*const Control, Option<Arc<Control>>>) -> Option<Arc<Control>> {
            if Arc::ptr_eq(c, old) {
                return new.clone();
            }
            if let Some(d) = done.get(&Arc::as_ptr(c)) {
                return d.clone();
            }
            let out = match &c.parent {
                None => Some(c.clone()),
                Some(p) => {
                    let q = swap(p, old, new, done);
                    if q.as_ref().is_some_and(|q| Arc::ptr_eq(q, p)) { Some(c.clone()) } else { Some(Arc::new(Control { parent: q, ..(**c).clone() })) }
                }
            };
            done.insert(Arc::as_ptr(c), out.clone());
            out
        }
        let new = new.or_else(|| old.parent.clone());
        let mut done = HashMap::new();
        self.reshape(Span { s: 0, e: self.total() }, &mut |p, _, _, _| {
            if let Some(c) = p.control.clone() {
                p.control = swap(&c, &old, &new, &mut done);
            }
            for r in &mut p.runs {
                if let Some(c) = r.control.clone() {
                    r.control = swap(&c, &old, &new, &mut done);
                }
            }
        });
        let mut l = self.controls.borrow_mut();
        for (k, c) in l.iter_mut().enumerate() {
            if k as u32 == i {
                if let Some(n) = &new {
                    if !old.parent.as_ref().is_some_and(|p| Arc::ptr_eq(p, n)) {
                        *c = n.clone();
                    }
                }
            } else if let Some(Some(n)) = done.get(&Arc::as_ptr(c)) {
                *c = n.clone();
            }
        }
    }

    /// Changes the settings of a control.
    fn change_control(&self, i: u32, f: impl FnOnce(&mut Node)) {
        let old = self.control(i);
        let mut n = read(&old.xml);
        f(n.child_or_insert(0, "w:sdtPr"));
        self.put_control(i, Some(Arc::new(Control { xml: written(&n), ..(*old).clone() })));
    }

    /// A text comes in place of a part of the document: a hint of a control that stood there goes.
    pub fn no_hint(&self, g: Span) {
        let mut hint = false;
        self.look(Span::at(g.s), &mut |p, _, _, _, _| {
            let is = |c: &Option<Arc<Control>>| c.as_ref().is_some_and(|c| c.xml.contains("w:showingPlcHdr"));
            hint = is(&p.control) || p.runs.iter().any(|r| is(&r.control));
            false
        });
        if hint {
            for (i, _) in self.controls_in(g).into_iter().filter(|x| g.holds(x.1)) {
                self.change_control(i, |pr| pr.retain_children(|c| c.name != "w:showingPlcHdr"));
            }
        }
    }

    /// Puts a text in a control. The hint that stood there goes.
    fn fill(&self, i: u32, t: &str) -> Res<()> {
        self.change_control(i, |pr| pr.retain_children(|c| c.name != "w:showingPlcHdr"));
        let Some(g) = self.control_span(i) else { return missing() };
        let new = self.put_text(g, if t.is_empty() { " " } else { t })?;
        self.plain_look(new);
        Ok(())
    }

    /// Takes the look of a hint off a text.
    pub fn plain_look(&self, g: Span) {
        let hint = |r: &Run| r.more.as_ref().and_then(|m| m.style.as_ref()).is_some_and(|s| s.id.to_lowercase().contains("placeholder"));
        let mut any = false;
        let h = self.held(g);
        self.each_run(&h, &mut |r, _| {
            any |= hint(r);
            !any
        });
        if any {
            self.letters(&h, &|r, _| {
                if hint(r) {
                    (r.more, r.color) = (None, 0);
                }
            });
        }
    }

    // ---------------------------------------------------------------- form fields

    /// The form fields of a part of the text.
    pub fn forms_in(&self, g: Span) -> Vec<Span> {
        self.stretches(g, |r| r.code.as_ref().filter(|c| c.name().starts_with("FORM")).map(|c| Arc::as_ptr(c) as usize)).into_iter().map(|x| x.0).collect()
    }

    fn form(&self, h: &Held) -> Res<(Arc<Code>, String)> {
        let g = self.span(h);
        let code = self.stretches(g, |r| r.code.as_ref().map(|c| Arc::as_ptr(c) as usize));
        let mut out = None;
        self.look(g, &mut |p, _, _, _, _| {
            out = p.runs.iter().filter_map(|r| r.code.clone()).find(|c| code.first().is_some_and(|k| k.1 == Arc::as_ptr(c) as usize));
            out.is_none()
        });
        out.map(|c| (c, self.text(g))).map_or_else(missing, Ok)
    }

    /// Changes the settings of a form field and the text that it shows.
    fn change_form(&self, h: &Held, text: Option<&str>, f: impl FnOnce(&mut Node)) -> Res<()> {
        let (code, _) = self.form(h)?;
        let mut n = read(&code.xml);
        if let Some(d) = inner(&mut n, "w:ffData", 0) {
            f(d);
        }
        let text = text.map(|t| if t.is_empty() { EMPTY } else { t });
        let made = match text {
            Some(t) => code.made.as_ref().map(|_| t.to_string()),
            None => code.made.clone(),
        };
        let new = Arc::new(Code { xml: written(&n), made, ..(*code).clone() });
        let first = Cell::new(true);
        let g = self.change(self.span(h), |ed| {
            ed.format(Kind::Other, |r| {
                r.code = Some(new.clone());
                if let Some(t) = text {
                    r.text = if first.replace(false) { t.into() } else { String::new() };
                }
            });
        })?;
        self.put(h, g);
        Ok(())
    }
}

/// The choices of a list, with the text that shows and the value.
fn choices(pr: &Node, field: bool) -> Vec<(String, String)> {
    if field {
        let l = pr.child("w:ddList").map(|l| l.kids("w:listEntry").filter_map(|e| val(Some(e))).map(|t| (t.to_string(), t.to_string())).collect());
        return l.unwrap_or_default();
    }
    let l = pr.child("w:dropDownList").or_else(|| pr.child("w:comboBox"));
    l.map(|l| {
        l.kids("w:listItem")
            .map(|i| {
                let v = i.attr("w:value").unwrap_or("");
                (i.attr("w:displayText").unwrap_or(v).to_string(), v.to_string())
            })
            .collect()
    })
    .unwrap_or_default()
}

fn put_choices(pr: &mut Node, field: bool, l: &[(String, String)]) {
    let name = if field { "w:ddList" } else if pr.child("w:comboBox").is_some() { "w:comboBox" } else { "w:dropDownList" };
    let Some(list) = pr.child_mut(name) else { return };
    list.retain_children(|c| c.name != "w:listItem" && c.name != "w:listEntry");
    for (t, v) in l {
        list.add(if field { Node::new("w:listEntry", &[("w:val", t)]) } else { Node::new("w:listItem", &[("w:displayText", t), ("w:value", v)]) });
    }
}

impl Item {
    pub fn controls(&self, m: &mut Machine, l: Vec<u32>, n: &str, a: &Args) -> Res<Value> {
        match n {
            "count" => Ok(Value::Long(l.len() as i32)),
            "" | "item" => {
                let v = plain_at(m, a, 0, "index")?.unwrap_or_default();
                let id = |i: &u32| val(read(&self.st.control(*i).xml).child("w:sdtPr").and_then(|p| p.child("w:id"))).and_then(|v| v.parse::<i64>().ok()).map(|v| v as u32);
                let k = v.to_f64()?;
                // A number is the place in the list, a text (or a number that is too large) the ID.
                let hit = if matches!(v, Value::Text(_)) || k > l.len() as f64 { l.iter().find(|i| id(i).is_some_and(|x| f64::from(x) == k)) } else { usize::try_from(k as i64 - 1).ok().and_then(|k| l.get(k)) };
                hit.map_or_else(missing, |i| Ok(self.give(What::Control(*i))))
            }
            "add" => {
                let kind = int_at(m, a, 0, "type")?.unwrap_or(0);
                let g = match a.at(1, "range") {
                    Some(_) => self.range_arg(a, 1, "range")?,
                    None => self.st.span(&self.st.sel),
                };
                let inside = match kind {
                    0 => String::new(),
                    1 => "<w:text/>".into(),
                    3 => "<w:comboBox/>".into(),
                    4 => "<w:dropDownList/>".into(),
                    6 => "<w:date><w:dateFormat w:val=\"dd/MM/yyyy\"/></w:date>".into(),
                    8 => "<w14:checkbox><w14:checked w14:val=\"0\"/><w14:checkedState w14:val=\"2612\" w14:font=\"MS Gothic\"/><w14:uncheckedState w14:val=\"2610\" w14:font=\"MS Gothic\"/></w14:checkbox>".to_string(),
                    _ => return fail("Macros in Voffice cannot make this kind of control yet"),
                };
                let g = self.st.inside(g);
                let g = if kind == 8 { self.st.put_text(Span::at(g.s), "\u{2610}")? } else if g.empty() { self.st.put_text(g, "Click or tap here to enter text.")? } else { g };
                let used: Vec<u32> = self.st.controls_in(Span { s: 0, e: self.st.total() }).iter().filter_map(|x| id(&self.st, x.0)).collect();
                let new = (1000u32..).find(|i| !used.contains(i)).unwrap_or(1000);
                let c = Arc::new(Control { xml: format!("<w:sdtPr><w:id w:val=\"{new}\"/>{inside}</w:sdtPr>"), text: String::new(), parent: None });
                self.st.letters(&self.st.held(g), &|r, _| {
                    r.control = Some(match &r.control {
                        Some(p) => Arc::new(Control { parent: Some(p.clone()), ..(*c).clone() }),
                        None => c.clone(),
                    });
                });
                match self.st.controls_in(g).last() {
                    Some(x) => Ok(self.give(What::Control(x.0))),
                    None => missing(),
                }
            }
            _ => fault(438),
        }
    }

    /// The controls whose title or tag is a text.
    pub fn controls_with(&self, what: &str, t: &str) -> Vec<u32> {
        let all = self.st.controls_in(Span { s: 0, e: self.st.total() });
        all.into_iter().map(|x| x.0).filter(|i| val(read(&self.st.control(*i).xml).child("w:sdtPr").and_then(|p| p.child(what))).unwrap_or("") == t).collect()
    }

    pub fn control(&self, m: &mut Machine, i: u32, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let c = st.control(i);
        let r = read(&c.xml);
        let none = Node::default();
        let pr = r.child("w:sdtPr").unwrap_or(&none);
        let k = kind(pr);
        let text = |name: &str| Value::text(val(pr.child(name)).unwrap_or(""));
        let lock = val(pr.child("w:lock")).unwrap_or("");
        Ok(match n {
            "" | "range" => match st.control_span(i) {
                Some(g) => self.over(g),
                None => return missing(),
            },
            "id" => Value::Double(id(st, i).map_or(0.0, f64::from)),
            "title" => text("w:alias"),
            "tag" => text("w:tag"),
            "type" => Value::Long(k),
            "checked" => match k {
                8 => Value::Bool(on(pr.child("w14:checkbox").and_then(|b| b.child("w14:checked")))),
                _ => return fault_with(6207, "This control is no check box"),
            },
            "showingplaceholdertext" => Value::Bool(on(pr.child("w:showingPlcHdr"))),
            "multiline" => Value::Bool(pr.child("w:text").and_then(|t| t.attr("w:multiLine")).is_some_and(|v| matches!(v, "1" | "true" | "on"))),
            "temporary" => Value::Bool(on(pr.child("w:temporary"))),
            "lockcontents" => Value::Bool(matches!(lock, "contentLocked" | "sdtContentLocked")),
            "lockcontentcontrol" => Value::Bool(matches!(lock, "sdtLocked" | "sdtContentLocked")),
            "color" => Value::Long(val(pr.child("w15:color")).and_then(|c| u32::from_str_radix(c, 16).ok()).map_or(-16_777_216, to_long)),
            "datedisplayformat" => Value::text(val(pr.child("w:date").and_then(|d| d.child("w:dateFormat"))).unwrap_or("")),
            "datecalendartype" | "datestorageformat" | "datedisplaylocale" | "appearance" => self.kept(n).unwrap_or(Value::Long(0)),
            "dropdownlistentries" => {
                let l = self.give(What::Choices(Form::Control(i)));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "level" => Value::Long(i32::from(st.control_span(i).is_some_and(|g| st.with(|m| m.unit(g.s).inner() == g)))),
            "parentcontentcontrol" => match &c.parent {
                Some(p) => {
                    let all = st.controls_in(Span { s: 0, e: st.total() });
                    all.into_iter().find(|x| Arc::ptr_eq(&st.control(x.0), p)).map_or(Value::Nothing, |x| self.give(What::Control(x.0)))
                }
                None => Value::Nothing,
            },
            "setcheckedsymbol" | "setuncheckedsymbol" => {
                let code = int_at(m, a, 0, "characternumber")?.unwrap_or(0x2612) as u32 & 0xFFFF;
                let font = text_at(m, a, 1, "font")?;
                let name = if n == "setcheckedsymbol" { "w14:checkedState" } else { "w14:uncheckedState" };
                st.change_control(i, |pr| {
                    if let Some(b) = pr.child_mut("w14:checkbox") {
                        let s = b.child_or_add(name);
                        s.set_attr("w14:val", Some(&format!("{code:04X}")));
                        if let Some(f) = font {
                            s.set_attr("w14:font", Some(&f));
                        }
                    }
                });
                self.show_mark(i)?;
                Value::Empty
            }
            "setplaceholdertext" => {
                let t = text_at(m, a, 2, "text")?.unwrap_or_default();
                if on(pr.child("w:showingPlcHdr")) && !t.is_empty() {
                    if let Some(g) = st.control_span(i) {
                        st.put_text(g, &t)?;
                    }
                }
                Value::Empty
            }
            "delete" => {
                let content = match a.at(0, "deletecontents") {
                    Some(v) => truth(v)?,
                    None => false,
                };
                let g = st.control_span(i);
                if content {
                    if let Some(g) = g {
                        st.delete(g)?;
                    }
                }
                st.put_control(i, None);
                Value::Empty
            }
            "copy" | "cut" => match st.control_span(i) {
                Some(g) => self.range(m, &st.held(g), n, a)?,
                None => return missing(),
            },
            "ungroup" | "xmlmapping" | "buildingblocktype" | "repeatingsectionitems" => return fail(format!("Macros in Voffice cannot use \"ContentControl.{n}\" yet")),
            _ => return fault(438),
        })
    }

    /// The mark of a check box as its settings say it.
    fn show_mark(&self, i: u32) -> Res<()> {
        let r = read(&self.st.control(i).xml);
        let Some(pr) = r.child("w:sdtPr").filter(|p| kind(p) == 8) else { return Ok(()) };
        let mark = symbol(pr, on(pr.child("w14:checkbox").and_then(|b| b.child("w14:checked"))));
        match self.st.control_span(i) {
            Some(g) if self.st.text(g) != mark => self.st.put_text(g, &mark).map(|_| ()),
            _ => Ok(()),
        }
    }

    pub fn set_control(&self, i: u32, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let r = read(&st.control(i).xml);
        let none = Node::default();
        let pr = r.child("w:sdtPr").unwrap_or(&none);
        let lock = val(pr.child("w:lock")).unwrap_or("").to_string();
        let shut = matches!(lock.as_str(), "contentLocked" | "sdtContentLocked");
        match n {
            "title" | "tag" => {
                let t = v.to_text()?;
                st.change_control(i, |pr| set_val(pr, if n == "title" { "w:alias" } else { "w:tag" }, (!t.is_empty()).then_some(&t)));
            }
            "lockcontents" | "lockcontentcontrol" => {
                let b = truth(&v)?;
                let (a, c) = if n == "lockcontents" { (b, matches!(lock.as_str(), "sdtLocked" | "sdtContentLocked")) } else { (shut, b) };
                let new = match (a, c) {
                    (true, true) => Some("sdtContentLocked"),
                    (true, false) => Some("contentLocked"),
                    (false, true) => Some("sdtLocked"),
                    _ => None,
                };
                st.change_control(i, |pr| set_val(pr, "w:lock", new));
            }
            "temporary" => {
                let b = truth(&v)?;
                st.change_control(i, |pr| {
                    pr.retain_children(|c| c.name != "w:temporary");
                    if b {
                        pr.insert(0, Node::new("w:temporary", &[]));
                    }
                });
            }
            "multiline" => {
                let b = truth(&v)?;
                st.change_control(i, |pr| {
                    if let Some(t) = pr.child_mut("w:text") {
                        t.set_attr("w:multiLine", b.then_some("1"));
                    }
                });
            }
            // Nobody changes what is locked.
            "checked" if shut => {}
            "checked" => {
                if kind(pr) != 8 {
                    return fault_with(6207, "This control is no check box");
                }
                let b = truth(&v)?;
                st.change_control(i, |pr| {
                    if let Some(c) = pr.child_mut("w14:checkbox") {
                        c.child_or_insert(0, "w14:checked").set_attr("w14:val", Some(if b { "1" } else { "0" }));
                    }
                });
                self.show_mark(i)?;
            }
            "color" => {
                let c = v.to_i32()?;
                let t = format!("{:06X}", to_argb(c) & 0xFF_FFFF);
                st.change_control(i, |pr| match c {
                    -16_777_216 => pr.retain_children(|c| c.name != "w15:color"),
                    _ => pr.child_or_add("w15:color").set_attr("w:val", Some(&t)),
                });
            }
            "datedisplayformat" => {
                let t = v.to_text()?;
                st.change_control(i, |pr| {
                    if let Some(d) = pr.child_mut("w:date") {
                        set_val(d, "w:dateFormat", Some(&t));
                    }
                });
            }
            "range" | "" => {
                if !shut {
                    st.fill(i, &v.to_text()?)?;
                }
            }
            "type" | "id" | "showingplaceholdertext" => return fault(383),
            _ => self.keep(n, v),
        }
        Ok(())
    }

    // ---------------------------------------------------------------- lists of choices

    fn choices_of(&self, f: &Form) -> Res<Vec<(String, String)>> {
        Ok(match f {
            Form::Control(i) => read(&self.st.control(*i).xml).child("w:sdtPr").map(|p| choices(p, false)).unwrap_or_default(),
            Form::Field(h) => {
                let mut n = read(&self.st.form(h)?.0.xml);
                inner(&mut n, "w:ffData", 0).map(|d| choices(d, true)).unwrap_or_default()
            }
        })
    }

    /// The choice that a form field shows, from 0.
    fn chosen(&self, h: &Held) -> Res<usize> {
        let mut n = read(&self.st.form(h)?.0.xml);
        let l = inner(&mut n, "w:ffData", 0).and_then(|d| d.child("w:ddList").cloned()).unwrap_or_default();
        Ok(val(l.child("w:result").or_else(|| l.child("w:default"))).and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    fn put_choices(&self, f: &Form, l: &[(String, String)], chosen: Option<usize>) -> Res<()> {
        match f {
            Form::Control(i) => self.st.change_control(*i, |pr| put_choices(pr, false, l)),
            Form::Field(h) => {
                let k = chosen.unwrap_or(self.chosen(h)?);
                let k = if k < l.len() { k } else { 0 };
                let show = l.get(k).map(|x| x.0.clone()).unwrap_or_default();
                self.st.change_form(h, Some(&show), |d| {
                    put_choices(d, true, l);
                    if let Some(x) = d.child_mut("w:ddList") {
                        set_val(x, "w:result", Some(&k.to_string()));
                    }
                })?;
            }
        }
        Ok(())
    }

    pub fn choice_list(&self, m: &mut Machine, f: &Form, n: &str, a: &Args) -> Res<Value> {
        let mut l = self.choices_of(f)?;
        let field = matches!(f, Form::Field(_));
        Ok(match n {
            "count" => Value::Long(l.len() as i32),
            "" | "item" => {
                let v = plain_at(m, a, 0, "index")?.unwrap_or_default();
                let k = match &v {
                    Value::Text(t) if field => l.iter().position(|x| x.0.eq_ignore_ascii_case(t)),
                    v => usize::try_from(v.to_i64()? - 1).ok().filter(|k| *k < l.len()),
                };
                match k {
                    Some(k) => self.give(What::Choice(f.clone(), Rc::new(Cell::new(k)))),
                    None => return missing(),
                }
            }
            "add" => {
                let t = text_at(m, a, 0, if field { "name" } else { "text" })?.unwrap_or_default();
                let v = if field { None } else { text_at(m, a, 1, "value")? }.unwrap_or_else(|| t.clone());
                let at = int_at(m, a, if field { 1 } else { 2 }, "index")?.map_or(l.len(), |i| (i.max(1) as usize - 1).min(l.len()));
                if !field && l.iter().any(|x| x.1 == v) {
                    return fault_with(6215, "The list has this entry already");
                }
                if field && l.len() >= 25 {
                    return fail("The list of a form field has at most 25 entries");
                }
                l.insert(at, (t, v));
                self.put_choices(f, &l, None)?;
                self.give(What::Choice(f.clone(), Rc::new(Cell::new(at))))
            }
            "clear" => {
                self.put_choices(f, &[], None)?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    pub fn choice(&self, f: &Form, at: &Rc<Cell<usize>>, n: &str) -> Res<Value> {
        let mut l = self.choices_of(f)?;
        let k = at.get();
        let Some((t, v)) = l.get(k).cloned() else { return missing() };
        Ok(match n {
            "" | "text" | "name" => Value::text(t),
            "value" => Value::text(v),
            "index" => Value::Long(k as i32 + 1),
            "select" => {
                match f {
                    Form::Control(i) => self.st.fill(*i, &t)?,
                    Form::Field(_) => self.put_choices(f, &l, Some(k))?,
                }
                Value::Empty
            }
            "delete" => {
                l.remove(k);
                self.put_choices(f, &l, None)?;
                Value::Empty
            }
            "moveup" | "movedown" => {
                let to = if n == "moveup" { k.saturating_sub(1) } else { (k + 1).min(l.len() - 1) };
                l.swap(k, to);
                self.put_choices(f, &l, None)?;
                at.set(to);
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    pub fn set_choice(&self, f: &Form, at: &Rc<Cell<usize>>, n: &str, v: &Value) -> Res<()> {
        let mut l = self.choices_of(f)?;
        let k = at.get();
        if k >= l.len() {
            return missing();
        }
        match n {
            "text" | "name" => l[k].0 = v.to_text()?.to_string(),
            "value" => l[k].1 = v.to_text()?.to_string(),
            "index" => {
                let to = (v.to_i32()?.max(1) as usize - 1).min(l.len() - 1);
                let x = l.remove(k);
                l.insert(to, x);
                at.set(to);
            }
            _ => return fault(438),
        }
        self.put_choices(f, &l, None)
    }

    // ---------------------------------------------------------------- form fields

    fn data(&self, h: &Held) -> Res<(String, Node, String)> {
        let (code, text) = self.st.form(h)?;
        let mut n = read(&code.xml);
        Ok((code.name(), inner(&mut n, "w:ffData", 0).cloned().unwrap_or_default(), text))
    }

    pub fn form_named(&self, name: &str) -> Option<Span> {
        let st = &self.st;
        st.forms_in(Span { s: 0, e: st.total() }).into_iter().find(|g| self.data(&st.held(*g)).is_ok_and(|d| val(d.1.child("w:name")).is_some_and(|n| n.eq_ignore_ascii_case(name))))
    }

    pub fn form(&self, h: &Rc<Held>, n: &str) -> Res<Value> {
        let st = &self.st;
        let (kind, d, text) = self.data(h)?;
        let name = |k: &str| Value::text(val(d.child(k)).unwrap_or(""));
        Ok(match n {
            "" | "type" => Value::Long(match kind.as_str() {
                "FORMCHECKBOX" => 71,
                "FORMDROPDOWN" => 83,
                _ => 70,
            }),
            "name" => name("w:name"),
            "entrymacro" => name("w:entryMacro"),
            "exitmacro" => name("w:exitMacro"),
            "helptext" => name("w:helpText"),
            "statustext" => name("w:statusText"),
            "ownhelp" | "ownstatus" => Value::Bool(d.child(if n == "ownhelp" { "w:helpText" } else { "w:statusText" }).is_some()),
            "enabled" => Value::Bool(on(d.child("w:enabled"))),
            "calculateonexit" => Value::Bool(on(d.child("w:calcOnExit"))),
            "result" => match kind.as_str() {
                "FORMCHECKBOX" => Value::text(if self.ticked(&d) { "1" } else { "0" }),
                _ => Value::text(if text.chars().all(|c| c == '\u{2002}') { String::new() } else { text }),
            },
            "checkbox" => self.give(What::FormPart(h.clone(), "CheckBox")),
            "textinput" => self.give(What::FormPart(h.clone(), "TextInput")),
            "dropdown" => self.give(What::FormPart(h.clone(), "DropDown")),
            "range" => self.over(st.span(h)),
            "next" | "previous" => {
                let l = st.forms_in(Span { s: 0, e: st.total() });
                let i = l.iter().position(|g| g.s == st.span(h).s);
                let k = i.and_then(|i| if n == "next" { Some(i + 1) } else { i.checked_sub(1) });
                k.and_then(|k| l.get(k)).map_or(Value::Nothing, |g| self.give(What::Form(st.held(*g))))
            }
            "select" => {
                st.put(&st.sel, st.span(h));
                Value::Empty
            }
            "delete" => {
                st.delete(st.span(h))?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    fn ticked(&self, d: &Node) -> bool {
        let b = d.child("w:checkBox");
        on(b.and_then(|b| b.child("w:checked").or_else(|| b.child("w:default"))))
    }

    pub fn set_form(&self, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        let (kind, ..) = self.data(h)?;
        match n {
            "result" => match kind.as_str() {
                // As in Word, the box itself has the value.
                "FORMCHECKBOX" => Ok(()),
                "FORMDROPDOWN" => {
                    let f = Form::Field(h.clone());
                    let l = self.choices_of(&f)?;
                    let t = v.to_text()?;
                    match l.iter().position(|x| x.0.eq_ignore_ascii_case(&t)) {
                        Some(k) => self.put_choices(&f, &l, Some(k)),
                        None => fail("The list of the form field has no such entry"),
                    }
                }
                _ => self.st.change_form(h, Some(&v.to_text()?.replace('\r', " ")), |_| {}),
            },
            "name" | "entrymacro" | "exitmacro" | "helptext" | "statustext" => {
                let t = v.to_text()?;
                let k = ["w:name", "w:entryMacro", "w:exitMacro", "w:helpText", "w:statusText"][["name", "entrymacro", "exitmacro", "helptext", "statustext"].iter().position(|x| *x == n).unwrap_or(0)];
                self.st.change_form(h, None, |d| match t.is_empty() {
                    true => d.retain_children(|c| c.name != k),
                    // The order of the settings: the name first, then whether it works, then the macros.
                    false => d.child_or_insert(if k == "w:name" { 0 } else { 3.min(d.children.len()) }, k).set_attr("w:val", Some(&t)),
                })
            }
            "enabled" | "calculateonexit" => {
                let b = truth(&v)?;
                let k = if n == "enabled" { "w:enabled" } else { "w:calcOnExit" };
                self.st.change_form(h, None, |d| d.child_or_insert(1.min(d.children.len()), k).set_attr("w:val", Some(if b { "1" } else { "0" })))
            }
            "ownhelp" | "ownstatus" => Ok(()),
            _ => fault(438),
        }
    }

    pub fn form_part(&self, m: &mut Machine, h: &Rc<Held>, part: &str, n: &str, a: &Args) -> Res<Value> {
        let (kind, d, _) = self.data(h)?;
        let right = kind == match part {
            "CheckBox" => "FORMCHECKBOX",
            "DropDown" => "FORMDROPDOWN",
            _ => "FORMTEXT",
        };
        if matches!(n, "" | "valid") {
            return Ok(Value::Bool(right));
        }
        if !right {
            return fault_with(4120, "This form field is of another kind");
        }
        Ok(match (part, n) {
            ("CheckBox", "value") => Value::Bool(self.ticked(&d)),
            ("CheckBox", "default") => Value::Bool(on(d.child("w:checkBox").and_then(|b| b.child("w:default")))),
            ("CheckBox", "autosize") => Value::Bool(d.child("w:checkBox").is_some_and(|b| b.child("w:sizeAuto").is_some())),
            ("CheckBox", "size") => Value::Single(val(d.child("w:checkBox").and_then(|b| b.child("w:size"))).and_then(|v| v.parse::<f32>().ok()).map_or(10.0, |v| v / 2.0)),
            ("DropDown", "value") => {
                let l = self.choices_of(&Form::Field(h.clone()))?;
                Value::Long(if l.is_empty() { 0 } else { self.chosen(h)? as i32 + 1 })
            }
            ("DropDown", "default") => Value::Long(val(d.child("w:ddList").and_then(|b| b.child("w:default"))).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) + 1),
            ("DropDown", "listentries") => {
                let l = self.give(What::Choices(Form::Field(h.clone())));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            ("TextInput", "default") => Value::text(val(d.child("w:textInput").and_then(|b| b.child("w:default"))).unwrap_or("")),
            ("TextInput", "type") => Value::Long(["regular", "number", "date", "currentDate", "currentTime", "calculated"].iter().position(|t| Some(*t) == val(d.child("w:textInput").and_then(|b| b.child("w:type")))).unwrap_or(0) as i32),
            ("TextInput", "format") => Value::text(val(d.child("w:textInput").and_then(|b| b.child("w:format"))).unwrap_or("")),
            ("TextInput", "width") => Value::Long(val(d.child("w:textInput").and_then(|b| b.child("w:maxLength"))).and_then(|v| v.parse().ok()).unwrap_or(0)),
            ("TextInput", "clear") => {
                self.st.change_form(h, Some(""), |_| {})?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    pub fn set_form_part(&self, h: &Rc<Held>, part: &str, n: &str, v: Value) -> Res<()> {
        let (kind, ..) = self.data(h)?;
        match (part, n) {
            ("CheckBox", "value" | "default") if kind == "FORMCHECKBOX" => {
                let b = truth(&v)?;
                let k = if n == "value" { "w:checked" } else { "w:default" };
                let set = |d: &mut Node| d.child_or_add("w:checkBox").child_or_add(k).set_attr("w:val", Some(if b { "1" } else { "0" }));
                let text = if n == "value" { Some(if b { "\u{2612}" } else { "\u{2610}" }) } else { None };
                self.st.change_form(h, text, set)
            }
            ("DropDown", "value") if kind == "FORMDROPDOWN" => {
                let f = Form::Field(h.clone());
                let l = self.choices_of(&f)?;
                match usize::try_from(v.to_i64()? - 1).ok().filter(|k| *k < l.len()) {
                    Some(k) => self.put_choices(&f, &l, Some(k)),
                    None => missing(),
                }
            }
            ("DropDown", "default") if kind == "FORMDROPDOWN" => {
                let k = (v.to_i64()? - 1).max(0).to_string();
                self.st.change_form(h, None, |d| {
                    if let Some(l) = d.child_mut("w:ddList") {
                        set_val(l, "w:default", Some(&k));
                    }
                })
            }
            ("TextInput", "default" | "format" | "width") if kind == "FORMTEXT" => {
                let t = v.to_text()?;
                let k = ["w:default", "w:format", "w:maxLength"][["default", "format", "width"].iter().position(|x| *x == n).unwrap_or(0)];
                self.st.change_form(h, None, |d| d.child_or_add("w:textInput").child_or_add(k).set_attr("w:val", Some(&t)))
            }
            _ => fault(438),
        }
    }
}

fn id(st: &State, i: u32) -> Option<u32> {
    val(read(&st.control(i).xml).child("w:sdtPr").and_then(|p| p.child("w:id"))).and_then(|v| v.parse::<i64>().ok()).map(|v| v as u32)
}
