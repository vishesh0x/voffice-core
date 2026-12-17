//! Bond and security functions (part of `fin.rs`): coupon dates, prices and yields, discounted securities, Treasury bills,
//! duration, accrued interest, odd first / last periods and the French depreciation functions AMORLINC / AMORDEGRC.
//!
//! The formulas are Excel's (its Analysis ToolPak), with the day counts of `date.rs`; they were checked against values that Excel
//! gave. Dates are whole days (a time is dropped); a frequency other than 1, 2 or 4, a basis outside 0-4 or a settlement on or after
//! maturity is #NUM!.

use super::super::base::{boolean, err, month_days};
use super::super::date::{
    add_months, basis_arg, coupon_count, coupon_dates, day_arg, diff360_us, is_leap, is_month_end, opt, ymd, Basis,
};
use crate::parser::{Parser, Val, R};

pub(super) fn call(name: &str, args: &[Val]) -> Option<R<f64>> {
    let (lo, hi) = match name {
        "COUPDAYBS" | "COUPDAYS" | "COUPDAYSNC" | "COUPNCD" | "COUPNUM" | "COUPPCD" => (3, 4),
        "ACCRINT" => (6, 8),
        "ACCRINTM" => (3, 5),
        "PRICE" | "YIELD" => (6, 7),
        "PRICEDISC" | "YIELDDISC" | "DISC" | "INTRATE" | "RECEIVED" => (4, 5),
        "PRICEMAT" | "YIELDMAT" => (5, 6),
        "TBILLEQ" | "TBILLPRICE" | "TBILLYIELD" => (3, 3),
        "DURATION" | "MDURATION" => (5, 6),
        "ODDFPRICE" | "ODDFYIELD" => (8, 9),
        "ODDLPRICE" | "ODDLYIELD" => (7, 8),
        "AMORDEGRC" | "AMORLINC" => (6, 7),
        _ => return None,
    };
    if args.len() < lo || args.len() > hi {
        return Some(err("#ERR!"));
    }
    Some(eval(name, args))
}

fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(&args[k])
}

fn day(args: &[Val], k: usize) -> R<i64> {
    day_arg(&args[k])
}

/// The frequency argument: 1, 2 or 4 coupons a year (cut to a whole number).
fn freq(args: &[Val], k: usize) -> R<i64> {
    match Parser::num(&args[k])?.trunc() {
        f @ (1.0 | 2.0 | 4.0) => Ok(f as i64),
        _ => err("#NUM!"),
    }
}

fn basis(args: &[Val], k: usize) -> R<Basis> {
    basis_arg(opt(args, k))
}

/// #NUM! unless `ok`.
fn need(ok: bool) -> R<()> {
    if ok {
        Ok(())
    } else {
        err("#NUM!")
    }
}

fn eval(name: &str, args: &[Val]) -> R<f64> {
    Ok(match name {
        "COUPDAYBS" | "COUPDAYS" | "COUPDAYSNC" | "COUPNCD" | "COUPNUM" | "COUPPCD" => {
            let (s, m, f, b) = (day(args, 0)?, day(args, 1)?, freq(args, 2)?, basis(args, 3)?);
            need(s < m)?;
            match name {
                "COUPDAYBS" => b.coup_days_bs(s, m, f),
                "COUPDAYS" => b.coup_days(s, m, f),
                "COUPDAYSNC" => b.coup_days_nc(s, m, f),
                "COUPNCD" => coupon_dates(s, m, f).1 as f64,
                "COUPPCD" => coupon_dates(s, m, f).0 as f64,
                _ => coupon_count(s, m, f) as f64,
            }
        }
        "ACCRINT" => {
            let (issue, first, s) = (day(args, 0)?, day(args, 1)?, day(args, 2)?);
            let (rate, par, f, b) = (num(args, 3)?, num(args, 4)?, freq(args, 5)?, basis(args, 6)?);
            let from_issue = match opt(args, 7) {
                Some(v) => boolean(v)?,
                None => true,
            };
            need(rate > 0.0 && par > 0.0 && issue < s)?;
            accrint(issue, first, s, rate, par, f, b, from_issue)
        }
        "ACCRINTM" => {
            let (issue, s, rate) = (day(args, 0)?, day(args, 1)?, num(args, 2)?);
            let par = match opt(args, 3) {
                Some(v) => Parser::num(v)?,
                None => 1000.0,
            };
            let b = basis(args, 4)?;
            need(rate > 0.0 && par > 0.0 && issue < s)?;
            par * rate * b.days(issue, s) / b.year_len(issue, s)
        }
        "PRICE" => {
            let (s, m, rate, yld, red) = (day(args, 0)?, day(args, 1)?, num(args, 2)?, num(args, 3)?, num(args, 4)?);
            let (f, b) = (freq(args, 5)?, basis(args, 6)?);
            need(s < m && rate >= 0.0 && yld >= 0.0 && red > 0.0)?;
            price(&Coupons::new(s, m, f, b), rate, yld, red)
        }
        "YIELD" => {
            let (s, m, rate, pr, red) = (day(args, 0)?, day(args, 1)?, num(args, 2)?, num(args, 3)?, num(args, 4)?);
            let (f, b) = (freq(args, 5)?, basis(args, 6)?);
            need(s < m && rate >= 0.0 && pr > 0.0 && red > 0.0)?;
            let c = Coupons::new(s, m, f, b);
            if c.n <= 1.0 {
                let k = (red / 100.0 + rate / c.f) / (pr / 100.0 + c.a / c.e * rate / c.f) - 1.0;
                k * c.f * c.e / c.dsc
            } else {
                solve(0.05, &|y| price(&c, rate, y, red) - pr)?
            }
        }
        "PRICEDISC" | "YIELDDISC" | "DISC" | "INTRATE" | "RECEIVED" => {
            let (s, m, x, red, b) = (day(args, 0)?, day(args, 1)?, num(args, 2)?, num(args, 3)?, basis(args, 4)?);
            need(s < m && x > 0.0 && red > 0.0)?;
            // Days to maturity as a part of a year.
            let t = b.days(s, m) / b.year_len(s, m);
            match name {
                "PRICEDISC" => red - x * red * t,
                "YIELDDISC" | "INTRATE" => (red - x) / x / t,
                "DISC" => (1.0 - x / red) / t,
                _ => {
                    need(red * t < 1.0)?;
                    x / (1.0 - red * t)
                }
            }
        }
        "PRICEMAT" | "YIELDMAT" => {
            let (s, m, issue, rate, x) = (day(args, 0)?, day(args, 1)?, day(args, 2)?, num(args, 3)?, num(args, 4)?);
            let b = basis(args, 5)?;
            need(issue < s && s < m && rate >= 0.0 && if name == "PRICEMAT" { x >= 0.0 } else { x > 0.0 })?;
            let year = b.year_len(issue, s);
            let dim = b.days(issue, m) / year;
            let a = b.days(issue, s) / year;
            let dsm = dim - a;
            if name == "PRICEMAT" {
                (100.0 + dim * rate * 100.0) / (1.0 + dsm * x) - a * rate * 100.0
            } else {
                (dim * rate + 1.0 - x / 100.0 - a * rate) / (x / 100.0 + a * rate) / dsm
            }
        }
        "TBILLEQ" | "TBILLPRICE" | "TBILLYIELD" => {
            let (s, m, x) = (day(args, 0)?, day(args, 1)?, num(args, 2)?);
            // At most a year (February 29 plus a year is February 28).
            need(s < m && m <= add_months(s, 12, false) && x > 0.0)?;
            let dsm = (m - s) as f64;
            match name {
                "TBILLPRICE" => {
                    let p = 100.0 * (1.0 - x * dsm / 360.0);
                    need(p > 0.0)?;
                    p
                }
                "TBILLYIELD" => (100.0 - x) / x * 360.0 / dsm,
                _ if dsm > 182.0 => {
                    let p = (100.0 - x * 100.0 * dsm / 360.0) / 100.0;
                    let t = dsm / if dsm == 366.0 { 366.0 } else { 365.0 };
                    let disc = t * t - (2.0 * t - 1.0) * (1.0 - 1.0 / p);
                    need(disc >= 0.0 && 2.0 * t - 1.0 != 0.0)?;
                    2.0 * (disc.sqrt() - t) / (2.0 * t - 1.0)
                }
                _ => 365.0 * x / (360.0 - x * dsm),
            }
        }
        "DURATION" | "MDURATION" => {
            let (s, m, cpn, yld) = (day(args, 0)?, day(args, 1)?, num(args, 2)?, num(args, 3)?);
            let (f, b) = (freq(args, 4)?, basis(args, 5)?);
            need(s < m && cpn >= 0.0 && yld >= 0.0)?;
            let d = duration(&Coupons::new(s, m, f, b), cpn, yld)?;
            if name == "MDURATION" {
                d / (1.0 + yld / f as f64)
            } else {
                d
            }
        }
        "ODDFPRICE" | "ODDFYIELD" => {
            let (s, m, issue, first) = (day(args, 0)?, day(args, 1)?, day(args, 2)?, day(args, 3)?);
            let (rate, x, red, f, b) = (num(args, 4)?, num(args, 5)?, num(args, 6)?, freq(args, 7)?, basis(args, 8)?);
            need(issue < s && s < first && first < m && rate >= 0.0 && x >= 0.0 && red >= 0.0)?;
            if name == "ODDFPRICE" {
                // The first coupon must fall on the maturity's coupon schedule.
                let eom = is_month_end(m);
                let step = 12 / f;
                need(pcd_ncd(add_months(m, -step, eom), first, -step, eom).0 == first)?;
                odd_first_price(s, m, issue, first, rate, x, red, f, b)
            } else {
                let years = b.days(s, m);
                let px = x - 100.0;
                let guess = (rate * years * 100.0 - px) / (px / 4.0 + years * px / 2.0 + years * 100.0);
                solve(guess, &|y| odd_first_price(s, m, issue, first, rate, y, red, f, b) - x)?
            }
        }
        "ODDLPRICE" | "ODDLYIELD" => {
            let (s, m, last) = (day(args, 0)?, day(args, 1)?, day(args, 2)?);
            let (rate, x, red, f, b) = (num(args, 3)?, num(args, 4)?, num(args, 5)?, freq(args, 6)?, basis(args, 7)?);
            need(last < s && s < m && rate >= 0.0 && x >= 0.0 && red >= 0.0)?;
            odd_last(s, m, last, rate, x, red, f, b, name == "ODDLPRICE")
        }
        "AMORDEGRC" | "AMORLINC" => {
            let (cost, bought, first) = (num(args, 0)?, day(args, 1)?, day(args, 2)?);
            let (salvage, period, rate, b) = (num(args, 3)?, num(args, 4)?, num(args, 5)?, basis(args, 6)?);
            need(cost >= 0.0 && salvage >= 0.0 && salvage < cost && period >= 0.0 && rate > 0.0 && bought < first && b.0 != 2)?;
            if name == "AMORLINC" {
                amorlinc(cost, bought, first, salvage, period, rate, b)
            } else {
                // A life of 0-3 or 4-5 years has no coefficient: #NUM!.
                let life = 1.0 / rate;
                need(!((0.0..=3.0).contains(&life) || (4.0..=5.0).contains(&life)))?;
                amordegrc(cost, bought, first, salvage, period, rate, b)
            }
        }
        _ => return err("#NAME?"),
    })
}

/// The coupon period facts of a bond at settlement: coupons left `n`, days from the period's start `a`, the period's length `e` and
/// the days left to the next coupon `dsc` (`e - a`, as Excel counts it for every basis).
struct Coupons {
    n: f64,
    a: f64,
    e: f64,
    dsc: f64,
    f: f64,
}

impl Coupons {
    fn new(s: i64, m: i64, f: i64, b: Basis) -> Coupons {
        let pcd = coupon_dates(s, m, f).0;
        let a = b.days(pcd, s);
        let e = b.coup_days(s, m, f);
        Coupons { n: coupon_count(s, m, f) as f64, a, e, dsc: e - a, f: f as f64 }
    }
}

/// PRICE: the price per 100 of face value at a yield.
fn price(c: &Coupons, rate: f64, yld: f64, red: f64) -> f64 {
    let coupon = 100.0 * rate / c.f;
    let accrued = coupon * c.a / c.e;
    let x = 1.0 + yld / c.f;
    let t = c.dsc / c.e;
    if c.n == 1.0 {
        return (red + coupon) / (1.0 + t * yld / c.f) - accrued;
    }
    let mut sum = red / x.powf(c.n - 1.0 + t);
    for k in 1..=c.n as i64 {
        sum += coupon / x.powf(k as f64 - 1.0 + t);
    }
    sum - accrued
}

/// DURATION: the Macaulay duration in years.
fn duration(c: &Coupons, cpn: f64, yld: f64) -> R<f64> {
    let x1 = c.dsc / c.e;
    let x2 = x1 + c.n - 1.0;
    let x3 = yld / c.f + 1.0;
    let x4 = x3.powf(x2);
    need(x4 != 0.0)?;
    let (mut weighted, mut total) = (x2 * 100.0 / x4, 100.0 / x4);
    for k in 1..=c.n as i64 {
        let x5 = k as f64 - 1.0 + x1;
        let x7 = 100.0 * cpn / c.f / x3.powf(x5);
        weighted += x7 * x5;
        total += x7;
    }
    need(total != 0.0)?;
    Ok(weighted / total / c.f)
}

/// A yield where `g` is 0, from `guess`: Newton's method with a numeric slope, then bisection (see `super::newton`).
fn solve(guess: f64, g: &dyn Fn(f64) -> f64) -> R<f64> {
    super::newton(guess, &|y| {
        let h = 1e-6 * y.abs().max(1e-3);
        (g(y), (g(y + h) - g(y - h)) / (2.0 * h))
    })
}

// ---- Coupon schedules stepped one period at a time ----

/// Steps from `start` by `months` (each step from the last date; a day past the month's end becomes its last day, and every date
/// is a month's end with `eom`) until the date is on or after `end` (forward) or on or before it (backward); calls `f(new,
/// previous)` at each step and adds what it returns to `acc`. Gives the date reached, the one before it and the sum.
fn walk(start: i64, end: i64, months: i64, eom: bool, mut f: impl FnMut(i64, i64) -> f64, mut acc: f64) -> (i64, i64, f64) {
    let (mut front, mut trailing) = (start, end);
    for _ in 0..100_000 {
        if (months > 0 && front >= end) || (months < 0 && front <= end) {
            break;
        }
        trailing = front;
        front = add_months(front, months, eom);
        acc += f(front, trailing);
    }
    (front, trailing, acc)
}

fn pcd_ncd(start: i64, end: i64, months: i64, eom: bool) -> (i64, i64) {
    let (a, b, _) = walk(start, end, months, eom, |_, _| 0.0, 0.0);
    (a, b)
}

/// Days from `s` to `e` as the basis counts them, never below 0.
fn days_pos(b: Basis, s: i64, e: i64) -> f64 {
    b.days(s, e).max(0.0)
}

/// ACCRINT: the interest accrued from issue (or, with `from_issue` false and settlement past the first coupon, from the last
/// coupon) to settlement.
#[allow(clippy::too_many_arguments)]
fn accrint(issue: i64, first: i64, s: i64, rate: f64, par: f64, f: i64, b: Basis, from_issue: bool) -> f64 {
    let months = 12 / f;
    let ff = f as f64;
    let eom = is_month_end(first);
    let pcd = if s > first && from_issue { pcd_ncd(first, s, months, eom).0 } else { add_months(first, -months, eom) };
    let days = b.days(issue.max(pcd), s);
    let coup_days = b.coup_days(pcd, first, f);
    let term = |pcd: i64, ncd: i64| -> f64 {
        if issue <= pcd {
            return if from_issue { 1.0 } else { 0.0 };
        }
        let (days, len) = match b.0 {
            0 => (diff360_us(issue, ncd, false) as f64, diff360_us(pcd, ncd, true) as f64),
            2 => (b.days(issue, ncd), diff360_us(pcd, ncd, false) as f64),
            3 => (b.days(issue, ncd), 365.0 / ff),
            _ => (b.days(issue, ncd), b.days(pcd, ncd)),
        };
        days / len
    };
    let (_, _, a) = walk(pcd, issue, -months, eom, term, days / coup_days);
    par * rate / ff * a
}

/// ODDFPRICE: the price of a bond whose first coupon period is short or long.
#[allow(clippy::too_many_arguments)]
fn odd_first_price(s: i64, m: i64, issue: i64, first: i64, rate: f64, yld: f64, red: f64, f: i64, b: Basis) -> f64 {
    let months = 12 / f;
    let ff = f as f64;
    let e = b.coup_days(s, first, f);
    let dfc = days_pos(b, issue, first);
    let x = yld / ff + 1.0;
    let coupon = 100.0 * rate / ff;
    if dfc < e {
        let n = coupon_count(s, m, f) as f64;
        let dsc = days_pos(b, s, first);
        let a = days_pos(b, issue, s);
        let y = dsc / e;
        let mut sum = red / x.powf(n - 1.0 + y) + coupon * dfc / e / x.powf(y);
        for k in 2..=n as i64 {
            sum += coupon / x.powf(k as f64 - 1.0 + y);
        }
        return sum - a / e * coupon;
    }
    // A long first period: count it in quasi-coupon periods, from the first coupon back to the issue.
    let nc = coupon_count(issue, first, f);
    let (mut late, mut dcnl, mut anl) = (first, 0.0, 0.0);
    for index in (1..=nc).rev() {
        let early = add_months(late, -months, false);
        let nl = if b.0 == 1 { days_pos(b, early, late) } else { e };
        let dci = if index > 1 { nl } else { days_pos(b, issue, late) };
        let a = days_pos(b, issue.max(early), s.min(late));
        late = early;
        dcnl += dci / nl;
        anl += a / nl;
    }
    let (pcd, ncd) = coupon_dates(s, first, f);
    let dsc = if b.0 == 2 || b.0 == 3 { days_pos(b, s, ncd) } else { e - b.days(pcd, s) };
    let nq = quasi_coupons(first, s, months);
    let n = coupon_count(first, m, f) as f64;
    let y = dsc / e;
    let mut sum = red / x.powf(y + nq + n) + coupon * dcnl / x.powf(nq + y);
    for k in 1..=n as i64 {
        sum += coupon / x.powf(k as f64 + nq + y);
    }
    sum - coupon * anl
}

/// The whole quasi-coupon periods from settlement to the first coupon of a bond with a long first period.
fn quasi_coupons(first: i64, s: i64, months: i64) -> f64 {
    let (fy, fm, fd) = ymd(first);
    let mut eom = is_month_end(first);
    if !eom && fm != 2 && fd > 28 && fd < month_days(fy, fm) {
        eom = is_month_end(s);
    }
    let start = add_months(s, 0, eom);
    let coupons = if s < start { 1.0 } else { 0.0 };
    walk(add_months(start, months, eom), first, months, eom, |_, _| 1.0, coupons).2
}

/// ODDLPRICE (`price`) or ODDLYIELD: a bond whose last coupon period is short or long.
#[allow(clippy::too_many_arguments)]
fn odd_last(s: i64, m: i64, last: i64, rate: f64, x: f64, red: f64, f: i64, b: Basis, price: bool) -> f64 {
    let ff = f as f64;
    let months = 12 / f;
    // 30/360 counts the quasi-coupon periods with both dates moved.
    let span = |a: i64, c: i64| -> f64 {
        if b.0 == 0 {
            (diff360_us(a, c, true) as f64).max(0.0)
        } else {
            days_pos(b, a, c)
        }
    };
    let nc = coupon_count(last, m, f);
    let (mut early, mut dcnl, mut anl, mut dscnl) = (last, 0.0, 0.0, 0.0);
    for index in 1..=nc {
        let late = add_months(early, months, false);
        let nl = span(early, late);
        let dci = if index < nc { nl } else { span(early, m) };
        let a = if late < s {
            dci
        } else if early < s {
            days_pos(b, early, s)
        } else {
            0.0
        };
        let dsc = days_pos(b, s.max(early), m.min(late));
        early = late;
        dcnl += dci / nl;
        anl += a / nl;
        dscnl += dsc / nl;
    }
    let coupon = 100.0 * rate / ff;
    let top = dcnl * coupon + red;
    if price {
        top / (dscnl * x / ff + 1.0) - anl * coupon
    } else {
        let p = anl * coupon + x;
        (top - p) / p * ff / dscnl
    }
}

// ---- French depreciation (AMORLINC, AMORDEGRC) ----

/// The days in the purchase year for the depreciation functions.
fn depr_year(d: i64, b: Basis) -> f64 {
    match b.0 {
        1 if is_leap(ymd(d).0) => 366.0,
        1 => 365.0,
        _ => b.year_len(d, d),
    }
}

/// The first period's depreciation at `rate`, and the asset's life in periods (one more when the first period is partial).
fn first_depr(cost: f64, bought: i64, first: i64, salvage: f64, rate: f64, life: f64, b: Basis) -> (f64, f64) {
    // Actual day counts treat February 28 / 29 of a leap year as February 28.
    let fix = |d: i64| {
        let (y, m, dd) = ymd(d);
        if (b.0 == 1 || b.0 == 3) && is_leap(y) && m == 2 && dd >= 28 {
            d - (dd - 28)
        } else {
            d
        }
    };
    let part = b.days(fix(bought), fix(first)) / depr_year(bought, b) * rate * cost;
    let (depr, life) = if part == 0.0 { (cost * rate, life) } else { (part, life + 1.0) };
    (depr.min(cost - salvage), life)
}

fn amorlinc(cost: f64, bought: i64, first: i64, salvage: f64, period: f64, rate: f64, b: Basis) -> f64 {
    let life = (1.0 / rate).ceil();
    if cost == salvage || period > life {
        return 0.0;
    }
    let first_d = first_depr(cost, bought, first, salvage, rate, life, b).0;
    if period == 0.0 {
        return first_d;
    }
    let (mut depr, mut avail) = (rate * cost, cost - salvage - first_d);
    let mut k = 1.0;
    while k <= period {
        depr = depr.min(avail);
        avail = (avail - depr).max(0.0);
        k += 1.0;
    }
    depr
}

/// Rounds half away from zero to a whole number, after a first rounding to 13 decimals (as Excel).
fn round_excel(x: f64) -> f64 {
    ((x * 1e13).round() / 1e13).round()
}

fn amordegrc(cost: f64, bought: i64, first: i64, salvage: f64, period: f64, rate: f64, b: Basis) -> f64 {
    let life = (1.0 / rate).ceil();
    if cost == salvage || period > life {
        return 0.0;
    }
    let coeff = match life {
        l if (3.0..=4.0).contains(&l) => 1.5,
        l if (5.0..=6.0).contains(&l) => 2.0,
        l if l > 6.0 => 2.5,
        _ => 1.0,
    };
    let mut r = rate * coeff;
    let (first_d, life) = first_depr(cost, bought, first, salvage, r, life, b);
    let first_d = round_excel(first_d);
    if period == 0.0 {
        return first_d;
    }
    let (mut depr, mut remain) = (0.0, cost - first_d);
    let mut k = 1.0;
    while k <= period {
        k += 1.0;
        // Two periods before the end the rest is split in two halves.
        let two_left = (life - k - 2.0).abs() < 1e-4;
        let d = if two_left { remain * 0.5 } else { r * remain };
        if two_left {
            r = 1.0;
        }
        depr = if remain < salvage { (remain - salvage).max(0.0) } else { d };
        remain -= depr;
    }
    round_excel(depr)
}
