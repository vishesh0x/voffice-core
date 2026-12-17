//! Date and time functions, and the day count rules (bases 0-4) that YEARFRAC and the bond functions in `fin.rs` share.
//!
//! Day numbers are spreadsheet serials (day 0 is 1899-12-30, as in base.rs). Where Excel and LibreOffice differ, these follow Excel.

use super::base::{boolean, civil, date_value, days_from_civil, epoch, err, int_arg, month_days, today_serial};
use super::Ctx;
use crate::parser::{Parser, Val, R};

/// The functions of this group that work on single values (see `super::elementwise`).
pub(crate) const ELEMENTWISE: &[&str] = &[
    "TIME",
    "TIMEVALUE",
    "HOUR",
    "MINUTE",
    "SECOND",
    "EDATE",
    "DAYS",
    "DAYS360",
    "YEARFRAC",
    "DATEDIF",
    "WEEKNUM",
    "ISOWEEKNUM",
    "EPOCHTODATE",
];

/// Autocomplete help: name, signature, one line.
#[allow(dead_code)] // read by the formula autocomplete
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("TIME", "TIME(hour, minute, second)", "A time of day as a fraction of a day."),
    ("TIMEVALUE", "TIMEVALUE(time_text)", "A time written as text as a fraction of a day."),
    ("HOUR", "HOUR(serial)", "The hour (0-23) of a time."),
    ("MINUTE", "MINUTE(serial)", "The minute (0-59) of a time."),
    ("SECOND", "SECOND(serial)", "The second (0-59) of a time."),
    ("EDATE", "EDATE(start_date, months)", "The same day a number of months before or after a date."),
    ("DAYS", "DAYS(end_date, start_date)", "The number of days between two dates."),
    ("DAYS360", "DAYS360(start_date, end_date, [european])", "Days between two dates on a 360-day year."),
    ("YEARFRAC", "YEARFRAC(start_date, end_date, [basis])", "The fraction of a year between two dates."),
    ("DATEDIF", "DATEDIF(start_date, end_date, unit)", "Whole years, months or days between two dates."),
    ("WEEKNUM", "WEEKNUM(date, [return_type])", "The week number of a date in its year."),
    ("ISOWEEKNUM", "ISOWEEKNUM(date)", "The ISO 8601 week number of a date."),
    ("NETWORKDAYS", "NETWORKDAYS(start_date, end_date, [holidays])", "Working days between two dates, both included."),
    ("NETWORKDAYS.INTL", "NETWORKDAYS.INTL(start_date, end_date, [weekend], [holidays])", "Working days with a chosen weekend."),
    ("WORKDAY", "WORKDAY(start_date, days, [holidays])", "The date a number of working days from a date."),
    ("WORKDAY.INTL", "WORKDAY.INTL(start_date, days, [weekend], [holidays])", "The date some working days away, chosen weekend."),
    ("EPOCHTODATE", "EPOCHTODATE(timestamp, [unit])", "A Unix time stamp as a date and time."),
];

/// The last day number a date can have (9999-12-31).
pub(crate) const MAX_DAY: f64 = 2_958_465.0;

/// The standard weekend, Saturday and Sunday (Monday is index 0).
const SAT_SUN: [bool; 7] = [false, false, false, false, false, true, true];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let _ = cx;
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    let (lo, hi) = match name {
        "TIME" => (3, 3),
        "TIMEVALUE" | "HOUR" | "MINUTE" | "SECOND" | "ISOWEEKNUM" => (1, 1),
        "EDATE" | "DAYS" => (2, 2),
        "DAYS360" | "YEARFRAC" | "NETWORKDAYS" | "WORKDAY" => (2, 3),
        "NETWORKDAYS.INTL" | "WORKDAY.INTL" => (2, 4),
        "DATEDIF" => (3, 3),
        "WEEKNUM" | "EPOCHTODATE" => (1, 2),
        _ => return None,
    };
    if args.len() < lo || args.len() > hi {
        return Some(err("#ERR!"));
    }
    Some(eval(name, args).map(Val::Num))
}

fn eval(name: &str, args: &[Val]) -> R<f64> {
    Ok(match name {
        "TIME" => time(args)?,
        "TIMEVALUE" => match &args[0] {
            Val::Text(t) => match datetime_text(t) {
                Some(v) => v - v.floor(),
                None => return err("#VALUE!"),
            },
            Val::Err(e) => return Err(e.clone()),
            _ => return err("#VALUE!"),
        },
        "HOUR" | "MINUTE" | "SECOND" => {
            let v = date_num(&args[0])?;
            if !(0.0..MAX_DAY + 1.0).contains(&v) {
                return err("#NUM!");
            }
            // Rounded to the nearest second first, as Excel: 0.99999999 is 0:00:00.
            let s = ((v - v.floor()) * 86400.0).round() as i64 % 86400;
            (match name {
                "HOUR" => s / 3600,
                "MINUTE" => s / 60 % 60,
                _ => s % 60,
            }) as f64
        }
        "EDATE" => {
            let d = day_arg(&args[0])?;
            let m = Parser::num(&args[1])?.trunc();
            if m.abs() > 120_000.0 {
                return err("#NUM!");
            }
            checked(add_months(d, m as i64, false) as f64)?
        }
        "DAYS" => (day_arg(&args[0])? - day_arg(&args[1])?) as f64,
        "DAYS360" => {
            let (s, e) = (day_arg(&args[0])?, day_arg(&args[1])?);
            let eu = match opt(args, 2) {
                Some(v) => boolean(v)?,
                None => false,
            };
            days360(s, e, eu) as f64
        }
        "YEARFRAC" => {
            let (s, e) = (day_arg(&args[0])?, day_arg(&args[1])?);
            year_frac(s, e, basis_arg(opt(args, 2))?)
        }
        "DATEDIF" => {
            let (s, e) = (day_arg(&args[0])?, day_arg(&args[1])?);
            datedif(s, e, &Parser::text(&args[2])?.to_ascii_uppercase())? as f64
        }
        "WEEKNUM" => {
            let d = day_arg(&args[0])?;
            let t = match opt(args, 1) {
                Some(v) => int_arg(v)?,
                None => 1,
            };
            weeknum(d, t)? as f64
        }
        "ISOWEEKNUM" => iso_week(day_arg(&args[0])?) as f64,
        "NETWORKDAYS" | "NETWORKDAYS.INTL" => {
            let intl = name == "NETWORKDAYS.INTL";
            let (s, e) = (day_arg(&args[0])?, day_arg(&args[1])?);
            let week = if intl { weekend(opt(args, 2), false)? } else { SAT_SUN };
            let hol = holidays(args.get(if intl { 3 } else { 2 }), &week)?;
            if s <= e {
                workdays(s, e, &week, &hol) as f64
            } else {
                -(workdays(e, s, &week, &hol) as f64)
            }
        }
        "WORKDAY" | "WORKDAY.INTL" => {
            let intl = name == "WORKDAY.INTL";
            let s = day_arg(&args[0])?;
            let k = Parser::num(&args[1])?.trunc();
            let week = if intl { weekend(opt(args, 2), true)? } else { SAT_SUN };
            let hol = holidays(args.get(if intl { 3 } else { 2 }), &week)?;
            if k.abs() > MAX_DAY {
                return err("#NUM!");
            }
            checked(workday(s, k as i64, &week, &hol) as f64)?
        }
        "EPOCHTODATE" => {
            let t = Parser::num(&args[0])?;
            let unit = match opt(args, 1) {
                Some(v) => Parser::num(v)?.trunc(),
                None => 1.0,
            };
            let per_day = match unit as i64 {
                1 => 86_400.0,
                2 => 86_400_000.0,
                3 => 86_400_000_000.0,
                _ => return err("#NUM!"),
            };
            // Google Sheets: a negative time stamp is an error, and the stamp counts whole units.
            if t < 0.0 {
                return err("#NUM!");
            }
            checked(t.trunc() / per_day + 25_569.0)?
        }
        _ => return err("#NAME?"),
    })
}

/// The optional argument `k`: None when it is missing or empty.
pub(crate) fn opt(args: &[Val], k: usize) -> Option<&Val> {
    match args.get(k) {
        None | Some(Val::Blank) => None,
        Some(v) => Some(v),
    }
}

/// A date or time argument as a number: numbers as they are, text as a date and / or time written as text ("2011-1-15",
/// "3:30 PM"), as Excel reads date arguments.
pub(crate) fn date_num(v: &Val) -> R<f64> {
    match v {
        Val::Text(t) => match Parser::num(v) {
            Ok(x) => Ok(x),
            Err(_) => datetime_text(t).ok_or_else(|| "#VALUE!".to_string()),
        },
        Val::Grid(g) if g.rows == 1 && g.cols == 1 => date_num(&g.get(0, 0)),
        other => Parser::num(other),
    }
}

/// A date argument as a whole day number up to 9999-12-31 (the time is dropped), else #NUM!.
pub(crate) fn day_arg(v: &Val) -> R<i64> {
    let d = date_num(v)?;
    if !(0.0..MAX_DAY + 1.0).contains(&d) {
        return err("#NUM!");
    }
    Ok(d.floor() as i64)
}

/// A day number result, or #NUM! when it is not a date.
fn checked(v: f64) -> R<f64> {
    if (0.0..MAX_DAY + 1.0).contains(&v) {
        Ok(v)
    } else {
        err("#NUM!")
    }
}

/// TIME: hours, minutes and seconds (each cut to a whole number) as a fraction of a day; past midnight wraps.
fn time(args: &[Val]) -> R<f64> {
    let mut total = 0.0;
    for (k, mul) in [(0, 3600.0), (1, 60.0), (2, 1.0)] {
        let x = Parser::num(&args[k])?.trunc();
        if x.abs() > 32767.0 {
            return err("#NUM!");
        }
        total += x * mul;
    }
    if total < 0.0 {
        return err("#NUM!");
    }
    Ok(total.rem_euclid(86400.0) / 86400.0)
}

/// A date and / or time written as text: "2011-01-15", "1/15/2011 14:30", "3:30:15 PM", "10:05". None when it is not one.
pub(crate) fn datetime_text(s: &str) -> Option<f64> {
    let toks: Vec<&str> = s.split_whitespace().collect();
    let ampm = |t: &str| matches!(t.to_ascii_uppercase().as_str(), "AM" | "PM" | "A" | "P");
    // The time starts at the first word with a ':' or at a number followed by AM / PM.
    let at = toks.iter().enumerate().position(|(i, t)| {
        t.contains(':')
            || (t.bytes().all(|c| c.is_ascii_digit()) && toks.get(i + 1).is_some_and(|n| ampm(n)))
            || (t.len() > 2 && t.as_bytes()[0].is_ascii_digit() && ampm(&t[t.len() - 2..]))
    });
    let (date_part, time_part) = match at {
        Some(i) => (toks[..i].join(" "), Some(toks[i..].join(" "))),
        None => (toks.join(" "), None),
    };
    let day = if date_part.is_empty() {
        0.0
    } else {
        let this_year = civil(today_serial() as i64 + epoch()).0;
        date_value(&date_part, this_year)? as f64
    };
    let frac = match time_part {
        Some(t) => time_text(&t)?,
        None => 0.0,
    };
    Some(day + frac)
}

/// "14:30", "2:30:15.5 PM", "3 PM" as a fraction of a day.
fn time_text(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    let mut body = up.trim();
    let mut half: Option<bool> = None;
    for (suffix, pm) in [("AM", false), ("PM", true), ("A", false), ("P", true)] {
        if let Some(b) = body.strip_suffix(suffix) {
            body = b.trim_end();
            half = Some(pm);
            break;
        }
    }
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty()) || (parts.len() == 1 && half.is_none()) {
        return None;
    }
    let whole = |p: &str| -> Option<f64> {
        if p.bytes().all(|c| c.is_ascii_digit()) {
            p.parse().ok()
        } else {
            None
        }
    };
    let mut h = whole(parts[0])?;
    let m = if parts.len() > 1 { whole(parts[1])? } else { 0.0 };
    let sec = match parts.get(2) {
        Some(p) if p.bytes().all(|c| c.is_ascii_digit() || c == b'.') => p.parse::<f64>().ok()?,
        Some(_) => return None,
        None => 0.0,
    };
    if m >= 60.0 || sec >= 60.0 {
        return None;
    }
    match half {
        Some(pm) => {
            if h > 12.0 {
                return None;
            }
            h = h % 12.0 + if pm { 12.0 } else { 0.0 };
        }
        None if h >= 10000.0 => return None,
        None => {}
    }
    Some((h * 3600.0 + m * 60.0 + sec) / 86400.0)
}

// ---- Calendar helpers ----

/// (year, month, day) of a day number.
pub(crate) fn ymd(d: i64) -> (i64, i64, i64) {
    civil(d + epoch())
}

/// The day number of a date; the day may run past the month's end (January 32 is February 1).
pub(crate) fn serial(y: i64, m: i64, d: i64) -> i64 {
    days_from_civil(y, m, 1) + d - 1 - epoch()
}

pub(crate) fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub(crate) fn is_month_end(d: i64) -> bool {
    let (y, m, dd) = ymd(d);
    dd == month_days(y, m)
}

/// Moves a date by `n` months; a day past the new month's end becomes its last day (as Excel EDATE). With `eom` the result is
/// always the month's last day.
pub(crate) fn add_months(d: i64, n: i64, eom: bool) -> i64 {
    let (y, m, dd) = ymd(d);
    let t = y * 12 + m - 1 + n;
    let (ny, nm) = (t.div_euclid(12), t.rem_euclid(12) + 1);
    let last = month_days(ny, nm);
    serial(ny, nm, if eom { last } else { dd.min(last) })
}

/// Monday 0 ... Sunday 6.
pub(crate) fn weekday_mon0(d: i64) -> usize {
    (d + epoch() + 3).rem_euclid(7) as usize
}

// ---- DAYS360, YEARFRAC and the day count bases ----

/// DAYS360. US method (Excel): a start on the 31st or on the last day of February counts as the 30th; an end on the 31st counts
/// as the 30th only when the start is then the 30th (else it runs to the 1st of the next month); no swap when start > end.
/// European method: the 31st counts as the 30th on both sides.
pub(crate) fn days360(s: i64, e: i64, european: bool) -> i64 {
    let (y1, m1, mut d1) = ymd(s);
    let (y2, m2, mut d2) = ymd(e);
    if d1 == 31 || (!european && m1 == 2 && d1 == month_days(y1, 2)) {
        d1 = 30;
    }
    if d2 == 31 && (european || d1 == 30) {
        d2 = 30;
    }
    (y2 - y1) * 360 + (m2 - m1) * 30 + d2 - d1
}

fn last_of_feb(y: i64, m: i64, d: i64) -> bool {
    m == 2 && d == month_days(y, 2)
}

/// The 30/360 US (NASD) day count of YEARFRAC and the bond functions: `both` also moves the end date (for the length of a
/// coupon period), else only a start at the month's end moves it.
pub(crate) fn diff360_us(s: i64, e: i64, both: bool) -> i64 {
    let (y1, m1, mut d1) = ymd(s);
    let (y2, m2, mut d2) = ymd(e);
    let feb_end1 = last_of_feb(y1, m1, d1);
    if last_of_feb(y2, m2, d2) && (feb_end1 || both) {
        d2 = 30;
    }
    if d2 == 31 && (d1 >= 30 || both) {
        d2 = 30;
    }
    if d1 == 31 || feb_end1 {
        d1 = 30;
    }
    (y2 - y1) * 360 + (m2 - m1) * 30 + d2 - d1
}

/// 30E/360: the 31st counts as the 30th.
pub(crate) fn diff360_eu(s: i64, e: i64) -> i64 {
    let (y1, m1, d1) = ymd(s);
    let (y2, m2, d2) = ymd(e);
    (y2 - y1) * 360 + (m2 - m1) * 30 + d2.min(30) - d1.min(30)
}

/// A day count basis: 0 US 30/360, 1 actual/actual, 2 actual/360, 3 actual/365, 4 European 30/360.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Basis(pub(crate) u8);

/// The basis argument (missing is 0); outside 0-4 is #NUM!.
pub(crate) fn basis_arg(v: Option<&Val>) -> R<Basis> {
    let b = match v {
        Some(v) => Parser::num(v)?.trunc(),
        None => 0.0,
    };
    if !(0.0..=4.0).contains(&b) {
        return err("#NUM!");
    }
    Ok(Basis(b as u8))
}

impl Basis {
    /// Days from `s` to `e` as the basis counts them (actual days for bases 1-3).
    pub(crate) fn days(self, s: i64, e: i64) -> f64 {
        (match self.0 {
            0 => diff360_us(s, e, false),
            4 => diff360_eu(s, e),
            _ => e - s,
        }) as f64
    }

    /// The year length for the span `s`..`e`; Excel's actual/actual averages the years when they are more than a year apart, else
    /// takes 366 when a February 29 is near.
    pub(crate) fn year_len(self, s: i64, e: i64) -> f64 {
        match self.0 {
            1 => {
                let (y1, m1, d1) = ymd(s);
                let (y2, m2, d2) = ymd(e);
                let within = y1 == y2 || (y2 == y1 + 1 && (m1 > m2 || (m1 == m2 && d1 >= d2)));
                if !within {
                    return (serial(y2 + 1, 1, 1) - serial(y1, 1, 1)) as f64 / (y2 - y1 + 1) as f64;
                }
                let feb29_between = if y1 == y2 {
                    is_leap(y1) && m1 <= 2 && m2 > 2
                } else if is_leap(y1) {
                    m1 <= 2
                } else {
                    is_leap(y2) && m2 > 2
                };
                if (y1 == y2 && is_leap(y1)) || (m2 == 2 && d2 == 29) || feb29_between {
                    366.0
                } else {
                    365.0
                }
            }
            3 => 365.0,
            _ => 360.0,
        }
    }

    /// The length of the coupon period that holds `settle` (COUPDAYS).
    pub(crate) fn coup_days(self, settle: i64, mat: i64, freq: i64) -> f64 {
        match self.0 {
            1 => {
                let (p, n) = coupon_dates(settle, mat, freq);
                (n - p) as f64
            }
            3 => 365.0 / freq as f64,
            _ => 360.0 / freq as f64,
        }
    }

    /// Days from the previous coupon date to settlement (COUPDAYBS).
    pub(crate) fn coup_days_bs(self, settle: i64, mat: i64, freq: i64) -> f64 {
        let p = coupon_dates(settle, mat, freq).0;
        self.days(p, settle)
    }

    /// Days from settlement to the next coupon date (COUPDAYSNC).
    pub(crate) fn coup_days_nc(self, settle: i64, mat: i64, freq: i64) -> f64 {
        let (p, n) = coupon_dates(settle, mat, freq);
        match self.0 {
            0 => (diff360_us(p, n, true) - diff360_us(p, settle, false)) as f64,
            4 => diff360_eu(settle, n) as f64,
            _ => (n - settle) as f64,
        }
    }
}

/// The coupon dates around `settle` (previous <= settle < next). They step back from maturity by 12 / freq months, each counted
/// from maturity itself (a day lost in February comes back); a maturity at a month's end keeps coupons at months' ends.
pub(crate) fn coupon_dates(settle: i64, mat: i64, freq: i64) -> (i64, i64) {
    let step = 12 / freq;
    let eom = is_month_end(mat);
    let at = |k: i64| add_months(mat, -k * step, eom);
    let (sy, sm, _) = ymd(settle);
    let (my, mm, _) = ymd(mat);
    let mut k = (((my - sy) * 12 + mm - sm) / step).max(1);
    while at(k) > settle {
        k += 1;
    }
    while k > 1 && at(k - 1) <= settle {
        k -= 1;
    }
    (at(k), at(k - 1))
}

/// The number of coupons payable from settlement to maturity (COUPNUM).
pub(crate) fn coupon_count(settle: i64, mat: i64, freq: i64) -> i64 {
    let p = coupon_dates(settle, mat, freq).0;
    let (py, pm, _) = ymd(p);
    let (my, mm, _) = ymd(mat);
    ((my - py) * 12 + mm - pm) * freq / 12
}

/// YEARFRAC: the fraction of a year from `s` to `e` (either order).
pub(crate) fn year_frac(s: i64, e: i64, b: Basis) -> f64 {
    let (s, e) = if s <= e { (s, e) } else { (e, s) };
    if s == e {
        return 0.0;
    }
    b.days(s, e) / b.year_len(s, e)
}

// ---- DATEDIF, WEEKNUM ----

fn datedif(s: i64, e: i64, unit: &str) -> R<i64> {
    if s > e {
        return err("#NUM!");
    }
    let (y1, m1, d1) = ymd(s);
    let (y2, m2, d2) = ymd(e);
    let months = (y2 - y1) * 12 + m2 - m1 - i64::from(d2 < d1);
    Ok(match unit {
        "D" => e - s,
        "M" => months,
        "Y" => months / 12,
        "YM" => months % 12,
        // Excel puts the end's month and day in the start's year (or the next) and counts from the start: 1997-09-01 to
        // 2000-07-01 is 303. LibreOffice uses the end's year (304).
        "YD" => {
            let y = if (m2, d2) >= (m1, d1) { y1 } else { y1 + 1 };
            serial(y, m2, d2) - s
        }
        // Excel's MD: when the end's day is smaller, the start's day goes in the month before the end's month and rolls over when
        // that month is short, so 2011-01-31 to 2011-03-01 is -2, as in Excel.
        "MD" => {
            if d1 <= d2 {
                d2 - d1
            } else {
                let (py, pm) = if m2 == 1 { (y2 - 1, 12) } else { (y2, m2 - 1) };
                e - serial(py, pm, d1)
            }
        }
        _ => return err("#NUM!"),
    })
}

fn weeknum(d: i64, t: i64) -> R<i64> {
    let start = match t {
        1 | 17 => 6,
        2 | 11 => 0,
        12..=16 => (t - 11) as usize,
        21 => return Ok(iso_week(d)),
        _ => return err("#NUM!"),
    };
    let jan1 = serial(ymd(d).0, 1, 1);
    let offset = (weekday_mon0(jan1) + 7 - start) % 7;
    Ok((d - jan1 + offset as i64) / 7 + 1)
}

fn iso_week(d: i64) -> i64 {
    let thu = d + 3 - weekday_mon0(d) as i64;
    (thu - serial(ymd(thu).0, 1, 1)) / 7 + 1
}

// ---- Working days ----

/// The weekend argument of the .INTL functions: 1-7 (two days), 11-17 (one day) or seven 0 / 1 characters from Monday. A week
/// with no working day is an error for WORKDAY.INTL (`need_workday`); NETWORKDAYS.INTL then counts 0.
fn weekend(v: Option<&Val>, need_workday: bool) -> R<[bool; 7]> {
    let mut w = [false; 7];
    match v {
        None => return Ok(SAT_SUN),
        Some(Val::Text(t)) => {
            let b = t.as_bytes();
            if b.len() != 7 || !b.iter().all(|c| *c == b'0' || *c == b'1') || (need_workday && b.iter().all(|c| *c == b'1')) {
                return err("#VALUE!");
            }
            for (k, c) in b.iter().enumerate() {
                w[k] = *c == b'1';
            }
        }
        Some(v) => {
            let x = Parser::num(v)?;
            match x as i64 {
                _ if x != x.trunc() => return err("#NUM!"),
                k @ 1..=7 => {
                    w[((k + 4) % 7) as usize] = true;
                    w[((k + 5) % 7) as usize] = true;
                }
                k @ 11..=17 => w[((k - 5) % 7) as usize] = true,
                _ => return err("#NUM!"),
            }
        }
    }
    Ok(w)
}

/// The holiday dates that fall on working days, sorted, each once; empty cells are skipped.
fn holidays(v: Option<&Val>, week: &[bool; 7]) -> R<Vec<i64>> {
    let mut out = Vec::new();
    let mut add = |x: &Val| -> R<()> {
        let d = day_arg(x)?;
        if !week[weekday_mon0(d)] {
            out.push(d);
        }
        Ok(())
    };
    match v {
        None | Some(Val::Blank) => {}
        Some(Val::Grid(g)) => {
            for x in g.cells.iter().flatten() {
                add(x)?;
            }
        }
        Some(x) => add(x)?,
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Working days from `a` to `b` (a <= b), both included.
fn workdays(a: i64, b: i64, week: &[bool; 7], hol: &[i64]) -> i64 {
    if a > b {
        return 0;
    }
    let per_week = week.iter().filter(|x| !**x).count() as i64;
    if per_week == 0 {
        return 0;
    }
    let n = b - a + 1;
    let mut count = n / 7 * per_week;
    let first = weekday_mon0(a);
    for k in 0..(n % 7) as usize {
        if !week[(first + k) % 7] {
            count += 1;
        }
    }
    count - (hol.partition_point(|&h| h <= b) - hol.partition_point(|&h| h < a)) as i64
}

/// The day `k` working days after (k > 0) or before (k < 0) `s`; found by bisection on the count of working days.
fn workday(s: i64, k: i64, week: &[bool; 7], hol: &[i64]) -> i64 {
    if k == 0 {
        return s;
    }
    let per_week = week.iter().filter(|x| !**x).count() as i64;
    let reach = (k.abs() + hol.len() as i64) * 7 / per_week + 14;
    if k > 0 {
        let (mut lo, mut hi) = (s + 1, s + reach);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if workdays(s + 1, mid, week, hol) >= k {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        lo
    } else {
        let (mut lo, mut hi) = (s - reach, s - 1);
        while lo < hi {
            let mid = hi - (hi - lo) / 2;
            if workdays(mid, s - 1, week, hol) >= -k {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }
}
