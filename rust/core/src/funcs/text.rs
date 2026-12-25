//! Text functions: character codes, cleaning, number-to-text (TEXT, FIXED, DOLLAR, BAHTTEXT), text-to-number (NUMBERVALUE,
//! VALUE), REPLACE and the B versions, TEXTBEFORE / TEXTAFTER / TEXTSPLIT, VALUETOTEXT / ARRAYTOTEXT, full-width and half-width
//! letters (ASC / DBCS), the REGEX functions and the Google Sheets SPLIT / JOIN / ISEMAIL / ISURL. Text positions count UTF-16
//! units as Excel does.

#[path = "text_format.rs"]
pub(crate) mod text_format;
use super::text_regex;

use super::base::{err, from16, int_arg, u16s};
use super::Ctx;
use crate::parser::{spread, Grid, Parser, Val, R};
use crate::value::parse_number;
use text_regex::Regex;

/// The functions of this group that work on single values (see `super::elementwise`). TEXTBEFORE and TEXTAFTER spread their
/// own arguments (a delimiter written as an array is a list of delimiters, not values to spread).
pub(crate) const ELEMENTWISE: &[&str] = &[
    "CHAR", "CODE", "UNICHAR", "UNICODE", "CLEAN", "T", "DOLLAR", "USDOLLAR", "FIXED", "NUMBERVALUE", "REPLACE", "TEXT", "VALUETOTEXT",
    "REGEXTEST", "REGEXREPLACE", "ISEMAIL", "ISURL", "ASC", "DBCS", "LEFTB", "RIGHTB", "MIDB", "LENB", "FINDB", "SEARCHB", "REPLACEB",
    "BAHTTEXT", "_XLFN.UNICHAR", "_XLFN.UNICODE", "_XLFN.NUMBERVALUE", "_XLFN.VALUETOTEXT", "_XLFN.REGEXTEST", "_XLFN.REGEXREPLACE",
];

/// Formula autocomplete: name, signature, what it does.
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("CHAR", "CHAR(number)", "The character with a code from 1 to 255 (Windows-1252)."),
    ("CODE", "CODE(text)", "The code (Windows-1252) of the first character of a text."),
    ("UNICHAR", "UNICHAR(number)", "The Unicode character with a code point."),
    ("UNICODE", "UNICODE(text)", "The Unicode code point of the first character."),
    ("CLEAN", "CLEAN(text)", "Removes the control characters (codes 0 to 31) from text."),
    ("T", "T(value)", "The value if it is text, else empty text."),
    ("N", "N(value)", "A value as a number: numbers stay, TRUE is 1, text is 0."),
    ("DOLLAR", "DOLLAR(number, [decimals])", "A number as currency text, for example $1,234.57."),
    ("USDOLLAR", "USDOLLAR(number, [decimals])", "A number as US dollar text, for example $1,234.57."),
    ("FIXED", "FIXED(number, [decimals], [no_commas])", "A number as text with a fixed number of decimals."),
    ("NUMBERVALUE", "NUMBERVALUE(text, [decimal_separator], [group_separator])", "Text to a number, with the separators you give."),
    ("REPLACE", "REPLACE(old_text, start_num, num_chars, new_text)", "Replaces part of a text, by position."),
    ("REPLACEB", "REPLACEB(old_text, start_num, num_bytes, new_text)", "Replaces part of a text, by position (same as REPLACE)."),
    ("LEFTB", "LEFTB(text, [num_bytes])", "The first characters of a text (same as LEFT)."),
    ("RIGHTB", "RIGHTB(text, [num_bytes])", "The last characters of a text (same as RIGHT)."),
    ("MIDB", "MIDB(text, start_num, num_bytes)", "Characters from the middle of a text (same as MID)."),
    ("LENB", "LENB(text)", "The length of a text (same as LEN)."),
    ("FINDB", "FINDB(find_text, within_text, [start_num])", "The position of a text in another, with case (same as FIND)."),
    ("SEARCHB", "SEARCHB(find_text, within_text, [start_num])", "The position of a text in another, with wildcards (as SEARCH)."),
    ("SEARCH", "SEARCH(find_text, within_text, [start_num])", "The position of a text in another, without case, with * and ?."),
    ("VALUE", "VALUE(text)", "Text that shows a number, percent, date or time to a number."),
    ("TEXT", "TEXT(value, format_text)", "A value as text in a number format, for example \"0.00\"."),
    (
        "TEXTBEFORE",
        "TEXTBEFORE(text, delimiter, [instance_num], [match_mode], [match_end], [if_not_found])",
        "The text before a delimiter.",
    ),
    ("TEXTAFTER", "TEXTAFTER(text, delimiter, [instance_num], [match_mode], [match_end], [if_not_found])", "The text after a delimiter."),
    (
        "TEXTSPLIT",
        "TEXTSPLIT(text, col_delimiter, [row_delimiter], [ignore_empty], [match_mode], [pad_with])",
        "Splits text into an array.",
    ),
    ("VALUETOTEXT", "VALUETOTEXT(value, [format])", "A value as text; format 1 puts quotes around text."),
    ("ARRAYTOTEXT", "ARRAYTOTEXT(array, [format])", "An array as one text; format 1 writes it as {1,2;3,4}."),
    ("ASC", "ASC(text)", "Changes full-width letters to half-width letters."),
    ("DBCS", "DBCS(text)", "Changes half-width letters to full-width letters."),
    ("PHONETIC", "PHONETIC(reference)", "The text of the cells (the phonetic guide is not kept)."),
    ("BAHTTEXT", "BAHTTEXT(number)", "A number as Thai text with Baht and Satang."),
    ("REGEXTEST", "REGEXTEST(text, pattern, [case_sensitivity])", "TRUE when a part of the text matches a regular expression."),
    ("REGEXEXTRACT", "REGEXEXTRACT(text, pattern, [return_mode], [case_sensitivity])", "The text that matches a regular expression."),
    (
        "REGEXREPLACE",
        "REGEXREPLACE(text, pattern, replacement, [occurrence], [case_sensitivity])",
        "Replaces the text that matches a pattern.",
    ),
    ("SPLIT", "SPLIT(text, delimiter, [split_by_each], [remove_empty_text])", "Splits text into a row of cells."),
    ("JOIN", "JOIN(delimiter, value_or_array1, ...)", "Joins values into one text, with a delimiter between them."),
    ("ISEMAIL", "ISEMAIL(value)", "TRUE when the value is a valid e-mail address."),
    ("ISURL", "ISURL(value)", "TRUE when the value is a valid web address."),
];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    let _ = cx;
    Some(match name {
        "CHAR" => char_fn(args),
        "CODE" => code_fn(args),
        "UNICHAR" => unichar(args),
        "UNICODE" => unicode(args),
        "CLEAN" => text(args, 0).map(|t| Val::Text(t.chars().filter(|c| *c as u32 >= 32).collect())),
        "T" => t_fn(args),
        "N" => n_fn(args),
        "DOLLAR" | "USDOLLAR" => dollar(args),
        "FIXED" => fixed(args),
        "NUMBERVALUE" => numbervalue(args),
        "REPLACE" | "REPLACEB" => replace(args),
        "LEFTB" | "RIGHTB" | "MIDB" | "LENB" | "FINDB" => super::base::call(name.trim_end_matches('B'), args),
        "SEARCH" | "SEARCHB" => search(args),
        "VALUE" => value_fn(args),
        "TEXT" => text_fn(args),
        "TEXTBEFORE" => lift_some(args, &[0, 2, 3, 4, 5], &|a| before_after(a, false)),
        "TEXTAFTER" => lift_some(args, &[0, 2, 3, 4, 5], &|a| before_after(a, true)),
        "TEXTSPLIT" => textsplit(args),
        "VALUETOTEXT" => valuetotext(args),
        "ARRAYTOTEXT" => arraytotext(args),
        "ASC" => text(args, 0).map(|t| Val::Text(half_text(&t))),
        "DBCS" | "JIS" => text(args, 0).map(|t| Val::Text(full_text(&t))),
        "PHONETIC" => phonetic(args),
        "BAHTTEXT" => num(args, 0).and_then(bahttext).map(Val::Text),
        "REGEXTEST" => regextest(args),
        "REGEXEXTRACT" => regexextract(args),
        "REGEXREPLACE" => regexreplace(args),
        "SPLIT" => split(args),
        "JOIN" => join(args),
        "ISEMAIL" => Ok(Val::Bool(matches!(args.first(), Some(Val::Text(t)) if is_email(t)))),
        "ISURL" => Ok(Val::Bool(matches!(args.first(), Some(Val::Text(t)) if is_url(t)))),
        _ => return None,
    })
}

// ---- argument helpers ----

fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}

/// An optional argument: None when it is left out or empty.
fn opt(args: &[Val], k: usize) -> Option<&Val> {
    args.get(k).filter(|v| !matches!(v, Val::Blank))
}

fn text(args: &[Val], k: usize) -> R<String> {
    Parser::text(arg(args, k)?)
}

fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(arg(args, k)?)
}

/// A whole-number argument, truncated toward zero as Excel does.
fn int_t(v: &Val) -> R<i64> {
    let d = Parser::num(v)?;
    if !d.is_finite() || d.abs() > 1e15 {
        return err("#NUM!");
    }
    Ok(d.trunc() as i64)
}

fn opt_int(args: &[Val], k: usize, default: i64) -> R<i64> {
    match opt(args, k) {
        Some(v) => int_t(v),
        None => Ok(default),
    }
}

fn opt_bool(args: &[Val], k: usize, default: bool) -> R<bool> {
    match opt(args, k) {
        Some(v) => super::base::boolean(v),
        None => Ok(default),
    }
}

/// Calls `f`, spreading it cell by cell over the arguments at `which` when one of them is an array.
fn lift_some(args: &[Val], which: &[usize], f: &dyn Fn(&[Val]) -> R<Val>) -> R<Val> {
    let vals: Vec<&Val> = which.iter().filter_map(|&k| args.get(k)).filter(|v| matches!(v, Val::Grid(g) if g.rows * g.cols > 1)).collect();
    let Some((rows, cols)) = crate::parser::spread_size(&vals) else { return f(args) };
    Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
        let one: Vec<Val> = args.iter().enumerate().map(|(k, a)| if which.contains(&k) { spread(a, r, c) } else { a.clone() }).collect();
        f(&one).unwrap_or_else(Val::Err)
    })))
}

/// Each UTF-16 unit in lower case (when that keeps it one unit), so that positions stay the same.
fn fold16(v: &[u16]) -> Vec<u16> {
    v.iter()
        .map(|&u| {
            if (0xD800..0xE000).contains(&u) {
                return u;
            }
            let c = char::from_u32(u as u32).unwrap_or(' ');
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(x), None) if (x as u32) < 0x10000 => x as u16,
                _ => u,
            }
        })
        .collect()
}

// ---- character codes ----

/// Windows-1252 characters 128..159 (Excel's CHAR and CODE on Windows); the five unused codes map to the C1 controls.
const CP1252: [u32; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018,
    0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

/// CHAR: 1..255 in Windows-1252.
fn char_fn(args: &[Val]) -> R<Val> {
    let n = int_t(arg(args, 0)?)?;
    if !(1..=255).contains(&n) {
        return err("#VALUE!");
    }
    let cp = if (128..160).contains(&n) { CP1252[n as usize - 128] } else { n as u32 };
    Ok(Val::Text(char::from_u32(cp).unwrap_or('?').to_string()))
}

/// CODE: the Windows-1252 code of the first character; 63 ("?") for one that is not in that code page.
fn code_fn(args: &[Val]) -> R<Val> {
    let t = text(args, 0)?;
    let Some(c) = t.chars().next() else { return err("#VALUE!") };
    let u = c as u32;
    let code = if u < 128 || (160..256).contains(&u) { u } else { CP1252.iter().position(|&x| x == u).map_or(63, |k| k as u32 + 128) };
    Ok(Val::Num(code as f64))
}

fn unichar(args: &[Val]) -> R<Val> {
    let n = int_t(arg(args, 0)?)?;
    if (0xD800..0xE000).contains(&n) {
        return err("#N/A");
    }
    if !(1..=0x10FFFF).contains(&n) {
        return err("#VALUE!");
    }
    Ok(Val::Text(char::from_u32(n as u32).map(|c| c.to_string()).unwrap_or_default()))
}

fn unicode(args: &[Val]) -> R<Val> {
    match text(args, 0)?.chars().next() {
        Some(c) => Ok(Val::Num(c as u32 as f64)),
        None => err("#VALUE!"),
    }
}

/// The first cell of a range argument (T and N read one value).
fn first(v: &Val) -> Val {
    match v {
        Val::Grid(g) if !g.cells.is_empty() => g.get(0, 0),
        x => x.clone(),
    }
}

fn t_fn(args: &[Val]) -> R<Val> {
    match first(arg(args, 0)?) {
        Val::Text(t) => Ok(Val::Text(t)),
        Val::Err(c) => Err(c),
        _ => Ok(Val::Text(String::new())),
    }
}

fn n_fn(args: &[Val]) -> R<Val> {
    match first(arg(args, 0)?) {
        Val::Num(n) => Ok(Val::Num(n)),
        Val::Bool(b) => Ok(Val::Num(if b { 1.0 } else { 0.0 })),
        Val::Err(c) => Err(c),
        _ => Ok(Val::Num(0.0)),
    }
}

// ---- numbers as text ----

/// |x| rounded to `d` decimals (d < 0 rounds left of the point), half away from zero, as digits with a point.
fn round_text(a: f64, d: i64) -> String {
    if d >= 0 {
        return crate::numfmt::fixed(a, d as usize);
    }
    let k = (-d) as i32;
    let r = crate::numfmt::fixed(a / 10f64.powi(k), 0);
    if r == "0" {
        r
    } else {
        format!("{r}{}", "0".repeat(k as usize))
    }
}

fn decimals_arg(args: &[Val], k: usize) -> R<i64> {
    let d = match args.get(k) {
        Some(v) => int_t(v)?,
        None => 2,
    };
    if d > 127 {
        return err("#VALUE!");
    }
    Ok(d.max(-15))
}

fn with_groups(s: &str) -> String {
    let (ip, fp) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let g = text_format::group3(ip);
    match fp {
        Some(f) => format!("{g}.{f}"),
        None => g,
    }
}

/// DOLLAR / USDOLLAR: "$#,##0.00_);($#,##0.00)" with `decimals` places.
fn dollar(args: &[Val]) -> R<Val> {
    let x = num(args, 0)?;
    let d = decimals_arg(args, 1)?;
    let s = with_groups(&round_text(x.abs(), d));
    let zero = !s.bytes().any(|b| (b'1'..=b'9').contains(&b));
    Ok(Val::Text(if x < 0.0 && !zero { format!("(${s})") } else { format!("${s}") }))
}

/// FIXED(number, [decimals], [no_commas]).
fn fixed(args: &[Val]) -> R<Val> {
    let x = num(args, 0)?;
    let d = decimals_arg(args, 1)?;
    let no_commas = match args.get(2) {
        Some(v) => super::base::boolean(v)?,
        None => false,
    };
    let s = round_text(x.abs(), d);
    let s = if no_commas { s } else { with_groups(&s) };
    let zero = !s.bytes().any(|b| (b'1'..=b'9').contains(&b));
    Ok(Val::Text(if x < 0.0 && !zero { format!("-{s}") } else { s }))
}

/// NUMBERVALUE(text, [decimal_separator], [group_separator]): spaces are dropped, group separators may only come before the
/// decimal separator, and trailing % signs divide by 100 each.
fn numbervalue(args: &[Val]) -> R<Val> {
    let t = match arg(args, 0)? {
        Val::Num(n) => return Ok(Val::Num(*n)),
        v => Parser::text(v)?,
    };
    let sep = |k: usize, d: char| -> R<char> {
        match opt(args, k) {
            Some(v) => Ok(Parser::text(v)?.chars().next().unwrap_or(d)),
            None => Ok(d),
        }
    };
    let (dec, grp) = (sep(1, '.')?, sep(2, ',')?);
    if dec == grp {
        return err("#VALUE!");
    }
    let mut s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() {
        return Ok(Val::Num(0.0));
    }
    let mut pct = 0;
    while s.ends_with('%') {
        s.pop();
        pct += 1;
    }
    let (ip, fp) = match s.split_once(dec) {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    if fp.as_ref().is_some_and(|f| f.contains(dec) || f.contains(grp)) {
        return err("#VALUE!");
    }
    let ip: String = ip.chars().filter(|c| *c != grp).collect();
    let body = match fp {
        Some(f) => format!("{ip}.{f}"),
        None => ip,
    };
    if body.is_empty() || body == "." {
        return err("#VALUE!");
    }
    let body = if body.starts_with('.') { format!("0{body}") } else { body };
    let v = parse_number(&body).filter(|v| v.is_finite()).ok_or_else(|| "#VALUE!".to_string())?;
    Ok(Val::Num(v / 100f64.powi(pct)))
}

/// Text to a number the way VALUE and TEXT read it: plain numbers, then "$1,234.50", "(12)", "15%", times "9:30 PM" and dates
/// (with an optional time).
pub(crate) fn text_to_number(t: &str) -> Option<f64> {
    let s = t.trim();
    if let Some(n) = parse_number(s) {
        return Some(n);
    }
    if s.is_empty() {
        return None;
    }
    // Sign, parentheses, currency, grouping and percent.
    let mut body = s.to_string();
    let mut neg = false;
    if body.starts_with('(') && body.ends_with(')') {
        neg = true;
        body = body[1..body.len() - 1].trim().to_string();
    }
    if let Some(r) = body.strip_prefix('-') {
        neg = !neg;
        body = r.trim().to_string();
    } else if let Some(r) = body.strip_prefix('+') {
        body = r.trim().to_string();
    }
    if let Some(r) = body.strip_prefix('$') {
        body = r.trim().to_string();
        if let Some(r) = body.strip_prefix('-') {
            neg = !neg;
            body = r.trim().to_string();
        }
    }
    let mut pct = 0;
    while body.ends_with('%') {
        body.pop();
        body = body.trim_end().to_string();
        pct += 1;
    }
    let (ip, fp) = body.split_once('.').unwrap_or((&body, ""));
    let grouped = ip.contains(',');
    let ok_groups = !grouped || {
        let parts: Vec<&str> = ip.split(',').collect();
        !parts[0].is_empty() && parts[0].len() <= 3 && parts[1..].iter().all(|p| p.len() == 3)
    };
    let plain: String = ip.chars().filter(|c| *c != ',').collect();
    let frac_ok = fp.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'e' | b'E' | b'-' | b'+'));
    if ok_groups && !plain.is_empty() && plain.bytes().all(|b| b.is_ascii_digit()) && frac_ok {
        let num = if fp.is_empty() { plain } else { format!("{plain}.{fp}") };
        if let Some(v) = parse_number(&num) {
            let v = v / 100f64.powi(pct);
            return Some(if neg { -v } else { v });
        }
    }
    if pct > 0 || neg || s.bytes().all(|b| b.is_ascii_digit() || b == b',' || b == b'.') {
        return None;
    }
    // A time, a date, or a date and a time.
    if let Some(v) = time_value(s) {
        return Some(v);
    }
    let this_year = super::base::civil(super::base::today_serial() as i64 + super::base::epoch()).0;
    if let Some(d) = super::base::date_value(s, this_year) {
        return Some(d as f64);
    }
    let cut = s.find([' ', 'T'])?;
    let (dp, tp) = (s[..cut].trim(), s[cut + 1..].trim());
    if !tp.contains(':') {
        return None;
    }
    let d = super::base::date_value(dp, this_year)?;
    Some(d as f64 + time_value(tp)?)
}

/// "9:30", "9:30:15", "9:30 PM", "21:05:00.5" as a fraction of a day.
fn time_value(s: &str) -> Option<f64> {
    let low = s.trim().to_lowercase();
    let (body, ampm) = if let Some(b) = low.strip_suffix("am").or_else(|| low.strip_suffix('a')) {
        (b.trim(), Some(false))
    } else if let Some(b) = low.strip_suffix("pm").or_else(|| low.strip_suffix('p')) {
        (b.trim(), Some(true))
    } else {
        (low.as_str(), None)
    };
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let h: f64 = parts[0].parse::<u32>().ok()? as f64;
    let m: f64 = parts[1].parse::<u32>().ok()? as f64;
    let sec: f64 = match parts.get(2) {
        Some(p) if p.bytes().all(|b| b.is_ascii_digit() || b == b'.') => p.parse().ok()?,
        Some(_) => return None,
        None => 0.0,
    };
    if m >= 60.0 || sec >= 60.0 {
        return None;
    }
    let h = match ampm {
        Some(pm) => {
            if !(1.0..=12.0).contains(&h) {
                return None;
            }
            (h % 12.0) + if pm { 12.0 } else { 0.0 }
        }
        None => h,
    };
    Some((h * 3600.0 + m * 60.0 + sec) / 86400.0)
}

/// VALUE: base reads plain numbers ("" is 0 there, as in Google Sheets); this adds Excel's currency, grouping, percent, dates
/// and times.
fn value_fn(args: &[Val]) -> R<Val> {
    match arg(args, 0)? {
        Val::Num(n) => Ok(Val::Num(*n)),
        v => {
            let t = Parser::text(v)?;
            if t.trim().is_empty() {
                return Ok(Val::Num(0.0));
            }
            text_to_number(&t).map(Val::Num).ok_or_else(|| "#VALUE!".to_string())
        }
    }
}

/// TEXT(value, format_text): numbers (and text that reads as a number) in the format; other text goes through the text section.
fn text_fn(args: &[Val]) -> R<Val> {
    let code = text(args, 1)?;
    let x = match arg(args, 0)? {
        Val::Num(n) => *n,
        Val::Blank => 0.0,
        Val::Err(c) => return Err(c.clone()),
        Val::Bool(b) => return Ok(Val::Text(text_format::format_text(if *b { "TRUE" } else { "FALSE" }, &code))),
        v => {
            let t = Parser::text(v)?;
            match text_to_number(&t) {
                Some(n) => n,
                None => return Ok(Val::Text(text_format::format_text(&t, &code))),
            }
        }
    };
    text_format::format_number(x, &code).map(Val::Text)
}

// ---- REPLACE and SEARCH ----

fn replace(args: &[Val]) -> R<Val> {
    let t = u16s(&text(args, 0)?);
    let st = int_t(arg(args, 1)?)?;
    let n = int_t(arg(args, 2)?)?;
    let new = text(args, 3)?;
    if st < 1 || n < 0 {
        return err("#VALUE!");
    }
    let a = ((st - 1) as usize).min(t.len());
    let b = (a + n as usize).min(t.len());
    let mut out = from16(&t[..a]);
    out.push_str(&new);
    out.push_str(&from16(&t[b..]));
    Ok(Val::Text(out))
}

#[derive(Clone, Copy, PartialEq)]
enum W {
    Lit(u16),
    One,
    Any,
}

/// Whether the wildcard tokens match a prefix of `hay` (the tokens followed by an implicit "*").
fn wild_prefix(toks: &[W], hay: &[u16]) -> bool {
    let (mut ti, mut pi, mut star, mut mark) = (0usize, 0usize, usize::MAX, 0usize);
    loop {
        if pi == toks.len() {
            return true;
        }
        if ti < hay.len() && (toks[pi] == W::One || toks[pi] == W::Lit(hay[ti])) {
            ti += 1;
            pi += 1;
        } else if toks[pi] == W::Any {
            star = pi;
            pi += 1;
            mark = ti;
        } else if star != usize::MAX && mark < hay.len() {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
}

/// SEARCH: no case, with the wildcards ? and * (~ escapes them). Base's SEARCH has no wildcards.
fn search(args: &[Val]) -> R<Val> {
    let needle = fold16(&u16s(&text(args, 0)?));
    let hay = fold16(&u16s(&text(args, 1)?));
    let st = if args.len() > 2 { int_arg(&args[2])? } else { 1 };
    if st < 1 || st as usize > hay.len() + 1 {
        return err("#VALUE!");
    }
    let how = super::search::rules();
    if how.odf && needle.is_empty() {
        return err("#VALUE!");
    }
    if how.regex {
        if let Some(re) = Regex::new(&text(args, 0)?, true) {
            let hay: Vec<char> = text(args, 1)?.chars().collect();
            // The start and the place are in UTF-16 units.
            let mut from = 0;
            let mut units = 0;
            while from < hay.len() && units < st as usize - 1 {
                units += hay[from].len_utf16();
                from += 1;
            }
            // A place where nothing fits the text is no place ("b?" in "abc" is at b).
            while let Ok(Some(m)) = re.find_at(&hay, from) {
                match m.first().copied().flatten() {
                    Some((at, end)) if end > at => return Ok(Val::Num((hay[..at].iter().map(|c| c.len_utf16()).sum::<usize>() + 1) as f64)),
                    Some((at, _)) if at < hay.len() => from = at + 1,
                    _ => break,
                }
            }
            return err("#VALUE!");
        }
    }
    let mut toks = Vec::new();
    let mut k = 0;
    while k < needle.len() {
        let u = needle[k];
        if !how.wild {
            toks.push(W::Lit(u));
            k += 1;
            continue;
        }
        if u == '~' as u16 && k + 1 < needle.len() {
            toks.push(W::Lit(needle[k + 1]));
            k += 2;
            continue;
        }
        toks.push(if u == '*' as u16 {
            W::Any
        } else if u == '?' as u16 {
            W::One
        } else {
            W::Lit(u)
        });
        k += 1;
    }
    for s in st as usize - 1..=hay.len() {
        if wild_prefix(&toks, &hay[s..]) {
            return Ok(Val::Num((s + 1) as f64));
        }
    }
    err("#VALUE!")
}

// ---- TEXTBEFORE / TEXTAFTER / TEXTSPLIT ----

/// The delimiters of an argument: one text, or each cell of an array.
fn delims(v: &Val) -> R<Vec<String>> {
    match v {
        Val::Grid(g) => g.cells.iter().map(|c| Parser::text(c.as_ref().unwrap_or(&Val::Blank))).collect(),
        Val::Blank => Ok(Vec::new()),
        x => Ok(vec![Parser::text(x)?]),
    }
}

/// The non-overlapping places of any of `ds` in `t` (UTF-16, already folded when matching without case), left to right; at one
/// place the longest delimiter wins.
fn occurrences(t: &[u16], ds: &[Vec<u16>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let hit = ds.iter().filter(|d| !d.is_empty() && t[i..].starts_with(d)).map(|d| d.len()).max();
        match hit {
            Some(n) => {
                out.push((i, i + n));
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

fn match_mode(args: &[Val], k: usize) -> R<bool> {
    match opt_int(args, k, 0)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => err("#VALUE!"),
    }
}

fn before_after(args: &[Val], after: bool) -> R<Val> {
    let t = text(args, 0)?;
    let ds = delims(arg(args, 1)?)?;
    let n = opt_int(args, 2, 1)?;
    let icase = match_mode(args, 3)?;
    let end = opt_bool(args, 4, false)?;
    let t16 = u16s(&t);
    if n == 0 || n.unsigned_abs() as usize > t16.len().max(1) {
        return err("#VALUE!");
    }
    let fold = |v: Vec<u16>| if icase { fold16(&v) } else { v };
    let hay = fold(t16.clone());
    let d16: Vec<Vec<u16>> = ds.iter().map(|d| fold(u16s(d))).collect();
    let empty = d16.iter().any(|d| d.is_empty());
    let occ = occurrences(&hay, &d16);
    let m = n.unsigned_abs() as usize;
    let hit = if empty && m == 1 {
        // An empty delimiter matches at once: at the start going forward, at the end going back.
        Some(if n > 0 { (0, 0) } else { (t16.len(), t16.len()) })
    } else if m <= occ.len() {
        Some(if n > 0 { occ[m - 1] } else { occ[occ.len() - m] })
    } else if end && m == occ.len() + 1 {
        Some(if n > 0 { (t16.len(), t16.len()) } else { (0, 0) })
    } else {
        None
    };
    match hit {
        Some((a, b)) => Ok(Val::Text(if after { from16(&t16[b..]) } else { from16(&t16[..a]) })),
        None => match args.get(5) {
            Some(v) if !matches!(v, Val::Blank) => Ok(v.clone()),
            _ => err("#N/A"),
        },
    }
}

/// Splits `t` at any of `ds` found in `hay` (t, folded or not); with `skip` the empty pieces go.
fn split_at(t: &[u16], hay: &[u16], ds: &[Vec<u16>], skip: bool) -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    let mut last = 0;
    for (a, b) in occurrences(hay, ds) {
        out.push(t[last..a].to_vec());
        last = b;
    }
    out.push(t[last..].to_vec());
    if skip {
        out.retain(|p| !p.is_empty());
    }
    out
}

fn textsplit(args: &[Val]) -> R<Val> {
    let cols = delims(arg(args, 1)?)?;
    let rows = match args.get(2) {
        Some(v) => delims(v)?,
        None => Vec::new(),
    };
    if cols.iter().chain(rows.iter()).all(|d| d.is_empty()) {
        return err("#VALUE!");
    }
    let skip = opt_bool(args, 3, false)?;
    let icase = match_mode(args, 4)?;
    let pad = match args.get(5) {
        Some(v) if !matches!(v, Val::Blank) => v.clone(),
        _ => Val::Err("#N/A".into()),
    };
    let fold = |v: Vec<u16>| if icase { fold16(&v) } else { v };
    let cd: Vec<Vec<u16>> = cols.iter().map(|d| fold(u16s(d))).collect();
    let rd: Vec<Vec<u16>> = rows.iter().map(|d| fold(u16s(d))).collect();
    let one = |t: &str| -> Vec<Vec<String>> {
        let t16 = u16s(t);
        let hay = fold(t16.clone());
        let mut out = Vec::new();
        let mut last = 0;
        let mut row_spans: Vec<(usize, usize)> = Vec::new();
        for (a, b) in occurrences(&hay, &rd) {
            row_spans.push((last, a));
            last = b;
        }
        row_spans.push((last, t16.len()));
        for (a, b) in row_spans {
            if skip && a == b {
                continue;
            }
            let pieces = split_at(&t16[a..b], &hay[a..b], &cd, skip);
            if skip && pieces.is_empty() {
                continue;
            }
            out.push(pieces.iter().map(|p| from16(p)).collect());
        }
        out
    };
    match arg(args, 0)? {
        Val::Grid(g) if g.rows * g.cols > 1 => {
            // An array of texts: Excel gives the first piece of each.
            Ok(Val::Grid(Grid::build(g.rows, g.cols, |r, c| match Parser::text(&g.get(r, c)) {
                Ok(t) => one(&t).first().and_then(|row| row.first().cloned()).map(Val::Text).unwrap_or(Val::Err("#CALC!".into())),
                Err(e) => Val::Err(e),
            })))
        }
        v => {
            let parts = one(&Parser::text(v)?);
            if parts.is_empty() {
                return err("#CALC!");
            }
            let width = parts.iter().map(|r| r.len()).max().unwrap_or(1);
            Ok(Val::Grid(Grid::build(parts.len(), width, |r, c| {
                parts[r].get(c).map(|s| Val::Text(s.clone())).unwrap_or_else(|| pad.clone())
            })))
        }
    }
}

// ---- VALUETOTEXT / ARRAYTOTEXT ----

fn show(v: &Val, strict: bool) -> R<String> {
    Ok(match v {
        Val::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
        Val::Err(c) => c.clone(),
        Val::Lambda(_) => return err("#CALC!"),
        Val::Grid(g) if g.rows * g.cols == 1 => show(&g.get(0, 0), strict)?,
        Val::Grid(_) => return err("#VALUE!"),
        x => Parser::text(x)?,
    })
}

fn strict_arg(args: &[Val], k: usize) -> R<bool> {
    match opt_int(args, k, 0)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => err("#VALUE!"),
    }
}

fn valuetotext(args: &[Val]) -> R<Val> {
    let strict = strict_arg(args, 1)?;
    show(arg(args, 0)?, strict).map(Val::Text)
}

fn arraytotext(args: &[Val]) -> R<Val> {
    let strict = strict_arg(args, 1)?;
    let g = match arg(args, 0)? {
        Val::Grid(g) => g.clone(),
        x => Grid { rows: 1, cols: 1, cells: [Some(x.clone())].into() },
    };
    let cell = |r: usize, c: usize| show(&g.get(r, c), strict);
    let mut out = String::new();
    if strict {
        out.push('{');
        for r in 0..g.rows {
            if r > 0 {
                out.push(';');
            }
            for c in 0..g.cols {
                if c > 0 {
                    out.push(',');
                }
                out.push_str(&cell(r, c)?);
            }
        }
        out.push('}');
    } else {
        for r in 0..g.rows {
            for c in 0..g.cols {
                if r + c > 0 {
                    out.push_str(", ");
                }
                out.push_str(&cell(r, c)?);
            }
        }
    }
    Ok(Val::Text(out))
}

// ---- ASC / DBCS / PHONETIC ----

/// Full-width ASCII (U+FF01..U+FF5E) and the ideographic space to their half-width forms.
/// Katakana and marks in the order of their half-width forms (U+FF61 to U+FF9F).
const KANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";

/// Quotes, the grave accent and the backslash have other full-width forms in Excel than their place in Unicode.
const WIDE: [(char, char); 4] = [('"', '\u{201D}'), ('\'', '\u{2019}'), ('`', '\u{2018}'), ('\\', '\u{FFE5}')];

/// A letter with a sound mark as the plain letter and the mark (ガ is カ and ゛).
fn sound(c: char) -> Option<(char, char)> {
    let u = c as u32;
    let (down, mark) = match u {
        0x30F4 => return Some(('ウ', '゛')),
        // ガ to ヂ every second letter; after the small ッ also ヅ, デ, ド.
        0x30AC..=0x30C2 if u % 2 == 0 => (1, '゛'),
        0x30C5 | 0x30C7 | 0x30C9 => (1, '゛'),
        0x30D0..=0x30DD if (u - 0x30D0) % 3 == 0 => (1, '゛'),
        0x30D0..=0x30DD if (u - 0x30D0) % 3 == 1 => (2, '゜'),
        _ => return None,
    };
    Some((char::from_u32(u - down)?, mark))
}

fn half_kana(c: char) -> Option<char> {
    KANA.chars().position(|k| k == c).and_then(|i| char::from_u32(0xFF61 + i as u32))
}

/// ASC: full-width letters and katakana as half-width ones.
fn half_text(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        if let Some((n, _)) = WIDE.iter().find(|w| w.1 == c) {
            out.push(*n);
        } else if let Some(k) = half_kana(c) {
            out.push(k);
        } else if let Some((base, mark)) = sound(c).and_then(|(b, m)| Some((half_kana(b)?, half_kana(m)?))) {
            out.extend([base, mark]);
        } else {
            out.push(match c as u32 {
                0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
                0x3000 => ' ',
                _ => c,
            });
        }
    }
    out
}

/// DBCS (JIS): half-width letters and katakana as full-width ones; a sound mark joins its letter.
fn full_text(t: &str) -> String {
    let mut out: String = String::new();
    for c in t.chars() {
        let u = c as u32;
        if let Some((_, w)) = WIDE.iter().find(|w| w.0 == c) {
            out.push(*w);
        } else if (0xFF61..=0xFF9F).contains(&u) {
            let k = KANA.chars().nth((u - 0xFF61) as usize).unwrap_or(c);
            let joined = out.chars().last().filter(|_| matches!(k, '゛' | '゜')).and_then(|l| {
                [1, 2].iter().filter_map(|d| char::from_u32(l as u32 + d)).chain(['ヴ']).find(|j| sound(*j) == Some((l, k)))
            });
            if let Some(j) = joined {
                out.pop();
                out.push(j);
            } else {
                out.push(k);
            }
        } else {
            out.push(match u {
                0x21..=0x7E => char::from_u32(u + 0xFEE0).unwrap_or(c),
                0x20 => '\u{3000}',
                _ => c,
            });
        }
    }
    out
}

/// PHONETIC: no phonetic guides are kept, so it gives the text of the cells (joined for a range; numbers are left out).
fn phonetic(args: &[Val]) -> R<Val> {
    Ok(Val::Text(match arg(args, 0)? {
        Val::Text(t) => t.clone(),
        Val::Err(c) => return Err(c.clone()),
        Val::Grid(g) => g.cells.iter().filter_map(|c| if let Some(Val::Text(t)) = c { Some(t.as_str()) } else { None }).collect(),
        _ => String::new(),
    }))
}

// ---- BAHTTEXT ----

const TH_DIGITS: [&str; 10] = ["ศูนย์", "หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า"];

/// One block of 1..=999999 in Thai words; `more` is true when something comes before it (then a final 1 reads "เอ็ด").
fn th_block(out: &mut String, v: u64, more: bool) {
    const PLACES: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
    for k in (0..6).rev() {
        let d = (v / 10u64.pow(k as u32) % 10) as usize;
        if d == 0 {
            continue;
        }
        match k {
            1 => {
                if d == 2 {
                    out.push_str("ยี่");
                } else if d != 1 {
                    out.push_str(TH_DIGITS[d]);
                }
                out.push_str(PLACES[1]);
            }
            0 => {
                if d == 1 && (more || v > 1) {
                    out.push_str("เอ็ด");
                } else {
                    out.push_str(TH_DIGITS[d]);
                }
            }
            _ => {
                out.push_str(TH_DIGITS[d]);
                out.push_str(PLACES[k]);
            }
        }
    }
}

fn th_number(out: &mut String, v: u64) {
    if v >= 1_000_000 {
        th_number(out, v / 1_000_000);
        out.push_str("ล้าน");
        let rest = v % 1_000_000;
        if rest > 0 {
            th_block(out, rest, true);
        }
    } else {
        th_block(out, v, false);
    }
}

fn bahttext(x: f64) -> R<String> {
    if !x.is_finite() || x.abs() >= 1e15 {
        return err("#NUM!");
    }
    let r: f64 = crate::numfmt::fixed(x.abs(), 2).parse().unwrap_or(0.0);
    let satang_total = (r * 100.0).round() as u64;
    let (baht, satang) = (satang_total / 100, satang_total % 100);
    let mut out = String::new();
    if x < 0.0 && satang_total > 0 {
        out.push_str("ลบ");
    }
    if baht > 0 {
        th_number(&mut out, baht);
        out.push_str("บาท");
    }
    if satang > 0 {
        th_block(&mut out, satang, false);
        out.push_str("สตางค์");
    } else {
        if baht == 0 {
            out.push_str("ศูนย์บาท");
        }
        out.push_str("ถ้วน");
    }
    Ok(out)
}

// ---- REGEX functions ----

fn compile(args: &[Val], pat: usize, case: usize) -> R<Regex> {
    let p = text(args, pat)?;
    let icase = match opt_int(args, case, 0)? {
        0 => false,
        1 => true,
        _ => return err("#VALUE!"),
    };
    Regex::new(&p, icase).ok_or_else(|| "#VALUE!".to_string())
}

fn gave_up(_: ()) -> String {
    "#VALUE!".to_string()
}

fn regextest(args: &[Val]) -> R<Val> {
    let t: Vec<char> = text(args, 0)?.chars().collect();
    let re = compile(args, 1, 2)?;
    Ok(Val::Bool(re.find_at(&t, 0).map_err(gave_up)?.is_some()))
}

fn span(t: &[char], s: Option<(usize, usize)>) -> Val {
    Val::Text(s.map(|(a, b)| t[a..b].iter().collect()).unwrap_or_default())
}

/// REGEXEXTRACT: mode 0 the first match, 1 every match, 2 the groups of the first match; both as a row,
/// as Excel spills them.
fn regexextract(args: &[Val]) -> R<Val> {
    let re = compile(args, 1, 3)?;
    let mode = opt_int(args, 2, 0)?;
    if !(0..=2).contains(&mode) {
        return err("#VALUE!");
    }
    let one = |v: &Val| -> R<Val> {
        let t: Vec<char> = Parser::text(v)?.chars().collect();
        match mode {
            0 => match re.find_at(&t, 0).map_err(gave_up)? {
                Some(c) => Ok(span(&t, c[0])),
                None => err("#N/A"),
            },
            1 => {
                let all = re.find_all(&t).map_err(gave_up)?;
                if all.is_empty() {
                    return err("#N/A");
                }
                Ok(Val::Grid(Grid::build(1, all.len(), |_, k| span(&t, all[k][0]))))
            }
            _ => match re.find_at(&t, 0).map_err(gave_up)? {
                Some(c) if c.len() > 1 => Ok(Val::Grid(Grid::build(1, c.len() - 1, |_, k| span(&t, c[k + 1])))),
                Some(c) => Ok(span(&t, c[0])),
                None => err("#N/A"),
            },
        }
    };
    match arg(args, 0)? {
        Val::Grid(g) if g.rows * g.cols > 1 => Ok(Val::Grid(Grid::build(g.rows, g.cols, |r, c| match one(&g.get(r, c)) {
            Ok(Val::Grid(x)) => x.get(0, 0),
            Ok(v) => v,
            Err(e) => Val::Err(e),
        }))),
        v => one(v),
    }
}

/// REGEXREPLACE: occurrence 0 replaces every match, n the n-th, -n the n-th from the end.
fn regexreplace(args: &[Val]) -> R<Val> {
    let src = text(args, 0)?;
    let t: Vec<char> = src.chars().collect();
    let re = compile(args, 1, 4)?;
    let rep: Vec<char> = text(args, 2)?.chars().collect();
    let occ = opt_int(args, 3, 0)?;
    let all = re.find_all(&t).map_err(gave_up)?;
    let pick: Vec<usize> = if occ == 0 {
        (0..all.len()).collect()
    } else {
        let m = occ.unsigned_abs() as usize;
        if m > all.len() {
            return Ok(Val::Text(src));
        }
        vec![if occ > 0 { m - 1 } else { all.len() - m }]
    };
    let mut out = String::new();
    let mut last = 0;
    for k in pick {
        let (a, b) = all[k][0].unwrap_or((last, last));
        out.extend(&t[last..a]);
        text_regex::expand(&re, &rep, &t, &all[k], &mut out).ok_or_else(|| "#VALUE!".to_string())?;
        last = b;
    }
    out.extend(&t[last..]);
    Ok(Val::Text(out))
}

// ---- Google Sheets: SPLIT, JOIN, ISEMAIL, ISURL ----

/// SPLIT(text, delimiter, [split_by_each=TRUE], [remove_empty_text=TRUE]) as a row; pieces that read as numbers are numbers.
fn split(args: &[Val]) -> R<Val> {
    let t = text(args, 0)?;
    let d = text(args, 1)?;
    if d.is_empty() {
        return err("#VALUE!");
    }
    let each = opt_bool(args, 2, true)?;
    let remove = opt_bool(args, 3, true)?;
    let ds: Vec<Vec<u16>> = if each { d.chars().map(|c| u16s(&c.to_string())).collect() } else { vec![u16s(&d)] };
    let t16 = u16s(&t);
    let parts = split_at(&t16, &t16, &ds, remove);
    if parts.is_empty() {
        return Ok(Val::Text(String::new()));
    }
    Ok(Val::Grid(Grid::build(1, parts.len(), |_, c| {
        let s = from16(&parts[c]);
        match parse_number(&s) {
            Some(n) if !s.trim().is_empty() && n.is_finite() => Val::Num(n),
            _ => Val::Text(s),
        }
    })))
}

/// JOIN(delimiter, values...): every value, empty cells too; an array must be one row or one column.
fn join(args: &[Val]) -> R<Val> {
    let d = text(args, 0)?;
    if args.len() < 2 {
        return err("#ERR!");
    }
    let mut parts = Vec::new();
    for v in &args[1..] {
        match v {
            Val::Grid(g) => {
                if !g.is_line() {
                    return err("#VALUE!");
                }
                for c in g.cells.iter() {
                    parts.push(Parser::text(c.as_ref().unwrap_or(&Val::Blank))?);
                }
            }
            x => parts.push(Parser::text(x)?),
        }
    }
    Ok(Val::Text(parts.join(&d)))
}

fn domain_ok(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
        && labels.last().is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_alphabetic()))
}

/// ISEMAIL (Google Sheets): name@domain.tld with the usual characters.
fn is_email(t: &str) -> bool {
    let Some((local, host)) = t.rsplit_once('@') else { return false };
    !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c))
        && domain_ok(host)
}

/// ISURL (Google Sheets): an optional http, https or ftp scheme, a host name with a top-level domain (or an IPv4 address),
/// an optional port and path, and no spaces.
fn is_url(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return false;
    }
    let low = t.to_lowercase();
    let rest = ["http://", "https://", "ftp://"].iter().find_map(|s| low.strip_prefix(s)).unwrap_or(&low);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = match auth.rsplit_once(':') {
        Some((h, port)) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            h
        }
        None => auth,
    };
    let ipv4 = host.split('.').count() == 4 && host.split('.').all(|p| p.parse::<u8>().is_ok());
    domain_ok(host) || ipv4
}
