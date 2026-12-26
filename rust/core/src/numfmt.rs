//! Number formatting with the exact rounding rules of the Kotlin app (Java's `String.format`): the shortest decimal
//! representation of the double is rounded half-up, so 2.675 formats as "2.68" and 0.125 as "0.13".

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

/// A number of the General format in a cell that is too narrow for its usual text: with fewer decimals, and then with an
/// exponent, as the programs do. None when nothing fits.
pub fn fmt_narrow(v: f64, mut fits: impl FnMut(&str) -> bool) -> Option<String> {
    let usual = fmt(v);
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let zero = |s: &str| !s.bytes().any(|b| (b'1'..=b'9').contains(&b));
    if !usual.contains('E') {
        if let Some((_, d)) = usual.split_once('.') {
            for n in (0..d.len()).rev() {
                let s = trim(fixed(v, n));
                // A small number does not become 0.
                if zero(&s) {
                    break;
                }
                if fits(&s) {
                    return Some(s);
                }
            }
        }
    }
    if !v.is_finite() {
        return None;
    }
    (0..=5).rev().map(|n| format!("{v:.n$e}")).filter_map(|s| {
        let (m, e) = s.split_once('e')?;
        let e: i32 = e.parse().ok()?;
        Some(format!("{}E{}{:02}", trim(m.to_string()), if e < 0 { '-' } else { '+' }, e.abs()))
    }).find(|s| fits(s))
}

/// A number as text in a formula (=A1&""): up to 15 digits as in Excel, not the 10 of a cell with the General format. The
/// form with an exponent is only for texts that would be longer than 21 characters.
pub fn fmt_full(v: f64) -> String {
    if let Some(s) = nonfinite(v) {
        return s;
    }
    if v == 0.0 {
        return "0".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let (d0, e0) = shortest(v.abs());
    let (d, e) = round_digits(&d0, e0, 15);
    let digits: String = d.iter().map(|x| (b'0' + x) as char).collect();
    let digits = digits.trim_end_matches('0');
    let n = digits.len() as i32;
    if (0..21).contains(&e) {
        return if n <= e + 1 { format!("{sign}{digits}{}", "0".repeat((e + 1 - n) as usize)) } else { format!("{sign}{}.{}", &digits[..e as usize + 1], &digits[e as usize + 1..]) };
    }
    if e < 0 && 1 - e + n <= 20 {
        return format!("{sign}0.{}{digits}", "0".repeat((-1 - e) as usize));
    }
    let (first, rest) = digits.split_at(1);
    let point = if rest.is_empty() { "" } else { "." };
    format!("{sign}{first}{point}{rest}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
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

/// How many seconds the clock of the user is before UTC.
static CLOCK: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Sets how many seconds the clock of the user is before UTC (19,800 in India), for TODAY and NOW. The core has no data of time
/// zones: the app asks the system, at the start and when the zone or the summer time changes.
pub fn set_clock(seconds: i32) {
    CLOCK.store(seconds.clamp(-86_400, 86_400), std::sync::atomic::Ordering::Relaxed);
}

/// The time of the user as days from 1970-01-01.
pub(crate) fn now() -> f64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    (secs + f64::from(CLOCK.load(std::sync::atomic::Ordering::Relaxed))) / 86400.0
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

thread_local! {
    /// The workbook counts days as Excel does (true) or as an OpenDocument file does.
    static EXCEL_DAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Excel has a day 1900-02-29 that never was (day 60): the days before it are one later than in an OpenDocument file (day 1 is
/// 1900-01-01), and there are none before day 0. An OpenDocument file counts from 1899-12-30, also below zero.
pub(crate) fn excel_days(on: bool) {
    EXCEL_DAYS.with(|d| d.set(on));
}
pub(crate) fn has_excel_days() -> bool {
    EXCEL_DAYS.with(|d| d.get())
}

/// The last day number: 9999-12-31.
pub(crate) const LAST_DAY: f64 = 2_958_465.0;

/// Whether a number is a day (or a time in it) that the workbook can show as a date.
pub(crate) fn is_day(v: f64) -> bool {
    // 0001-01-01 in an OpenDocument file.
    (if has_excel_days() { 0.0 } else { -693_593.0 }..LAST_DAY + 1.0).contains(&v)
}

/// Year, month and day of a day number.
pub(crate) fn date_of(day: i64) -> (i64, i64, i64) {
    match day {
        0 if has_excel_days() => (1900, 1, 0),
        60 if has_excel_days() => (1900, 2, 29),
        1..=59 if has_excel_days() => civil(day + 1 + epoch()),
        _ => civil(day + epoch()),
    }
}

/// The day number of a date.
pub(crate) fn day_of(y: i64, m: i64, d: i64) -> i64 {
    let day = days_from_civil(y, m, 1) - epoch();
    // The first of January and of February 1900 are the days 2 and 33 of an OpenDocument file.
    day + d - if has_excel_days() && day <= 60 { 2 } else { 1 }
}

/// A day number as "YYYY-MM-DD" (the Date format), or None when it is no date.
pub fn date_text(v: f64) -> Option<String> {
    if !is_day(v) {
        return None;
    }
    let (y, m, d) = date_of(v.floor() as i64);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}
/// The same for an OpenDocument file, whatever the workbook counts.
pub(crate) fn odf_date_text(v: f64) -> Option<String> {
    let (y, m, d) = (v.is_finite() && v.abs() <= LAST_DAY).then(|| civil(v.floor() as i64 + epoch()))?;
    (1..=9999).contains(&y).then(|| format!("{y:04}-{m:02}-{d:02}"))
}
/// The day number of a date in an OpenDocument file.
pub(crate) fn odf_date_serial(s: &str) -> Option<f64> {
    let excel = has_excel_days();
    excel_days(false);
    let v = date_serial(s);
    excel_days(excel);
    v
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
    // A year before the year 1 has a sign.
    if date.starts_with('-') {
        return None;
    }
    let mut it = date.splitn(3, '-');
    let (y, m, d): (i64, i64, i64) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) && (y, m, d) != (1900, 1, 0) {
        return None;
    }
    let mut v = day_of(y, m, d) as f64;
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
    fn a_general_number_gets_shorter_to_fit() {
        let at = |v: f64, n: usize| super::fmt_narrow(v, |s| s.len() <= n);
        assert_eq!(at(259203.234567, 8).as_deref(), Some("259203.2"));
        assert_eq!(at(259203.99, 7).as_deref(), Some("259204"));
        assert_eq!(at(0.000123456, 7).as_deref(), Some("0.00012"));
        assert_eq!(at(1234567890.0, 7).as_deref(), Some("1.2E+09"));
        assert_eq!(at(1234567890.0, 3), None);
    }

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
    crate::funcs::text::text_format::is_calendar(code)
}

pub use crate::funcs::text::text_format::Shown;

/// What a number shows in a cell with an Excel-style custom format: its text and the colour that the format asks for.
pub fn shown_custom(v: f64, code: &str) -> Shown {
    match nonfinite(v) {
        Some(text) => Shown { text, color: None },
        None if code.trim().is_empty() => Shown { text: fmt(v), color: None },
        None => crate::funcs::text::text_format::cell_number(v, code),
    }
}

/// What text shows in a cell with an Excel-style custom format (the section with @, or the 4th one).
pub fn shown_custom_text(text: &str, code: &str) -> Shown {
    crate::funcs::text::text_format::cell_text(text, code)
}

/// Formats a number with an Excel-style custom format string: `;` sections (positive;negative;zero;text), quoted
/// literals, escapes, [colour]/[condition] sections (dropped), 0/#/? placeholders, grouping, decimals, %, currency
/// symbols and other literal characters, date/time tokens (yyyy yy mm m dd d hh h ss), fraction ??/?? and E+00.
pub fn fmt_custom(v: f64, code: &str) -> String {
    shown_custom(v, code).text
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
