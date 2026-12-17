//! Financial functions: time value of money, cash flows, depreciation and dollar fractions. The bond and security functions are in
//! `fin_bond.rs`. The formulas follow Excel's (its Analysis ToolPak for the newer ones); where LibreOffice differs, they follow Excel.

#[path = "fin_bond.rs"]
mod bond;

use super::base::err;
use super::date::opt;
use super::Ctx;
use crate::parser::{Parser, Val, R};

/// The functions of this group that work on single values (see `super::elementwise`).
pub(crate) const ELEMENTWISE: &[&str] = &[
    "PMT",
    "IPMT",
    "PPMT",
    "PV",
    "FV",
    "NPER",
    "RATE",
    "CUMIPMT",
    "CUMPRINC",
    "EFFECT",
    "NOMINAL",
    "SLN",
    "SYD",
    "DB",
    "DDB",
    "VDB",
    "RRI",
    "PDURATION",
    "ISPMT",
    "DOLLARDE",
    "DOLLARFR",
    "ACCRINT",
    "ACCRINTM",
    "PRICE",
    "PRICEDISC",
    "PRICEMAT",
    "YIELD",
    "YIELDDISC",
    "YIELDMAT",
    "DISC",
    "INTRATE",
    "RECEIVED",
    "TBILLEQ",
    "TBILLPRICE",
    "TBILLYIELD",
    "DURATION",
    "MDURATION",
    "COUPDAYBS",
    "COUPDAYS",
    "COUPDAYSNC",
    "COUPNCD",
    "COUPNUM",
    "COUPPCD",
    "ODDFPRICE",
    "ODDFYIELD",
    "ODDLPRICE",
    "ODDLYIELD",
    "AMORDEGRC",
    "AMORLINC",
];

/// Autocomplete help: name, signature, one line.
#[allow(dead_code)] // read by the formula autocomplete
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("PMT", "PMT(rate, nper, pv, [fv], [type])", "The payment per period of a loan or annuity."),
    ("IPMT", "IPMT(rate, per, nper, pv, [fv], [type])", "The interest part of one payment."),
    ("PPMT", "PPMT(rate, per, nper, pv, [fv], [type])", "The principal part of one payment."),
    ("PV", "PV(rate, nper, pmt, [fv], [type])", "The present value of a series of payments."),
    ("FV", "FV(rate, nper, pmt, [pv], [type])", "The future value of an investment."),
    ("NPER", "NPER(rate, pmt, pv, [fv], [type])", "The number of periods of an investment."),
    ("RATE", "RATE(nper, pmt, pv, [fv], [type], [guess])", "The interest rate per period of an annuity."),
    ("NPV", "NPV(rate, value1, [value2], ...)", "The net present value of periodic cash flows."),
    ("IRR", "IRR(values, [guess])", "The internal rate of return of periodic cash flows."),
    ("XNPV", "XNPV(rate, values, dates)", "The net present value of cash flows on given dates."),
    ("XIRR", "XIRR(values, dates, [guess])", "The internal rate of return of cash flows on given dates."),
    ("MIRR", "MIRR(values, finance_rate, reinvest_rate)", "The modified internal rate of return."),
    ("CUMIPMT", "CUMIPMT(rate, nper, pv, start_period, end_period, type)", "The interest paid between two periods."),
    ("CUMPRINC", "CUMPRINC(rate, nper, pv, start_period, end_period, type)", "The principal paid between two periods."),
    ("EFFECT", "EFFECT(nominal_rate, npery)", "The effective annual interest rate."),
    ("NOMINAL", "NOMINAL(effect_rate, npery)", "The nominal annual interest rate."),
    ("SLN", "SLN(cost, salvage, life)", "Straight-line depreciation for one period."),
    ("SYD", "SYD(cost, salvage, life, per)", "Sum-of-years' digits depreciation for a period."),
    ("DB", "DB(cost, salvage, life, period, [month])", "Fixed-declining balance depreciation for a period."),
    ("DDB", "DDB(cost, salvage, life, period, [factor])", "Double-declining balance depreciation for a period."),
    ("VDB", "VDB(cost, salvage, life, start, end, [factor], [no_switch])", "Declining balance depreciation over any span."),
    ("RRI", "RRI(nper, pv, fv)", "The equal rate of growth of an investment."),
    ("PDURATION", "PDURATION(rate, pv, fv)", "The periods an investment needs to reach a value."),
    ("ISPMT", "ISPMT(rate, per, nper, pv)", "The interest of a period of a loan with even principal payments."),
    ("DOLLARDE", "DOLLARDE(fractional_dollar, fraction)", "A price written as a fraction as a decimal number."),
    ("DOLLARFR", "DOLLARFR(decimal_dollar, fraction)", "A decimal price written as a fraction."),
    ("FVSCHEDULE", "FVSCHEDULE(principal, schedule)", "The future value after a series of interest rates."),
    ("ACCRINT", "ACCRINT(issue, first_interest, settlement, rate, par, frequency, [basis], [calc_method])", "Accrued interest."),
    ("ACCRINTM", "ACCRINTM(issue, settlement, rate, [par], [basis])", "Accrued interest of a security that pays at maturity."),
    ("PRICE", "PRICE(settlement, maturity, rate, yld, redemption, frequency, [basis])", "The price per 100 of a bond."),
    (
        "PRICEDISC",
        "PRICEDISC(settlement, maturity, discount, redemption, [basis])",
        "The price per 100 of a discounted security.",
    ),
    ("PRICEMAT", "PRICEMAT(settlement, maturity, issue, rate, yld, [basis])", "The price of a security that pays at maturity."),
    ("YIELD", "YIELD(settlement, maturity, rate, pr, redemption, frequency, [basis])", "The yield of a bond."),
    ("YIELDDISC", "YIELDDISC(settlement, maturity, pr, redemption, [basis])", "The annual yield of a discounted security."),
    ("YIELDMAT", "YIELDMAT(settlement, maturity, issue, rate, pr, [basis])", "The yield of a security that pays at maturity."),
    ("DISC", "DISC(settlement, maturity, pr, redemption, [basis])", "The discount rate of a security."),
    (
        "INTRATE",
        "INTRATE(settlement, maturity, investment, redemption, [basis])",
        "The interest rate of a fully invested security.",
    ),
    ("RECEIVED", "RECEIVED(settlement, maturity, investment, discount, [basis])", "The amount received at maturity."),
    ("TBILLEQ", "TBILLEQ(settlement, maturity, discount)", "The bond-equivalent yield of a Treasury bill."),
    ("TBILLPRICE", "TBILLPRICE(settlement, maturity, discount)", "The price per 100 of a Treasury bill."),
    ("TBILLYIELD", "TBILLYIELD(settlement, maturity, pr)", "The yield of a Treasury bill."),
    ("DURATION", "DURATION(settlement, maturity, coupon, yld, frequency, [basis])", "The Macaulay duration of a bond."),
    ("MDURATION", "MDURATION(settlement, maturity, coupon, yld, frequency, [basis])", "The modified duration of a bond."),
    ("COUPDAYBS", "COUPDAYBS(settlement, maturity, frequency, [basis])", "Days from the coupon period's start to settlement."),
    ("COUPDAYS", "COUPDAYS(settlement, maturity, frequency, [basis])", "Days in the coupon period that holds settlement."),
    ("COUPDAYSNC", "COUPDAYSNC(settlement, maturity, frequency, [basis])", "Days from settlement to the next coupon date."),
    ("COUPNCD", "COUPNCD(settlement, maturity, frequency, [basis])", "The next coupon date after settlement."),
    ("COUPNUM", "COUPNUM(settlement, maturity, frequency, [basis])", "The number of coupons left to maturity."),
    ("COUPPCD", "COUPPCD(settlement, maturity, frequency, [basis])", "The coupon date on or before settlement."),
    (
        "ODDFPRICE",
        "ODDFPRICE(settlement, maturity, issue, first_coupon, rate, yld, redemption, frequency, [basis])",
        "The price of a bond with an odd first period.",
    ),
    (
        "ODDFYIELD",
        "ODDFYIELD(settlement, maturity, issue, first_coupon, rate, pr, redemption, frequency, [basis])",
        "The yield of a bond with an odd first period.",
    ),
    (
        "ODDLPRICE",
        "ODDLPRICE(settlement, maturity, last_interest, rate, yld, redemption, frequency, [basis])",
        "The price of a bond with an odd last period.",
    ),
    (
        "ODDLYIELD",
        "ODDLYIELD(settlement, maturity, last_interest, rate, pr, redemption, frequency, [basis])",
        "The yield of a bond with an odd last period.",
    ),
    (
        "AMORDEGRC",
        "AMORDEGRC(cost, date_purchased, first_period, salvage, period, rate, [basis])",
        "French declining depreciation for a period.",
    ),
    (
        "AMORLINC",
        "AMORLINC(cost, date_purchased, first_period, salvage, period, rate, [basis])",
        "French straight-line depreciation for a period.",
    ),
];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let _ = cx;
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    let finite = |v: f64| if v.is_finite() { Ok(Val::Num(v)) } else { err("#NUM!") };
    if let Some(r) = bond::call(name, args) {
        return Some(r.and_then(finite));
    }
    let (lo, hi) = match name {
        "PMT" | "PV" | "FV" | "NPER" => (3, 5),
        "IPMT" | "PPMT" => (4, 6),
        "RATE" => (3, 6),
        "NPV" => (2, 255),
        "IRR" => (1, 2),
        "XNPV" => (3, 3),
        "XIRR" => (2, 3),
        "MIRR" | "SLN" | "RRI" | "PDURATION" => (3, 3),
        "CUMIPMT" | "CUMPRINC" => (6, 6),
        "EFFECT" | "NOMINAL" | "DOLLARDE" | "DOLLARFR" | "FVSCHEDULE" => (2, 2),
        "SYD" | "ISPMT" => (4, 4),
        "DB" | "DDB" => (4, 5),
        "VDB" => (5, 7),
        _ => return None,
    };
    if args.len() < lo || args.len() > hi {
        return Some(err("#ERR!"));
    }
    Some(eval(name, args).and_then(finite))
}

/// Argument `k` as a number.
fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(&args[k])
}

/// Optional argument `k` as a number, `d` when missing or empty.
fn num_or(args: &[Val], k: usize, d: f64) -> R<f64> {
    match opt(args, k) {
        Some(v) => Parser::num(v),
        None => Ok(d),
    }
}

/// The payment type argument: 0 at the end of each period, any other number at the start.
fn due(args: &[Val], k: usize) -> R<f64> {
    Ok(if num_or(args, k, 0.0)? != 0.0 { 1.0 } else { 0.0 })
}

fn eval(name: &str, args: &[Val]) -> R<f64> {
    Ok(match name {
        "PMT" => {
            let (r, n, pv, fv, t) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num_or(args, 3, 0.0)?, due(args, 4)?);
            if n == 0.0 {
                return err("#NUM!");
            }
            pmt(r, n, pv, fv, t)
        }
        "PV" => {
            let (r, n, p, fv, t) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num_or(args, 3, 0.0)?, due(args, 4)?);
            if r == -1.0 {
                return err("#NUM!");
            }
            if r == 0.0 {
                -(fv + p * n)
            } else {
                let q = (1.0 + r).powf(n);
                -(fv + p * (1.0 + r * t) * (q - 1.0) / r) / q
            }
        }
        "FV" => {
            let (r, n, p, pv, t) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num_or(args, 3, 0.0)?, due(args, 4)?);
            fv(r, n, p, pv, t)
        }
        "NPER" => {
            let (r, p, pv, fv, t) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num_or(args, 3, 0.0)?, due(args, 4)?);
            if r == 0.0 {
                if p == 0.0 {
                    return err("#NUM!");
                }
                -(pv + fv) / p
            } else {
                let a = p * (1.0 + r * t);
                let x = (a - fv * r) / (a + pv * r);
                if x <= 0.0 || r <= -1.0 {
                    return err("#NUM!");
                }
                x.ln() / (1.0 + r).ln()
            }
        }
        "IPMT" | "PPMT" => {
            let (r, per, n, pv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?);
            let (fv, t) = (num_or(args, 4, 0.0)?, due(args, 5)?);
            if per < 1.0 || per > n || n <= 0.0 {
                return err("#NUM!");
            }
            let i = ipmt(r, per, n, pv, fv, t);
            if name == "IPMT" {
                i
            } else {
                pmt(r, n, pv, fv, t) - i
            }
        }
        "RATE" => {
            let (n, p, pv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            let (fv, t, guess) = (num_or(args, 3, 0.0)?, due(args, 4)?, num_or(args, 5, 0.1)?);
            rate(n, p, pv, fv, t, guess)?
        }
        "NPV" => {
            let r = num(args, 0)?;
            if r == -1.0 {
                return err("#DIV/0!");
            }
            let mut sum = 0.0;
            let mut f = 1.0;
            for v in values(&args[1..])? {
                f /= 1.0 + r;
                sum += v * f;
            }
            sum
        }
        "IRR" => {
            let v = range_nums(&args[0])?;
            let guess = num_or(args, 1, 0.1)?;
            if !v.iter().any(|x| *x > 0.0) || !v.iter().any(|x| *x < 0.0) {
                return err("#NUM!");
            }
            let f = |r: f64| {
                let (mut s, mut d, mut q) = (0.0, 0.0, 1.0);
                for (k, x) in v.iter().enumerate() {
                    // x / (1+r)^k and its derivative -k x / (1+r)^(k+1).
                    s += x * q;
                    d -= k as f64 * x * q / (1.0 + r);
                    q /= 1.0 + r;
                }
                (s, d)
            };
            newton(guess, &f)?
        }
        "XNPV" | "XIRR" => {
            let (vals, dates, rate_or_guess) =
                if name == "XNPV" { (&args[1], &args[2], num(args, 0)?) } else { (&args[0], &args[1], num_or(args, 2, 0.1)?) };
            let (v, d) = dated_flows(vals, dates)?;
            let f = |r: f64| {
                let (mut s, mut der) = (0.0, 0.0);
                for (x, t) in v.iter().zip(&d) {
                    let q = (1.0 + r).powf(*t);
                    s += x / q;
                    der -= t * x / (q * (1.0 + r));
                }
                (s, der)
            };
            if name == "XNPV" {
                if rate_or_guess <= -1.0 {
                    return err("#NUM!");
                }
                f(rate_or_guess).0
            } else {
                if !v.iter().any(|x| *x > 0.0) || !v.iter().any(|x| *x < 0.0) {
                    return err("#NUM!");
                }
                newton(rate_or_guess, &f)?
            }
        }
        "MIRR" => {
            let v = range_nums(&args[0])?;
            let (fr, rr) = (num(args, 1)?, num(args, 2)?);
            let n = v.len() as f64;
            let (mut pos, mut neg) = (0.0, 0.0);
            for (k, x) in v.iter().enumerate() {
                if *x > 0.0 {
                    pos += x / (1.0 + rr).powi(k as i32);
                } else {
                    neg += x / (1.0 + fr).powi(k as i32);
                }
            }
            if pos == 0.0 || neg == 0.0 || n < 2.0 {
                return err("#DIV/0!");
            }
            (-pos * (1.0 + rr).powf(n - 1.0) / neg).powf(1.0 / (n - 1.0)) - 1.0
        }
        "CUMIPMT" | "CUMPRINC" => {
            let (r, n, pv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            let (s, e, t) = (num(args, 3)?, num(args, 4)?, num(args, 5)?);
            if r <= 0.0 || n <= 0.0 || pv <= 0.0 || s < 1.0 || e < s || e > n || (t != 0.0 && t != 1.0) {
                return err("#NUM!");
            }
            let mut sum = 0.0;
            let mut per = s.ceil();
            while per <= e.trunc() {
                let i = if per == 1.0 && t == 1.0 { 0.0 } else { ipmt(r, per, n, pv, 0.0, t) };
                sum += if name == "CUMIPMT" { i } else { pmt(r, n, pv, 0.0, t) - i };
                per += 1.0;
            }
            sum
        }
        "EFFECT" | "NOMINAL" => {
            let (x, p) = (num(args, 0)?, num(args, 1)?.trunc());
            if x <= 0.0 || p < 1.0 {
                return err("#NUM!");
            }
            if name == "EFFECT" {
                (1.0 + x / p).powf(p) - 1.0
            } else {
                ((1.0 + x).powf(1.0 / p) - 1.0) * p
            }
        }
        "SLN" => {
            let (c, s, l) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            if l == 0.0 {
                return err("#DIV/0!");
            }
            (c - s) / l
        }
        "SYD" => {
            let (c, s, l, p) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?);
            if l <= 0.0 || p <= 0.0 || p > l {
                return err("#NUM!");
            }
            (c - s) * (l - p + 1.0) * 2.0 / (l * (l + 1.0))
        }
        "DB" => {
            let (c, s, l, p) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?);
            let m = num_or(args, 4, 12.0)?.trunc();
            db(c, s, l, p, m)?
        }
        "DDB" => {
            let (c, s, l, p) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?);
            let f = num_or(args, 4, 2.0)?;
            if c < 0.0 || s < 0.0 || l <= 0.0 || f <= 0.0 || p <= 0.0 || p > l {
                return err("#NUM!");
            }
            if p < 1.0 {
                (c * f / l).min(c - s)
            } else if p >= 2.0 {
                total_depr(c, s, l, p, f, false) - total_depr(c, s, l, p - 1.0, f, false)
            } else {
                total_depr(c, s, l, p, f, false)
            }
        }
        "VDB" => {
            let (c, s, l, a, b) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?, num(args, 4)?);
            let f = num_or(args, 5, 2.0)?;
            let no_switch = match opt(args, 6) {
                Some(v) => super::base::boolean(v)?,
                None => false,
            };
            if c < 0.0 || s < 0.0 || l <= 0.0 || f <= 0.0 || a < 0.0 || a > b || b > l {
                return err("#NUM!");
            }
            total_depr(c, s, l, b, f, !no_switch) - total_depr(c, s, l, a, f, !no_switch)
        }
        "RRI" => {
            let (n, pv, fv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            if n <= 0.0 {
                return err("#NUM!");
            }
            if fv == pv {
                return Ok(0.0);
            }
            if pv == 0.0 || fv / pv < 0.0 {
                return err("#NUM!");
            }
            (fv / pv).powf(1.0 / n) - 1.0
        }
        "PDURATION" => {
            let (r, pv, fv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            if r <= 0.0 || pv <= 0.0 || fv <= 0.0 {
                return err("#NUM!");
            }
            (fv.ln() - pv.ln()) / (1.0 + r).ln()
        }
        "ISPMT" => {
            let (r, per, n, pv) = (num(args, 0)?, num(args, 1)?, num(args, 2)?, num(args, 3)?);
            if n == 0.0 {
                return err("#DIV/0!");
            }
            pv * r * (per / n - 1.0)
        }
        "DOLLARDE" | "DOLLARFR" => {
            let (x, f) = (num(args, 0)?, num(args, 1)?.trunc());
            if f < 0.0 {
                return err("#NUM!");
            }
            if f == 0.0 {
                return err("#DIV/0!");
            }
            let whole = x.trunc();
            let rest = x - whole;
            let digits = 10f64.powf(f.log10().ceil());
            if name == "DOLLARDE" {
                whole + rest * digits / f
            } else {
                whole + rest * f / digits
            }
        }
        "FVSCHEDULE" => {
            let mut p = num(args, 0)?;
            let g = super::base::grid(&args[1])?;
            for c in g.cells.iter().flatten() {
                match c {
                    Val::Num(r) => p *= 1.0 + r,
                    Val::Err(e) => return Err(e.clone()),
                    Val::Blank => {}
                    _ => return err("#VALUE!"),
                }
            }
            p
        }
        _ => return err("#NAME?"),
    })
}

// ---- Time value of money ----

fn fv(r: f64, n: f64, p: f64, pv: f64, t: f64) -> f64 {
    if r == 0.0 {
        -(pv + p * n)
    } else {
        let q = (1.0 + r).powf(n);
        -(pv * q + p * (1.0 + r * t) * (q - 1.0) / r)
    }
}

fn pmt(r: f64, n: f64, pv: f64, fv: f64, t: f64) -> f64 {
    if r == 0.0 {
        -(pv + fv) / n
    } else {
        let q = (1.0 + r).powf(n);
        -(r * (fv + pv * q)) / ((1.0 + r * t) * (q - 1.0))
    }
}

/// The interest part of payment `per` (Excel: with payments at the start, the first has none).
fn ipmt(r: f64, per: f64, n: f64, pv: f64, fv: f64, t: f64) -> f64 {
    if per == 1.0 && t == 1.0 {
        return 0.0;
    }
    let q = (1.0 + r).powf(per - 1.0);
    let i = -(pv * q * r + pmt(r, n, pv, fv, 0.0) * (q - 1.0));
    if t == 1.0 {
        i / (1.0 + r)
    } else {
        i
    }
}

/// RATE: Newton's method on pv (1+r)^n + pmt (1+r t) ((1+r)^n - 1) / r + fv = 0.
fn rate(n: f64, p: f64, pv: f64, fv: f64, t: f64, guess: f64) -> R<f64> {
    // There is no rate unless the signs of pmt, pv and fv differ (zeros aside).
    let signs = [p, pv, fv].iter().filter(|x| **x != 0.0).map(|x| x.signum()).collect::<Vec<_>>();
    if n <= 0.0 || signs.windows(2).all(|w| w[0] == w[1]) {
        return err("#NUM!");
    }
    let f = |r: f64| -> (f64, f64) {
        if r.abs() < 1e-10 {
            // The limit at 0 and the slope there.
            let g = pv + p * n + fv;
            let d = pv * n + p * (n * (n - 1.0) / 2.0 + t * n);
            return (g, d);
        }
        let q = (1.0 + r).powf(n);
        let dq = n * (1.0 + r).powf(n - 1.0);
        let g = pv * q + p * (1.0 + r * t) * (q - 1.0) / r + fv;
        let d = pv * dq + p * (t * (q - 1.0) / r + (1.0 + r * t) * (dq * r - (q - 1.0)) / (r * r));
        (g, d)
    };
    newton(guess, &f)
}

/// A rate root of `f` (value, slope) above -100%: Newton's method from the guess `x` (a step past -100% goes half way there
/// instead); when that does not settle, the sign change nearest the guess on a grid of rates is narrowed by bisection. #NUM! when
/// neither finds a root.
pub(crate) fn newton(guess: f64, f: &dyn Fn(f64) -> (f64, f64)) -> R<f64> {
    if guess <= -1.0 || !guess.is_finite() {
        return err("#NUM!");
    }
    let mut x = guess;
    for _ in 0..100 {
        let (y, d) = f(x);
        if !y.is_finite() || !d.is_finite() || d == 0.0 {
            break;
        }
        if y == 0.0 {
            return Ok(x);
        }
        let mut nx = x - y / d;
        let clamped = nx <= -1.0;
        if clamped {
            nx = (x - 1.0) / 2.0;
        }
        if !nx.is_finite() {
            break;
        }
        if !clamped && (nx - x).abs() <= 1e-13 * nx.abs().max(1e-3) {
            return Ok(nx);
        }
        x = nx;
    }
    bracket(guess, &|r| f(r).0)
}

/// The root of `g` in the sign change nearest `guess` among a fixed grid of rates, by bisection.
fn bracket(guess: f64, g: &dyn Fn(f64) -> f64) -> R<f64> {
    const GRID: [f64; 24] = [
        -0.999999, -0.9999, -0.999, -0.99, -0.95, -0.9, -0.8, -0.6, -0.4, -0.2, -0.1, -0.01, 0.0, 0.01, 0.1, 0.2, 0.4, 0.7, 1.0,
        2.0, 5.0, 10.0, 100.0, 1000.0,
    ];
    let mut best: Option<(f64, f64)> = None;
    let mut prev = (GRID[0], g(GRID[0]));
    for &r in &GRID[1..] {
        let y = g(r);
        if prev.1.is_finite() && y.is_finite() && (prev.1 == 0.0 || prev.1.signum() != y.signum()) {
            let dist = if guess < prev.0 {
                prev.0 - guess
            } else if guess > r {
                guess - r
            } else {
                0.0
            };
            if best.is_none_or(|(a, b)| {
                dist < if guess < a {
                    a - guess
                } else if guess > b {
                    guess - b
                } else {
                    0.0
                }
            }) {
                best = Some((prev.0, r));
            }
        }
        prev = (r, y);
    }
    let (mut a, mut b) = match best {
        Some(p) => p,
        None => return err("#NUM!"),
    };
    let mut ya = g(a);
    if ya == 0.0 {
        return Ok(a);
    }
    for _ in 0..200 {
        let m = 0.5 * (a + b);
        if m <= a || m >= b {
            break;
        }
        let ym = g(m);
        if ym == 0.0 {
            return Ok(m);
        }
        if ym.signum() == ya.signum() {
            a = m;
            ya = ym;
        } else {
            b = m;
        }
    }
    Ok(0.5 * (a + b))
}

// ---- Cash flows ----

/// The values of NPV's arguments: numbers in ranges, and numbers, logicals and numbers as text written directly; errors stop.
fn values(args: &[Val]) -> R<Vec<f64>> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Val::Grid(g) => {
                for c in g.cells.iter().flatten() {
                    match c {
                        Val::Num(n) => out.push(*n),
                        Val::Err(e) => return Err(e.clone()),
                        _ => {}
                    }
                }
            }
            Val::Blank => {}
            v => out.push(Parser::num(v)?),
        }
    }
    Ok(out)
}

/// The numbers of a range (text, logicals and empty cells are skipped); errors stop.
fn range_nums(v: &Val) -> R<Vec<f64>> {
    match v {
        Val::Grid(_) => values(std::slice::from_ref(v)),
        Val::Num(n) => Ok(vec![*n]),
        Val::Err(e) => Err(e.clone()),
        _ => err("#VALUE!"),
    }
}

/// The cash flows and their times in years from the first date (XNPV / XIRR); every value must be a number, every date a number or
/// a date written as text (cells hold dates as text here).
fn dated_flows(vals: &Val, dates: &Val) -> R<(Vec<f64>, Vec<f64>)> {
    let cells = |v: &Val, text_dates: bool| -> R<Vec<f64>> {
        let g = super::base::grid(v)?;
        g.cells
            .iter()
            .map(|c| match c {
                Some(Val::Num(n)) => Ok(*n),
                Some(Val::Err(e)) => Err(e.clone()),
                Some(t @ Val::Text(_)) if text_dates => super::date::date_num(t),
                _ => err("#VALUE!"),
            })
            .collect()
    };
    let v = cells(vals, false)?;
    let d = cells(dates, true)?;
    if v.len() != d.len() || v.is_empty() {
        return err("#NUM!");
    }
    let d0 = d[0].trunc();
    let mut t = Vec::with_capacity(d.len());
    for x in &d {
        if *x < 0.0 || *x > super::date::MAX_DAY + 1.0 {
            return err("#NUM!");
        }
        if x.trunc() < d0 {
            return err("#NUM!");
        }
        t.push((x.trunc() - d0) / 365.0);
    }
    Ok((v, t))
}

// ---- Depreciation ----

/// DB: fixed-declining balance with the rate rounded to three decimals; the first year has `m` months and, when `m` < 12, a last
/// part-year follows the life.
fn db(c: f64, s: f64, l: f64, p: f64, m: f64) -> R<f64> {
    if c == 0.0 {
        return err("#DIV/0!");
    }
    if !(1.0..=12.0).contains(&m) || c < 0.0 || s < 0.0 || l <= 0.0 || p <= 0.0 || p > l + 1.0 || (m == 12.0 && p > l) {
        return err("#NUM!");
    }
    let rate = round_half_away(1.0 - (s / c).powf(1.0 / l), 3);
    let first = c * rate * m / 12.0;
    if p.trunc() <= 1.0 {
        return Ok(first);
    }
    let mut total = first;
    let mut d = 0.0;
    let last = l.min(p).trunc() as i64;
    for _ in 2..=last {
        d = (c - total) * rate;
        total += d;
    }
    if p > l {
        d = (c - total) * rate * (12.0 - m) / 12.0;
    }
    Ok(d)
}

pub(crate) fn round_half_away(x: f64, digits: i32) -> f64 {
    let f = 10f64.powi(digits);
    (x * f).round() / f
}

/// Depreciation from the start up to period `period` (a fractional period counts in part), declining balance at `factor` / life,
/// switching to straight line when that is more and `switch` is set. DDB and VDB are differences of two of these, as in Excel.
fn total_depr(c: f64, s: f64, l: f64, period: f64, f: f64, switch: bool) -> f64 {
    let frac = period - period.trunc();
    let whole = period.trunc();
    let ddb = |t: f64| ((c - t) * (f / l)).min(c - s - t);
    let sln = |t: f64, per: f64| (c - t - s) / (l - per);
    let mut total = 0.0;
    let mut per = 0.0;
    loop {
        let (d, sl) = (ddb(total), sln(total, per));
        let new_total = total + if switch && d < sl { sl } else { d };
        if whole == 0.0 {
            return new_total * frac;
        }
        if per == whole - 1.0 {
            let (dn, sn) = (ddb(new_total), sln(new_total, per + 1.0));
            let next = if switch && dn < sn {
                if whole == l.trunc() {
                    0.0
                } else {
                    sn
                }
            } else {
                dn
            };
            return new_total + next * frac;
        }
        total = new_total;
        per += 1.0;
    }
}
