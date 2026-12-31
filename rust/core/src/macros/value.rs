//! The values of Basic and what the operators make of them.

use super::run::Obj;
use super::syntax::{Op2, Record, Type};
use crate::numfmt::{civil, days_from_civil};
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

thread_local! {
    /// The bytes that long texts and arrays of the running macro hold.
    static HELD: Cell<usize> = const { Cell::new(0) };
    static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    /// The rules of Visual Basic (true) or of LibreOffice Basic.
    static VBA: Cell<bool> = const { Cell::new(true) };
}

/// Errors that no macro can catch.
pub(super) const ENDED: i32 = i32::MIN;
pub(super) const STOPPED: i32 = i32::MIN + 1;

pub(super) fn set_limit(bytes: usize) {
    LIMIT.with(|l| l.set(bytes));
}

/// Whether so many more bytes are allowed.
pub(super) fn room(more: usize) -> Res<()> {
    if HELD.with(Cell::get).saturating_add(more) > LIMIT.with(Cell::get) { fault_with(STOPPED, "The macro needs too much memory") } else { Ok(()) }
}

pub(super) fn set_vba(on: bool) {
    VBA.with(|v| v.set(on));
}

pub(super) fn vba() -> bool {
    VBA.with(Cell::get)
}

/// Counts bytes for as long as it lives.
#[derive(Debug)]
struct Held(usize);

impl Held {
    fn new(n: usize) -> Held {
        HELD.with(|h| h.set(h.get().saturating_add(n)));
        Held(n)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = HELD.try_with(|h| h.set(h.get().saturating_sub(self.0)));
    }
}

/// A text that many values can share.
#[derive(Clone, Debug)]
pub(super) struct Str(Rc<(String, Held)>);

impl Deref for Str {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0 .0
    }
}
impl From<String> for Str {
    fn from(s: String) -> Str {
        let n = s.capacity();
        Str(Rc::new((s, Held::new(n))))
    }
}
impl From<&str> for Str {
    fn from(s: &str) -> Str {
        s.to_string().into()
    }
}
impl From<Rc<str>> for Str {
    fn from(s: Rc<str>) -> Str {
        s.to_string().into()
    }
}

/// An error of a macro: its number and its words.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fault {
    pub number: i32,
    pub text: String,
}

pub(super) type Res<T> = Result<T, Fault>;

pub(super) fn fault<T>(number: i32) -> Res<T> {
    Err(Fault { number, text: error_text(number).into() })
}

pub(super) fn fault_with<T>(number: i32, text: impl Into<String>) -> Res<T> {
    Err(Fault { number, text: text.into() })
}

/// The words for an error number.
pub(super) fn error_text(n: i32) -> &'static str {
    match n {
        3 => "Return without GoSub",
        5 => "Invalid procedure call or argument",
        6 => "Overflow",
        7 => "Out of memory",
        9 => "Subscript out of range",
        10 => "This array is fixed or temporarily locked",
        11 => "Division by zero",
        13 => "Type mismatch",
        14 => "Out of string space",
        20 => "Resume without error",
        28 => "Out of stack space",
        35 => "Sub or Function not defined",
        51 => "Internal error",
        52 => "Bad file name or number",
        53 => "File not found",
        62 => "Input past end of file",
        70 => "Permission denied",
        76 => "Path not found",
        91 => "Object variable or With block variable not set",
        92 => "For loop not initialized",
        93 => "Invalid pattern string",
        94 => "Invalid use of Null",
        424 => "Object required",
        429 => "ActiveX component can't create object",
        438 => "Object doesn't support this property or method",
        445 => "Object doesn't support this action",
        448 => "Named argument not found",
        449 => "Argument not optional",
        450 => "Wrong number of arguments or invalid property assignment",
        451 => "Property let procedure not defined and property get procedure did not return an object",
        457 => "This key is already associated with an element of this collection",
        1004 => "Application-defined or object-defined error",
        _ => "Application-defined or object-defined error",
    }
}

pub(super) type Slot = Rc<RefCell<Value>>;

#[derive(Debug)]
pub(super) struct Array {
    pub ty: Type,
    /// The first and the last index of each direction. Empty: it has no size yet.
    pub dims: Vec<(i32, i32)>,
    pub items: Vec<Value>,
    /// Its size cannot change.
    pub fixed: bool,
    held: Held,
}

pub(super) type ArrayRef = Rc<RefCell<Array>>;

/// The most items of an array.
const MAX_ITEMS: usize = 20_000_000;

impl Array {
    pub fn new(ty: Type, dims: Vec<(i32, i32)>, fresh: impl Fn() -> Value) -> Res<Array> {
        let mut n = 1usize;
        for (a, b) in &dims {
            let len = i64::from(*b) - i64::from(*a) + 1;
            if len < 0 {
                return fault(9);
            }
            n = n.checked_mul(len as usize).filter(|n| *n <= MAX_ITEMS).ok_or(Fault { number: 7, text: error_text(7).into() })?;
        }
        if dims.is_empty() {
            n = 0;
        }
        room(n * std::mem::size_of::<Value>())?;
        let held = Held::new(n * std::mem::size_of::<Value>());
        Ok(Array { ty, dims, items: std::iter::repeat_with(fresh).take(n).collect(), fixed: false, held })
    }

    /// A list that starts at `base`.
    pub fn list(ty: Type, base: i32, items: Vec<Value>) -> Array {
        let held = Held::new(items.len() * std::mem::size_of::<Value>());
        Array { ty, dims: vec![(base, base + items.len() as i32 - 1)], items, fixed: false, held }
    }

    /// The place of an item. The first index runs fastest.
    pub fn at(&self, index: &[i32]) -> Res<usize> {
        if index.len() != self.dims.len() || self.dims.is_empty() {
            return fault(9);
        }
        let (mut at, mut width) = (0usize, 1usize);
        for (i, (a, b)) in index.iter().zip(&self.dims) {
            if i < a || i > b {
                return fault(9);
            }
            at += (i64::from(*i) - i64::from(*a)) as usize * width;
            width *= (i64::from(*b) - i64::from(*a) + 1) as usize;
        }
        Ok(at)
    }

    pub fn copy(&self) -> Array {
        Array { ty: self.ty.clone(), dims: self.dims.clone(), items: self.items.iter().map(Value::copied).collect(), fixed: false, held: Held::new(self.held.0) }
    }

    /// New bounds that keep the items which are in both.
    pub fn resize(&mut self, dims: Vec<(i32, i32)>, fresh: impl Fn() -> Value) -> Res<()> {
        let mut new = Array::new(self.ty.clone(), dims, fresh)?;
        if self.dims.len() == new.dims.len() {
            let mut index: Vec<i32> = self.dims.iter().map(|d| d.0).collect();
            for v in self.items.drain(..) {
                if let Ok(at) = new.at(&index) {
                    new.items[at] = v;
                }
                for (i, d) in index.iter_mut().zip(&self.dims) {
                    *i += 1;
                    if *i <= d.1 {
                        break;
                    }
                    *i = d.0;
                }
            }
        }
        *self = new;
        Ok(())
    }
}

/// A value of a Type.
#[derive(Debug)]
pub(super) struct Fields {
    pub kind: Rc<Record>,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug, Default)]
pub(super) enum Value {
    #[default]
    Empty,
    Null,
    /// A value that a call left out.
    Missing,
    Nothing,
    Bool(bool),
    Byte(u8),
    Int(i16),
    Long(i32),
    LongLong(i64),
    Single(f32),
    Double(f64),
    /// In ten-thousandths.
    Currency(i64),
    /// Days from 1899-12-30.
    Date(f64),
    Text(Str),
    /// An error as a value, as in a cell.
    Error(i32),
    Array(ArrayRef),
    Object(Obj),
    Fields(Rc<RefCell<Fields>>),
}

/// The number that is nearest; a half goes to the even one.
pub(super) fn even(v: f64) -> f64 {
    v.round_ties_even()
}

fn whole_in(v: f64, low: f64, high: f64) -> Res<f64> {
    let n = even(v);
    if n >= low && n <= high { Ok(n) } else { fault(6) }
}

impl Value {
    pub fn text(s: impl Into<Str>) -> Value {
        Value::Text(s.into())
    }

    pub fn array(a: Array) -> Value {
        Value::Array(Rc::new(RefCell::new(a)))
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::array(Array::list(Type::Variant, 0, items))
    }

    pub fn whole(&self) -> Option<i64> {
        Some(match self {
            Value::Bool(b) => -i64::from(*b),
            Value::Byte(n) => i64::from(*n),
            Value::Int(n) => i64::from(*n),
            Value::Long(n) => i64::from(*n),
            Value::LongLong(n) => *n,
            _ => return None,
        })
    }

    /// The smallest kind of whole number that takes it.
    pub fn of_whole(n: i64) -> Value {
        if let Ok(n) = i16::try_from(n) { Value::Int(n) } else if let Ok(n) = i32::try_from(n) { Value::Long(n) } else { Value::LongLong(n) }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_) | Value::Nothing)
    }

    /// Arrays and values of a Type are copied when they go to another variable.
    pub fn copied(&self) -> Value {
        match self {
            Value::Array(a) if vba() => Value::array(a.borrow().copy()),
            Value::Fields(f) => {
                let f = f.borrow();
                Value::Fields(Rc::new(RefCell::new(Fields { kind: f.kind.clone(), values: f.values.iter().map(Value::copied).collect() })))
            }
            v => v.clone(),
        }
    }

    pub fn to_f64(&self) -> Res<f64> {
        Ok(match self {
            Value::Empty => 0.0,
            Value::Bool(b) => -f64::from(u8::from(*b)),
            Value::Byte(n) => f64::from(*n),
            Value::Int(n) => f64::from(*n),
            Value::Long(n) => f64::from(*n),
            Value::LongLong(n) => *n as f64,
            Value::Single(n) => f64::from(*n),
            Value::Double(n) | Value::Date(n) => *n,
            Value::Currency(n) => *n as f64 / 10_000.0,
            Value::Text(t) => match number_of(t) {
                Some(n) => n,
                // LibreOffice takes a text that is no number as 0.
                None if !vba() && t.trim().is_empty() => 0.0,
                None => return fault(13),
            },
            Value::Null => return fault(94),
            Value::Missing => return fault(449),
            Value::Nothing => return fault(91),
            Value::Error(n) if !vba() => f64::from(*n),
            _ => return fault(13),
        })
    }

    pub fn to_i64(&self) -> Res<i64> {
        match self.whole() {
            Some(n) => Ok(n),
            None => Ok(whole_in(self.to_f64()?, -9.223_372_036_854_775e18, 9.223_372_036_854_775e18)? as i64),
        }
    }

    pub fn to_i32(&self) -> Res<i32> {
        i32::try_from(self.to_i64()?).or_else(|_| fault(6))
    }

    pub fn to_bool(&self) -> Res<bool> {
        Ok(match self {
            Value::Bool(b) => *b,
            Value::Text(t) if t.eq_ignore_ascii_case("true") => true,
            Value::Text(t) if t.eq_ignore_ascii_case("false") => false,
            v => v.to_f64()? != 0.0,
        })
    }

    pub fn to_text(&self) -> Res<Str> {
        Ok(match self {
            Value::Text(t) => t.clone(),
            Value::Empty => "".into(),
            Value::Bool(b) => if *b { "True" } else { "False" }.into(),
            Value::Single(n) => number_text(f64::from(*n), 7).into(),
            Value::Double(n) => number_text(*n, 15).into(),
            Value::Currency(n) => currency_text(*n).into(),
            Value::Date(n) => date_text(*n).into(),
            Value::Null => return fault(94),
            Value::Missing => return fault(449),
            Value::Nothing => return fault(91),
            Value::Error(n) => {
                if vba() {
                    return fault(13);
                }
                format!("Error {n}").into()
            }
            v => match v.whole() {
                Some(n) => n.to_string().into(),
                None => return fault(13),
            },
        })
    }

    pub fn to_date(&self) -> Res<f64> {
        let d = match self {
            Value::Text(t) => match date_of(t).or_else(|| number_of(t)) {
                Some(d) => d,
                None => return fault(13),
            },
            v => v.to_f64()?,
        };
        if is_day(d) { Ok(d) } else { fault(6) }
    }

    /// The value as a variable of this type takes it.
    pub fn to_type(&self, ty: &Type) -> Res<Value> {
        Ok(match ty {
            Type::Variant => self.clone(),
            Type::Bool => Value::Bool(self.to_bool()?),
            Type::Byte => Value::Byte(whole_in(self.to_f64()?, 0.0, 255.0)? as u8),
            Type::Int => match self {
                Value::Int(_) => self.clone(),
                _ => Value::Int(whole_in(self.to_f64()?, -32_768.0, 32_767.0)? as i16),
            },
            Type::Long => match self {
                Value::Long(_) => self.clone(),
                _ => Value::Long(whole_in(self.to_f64()?, -2_147_483_648.0, 2_147_483_647.0)? as i32),
            },
            Type::LongLong => Value::LongLong(self.to_i64()?),
            Type::Single => {
                let n = self.to_f64()? as f32;
                if !n.is_finite() {
                    return fault(6);
                }
                Value::Single(n)
            }
            Type::Double => Value::Double(self.to_f64()?),
            Type::Currency => match self {
                Value::Currency(_) => self.clone(),
                _ => Value::Currency(whole_in(self.to_f64()? * 10_000.0, -9.223_372_036_854_775e18, 9.223_372_036_854_775e18)? as i64),
            },
            Type::Date => Value::Date(self.to_date()?),
            Type::Text => Value::Text(self.to_text()?),
            Type::Fixed(n) => {
                let t = self.to_text()?;
                let mut s: String = t.chars().take(*n as usize).collect();
                s.extend(std::iter::repeat_n(' ', (*n as usize).saturating_sub(s.chars().count())));
                Value::text(s)
            }
            Type::Object | Type::Named(_) => match self {
                Value::Object(_) | Value::Nothing | Value::Fields(_) => self.clone(),
                Value::Empty if !vba() => Value::Nothing,
                Value::LongLong(_) | Value::Long(_) | Value::Int(_) if matches!(ty, Type::Named(_)) => self.clone(),
                _ => return fault(if matches!(ty, Type::Object) { 424 } else { 13 }),
            },
        })
    }

    /// The name of its type, as TypeName gives it. Objects have their own names.
    pub fn type_name(&self) -> String {
        match self {
            Value::Empty => "Empty",
            Value::Null => "Null",
            Value::Missing => "Error",
            Value::Nothing => if vba() { "Nothing" } else { "Object" },
            Value::Bool(_) => "Boolean",
            Value::Byte(_) => "Byte",
            Value::Int(_) => "Integer",
            Value::Long(_) => "Long",
            Value::LongLong(_) => "LongLong",
            Value::Single(_) => "Single",
            Value::Double(_) => "Double",
            Value::Currency(_) => "Currency",
            Value::Date(_) => "Date",
            Value::Text(_) => "String",
            Value::Error(_) => "Error",
            Value::Array(a) => return format!("{}()", type_word(&a.borrow().ty)),
            Value::Object(o) => return o.type_name(),
            Value::Fields(_) if !vba() => "Object",
            Value::Fields(f) => return f.borrow().kind.name.to_string(),
        }
        .into()
    }

    pub fn var_type(&self) -> i32 {
        match self {
            Value::Empty => 0,
            Value::Null => 1,
            Value::Int(_) => 2,
            Value::Long(_) => 3,
            Value::Single(_) => 4,
            Value::Double(_) => 5,
            Value::Currency(_) => 6,
            Value::Date(_) => 7,
            Value::Text(_) => 8,
            Value::Nothing | Value::Object(_) => 9,
            Value::Error(_) | Value::Missing => 10,
            Value::Bool(_) => 11,
            Value::Byte(_) => 17,
            Value::LongLong(_) => 20,
            Value::Fields(_) => 36,
            Value::Array(a) => 8192 + match a.borrow().ty {
                Type::Int => 2,
                Type::Long => 3,
                Type::Single => 4,
                Type::Double => 5,
                Type::Currency => 6,
                Type::Date => 7,
                Type::Text | Type::Fixed(_) => 8,
                Type::Object => 9,
                Type::Bool => 11,
                Type::Byte => 17,
                Type::LongLong => 20,
                _ => 12,
            },
        }
    }
}

pub(super) fn type_word(t: &Type) -> &str {
    match t {
        Type::Variant => "Variant",
        Type::Bool => "Boolean",
        Type::Byte => "Byte",
        Type::Int => "Integer",
        Type::Long => "Long",
        Type::LongLong => "LongLong",
        Type::Single => "Single",
        Type::Double => "Double",
        Type::Currency => "Currency",
        Type::Date => "Date",
        Type::Text | Type::Fixed(_) => "String",
        Type::Object => "Object",
        Type::Named(n) => n,
    }
}

// ---------------------------------------------------------------- numbers and dates as text

/// A number with up to `digits` digits. Visual Basic writes 1/30 as 3.33333333333333E-02: it never writes more than that many
/// places after the point.
pub(super) fn number_text(v: f64, digits: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if !v.is_finite() {
        return if v.is_nan() { "NaN" } else if v > 0.0 { "1.#INF" } else { "-1.#INF" }.into();
    }
    let s = format!("{:.*e}", digits - 1, v);
    let Some((m, e)) = s.split_once('e') else { return s };
    let e: i32 = e.parse().unwrap_or(0);
    let sign = if v < 0.0 { "-" } else { "" };
    let m: String = m.chars().filter(char::is_ascii_digit).collect();
    let m = m.trim_end_matches('0');
    let places = m.len() as i32 - 1 - e;
    if e >= digits as i32 || if vba() { places > digits as i32 } else { e < -5 && places > digits as i32 } {
        let rest = if m.len() > 1 { format!(".{}", &m[1..]) } else { String::new() };
        return format!("{sign}{}{rest}E{}{:02}", &m[..1], if e < 0 { '-' } else { '+' }, e.abs());
    }
    if e < 0 {
        return format!("{sign}0.{}{m}", "0".repeat((-e - 1) as usize));
    }
    let e = e as usize + 1;
    if m.len() <= e { format!("{sign}{m}{}", "0".repeat(e - m.len())) } else { format!("{sign}{}.{}", &m[..e], &m[e..]) }
}

fn currency_text(n: i64) -> String {
    let (a, sign) = (n.unsigned_abs(), if n < 0 { "-" } else { "" });
    let s = format!("{sign}{}.{:04}", a / 10_000, a % 10_000);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The parts of a date: year, month, day, hour, minute, second, and the number of the day.
pub(super) fn parts(v: f64) -> (i64, i64, i64, i64, i64, i64, i64) {
    // The time of a day before 1899-12-30 also counts forwards.
    let mut day = v.trunc() as i64;
    let mut secs = (v.fract().abs() * 86_400.0).round() as i64;
    if secs >= 86_400 {
        (day, secs) = (day + 1, 0);
    }
    let (y, m, d) = civil(day + days_from_civil(1899, 12, 30));
    (y, m, d, secs / 3600, secs / 60 % 60, secs % 60, day)
}

pub(super) fn day_of(y: i64, m: i64, d: i64) -> f64 {
    let m0 = m - 1;
    let (y, m) = (y + m0.div_euclid(12), m0.rem_euclid(12) + 1);
    (days_from_civil(y, m, 1) + d - 1 - days_from_civil(1899, 12, 30)) as f64
}

/// Puts a time to a day; before 1899-12-30 the time goes the other way.
pub(super) fn with_time(day: f64, time: f64) -> f64 {
    if day < 0.0 { day - time } else { day + time }
}

pub(super) fn date_text(v: f64) -> String {
    let (y, m, d, h, min, s, day) = parts(v);
    let date = format!("{d:02}/{m:02}/{y:04}");
    let time = format!("{h:02}:{min:02}:{s:02}");
    match (day, h + min + s) {
        (0, _) => time,
        (_, 0) => date,
        _ => format!("{date} {time}"),
    }
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month_of(w: &str) -> Option<i64> {
    (w.len() >= 3).then(|| MONTHS.iter().position(|m| m.starts_with(w))).flatten().map(|m| m as i64 + 1)
}

/// A time ("5:30", "17:30:10", "5:30 PM", "5 pm").
fn time_of(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    let (body, half) = match s.strip_suffix("am").or(s.strip_suffix("a.m.")) {
        Some(b) => (b, Some(0.0)),
        None => match s.strip_suffix("pm").or(s.strip_suffix("p.m.")) {
            Some(b) => (b, Some(12.0)),
            None => (s.as_str(), None),
        },
    };
    let p: Vec<f64> = body.trim().split(':').map(|x| x.trim().parse::<f64>().ok().filter(|v| *v >= 0.0)).collect::<Option<_>>()?;
    let (mut h, m, sec) = match (p.as_slice(), half) {
        ([h], Some(_)) => (*h, 0.0, 0.0),
        ([h, m], _) => (*h, *m, 0.0),
        ([h, m, s], _) => (*h, *m, *s),
        _ => return None,
    };
    if let Some(add) = half {
        if !(1.0..=12.0).contains(&h) && h != 0.0 {
            return None;
        }
        h = h % 12.0 + add;
    }
    (h < 24.0 && m < 60.0 && sec < 60.0).then_some((h * 3600.0 + m * 60.0 + sec) / 86_400.0)
}

/// A date in a text, the day first ("26/12/2026", "26 Dec 2026", "2026-12-26 10:30"). When the second number is above 12, the
/// month stands first.
pub(super) fn date_of(s: &str) -> Option<f64> {
    dated(s, true)
}

/// A date between two "#": the month first, as Visual Basic writes it.
pub(super) fn date_of_literal(s: &str) -> Option<f64> {
    dated(s, false)
}

fn dated(s: &str, day_first: bool) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || !s.is_ascii() {
        return None;
    }
    if let Some(t) = time_of(s) {
        return Some(t);
    }
    // The time stands after the date.
    let split = s.find(':').map(|i| s[..i].trim_end_matches(|c: char| c.is_ascii_digit()).len());
    let (date, time) = match split {
        Some(i) if i > 0 => (s[..i].trim_end_matches([' ', 'T']), time_of(&s[i..])?),
        Some(_) => return None,
        None => (s, 0.0),
    };
    let low = date.to_ascii_lowercase();
    let words: Vec<&str> = low.split(['/', '-', ' ', ',', '.']).filter(|w| !w.is_empty()).collect();
    let words: Vec<&str> = if words.len() == 4 && words[0].parse::<i64>().is_err() { words[1..].to_vec() } else { words };
    let num = |w: &str| w.parse::<i64>().ok().filter(|n| *n >= 0 && w.len() <= 4);
    let this = || parts(now()).0;
    let year = |w: &str| num(w).map(|y| if w.len() > 2 { y } else if y < 30 { 2000 + y } else { 1900 + y });
    let (y, m, d) = match words.as_slice() {
        [a, b, c] => {
            if let Some(m) = month_of(b) {
                // 26 Dec 2026, 2026 Dec 26
                if a.len() > 2 { (year(a)?, m, num(c)?) } else { (year(c)?, m, num(a)?) }
            } else if let Some(m) = month_of(a) {
                (year(c)?, m, num(b)?)
            } else if a.len() > 2 {
                (num(a)?, num(b)?, num(c)?)
            } else {
                let (x, z) = (num(a)?, num(b)?);
                let (d, m) = if (day_first && z <= 12) || x > 12 { (x, z) } else { (z, x) };
                (year(c)?, m, d)
            }
        }
        [a, b] => {
            if let Some(m) = month_of(b) {
                if a.len() > 2 { (year(a)?, m, 1) } else { (this(), m, num(a)?) }
            } else if let Some(m) = month_of(a) {
                let n = num(b)?;
                if n > 31 { (n, m, 1) } else { (this(), m, n) }
            } else if date.contains('.') {
                return None;
            } else {
                let (x, z) = (num(a)?, num(b)?);
                if z > 31 {
                    (z, x, 1)
                } else {
                    let (d, m) = if (day_first && z <= 12) || x > 12 { (x, z) } else { (z, x) };
                    (this(), m, d)
                }
            }
        }
        _ => return None,
    };
    if !(1..=12).contains(&m) || d < 1 || !(100..=9999).contains(&y) {
        return None;
    }
    let v = day_of(y, m, d);
    // 31 February is no date.
    (parts(v).1 == m).then(|| with_time(v, time))
}

/// The time now, in days from 1899-12-30.
pub(super) fn now() -> f64 {
    crate::numfmt::now() - days_from_civil(1899, 12, 30) as f64
}

/// The number that a whole text is.
pub(super) fn number_of(s: &str) -> Option<f64> {
    let t = s.trim();
    let b = t.as_bytes();
    if b.first() == Some(&b'&') {
        return amp_number(t).map(|n| n as f64);
    }
    // Brackets make it negative, and a sign can stand after it.
    if let Some(x) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        return number_of(x).filter(|n| *n >= 0.0).map(|n| -n);
    }
    let t = t.trim_start_matches(['$', '\u{20b9}', '\u{20ac}', '\u{a3}', '\u{a5}']).trim_start();
    let t = if let Some(x) = t.strip_prefix("-$").or(t.strip_prefix("-\u{20b9}")) { format!("-{x}") } else { t.to_string() };
    // Visual Basic allows spaces after the sign.
    let t = match t.strip_prefix(['+', '-']) {
        Some(x) if vba() && x.starts_with(' ') => format!("{}{}", &t[..1], x.trim_start()),
        _ => t,
    };
    // The sign can also stand at the end.
    let t = match t.strip_suffix('-') {
        Some(x) if !x.starts_with(['-', '+']) => format!("-{}", x.trim_end()),
        _ => t,
    };
    let ok = !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b',' | b'+' | b'-' | b'e' | b'E' | b'd' | b'D')) && t.bytes().any(|c| c.is_ascii_digit());
    if !ok || t.starts_with(',') {
        return None;
    }
    t.replace(',', "").replace(['d', 'D'], "e").parse::<f64>().ok().filter(|n| n.is_finite())
}

/// "&H1F" and "&O17". Four digits are an Integer, so that &HFFFF is -1.
pub(super) fn amp_number(t: &str) -> Option<i64> {
    let (radix, digits) = match t.as_bytes().get(1)? {
        b'h' | b'H' => (16, t.get(2..)?),
        b'o' | b'O' => (8, t.get(2..)?),
        _ => (8, t.get(1..)?),
    };
    let long = digits.ends_with('&');
    let n = u64::from_str_radix(digits.trim_end_matches(['&', '%', '^']), radix).ok()?;
    Some(if n <= 0xFFFF && !long { i64::from(n as u16 as i16) } else if n <= 0xFFFF_FFFF { i64::from(n as u32 as i32) } else { n as i64 })
}

// ---------------------------------------------------------------- the operators

/// The order in which the kinds of numbers take over.
fn rank(v: &Value) -> Option<u8> {
    Some(match v {
        Value::Byte(_) => 1,
        Value::Empty | Value::Bool(_) | Value::Int(_) => 2,
        Value::Long(_) => 3,
        Value::LongLong(_) => 4,
        Value::Single(_) => 5,
        Value::Double(_) | Value::Text(_) => 6,
        Value::Currency(_) => 7,
        Value::Date(_) => 8,
        Value::Error(_) if !vba() => 3,
        _ => return None,
    })
}

fn finite(v: f64) -> Res<Value> {
    if v.is_finite() { Ok(Value::Double(v)) } else { fault(6) }
}

/// Whether a number can be a date: the years 100 to 9999, and in LibreOffice -32768 to 32767.
fn is_day(v: f64) -> bool {
    if vba() { (-657_434.0..2_958_466.0).contains(&v) } else { v.abs() < 12_000_000.0 }
}

/// A date when the number can be one.
fn as_date(v: f64) -> Res<Value> {
    if is_day(v) { Ok(Value::Date(v)) } else { fault(6) }
}

pub(super) fn arithmetic(op: Op2, a: &Value, b: &Value) -> Res<Value> {
    use Op2::*;
    // Whole numbers, which most macros use for counting.
    if let (Value::Int(_) | Value::Long(_), Value::Int(_) | Value::Long(_)) = (a, b) {
        if let (Some(x), Some(y)) = (a.whole(), b.whole()) {
            let n = match op {
                Add => Some(x + y),
                Sub => Some(x - y),
                Mul => Some(x * y),
                _ => None,
            };
            if let Some(n) = n {
                let long = matches!(a, Value::Long(_)) || matches!(b, Value::Long(_));
                return Ok(match i32::try_from(n) {
                    Ok(n) if long => Value::Long(n),
                    Ok(_) => Value::of_whole(n),
                    // A result that is too large goes on as the next kind, as it does for a Variant.
                    Err(_) => Value::Double(n as f64),
                });
            }
        }
    }
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        return Ok(Value::Null);
    }
    if let (Add, Value::Text(x), Value::Text(y)) = (op, a, b) {
        return joined(x, y);
    }
    // In LibreOffice Basic "Test" + 6 is a text.
    if let (Add, Value::Text(x), false, false) = (op, a, vba(), matches!(b, Value::Empty | Value::Missing | Value::Nothing | Value::Object(_) | Value::Array(_) | Value::Fields(_) | Value::Error(_))) {
        return joined(x, &b.to_text()?);
    }
    let (Some(ra), Some(rb)) = (rank(a), rank(b)) else {
        let is = |k: fn(&Value) -> bool| k(a) || k(b);
        return fault(if is(|v| matches!(v, Value::Missing)) { 449 } else if is(|v| matches!(v, Value::Nothing)) { 91 } else { 13 });
    };
    match op {
        Pow => {
            let (x, y) = (a.to_f64()?, b.to_f64()?);
            if x < 0.0 && y.fract() != 0.0 || x == 0.0 && y < 0.0 { fault(5) } else { finite(x.powf(y)) }
        }
        Div => {
            let (x, y) = (a.to_f64()?, b.to_f64()?);
            if y == 0.0 {
                return fault(if x == 0.0 && vba() { 6 } else { 11 });
            }
            if ra.max(rb) == 5 && ra.min(rb) <= 2 || ra == 5 && rb == 5 { Ok(Value::Single((x / y) as f32)) } else { finite(x / y) }
        }
        IntDiv | Mod => {
            let (x, y) = (a.to_i64()?, b.to_i64()?);
            if y == 0 {
                return fault(11);
            }
            let n = if op == IntDiv { x.checked_div(y) } else { x.checked_rem(y) };
            let n = n.map_or_else(|| fault(6), Ok)?;
            Ok(if ra.max(rb) <= 2 { Value::of_whole(n) } else if let Ok(n) = i32::try_from(n) { Value::Long(n) } else { Value::LongLong(n) })
        }
        _ => {
            let r = ra.max(rb);
            let calc = |x: f64, y: f64| match op {
                Add => x + y,
                Sub => x - y,
                _ => x * y,
            };
            match r {
                1..=4 => {
                    let (x, y) = (a.to_i64()?, b.to_i64()?);
                    let n = match op {
                        Add => x.checked_add(y),
                        Sub => x.checked_sub(y),
                        _ => x.checked_mul(y),
                    };
                    Ok(match n {
                        Some(n) if r == 1 && (0..=255).contains(&n) => Value::Byte(n as u8),
                        Some(n) if r <= 2 => Value::of_whole(n),
                        Some(n) => i32::try_from(n).map_or(Value::LongLong(n), |n| if r == 3 { Value::Long(n) } else { Value::LongLong(i64::from(n)) }),
                        None => Value::Double(calc(x as f64, y as f64)),
                    })
                }
                // A Long has more digits than a Single.
                5 if ra.min(rb) <= 2 || ra == rb => {
                    let n = calc(a.to_f64()?, b.to_f64()?) as f32;
                    if n.is_finite() { Ok(Value::Single(n)) } else { fault(6) }
                }
                7 if op == Mul && ra.min(rb) >= 5 && ra != rb => finite(calc(a.to_f64()?, b.to_f64()?)),
                7 => {
                    let (x, y) = (a.to_type(&Type::Currency)?, b.to_type(&Type::Currency)?);
                    let (Value::Currency(x), Value::Currency(y)) = (x, y) else { return fault(13) };
                    let n = match op {
                        Add => x.checked_add(y),
                        Sub => x.checked_sub(y),
                        _ => {
                            let p = i128::from(x) * i128::from(y);
                            let (q, rest) = (p.div_euclid(10_000), p.rem_euclid(10_000));
                            let up = rest > 5_000 || rest == 5_000 && q % 2 != 0;
                            i64::try_from(q + i128::from(up)).ok()
                        }
                    };
                    n.map_or_else(|| fault(6), |n| Ok(Value::Currency(n)))
                }
                8 => {
                    let v = calc(a.to_f64()?, b.to_f64()?);
                    if ra == rb || op == Mul { finite(v) } else { as_date(v) }
                }
                _ => finite(calc(a.to_f64()?, b.to_f64()?)),
            }
        }
    }
}

/// Two texts together.
pub(super) fn joined(a: &Str, b: &Str) -> Res<Value> {
    room(a.len() + b.len())?;
    let mut s = String::with_capacity(a.len() + b.len());
    s.push_str(a);
    s.push_str(b);
    Ok(Value::text(s))
}

pub(super) fn join(a: &Value, b: &Value) -> Res<Value> {
    let part = |v: &Value| if matches!(v, Value::Null) { Ok("".into()) } else { v.to_text() };
    if matches!((a, b), (Value::Null, Value::Null)) {
        return Ok(Value::Null);
    }
    joined(&part(a)?, &part(b)?)
}

pub(super) fn text_order(a: &str, b: &str, no_case: bool) -> std::cmp::Ordering {
    if no_case { a.to_lowercase().cmp(&b.to_lowercase()) } else { a.cmp(b) }
}

/// The order of two values. None: one of them is Null.
pub(super) fn order(a: &Value, b: &Value, no_case: bool) -> Res<Option<std::cmp::Ordering>> {
    use std::cmp::Ordering;
    if let (Some(x), Some(y)) = (a.whole(), b.whole()) {
        return Ok(Some(x.cmp(&y)));
    }
    let numbers = |x: f64, y: f64| Ok(Some(x.partial_cmp(&y).unwrap_or(Ordering::Equal)));
    match (a, b) {
        (Value::Null, _) | (_, Value::Null) => Ok(None),
        (Value::Text(x), Value::Text(y)) => Ok(Some(text_order(x, y, no_case))),
        (Value::Text(x), Value::Empty) => Ok(Some(x.len().cmp(&0))),
        (Value::Empty, Value::Text(y)) => Ok(Some(0.cmp(&y.len()))),
        (Value::Error(x), Value::Error(y)) => Ok(Some(x.cmp(y))),
        (Value::Date(x), Value::Text(y)) => match date_of(y).or_else(|| number_of(y)) {
            Some(y) => numbers(*x, y),
            None => Ok(Some(Ordering::Less)),
        },
        (Value::Text(_), Value::Date(_)) => Ok(order(b, a, no_case)?.map(Ordering::reverse)),
        // A number is before all texts that are no numbers.
        (x, Value::Text(y)) if rank(x).is_some() => match number_of(y) {
            Some(y) => numbers(x.to_f64()?, y),
            None => match x {
                Value::Bool(x) => Ok(Some(text_order(if *x { "True" } else { "False" }, y, no_case))),
                _ => Ok(Some(Ordering::Less)),
            },
        },
        (Value::Text(_), y) if rank(y).is_some() => Ok(order(b, a, no_case)?.map(Ordering::reverse)),
        (Value::Currency(x), Value::Currency(y)) => Ok(Some(x.cmp(y))),
        // 0.1 as a Single is the same as 0.1 as a Double only in seven digits.
        _ => numbers(a.to_f64()?, b.to_f64()?),
    }
}

pub(super) fn compare(op: Op2, a: &Value, b: &Value, no_case: bool) -> Res<Value> {
    let Some(o) = order(a, b, no_case)? else { return Ok(Value::Null) };
    Ok(Value::Bool(match op {
        Op2::Eq => o.is_eq(),
        Op2::Ne => o.is_ne(),
        Op2::Lt => o.is_lt(),
        Op2::Gt => o.is_gt(),
        Op2::Le => o.is_le(),
        _ => o.is_ge(),
    }))
}

/// And, Or and the like: on all bits of whole numbers.
pub(super) fn bits(op: Op2, a: &Value, b: &Value) -> Res<Value> {
    let value = |v: &Value| -> Res<Option<i64>> {
        Ok(match v {
            Value::Null => None,
            Value::Text(t) if t.eq_ignore_ascii_case("true") => Some(-1),
            Value::Text(t) if t.eq_ignore_ascii_case("false") => Some(0),
            v => Some(v.to_i64()?),
        })
    };
    let (x, y) = (value(a)?, value(b)?);
    let n = match (op, x, y) {
        // False And Null is False; True Or Null is True.
        (Op2::And, Some(0), None) | (Op2::And, None, Some(0)) => 0,
        (Op2::Or, Some(-1), None) | (Op2::Or, None, Some(-1)) => -1,
        (_, None, _) | (_, _, None) => return Ok(Value::Null),
        (Op2::And, Some(x), Some(y)) => x & y,
        (Op2::Or, Some(x), Some(y)) => x | y,
        (Op2::Xor, Some(x), Some(y)) => x ^ y,
        (Op2::Eqv, Some(x), Some(y)) => !(x ^ y),
        (_, Some(x), Some(y)) => !x | y,
    };
    let truth = |v: &Value| matches!(v, Value::Bool(_) | Value::Null);
    Ok(if truth(a) && truth(b) { Value::Bool(n != 0) } else if matches!((a, b), (Value::Int(_) | Value::Bool(_) | Value::Byte(_), Value::Int(_) | Value::Bool(_) | Value::Byte(_))) { Value::Int(n as i16) } else { i32::try_from(n).map_or(Value::LongLong(n), Value::Long) })
}

pub(super) fn not(a: &Value) -> Res<Value> {
    Ok(match a {
        Value::Null => Value::Null,
        Value::Bool(b) => Value::Bool(!b),
        Value::Byte(b) => Value::Byte(!b),
        Value::Empty => Value::Int(-1),
        Value::Text(t) if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") => Value::Bool(!a.to_bool()?),
        Value::Int(n) => Value::Int(!n),
        v => {
            let n = !v.to_i64()?;
            i32::try_from(n).map_or(Value::LongLong(n), Value::Long)
        }
    })
}

pub(super) fn negative(a: &Value) -> Res<Value> {
    Ok(match a {
        Value::Null => Value::Null,
        Value::Double(n) => Value::Double(-n),
        Value::Single(n) => Value::Single(-n),
        Value::Date(n) => Value::Date(-n),
        Value::Currency(n) => Value::Currency(-n),
        Value::Text(_) => Value::Double(-a.to_f64()?),
        Value::Bool(_) | Value::Byte(_) | Value::Empty | Value::Int(_) => Value::of_whole(-a.to_i64()?),
        v => {
            let n = v.to_i64()?.checked_neg().map_or_else(|| fault(6), Ok)?;
            i32::try_from(n).map_or(Value::LongLong(n), Value::Long)
        }
    })
}

/// The pattern of Like: "?" one sign, "*" any signs, "#" a digit, "[a-z]" and "[!a-z]" one of a list.
pub(super) fn like(text: &str, pattern: &str, no_case: bool) -> Res<bool> {
    let cut = |s: &str| -> Vec<char> { if no_case { s.to_lowercase().chars().collect() } else { s.chars().collect() } };
    let (t, p) = (cut(text), cut(pattern));
    // One sign of the pattern: whether `c` fits, and where the next one starts.
    let one = |at: usize, c: Option<char>| -> Res<(bool, usize)> {
        Ok(match p[at] {
            '?' => (c.is_some(), at + 1),
            '#' => (c.is_some_and(|c| c.is_ascii_digit()), at + 1),
            '[' => {
                let Some(len) = p[at + 1..].iter().position(|c| *c == ']') else { return fault(93) };
                let list = &p[at + 1..at + 1 + len];
                let next = at + len + 2;
                let (no, list) = match list {
                    ['!', rest @ ..] if !rest.is_empty() => (true, rest),
                    l => (false, l),
                };
                let Some(c) = c else { return Ok((false, next)) };
                let mut found = false;
                let mut i = 0;
                while i < list.len() {
                    if i + 2 < list.len() && list[i + 1] == '-' {
                        if list[i] > list[i + 2] {
                            return fault(93);
                        }
                        found |= (list[i]..=list[i + 2]).contains(&c);
                        i += 3;
                    } else {
                        found |= list[i] == c;
                        i += 1;
                    }
                }
                (found != no, next)
            }
            x => (c == Some(x), at + 1),
        })
    };
    let (mut i, mut k) = (0, 0);
    // The last "*", and the text where it stopped.
    let mut star: Option<(usize, usize)> = None;
    loop {
        if k < p.len() && p[k] == '*' {
            star = Some((k + 1, i));
            k += 1;
            continue;
        }
        if k >= p.len() {
            if i >= t.len() {
                return Ok(true);
            }
        } else if p[k] == '[' && p.get(k + 1) == Some(&']') {
            // An empty list is nothing.
            k += 2;
            continue;
        } else {
            let (fits, next) = one(k, t.get(i).copied())?;
            if fits {
                (i, k) = (i + 1, next);
                continue;
            }
        }
        match star {
            Some((after, from)) if from < t.len() => {
                star = Some((after, from + 1));
                (i, k) = (from + 1, after);
            }
            _ => return Ok(false),
        }
    }
}

