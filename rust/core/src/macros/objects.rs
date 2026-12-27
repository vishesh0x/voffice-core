//! Objects that belong to the language: those of class modules, Collection and Dictionary.

use super::run::{Args, Machine};
use super::syntax::{low, Type};
use super::value::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

thread_local! {
    /// Objects that nobody holds any more and whose class has a procedure for the end.
    static ENDED: RefCell<Vec<Instance>> = const { RefCell::new(Vec::new()) };
    static SOME: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn has_ended() -> bool {
    SOME.with(Cell::get)
}

pub(super) fn next_ended() -> Option<Instance> {
    ENDED.with(|e| {
        let i = e.borrow_mut().pop();
        SOME.with(|s| s.set(i.is_some() && !e.borrow().is_empty()));
        i
    })
}

/// Who wants the events of an object: its object, its module, and the name of its variable.
type Listener = (Option<Weak<Instance>>, usize, Rc<str>);

/// An object of a class module.
#[derive(Debug)]
pub(super) struct Instance {
    pub unit: usize,
    pub name: Rc<str>,
    pub slots: Vec<Slot>,
    listeners: RefCell<Vec<Listener>>,
    /// Its class has Class_Terminate, which did not run yet.
    ends: Cell<bool>,
    /// The dialog of an object of a form module.
    pub form: RefCell<Option<Rc<super::forms::Form>>>,
}

impl Instance {
    pub fn new(unit: usize, name: Rc<str>, slots: Vec<Slot>, ends: bool) -> Instance {
        Instance { unit, name, slots, listeners: RefCell::default(), ends: Cell::new(ends), form: RefCell::default() }
    }

    pub fn listen(&self, owner: Option<Rc<Instance>>, unit: usize, var: Rc<str>) {
        self.listeners.borrow_mut().push((owner.as_ref().map(Rc::downgrade), unit, var));
    }

    pub fn no_longer(&self, var: &str, unit: usize) {
        self.listeners.borrow_mut().retain(|l| l.1 != unit || &*l.2 != var);
    }

    pub fn listeners(&self) -> Vec<(Option<Rc<Instance>>, usize, Rc<str>)> {
        let l = self.listeners.borrow();
        l.iter().filter_map(|(o, u, v)| match o {
            None => Some((None, *u, v.clone())),
            Some(o) => Some((Some(o.upgrade()?), *u, v.clone())),
        }).collect()
    }

    /// Empties its variables, without its procedure for the end.
    pub fn clear(&self) {
        self.ends.set(false);
        if let Some(f) = self.form.borrow_mut().take() {
            f.kept.borrow_mut().clear();
        }
        self.slots.iter().for_each(|s| drop(s.try_borrow_mut().map(|mut v| std::mem::take(&mut *v))));
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if self.ends.replace(false) {
            let i = Instance::new(self.unit, self.name.clone(), std::mem::take(&mut self.slots), false);
            let _ = ENDED.try_with(|e| e.try_borrow_mut().map(|mut e| e.push(i)));
            let _ = SOME.try_with(|s| s.set(true));
        }
    }
}

/// The Collection of Visual Basic: a list whose items can have a name.
#[derive(Debug, Default)]
pub(super) struct Collection {
    items: Vec<(Option<Rc<str>>, Value)>,
}

impl Collection {
    pub fn values(&self) -> Vec<Value> {
        self.items.iter().map(|i| i.1.clone()).collect()
    }

    fn find(&self, k: &Value) -> Res<usize> {
        if let Value::Text(t) = k {
            let t = low(t);
            return self.items.iter().position(|i| i.0.as_ref() == Some(&t)).ok_or(Fault { number: 5, text: error_text(5).into() });
        }
        let n = k.to_i32()?;
        if n < 1 || n as usize > self.items.len() { fault(9) } else { Ok(n as usize - 1) }
    }

    pub fn get(l: &Rc<RefCell<Collection>>, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        match n {
            "" | "item" => {
                let k = m.plain(a.need(0, "index")?.clone())?;
                let l = l.borrow();
                let i = l.find(&k)?;
                Ok(l.items[i].1.clone())
            }
            "count" => Ok(Value::Long(l.borrow().items.len() as i32)),
            "add" => {
                let v = a.need(0, "item")?.copied();
                let key = match a.at(1, "key") {
                    Some(k) => match m.plain(k.clone())? {
                        Value::Text(t) => Some(low(&t)),
                        _ => return fault(13),
                    },
                    None => None,
                };
                let mut l = l.borrow_mut();
                if key.is_some() && l.items.iter().any(|i| i.0 == key) {
                    return fault(457);
                }
                let at = match (a.at(2, "before"), a.at(3, "after")) {
                    (Some(b), _) => l.find(b)?,
                    (_, Some(b)) => l.find(b)? + 1,
                    _ => l.items.len(),
                };
                l.items.insert(at, (key, v));
                Ok(Value::Empty)
            }
            "remove" => {
                let k = m.plain(a.need(0, "index")?.clone())?;
                let i = l.borrow().find(&k)?;
                let old = l.borrow_mut().items.remove(i);
                drop(old);
                Ok(Value::Empty)
            }
            "_newenum" | "newenum" => Ok(Value::Object(super::run::Obj::List(l.clone()))),
            _ => fault(438),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Text(String),
    Number(u64),
    Object(usize),
    Other,
}

/// The Dictionary of the Scripting library, which many macros use.
#[derive(Debug, Default)]
pub(super) struct Dictionary {
    items: Vec<(Value, Value)>,
    places: HashMap<Key, usize>,
    no_case: bool,
}

impl Dictionary {
    fn key(&self, v: &Value) -> Key {
        match v {
            Value::Text(t) if self.no_case => Key::Text(t.to_lowercase()),
            Value::Text(t) => Key::Text(t.to_string()),
            Value::Object(super::run::Obj::Class(i)) => Key::Object(Rc::as_ptr(i) as usize),
            Value::Object(super::run::Obj::Thing(t)) => Key::Text(t.identity()),
            v => v.to_f64().map_or(Key::Other, |n| Key::Number((n + 0.0).to_bits())),
        }
    }

    pub fn keys(&self) -> Vec<Value> {
        self.items.iter().map(|i| i.0.clone()).collect()
    }

    fn put(&mut self, k: Value, v: Value) {
        let key = self.key(&k);
        match self.places.get(&key) {
            Some(i) => self.items[*i].1 = v,
            None => {
                self.places.insert(key, self.items.len());
                self.items.push((k, v));
            }
        }
    }

    pub fn get(l: &Rc<RefCell<Dictionary>>, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let key = |m: &mut Machine| -> Res<Value> {
            let v = a.need(0, "key")?.clone();
            // A cell as a key would be the cell itself; its value is what macros mean.
            match v {
                Value::Object(super::run::Obj::Thing(_)) => m.plain(v),
                v => Ok(v),
            }
        };
        Ok(match n {
            "" | "item" => {
                let k = key(m)?;
                let mut l = l.borrow_mut();
                match l.places.get(&l.key(&k)) {
                    Some(i) => l.items[*i].1.clone(),
                    // To ask for a key that is not there makes it.
                    None => {
                        l.put(k, Value::Empty);
                        Value::Empty
                    }
                }
            }
            "exists" => {
                let k = key(m)?;
                let l = l.borrow();
                Value::Bool(l.places.contains_key(&l.key(&k)))
            }
            "count" => Value::Long(l.borrow().items.len() as i32),
            "add" => {
                let k = key(m)?;
                let mut l = l.borrow_mut();
                if l.places.contains_key(&l.key(&k)) {
                    return fault(457);
                }
                l.put(k, a.need(1, "item")?.copied());
                Value::Empty
            }
            "keys" => m_item(m, Value::list(l.borrow().keys()), a)?,
            "items" => {
                let v = Value::list(l.borrow().items.iter().map(|i| i.1.clone()).collect());
                m_item(m, v, a)?
            }
            "remove" => {
                let k = key(m)?;
                let mut l = l.borrow_mut();
                let k = l.key(&k);
                let Some(i) = l.places.remove(&k) else { return fault(32811) };
                l.items.remove(i);
                l.places.values_mut().filter(|p| **p > i).for_each(|p| *p -= 1);
                Value::Empty
            }
            "removeall" => {
                let mut l = l.borrow_mut();
                l.items.clear();
                l.places.clear();
                Value::Empty
            }
            "comparemode" => Value::Long(i32::from(l.borrow().no_case)),
            _ => return fault(438),
        })
    }

    pub fn set(l: &Rc<RefCell<Dictionary>>, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        match n {
            "" | "item" => {
                let k = a.need(0, "key")?.clone();
                let k = if let Value::Object(super::run::Obj::Thing(_)) = k { m.plain(k)? } else { k };
                l.borrow_mut().put(k, v.copied());
            }
            "key" => {
                let k = m.plain(a.need(0, "key")?.clone())?;
                let mut l = l.borrow_mut();
                let old = l.key(&k);
                let Some(i) = l.places.remove(&old) else { return fault(32811) };
                let new = l.key(&v);
                l.places.insert(new, i);
                l.items[i].0 = v;
            }
            "comparemode" => {
                let mut l = l.borrow_mut();
                if !l.items.is_empty() {
                    return fault(5);
                }
                l.no_case = v.to_type(&Type::Long)?.to_i32()? != 0;
            }
            _ => return fault(438),
        }
        Ok(())
    }
}

/// "d.Keys(0)": the values are the index of the list.
fn m_item(m: &mut Machine, v: Value, a: &Args) -> Res<Value> {
    m.item(&v, a)
}
