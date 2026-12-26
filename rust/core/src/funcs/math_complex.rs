//! Complex numbers as text ("3+4i", "-2.5j"): COMPLEX and the IM functions. Numbers in the results have 15 significant digits,
//! as in Excel.

use super::super::base::err;
use super::{count, fin};
use crate::parser::{Parser, Val, R};

#[derive(Clone, Copy)]
struct C {
    re: f64,
    im: f64,
}

impl C {
    fn new(re: f64, im: f64) -> C {
        C { re, im }
    }
    fn add(self, o: C) -> C {
        C::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: C) -> C {
        C::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: C) -> C {
        C::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
    fn div(self, o: C) -> R<C> {
        let d = o.re * o.re + o.im * o.im;
        if d == 0.0 {
            return err("#NUM!");
        }
        Ok(C::new((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d))
    }
    fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    fn is_zero(self) -> bool {
        self.re == 0.0 && self.im == 0.0
    }
    fn ln(self) -> R<C> {
        if self.is_zero() {
            return err("#NUM!");
        }
        Ok(C::new(self.abs().ln(), self.arg()))
    }
    /// z^p by the polar form, as Excel computes it (IMPOWER("2+3i", 3) is -46+9.00000000000001i there).
    fn pow(self, p: f64) -> R<C> {
        if self.is_zero() {
            return if p > 0.0 { Ok(C::new(0.0, 0.0)) } else { err("#NUM!") };
        }
        let r = self.abs().powf(p);
        let t = self.arg() * p;
        Ok(C::new(r * t.cos(), r * t.sin()))
    }
    fn sin(self) -> C {
        C::new(self.re.sin() * self.im.cosh(), self.re.cos() * self.im.sinh())
    }
    fn cos(self) -> C {
        C::new(self.re.cos() * self.im.cosh(), -self.re.sin() * self.im.sinh())
    }
    fn sinh(self) -> C {
        C::new(self.re.sinh() * self.im.cos(), self.re.cosh() * self.im.sin())
    }
    fn cosh(self) -> C {
        C::new(self.re.cosh() * self.im.cos(), self.re.sinh() * self.im.sin())
    }
}

/// A strict decimal number: optional sign, digits with an optional point, an optional exponent; nothing else.
fn number(t: &str) -> Option<f64> {
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let st = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == st || (i == st + 1 && b[st] == b'.') {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let es = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == es {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    t.parse().ok()
}

/// Parses "a+bi", "a-bj", "bi", "i", "-j" or "a"; the suffix is None when no imaginary part is written.
fn parse_text(t: &str) -> Option<(C, Option<char>)> {
    if t.is_empty() {
        return Some((C::new(0.0, 0.0), None));
    }
    if let Some(x) = number(t) {
        return Some((C::new(x, 0.0), None));
    }
    let suffix = t.chars().last().filter(|c| *c == 'i' || *c == 'j')?;
    let body = &t[..t.len() - 1];
    let b = body.as_bytes();
    // The sign that starts the imaginary part: the last + or - that is not at the start or after an exponent's E.
    let split = (1..b.len()).rev().find(|&k| (b[k] == b'+' || b[k] == b'-') && !matches!(b[k - 1], b'e' | b'E'));
    let imag = |s: &str| -> Option<f64> {
        match s {
            "" | "+" => Some(1.0),
            "-" => Some(-1.0),
            s => number(s),
        }
    };
    let c = match split {
        Some(k) => C::new(number(&body[..k])?, imag(&body[k..])?),
        None => C::new(0.0, imag(body)?),
    };
    Some((c, Some(suffix)))
}

/// A complex argument: a number, empty, or complex text (#NUM! when it is not one).
fn parse(v: &Val) -> R<(C, Option<char>)> {
    match v {
        Val::Num(n) => Ok((C::new(*n, 0.0), None)),
        Val::Blank => Ok((C::new(0.0, 0.0), None)),
        Val::Bool(_) => err("#VALUE!"),
        Val::Err(e) => Err(e.clone()),
        v => parse_text(&Parser::text(v)?).ok_or_else(|| "#NUM!".to_string()),
    }
}

/// A number with 15 significant digits, in Excel's text form ("0.5", "1.22464679914735E-16").
fn fmt15(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let s = format!("{x:.14e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = exp.parse().unwrap_or(0);
    if !(-4..15).contains(&e) {
        let m = if mant.contains('.') { mant.trim_end_matches('0').trim_end_matches('.') } else { mant };
        return format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let neg = x < 0.0;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if e >= 0 {
        let (int, frac) = digits.split_at(e as usize + 1);
        out.push_str(int);
        let frac = frac.trim_end_matches('0');
        if !frac.is_empty() {
            out.push('.');
            out.push_str(frac);
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-e - 1) {
            out.push('0');
        }
        out.push_str(digits.trim_end_matches('0'));
    }
    out
}

/// A complex result as text.
fn show(c: C, suffix: Option<char>) -> R<Val> {
    if !c.re.is_finite() || !c.im.is_finite() {
        return err("#NUM!");
    }
    let s = suffix.unwrap_or('i');
    let (re, im) = (fmt15(c.re), fmt15(c.im.abs()));
    let im = if im == "1" { String::new() } else { im };
    Ok(Val::Text(if fmt15(c.im) == "0" {
        re
    } else {
        let sign = if c.im < 0.0 {
            "-"
        } else if re == "0" {
            ""
        } else {
            "+"
        };
        format!("{}{sign}{im}{s}", if re == "0" { "" } else { &re })
    }))
}

/// The common suffix of several complex numbers: #VALUE! when one uses i and another j.
fn same(a: Option<char>, b: Option<char>) -> R<Option<char>> {
    match (a, b) {
        (Some(x), Some(y)) if x != y => err("#VALUE!"),
        (Some(x), _) | (_, Some(x)) => Ok(Some(x)),
        _ => Ok(None),
    }
}

/// The tangent (with the cosine of the real part) or, but for the sign of the imaginary part, the cotangent (with the sine).
fn tan(z: C, part: f64) -> Option<R<C>> {
    let d = part * part + z.im.sinh().powi(2);
    (d > 0.0 && d.is_finite()).then(|| Ok(C::new(z.re.sin() * z.re.cos() / d, z.im.sinh() * z.im.cosh() / d)))
}

pub(super) fn call(name: &str, args: &[Val]) -> Option<R<Val>> {
    let one = |f: &dyn Fn(C) -> R<C>| -> R<Val> {
        count(args, 1, 1)?;
        let (z, s) = parse(&args[0])?;
        show(f(z)?, s)
    };
    let real = |f: &dyn Fn(C) -> R<f64>| -> R<Val> {
        count(args, 1, 1)?;
        fin(f(parse(&args[0])?.0)?)
    };
    let inv = |z: C| C::new(1.0, 0.0).div(z);
    Some(match name {
        "COMPLEX" => (|| {
            count(args, 2, 3)?;
            let (re, im) = (Parser::num(&args[0])?, Parser::num(&args[1])?);
            let s = match args.get(2) {
                None | Some(Val::Blank) => 'i',
                Some(v) => match Parser::text(v)?.as_str() {
                    "i" | "" => 'i',
                    "j" => 'j',
                    _ => return err("#VALUE!"),
                },
            };
            show(C::new(re, im), Some(s))
        })(),
        "IMABS" => real(&|z| Ok(z.abs())),
        "IMAGINARY" => real(&|z| Ok(z.im)),
        "IMREAL" => real(&|z| Ok(z.re)),
        "IMARGUMENT" => real(&|z| if z.is_zero() { err("#DIV/0!") } else { Ok(z.arg()) }),
        "IMCONJUGATE" => one(&|z| Ok(C::new(z.re, -z.im))),
        "IMSQRT" => one(&|z| z.pow(0.5)),
        "IMEXP" => one(&|z| {
            let r = z.re.exp();
            Ok(C::new(r * z.im.cos(), r * z.im.sin()))
        }),
        "IMLN" => one(&|z| z.ln()),
        "IMLOG10" => one(&|z| {
            let l = z.ln()?;
            let k = std::f64::consts::LN_10;
            Ok(C::new(l.re / k, l.im / k))
        }),
        "IMLOG2" => one(&|z| {
            let l = z.ln()?;
            let k = std::f64::consts::LN_2;
            Ok(C::new(l.re / k, l.im / k))
        }),
        "IMSIN" => one(&|z| Ok(z.sin())),
        "IMCOS" => one(&|z| Ok(z.cos())),
        // Not sin / cos: far from the real axis the difference to i is lost there.
        "IMTAN" => one(&|z| tan(z, z.re.cos()).unwrap_or_else(|| z.sin().div(z.cos()))),
        "IMSINH" => one(&|z| Ok(z.sinh())),
        "IMCOSH" => one(&|z| Ok(z.cosh())),
        "IMSEC" => one(&|z| inv(z.cos())),
        "IMSECH" => one(&|z| inv(z.cosh())),
        "IMCSC" => one(&|z| inv(z.sin())),
        "IMCSCH" => one(&|z| inv(z.sinh())),
        "IMCOT" => one(&|z| tan(z, z.re.sin()).map_or_else(|| z.cos().div(z.sin()), |t| t.map(|t| C::new(t.re, -t.im)))),
        "IMPOWER" => (|| {
            count(args, 2, 2)?;
            let (z, s) = parse(&args[0])?;
            let p = Parser::num(&args[1])?;
            show(z.pow(p)?, s)
        })(),
        "IMSUB" | "IMDIV" => (|| {
            count(args, 2, 2)?;
            let (a, s1) = parse(&args[0])?;
            let (b, s2) = parse(&args[1])?;
            let s = same(s1, s2)?;
            show(if name == "IMSUB" { a.sub(b) } else { a.div(b)? }, s)
        })(),
        "IMSUM" | "IMPRODUCT" => (|| {
            if args.is_empty() {
                return err("#ERR!");
            }
            let mut acc: Option<C> = None;
            let mut suffix = None;
            for v in args {
                let items: Vec<Val> = match v {
                    Val::Grid(g) => g.cells.iter().flatten().cloned().collect(),
                    x => vec![x.clone()],
                };
                for it in &items {
                    let (z, s) = parse(it)?;
                    suffix = same(suffix, s)?;
                    acc = Some(match acc {
                        None => z,
                        Some(a) if name == "IMSUM" => a.add(z),
                        Some(a) => a.mul(z),
                    });
                }
            }
            show(acc.unwrap_or(C::new(0.0, 0.0)), suffix)
        })(),
        _ => return None,
    })
}
