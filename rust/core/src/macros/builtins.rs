//! The functions and constants of the language.

use super::run::{no_files, Args, Machine, Obj};
use super::syntax::Type;
use super::value::*;
use super::{Answer, Buttons, Message, Sign};

/// All names, in alphabetical order.
const NAMES: &[&str] = &[
    "abs", "array", "asc", "ascw", "atn", "beep", "cbool", "cbyte", "ccur", "cdate", "cdbl", "cdec", "chdir", "chdrive", "choose", "chr", "chrw", "cint", "clng", "clnglng", "clngptr", "cos", "createobject",
    "createunostruct", "csng", "cstr", "curdir", "cvar", "cvdate", "cverr", "date", "dateadd", "datediff", "datepart", "date$", "time$", "dateserial", "datevalue", "day", "ddb", "debug", "dir", "doevents", "environ",
    "eof", "eqv", "erl", "err", "error", "exp", "fileattr", "filecopy", "filedatetime", "fileexists", "filelen", "filter", "fix", "format", "formatcurrency", "formatdatetime", "formatnumber",
    "formatpercent", "freefile", "fv", "getattr", "getobject", "getsystemticks", "hasunointerfaces", "hex", "hour", "iif", "input", "inputbox", "instr", "instrrev", "int", "ipmt", "irr", "isarray", "isdate", "isempty",
    "iserror", "ismissing", "isnull", "isnumeric", "isobject", "isunostruct", "join", "kill", "lbound", "lcase", "left", "len", "load", "unload", "lenb", "loc", "lof", "log", "ltrim", "mid", "minute", "mirr", "mkdir",
    "month", "monthname", "msgbox", "now", "nper", "npv", "oct", "partition", "pmt", "ppmt", "pv", "qbcolor", "randomize", "rate", "red", "green", "blue", "replace", "rgb", "right", "rmdir",
    "rnd", "round", "rtrim", "second", "seek", "sendkeys", "setattr", "sgn", "shell", "sin", "sln", "space", "split", "sqr", "str", "strcomp", "strconv", "string", "strreverse", "switch", "syd",
    "tab", "tan", "time", "timer", "timeserial", "timevalue", "trim", "typename", "ubound", "ucase", "val", "vartype", "wait", "weekday", "weekdayname", "year", "erlline", "spc", "pi", "cdatetoiso", "cdatefromiso",
    "equalunoobjects", "objptr", "strptr", "varptr", "imestatus", "appactivate", "savesetting", "getsetting", "deletesetting", "getallsettings", "instrb", "midb", "callbyname", "frac", "getguitype", "getguiversion", "getsolarversion", "getpathseparator", "getsystemtype", "twipsperpixelx", "twipsperpixely", "compatibilitymode", "dimarray", "typelen", "converttourl", "convertfromurl", "leftb", "rightb", "ascb", "chrb",
];

const CONSTANTS: &[(&str, i32)] = &[
    ("vbokonly", 0), ("vbokcancel", 1), ("vbabortretryignore", 2), ("vbyesnocancel", 3), ("vbyesno", 4), ("vbretrycancel", 5),
    ("vbcritical", 16), ("vbquestion", 32), ("vbexclamation", 48), ("vbinformation", 64),
    ("vbdefaultbutton1", 0), ("vbdefaultbutton2", 256), ("vbdefaultbutton3", 512), ("vbdefaultbutton4", 768), ("vbapplicationmodal", 0), ("vbsystemmodal", 4096),
    ("vbmsgboxhelpbutton", 16384), ("vbmsgboxsetforeground", 65536), ("vbmsgboxright", 524288), ("vbmsgboxrtlreading", 1048576),
    ("vbok", 1), ("vbcancel", 2), ("vbabort", 3), ("vbretry", 4), ("vbignore", 5), ("vbyes", 6), ("vbno", 7),
    ("vbbinarycompare", 0), ("vbtextcompare", 1), ("vbdatabasecompare", 2), ("vbusecompareoption", -1),
    ("vbuppercase", 1), ("vblowercase", 2), ("vbpropercase", 3), ("vbwide", 4), ("vbnarrow", 8), ("vbkatakana", 16), ("vbhiragana", 32), ("vbunicode", 64), ("vbfromunicode", 128),
    ("vbusesystem", 0), ("vbusesystemdayofweek", 0), ("vbsunday", 1), ("vbmonday", 2), ("vbtuesday", 3), ("vbwednesday", 4), ("vbthursday", 5), ("vbfriday", 6), ("vbsaturday", 7),
    ("vbfirstjan1", 1), ("vbfirstfourdays", 2), ("vbfirstfullweek", 3),
    ("vbgeneraldate", 0), ("vblongdate", 1), ("vbshortdate", 2), ("vblongtime", 3), ("vbshorttime", 4),
    ("vbempty", 0), ("vbnull", 1), ("vbinteger", 2), ("vblong", 3), ("vbsingle", 4), ("vbdouble", 5), ("vbcurrency", 6), ("vbdate", 7), ("vbstring", 8), ("vbobject", 9), ("vberror", 10),
    ("vbboolean", 11), ("vbvariant", 12), ("vbdataobject", 13), ("vbdecimal", 14), ("vbbyte", 17), ("vblonglong", 20), ("vbuserdefinedtype", 36), ("vbarray", 8192),
    ("vbblack", 0), ("vbred", 0xFF), ("vbgreen", 0xFF00), ("vbyellow", 0xFFFF), ("vbblue", 0xFF0000), ("vbmagenta", 0xFF00FF), ("vbcyan", 0xFFFF00), ("vbwhite", 0xFFFFFF),
    ("vbtristateusedefault", -2), ("vbtristatetrue", -1), ("vbtristatefalse", 0), ("vbusedefault", -2), ("vbtrue", -1), ("vbfalse", 0),
    ("vbnormal", 0), ("vbreadonly", 1), ("vbhidden", 2), ("vbsystem", 4), ("vbvolume", 8), ("vbdirectory", 16), ("vbarchive", 32),
    ("vbhide", 0), ("vbnormalfocus", 1), ("vbminimizedfocus", 2), ("vbmaximizedfocus", 3), ("vbnormalnofocus", 4), ("vbminimizednofocus", 6),
    ("vbobjecterror", -2147221504), ("vbmodal", 1), ("vbmodeless", 0), ("vbmethod", 1), ("vbget", 2), ("vblet", 4), ("vbset", 8),
    ("v_empty", 0), ("v_null", 1), ("v_integer", 2), ("v_long", 3), ("v_single", 4), ("v_double", 5), ("v_currency", 6), ("v_date", 7), ("v_string", 8), ("v_object", 9), ("v_error", 10),
    ("v_boolean", 11), ("v_variant", 12), ("v_byte", 17),
    ("binarycompare", 0), ("textcompare", 1),
    // LibreOffice names the buttons without "vb".
    ("mb_ok", 0), ("mb_okcancel", 1), ("mb_abortretryignore", 2), ("mb_yesnocancel", 3), ("mb_yesno", 4), ("mb_retrycancel", 5), ("mb_iconstop", 16), ("mb_iconquestion", 32),
    ("mb_iconexclamation", 48), ("mb_iconinformation", 64), ("mb_defbutton1", 0), ("mb_defbutton2", 256), ("mb_defbutton3", 512),
    ("idok", 1), ("idcancel", 2), ("idabort", 3), ("idretry", 4), ("idignore", 5), ("idyes", 6), ("idno", 7),
];

const TEXTS: &[(&str, &str)] =
    &[("vbcr", "\r"), ("vblf", "\n"), ("vbcrlf", "\r\n"), ("vbnewline", "\r\n"), ("vbtab", "\t"), ("vbback", "\u{8}"), ("vbformfeed", "\u{c}"), ("vbverticaltab", "\u{b}"), ("vbnullchar", "\0"), ("vbnullstring", "")];

pub(super) fn known(n: &str) -> bool {
    NAMES.contains(&n) || CONSTANTS.iter().any(|c| c.0 == n) || TEXTS.iter().any(|c| c.0 == n)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn bad<T>() -> Res<T> {
    fault(5)
}

/// "Date = ..." would set the clock of the computer.
pub(super) fn assign(_m: &mut Machine, n: &str, _v: Value) -> Res<()> {
    if matches!(n, "date" | "time") { no_files(n) } else { fault_with(450, format!("\"{n}\" cannot take a value")) }
}

/// Sunday is 1.
pub(super) fn weekday(day: i64) -> i64 {
    (day - 1).rem_euclid(7) + 1
}

fn text(v: &Value) -> Res<Str> {
    v.to_text()
}

fn double(v: f64) -> Res<Value> {
    if v.is_finite() { Ok(Value::Double(v)) } else { fault(6) }
}

pub(super) fn call(m: &mut Machine, n: &str, mut a: Args) -> Res<Value> {
    // Most functions want the values that objects stand for.
    if !matches!(n, "array" | "typename" | "isobject" | "vartype" | "isempty" | "iif" | "choose" | "switch" | "isarray" | "lbound" | "ubound" | "cvar" | "isnull" | "ismissing" | "callbyname" | "typelen" | "equalunoobjects" | "hasunointerfaces" | "isunostruct" | "load" | "unload") {
        for v in a.items.iter_mut().chain(a.names.iter_mut().map(|n| &mut n.1)) {
            if let Value::Object(_) = v {
                *v = m.plain(v.clone())?;
            }
        }
    }
    let a = &a;
    let first = || a.at(0, "").or(a.names.first().map(|n| &n.1)).ok_or(Fault { number: 449, text: error_text(449).into() });
    // Functions of one value give Null for Null.
    if a.items.len() == 1 && matches!(a.items[0], Value::Null) && matches!(n, "abs" | "fix" | "hex" | "int" | "lcase" | "len" | "ltrim" | "oct" | "rtrim" | "sgn" | "trim" | "ucase" | "day" | "month" | "year" | "hour" | "minute" | "second" | "weekday") {
        return Ok(Value::Null);
    }
    let int = |i: usize, name: &str, or: i32| a.at(i, name).map_or(Ok(or), Value::to_i32);
    let no_case = |i: usize, name: &str, m: &Machine| -> Res<bool> {
        Ok(match a.at(i, name) {
            Some(v) => match v.to_i32()? {
                -1 => m.text_compare,
                n => n != 0,
            },
            // In LibreOffice the letter case does not count when a macro searches.
            None => m.text_compare || !vba() && matches!(n, "instr" | "instrrev" | "replace"),
        })
    };
    let whole = |v: i64| Ok(Value::Long(i32::try_from(v).or_else(|_| fault(6))?));
    if let Some(c) = CONSTANTS.iter().find(|c| c.0 == n) {
        return Ok(Value::Long(c.1));
    }
    if let Some(c) = TEXTS.iter().find(|c| c.0 == n) {
        return Ok(Value::text(c.1));
    }
    match n {
        // ------------------------------------------------ kinds
        "cbool" => Ok(Value::Bool(first()?.to_bool()?)),
        "cbyte" => first()?.to_type(&Type::Byte),
        "cint" => first()?.to_type(&Type::Int),
        "clng" => first()?.to_type(&Type::Long),
        "clnglng" | "clngptr" => first()?.to_type(&Type::LongLong),
        "csng" => first()?.to_type(&Type::Single),
        "cdbl" | "cdec" => first()?.to_type(&Type::Double),
        "ccur" => first()?.to_type(&Type::Currency),
        "cstr" => match first()? {
            Value::Error(n) => Ok(Value::text(format!("Error {n}"))),
            v => v.to_type(&Type::Text),
        },
        "cvar" => Ok(first()?.clone()),
        "cdate" | "cvdate" => match first()? {
            Value::Null if n == "cvdate" => Ok(Value::Null),
            v => v.to_type(&Type::Date),
        },
        "cverr" => Ok(Value::Error(first()?.to_i32()?)),
        "typename" => Ok(Value::text(first()?.type_name())),
        "vartype" => match first()? {
            v @ Value::Object(_) => match m.plain(v.clone()) {
                Ok(v) => Ok(Value::Int(v.var_type() as i16)),
                Err(_) => Ok(Value::Int(9)),
            },
            v => Ok(Value::Int(v.var_type() as i16)),
        },
        "isarray" => Ok(Value::Bool(matches!(first()?, Value::Array(_)))),
        "isdate" => Ok(Value::Bool(match first()? {
            Value::Date(_) => true,
            Value::Text(t) => date_of(t).is_some(),
            _ => false,
        })),
        "isempty" => {
            let v = first()?;
            let v = if let Value::Object(Obj::Thing(_)) = v { m.plain(v.clone())? } else { v.clone() };
            Ok(Value::Bool(matches!(v, Value::Empty)))
        }
        "iserror" => Ok(Value::Bool(matches!(first()?, Value::Error(_)))),
        "ismissing" => Ok(Value::Bool(match a.items.first() {
            None | Some(Value::Missing) => true,
            Some(Value::Array(x)) => x.borrow().items.is_empty(),
            _ => false,
        })),
        "isnull" => {
            let v = first()?;
            let v = if let (true, Value::Object(Obj::Thing(_))) = (vba(), v) { m.plain(v.clone())? } else { v.clone() };
            Ok(Value::Bool(matches!(v, Value::Null) || !vba() && matches!(v, Value::Nothing | Value::Missing)))
        }
        "isnumeric" => Ok(Value::Bool(match first()? {
            Value::Text(t) => number_of(t).is_some(),
            Value::Bool(_) => vba(),
            Value::Date(_) | Value::Null | Value::Nothing | Value::Object(_) | Value::Array(_) | Value::Error(_) | Value::Missing | Value::Fields(_) => false,
            _ => true,
        })),
        "isobject" => Ok(Value::Bool(first()?.is_object() || !vba() && matches!(a.items[0], Value::Fields(_)))),
        // ------------------------------------------------ numbers
        "abs" => match first()? {
            Value::Int(i16::MIN) | Value::Long(i32::MIN) => fault(6),
            v if v.to_f64()? < 0.0 => negative(v),
            Value::Text(t) => Ok(Value::Double(number_of(t).unwrap_or(0.0))),
            v => Ok(v.clone()),
        },
        "int" | "fix" => {
            let round = |x: f64| if n == "int" { x.floor() } else { x.trunc() };
            Ok(match first()? {
                Value::Double(x) => Value::Double(round(*x)),
                Value::Single(x) => Value::Single(round(f64::from(*x)) as f32),
                Value::Date(x) => Value::Date(round(*x)),
                Value::Currency(x) => Value::Currency(if n == "int" { x.div_euclid(10_000) } else { x / 10_000 } * 10_000),
                Value::Text(t) => Value::Double(round(Value::Text(t.clone()).to_f64()?)),
                Value::Bool(b) => Value::Int(-i16::from(*b)),
                Value::Empty => Value::Int(0),
                v if v.whole().is_some() => v.clone(),
                _ => return fault(13),
            })
        }
        "sgn" => Ok(Value::Int(first()?.to_f64()?.partial_cmp(&0.0).map_or(0, |o| o as i16))),
        "sqr" => {
            let x = first()?.to_f64()?;
            if x < 0.0 { bad() } else { double(x.sqrt()) }
        }
        "exp" => double(first()?.to_f64()?.exp()),
        "log" => {
            let x = first()?.to_f64()?;
            if x <= 0.0 { bad() } else { double(x.ln()) }
        }
        "sin" => double(first()?.to_f64()?.sin()),
        "cos" => double(first()?.to_f64()?.cos()),
        "tan" => double(first()?.to_f64()?.tan()),
        "atn" => double(first()?.to_f64()?.atan()),
        "pi" => Ok(Value::Double(std::f64::consts::PI)),
        "round" => {
            let places = int(1, "numdigitsafterdecimal", 0)?;
            if !(0..=22).contains(&places) {
                return bad();
            }
            match first()? {
                Value::Null => Ok(Value::Null),
                v if v.whole().is_some() => Ok(v.clone()),
                v => {
                    let r = Value::Double(round_even(v.to_f64()?, places));
                    match v {
                        Value::Text(_) | Value::Empty => Ok(r),
                        Value::Single(_) => r.to_type(&Type::Single),
                        Value::Currency(_) => r.to_type(&Type::Currency),
                        Value::Date(_) => r.to_type(&Type::Date),
                        _ => Ok(r),
                    }
                }
            }
        }
        "rnd" => {
            let x = a.at(0, "number").map_or(Ok(1.0), Value::to_f64)?;
            // The numbers that Visual Basic gives, so that a macro that starts them the same way gets the same ones.
            if x < 0.0 {
                let bits = (x as f32).to_bits();
                m.random = bits.wrapping_add(bits >> 24) & 0xFF_FFFF;
            }
            if x != 0.0 {
                m.random = m.random.wrapping_mul(0x43FD43FD).wrapping_add(0xC39EC3) & 0xFF_FFFF;
            }
            Ok(Value::Single(m.random as f32 / 16_777_216.0))
        }
        "randomize" => {
            let x = match a.at(0, "number") {
                Some(v) => v.to_f64()?,
                None => now().fract() * 86_400.0,
            };
            let bits = x.to_bits() >> 32;
            let mix = ((bits & 0xFFFF) ^ (bits >> 16)) as u32;
            m.random = m.random & 0xFF | mix << 8;
            Ok(Value::Empty)
        }
        "hex" | "oct" => {
            let v = first()?;
            let x = v.to_i64()?;
            let x = match v {
                Value::Int(n) => u64::from(*n as u16),
                _ if i32::try_from(x).is_ok() => u64::from(x as i32 as u32),
                _ => x as u64,
            };
            Ok(Value::text(if n == "hex" { format!("{x:X}") } else { format!("{x:o}") }))
        }
        "val" => Ok(Value::Double(val(&text(first()?)?))),
        "rgb" => {
            let c = |i: usize, n: &str| -> Res<i32> {
                let v = a.need(i, n)?.to_i32()?;
                if v < 0 { bad() } else { Ok(v.min(255)) }
            };
            let (r, g, b) = (c(0, "red")?, c(1, "green")?, c(2, "blue")?);
            // LibreOffice counts the colours the other way round.
            Ok(Value::Long(if vba() { r | g << 8 | b << 16 } else { r << 16 | g << 8 | b }))
        }
        "red" | "green" | "blue" => {
            let c = first()?.to_i32()?;
            let k = ["blue", "green", "red"].iter().position(|x| *x == n).unwrap_or(0) as i32;
            Ok(Value::Int((c >> (8 * if vba() { 2 - k } else { k }) & 0xFF) as i16))
        }
        "qbcolor" => {
            const C: [i32; 16] = [0, 0x800000, 0x8000, 0x808000, 0x80, 0x800080, 0x8080, 0xC0C0C0, 0x808080, 0xFF0000, 0xFF00, 0xFFFF00, 0xFF, 0xFF00FF, 0xFFFF, 0xFFFFFF];
            usize::try_from(first()?.to_i32()?).ok().and_then(|i| C.get(i)).map_or_else(bad, |c| Ok(Value::Long(*c)))
        }
        // ------------------------------------------------ texts
        "len" => match first()? {
            Value::Text(t) => whole(t.chars().map(char::len_utf16).sum::<usize>() as i64),
            Value::Empty => Ok(Value::Long(0)),
            Value::Bool(_) | Value::Int(_) if vba() => Ok(Value::Long(2)),
            v => whole(text(v)?.len() as i64),
        },
        "lenb" if !vba() => whole(text(first()?)?.len() as i64),
        "lenb" => whole(text(first()?)?.chars().map(char::len_utf16).sum::<usize>() as i64 * 2),
        "left" | "leftb" => {
            if let Value::Null = a.need(0, "string")? {
                return Ok(Value::Null);
            }
            let k = usize::try_from(a.need(1, "length")?.to_i32()?).or_else(|_| bad())?;
            Ok(Value::text(text(a.need(0, "string")?)?.chars().take(k).collect::<String>()))
        }
        "right" | "rightb" => {
            if let Value::Null = a.need(0, "string")? {
                return Ok(Value::Null);
            }
            let t = text(a.need(0, "string")?)?;
            let k = usize::try_from(a.need(1, "length")?.to_i32()?).or_else(|_| bad())?;
            let skip = t.chars().count().saturating_sub(k);
            Ok(Value::text(t.chars().skip(skip).collect::<String>()))
        }
        "mid" | "midb" => {
            if let Value::Null = a.need(0, "string")? {
                return Ok(Value::Null);
            }
            let t = text(a.need(0, "string")?)?;
            let start = a.need(1, "start")?.to_i32()?;
            let len = int(2, "length", i32::MAX)?;
            if len < 0 && !vba() {
                return Ok(Value::text(""));
            }
            if start < 1 || len < 0 {
                return bad();
            }
            let (start, len) = (start as usize - 1, len as usize);
            if t.is_ascii() {
                let from = start.min(t.len());
                return Ok(Value::text(&t[from..from.saturating_add(len).min(t.len())]));
            }
            Ok(Value::text(t.chars().skip(start).take(len).collect::<String>()))
        }
        "lcase" => Ok(Value::text(text(first()?)?.to_lowercase())),
        "ucase" => Ok(Value::text(text(first()?)?.to_uppercase())),
        // Only the space counts, not the tab.
        "trim" => Ok(Value::text(text(first()?)?.trim_matches(' '))),
        "ltrim" => Ok(Value::text(text(first()?)?.trim_start_matches(' '))),
        "rtrim" => Ok(Value::text(text(first()?)?.trim_end_matches(' '))),
        "space" | "spc" | "tab" => {
            let k = first()?.to_i32()?;
            let k = usize::try_from(if vba() { k } else { k.max(0) }).or_else(|_| bad())?;
            room(k)?;
            Ok(Value::text(" ".repeat(k)))
        }
        "string" => {
            let k = usize::try_from(a.need(0, "number")?.to_i32()?).or_else(|_| bad())?;
            let c = match a.need(1, "character")? {
                Value::Text(t) => t.chars().next().map_or_else(bad, Ok)?,
                v => char_of(v.to_i32()?.rem_euclid(256))?,
            };
            room(k.saturating_mul(c.len_utf8()))?;
            Ok(Value::text(c.to_string().repeat(k)))
        }
        "strreverse" => Ok(Value::text(text(first()?)?.chars().rev().collect::<String>())),
        "asc" | "ascw" | "ascb" => match text(first()?)?.encode_utf16().next() {
            Some(c) if n == "asc" && !vba() => Ok(Value::Long(i32::from(c))),
            Some(c) if n == "asc" && c > 255 => {
                let t = char::from_u32(u32::from(c)).unwrap_or('?').to_string();
                let (b, _, _) = encoding_rs::WINDOWS_1252.encode(&t);
                Ok(Value::Int(if b.len() == 1 { i16::from(b[0]) } else { 63 }))
            }
            Some(c) => Ok(Value::Int(c as i16)),
            None => bad(),
        },
        "chr" | "chrb" => {
            let c = first()?.to_i32()?;
            if !vba() {
                return if (-32768..=65535).contains(&c) { Ok(Value::text(char::from_u32(c as u32 & 0xFFFF).unwrap_or('\u{fffd}').to_string())) } else { fault(6) };
            }
            if !(0..=255).contains(&c) {
                return bad();
            }
            Ok(Value::text(char_of(c)?.to_string()))
        }
        "chrw" => {
            let c = first()?.to_i32()?;
            if !(-32768..=65535).contains(&c) {
                return bad();
            }
            Ok(Value::text(char::from_u32(c as u32 & 0xFFFF).unwrap_or('\u{fffd}').to_string()))
        }
        "str" => {
            let v = first()?;
            if let (Value::Text(_), false) = (v, vba()) {
                return Ok(v.clone());
            }
            let t = text(&if let Value::Text(_) = v { Value::Double(v.to_f64()?) } else { v.clone() })?;
            let short = if vba() { &*t } else { "" };
            let t = short.strip_prefix("0.").map_or_else(|| short.strip_prefix("-0.").map_or(t.to_string(), |x| format!("-.{x}")), |x| format!(".{x}"));
            Ok(Value::text(if t.starts_with('-') || matches!(v, Value::Bool(_) | Value::Date(_)) { t } else { format!(" {t}") }))
        }
        "instr" | "instrb" => {
            // The start can be left out at the front.
            let named = a.names.iter().any(|n| &*n.0 == "string1");
            let k = usize::from(a.items.len() > 2 || a.items.len() == 2 && named && a.at(0, "start").is_some());
            let start = if k == 1 { a.need(0, "start")?.to_i32()? } else { a.names.iter().find(|n| &*n.0 == "start").map_or(Ok(1), |n| n.1.to_i32())? };
            let (x, y) = (a.need(k, "string1")?, a.need(k + 1, "string2")?);
            if matches!(x, Value::Null) || matches!(y, Value::Null) {
                return Ok(Value::Null);
            }
            if start < 1 {
                return bad();
            }
            let (x, y) = (text(x)?, text(y)?);
            let case = no_case(k + 2, "compare", m)?;
            whole(find_in(&x, &y, start as usize - 1, case).map_or(0, |i| i as i64 + 1))
        }
        "instrrev" => {
            let (x, y) = (text(a.need(0, "stringcheck")?)?, text(a.need(1, "stringmatch")?)?);
            let start = int(2, "start", -1)?;
            let case = no_case(3, "compare", m)?;
            let (x, y): (Vec<char>, Vec<char>) = if case { (one_case(&x), one_case(&y)) } else { (x.chars().collect(), y.chars().collect()) };
            if start == 0 || start < -1 {
                return bad();
            }
            if start > x.len() as i32 || y.len() > x.len() {
                return Ok(Value::Long(0));
            }
            let end = if start == -1 { x.len() } else { start as usize };
            if y.is_empty() {
                return whole(end as i64);
            }
            whole((0..=end.saturating_sub(y.len())).rev().find(|i| end >= y.len() && x[*i..*i + y.len()] == y[..]).map_or(0, |i| i as i64 + 1))
        }
        "replace" => {
            let (x, y, z) = (text(a.need(0, "expression")?)?, text(a.need(1, "find")?)?, text(a.need(2, "replace")?)?);
            let start = int(3, "start", 1)?;
            let count = int(4, "count", -1)?;
            let case = no_case(5, "compare", m)?;
            if start < 1 || count < -1 {
                return bad();
            }
            let x: Vec<char> = x.chars().skip(start as usize - 1).collect();
            if y.is_empty() || count == 0 {
                return Ok(Value::text(x.into_iter().collect::<String>()));
            }
            let (low, y): (Vec<char>, Vec<char>) = if case { (x.iter().map(|c| fold(*c)).collect(), one_case(&y)) } else { (x.clone(), y.chars().collect()) };
            let mut out = String::new();
            let (mut i, mut left) = (0, if count < 0 { usize::MAX } else { count as usize });
            while i < x.len() {
                if left > 0 && low[i..].starts_with(&y) {
                    out.push_str(&z);
                    (i, left) = (i + y.len(), left - 1);
                    room(out.len())?;
                } else {
                    out.push(x[i]);
                    i += 1;
                }
            }
            Ok(Value::text(out))
        }
        "split" => {
            let t = text(a.need(0, "expression")?)?;
            let by = a.at(1, "delimiter").map_or(Ok(" ".into()), text)?;
            let limit = int(2, "limit", -1)?;
            let case = no_case(3, "compare", m)?;
            let mut out: Vec<Value> = Vec::new();
            if !t.is_empty() && limit != 0 {
                if by.is_empty() {
                    out.push(Value::Text(t));
                } else if case {
                    let (x, low, y) = (t.chars().collect::<Vec<_>>(), t.chars().map(fold).collect::<Vec<_>>(), one_case(&by));
                    let (mut from, mut i) = (0, 0);
                    while i < x.len() {
                        if low[i..].starts_with(&y) && (limit < 0 || (out.len() as i32) < limit - 1) {
                            out.push(Value::text(x[from..i].iter().collect::<String>()));
                            i += y.len();
                            from = i;
                        } else {
                            i += 1;
                        }
                    }
                    out.push(Value::text(x[from..].iter().collect::<String>()));
                } else if limit < 0 {
                    out.extend(t.split(&*by).map(Value::text));
                } else {
                    out.extend(t.splitn(limit as usize, &*by).map(Value::text));
                }
            }
            Ok(Value::array(Array::list(Type::Text, 0, out)))
        }
        "join" => {
            let Value::Array(l) = a.need(0, "sourcearray")? else { return fault(13) };
            let by = a.at(1, "delimiter").map_or(Ok(" ".into()), text)?;
            let l = l.borrow().items.clone();
            let mut out = String::new();
            for (i, v) in l.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(&by);
                }
                out.push_str(&*text(&m.plain(v)?)?);
                room(out.len())?;
            }
            Ok(Value::text(out))
        }
        "filter" => {
            let Value::Array(l) = a.need(0, "sourcearray")? else { return fault(13) };
            let what = text(a.need(1, "match")?)?;
            let keep = a.at(2, "include").map_or(Ok(true), Value::to_bool)?;
            let case = no_case(3, "compare", m)?;
            let mut out = Vec::new();
            for v in &l.borrow().items {
                if find_in(&*text(v)?, &what, 0, case).is_some() == keep {
                    out.push(Value::Text(text(v)?));
                }
            }
            Ok(Value::array(Array::list(Type::Text, 0, out)))
        }
        "strcomp" => {
            let (x, y) = (a.need(0, "string1")?, a.need(1, "string2")?);
            if matches!(x, Value::Null) || matches!(y, Value::Null) {
                return Ok(Value::Null);
            }
            // LibreOffice takes 0 for "without the letter case" in its own Basic.
            let case = no_case(2, "compare", m)?;
            Ok(Value::Int(text_order(&*text(x)?, &*text(y)?, case) as i16))
        }
        "strconv" => {
            let how = a.need(1, "conversion")?.to_i32()?;
            match (how, a.need(0, "string")?) {
                // To bytes and back.
                (128, v) => {
                    let t = text(v)?;
                    let (b, _, _) = encoding_rs::WINDOWS_1252.encode(&t);
                    Ok(Value::array(Array::list(Type::Byte, 0, b.iter().map(|b| Value::Byte(*b)).collect())))
                }
                (64, Value::Array(l)) => {
                    let b: Vec<u8> = l.borrow().items.iter().filter_map(|v| v.whole().map(|n| n as u8)).collect();
                    Ok(Value::text(encoding_rs::WINDOWS_1252.decode_without_bom_handling(&b).0.into_owned()))
                }
                (_, v) => {
                    let t = text(v)?;
                    let t = match how & 3 {
                        1 => t.to_uppercase(),
                        2 => t.to_lowercase(),
                        3 => {
                            let mut start = true;
                            t.chars().flat_map(|c| {
                                let up = std::mem::replace(&mut start, matches!(c, ' ' | '\0' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}'));
                                if up { c.to_uppercase().collect::<Vec<_>>() } else { c.to_lowercase().collect() }
                            }).collect()
                        }
                        _ => t.to_string(),
                    };
                    Ok(Value::text(t))
                }
            }
        }
        "format" => {
            let v = a.need(0, "expression")?;
            let f = a.at(1, "format").map_or(Ok("".into()), text)?;
            format(v, &f).map(Value::text)
        }
        "formatnumber" | "formatcurrency" | "formatpercent" => {
            let x = first()?.to_f64()?;
            let places = usize::try_from(int(1, "numdigitsafterdecimal", -1)?).unwrap_or(2).min(99);
            let lead = int(2, "includeleadingdigit", -2)? != 0;
            let brackets = int(3, "useparensfornegativenumbers", -2)? == -1;
            let groups = if n == "formatpercent" { int(4, "groupdigits", 0)? == -1 } else { int(4, "groupdigits", -2)? != 0 };
            let mut s = crate::numfmt::fixed((if n == "formatpercent" { x * 100.0 } else { x }).abs(), places);
            if groups {
                s = grouped(&s);
            }
            if !lead {
                s = s.strip_prefix('0').filter(|r| r.starts_with('.')).unwrap_or(&s).to_string();
            }
            if n == "formatcurrency" {
                s.insert(0, '$');
            }
            let minus = x < 0.0 && s.chars().any(|c| ('1'..='9').contains(&c));
            let s = if !minus { s } else if brackets { format!("({s})") } else { format!("-{s}") };
            Ok(Value::text(if n == "formatpercent" { s + "%" } else { s }))
        }
        "formatdatetime" => {
            let v = Value::Date(first()?.to_date()?);
            let f = ["", "Long Date", "Short Date", "Long Time", "Short Time"];
            let k = usize::try_from(int(1, "namedformat", 0)?).unwrap_or(9);
            f.get(k).map_or_else(bad, |f| format(&v, f).map(Value::text))
        }
        // ------------------------------------------------ dates
        "now" => Ok(Value::Date((now() * 86_400.0).floor() / 86_400.0)),
        "date" => Ok(Value::Date(now().floor())),
        "time" => Ok(Value::Date((now().fract() * 86_400.0).floor() / 86_400.0)),
        "date$" => {
            let p = parts(now());
            Ok(Value::text(format!("{:02}-{:02}-{:04}", p.1, p.2, p.0)))
        }
        "time$" => {
            let p = parts(now());
            Ok(Value::text(format!("{:02}:{:02}:{:02}", p.3, p.4, p.5)))
        }
        "timer" => Ok(Value::Single((now().fract() * 86_400.0) as f32)),
        "getsystemticks" => whole((now().fract() * 86_400_000.0) as i64),
        "year" | "month" | "day" | "hour" | "minute" | "second" => {
            let p = parts(first()?.to_date()?);
            Ok(Value::Int(match n {
                "year" => p.0,
                "month" => p.1,
                "day" => p.2,
                "hour" => p.3,
                "minute" => p.4,
                _ => p.5,
            } as i16))
        }
        "weekday" => {
            let d = weekday(parts(first()?.to_date()?).6);
            let start = i64::from(int(1, "firstdayofweek", 1)?.max(1));
            Ok(Value::Int(((d - start).rem_euclid(7) + 1) as i16))
        }
        "monthname" | "weekdayname" => {
            let k = usize::try_from(first()?.to_i32()? - 1).or_else(|_| bad())?;
            let short = a.at(1, "abbreviate").map_or(Ok(false), Value::to_bool)?;
            let s = if n == "monthname" {
                MONTHS.get(k)
            } else {
                let start = int(2, "firstdayofweek", 1)?.max(1) as usize - 1;
                (k < 7).then(|| &DAYS[(k + start) % 7])
            };
            s.map_or_else(bad, |s| Ok(Value::text(if short { &s[..3] } else { s })))
        }
        "dateserial" => {
            let y = i64::from(a.need(0, "year")?.to_i32()?);
            // Two digits: 0 to 29 are after 2000.
            let y = match y {
                0..=29 => y + 2000,
                30..=99 => y + 1900,
                y => y,
            };
            if !(100..=9999).contains(&y) {
                return bad();
            }
            Value::Double(day_of(y, i64::from(a.need(1, "month")?.to_i32()?), i64::from(a.need(2, "day")?.to_i32()?))).to_type(&Type::Date)
        }
        "timeserial" => {
            let s = i64::from(a.need(0, "hour")?.to_i32()?) * 3600 + i64::from(a.need(1, "minute")?.to_i32()?) * 60 + i64::from(a.need(2, "second")?.to_i32()?);
            Ok(Value::Date(s as f64 / 86_400.0))
        }
        "datevalue" | "timevalue" => {
            let d = first()?.to_date()?;
            Ok(Value::Date(if n == "datevalue" { d.trunc() } else { d.fract().abs() }))
        }
        "dateadd" => {
            let k = text(a.need(0, "interval")?)?.to_ascii_lowercase();
            let x = a.need(1, "number")?.to_f64()?;
            if let Value::Null = a.need(2, "date")? {
                return Ok(Value::Null);
            }
            let d = a.need(2, "date")?.to_date()?;
            let x = even(x);
            let secs = |s: f64| {
                // In whole seconds, so that many small steps stay exact.
                let t = d.trunc() + d.fract().abs();
                let v = ((t * 86_400.0).round() + s) / 86_400.0;
                Value::Double(if v < 0.0 { v.floor() - (v - v.floor()) } else { v }).to_type(&Type::Date)
            };
            let months = |n: f64| {
                let (y, m, day, ..) = parts(d);
                let first = day_of(y, m + n as i64, 1);
                let last = day_of(y, m + n as i64 + 1, 1) - 1.0;
                Value::Double(with_time((first + day as f64 - 1.0).min(last), d.fract().abs())).to_type(&Type::Date)
            };
            match &*k {
                "yyyy" => months(x * 12.0),
                "q" => months(x * 3.0),
                "m" => months(x),
                "y" | "d" | "w" => Value::Double(with_time(d.trunc() + x, d.fract().abs())).to_type(&Type::Date),
                "ww" => Value::Double(with_time(d.trunc() + x * 7.0, d.fract().abs())).to_type(&Type::Date),
                "h" => secs(x * 3600.0),
                "n" => secs(x * 60.0),
                "s" => secs(x),
                _ => bad(),
            }
        }
        "datediff" => {
            let k = text(a.need(0, "interval")?)?.to_ascii_lowercase();
            if matches!(a.need(1, "date1")?, Value::Null) || matches!(a.need(2, "date2")?, Value::Null) {
                return Ok(Value::Null);
            }
            let (x, y) = (a.need(1, "date1")?.to_date()?, a.need(2, "date2")?.to_date()?);
            let (p, q) = (parts(x), parts(y));
            let start = i64::from(int(3, "firstdayofweek", 1)?.max(1));
            let secs = |p: &(i64, i64, i64, i64, i64, i64, i64)| p.6 * 86_400 + p.3 * 3600 + p.4 * 60 + p.5;
            whole(match &*k {
                "yyyy" => q.0 - p.0,
                "q" => (q.0 * 4 + (q.1 - 1) / 3) - (p.0 * 4 + (p.1 - 1) / 3),
                "m" => (q.0 * 12 + q.1) - (p.0 * 12 + p.1),
                "y" | "d" => q.6 - p.6,
                "w" => (q.6 - p.6) / 7,
                // How many weeks start between them.
                "ww" => (q.6 - start + 1 + 6).div_euclid(7) - (p.6 - start + 1 + 6).div_euclid(7),
                "h" => secs(&q).div_euclid(3600) - secs(&p).div_euclid(3600),
                "n" => secs(&q).div_euclid(60) - secs(&p).div_euclid(60),
                "s" => secs(&q) - secs(&p),
                _ => return bad(),
            })
        }
        "datepart" => {
            let k = text(a.need(0, "interval")?)?.to_ascii_lowercase();
            if let Value::Null = a.need(1, "date")? {
                return Ok(Value::Null);
            }
            let p = parts(a.need(1, "date")?.to_date()?);
            let start = i64::from(int(2, "firstdayofweek", 1)?.max(1));
            Ok(Value::Int(match &*k {
                "yyyy" => p.0,
                "q" => (p.1 - 1) / 3 + 1,
                "m" => p.1,
                "y" => p.6 - day_of(p.0, 1, 1) as i64 + 1,
                "d" => p.2,
                "w" => (weekday(p.6) - start).rem_euclid(7) + 1,
                "ww" => week(p.6, p.0, start, int(3, "firstweekofyear", 1)?.max(1)),
                "h" => p.3,
                "n" => p.4,
                "s" => p.5,
                _ => return bad(),
            } as i16))
        }
        "cdatetoiso" => {
            let p = parts(first()?.to_date()?);
            Ok(Value::text(format!("{}{:04}{:02}{:02}", if p.0 < 0 { "-" } else { "" }, p.0.abs(), p.1, p.2)))
        }
        "cdatefromiso" => {
            let t = text(first()?)?;
            let (sign, t) = t.strip_prefix('-').map_or((1, &*t), |x| (-1, x));
            let d: String = t.chars().filter(char::is_ascii_digit).collect();
            let k = d.len().checked_sub(4).filter(|k| (1..=5).contains(k) && d.len() + 2 >= t.len()).map_or_else(bad, Ok)?;
            let part = |r: std::ops::Range<usize>| d.get(r).and_then(|s| s.parse::<i64>().ok()).map_or_else(bad, Ok);
            let y = part(0..k)? + if k == 2 { 1900 } else { 0 };
            Ok(Value::Date(day_of(sign * y, part(k..k + 2)?, part(k + 2..k + 4)?)))
        }
        // ------------------------------------------------ lists and choices
        "array" => Ok(Value::array(Array::list(Type::Variant, m.array_base, a.items.iter().map(Value::copied).collect()))),
        "lbound" | "ubound" => {
            let Value::Array(l) = a.need(0, "arrayname")? else { return fault(13) };
            let k = int(1, "dimension", 1)?;
            let l = l.borrow();
            // An array without a size has no bounds; LibreOffice gives 0 and -1.
            if l.dims.is_empty() && !vba() {
                return Ok(Value::Long(if n == "lbound" { 0 } else { -1 }));
            }
            let d = usize::try_from(k - 1).ok().and_then(|k| l.dims.get(k)).ok_or(Fault { number: 9, text: error_text(9).into() })?;
            Ok(Value::Long(if n == "lbound" { d.0 } else { d.1 }))
        }
        "iif" => {
            let c = m.plain(a.need(0, "expression")?.clone())?;
            let yes = !matches!(c, Value::Null) && c.to_bool()?;
            Ok(if yes { a.need(1, "truepart")? } else { a.need(2, "falsepart")? }.clone())
        }
        "choose" => {
            let k = m.plain(a.need(0, "index")?.clone())?.to_f64()?.trunc();
            Ok(if k >= 1.0 { a.items.get(k as usize).cloned().unwrap_or(Value::Null) } else { Value::Null })
        }
        "switch" => {
            for p in a.items.chunks(2) {
                let [c, v] = p else { return bad() };
                if m.plain(c.clone())?.to_bool()? {
                    return Ok(v.clone());
                }
            }
            Ok(Value::Null)
        }
        "partition" => {
            let g = |i: usize, n: &str| a.need(i, n)?.to_i64();
            let (x, start, stop, step) = (g(0, "number")?, g(1, "start")?, g(2, "stop")?, g(3, "interval")?);
            if start < 0 || stop <= start || step < 1 {
                return bad();
            }
            let width = (stop + 1).to_string().len().max((start - 1).to_string().len());
            let (lo, hi) = if x < start {
                (String::new(), (start - 1).to_string())
            } else if x > stop {
                ((stop + 1).to_string(), String::new())
            } else {
                let lo = (x - start) / step * step + start;
                (lo.to_string(), (lo + step - 1).min(stop).to_string())
            };
            Ok(Value::text(format!("{lo:>width$}:{hi:>width$}")))
        }
        // ------------------------------------------------ errors and objects
        "err" => Ok(Value::Object(Obj::Err)),
        "debug" => Ok(Value::Object(Obj::Debug)),
        "error" => {
            let k = a.at(0, "errornumber").map_or(Ok(m.err.number), Value::to_i32)?;
            Ok(Value::text(if k == 0 { String::new() } else if a.is_empty() { m.err.text.clone() } else { error_text(k).to_string() }))
        }
        "createobject" => {
            let n = text(first()?)?.to_lowercase();
            m.new_object(&n)
        }
        "callbyname" => {
            let o = a.need(0, "object")?.clone();
            let name = text(a.need(1, "procname")?)?.to_lowercase();
            let how = a.need(2, "calltype")?.to_i32()?;
            let rest = Args::of(a.items.get(3..).unwrap_or(&[]).to_vec());
            if how & 12 == 0 {
                return m.member(&o, &name, &rest);
            }
            let mut rest = rest.items;
            let v = rest.pop().ok_or(Fault { number: 449, text: error_text(449).into() })?;
            m.set_member(&o, &name, &Args::of(rest), v, how & 8 != 0)?;
            Ok(Value::Empty)
        }
        "frac" => {
            let x = first()?.to_f64()?;
            Ok(Value::Double(x - x.trunc()))
        }
        "getguitype" | "getguiversion" | "getsystemtype" => Ok(Value::Int(4)),
        "getsolarversion" => Ok(Value::Long(70600)),
        "getpathseparator" => Ok(Value::text("/")),
        "twipsperpixelx" | "twipsperpixely" => Ok(Value::Int(15)),
        "compatibilitymode" => Ok(Value::Bool(a.at(0, "").map_or(Ok(vba()), Value::to_bool)?)),
        "dimarray" => {
            let dims = a.items.iter().map(|v| Ok((0, v.to_i32()?))).collect::<Res<Vec<_>>>()?;
            Ok(Value::array(Array::new(Type::Variant, dims, || Value::Empty)?))
        }
        "typelen" => Ok(Value::Int(match first()? {
            Value::Bool(_) | Value::Byte(_) => 1,
            Value::Int(_) | Value::Error(_) => 2,
            Value::Long(_) | Value::Single(_) => 4,
            Value::Double(_) | Value::Currency(_) | Value::Date(_) | Value::LongLong(_) => 8,
            Value::Text(t) => t.chars().count().min(32_767) as i16,
            _ => 0,
        })),
        "converttourl" => {
            let t = text(first()?)?;
            if t.contains("://") || !t.starts_with('/') && t.get(1..2) != Some(":") {
                return Ok(Value::Text(t));
            }
            let mut out = String::from(if t.starts_with('/') { "file://" } else { "file:///" });
            for b in t.replace('\\', "/").bytes() {
                if b.is_ascii_alphanumeric() || b"/:-_.!~*'()@&=+$,".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
            }
            Ok(Value::text(out))
        }
        "convertfromurl" => {
            let t = text(first()?)?;
            let Some(x) = t.strip_prefix("file://") else { return Ok(Value::Text(t)) };
            let x = if x.as_bytes().get(2) == Some(&b':') { &x[1..] } else { x };
            let b = x.as_bytes();
            let (mut out, mut i) = (Vec::new(), 0);
            while i < b.len() {
                let hex = (b[i] == b'%').then(|| x.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
                out.push(hex.unwrap_or(b[i]));
                i += if hex.is_some() { 3 } else { 1 };
            }
            Ok(Value::text(String::from_utf8_lossy(&out).into_owned()))
        }
        "doevents" => super::forms::events(m).map(|()| Value::Int(0)),
        "load" | "unload" => super::forms::load(m, n, a),
        "wait" => super::uno_dialog::wait(m, a.items.first().map_or(Ok(0), Value::to_i64)?).map(|()| Value::Empty),
        "beep" | "imestatus" => Ok(Value::Int(0)),
        // ------------------------------------------------ messages
        "msgbox" => {
            let words = text(a.need(0, "prompt")?)?.replace("\r\n", "\n").replace('\r', "\n");
            let k = int(1, "buttons", 0)?;
            let title = a.at(2, "title").map_or(Ok("".into()), text)?.to_string();
            let buttons = match k & 7 {
                1 => Buttons::OkCancel,
                2 => Buttons::AbortRetryIgnore,
                3 => Buttons::YesNoCancel,
                4 => Buttons::YesNo,
                5 => Buttons::RetryCancel,
                _ => Buttons::Ok,
            };
            let sign = match k & 0x70 {
                16 => Sign::Stop,
                32 => Sign::Question,
                48 => Sign::Warning,
                64 => Sign::Info,
                _ => Sign::None,
            };
            let start = std::time::Instant::now();
            let answer = m.screen.message(&Message { text: words, title, buttons, sign, first: (k >> 8 & 3) as u8 });
            m.waited += start.elapsed();
            Ok(Value::Long(match answer {
                Answer::Ok => 1,
                Answer::Cancel => 2,
                Answer::Abort => 3,
                Answer::Retry => 4,
                Answer::Ignore => 5,
                Answer::Yes => 6,
                Answer::No => 7,
            }))
        }
        "inputbox" => {
            let words = text(a.need(0, "prompt")?)?.replace("\r\n", "\n");
            let title = a.at(1, "title").map_or(Ok("".into()), text)?;
            let now = a.at(2, "default").map_or(Ok("".into()), text)?;
            let start = std::time::Instant::now();
            let s = m.screen.ask(&words, &title, &now);
            m.waited += start.elapsed();
            Ok(Value::text(s.unwrap_or_default()))
        }
        // ------------------------------------------------ money
        "pmt" | "fv" | "pv" | "nper" | "ipmt" | "ppmt" | "rate" | "npv" | "irr" | "mirr" | "sln" | "syd" | "ddb" => money(n, a),
        "objptr" | "strptr" | "varptr" => Ok(Value::LongLong(0)),
        "equalunoobjects" => Ok(Value::Bool(match (a.items.first(), a.items.get(1)) {
            (Some(Value::Object(x)), Some(Value::Object(y))) => x.same(y),
            _ => false,
        })),
        "isunostruct" => Ok(Value::Bool(matches!(first()?, Value::Fields(_)))),
        "hasunointerfaces" => Ok(Value::Bool(false)),
        "dir" | "curdir" | "environ" if a.is_empty() || n != "dir" => no_files(&title_case(n)),
        _ => no_files(&title_case(n)),
    }
}

fn title_case(n: &str) -> String {
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The functions about loans, which the sheet has too.
fn money(n: &str, a: &Args) -> Res<Value> {
    use crate::value::Value as Cell;
    let mut l = Vec::new();
    // NPV has the rate first, IRR the list; the names of the others stand in the same order as in a sheet.
    for v in &a.items {
        match v {
            Value::Array(x) => l.push(x.borrow().items.iter().map(Value::to_f64).collect::<Res<Vec<f64>>>()?),
            Value::Missing => l.push(vec![0.0]),
            v => l.push(vec![v.to_f64()?]),
        }
    }
    let list = |v: &[f64]| if v.len() == 1 { format!("{:e}", v[0]) } else { format!("{{{}}}", v.iter().map(|x| format!("{x:e}")).collect::<Vec<_>>().join(";")) };
    let f = format!("={}({})", n.to_uppercase(), l.iter().map(|v| list(v)).collect::<Vec<_>>().join(","));
    let mut s = crate::sheet::Sheet::default();
    s.set(0, 0, &f);
    match s.value(0, 0) {
        Cell::Number(x) => double(x),
        _ => bad(),
    }
}

fn char_of(c: i32) -> Res<char> {
    if (0x80..=0x9F).contains(&c) {
        let b = [c as u8];
        return Ok(encoding_rs::WINDOWS_1252.decode_without_bom_handling(&b).0.chars().next().unwrap_or(' '));
    }
    u32::try_from(c).ok().and_then(char::from_u32).map_or_else(bad, Ok)
}

/// One letter without its case; it stays one letter.
fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn one_case(s: &str) -> Vec<char> {
    s.chars().map(fold).collect()
}

/// Where `what` stands, in letters from the start.
fn find_in(t: &str, what: &str, from: usize, no_case: bool) -> Option<usize> {
    if !no_case && t.is_ascii() {
        return t.get(from..)?.find(what).map(|i| i + from).filter(|_| !t.is_empty());
    }
    let (t, w): (Vec<char>, Vec<char>) = if no_case { (one_case(t), one_case(what)) } else { (t.chars().collect(), what.chars().collect()) };
    if t.is_empty() || from > t.len() {
        return None;
    }
    (from..=t.len().checked_sub(w.len())?).find(|i| t[*i..].starts_with(&w))
}

/// The number at the start of a text. Spaces do not count.
fn val(t: &str) -> f64 {
    let s: String = t.chars().filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r')).collect();
    if s.starts_with('&') {
        let end = s[1..].find(|c: char| !c.is_ascii_hexdigit() && !matches!(c, 'h' | 'H' | 'o' | 'O')).map_or(s.len(), |i| i + 1);
        return (2..=end).rev().find_map(|e| amp_number(s.get(..e)?)).unwrap_or(0) as f64;
    }
    let b = s.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    i = digits(i);
    if b.get(i) == Some(&b'.') {
        i = digits(i + 1);
    }
    if matches!(b.get(i), Some(b'e' | b'E' | b'd' | b'D')) {
        let k = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'-' | b'+')));
        if digits(k) > k {
            i = digits(k);
        }
    }
    s[..i].replace(['d', 'D'], "e").parse().unwrap_or(0.0)
}

/// Rounds to the nearest number with so many places; a half in its decimal form goes to the even one.
fn round_even(v: f64, places: i32) -> f64 {
    let p = 10f64.powi(places);
    let x = v * p;
    if !x.is_finite() || x.abs() > 1e15 {
        return v;
    }
    // 2.675 times 100 is 267.49999999999997: the number that is meant is the shorter one.
    let near = (x * 1e4).round() / 1e4;
    let x = if (x - near).abs() < x.abs() * 4e-16 { near } else { x };
    even(x) / p
}

fn grouped(s: &str) -> String {
    let (w, rest) = s.split_once('.').map_or((s, String::new()), |(w, r)| (w, format!(".{r}")));
    let mut out = String::new();
    for (i, c) in w.chars().enumerate() {
        if i > 0 && (w.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + &rest
}

/// The number of the week in its year.
fn week(day: i64, year: i64, start: i64, rule: i32) -> i64 {
    let first = |y: i64| {
        let jan = day_of(y, 1, 1) as i64;
        let before = (weekday(jan) - start).rem_euclid(7);
        // The day on which week 1 starts.
        match rule {
            2 if before > 3 => jan - before + 7,
            3 if before > 0 => jan - before + 7,
            _ => jan - before,
        }
    };
    let mut s = first(year);
    if day < s {
        s = first(year - 1);
    } else if rule != 1 && day >= first(year + 1) {
        s = first(year + 1);
    }
    (day - s) / 7 + 1
}

/// The function Format.
pub(super) fn format(v: &Value, code: &str) -> Res<String> {
    let low = code.trim().to_ascii_lowercase();
    if let Value::Null = v {
        return Ok(String::new());
    }
    // A text that is a number or a date counts as that.
    let number = match v {
        Value::Text(t) => number_of(t).or_else(|| date_of(t)),
        Value::Empty => None,
        v => Some(v.to_f64()?),
    };
    let as_text = |v: &Value| Ok(v.to_text()?.to_string());
    if low.is_empty() {
        return as_text(v);
    }
    let Some(x) = number else {
        let t = v.to_text()?;
        return Ok(if code.contains(['@', '&', '<', '>', '!']) { text_format(&t, code) } else { t.to_string() });
    };
    let custom = |c: &str| {
        crate::numfmt::excel_days(false);
        let s = crate::numfmt::shown_custom(x, c).text;
        crate::numfmt::excel_days(true);
        Ok(s)
    };
    let whole_day = x.fract() == 0.0;
    match &*low {
        "general number" => as_text(&Value::Double(x)),
        "currency" => custom("$#,##0.00;($#,##0.00)"),
        "fixed" => custom("0.00"),
        "standard" => custom("#,##0.00"),
        "percent" => custom("0.00%"),
        "scientific" => custom("0.00E+00"),
        "yes/no" => Ok(if x != 0.0 { "Yes" } else { "No" }.into()),
        "true/false" => Ok(if x != 0.0 { "True" } else { "False" }.into()),
        "on/off" => Ok(if x != 0.0 { "On" } else { "Off" }.into()),
        "general date" | "c" => Ok(date_text(x)),
        "long date" | "dddddd" => custom("dd mmmm yyyy"),
        "medium date" => custom("dd-mmm-yy"),
        "short date" | "ddddd" => Ok(date_text(x.trunc())).map(|s| if whole_day && x == 0.0 { "30/12/1899".into() } else { s }),
        "long time" | "ttttt" => custom("hh:mm:ss"),
        "medium time" => custom("hh:mm AM/PM"),
        "short time" => custom("hh:mm"),
        // One part of a date.
        "w" => Ok(weekday(parts(x).6).to_string()),
        "ww" => Ok(week(parts(x).6, parts(x).0, 1, 1).to_string()),
        "q" => Ok(((parts(x).1 - 1) / 3 + 1).to_string()),
        "y" => Ok((parts(x).6 - day_of(parts(x).0, 1, 1) as i64 + 1).to_string()),
        "n" => Ok(parts(x).4.to_string()),
        "nn" => Ok(format!("{:02}", parts(x).4)),
        _ if code.contains('@') || code.starts_with(['<', '>']) => Ok(text_format(&*v.to_text()?, code)),
        _ => custom(&minutes(&exponent(code))),
    }
}

/// "E#" and "E0" show the exponent with a sign only when it is negative, as "E-0" does in a cell.
fn exponent(code: &str) -> String {
    let c: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        out.push(c[i]);
        if matches!(c[i], 'E' | 'e') && i > 0 && matches!(c[i - 1], '#' | '0' | '.' | '?') && matches!(c.get(i + 1), Some('#' | '0')) {
            out.push('-');
            while let Some('#' | '0') = c.get(i + 1) {
                out.push('0');
                i += 1;
            }
        }
        i += 1;
    }
    out
}

/// "n" stands for minutes in Visual Basic, and "m" after an hour is a minute too.
fn minutes(code: &str) -> String {
    let date = crate::numfmt::is_date_format(code) || code.to_ascii_lowercase().contains(['h', 's']) && !code.contains(['#', '0']);
    if !date {
        return code.to_string();
    }
    let mut quote = false;
    code.chars().map(|c| {
        quote ^= c == '"';
        match c {
            'n' | 'N' if !quote => 'm',
            c => c,
        }
    }).collect()
}

/// The signs for texts: "@" a letter or a space, "&" a letter or nothing, "<" and ">" the letter case, "!" from the left.
fn text_format(t: &str, code: &str) -> String {
    let code = code.split(';').next().unwrap_or("");
    let t: Vec<char> = if code.contains('<') { t.to_lowercase().chars().collect() } else if code.contains('>') { t.to_uppercase().chars().collect() } else { t.chars().collect() };
    let places = code.chars().filter(|c| matches!(c, '@' | '&')).count();
    if places == 0 {
        return t.into_iter().collect();
    }
    let left = code.contains('!');
    let empty = places.saturating_sub(t.len());
    let mut out = String::new();
    // What is longer than the places stands before the first one.
    let (mut seen, mut i) = (0, 0);
    let mut quote = false;
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quote = !quote,
            c if quote => out.push(c),
            '\\' => out.extend(chars.next()),
            '@' | '&' => {
                if seen == 0 && t.len() > places && !left {
                    out.extend(&t[..t.len() - places]);
                    i = t.len() - places;
                }
                let has = if left { i < t.len() } else { seen >= empty };
                if has && i < t.len() {
                    out.push(t[i]);
                    i += 1;
                } else if c == '@' {
                    out.push(' ');
                }
                seen += 1;
            }
            '<' | '>' | '!' => {}
            c => out.push(c),
        }
    }
    out.extend(t.get(i..).unwrap_or(&[]));
    out
}
