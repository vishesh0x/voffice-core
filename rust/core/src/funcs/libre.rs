//! Functions that only LibreOffice and OpenOffice have, and the ones that work in another way in an OpenDocument file: text counted
//! in bytes (a letter of Chinese, Japanese or Korean is two) and date functions of their add-ins.

use super::base::{err, grid, int_arg};
use super::date::{day_arg, ymd};
use super::search::rules;
use super::Ctx;
use crate::parser::{work_charge, Grid, Parser, Val, R};

pub(super) const ELEMENTWISE: &[&str] = &["ROT13", "ERRORTYPE", "WEEKSINYEAR", "WEEKS", "COLOR"];

pub(super) const HELP: &[(&str, &str, &str)] = &[
    ("ROT13", "ROT13(text)", "Each letter moved by 13 places in the alphabet (LibreOffice)."),
    ("ERRORTYPE", "ERRORTYPE(value)", "The number that LibreOffice gives an error."),
    ("WEEKSINYEAR", "WEEKSINYEAR(date)", "The number of weeks in the year of a date (LibreOffice)."),
    ("COLOR", "COLOR(red, green, blue, [alpha])", "A colour as one number (LibreOffice)."),
    ("FOURIER", "FOURIER(array, by_columns, [inverse], [polar], [smallest])", "The discrete Fourier transform of a list of numbers (LibreOffice)."),
];

type Func = fn(&[Val], &Ctx) -> R<Val>;

pub(super) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let f: Func = match name {
        "ROT13" => |a, _| {
            let turn = |c: char, base: u8| ((c as u8 - base + 13) % 26 + base) as char;
            Ok(Val::Text(text(a, 0)?.chars().map(|c| if c.is_ascii_lowercase() { turn(c, b'a') } else if c.is_ascii_uppercase() { turn(c, b'A') } else { c }).collect()))
        },
        "ERRORTYPE" => |a, _| match a.first() {
            Some(Val::Err(e)) => Ok(Val::Num(match e.as_str() {
                "#N/A" => 32767.0,
                "#NULL!" => 521.0,
                "#DIV/0!" => 532.0,
                "#REF!" => 524.0,
                "#NAME?" => 525.0,
                "#NUM!" => 503.0,
                "#CIRC!" => 522.0,
                "#ERR!" => 509.0,
                _ => 519.0,
            })),
            Some(_) => err("#N/A"),
            None => err("#ERR!"),
        },
        "WEEKSINYEAR" => |a, _| {
            let (y, _, _) = ymd(day_arg(arg(a, 0)?)?);
            // December 28 is always in the last week.
            Ok(Val::Num(super::date::iso_week(super::date::serial(y, 12, 28)) as f64))
        },
        // Whole weeks (type 0), or the weeks from Monday to Sunday that lie between.
        "WEEKS" => |a, _| {
            let (s, e) = (day_arg(arg(a, 0)?)?, day_arg(arg(a, 1)?)?);
            let kind = a.get(2).map_or(Ok(0), int_arg)?;
            let monday = |d: i64| d - super::date::weekday_mon0(d) as i64;
            Ok(Val::Num(if kind == 0 { (e - s) / 7 } else { (monday(e) - monday(s)) / 7 } as f64))
        },
        "COLOR" => |a, _| {
            let part = |k: usize| -> R<u32> { u32::try_from(int_arg(arg(a, k)?)?).ok().filter(|v| *v < 256).ok_or_else(|| "#NUM!".to_string()) };
            let alpha = if a.len() > 3 { part(3)? } else { 0 };
            Ok(Val::Num((alpha << 24 | part(0)? << 16 | part(1)? << 8 | part(2)?) as f64))
        },
        "FOURIER" => |a, _| fourier(a),
        "NETWORKDAYS" if args.len() == 4 => networkdays,
        "LENB" if rules().odf => |a, _| Ok(Val::Num(cells(&text(a, 0)?).len() as f64)),
        "LEFTB" if rules().odf => |a, _| {
            let t = cells(&text(a, 0)?);
            let n = count(a, 1)?.min(t.len());
            Ok(Val::Text(joined(&t[..n])))
        },
        "RIGHTB" if rules().odf => |a, _| {
            let t = cells(&text(a, 0)?);
            let n = count(a, 1)?.min(t.len());
            Ok(Val::Text(joined(&t[t.len() - n..])))
        },
        "MIDB" if rules().odf => |a, _| {
            let t = cells(&text(a, 0)?);
            let (st, n) = (int_arg(arg(a, 1)?)?, int_arg(arg(a, 2)?)?);
            if st < 1 || n < 0 {
                return err("#VALUE!");
            }
            let from = (st as usize - 1).min(t.len());
            Ok(Val::Text(joined(&t[from..(from + n as usize).min(t.len())])))
        },
        "REPLACEB" if rules().odf => |a, _| {
            let t = cells(&text(a, 0)?);
            let (st, n) = (int_arg(arg(a, 1)?)?, int_arg(arg(a, 2)?)?);
            if st < 1 || n < 0 {
                return err("#VALUE!");
            }
            let from = (st as usize - 1).min(t.len());
            let to = (from + n as usize).min(t.len());
            Ok(Val::Text(format!("{}{}{}", joined(&t[..from]), text(a, 3)?, joined(&t[to..]))))
        },
        "FINDB" | "SEARCHB" if rules().odf => {
            let name = if name == "FINDB" { "FIND" } else { "SEARCH" };
            return Some((|| {
                let t = text(args, 1)?;
                let st = args.get(2).map_or(Ok(1), int_arg)?;
                let t2 = cells(&t);
                if st < 1 || st as usize > t2.len() {
                    return err("#VALUE!");
                }
                // The start in letters, and the place found back in bytes.
                let before = |n: usize| t2[..n].iter().filter(|c| c.1 != Half::Right).count();
                let from = before(st as usize - 1) + 1;
                let one = [arg(args, 0)?.clone(), Val::Text(t.clone()), Val::Num(from as f64)];
                match super::text::call(name, &one, cx).unwrap_or_else(|| super::base::call(name, &one))? {
                    Val::Num(n) => Ok(Val::Num((t.chars().take(n as usize - 1).map(width).sum::<usize>() + 1) as f64)),
                    v => Ok(v),
                }
            })());
        }
        _ => return None,
    };
    Some(f(args, cx))
}

fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}
fn text(args: &[Val], k: usize) -> R<String> {
    Parser::text(arg(args, k)?)
}
/// A number of bytes; 1 when it is left out.
fn count(args: &[Val], k: usize) -> R<usize> {
    let n = args.get(k).map_or(Ok(1), int_arg)?;
    usize::try_from(n).or_else(|_| err("#VALUE!"))
}

// ---- text in bytes ----

/// A letter takes one place or two; these are the halves of one that takes two.
#[derive(Clone, Copy, PartialEq)]
enum Half {
    Whole,
    Left,
    Right,
}

/// 2 for a letter of Chinese, Japanese or Korean, or a picture; else 1.
fn width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 => 2,
        n if n > 0xFFFF => 2,
        _ => 1,
    }
}

fn cells(t: &str) -> Vec<(char, Half)> {
    let mut out = Vec::with_capacity(t.len());
    for c in t.chars() {
        if width(c) == 1 {
            out.push((c, Half::Whole));
        } else {
            out.extend([(c, Half::Left), (c, Half::Right)]);
        }
    }
    out
}

/// The text of a part; half a letter is a space.
fn joined(t: &[(char, Half)]) -> String {
    let mut out = String::new();
    let mut k = 0;
    while let Some(&(c, half)) = t.get(k) {
        k += 1;
        match half {
            Half::Whole => out.push(c),
            Half::Left if t.get(k).is_some_and(|n| n.1 == Half::Right) => {
                out.push(c);
                k += 1;
            }
            _ => out.push(' '),
        }
    }
    out
}

// ---- dates ----

/// NETWORKDAYS(start, end, holidays, days): the fourth argument has a mark for each day of the week from Sunday on; the marked
/// ones are free.
fn networkdays(args: &[Val], cx: &Ctx) -> R<Val> {
    let g = grid(&args[3])?;
    let marks: Vec<bool> = g.cells.iter().map(|c| c.as_ref().is_some_and(super::base::truthy)).collect();
    let mut one = args[..3].to_vec();
    if marks.len() == 7 {
        // Monday first, as NETWORKDAYS.INTL has it.
        let week: String = (1..8).map(|k| if marks[k % 7] { '1' } else { '0' }).collect();
        one.insert(2, Val::Text(week));
        if let Some(v) = super::date::call("NETWORKDAYS.INTL", &one, cx) {
            return v;
        }
    }
    err("#VALUE!")
}

// ---- FOURIER ----

/// The discrete Fourier transform of `x` (real and imaginary parts).
fn dft(x: &[(f64, f64)], back: bool) -> Vec<(f64, f64)> {
    let n = x.len();
    if n <= 1 {
        return x.to_vec();
    }
    let sign = if back { 1.0 } else { -1.0 };
    let turn = |k: usize| {
        let a = sign * 2.0 * std::f64::consts::PI * k as f64 / n as f64;
        (a.cos(), a.sin())
    };
    let mul = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    // The smallest factor: the list is that many lists put into each other.
    let Some(p) = (2..).take_while(|p| p * p <= n).find(|p| n % p == 0).or(Some(n)).filter(|p| *p < n) else {
        return (0..n).map(|k| x.iter().enumerate().fold((0.0, 0.0), |s, (j, v)| { let t = mul(*v, turn(k * j % n)); (s.0 + t.0, s.1 + t.1) })).collect();
    };
    let m = n / p;
    let parts: Vec<Vec<(f64, f64)>> = (0..p).map(|r| dft(&x.iter().skip(r).step_by(p).copied().collect::<Vec<_>>(), back)).collect();
    (0..n).map(|k| parts.iter().enumerate().fold((0.0, 0.0), |s, (r, part)| { let t = mul(part[k % m], turn(k * r % n)); (s.0 + t.0, s.1 + t.1) })).collect()
}

/// FOURIER(array, by_columns, [inverse], [polar], [smallest]): two columns (or rows), the real and the imaginary part, or the size
/// and the angle. A size below `smallest` is 0.
fn fourier(args: &[Val]) -> R<Val> {
    let g = grid(arg(args, 0)?)?;
    let flag = |k: usize| -> R<bool> { args.get(k).map_or(Ok(false), super::base::boolean) };
    let by_columns = super::base::boolean(arg(args, 1)?)?;
    let (back, polar) = (flag(2)?, flag(3)?);
    let least = args.get(4).map_or(Ok(0.0), Parser::num)?;
    let (n, parts) = if by_columns { (g.rows, g.cols) } else { (g.cols, g.rows) };
    if parts > 2 {
        return err("#VALUE!");
    }
    // A list whose length is a large prime takes the square of it.
    let largest = (2..).take_while(|p| p * p <= n).fold(n, |m, p| { let mut m = m; while m % p == 0 && m > p { m /= p; } m });
    if !work_charge(n as u64 * largest as u64 / 16) {
        return err("#CALC!");
    }
    let at = |k: usize, part: usize| -> R<f64> {
        match if by_columns { g.at(k, part) } else { g.at(part, k) } {
            Some(Val::Text(_)) => err("#VALUE!"),
            Some(v) => Parser::num(v),
            None => Ok(0.0),
        }
    };
    let x = (0..n).map(|k| Ok((at(k, 0)?, if parts > 1 { at(k, 1)? } else { 0.0 }))).collect::<R<Vec<_>>>()?;
    let mut y = dft(&x, back);
    if back {
        y.iter_mut().for_each(|v| *v = (v.0 / n as f64, v.1 / n as f64));
    }
    if polar {
        for v in &mut y {
            let size = v.0.hypot(v.1);
            *v = if size < least { (0.0, 0.0) } else { (size, v.1.atan2(v.0)) };
        }
    }
    let one = |k: usize, part: usize| Val::Num(if part == 0 { y[k].0 } else { y[k].1 });
    Ok(Val::Grid(if by_columns { Grid::build(n, 2, one) } else { Grid::build(2, n, |r, c| one(c, r)) }))
}
