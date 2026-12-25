//! The first function library, ported from the Kotlin engine (rust/testdata/engine_cases.tsv runs on it), and the helpers the
//! other function files share. New functions go in the files beside this one (see `mod.rs`).

use crate::numfmt;
use crate::parser::{Grid, Parser, Val, R};
use crate::value::parse_number;
use std::cmp::Ordering;

pub(crate) fn err<T>(code: &str) -> R<T> {
    Err(code.to_string())
}

pub(crate) fn truthy(v: &Val) -> bool {
    matches!(v, Val::Bool(true)) || matches!(v, Val::Num(n) if *n != 0.0)
}

pub(crate) fn boolean(v: &Val) -> R<bool> {
    match v {
        Val::Bool(b) => Ok(*b),
        Val::Err(c) => Err(c.clone()),
        other => Ok(Parser::num(other)? != 0.0),
    }
}

pub(crate) fn grid(v: &Val) -> R<Grid> {
    match v {
        Val::Grid(g) => Ok(g.clone()),
        Val::Err(c) => Err(c.clone()),
        Val::Blank => Ok(Grid { rows: 1, cols: 1, cells: [None].into() }),
        other => Ok(Grid { rows: 1, cols: 1, cells: [Some(other.clone())].into() }),
    }
}

pub(crate) fn cell_out(v: &Option<Val>) -> Val {
    v.clone().unwrap_or(Val::Num(0.0))
}

pub(crate) fn int_arg(v: &Val) -> R<i64> {
    let d = Parser::num(v)?;
    if d.is_nan() || d > i32::MAX as f64 || d < i32::MIN as f64 {
        return err("#NUM!");
    }
    Ok(d.floor() as i64)
}

/// sign that is 0 for 0 (f64::signum gives 1 for +0).
pub(crate) fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// Values within 1e-9 of an integer count as that integer (0.1 + 0.2 is 0.3 here).
pub(crate) fn snap(v: f64) -> f64 {
    let r = v.round_ties_even();
    if (v - r).abs() < 1e-9 * 1f64.max(v.abs()) {
        r
    } else {
        v
    }
}
pub(crate) fn up(v: f64) -> f64 {
    snap(v).ceil()
}
pub(crate) fn down(v: f64) -> f64 {
    snap(v).floor()
}

pub(crate) fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// Ordering inside one type (numbers, text without case, booleans); None when the two cannot be compared.
pub(crate) fn order(a: &Option<Val>, b: &Val) -> Option<Ordering> {
    match (a, b) {
        (Some(Val::Num(x)), Val::Num(y)) => Some(x.partial_cmp(y).unwrap_or(Ordering::Equal)),
        (Some(Val::Text(x)), Val::Text(y)) => Some(lower(x).cmp(&lower(y))),
        (Some(Val::Bool(x)), Val::Bool(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

/// Wildcard match without case: * any run, ? one character, ~ escapes the next one.
pub(crate) fn wild(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = lower(pattern).chars().collect();
    let t: Vec<char> = lower(text).chars().collect();
    let mut toks: Vec<(char, u8)> = Vec::new();
    let mut k = 0;
    while k < p.len() {
        let ch = p[k];
        if ch == '~' && k + 1 < p.len() {
            toks.push((p[k + 1], 0));
            k += 2;
            continue;
        }
        toks.push((ch, if ch == '*' { 2 } else if ch == '?' { 1 } else { 0 }));
        k += 1;
    }
    let (mut ti, mut pi, mut star, mut mark) = (0usize, 0usize, usize::MAX, 0usize);
    while ti < t.len() {
        if pi < toks.len() && (toks[pi].1 == 1 || (toks[pi].1 == 0 && toks[pi].0 == t[ti])) {
            ti += 1;
            pi += 1;
        } else if pi < toks.len() && toks[pi].1 == 2 {
            star = pi;
            pi += 1;
            mark = ti;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < toks.len() && toks[pi].1 == 2 {
        pi += 1;
    }
    pi == toks.len()
}

pub(crate) fn text_eq_or_wild(cell: &Option<Val>, v: &Val) -> bool {
    order(cell, v) == Some(Ordering::Equal)
        || matches!((v, cell), (Val::Text(p), Some(Val::Text(t))) if wild(p, t))
}

pub(crate) struct Crit {
    pub(crate) op: &'static str,
    pub(crate) num: Option<f64>,
    pub(crate) text: String,
    pub(crate) boolean: Option<bool>,
}

pub(crate) fn crit(v: &Val) -> R<Crit> {
    Ok(match v {
        Val::Num(n) => Crit { op: "=", num: Some(*n), text: numfmt::fmt(*n), boolean: None },
        Val::Bool(b) => Crit { op: "=", num: None, text: if *b { "TRUE" } else { "FALSE" }.into(), boolean: Some(*b) },
        Val::Err(c) => return Err(c.clone()),
        Val::Grid(_) | Val::Lambda(_) => return err("#VALUE!"),
        Val::Blank => Crit { op: "=", num: None, text: String::new(), boolean: None },
        Val::Text(s) => {
            let op = ["<>", ">=", "<=", "=", ">", "<"].into_iter().find(|o| s.starts_with(o)).unwrap_or("");
            let rest = s[op.len()..].to_string();
            let num = if rest.trim().is_empty() { None } else { super::text::text_to_number(&rest) };
            let boolean = match rest.to_uppercase().as_str() {
                "TRUE" => Some(true),
                "FALSE" => Some(false),
                _ => None,
            };
            Crit { op: if op.is_empty() { "=" } else { op }, num, text: rest, boolean }
        }
    })
}

pub(crate) fn test(op: &str, c: Ordering) -> bool {
    match op {
        "=" => c == Ordering::Equal,
        "<>" => c != Ordering::Equal,
        "<" => c == Ordering::Less,
        ">" => c == Ordering::Greater,
        "<=" => c != Ordering::Greater,
        _ => c != Ordering::Less,
    }
}

pub(crate) fn matches(c: &Crit, cell: &Option<Val>) -> bool {
    if matches!(cell, Some(Val::Err(_))) {
        return false;
    }
    if let Some(n) = c.num {
        return match cell {
            Some(Val::Num(x)) => test(c.op, x.partial_cmp(&n).unwrap_or(Ordering::Equal)),
            _ => c.op == "<>",
        };
    }
    if let Some(b) = c.boolean {
        return match cell {
            Some(Val::Bool(x)) => test(c.op, x.cmp(&b)),
            _ => c.op == "<>",
        };
    }
    let blank = cell.is_none() || matches!(cell, Some(Val::Text(t)) if t.is_empty());
    if c.text.is_empty() {
        return match c.op {
            "=" => blank,
            "<>" => !blank,
            _ => false,
        };
    }
    let Some(Val::Text(t)) = cell else { return c.op == "<>" };
    match c.op {
        "=" => wild(&c.text, t),
        "<>" => !wild(&c.text, t),
        op => test(op, lower(t).cmp(&lower(&c.text))),
    }
}

/// Positions of the cells of `shape` that meet every (range, criterion) pair; the ranges must have `shape`'s size.
pub(crate) fn selected(shape: &Grid, pairs: &[(&Val, &Val)]) -> R<Vec<usize>> {
    let mut tests = Vec::new();
    for (r, c) in pairs {
        let g = grid(r)?;
        if g.rows != shape.rows || g.cols != shape.cols {
            return err("#VALUE!");
        }
        tests.push((g, crit(c)?));
    }
    Ok((0..shape.cells.len()).filter(|&k| tests.iter().all(|(g, c)| matches(c, &g.cells[k]))).collect())
}

pub(crate) fn sample(n: &[f64], pop: bool) -> R<f64> {
    if n.len() < if pop { 1 } else { 2 } {
        return err("#DIV/0!");
    }
    let m = n.iter().sum::<f64>() / n.len() as f64;
    let ss: f64 = n.iter().map(|x| (x - m) * (x - m)).sum();
    Ok(ss / if pop { n.len() as f64 } else { (n.len() - 1) as f64 })
}

pub(crate) use crate::numfmt::{civil, days_from_civil, epoch};

pub(crate) fn serial_date(v: &Val) -> R<(i64, i64, i64)> {
    let d = Parser::num(v)?;
    if !(0.0..=2_958_465.0).contains(&d) {
        return err("#NUM!");
    }
    Ok(civil(d.floor() as i64 + epoch()))
}

/// Today as a day number (UTC).
pub(crate) fn today_serial() -> f64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    (secs / 86400.0).floor() - epoch() as f64
}

pub(crate) const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

pub(crate) fn month_days(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
}

/// DATEVALUE: a date written as text to a day number, by the same rules as `Functions.dateValue` in the Kotlin engine:
/// "2026-03-14", "3/14/2026" (month first), "14 March 2026", "March 14, 2026", "2026MARCH14"; no year means `this_year`;
/// two-digit years 00-29 are 2000-2029, 30-99 are 1930-1999.
pub fn date_value(text: &str, this_year: i64) -> Option<i64> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        let kind = |c: char| if c.is_ascii_digit() { 1 } else if c.is_ascii_alphabetic() { 2 } else { 0 };
        if kind(ch) == 0 || (!cur.is_empty() && cur.chars().next().map(kind) != Some(kind(ch))) {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        }
        if kind(ch) != 0 {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut month = 0i64;
    let mut nums: Vec<String> = Vec::new();
    for t in tokens {
        if t.as_bytes()[0].is_ascii_digit() {
            nums.push(t);
            continue;
        }
        let low = t.to_lowercase();
        let i = MONTHS.iter().position(|m| t.len() >= 3 && m.starts_with(&low))?;
        if month != 0 {
            return None;
        }
        month = i as i64 + 1;
    }
    let year = |t: &str| -> Option<i64> {
        let v: i64 = t.parse().ok()?;
        Some(if t.len() <= 2 { if v < 30 { 2000 + v } else { 1900 + v } } else { v })
    };
    let num = |t: &str| t.parse::<i64>().ok();
    let (y, m, d) = if month != 0 {
        let yi = nums.iter().position(|t| t.len() >= 3 || num(t).unwrap_or(0) > 31);
        let rest: Vec<&String> = nums.iter().enumerate().filter(|(i, _)| Some(*i) != yi).map(|(_, t)| t).collect();
        match (yi, rest.len(), nums.len()) {
            (Some(i), 1, _) => (year(&nums[i])?, month, num(rest[0])?),
            (None, _, 1) => (this_year, month, num(&nums[0])?),
            (None, _, 2) => (year(&nums[1])?, month, num(&nums[0])?),
            _ => return None,
        }
    } else if nums.len() == 3 && nums[0].len() >= 3 {
        (year(&nums[0])?, num(&nums[1])?, num(&nums[2])?)
    } else if nums.len() == 3 {
        (year(&nums[2])?, num(&nums[0])?, num(&nums[1])?)
    } else if nums.len() == 2 && nums.iter().all(|t| t.len() <= 2) {
        (this_year, num(&nums[0])?, num(&nums[1])?)
    } else {
        return None;
    };
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > month_days(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d) - epoch())
}

pub(crate) fn u16s(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(crate) fn from16(v: &[u16]) -> String {
    String::from_utf16_lossy(v)
}
pub(crate) fn find16(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return if from <= hay.len() { Some(from) } else { None };
    }
    if needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

pub(crate) fn call(name: &str, args: &[Val]) -> R<Val> {
    let a = |k: usize| -> R<&Val> { args.get(k).ok_or_else(|| "#ERR!".to_string()) };
    let flat = || -> Vec<Val> {
        let mut o = Vec::new();
        for v in args {
            match v {
                Val::Grid(g) => o.extend(g.cells.iter().flatten().cloned()),
                Val::Blank => {}
                x => o.push(x.clone()),
            }
        }
        o
    };
    let nums = || -> R<Vec<f64>> {
        let mut o = Vec::new();
        for v in flat() {
            match v {
                Val::Num(n) => o.push(n),
                Val::Err(c) => return Err(c),
                _ => {}
            }
        }
        Ok(o)
    };
    let num = |k: usize| -> R<f64> { Parser::num(a(k)?) };
    let text = |k: usize| -> R<String> { Parser::text(a(k)?) };
    let need = |n: usize| -> R<()> { if args.len() < n { err("#ERR!") } else { Ok(()) } };
    let mean = |n: &[f64]| n.iter().sum::<f64>() / n.len() as f64;
    let first_err = |l: &[Val]| -> R<()> {
        match l.iter().find(|v| matches!(v, Val::Err(_))) {
            Some(Val::Err(c)) => Err(c.clone()),
            _ => Ok(()),
        }
    };
    Ok(match name {
        "SUM" => Val::Num(nums()?.iter().sum()),
        "PRODUCT" => Val::Num(nums()?.iter().product()),
        "AVERAGE" | "AVG" => {
            let n = nums()?;
            if n.is_empty() {
                return err("#DIV/0!");
            }
            Val::Num(mean(&n))
        }
        "MIN" => Val::Num(nums()?.into_iter().reduce(f64::min).unwrap_or(0.0)),
        "MAX" => Val::Num(nums()?.into_iter().reduce(f64::max).unwrap_or(0.0)),
        "COUNT" => Val::Num(nums()?.len() as f64),
        "COUNTA" => Val::Num(flat().len() as f64),
        "COUNTBLANK" => {
            let mut n = 0;
            for v in args {
                n += grid(v)?.cells.iter().filter(|c| c.is_none() || matches!(c, Some(Val::Text(t)) if t.is_empty())).count();
            }
            Val::Num(n as f64)
        }
        "MEDIAN" => {
            let mut n = nums()?;
            if n.is_empty() {
                return err("#NUM!");
            }
            n.sort_by(|x, y| x.partial_cmp(y).unwrap_or(Ordering::Equal));
            let h = n.len() / 2;
            Val::Num(if n.len() % 2 == 1 { n[h] } else { (n[h - 1] + n[h]) / 2.0 })
        }
        "STDEV" | "STDEV.S" => Val::Num(sample(&nums()?, false)?.sqrt()),
        "STDEVP" | "STDEV.P" => Val::Num(sample(&nums()?, true)?.sqrt()),
        "VAR" | "VAR.S" => Val::Num(sample(&nums()?, false)?),
        "VARP" | "VAR.P" => Val::Num(sample(&nums()?, true)?),
        "SUMPRODUCT" => {
            need(1)?;
            let gs: Vec<Grid> = args.iter().map(grid).collect::<R<_>>()?;
            let g0 = &gs[0];
            if gs.iter().any(|g| g.rows != g0.rows || g.cols != g0.cols) {
                return err("#VALUE!");
            }
            let mut total = 0.0;
            for k in 0..g0.cells.len() {
                let mut p = 1.0;
                for g in &gs {
                    p *= match &g.cells[k] {
                        Some(Val::Num(v)) => *v,
                        Some(Val::Err(c)) => return Err(c.clone()),
                        _ => 0.0,
                    };
                }
                total += p;
            }
            Val::Num(total)
        }
        "ABS" => Val::Num(num(0)?.abs()),
        "SQRT" => {
            let n = num(0)?;
            if n < 0.0 {
                return err("#NUM!");
            }
            Val::Num(n.sqrt())
        }
        "ROUND" => {
            let x = num(0)?;
            let d = if args.len() > 1 { num(1)? as i32 } else { 0 };
            let m = 10f64.powf(d as f64);
            let scaled = x * m;
            if scaled.is_nan() {
                return err("#ERR!");
            }
            let r = (scaled + 0.5).floor().clamp(i32::MIN as f64, i32::MAX as f64); // Kotlin roundToInt: ties toward +inf, saturating
            Val::Num(r / m)
        }
        "ROUNDUP" | "ROUNDDOWN" => {
            let x = num(0)?;
            let d = if args.len() > 1 { int_arg(a(1)?)? } else { 0 };
            let m = 10f64.powf(d as f64);
            let v = x.abs() * m;
            let r = if name == "ROUNDUP" { up(v) } else { down(v) };
            Val::Num(sign(x) * r / m)
        }
        "TRUNC" => {
            let x = num(0)?;
            let d = if args.len() > 1 { int_arg(a(1)?)? } else { 0 };
            let m = 10f64.powf(d as f64);
            Val::Num(sign(x) * down(x.abs() * m) / m)
        }
        "INT" => Val::Num(down(num(0)?)),
        "CEILING" | "FLOOR" => {
            let x = num(0)?;
            let sig = if args.len() > 1 { num(1)? } else { 1.0 };
            if sig == 0.0 {
                Val::Num(0.0)
            } else {
                if x > 0.0 && sig < 0.0 {
                    return err("#NUM!");
                }
                let q = x / sig;
                Val::Num((if name == "CEILING" { up(q) } else { down(q) }) * sig)
            }
        }
        "SIGN" => Val::Num(sign(num(0)?)),
        "EXP" => Val::Num(num(0)?.exp()),
        "LN" => {
            let x = num(0)?;
            if x <= 0.0 {
                return err("#NUM!");
            }
            Val::Num(x.ln())
        }
        "LOG10" => {
            let x = num(0)?;
            if x <= 0.0 {
                return err("#NUM!");
            }
            Val::Num(x.log10())
        }
        "LOG" => {
            let x = num(0)?;
            let b = if args.len() > 1 { num(1)? } else { 10.0 };
            if x <= 0.0 || b <= 0.0 || b == 1.0 {
                return err("#NUM!");
            }
            Val::Num(x.ln() / b.ln())
        }
        "PI" => Val::Num(std::f64::consts::PI),
        "POWER" => Val::Num(crate::parser::power(num(0)?, num(1)?)?),
        "MOD" => {
            let d = num(1)?;
            if d == 0.0 {
                return err("#DIV/0!");
            }
            let x = num(0)?;
            Val::Num(x - d * (x / d).floor())
        }
        "IF" => {
            if boolean(a(0)?)? {
                a(1)?.clone()
            } else {
                args.get(2).cloned().unwrap_or(Val::Bool(false))
            }
        }
        "IFERROR" => {
            let v = a(0)?;
            if matches!(v, Val::Err(_)) { a(1)?.clone() } else { v.clone() }
        }
        "IFNA" => {
            let v = a(0)?;
            if matches!(v, Val::Err(c) if c == "#N/A") { a(1)?.clone() } else { v.clone() }
        }
        "CHOOSE" => {
            let k = int_arg(a(0)?)?;
            if k < 1 || k as usize >= args.len() {
                return err("#VALUE!");
            }
            args[k as usize].clone()
        }
        "AND" => {
            let l = flat();
            first_err(&l)?;
            Val::Bool(l.iter().all(truthy))
        }
        "OR" => {
            let l = flat();
            first_err(&l)?;
            Val::Bool(l.iter().any(truthy))
        }
        "NOT" => Val::Bool(!boolean(a(0)?)?),
        "ISBLANK" => Val::Bool(matches!(a(0)?, Val::Blank)),
        "ISNUMBER" => Val::Bool(matches!(a(0)?, Val::Num(_))),
        "ISTEXT" => Val::Bool(matches!(a(0)?, Val::Text(_))),
        "ISLOGICAL" => Val::Bool(matches!(a(0)?, Val::Bool(_))),
        "ISERROR" => Val::Bool(matches!(a(0)?, Val::Err(_))),
        "ISNA" => Val::Bool(matches!(a(0)?, Val::Err(c) if c == "#N/A")),
        "LEN" => Val::Num(text(0)?.encode_utf16().count() as f64),
        "UPPER" => Val::Text(text(0)?.to_uppercase()),
        "LOWER" => Val::Text(text(0)?.to_lowercase()),
        "PROPER" => {
            let mut out = String::new();
            let mut prev = false;
            for ch in text(0)?.chars() {
                if prev {
                    out.extend(ch.to_lowercase());
                } else {
                    out.extend(ch.to_uppercase());
                }
                prev = ch.is_alphabetic();
            }
            Val::Text(out)
        }
        "TRIM" => Val::Text(text(0)?.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")),
        "CONCAT" | "CONCATENATE" => {
            let mut s = String::new();
            for v in flat() {
                s.push_str(&Parser::text(&v)?);
            }
            Val::Text(s)
        }
        "TEXTJOIN" => {
            need(3)?;
            let d = text(0)?;
            let skip = boolean(a(1)?)?;
            let mut parts = Vec::new();
            for v in &args[2..] {
                let items: Vec<Val> = match v {
                    Val::Grid(g) => g.cells.iter().map(|c| c.clone().unwrap_or(Val::Text(String::new()))).collect(),
                    Val::Blank => vec![Val::Text(String::new())],
                    x => vec![x.clone()],
                };
                for it in items {
                    let t = Parser::text(&it)?;
                    if !skip || !t.is_empty() {
                        parts.push(t);
                    }
                }
            }
            Val::Text(parts.join(&d))
        }
        "LEFT" | "RIGHT" => {
            let t = u16s(&text(0)?);
            let n = if args.len() > 1 { int_arg(a(1)?)? } else { 1 };
            if n < 0 {
                return err("#VALUE!");
            }
            let n = (n as usize).min(t.len());
            Val::Text(if name == "LEFT" { from16(&t[..n]) } else { from16(&t[t.len() - n..]) })
        }
        "MID" => {
            let t = u16s(&text(0)?);
            let st = int_arg(a(1)?)?;
            let n = int_arg(a(2)?)?;
            if st < 1 || n < 0 {
                return err("#VALUE!");
            }
            let st = st as usize;
            if st > t.len() {
                Val::Text(String::new())
            } else {
                Val::Text(from16(&t[st - 1..t.len().min(st - 1 + n as usize)]))
            }
        }
        "FIND" | "SEARCH" => {
            let (needle, hay) = if name == "FIND" { (text(0)?, text(1)?) } else { (lower(&text(0)?), lower(&text(1)?)) };
            let (n16, h16) = (u16s(&needle), u16s(&hay));
            let st = if args.len() > 2 { int_arg(a(2)?)? } else { 1 };
            if st < 1 || st as usize > h16.len() + 1 {
                return err("#VALUE!");
            }
            match find16(&h16, &n16, st as usize - 1) {
                Some(i) => Val::Num((i + 1) as f64),
                None => return err("#VALUE!"),
            }
        }
        "SUBSTITUTE" => {
            let (t, old, new) = (text(0)?, text(1)?, text(2)?);
            if old.is_empty() {
                Val::Text(t)
            } else if args.len() > 3 {
                let n = int_arg(a(3)?)?;
                if n < 1 {
                    return err("#VALUE!");
                }
                match t.match_indices(&old).nth(n as usize - 1) {
                    Some((at, _)) => Val::Text(format!("{}{}{}", &t[..at], new, &t[at + old.len()..])),
                    None => Val::Text(t),
                }
            } else {
                Val::Text(t.replace(&old, &new))
            }
        }
        "REPT" => {
            let t = text(0)?;
            let n = int_arg(a(1)?)?;
            if n < 0 || t.encode_utf16().count() as i64 * n > 32767 {
                return err("#VALUE!");
            }
            Val::Text(t.repeat(n as usize))
        }
        "EXACT" => Val::Bool(text(0)? == text(1)?),
        "VALUE" => match a(0)? {
            Val::Num(n) => Val::Num(*n),
            v => {
                let t = Parser::text(v)?;
                let t = t.trim();
                if t.is_empty() {
                    return Ok(Val::Num(0.0)); // "" is 0, as in Google Sheets
                }
                match parse_number(t) {
                    Some(n) => Val::Num(n),
                    None => return err("#VALUE!"),
                }
            }
        },
        "ROWS" => Val::Num(grid(a(0)?)?.rows as f64),
        "COLUMNS" => Val::Num(grid(a(0)?)?.cols as f64),
        "SUMIF" | "AVERAGEIF" => {
            let r = grid(a(0)?)?;
            let rv = a(0)?;
            let pick = selected(&r, &[(rv, a(1)?)])?;
            let vals = match args.get(2) {
                Some(v) => grid(v)?,
                None => r.clone(),
            };
            let mut ns = Vec::new();
            for k in pick {
                let (rr, cc) = (k / r.cols, k % r.cols);
                if rr < vals.rows && cc < vals.cols {
                    if let Some(Val::Num(n)) = vals.at(rr, cc) {
                        ns.push(*n);
                    }
                }
            }
            if name == "SUMIF" {
                Val::Num(ns.iter().sum())
            } else if ns.is_empty() {
                return err("#DIV/0!");
            } else {
                Val::Num(mean(&ns))
            }
        }
        "COUNTIF" => {
            let r = grid(a(0)?)?;
            Val::Num(selected(&r, &[(a(0)?, a(1)?)])?.len() as f64)
        }
        "SUMIFS" | "AVERAGEIFS" => {
            need(3)?;
            if args.len() % 2 == 0 {
                return err("#ERR!");
            }
            let vals = grid(a(0)?)?;
            let pairs: Vec<(&Val, &Val)> = (1..args.len()).step_by(2).map(|k| (&args[k], &args[k + 1])).collect();
            let ns: Vec<f64> = selected(&vals, &pairs)?.into_iter().filter_map(|k| match &vals.cells[k] { Some(Val::Num(n)) => Some(*n), _ => None }).collect();
            if name == "SUMIFS" {
                Val::Num(ns.iter().sum())
            } else if ns.is_empty() {
                return err("#DIV/0!");
            } else {
                Val::Num(mean(&ns))
            }
        }
        "COUNTIFS" => {
            need(2)?;
            if args.len() % 2 == 1 {
                return err("#ERR!");
            }
            let shape = grid(a(0)?)?;
            let pairs: Vec<(&Val, &Val)> = (0..args.len()).step_by(2).map(|k| (&args[k], &args[k + 1])).collect();
            Val::Num(selected(&shape, &pairs)?.len() as f64)
        }
        "VLOOKUP" | "HLOOKUP" => {
            let v = a(0)?;
            if let Val::Err(c) = v {
                return Err(c.clone());
            }
            let g = grid(a(1)?)?;
            let k = int_arg(a(2)?)?;
            let approx = if args.len() > 3 { boolean(a(3)?)? } else { true };
            let vert = name == "VLOOKUP";
            let (n, width) = if vert { (g.rows, g.cols) } else { (g.cols, g.rows) };
            if k < 1 {
                return err("#VALUE!");
            }
            if k as usize > width {
                return err("#REF!");
            }
            let k = k as usize;
            let key = |i: usize| if vert { g.at(i, 0) } else { g.at(0, i) };
            let out = |i: usize| cell_out(if vert { g.at(i, k - 1) } else { g.at(k - 1, i) });
            if !approx {
                let hit = super::keys::first(&g.cells, 0, if vert { g.cols } else { 1 }, n, v);
                return match hit.unwrap_or_else(|| (0..n).find(|i| text_eq_or_wild(key(*i), v))) {
                    Some(i) => Ok(out(i)),
                    None => err("#N/A"),
                };
            }
            let mut hit = None;
            for i in 0..n {
                match order(key(i), v) {
                    None => continue,
                    Some(Ordering::Greater) => break,
                    Some(_) => hit = Some(i),
                }
            }
            match hit {
                Some(i) => out(i),
                None => return err("#N/A"),
            }
        }
        "MATCH" => {
            let v = a(0)?;
            if let Val::Err(c) = v {
                return Err(c.clone());
            }
            let g = grid(a(1)?)?;
            if !g.is_line() {
                return err("#N/A");
            }
            let t = if args.len() > 2 { int_arg(a(2)?)?.clamp(-1, 1) } else { 1 };
            let mut hit = None;
            if t == 0 {
                hit = super::keys::first(&g.cells, 0, 1, g.cells.len(), v).unwrap_or_else(|| g.cells.iter().position(|c| text_eq_or_wild(c, v)));
            }
            for (i, c) in g.cells.iter().enumerate().filter(|_| t != 0) {
                match order(c, v) {
                    None => continue,
                    Some(o) => {
                        let ok = if t == 1 { o != Ordering::Greater } else { o != Ordering::Less };
                        if ok {
                            hit = Some(i);
                        } else {
                            break;
                        }
                    }
                }
            }
            match hit {
                Some(i) => Val::Num((i + 1) as f64),
                None => return err("#N/A"),
            }
        }
        "INDEX" => {
            let g = grid(a(0)?)?;
            let (r, c) = if args.len() < 3 {
                let k = int_arg(a(1)?)?;
                if g.rows == 1 { (1, k) } else { (k, 1) }
            } else {
                (int_arg(a(1)?)?, int_arg(a(2)?)?)
            };
            if r < 1 || c < 1 {
                return err("#VALUE!");
            }
            if r as usize > g.rows || c as usize > g.cols {
                return err("#REF!");
            }
            cell_out(g.at(r as usize - 1, c as usize - 1))
        }
        "XLOOKUP" => {
            let v = a(0)?;
            if let Val::Err(c) = v {
                return Err(c.clone());
            }
            let look = grid(a(1)?)?;
            let ret = grid(a(2)?)?;
            if !look.is_line() || !ret.is_line() || ret.cells.len() != look.cells.len() {
                return err("#VALUE!");
            }
            for (i, c) in look.cells.iter().enumerate() {
                if text_eq_or_wild(c, v) {
                    return Ok(cell_out(&ret.cells[i]));
                }
            }
            match args.get(3) {
                Some(x) => x.clone(),
                None => return err("#N/A"),
            }
        }
        "DATE" => {
            let mut y = int_arg(a(0)?)?;
            let m = int_arg(a(1)?)?;
            let d = int_arg(a(2)?)?;
            if (0..=1899).contains(&y) {
                y += 1900;
            }
            y += (m - 1).div_euclid(12);
            let m = (m - 1).rem_euclid(12) + 1;
            let serial = days_from_civil(y, m, 1) + d - 1 - epoch();
            if serial < 0 {
                return err("#NUM!");
            }
            Val::Num(serial as f64)
        }
        "YEAR" => Val::Num(serial_date(a(0)?)?.0 as f64),
        "MONTH" => Val::Num(serial_date(a(0)?)?.1 as f64),
        "DAY" => Val::Num(serial_date(a(0)?)?.2 as f64),
        "WEEKDAY" => {
            let d = num(0)?.floor();
            if !(0.0..=2_958_465.0).contains(&d) {
                return err("#NUM!");
            }
            // 0 is Sunday.
            let day = (d as i64 + epoch() + 4).rem_euclid(7);
            let first = match args.get(1) {
                None | Some(Val::Blank) => 1,
                Some(v) => int_arg(v)?,
            };
            // The type: the day that is number 1, or type 3, where Monday is 0.
            Val::Num(match first {
                1 | 17 => day + 1,
                2 | 11 => (day + 6) % 7 + 1,
                3 => (day + 6) % 7,
                12..=16 => (day + 17 - first) % 7 + 1,
                _ => return err("#NUM!"),
            } as f64)
        }
        "DATEVALUE" => {
            let this_year = civil(today_serial() as i64 + epoch()).0;
            match date_value(&text(0)?, this_year) {
                Some(v) => Val::Num(v as f64),
                None => return err("#VALUE!"),
            }
        }
        "EOMONTH" => {
            let (y, m, _) = serial_date(a(0)?)?;
            let total = y * 12 + (m - 1) + int_arg(a(1)?)?;
            let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            let serial = days_from_civil(ny, nm, month_days(ny, nm)) - epoch();
            if serial < 0 {
                return err("#NUM!");
            }
            Val::Num(serial as f64)
        }
        // The Rust engine has no time zone data: TODAY / NOW are UTC here (the app evaluates with the Kotlin engine, in local time).
        "TODAY" | "NOW" => {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
            let days = (secs / 86400.0).floor();
            Val::Num(if name == "TODAY" { today_serial() } else { today_serial() + (secs - days * 86400.0) / 86400.0 })
        }
        _ => return err("#NAME?"),
    })
}
