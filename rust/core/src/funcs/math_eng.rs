//! Engineering functions: base conversions (BIN2DEC...), bit functions, DELTA, GESTEP and the error function; CONVERT, the
//! complex numbers and the Bessel functions are in their own files.

use super::super::base::err;
use super::{count, fin};
use crate::parser::{Parser, Val, R};

pub(super) fn call(name: &str, args: &[Val]) -> Option<R<Val>> {
    if let Some(r) = super::complex::call(name, args) {
        return Some(r);
    }
    Some(match name {
        "BIN2DEC" | "OCT2DEC" | "HEX2DEC" => (|| {
            count(args, 1, 1)?;
            Ok(Val::Num(parse(&args[0], radix_of(name))? as f64))
        })(),
        "BIN2HEX" | "BIN2OCT" | "OCT2BIN" | "OCT2HEX" | "HEX2BIN" | "HEX2OCT" => (|| {
            count(args, 1, 2)?;
            let n = parse(&args[0], radix_of(name))?;
            to_radix(n, radix_of(&name[4..]), args.get(1))
        })(),
        "DEC2BIN" | "DEC2OCT" | "DEC2HEX" => (|| {
            count(args, 1, 2)?;
            let n = eng_num(&args[0])?.trunc();
            if n.abs() > 1e12 {
                return err("#NUM!");
            }
            to_radix(n as i64, radix_of(&name[4..]), args.get(1))
        })(),
        "BITAND" | "BITOR" | "BITXOR" => (|| {
            count(args, 2, 2)?;
            let (a, b) = (bits(&args[0])?, bits(&args[1])?);
            Ok(Val::Num(match name {
                "BITAND" => a & b,
                "BITOR" => a | b,
                _ => a ^ b,
            } as f64))
        })(),
        "BITLSHIFT" | "BITRSHIFT" => (|| {
            count(args, 2, 2)?;
            let n = bits(&args[0])?;
            let s = eng_num(&args[1])?.trunc();
            if s.abs() > 53.0 {
                return err("#NUM!");
            }
            let s = if name == "BITLSHIFT" { s as i64 } else { -(s as i64) };
            let r = if s >= 0 { n << s } else { n >> (-s) };
            if r >= 1 << 48 {
                return err("#NUM!");
            }
            Ok(Val::Num(r as f64))
        })(),
        "DELTA" | "GESTEP" => (|| {
            count(args, 1, 2)?;
            let a = eng_num(&args[0])?;
            let b = match args.get(1) {
                Some(v) => eng_num(v)?,
                None => 0.0,
            };
            let hit = if name == "DELTA" { a == b } else { a >= b };
            Ok(Val::Num(if hit { 1.0 } else { 0.0 }))
        })(),
        "ERF" => (|| {
            count(args, 1, 2)?;
            let lo = eng_num(&args[0])?;
            match args.get(1) {
                Some(v) => {
                    let hi = eng_num(v)?;
                    fin(erf(hi) - erf(lo))
                }
                None => fin(erf(lo)),
            }
        })(),
        "ERF.PRECISE" | "ERFC" | "ERFC.PRECISE" => (|| {
            count(args, 1, 1)?;
            let x = eng_num(&args[0])?;
            fin(if name == "ERF.PRECISE" { erf(x) } else { erfc(x) })
        })(),
        "CONVERT" => (|| {
            count(args, 3, 3)?;
            let x = eng_num(&args[0])?;
            let (from, to) = (Parser::text(&args[1])?, Parser::text(&args[2])?);
            fin(super::convert::convert(x, &from, &to)?)
        })(),
        "BESSELI" | "BESSELJ" | "BESSELK" | "BESSELY" => (|| {
            count(args, 2, 2)?;
            let x = eng_num(&args[0])?;
            let n = eng_num(&args[1])?.trunc();
            if n < 0.0 || n > 1e6 {
                return err("#NUM!");
            }
            let n = n as u32;
            fin(match name {
                "BESSELI" => super::bessel::i(x, n)?,
                "BESSELJ" => super::bessel::j(x, n)?,
                "BESSELK" => super::bessel::k(x, n)?,
                _ => super::bessel::y(x, n)?,
            })
        })(),
        _ => return None,
    })
}

/// A number argument of an engineering function: TRUE / FALSE is #VALUE! there (as in Excel), text that is a number counts.
pub(super) fn eng_num(v: &Val) -> R<f64> {
    match v {
        Val::Bool(_) => err("#VALUE!"),
        v => Parser::num(v),
    }
}

/// 2, 8 or 16 for a name that starts with BIN, OCT or HEX (10 for DEC).
fn radix_of(name: &str) -> u32 {
    match &name[..3] {
        "BIN" => 2,
        "OCT" => 8,
        "HEX" => 16,
        _ => 10,
    }
}

/// `n` written in base `radix` (2 to 36), upper case.
pub(super) fn digits(mut n: u64, radix: u64) -> String {
    let mut out = Vec::new();
    loop {
        out.push(std::char::from_digit((n % radix) as u32, radix as u32).unwrap_or('0').to_ascii_uppercase());
        n /= radix;
        if n == 0 {
            break;
        }
    }
    out.iter().rev().collect()
}

/// A binary, octal or hexadecimal number of at most 10 digits; with 10 digits and the top bit set it is negative (two's
/// complement), as in Excel. An empty value is 0.
fn parse(v: &Val, radix: u32) -> R<i64> {
    let t = match v {
        Val::Bool(_) => return err("#VALUE!"),
        v => Parser::text(v)?,
    };
    if t.chars().count() > 10 {
        return err("#NUM!");
    }
    let mut n: i64 = 0;
    for ch in t.chars() {
        match ch.to_digit(radix) {
            Some(d) => n = n * radix as i64 + d as i64,
            None => return err("#NUM!"),
        }
    }
    let full = (radix as i64).pow(10);
    if t.chars().count() == 10 && n >= full / 2 {
        n -= full;
    }
    Ok(n)
}

/// `n` written in base `radix` with 10 digits for a negative number (two's complement), else with at least `places` digits.
fn to_radix(n: i64, radix: u32, places: Option<&Val>) -> R<Val> {
    let full = (radix as i64).pow(10);
    if n < -full / 2 || n >= full / 2 {
        return err("#NUM!");
    }
    if n < 0 {
        return Ok(Val::Text(digits((full + n) as u64, radix as u64)));
    }
    let s = digits(n as u64, radix as u64);
    match places {
        None => Ok(Val::Text(s)),
        Some(p) => {
            let p = eng_num(p)?.trunc();
            if !(0.0..=10.0).contains(&p) || (p as usize) < s.len() {
                return err("#NUM!");
            }
            Ok(Val::Text(format!("{s:0>w$}", w = p as usize)))
        }
    }
}

/// An argument of the bit functions: a whole number from 0 up to 2^48.
fn bits(v: &Val) -> R<u64> {
    let x = eng_num(v)?;
    if x < 0.0 || x.fract() != 0.0 || x >= 281_474_976_710_656.0 {
        return err("#NUM!");
    }
    Ok(x as u64)
}

/// The error function, to about 1e-16: a series without cancellation below 2, the continued fraction of erfc above.
pub(super) fn erf(x: f64) -> f64 {
    let a = x.abs();
    let r = if a < 2.0 {
        // erf(x) = 2/sqrt(pi) e^(-x^2) sum (2x^2)^n x / (1*3*...*(2n+1))
        let (mut term, mut sum, mut n) = (a, a, 0.0);
        while n < 200.0 {
            n += 1.0;
            term *= 2.0 * a * a / (2.0 * n + 1.0);
            sum += term;
            if term < sum * 1e-17 {
                break;
            }
        }
        2.0 / std::f64::consts::PI.sqrt() * (-a * a).exp() * sum
    } else {
        1.0 - erfc_cf(a)
    };
    if x < 0.0 {
        -r
    } else {
        r
    }
}

/// The complementary error function 1 - erf(x).
pub(super) fn erfc(x: f64) -> f64 {
    if x >= 2.0 {
        erfc_cf(x)
    } else {
        1.0 - erf(x)
    }
}

/// erfc(x) for x >= 2 by its continued fraction e^(-x^2)/sqrt(pi) / (x + (1/2)/(x + 1/(x + (3/2)/(x + ...)))), modified Lentz.
fn erfc_cf(x: f64) -> f64 {
    if x > 27.3 {
        return 0.0;
    }
    let tiny = 1e-300;
    let mut f = x;
    let (mut c, mut d) = (x, 0.0);
    for k in 1..2000 {
        let a = k as f64 / 2.0;
        d = x + a * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = x + a / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() < 1e-16 {
            break;
        }
    }
    (-x * x).exp() / (std::f64::consts::PI.sqrt() * f)
}
