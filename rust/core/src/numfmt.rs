//! Number formatting with the exact rounding rules of the Kotlin app (Java's `String.format`): the shortest decimal
//! representation of the double is rounded half-up, so 2.675 formats as "2.68" and 0.125 as "0.13".

use std::collections::HashMap;

/// Shortest decimal digits of a finite value > 0: value = d0.d1d2... x 10^exp.
fn shortest(v: f64) -> (Vec<u8>, i32) {
    let s = format!("{:e}", v);
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let digits: Vec<u8> = m.bytes().filter(|b| b.is_ascii_digit()).map(|b| b - b'0').collect();
    (digits, e.parse().unwrap_or(0))
}

/// Rounds the digit string half-up so that `keep` digits remain (keep may be <= 0).
fn round_digits(d: &[u8], e: i32, keep: i32) -> (Vec<u8>, i32) {
    let n = d.len() as i32;
    if keep >= n {
        return (d.to_vec(), e);
    }
    if keep < 0 {
        return (vec![0], 0);
    }
    if keep == 0 {
        return if d[0] >= 5 { (vec![1], e + 1) } else { (vec![0], 0) };
    }
    let k = keep as usize;
    let mut out: Vec<u8> = d[..k].to_vec();
    if d[k] >= 5 {
        let mut i = k;
        loop {
            if i == 0 {
                out.insert(0, 1);
                return (out, e + 1);
            }
            i -= 1;
            if out[i] == 9 {
                out[i] = 0;
            } else {
                out[i] += 1;
                break;
            }
        }
    }
    (out, e)
}

fn nonfinite(v: f64) -> Option<String> {
    if v.is_nan() {
        Some("NaN".into())
    } else if v.is_infinite() {
        Some(if v > 0.0 { "Infinity" } else { "-Infinity" }.into())
    } else {
        None
    }
}

/// `%.{decimals}f` with Java's half-up rounding.
pub fn fixed(v: f64, decimals: usize) -> String {
    if let Some(s) = nonfinite(v) {
        return s;
    }
    let neg = v.is_sign_negative();
    let a = v.abs();
    let (d, e) = if a == 0.0 {
        (vec![0u8], 0)
    } else {
        let (d0, e0) = shortest(a);
        round_digits(&d0, e0, e0 + 1 + decimals as i32)
    };
    let digit = |i: i32| -> char { if i < 0 { '0' } else { d.get(i as usize).map_or('0', |x| (b'0' + x) as char) } };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    for exp in (0..=e.max(0)).rev() {
        out.push(digit(e - exp));
    }
    if decimals > 0 {
        out.push('.');
        for k in 0..decimals as i32 {
            out.push(digit(e + 1 + k));
        }
    }
    out
}

fn group(s: &str) -> String {
    let (sign, rest) = if let Some(r) = s.strip_prefix('-') { ("-", r) } else { ("", s) };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if !int.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_string(); // NaN / Infinity
    }
    let mut g = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            g.push(',');
        }
        g.push(ch);
    }
    format!("{}{}{}", sign, g, frac.map(|f| format!(".{}", f)).unwrap_or_default())
}

/// Scientific notation as Excel's General format shows it: up to 6 significant digits, a signed exponent of at least
/// two digits ("1E+20", "1.5E-07", "-1.23457E+15").
fn general_sci(v: f64) -> String {
    let (d0, e0) = shortest(v.abs());
    let (d, e) = round_digits(&d0, e0, 6);
    let mut m = String::new();
    m.push((b'0' + d[0]) as char);
    let rest: String = d[1..].iter().map(|x| (b'0' + x) as char).collect();
    let rest = rest.trim_end_matches('0');
    if !rest.is_empty() {
        m.push('.');
        m.push_str(rest);
    }
    format!("{}{}E{}{:02}", if v < 0.0 { "-" } else { "" }, m, if e < 0 { '-' } else { '+' }, e.abs())
}

/// General format of a number: integers print without decimals, other values with up to 10 significant digits.
pub fn fmt(v: f64) -> String {
    if v.is_finite() && v == v.trunc() && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    if let Some(s) = nonfinite(v) {
        return s;
    }
    let (d0, e0) = shortest(v.abs());
    let (_, e) = round_digits(&d0, e0, 10);
    if !(-4..10).contains(&e) {
        return general_sci(v);
    }
    let s = fixed(v, (9 - e).max(0) as usize);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Cell number format by code (see `sheet::CellFmt`): 0 General .. 15 red negatives; 16 custom is `fmt_custom`.
pub fn fmt_num(v: f64, code: i32) -> String {
    match code {
        5 => date_text(v).unwrap_or_else(|| fmt(v)),
        1 => fixed(v, 2),
        2 => format!("{}%", fixed(v * 100.0, 0)),
        3 => group(&fixed(v, 0)),
        4 => group(&fixed(v, 2)),
        6 => format!("\u{20B9}{}", group(&fixed(v, 2))),
        7 => format!("${}", group(&fixed(v, 2))),
        8 => time_text(v),
        9 => format!("{} {}", date_text(v).unwrap_or_else(|| fmt(v)), &time_text(v)[..5]),
        10 => fraction_text(v),
        11 => sci_text(v),
        12 => fmt(v),
        13 => format!("{}%", fixed(v * 100.0, 2)),
        14 => {
            let body = group(&fixed(v.abs(), 2));
            if v < 0.0 { format!("$ ({body})") } else { format!("$  {body} ") }
        }
        15 => group(&fixed(v, 2)),
        _ => fmt(v),
    }
}

/// Days from 1970-01-01 to a civil date (proleptic Gregorian), and back.
pub(crate) fn days_from_civil(y0: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y0 - 1 } else { y0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
pub(crate) fn civil(z0: i64) -> (i64, i64, i64) {
    let z = z0 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}
/// Spreadsheet day 0 (1899-12-30), so that 1900-03-01 is day 61 as in Excel and LibreOffice.
pub(crate) fn epoch() -> i64 {
    days_from_civil(1899, 12, 30)
}
/// A day number as "YYYY-MM-DD" (the Date format), or None outside 0..=2958465 (year 9999).
pub fn date_text(v: f64) -> Option<String> {
    if !(0.0..=2_958_465.0).contains(&v) {
        return None;
    }
    let (y, m, d) = civil(v.floor() as i64 + epoch());
    Some(format!("{y:04}-{m:02}-{d:02}"))
}
/// "YYYY-MM-DD" (optionally followed by a time, which is kept as a fraction of the day) as a day number.
pub fn date_serial(s: &str) -> Option<f64> {
    let (date, time) = s.split_once('T').unwrap_or((s, ""));
    // A time zone at the end ("Z", "+05:30", "-08:00") is left out, as Excel does.
    let time = time.trim_end_matches(['Z', 'z']);
    let time = match time.rfind(['+', '-']) {
        Some(i) if i > 0 => &time[..i],
        _ => time,
    };
    let mut it = date.splitn(3, '-');
    let (y, m, d): (i64, i64, i64) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut v = (days_from_civil(y, m, d) - epoch()) as f64;
    if !time.is_empty() {
        let p: Vec<f64> = time.split(':').filter_map(|x| x.parse().ok()).collect();
        v += (p.first().copied().unwrap_or(0.0) * 3600.0 + p.get(1).copied().unwrap_or(0.0) * 60.0 + p.get(2).copied().unwrap_or(0.0)) / 86400.0;
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_format() {
        assert_eq!(fmt(7.0), "7");
        assert_eq!(fmt(-0.0), "0");
        assert_eq!(fmt(2.5), "2.5");
        assert_eq!(fmt(0.1 + 0.2), "0.3");
        assert_eq!(fmt(1.0 / 3.0), "0.3333333333");
        assert_eq!(fmt(123456.789), "123456.789");
        assert_eq!(fmt(1e20), "1E+20");
        assert_eq!(fmt(1.5e-7), "1.5E-07");
        assert_eq!(fmt(f64::NAN), "NaN");
    }

    #[test]
    fn half_up_like_java() {
        assert_eq!(fmt_num(2.675, 1), "2.68");
        assert_eq!(fmt_num(0.125, 1), "0.13");
        assert_eq!(fmt_num(0.005, 1), "0.01");
        assert_eq!(fmt_num(1.005, 1), "1.01");
        assert_eq!(fmt_num(9.999, 1), "10.00");
    }

    #[test]
    fn percent_and_thousands() {
        assert_eq!(fmt_num(0.256, 2), "26%");
        assert_eq!(fmt_num(1234.5, 4), "1,234.50");
        assert_eq!(fmt_num(1234567.0, 3), "1,234,567");
        assert_eq!(fmt_num(-1234.5, 4), "-1,234.50");
        assert_eq!(fmt_num(999.0, 4), "999.00");
        assert_eq!(fmt_num(3.0, 0), "3");
        assert_eq!(fmt_num(1e-7, 1), "0.00");
    }
}

/// Time of day from the fraction of a day number: "HH:MM:SS".
pub fn time_text(v: f64) -> String {
    let secs = ((v - v.floor()) * 86400.0).round() as i64;
    let secs = secs.rem_euclid(86400);
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
}

/// A fraction with denominator up to 99 ("1 1/2", "-3/4", "2").
pub fn fraction_text(v: f64) -> String {
    if let Some(s) = nonfinite(v) {
        return s;
    }
    let neg = v < 0.0;
    let a = v.abs();
    let whole = a.floor();
    let frac = a - whole;
    let (mut best_n, mut best_d, mut best_err) = (0i64, 1i64, f64::MAX);
    for d in 1..=99i64 {
        let n = (frac * d as f64).round() as i64;
        let err = (frac - n as f64 / d as f64).abs();
        if err < best_err {
            best_err = err;
            best_n = n;
            best_d = d;
        }
    }
    let (mut w, mut n, d) = (whole as i64, best_n, best_d);
    if n == d {
        w += 1;
        n = 0;
    }
    let g = gcd(n, d);
    let (n, d) = if g > 0 { (n / g, d / g) } else { (n, d) };
    let sign = if neg && (w > 0 || n > 0) { "-" } else { "" };
    match (w, n) {
        (0, 0) => "0".into(),
        (_, 0) => format!("{sign}{w}"),
        (0, _) => format!("{sign}{n}/{d}"),
        _ => format!("{sign}{w} {n}/{d}"),
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

/// Scientific notation "1.23E+04" with two decimals.
pub fn sci_text(v: f64) -> String {
    if let Some(s) = nonfinite(v) {
        return s;
    }
    if v == 0.0 {
        return "0.00E+00".into();
    }
    let e = v.abs().log10().floor() as i32;
    let m = v / 10f64.powi(e);
    // Rounding the mantissa may push it to 10.00; renormalise.
    let ms = fixed(m, 2);
    if ms.starts_with("10") || ms.starts_with("-10") {
        format!("{}E{:+03}", fixed(m / 10.0, 2), e + 1)
    } else {
        format!("{ms}E{e:+03}")
    }
}

/// The built-in format text for a code (for codecs that store format strings); None for General/custom.
pub fn code_text(code: u8) -> Option<&'static str> {
    Some(match code {
        1 => "0.00",
        2 => "0%",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => "yyyy-mm-dd",
        6 => "\u{20B9}#,##0.00",
        7 => "$#,##0.00",
        8 => "hh:mm:ss",
        9 => "yyyy-mm-dd hh:mm",
        10 => "# ??/??",
        11 => "0.00E+00",
        12 => "@",
        13 => "0.00%",
        14 => "_($* #,##0.00_)",
        15 => "#,##0.00;[Red]-#,##0.00",
        _ => return None,
    })
}

/// Classifies a format string into a built-in code when it matches one (or a close built-in), else 16 (custom).
pub fn code_of_text(text: &str) -> u8 {
    let t = text.trim();
    for code in 1..=15u8 {
        if code_text(code) == Some(t) {
            return code;
        }
    }
    let low = t.to_ascii_lowercase();
    if low.contains("e+00") || low.contains("e-00") {
        return 11;
    }
    if t.contains("??/") || t.contains("?/?") {
        return 10;
    }
    if t == "@" {
        return 12;
    }
    16
}

/// True when a number format shows a calendar date (a year or day part, outside quotes, escapes and brackets). A
/// time-only or elapsed-time format ("h:mm", "[h]:mm") is not a date.
pub fn is_date_format(code: &str) -> bool {
    let first = split_sections(code).into_iter().next().unwrap_or_default();
    let (mut quoted, mut bracket, mut escaped) = (false, false, false);
    for ch in first.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '"' => quoted = !quoted,
            '\\' if !quoted => escaped = true,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            'y' | 'Y' | 'd' | 'D' if !quoted && !bracket => return true,
            _ => {}
        }
    }
    false
}

/// Formats a number with an Excel-style custom format string: `;` sections (positive;negative;zero;text), quoted
/// literals, escapes, [colour]/[condition] sections (dropped), 0/#/? placeholders, grouping, decimals, %, currency
/// symbols and other literal characters, date/time tokens (yyyy yy mm m dd d hh h ss), fraction ??/?? and E+00.
pub fn fmt_custom(v: f64, code: &str) -> String {
    if let Some(s) = nonfinite(v) {
        return s;
    }
    let sections = split_sections(code);
    let (section, neg) = pick_section(v, &sections);
    // A date or time that cannot be shown (before 1900 or after 9999) shows as hashes, as in Excel. Elapsed time
    // ([h]:mm) may be any size but not below zero.
    if is_datetime_section(section) {
        let elapsed = has_elapsed(section);
        if v < 0.0 && (neg || !elapsed) || (!elapsed && v >= 2_958_466.0) || v.abs() >= 1e11 {
            return "#######".into();
        }
    }
    let a = v.abs();
    let body = fmt_section(a, section);
    if neg && v < 0.0 && !body.starts_with('-') {
        format!("-{body}")
    } else {
        body
    }
}

/// A [condition] at the start of a section ("[>=1000]", "[<0]"), as (operator, value).
fn condition(section: &str) -> Option<(String, f64)> {
    let mut rest = section;
    while let Some(inner_start) = rest.strip_prefix('[') {
        let end = inner_start.find(']')?;
        let inner = &inner_start[..end];
        let op_len = inner.chars().take_while(|c| matches!(c, '<' | '>' | '=')).count();
        if op_len > 0 {
            let value = inner[op_len..].trim().parse::<f64>().ok()?;
            return Some((inner[..op_len].to_string(), value));
        }
        rest = &inner_start[end + 1..];
    }
    None
}

fn holds(op: &str, v: f64, x: f64) -> bool {
    match op {
        "<" => v < x,
        "<=" | "=<" => v <= x,
        ">" => v > x,
        ">=" | "=>" => v >= x,
        "<>" => v != x,
        _ => v == x,
    }
}

/// The section that formats `v`, and whether a minus sign goes in front. Without conditions: positive; negative
/// (written with its own sign); zero; text. With conditions ([>=1000]...): the first section whose condition holds,
/// else the next section without a condition.
fn pick_section(v: f64, sections: &[String]) -> (&str, bool) {
    let conds: Vec<Option<(String, f64)>> = sections.iter().map(|s| condition(s)).collect();
    if conds.iter().any(Option::is_some) {
        let numeric: Vec<usize> = (0..sections.len().min(3)).collect();
        for &i in &numeric {
            if let Some((op, x)) = &conds[i] {
                if holds(op, v, *x) {
                    // A section for negative numbers writes its own sign, as without conditions.
                    return (&sections[i], !(op.starts_with('<') && *x <= 0.0));
                }
            }
        }
        if let Some(&i) = numeric.iter().find(|&&i| conds[i].is_none()) {
            return (&sections[i], true);
        }
        // No section fits: Excel shows hashes; the General format is shown here.
        return ("General", true);
    }
    if v < 0.0 && sections.len() > 1 {
        (&sections[1], false)
    } else if v == 0.0 && sections.len() > 2 {
        (&sections[2], false)
    } else {
        (sections.first().map(String::as_str).unwrap_or("General"), true)
    }
}

/// The section with quoted text and escaped characters taken out, in lower case (to find its tokens).
fn tokens_of(section: &str) -> String {
    let mut p = String::new();
    let (mut q, mut esc) = (false, false);
    for ch in section.to_ascii_lowercase().chars() {
        if esc {
            esc = false;
        } else if ch == '\\' && !q {
            esc = true;
        } else if ch == '"' {
            q = !q;
        } else if !q {
            p.push(ch);
        }
    }
    p
}

/// Elapsed-time brackets: [h], [hh], [m], [mm], [s], [ss].
fn has_elapsed(section: &str) -> bool {
    elapsed_unit(section).is_some()
}

fn elapsed_unit(section: &str) -> Option<char> {
    let t = tokens_of(section);
    let mut rest = t.as_str();
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let end = after.find(']')?;
        let inner = &after[..end];
        if let Some(c) = inner.chars().next() {
            if matches!(c, 'h' | 'm' | 's') && inner.chars().all(|x| x == c) {
                return Some(c);
            }
        }
        rest = &after[end + 1..];
    }
    None
}

fn is_datetime_section(section: &str) -> bool {
    if has_elapsed(section) {
        return true;
    }
    let plain = tokens_of(&strip_brackets(section));
    let plain = plain.replace("general", "");
    plain.contains('y') || plain.contains('d') || (plain.contains('h') && (plain.contains('m') || plain.contains('s'))) || plain.contains("am/pm") || plain.contains("a/p")
}

fn split_sections(code: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut quoted, mut esc) = (false, false);
    for ch in code.chars() {
        // `out` always has a section to write to: it starts with one and only grows.
        let cur = out.len() - 1;
        if esc {
            out[cur].push('\\');
            out[cur].push(ch);
            esc = false;
            continue;
        }
        match ch {
            '\\' if !quoted => esc = true,
            '"' => {
                quoted = !quoted;
                out[cur].push(ch);
            }
            ';' if !quoted => out.push(String::new()),
            _ => out[cur].push(ch),
        }
    }
    if esc {
        let cur = out.len() - 1;
        out[cur].push('\\');
    }
    out
}

/// Strips [..] directives (colours, conditions, currency locales keep their symbol) and returns the plain section.
fn strip_brackets(section: &str) -> String {
    let mut out = String::new();
    let mut chars = section.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                out.push(ch);
            }
            '[' if !quoted => {
                let inner: String = chars.by_ref().take_while(|&c| c != ']').collect();
                // Elapsed time ([h], [mm], [ss]) is kept for fmt_datetime.
                let low = inner.to_ascii_lowercase();
                if let Some(c) = low.chars().next().filter(|c| matches!(c, 'h' | 'm' | 's')) {
                    if low.chars().all(|x| x == c) {
                        out.push('[');
                        out.push_str(&inner);
                        out.push(']');
                        continue;
                    }
                }
                // [$$-409] / [$₹-hi-IN] carry the currency symbol after '$'.
                if let Some(rest) = inner.strip_prefix('$') {
                    if let Some(sym) = rest.split('-').next() {
                        out.push_str(sym);
                    }
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

fn fmt_section(a: f64, section: &str) -> String {
    let s = strip_brackets(section);
    let low = s.to_ascii_lowercase();
    // Date/time section: y/d tokens, or h with m/s, outside quotes.
    let plain: String = {
        let mut p = String::new();
        let mut q = false;
        for ch in low.chars() {
            if ch == '"' { q = !q; } else if !q { p.push(ch); }
        }
        p
    };
    if is_datetime_section(section) {
        return fmt_datetime(a, &s);
    }
    if plain.contains("??/") || plain.contains("?/?") {
        // Keep literal prefix/suffix around the fraction.
        let (pre, post) = literal_edges(&s);
        return format!("{pre}{}{post}", fraction_text(a));
    }
    if plain.contains("e+") || plain.contains("e-") {
        let (pre, post) = literal_edges(&s);
        return format!("{pre}{}{post}", sci_text(a));
    }
    // Numeric section: find the placeholder run (0 # ? . ,) and literal text around it.
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = String::new();
    let percent = plain.contains('%');
    let value = if percent { a * 100.0 } else { a };
    // Digit placeholders split by literal text ("(000) 000-0000", "00000-0000"): the digits of one number fill them.
    let runs = placeholder_runs(&chars);
    if runs.len() > 1 && runs[..runs.len() - 1].iter().all(|&(a, b)| !chars[a..b].contains(&'.')) {
        return fmt_split_digits(value, &chars, &runs);
    }
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            '_' => {
                i += 2; // "_x" reserves the width of x: one space
                out.push(' ');
            }
            '*' => {
                i += 2; // "*x" repeats x to fill: nothing in plain text
            }
            '0' | '#' | '?' | '.' | ',' => {
                // Consume the whole numeric pattern.
                let start = i;
                while i < chars.len() && matches!(chars[i], '0' | '#' | '?' | '.' | ',') {
                    i += 1;
                }
                out.push_str(&fmt_pattern(value, &chars[start..i]));
            }
            '@' => {
                out.push_str(&fmt(a));
                i += 1;
            }
            'g' | 'G' if chars[i..].iter().take(7).collect::<String>().eq_ignore_ascii_case("general") => {
                out.push_str(&fmt(value));
                i += 7;
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// Literal text before/after the numeric part of a section (quotes and escapes resolved).
fn literal_edges(s: &str) -> (String, String) {
    let resolve = |t: &str| -> String {
        let mut out = String::new();
        let mut chars = t.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => {
                    for c in chars.by_ref() {
                        if c == '"' { break; }
                        out.push(c);
                    }
                }
                '\\' => {
                    if let Some(c) = chars.next() { out.push(c); }
                }
                '_' => out.push(' '),
                '*' => { chars.next(); }
                _ => out.push(ch),
            }
        }
        out
    };
    let first = s.find(|c: char| matches!(c, '0' | '#' | '?' | 'e' | 'E')).unwrap_or(s.len());
    let last = s.rfind(|c: char| matches!(c, '0' | '#' | '?' | '/' | 'e' | 'E' | '+' | '-')).map(|i| i + 1).unwrap_or(first);
    (resolve(&s[..first]), resolve(&s[last.min(s.len())..]))
}

/// The runs of placeholders (0 # ? . ,) outside quotes and escapes, as (start, end) in `chars`.
fn placeholder_runs(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '\\' | '_' | '*' => i += 2,
            '0' | '#' | '?' => {
                let start = i;
                while i < chars.len() && matches!(chars[i], '0' | '#' | '?' | '.' | ',') {
                    i += 1;
                }
                out.push((start, i));
            }
            _ => i += 1,
        }
    }
    out
}

/// Fills placeholder runs that literal text splits with the digits of one number, from the right; the first run
/// takes any digits left over. Only the last run may hold decimals.
fn fmt_split_digits(v: f64, chars: &[char], runs: &[(usize, usize)]) -> String {
    let last: String = chars[runs[runs.len() - 1].0..runs[runs.len() - 1].1].iter().collect();
    let frac_pat = last.split_once('.').map(|(_, f)| f.to_string()).unwrap_or_default();
    let decimals = frac_pat.chars().filter(|c| matches!(c, '0' | '#' | '?')).count();
    let fixed = fixed(v, decimals);
    let (int_digits, frac_digits) = match fixed.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (fixed, String::new()),
    };
    let int_digits = if int_digits == "0" { String::new() } else { int_digits };
    // Integer placeholder positions, left to right, over all runs.
    let mut slots: Vec<(usize, char)> = Vec::new();
    for (k, &(a, b)) in runs.iter().enumerate() {
        for (i, &c) in chars.iter().enumerate().take(b).skip(a) {
            if k == runs.len() - 1 && chars[a..=i].contains(&'.') {
                break;
            }
            if matches!(c, '0' | '#' | '?') {
                slots.push((i, c));
            }
        }
    }
    let mut fill: HashMap<usize, String> = HashMap::new();
    let digits: Vec<char> = int_digits.chars().collect();
    let mut d = digits.len();
    for (n, &(i, c)) in slots.iter().enumerate().rev() {
        let text = if n == 0 {
            let s: String = digits[..d].iter().collect();
            d = 0;
            if s.is_empty() { placeholder_blank(c) } else { s }
        } else if d > 0 {
            d -= 1;
            digits[d].to_string()
        } else {
            placeholder_blank(c)
        };
        fill.insert(i, text);
    }
    let mut out = String::new();
    let mut i = 0;
    let (la, lb) = runs[runs.len() - 1];
    while i < chars.len() {
        let ch = chars[i];
        if let Some(t) = fill.get(&i) {
            out.push_str(t);
            i += 1;
            continue;
        }
        match ch {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if let Some(c) = chars.get(i + 1) {
                    out.push(*c);
                }
                i += 2;
            }
            '_' => {
                out.push(' ');
                i += 2;
            }
            '*' => i += 2,
            '.' if (la..lb).contains(&i) => {
                let min_frac = frac_pat.chars().filter(|&c| c == '0').count();
                let mut f = frac_digits.clone();
                while f.len() > min_frac && f.ends_with('0') {
                    f.pop();
                }
                if !f.is_empty() {
                    out.push('.');
                    out.push_str(&f);
                }
                i = lb;
            }
            ',' if runs.iter().any(|&(a, b)| (a..b).contains(&i)) => i += 1,
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

fn placeholder_blank(c: char) -> String {
    match c {
        '0' => "0".into(),
        '?' => " ".into(),
        _ => String::new(),
    }
}

/// Formats with a placeholder pattern like #,##0.00 / 0.0# / 000.
fn fmt_pattern(v: f64, pat: &[char]) -> String {
    let text: String = pat.iter().collect();
    let (int_pat, frac_pat) = match text.split_once('.') {
        Some((a, b)) => (a, b),
        None => (text.as_str(), ""),
    };
    let grouping = int_pat.contains(',');
    // Trailing commas scale by thousands (0, shows thousands; 0.0,, shows millions).
    let scale = text.chars().rev().take_while(|&c| c == ',').count();
    let v = v / 1000f64.powi(scale as i32);
    let min_int = int_pat.chars().filter(|&c| c == '0').count();
    let max_frac = frac_pat.chars().filter(|c| matches!(c, '0' | '#' | '?')).count();
    let min_frac = frac_pat.chars().filter(|&c| c == '0').count();
    let fixed = fixed(v, max_frac);
    let (int_part, frac_part) = match fixed.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (fixed, String::new()),
    };
    let int_part = if int_part == "0" && min_int == 0 && v < 1.0 { String::new() } else { format!("{:0>width$}", int_part, width = min_int.max(1)) };
    let int_part = if grouping { group(&int_part) } else { int_part };
    let mut frac = frac_part;
    while frac.len() > min_frac && frac.ends_with('0') {
        frac.pop();
    }
    if frac.is_empty() {
        int_part
    } else {
        format!("{int_part}.{frac}")
    }
}

fn fmt_datetime(a: f64, section: &str) -> String {
    if !a.is_finite() || a.abs() >= 1e11 {
        return "#######".into();
    }
    // Rounded to the second first, so 23:59:59.9 is the next day at 00:00:00, date and all.
    let total = (a * 86400.0).round() as i64;
    let day = total.div_euclid(86400);
    let secs = total.rem_euclid(86400);
    let (y, mo, d) = civil(day + epoch());
    let (h, mi, sec) = (secs / 3600, (secs / 60) % 60, secs % 60);
    let low = section.to_ascii_lowercase();
    let ampm = low.contains("am/pm") || low.contains("a/p");
    let hour = if ampm { let x = h % 12; if x == 0 { 12 } else { x } } else { h };
    let mut out = String::new();
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    let mut seen_hour = false;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if i + 1 < chars.len() { out.push(chars[i + 1]); i += 2; } else { i += 1; }
            }
            // Elapsed time: [h] whole hours, [m] whole minutes, [s] whole seconds.
            '[' => {
                let inner: String = chars[i + 1..].iter().take_while(|&&c| c != ']').collect();
                let width = inner.chars().count();
                let value = match inner.to_ascii_lowercase().chars().next() {
                    Some('h') => {
                        seen_hour = true;
                        total / 3600
                    }
                    Some('m') => total / 60,
                    Some('s') => total,
                    _ => 0,
                };
                out.push_str(&format!("{value:0width$}"));
                i += width + 2;
            }
            'y' | 'Y' => {
                let n = run(&chars, i, ch);
                out.push_str(&if n >= 4 { format!("{y:04}") } else { format!("{:02}", y.rem_euclid(100)) });
                i += n;
            }
            'd' | 'D' => {
                let n = run(&chars, i, ch);
                // ddd is the short day name, dddd the full one (Excel, any letter case).
                let wd = (a.floor() as i64 + epoch() + 4).rem_euclid(7) as usize; // 1970-01-01 was a Thursday
                out.push_str(&match n { 1 => format!("{d}"), 2 => format!("{d:02}"), 3 => DAYS[wd][..3].to_string(), _ => DAYS[wd].to_string() });
                i += n;
            }
            'h' | 'H' => {
                let n = run(&chars, i, ch);
                seen_hour = true;
                out.push_str(&if n >= 2 { format!("{hour:02}") } else { format!("{hour}") });
                i += n;
            }
            's' | 'S' => {
                let n = run(&chars, i, ch);
                out.push_str(&if n >= 2 { format!("{sec:02}") } else { format!("{sec}") });
                i += n;
            }
            'm' | 'M' => {
                let n = run(&chars, i, ch);
                // m after h (or before s) is minutes; otherwise month.
                let next = chars.get(i + n).copied();
                let minutes = seen_hour || next == Some(':');
                if !minutes && n >= 3 {
                    // mmm is the short month name, mmmm the full one, mmmmm its first letter (Excel, any letter case).
                    let name = MONTHS[(mo - 1).clamp(0, 11) as usize];
                    out.push_str(match n { 3 => &name[..3], 4 => name, _ => &name[..1] });
                } else {
                    let val = if minutes { mi } else { mo };
                    out.push_str(&if n >= 2 { format!("{val:02}") } else { format!("{val}") });
                }
                i += n;
            }
            'a' | 'A' if chars[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                out.push_str(if h < 12 { "AM" } else { "PM" });
                i += 5;
            }
            'a' | 'A' if chars[i..].iter().take(3).collect::<String>().eq_ignore_ascii_case("a/p") => {
                let p = if h < 12 { 'a' } else { 'p' };
                out.push(if ch == 'A' { p.to_ascii_uppercase() } else { p });
                i += 3;
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn run(chars: &[char], i: usize, ch: char) -> usize {
    let mut n = 0;
    while chars.get(i + n).is_some_and(|&c| c.eq_ignore_ascii_case(&ch)) {
        n += 1;
    }
    n
}

#[cfg(test)]
mod custom_tests {
    use super::*;

    #[test]
    fn built_in_codes() {
        assert_eq!(fmt_num(1234.5, 6), "\u{20B9}1,234.50");
        assert_eq!(fmt_num(1234.5, 7), "$1,234.50");
        assert_eq!(fmt_num(0.5, 8), "12:00:00");
        assert_eq!(fmt_num(44927.75, 9), "2023-01-01 18:00");
        assert_eq!(fmt_num(1.5, 10), "1 1/2");
        assert_eq!(fmt_num(12345.0, 11), "1.23E+04");
        assert_eq!(fmt_num(0.1234, 13), "12.34%");
        assert_eq!(fmt_num(-1234.5, 14), "$ (1,234.50)");
        assert_eq!(fmt_num(-1234.5, 15), "-1,234.50");
        assert_eq!(code_of_text("$#,##0.00"), 7);
        assert_eq!(code_of_text("0.00E+00"), 11);
        assert_eq!(code_of_text("#,##0.000"), 16);
    }

    #[test]
    fn custom_formats() {
        assert_eq!(fmt_custom(1234.567, "#,##0.000"), "1,234.567");
        assert_eq!(fmt_custom(-1234.5, "#,##0.00;[Red](#,##0.00)"), "(1,234.50)");
        assert_eq!(fmt_custom(0.0, "0.00;-0.00;\"zero\""), "zero");
        assert_eq!(fmt_custom(0.256, "0.0%"), "25.6%");
        assert_eq!(fmt_custom(42.0, "\"Rs. \"#,##0"), "Rs. 42");
        assert_eq!(fmt_custom(44927.0, "dd/mm/yyyy"), "01/01/2023");
        // Month and day names, in any letter case (the Virek invoices use "DD MMM YYYY").
        assert_eq!(fmt_custom(46402.0, "DD MMM YYYY"), "15 Jan 2027");
        assert_eq!(fmt_custom(46402.0, "dddd, d mmmm yyyy"), "Friday, 15 January 2027");
        assert_eq!(fmt_custom(46402.0, "ddd mmmmm"), "Fri J");
        assert_eq!(fmt_custom(0.5, "hh:mm"), "12:00");
        assert_eq!(fmt_custom(0.75, "h:mm AM/PM"), "6:00 PM");
        assert_eq!(fmt_custom(2.25, "# ??/??"), "2 1/4");
        assert_eq!(fmt_custom(1234567.0, "0.0,,"), "1.2");
        assert_eq!(fmt_custom(5.0, "000"), "005");
        assert_eq!(fmt_custom(0.5, "#.00"), ".50");
    }
}
