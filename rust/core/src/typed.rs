//! What a person or a text file writes in a cell: dates, times, percents, money and fractions as numbers with the format that
//! shows them so.

use crate::numfmt;

/// A number format: its code (`CellFmt.num`), and the text of an own format (code 16).
pub type Look = (u8, Option<String>);

fn look(code: &str) -> Look {
    match (1..=15u8).find(|c| numfmt::code_text(*c) == Some(code)) {
        Some(c) => (c, None),
        None => (16, Some(code.to_string())),
    }
}

/// Signs of money that stand before or after a number.
const MONEY: [&str; 24] = ["₹", "$", "€", "£", "¥", "₩", "₽", "₺", "₫", "₪", "฿", "₦", "₱", "Rs.", "Rs", "INR", "USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "kr"];

fn with_money(s: &str) -> Option<(&'static str, bool, &str)> {
    // The longer sign first: "Rs." before "Rs".
    MONEY.iter().find_map(|m| s.strip_prefix(m).map(|x| (*m, true, x)).or_else(|| s.strip_suffix(m).map(|x| (*m, false, x))))
}

/// Digits, commas in groups (also the Indian ones, 1,20,000) and one point: the value, whether it has groups, and how many
/// digits follow the point.
fn plain(x: &str) -> Option<(f64, bool, usize)> {
    let (whole, part) = x.split_once('.').unwrap_or((x, ""));
    let digits = |t: &str| t.bytes().all(|c| c.is_ascii_digit());
    if !digits(part) || (whole.is_empty() && part.is_empty()) {
        return None;
    }
    let groups: Vec<&str> = whole.split(',').collect();
    if !groups.iter().all(|g| digits(g)) {
        return None;
    }
    let good = groups.len() == 1 || (!groups[0].is_empty() && groups[0].len() <= 3 && groups[groups.len() - 1].len() == 3 && groups[1..].iter().all(|g| (2..=3).contains(&g.len())));
    let v = good.then(|| x.replace(',', "").parse().ok()).flatten()?;
    Some((v, groups.len() > 1, part.len()))
}

/// Without the sign or the brackets of a number below zero; true when it had them.
fn signed(s: &str) -> (bool, &str) {
    if let Some(x) = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        return (true, x.trim());
    }
    if let Some(x) = s.strip_prefix(['-', '\u{2212}']).or_else(|| s.strip_suffix('-')) {
        return (true, x.trim_start());
    }
    (false, s.strip_prefix('+').unwrap_or(s))
}

/// What a person types: the raw text of the cell, and the format that fits it, for a cell that has none yet.
/// "5%", "₹1,200.50", "24/12/2026", "24 Dec 2026", "14:30", "1 1/2". "1 200,5" stays text.
pub fn entry(t: &str) -> (String, Option<Look>) {
    let s = t.trim();
    let text = || (t.to_string(), None);
    if s.is_empty() || s.starts_with(['=', '\'']) || !s.bytes().any(|c| c.is_ascii_digit()) {
        return text();
    }
    let num = |v: f64, neg: bool, l: Option<Look>| (format!("{}", if neg { -v } else { v } + 0.0), l);
    let (neg, x) = signed(s);
    if let Some((v, _, n)) = x.strip_suffix('%').and_then(|x| plain(x.trim())) {
        // 7 % as 0.07 and not 0.07000000000000001.
        return num((v * 1e10).round() / 1e12, neg, Some((if n > 0 { 13 } else { 2 }, None)));
    }
    if let Some((sign, before, x)) = with_money(x) {
        // "$-5" has its sign after the sign of money.
        let (inner, x) = signed(x.trim());
        if let Some((v, ..)) = plain(x).filter(|_| !(neg && inner)) {
            let l = match sign {
                "₹" | "Rs." | "Rs" | "INR" => (6, None),
                "$" if before => (7, None),
                _ if before => look(&format!("{}#,##0.00", quoted(sign))),
                _ => look(&format!("#,##0.00{}", quoted(&format!(" {sign}")))),
            };
            return num(v, neg || inner, Some(l));
        }
    }
    if let Some((v, groups, n)) = plain(x) {
        if groups {
            return num(v, neg, Some((if n > 0 { 4 } else { 3 }, None)));
        }
        if x.len() + usize::from(s.starts_with('-')) != s.len() && !s.starts_with('+') {
            // "(5)" and "5-".
            return num(v, neg, None);
        }
        return text();
    }
    if let Some((v, code)) = fraction(x) {
        return num(v, neg, Some(look(code)));
    }
    if neg {
        return text();
    }
    if let Some((v, l)) = moment(s) {
        return (format!("{v}"), Some(l));
    }
    text()
}

/// As [`entry`], when only the raw text and a built-in format are needed.
pub fn typed(t: &str) -> (String, Option<u8>) {
    let (raw, l) = entry(t);
    (raw, l.map(|l| l.0))
}

/// "1 1/2", "0 3/4": a whole number and a part.
fn fraction(s: &str) -> Option<(f64, &'static str)> {
    let (whole, part) = s.split_once(' ')?;
    let (a, b) = part.trim().split_once('/')?;
    let n = |t: &str| t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse::<u32>().ok()).flatten();
    let (w, a, b) = (n(whole)?, n(a)?, n(b).filter(|b| (1..=99).contains(b))?);
    Some((f64::from(w) + f64::from(a) / f64::from(b), if b < 10 { "# ?/?" } else { "# ??/??" }))
}

/// A date, a time or both.
fn moment(s: &str) -> Option<(f64, Look)> {
    if let Some((v, code)) = date(s) {
        return Some((v, look(code)));
    }
    if let Some((v, code)) = time(s) {
        return Some((v, look(code)));
    }
    // The time stands after the date.
    let (d, t) = s.char_indices().filter(|(_, c)| matches!(c, ' ' | 'T' | ',')).map(|(i, _)| (s[..i].trim_end_matches(','), s[i + 1..].trim())).find(|(d, t)| time(t).is_some() && date(d).is_some())?;
    let (day, _) = date(d)?;
    let (part, _) = time(t).filter(|t| t.0 < 1.0)?;
    Some((day + part, (9, None)))
}

/// The number of a date; the year can have two digits.
fn day(y: i64, m: i64, d: i64) -> Option<f64> {
    let y = if y < 100 { y + if y < 30 { 2000 } else { 1900 } } else { y };
    let long = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let ok = (if numfmt::has_excel_days() { 1900 } else { 1 }..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= *long.get(m as usize - 1)?;
    ok.then(|| numfmt::date_serial(&format!("{y:04}-{m:02}-{d:02}"))).flatten()
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// The number of a month from its name or the first three letters of it.
fn month(x: &str) -> Option<i64> {
    let x = x.to_lowercase();
    MONTHS.iter().position(|m| *m == x || (x.len() == 3 && m.starts_with(&x)) || (x == "sept" && *m == "september")).map(|m| m as i64 + 1)
}

/// A date as a day number: 2026-12-24, 24/12/2026, 24.12.26, 24 Dec 2026, Dec 24, 2026; 24 Dec and 24/12 of this year.
/// Day first, as in most countries; month first only when the other way is no date.
fn date(s: &str) -> Option<(f64, &'static str)> {
    let year = || numfmt::date_of(crate::funcs::base::today_serial() as i64).0;
    let p: Vec<&str> = s.split(['/', '-', '.']).collect();
    let numbers = |max: usize| p.iter().all(|x| !x.is_empty() && x.len() <= max && x.bytes().all(|c| c.is_ascii_digit()));
    if p.len() == 3 && numbers(4) {
        let n: Vec<i64> = p.iter().filter_map(|x| x.parse().ok()).collect();
        let v = match (p[0].len(), p[2].len()) {
            (4, _) => day(n[0], n[1], n[2]),
            (_, 2 | 4) => day(n[2], n[1], n[0]).or_else(|| day(n[2], n[0], n[1])),
            _ => None,
        };
        return Some((v?, "yyyy-mm-dd"));
    }
    if p.len() == 2 && numbers(2) && s.contains('/') {
        let n: Vec<i64> = p.iter().filter_map(|x| x.parse().ok()).collect();
        return Some((day(year(), n[1], n[0]).or_else(|| day(year(), n[0], n[1]))?, "d-mmm"));
    }
    let w: Vec<&str> = s.split([' ', ',', '-', '/']).filter(|x| !x.is_empty()).collect();
    let n = |x: &str| x.bytes().all(|c| c.is_ascii_digit()).then(|| x.parse::<i64>().ok()).flatten();
    match *w.as_slice() {
        [a, b, y] => {
            let y = n(y).filter(|_| y.len() == 2 || y.len() == 4)?;
            let v = match (month(b), month(a)) {
                (Some(m), _) => day(y, m, n(a)?),
                (_, Some(m)) => day(y, m, n(b)?),
                _ => None,
            };
            Some((v?, "yyyy-mm-dd"))
        }
        // "May 2026" is a month; "24 Dec" and "Dec 24" a day of this year.
        [a, b] => {
            if let (Some(m), Some(y)) = (month(a), n(b).filter(|_| b.len() == 4)) {
                return Some((day(y, m, 1)?, "mmm-yy"));
            }
            let (m, d) = match (month(a), month(b)) {
                (Some(m), None) => (m, n(b)?),
                (None, Some(m)) => (m, n(a)?),
                _ => return None,
            };
            Some((day(year(), m, d)?, "d-mmm"))
        }
        _ => None,
    }
}

/// "14:30", "2:30 pm", "14:30:15", "26:00", "5 pm" as a part of a day.
fn time(s: &str) -> Option<(f64, &'static str)> {
    let low = s.to_lowercase();
    let (t, add) = match (low.strip_suffix("am"), low.strip_suffix("pm")) {
        (Some(t), _) => (t.trim(), Some(0)),
        (_, Some(t)) => (t.trim(), Some(12)),
        _ => (low.as_str(), None),
    };
    let (t, part) = t.split_once('.').filter(|p| p.0.matches(':').count() == 2 && !p.1.is_empty() && p.1.bytes().all(|c| c.is_ascii_digit())).unwrap_or((t, ""));
    let p: Vec<&str> = t.split(':').collect();
    if !(if add.is_some() { 1..=3 } else { 2..=3 }).contains(&p.len()) || p.iter().any(|x| x.is_empty() || x.len() > 2 || !x.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n: Vec<u32> = p.iter().filter_map(|x| x.parse().ok()).collect();
    let (mut h, m, sec) = (n[0], n.get(1).copied().unwrap_or(0), n.get(2).copied().unwrap_or(0));
    if let Some(a) = add {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + a;
    }
    let more = if part.is_empty() { 0.0 } else { format!("0.{part}").parse().unwrap_or(0.0) };
    let code = if h >= 24 {
        "[h]:mm:ss"
    } else if part.is_empty() {
        "hh:mm:ss"
    } else {
        "hh:mm:ss.0"
    };
    (m < 60 && sec < 60).then(|| ((f64::from(h * 3600 + m * 60 + sec) + more) / 86400.0, code))
}

/// The text to edit of a number that a cell shows with the format `code`: a date, a time or a percent as a person writes it.
/// None: the number itself.
pub fn editable(v: f64, code: &str) -> Option<String> {
    use crate::funcs::text::text_format::{is_calendar, is_moment, is_percent};
    if is_percent(code) {
        return Some(format!("{}%", numfmt::fmt_full(v * 100.0)));
    }
    if !is_moment(code) || v < 0.0 {
        return None;
    }
    let time = |v: f64| {
        let ms = (v * 86_400_000.0).round() as i64;
        let (s, ms) = (ms / 1000, ms % 1000);
        format!("{:02}:{:02}:{:02}{}", s / 3600, s / 60 % 60, s % 60, if ms > 0 { format!(".{ms:03}") } else { String::new() })
    };
    if !is_calendar(code) && (v < 1.0 || code.contains('[')) {
        return Some(time(v));
    }
    let day = numfmt::date_text(v)?;
    Some(if v.fract() == 0.0 { day } else { format!("{day} {}", time(v.fract())) })
}

fn quoted(t: &str) -> String {
    format!("\"{t}\"")
}

// ------------------------------------------------------------------ text files

/// The order of the day and the month in dates such as 03/04/2026.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    DayFirst,
    MonthFirst,
}

/// The two first numbers of a date such as 03/04/2026.
fn first_two(s: &str) -> Option<(u32, u32)> {
    let s = s.split([' ', 'T']).next()?;
    let p: Vec<&str> = s.split(['/', '-', '.']).collect();
    let ok = p.len() == 3 && p[0].len() <= 2 && p[1].len() <= 2 && matches!(p[2].len(), 2 | 4) && p.iter().all(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit()));
    ok.then(|| Some((p[0].parse().ok()?, p[1].parse().ok()?))).flatten()
}

/// Whether some of these texts can only be a date with the day first, and some only one with the month first.
pub fn orders<'a>(texts: impl Iterator<Item = &'a str>) -> (bool, bool) {
    texts.filter_map(first_two).fold((false, false), |(d, m), (a, b)| (d || a > 12, m || b > 12))
}

/// The number that a text of a file is, with a format that shows the same text, so nothing of the text is lost.
/// None: it stays text.
pub fn exact(t: &str, order: Option<Order>) -> Option<(f64, Look)> {
    let b = t.as_bytes();
    if b.len() > 40 || b.len() < 2 || !b.iter().any(u8::is_ascii_digit) || t.trim().len() != t.len() {
        return None;
    }
    let (v, code) = exact_number(t).or_else(|| exact_moment(t, order))?;
    (v.is_finite() && numfmt::fmt_custom(v, &code) == t).then(|| (v, look(&code)))
}

fn exact_number(t: &str) -> Option<(f64, String)> {
    // How the number below zero looks around its digits.
    let (neg, x, around): (bool, &str, fn(&str) -> String) = if let Some(x) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        (true, x, |c| format!("{c};({c})"))
    } else if let Some(x) = t.strip_suffix('-') {
        (true, x, |c| format!("{c};{c}\\-"))
    } else if let Some(x) = t.strip_prefix('-') {
        (true, x, |c| c.to_string())
    } else {
        (false, t, |c| c.to_string())
    };
    let (mut before, mut after, mut x) = (String::new(), String::new(), x);
    let mut inner = false;
    if let Some((sign, first, rest)) = with_money(x) {
        let free = rest.trim();
        let gap = " ".repeat(rest.len() - free.len());
        if first {
            before = quoted(&format!("{sign}{gap}"));
        } else {
            after = quoted(&format!("{gap}{sign}"));
        }
        x = free;
        if let Some(y) = x.strip_prefix('-') {
            inner = true;
            x = y;
        }
    }
    let mut hundred = 1.0;
    if let Some(y) = x.strip_suffix('%') {
        let free = y.trim_end();
        after = format!("{}%{after}", if free.len() < y.len() { quoted(&y[free.len()..]) } else { String::new() });
        x = free;
        hundred = 100.0;
    }
    let (v, groups, n) = plain(x)?;
    // 007 is the name of something; a number of more than 15 digits is not kept exactly.
    let whole = x.split('.').next().unwrap_or("");
    if (whole.len() > 1 && whole.starts_with('0')) || x.bytes().filter(u8::is_ascii_digit).count() > 15 || (neg && inner) {
        return None;
    }
    let part = if n > 0 { format!(".{}", "0".repeat(n)) } else { String::new() };
    let digits = if whole.is_empty() { "" } else { "0" };
    let v = if hundred > 1.0 { (v * 1e10).round() / 1e12 } else { v };
    let v = if neg || inner { -v } else { v };
    let core = match groups {
        false => format!("{before}{digits}{part}{after}"),
        true => {
            let c = format!("{before}#,##0{part}{after}");
            // Indian groups: 1,20,000.
            if numfmt::fmt_custom(v.abs(), &c).chars().filter(|c| *c == ',').count() != x.matches(',').count() || whole.split(',').any(|g| g.len() == 2 && !whole.starts_with(g)) {
                let c = |g: &str| format!("{before}{g}{part}{after}");
                let (big, mid) = ("##\\,##\\,##\\,##0", "##\\,##\\,##0");
                match neg || inner {
                    false => format!("[>=10000000]{};[>=100000]{};{}", c(big), c(mid), c("#,##0")),
                    true => format!("[<=-10000000]-{};[<=-100000]-{};{}", c(big), c(mid), c("#,##0")),
                }
            } else {
                c
            }
        }
    };
    if inner {
        return Some((v, format!("{core};{before}-{}", core.strip_prefix(&before)?)));
    }
    Some((v, around(&core)))
}

fn exact_moment(t: &str, order: Option<Order>) -> Option<(f64, String)> {
    if let Some(d) = exact_date(t, order) {
        return Some(d);
    }
    if let Some(x) = exact_time(t) {
        return Some(x);
    }
    let (i, sep) = t.char_indices().find(|(i, c)| matches!(c, ' ' | 'T') && exact_time(&t[i + 1..]).is_some())?;
    let ((d, dc), (x, xc)) = (exact_date(&t[..i], order)?, exact_time(&t[i + 1..])?);
    (x < 1.0).then(|| (d + x, format!("{dc}{}{xc}", if sep == 'T' { "\"T\"" } else { " " })))
}

fn exact_date(t: &str, order: Option<Order>) -> Option<(f64, String)> {
    // The parts and the signs between them.
    let (mut parts, mut signs) = (vec![String::new()], Vec::new());
    for c in t.chars() {
        if c.is_ascii_alphanumeric() {
            if parts.len() == signs.len() {
                parts.push(String::new());
            }
            parts.last_mut()?.push(c);
        } else if matches!(c, '/' | '-' | '.' | ' ' | ',') {
            if parts.len() > signs.len() {
                signs.push(String::new());
            }
            signs.last_mut()?.push(c);
        } else {
            return None;
        }
    }
    if parts.len() != 3 || signs.len() != 2 || parts.iter().any(String::is_empty) {
        return None;
    }
    let n = |k: usize| parts[k].bytes().all(|c| c.is_ascii_digit()).then(|| parts[k].parse::<i64>().ok()).flatten();
    let short = |k: usize, w: &str| w.repeat(parts[k].len().min(2));
    let year = |k: usize| match parts[k].len() {
        2 => Some("yy"),
        4 => Some("yyyy"),
        _ => None,
    };
    let name = |k: usize| if parts[k].len() == 3 { "mmm" } else { "mmmm" };
    let ((y, m, d), codes) = if let Some(m) = month(&parts[1]) {
        ((n(2)?, m, n(0)?), [short(0, "d"), name(1).into(), year(2)?.into()])
    } else if let Some(m) = month(&parts[0]) {
        ((n(2)?, m, n(1)?), [name(0).into(), short(1, "d"), year(2)?.into()])
    } else if parts[0].len() == 4 {
        ((n(0)?, n(1)?, n(2)?), ["yyyy".into(), short(1, "m"), short(2, "d")])
    } else if signs[0] != signs[1] || !matches!(signs[0].as_str(), "/" | "-" | ".") {
        return None;
    } else {
        match order? {
            Order::DayFirst => ((n(2)?, n(1)?, n(0)?), [short(0, "d"), short(1, "m"), year(2)?.into()]),
            Order::MonthFirst => ((n(2)?, n(0)?, n(1)?), [short(0, "m"), short(1, "d"), year(2)?.into()]),
        }
    };
    Some((day(y, m, d)?, format!("{}{}{}{}{}", codes[0], signs[0], codes[1], signs[1], codes[2])))
}

fn exact_time(t: &str) -> Option<(f64, String)> {
    let (v, _) = time(t).filter(|_| t.contains(':'))?;
    let (clock, end) = t.split_once(' ').unwrap_or((t, ""));
    let mut p = clock.split(':');
    let h = p.next()?;
    let code = if v >= 1.0 { "[h]".to_string() } else { "h".repeat(h.len()) };
    let mut code = code + ":mm";
    p.next()?;
    if let Some(s) = p.next() {
        code += ":ss";
        if let Some((_, part)) = s.split_once('.') {
            code += &format!(".{}", "0".repeat(part.len()));
        }
    }
    if !end.is_empty() {
        code += if end.starts_with(['a', 'p']) { " am/pm" } else { " AM/PM" };
    }
    Some((v, code))
}
