//! Math and trigonometry, and engineering functions (the engineering ones are in `math_eng.rs`, CONVERT in `math_convert.rs`,
//! the complex numbers in `math_complex.rs` and the Bessel functions in `math_bessel.rs`).

use super::base::err;
use super::Ctx;
use crate::parser::{Parser, Val, R};

#[path = "math_bessel.rs"]
mod bessel;
#[path = "math_complex.rs"]
mod complex;
#[path = "math_convert.rs"]
mod convert;
#[path = "math_eng.rs"]
mod eng;

/// A list of names, each also with the "_XLFN." prefix that files put before newer names (the list is checked before the prefix
/// is taken off).
macro_rules! names {
    ($($n:literal),* $(,)?) => { &[$($n, concat!("_XLFN.", $n)),*] };
}

/// The functions of this group that work on single values (see `super::elementwise`).
#[rustfmt::skip]
pub(crate) const ELEMENTWISE: &[&str] = names![
    "ACOS", "ACOSH", "ACOT", "ACOTH", "ASIN", "ASINH", "ATAN", "ATAN2", "ATANH", "COS", "COSH", "COT", "COTH", "CSC", "CSCH", "SEC",
    "SECH", "SIN", "SINH", "TAN", "TANH", "DEGREES", "RADIANS", "SQRTPI", "EVEN", "ODD", "FACT", "FACTDOUBLE", "COMBIN", "COMBINA",
    "PERMUT", "PERMUTATIONA", "MROUND", "QUOTIENT", "CEILING.MATH", "CEILING.PRECISE", "ISO.CEILING", "FLOOR.MATH", "FLOOR.PRECISE", "RANDBETWEEN",
    "ROMAN", "ARABIC", "BASE", "DECIMAL", "BIN2DEC", "BIN2HEX", "BIN2OCT", "DEC2BIN", "DEC2HEX", "DEC2OCT", "HEX2BIN", "HEX2DEC",
    "HEX2OCT", "OCT2BIN", "OCT2DEC", "OCT2HEX", "BITAND", "BITOR", "BITXOR", "BITLSHIFT", "BITRSHIFT", "DELTA", "GESTEP", "ERF", "ROUNDSIG",
    "ERF.PRECISE", "ERFC", "ERFC.PRECISE", "CONVERT", "COMPLEX", "IMABS", "IMAGINARY", "IMREAL", "IMARGUMENT", "IMCONJUGATE",
    "IMSUB", "IMDIV", "IMPOWER", "IMSQRT", "IMEXP", "IMLN", "IMLOG10", "IMLOG2", "IMSIN", "IMCOS", "IMTAN", "IMSINH", "IMCOSH",
    "IMSEC", "IMSECH", "IMCSC", "IMCSCH", "IMCOT", "BESSELI", "BESSELJ", "BESSELK", "BESSELY",
];

/// Formula help: name, how it is written, what it gives (for the formula autocomplete).
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("ACOS", "ACOS(number)", "The arccosine of a number, in radians."),
    ("ACOSH", "ACOSH(number)", "The inverse hyperbolic cosine of a number."),
    ("ACOT", "ACOT(number)", "The arccotangent of a number, in radians."),
    ("ACOTH", "ACOTH(number)", "The inverse hyperbolic cotangent of a number."),
    ("ASIN", "ASIN(number)", "The arcsine of a number, in radians."),
    ("ASINH", "ASINH(number)", "The inverse hyperbolic sine of a number."),
    ("ATAN", "ATAN(number)", "The arctangent of a number, in radians."),
    ("ATAN2", "ATAN2(x_num, y_num)", "The angle of the point (x, y) from the x-axis, in radians."),
    ("ATANH", "ATANH(number)", "The inverse hyperbolic tangent of a number."),
    ("COS", "COS(number)", "The cosine of an angle in radians."),
    ("COSH", "COSH(number)", "The hyperbolic cosine of a number."),
    ("COT", "COT(number)", "The cotangent of an angle in radians."),
    ("COTH", "COTH(number)", "The hyperbolic cotangent of a number."),
    ("CSC", "CSC(number)", "The cosecant of an angle in radians."),
    ("CSCH", "CSCH(number)", "The hyperbolic cosecant of a number."),
    ("SEC", "SEC(number)", "The secant of an angle in radians."),
    ("SECH", "SECH(number)", "The hyperbolic secant of a number."),
    ("SIN", "SIN(number)", "The sine of an angle in radians."),
    ("SINH", "SINH(number)", "The hyperbolic sine of a number."),
    ("TAN", "TAN(number)", "The tangent of an angle in radians."),
    ("TANH", "TANH(number)", "The hyperbolic tangent of a number."),
    ("DEGREES", "DEGREES(angle)", "Changes radians to degrees."),
    ("RADIANS", "RADIANS(angle)", "Changes degrees to radians."),
    ("SQRTPI", "SQRTPI(number)", "The square root of the number times pi."),
    ("EVEN", "EVEN(number)", "Rounds away from zero to the nearest even integer."),
    ("ODD", "ODD(number)", "Rounds away from zero to the nearest odd integer."),
    ("FACT", "FACT(number)", "The factorial of a number."),
    ("FACTDOUBLE", "FACTDOUBLE(number)", "The double factorial of a number."),
    ("COMBIN", "COMBIN(number, number_chosen)", "The number of combinations without repetition."),
    ("COMBINA", "COMBINA(number, number_chosen)", "The number of combinations with repetition."),
    ("PERMUT", "PERMUT(number, number_chosen)", "The number of permutations of chosen items."),
    ("PERMUTATIONA", "PERMUTATIONA(number, number_chosen)", "The number of permutations with repetition."),
    ("GCD", "GCD(number1, [number2], ...)", "The greatest common divisor of integers."),
    ("LCM", "LCM(number1, [number2], ...)", "The least common multiple of integers."),
    ("MROUND", "MROUND(number, multiple)", "Rounds a number to the nearest multiple."),
    ("QUOTIENT", "QUOTIENT(numerator, denominator)", "The integer part of a division."),
    ("CEILING.MATH", "CEILING.MATH(number, [significance], [mode])", "Rounds up to a multiple of the significance."),
    ("CEILING.PRECISE", "CEILING.PRECISE(number, [significance])", "Rounds up to a multiple, whatever the signs."),
    ("ISO.CEILING", "ISO.CEILING(number, [significance])", "Rounds up to a multiple, whatever the signs."),
    ("FLOOR.MATH", "FLOOR.MATH(number, [significance], [mode])", "Rounds down to a multiple of the significance."),
    ("FLOOR.PRECISE", "FLOOR.PRECISE(number, [significance])", "Rounds down to a multiple, whatever the signs."),
    ("SUMSQ", "SUMSQ(number1, [number2], ...)", "The sum of the squares of the numbers."),
    ("SUMX2MY2", "SUMX2MY2(array_x, array_y)", "The sum of the differences of the squares of two arrays."),
    ("SUMX2PY2", "SUMX2PY2(array_x, array_y)", "The sum of the sums of the squares of two arrays."),
    ("SUMXMY2", "SUMXMY2(array_x, array_y)", "The sum of the squares of the differences of two arrays."),
    ("SERIESSUM", "SERIESSUM(x, n, m, coefficients)", "The sum of a power series."),
    ("MULTINOMIAL", "MULTINOMIAL(number1, [number2], ...)", "The multinomial of a set of numbers."),
    ("RAND", "RAND()", "A random number from 0 up to 1, new at each calculation."),
    ("RANDBETWEEN", "RANDBETWEEN(bottom, top)", "A random integer between two numbers."),
    ("ROMAN", "ROMAN(number, [form])", "An arabic number as roman numerals."),
    ("ARABIC", "ARABIC(text)", "A roman numeral as an arabic number."),
    ("BASE", "BASE(number, radix, [min_length])", "A number as text in another base."),
    ("DECIMAL", "DECIMAL(text, radix)", "Text in a given base as a decimal number."),
    ("ROUND", "ROUND(number, num_digits)", "Rounds a number to a number of digits."),
    ("ROUNDSIG", "ROUNDSIG(number, num_digits)", "Rounds a number to a number of significant digits."),
    ("ROUNDUP", "ROUNDUP(number, num_digits)", "Rounds a number away from zero."),
    ("ROUNDDOWN", "ROUNDDOWN(number, num_digits)", "Rounds a number toward zero."),
    ("TRUNC", "TRUNC(number, [num_digits])", "Cuts a number to a number of digits."),
    ("INT", "INT(number)", "Rounds a number down to an integer."),
    ("CEILING", "CEILING(number, significance)", "Rounds a number up to a multiple."),
    ("FLOOR", "FLOOR(number, significance)", "Rounds a number down to a multiple."),
    ("SUM", "SUM(number1, [number2], ...)", "Adds numbers."),
    ("PRODUCT", "PRODUCT(number1, [number2], ...)", "Multiplies numbers."),
    ("BIN2DEC", "BIN2DEC(number)", "A binary number as decimal."),
    ("BIN2HEX", "BIN2HEX(number, [places])", "A binary number as hexadecimal."),
    ("BIN2OCT", "BIN2OCT(number, [places])", "A binary number as octal."),
    ("DEC2BIN", "DEC2BIN(number, [places])", "A decimal number as binary."),
    ("DEC2HEX", "DEC2HEX(number, [places])", "A decimal number as hexadecimal."),
    ("DEC2OCT", "DEC2OCT(number, [places])", "A decimal number as octal."),
    ("HEX2BIN", "HEX2BIN(number, [places])", "A hexadecimal number as binary."),
    ("HEX2DEC", "HEX2DEC(number)", "A hexadecimal number as decimal."),
    ("HEX2OCT", "HEX2OCT(number, [places])", "A hexadecimal number as octal."),
    ("OCT2BIN", "OCT2BIN(number, [places])", "An octal number as binary."),
    ("OCT2DEC", "OCT2DEC(number)", "An octal number as decimal."),
    ("OCT2HEX", "OCT2HEX(number, [places])", "An octal number as hexadecimal."),
    ("BITAND", "BITAND(number1, number2)", "The bitwise AND of two numbers."),
    ("BITOR", "BITOR(number1, number2)", "The bitwise OR of two numbers."),
    ("BITXOR", "BITXOR(number1, number2)", "The bitwise exclusive OR of two numbers."),
    ("BITLSHIFT", "BITLSHIFT(number, shift_amount)", "A number shifted left by some bits."),
    ("BITRSHIFT", "BITRSHIFT(number, shift_amount)", "A number shifted right by some bits."),
    ("DELTA", "DELTA(number1, [number2])", "1 when two numbers are equal, else 0."),
    ("GESTEP", "GESTEP(number, [step])", "1 when the number is at least the step, else 0."),
    ("ERF", "ERF(lower_limit, [upper_limit])", "The error function."),
    ("ERF.PRECISE", "ERF.PRECISE(x)", "The error function from 0 to x."),
    ("ERFC", "ERFC(x)", "The complementary error function."),
    ("ERFC.PRECISE", "ERFC.PRECISE(x)", "The complementary error function."),
    ("CONVERT", "CONVERT(number, from_unit, to_unit)", "Changes a number from one unit to another."),
    ("COMPLEX", "COMPLEX(real_num, i_num, [suffix])", "Makes a complex number from real and imaginary parts."),
    ("IMABS", "IMABS(inumber)", "The absolute value of a complex number."),
    ("IMAGINARY", "IMAGINARY(inumber)", "The imaginary part of a complex number."),
    ("IMREAL", "IMREAL(inumber)", "The real part of a complex number."),
    ("IMARGUMENT", "IMARGUMENT(inumber)", "The angle of a complex number, in radians."),
    ("IMCONJUGATE", "IMCONJUGATE(inumber)", "The complex conjugate of a complex number."),
    ("IMSUM", "IMSUM(inumber1, [inumber2], ...)", "The sum of complex numbers."),
    ("IMSUB", "IMSUB(inumber1, inumber2)", "The difference of two complex numbers."),
    ("IMPRODUCT", "IMPRODUCT(inumber1, [inumber2], ...)", "The product of complex numbers."),
    ("IMDIV", "IMDIV(inumber1, inumber2)", "The quotient of two complex numbers."),
    ("IMPOWER", "IMPOWER(inumber, number)", "A complex number raised to a power."),
    ("IMSQRT", "IMSQRT(inumber)", "The square root of a complex number."),
    ("IMEXP", "IMEXP(inumber)", "The exponential of a complex number."),
    ("IMLN", "IMLN(inumber)", "The natural logarithm of a complex number."),
    ("IMLOG10", "IMLOG10(inumber)", "The base-10 logarithm of a complex number."),
    ("IMLOG2", "IMLOG2(inumber)", "The base-2 logarithm of a complex number."),
    ("IMSIN", "IMSIN(inumber)", "The sine of a complex number."),
    ("IMCOS", "IMCOS(inumber)", "The cosine of a complex number."),
    ("IMTAN", "IMTAN(inumber)", "The tangent of a complex number."),
    ("IMSINH", "IMSINH(inumber)", "The hyperbolic sine of a complex number."),
    ("IMCOSH", "IMCOSH(inumber)", "The hyperbolic cosine of a complex number."),
    ("IMSEC", "IMSEC(inumber)", "The secant of a complex number."),
    ("IMSECH", "IMSECH(inumber)", "The hyperbolic secant of a complex number."),
    ("IMCSC", "IMCSC(inumber)", "The cosecant of a complex number."),
    ("IMCSCH", "IMCSCH(inumber)", "The hyperbolic cosecant of a complex number."),
    ("IMCOT", "IMCOT(inumber)", "The cotangent of a complex number."),
    ("BESSELI", "BESSELI(x, n)", "The modified Bessel function In(x)."),
    ("BESSELJ", "BESSELJ(x, n)", "The Bessel function Jn(x)."),
    ("BESSELK", "BESSELK(x, n)", "The modified Bessel function Kn(x)."),
    ("BESSELY", "BESSELY(x, n)", "The Bessel function Yn(x)."),
];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let name = name.strip_prefix("_XLFN.").or_else(|| name.strip_prefix("_XLWS.")).unwrap_or(name);
    if let Some(r) = math(name, args, cx) {
        return Some(r);
    }
    eng::call(name, args)
}

/// Argument `k`; a missing one is a formula error, as in base.rs.
fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}

/// Argument `k` as a number.
fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(arg(args, k)?)
}

/// Optional argument `k` as a number, `def` when it is not given.
fn opt(args: &[Val], k: usize, def: f64) -> R<f64> {
    match args.get(k) {
        None => Ok(def),
        Some(v) => Parser::num(v),
    }
}

/// Checks the number of arguments.
fn count(args: &[Val], min: usize, max: usize) -> R<()> {
    if args.len() < min || args.len() > max {
        return err("#ERR!");
    }
    Ok(())
}

/// A number result; infinity or NaN is #NUM!.
fn fin(x: f64) -> R<Val> {
    if x.is_finite() {
        Ok(Val::Num(if x == 0.0 { 0.0 } else { x }))
    } else {
        err("#NUM!")
    }
}

/// `x` with 15 significant digits, as Excel holds it before it rounds (so ROUND(1.005, 2) is 1.01 and INT(0.3/0.1) is 3).
fn p15(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

#[derive(Clone, Copy)]
enum Mode {
    /// Halves up, toward +infinity (ROUND). Excel rounds halves away from zero (ROUND(-2.5, 0) is -3 there), but the engine's
    /// test `rounding_matches_kotlin_round_to_int` (tests/engine.rs) keeps the Kotlin result -2; change this to `y.round()` when
    /// that test follows Excel.
    Near,
    /// Away from zero (ROUNDUP).
    Away,
    /// Toward zero (ROUNDDOWN, TRUNC).
    Zero,
}

/// `x` rounded to `d` digits after the point (before it when negative); `d` is cut toward zero as in Excel.
fn round_to(x: f64, d: f64, mode: Mode) -> f64 {
    let d = d.trunc().clamp(-400.0, 400.0) as i32;
    let step = |y: f64| match mode {
        Mode::Near => y.round(), // halves away from zero, as in Excel
        Mode::Away => y.signum() * y.abs().ceil(),
        Mode::Zero => y.trunc(),
    };
    if d >= 0 {
        let m = 10f64.powi(d);
        let y = x * m;
        if !y.is_finite() || y.abs() >= 1e15 {
            return x;
        }
        step(p15(y)) / m
    } else {
        if -d > 308 {
            return 0.0;
        }
        let m = 10f64.powi(-d);
        step(p15(x / m)) * m
    }
}

/// `x` rounded to a multiple of `sig` by `f` (ceil or floor), after 15-digit rounding of the quotient.
fn multiple(x: f64, sig: f64, f: fn(f64) -> f64) -> f64 {
    f(p15(x / sig)) * sig
}

/// The numbers of a SUM-like argument list, by Excel's rules: in ranges and arrays only numbers count (text, TRUE / FALSE and
/// empty cells are skipped); typed values count when they are numbers, TRUE / FALSE or text that is a number (other text is
/// #VALUE!). An error anywhere is the result. `strict` (GCD, LCM) makes text and TRUE / FALSE #VALUE! everywhere, as Excel's help
/// says ("if any value is nonnumeric"); LibreOffice counts TRUE as 1 there.
fn nums(args: &[Val], cx: &Ctx, strict: bool, out: &mut Vec<f64>) -> R<()> {
    for (k, v) in args.iter().enumerate() {
        let is_ref = cx.area(k).is_some();
        match v {
            Val::Grid(g) => {
                for c in g.cells.iter().flatten() {
                    match c {
                        Val::Num(n) => out.push(*n),
                        Val::Err(e) => return Err(e.clone()),
                        Val::Text(_) | Val::Bool(_) if strict => return err("#VALUE!"),
                        _ => {}
                    }
                }
            }
            Val::Err(e) => return Err(e.clone()),
            Val::Num(n) => out.push(*n),
            Val::Blank => {}
            Val::Text(_) | Val::Bool(_) if strict => return err("#VALUE!"),
            Val::Text(_) | Val::Bool(_) if is_ref => {}
            Val::Text(_) | Val::Bool(_) => out.push(Parser::num(v)?),
            Val::Lambda(_) => return err("#VALUE!"),
        }
    }
    Ok(())
}

/// The cells of an array argument (one value is a 1 x 1 array).
fn cells(v: &Val) -> Vec<Val> {
    match v {
        Val::Grid(g) => g.cells.iter().map(|c| c.clone().unwrap_or(Val::Blank)).collect(),
        x => vec![x.clone()],
    }
}

/// n! for whole n from 0 to 170.
fn fact(n: f64) -> f64 {
    let mut r = 1.0;
    let mut k = 2.0;
    while k <= n {
        r *= k;
        k += 1.0;
    }
    r
}

/// The number of ways to choose k of n (whole numbers, 0 <= k <= n).
fn choose(n: f64, k: f64) -> f64 {
    let k = k.min(n - k);
    let mut r: f64 = 1.0;
    let mut i = 1.0;
    while i <= k && r.is_finite() {
        r = r * (n - k + i) / i;
        i += 1.0;
    }
    if r < 9.0e15 {
        r.round()
    } else {
        r
    }
}

/// Greatest common divisor of two whole numbers.
fn gcd(mut a: f64, mut b: f64) -> f64 {
    while b != 0.0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// A random number from 0 up to 1 (splitmix64, seeded from the clock on each thread).
fn random() -> f64 {
    use std::cell::Cell;
    thread_local! {
        static STATE: Cell<u64> = const { Cell::new(0) };
    }
    STATE.with(|s| {
        let mut x = s.get();
        if x == 0 {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
            x = (t ^ (s as *const Cell<u64> as u64).rotate_left(32)) | 1;
        }
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        s.set(x);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// ROMAN: `n` (0..=3999) in one of Excel's five forms, 0 classic to 4 most simplified (the same steps as LibreOffice).
fn roman(n: u32, form: u32) -> String {
    const CH: [char; 7] = ['M', 'D', 'C', 'L', 'X', 'V', 'I'];
    const VAL: [u32; 7] = [1000, 500, 100, 50, 10, 5, 1];
    let max = VAL.len() - 1;
    let mut out = String::new();
    let mut v = n;
    for i in 0..=max / 2 {
        let mut idx = 2 * i;
        let digit = v / VAL[idx];
        if digit % 5 == 4 {
            let idx2 = if digit == 4 { idx - 1 } else { idx - 2 };
            let mut steps = 0;
            while steps < form && idx < max {
                steps += 1;
                if VAL[idx2] - VAL[idx + 1] <= v {
                    idx += 1;
                } else {
                    steps = form;
                }
            }
            out.push(CH[idx]);
            out.push(CH[idx2]);
            v = v + VAL[idx] - VAL[idx2];
        } else {
            if digit > 4 {
                out.push(CH[idx - 1]);
            }
            for _ in 0..digit % 5 {
                out.push(CH[idx]);
            }
            v %= VAL[idx];
        }
    }
    out
}

/// ARABIC: a roman numeral (any case, "-" in front for a negative number) as a number.
fn arabic(t: &str) -> R<f64> {
    let t = t.trim();
    if t.chars().count() > 255 {
        return err("#VALUE!");
    }
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t),
    };
    let val = |c: char| -> R<f64> {
        Ok(match c.to_ascii_uppercase() {
            'I' => 1.0,
            'V' => 5.0,
            'X' => 10.0,
            'L' => 50.0,
            'C' => 100.0,
            'D' => 500.0,
            'M' => 1000.0,
            _ => return err("#VALUE!"),
        })
    };
    let vs: Vec<f64> = body.chars().map(val).collect::<R<_>>()?;
    let mut total = 0.0;
    for (k, v) in vs.iter().enumerate() {
        if vs.get(k + 1).is_some_and(|nx| nx > v) {
            total -= v;
        } else {
            total += v;
        }
    }
    Ok(if neg { -total } else { total })
}

/// The pairwise sums of SUMX2MY2, SUMX2PY2 and SUMXMY2: arrays of one size (else #N/A), over the pairs where both are numbers.
fn sum_pairs(args: &[Val], f: fn(f64, f64) -> f64) -> R<Val> {
    count(args, 2, 2)?;
    for v in args {
        if let Val::Err(e) = v {
            return Err(e.clone());
        }
    }
    let shape = |v: &Val| match v {
        Val::Grid(g) => (g.rows, g.cols),
        _ => (1, 1),
    };
    let (a, b) = (cells(&args[0]), cells(&args[1]));
    if a.len() != b.len() || (shape(&args[0]) != shape(&args[1]) && !(shape(&args[0]).0 == 1 || shape(&args[0]).1 == 1)) {
        return err("#N/A");
    }
    let mut s = 0.0;
    for (x, y) in a.iter().zip(&b) {
        match (x, y) {
            (Val::Err(e), _) | (_, Val::Err(e)) => return Err(e.clone()),
            (Val::Num(x), Val::Num(y)) => s += f(*x, *y),
            _ => {}
        }
    }
    fin(s)
}

/// Trigonometry limit: Excel gives #NUM! for an angle of 2^27 or more.
fn angle(x: f64) -> R<f64> {
    if x.abs() >= 134_217_728.0 {
        return err("#NUM!");
    }
    Ok(x)
}

/// 2^53: whole numbers up to here are exact.
const EXACT: f64 = 9_007_199_254_740_992.0;

fn math(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let one = |f: &dyn Fn(f64) -> R<f64>| -> R<Val> {
        count(args, 1, 1)?;
        fin(f(num(args, 0)?)?)
    };
    let dom = |ok: bool, v: f64| -> R<f64> {
        if ok {
            Ok(v)
        } else {
            err("#NUM!")
        }
    };
    let nonzero = |d: f64| -> R<f64> {
        if d == 0.0 {
            err("#DIV/0!")
        } else {
            Ok(d)
        }
    };
    Some(match name {
        "ACOS" => one(&|x| dom(x.abs() <= 1.0, x.acos())),
        "ACOSH" => one(&|x| dom(x >= 1.0, x.acosh())),
        "ACOT" => one(&|x| Ok(std::f64::consts::FRAC_PI_2 - x.atan())),
        "ACOTH" => one(&|x| dom(x.abs() > 1.0, 0.5 * ((x + 1.0) / (x - 1.0)).ln())),
        "ASIN" => one(&|x| dom(x.abs() <= 1.0, x.asin())),
        "ASINH" => one(&|x| Ok(x.asinh())),
        "ATAN" => one(&|x| Ok(x.atan())),
        "ATANH" => one(&|x| dom(x.abs() < 1.0, x.atanh())),
        "ATAN2" if super::search::rules().odf && matches!(args, [Val::Num(x), Val::Num(y)] if *x == 0.0 && *y == 0.0) => Ok(Val::Num(0.0)),
        "ATAN2" => (|| {
            count(args, 2, 2)?;
            let (x, y) = (num(args, 0)?, num(args, 1)?);
            if x == 0.0 && y == 0.0 {
                return err("#DIV/0!");
            }
            fin(y.atan2(x))
        })(),
        "COS" => one(&|x| Ok(angle(x)?.cos())),
        "SIN" => one(&|x| Ok(angle(x)?.sin())),
        "TAN" => one(&|x| Ok(angle(x)?.tan())),
        "COT" => one(&|x| Ok(1.0 / angle(nonzero(x)?)?.tan())),
        "CSC" => one(&|x| Ok(1.0 / angle(nonzero(x)?)?.sin())),
        "SEC" => one(&|x| Ok(1.0 / angle(x)?.cos())),
        "COSH" => one(&|x| Ok(x.cosh())),
        "SINH" => one(&|x| Ok(x.sinh())),
        "TANH" => one(&|x| Ok(x.tanh())),
        "COTH" => one(&|x| Ok(1.0 / angle(nonzero(x)?)?.tanh())),
        "CSCH" => one(&|x| Ok(1.0 / angle(nonzero(x)?)?.sinh())),
        "SECH" => one(&|x| Ok(1.0 / angle(x)?.cosh())),
        "DEGREES" => one(&|x| Ok(x.to_degrees())),
        "RADIANS" => one(&|x| Ok(x.to_radians())),
        "SQRTPI" => one(&|x| dom(x >= 0.0, (x * std::f64::consts::PI).sqrt())),
        "EVEN" | "ODD" => one(&|x| {
            let mut v = p15(x.abs()).ceil();
            if (v % 2.0 == 0.0) == (name == "ODD") {
                v += 1.0;
            }
            Ok(if x < 0.0 { -v } else { v })
        }),
        "FACT" => one(&|x| {
            let n = x.trunc();
            dom((0.0..=170.0).contains(&n), fact(n))
        }),
        "FACTDOUBLE" => one(&|x| {
            let n = x.trunc();
            if n < 0.0 {
                return err("#NUM!");
            }
            let mut r: f64 = 1.0;
            let mut k = n;
            while k > 1.0 && r.is_finite() {
                r *= k;
                k -= 2.0;
            }
            Ok(r)
        }),
        "COMBIN" | "COMBINA" | "PERMUT" => (|| {
            count(args, 2, 2)?;
            let (n, k) = (num(args, 0)?.trunc(), num(args, 1)?.trunc());
            if n < 0.0 || k < 0.0 {
                return err("#NUM!");
            }
            let n = if name == "COMBINA" {
                if n == 0.0 && k == 0.0 {
                    return Ok(Val::Num(1.0));
                }
                n + k - 1.0
            } else {
                n
            };
            if n < k {
                return err("#NUM!");
            }
            if name == "PERMUT" {
                // PERMUT(0, 0) is 1, as in LibreOffice (Excel's help says a number of 0 is #NUM!).
                let mut r: f64 = 1.0;
                let mut i = 0.0;
                while i < k && r.is_finite() {
                    r *= n - i;
                    i += 1.0;
                }
                return fin(r);
            }
            fin(choose(n, k))
        })(),
        // n^k arrangements of k items from n, items allowed again.
        "PERMUTATIONA" => (|| {
            count(args, 2, 2)?;
            let (n, k) = (num(args, 0)?.trunc(), num(args, 1)?.trunc());
            if n < 0.0 || k < 0.0 {
                return err("#NUM!");
            }
            fin(n.powf(k))
        })(),
        "GCD" | "LCM" => (|| {
            let mut v = Vec::new();
            nums(args, cx, true, &mut v)?;
            let mut acc = if name == "GCD" { 0.0 } else { 1.0 };
            for x in v {
                let x = x.trunc();
                if !(0.0..EXACT).contains(&x) {
                    return err("#NUM!");
                }
                if name == "GCD" {
                    acc = gcd(acc, x);
                } else if x == 0.0 || acc == 0.0 {
                    acc = 0.0;
                } else {
                    acc = acc / gcd(acc, x) * x;
                    if acc >= EXACT {
                        return err("#NUM!");
                    }
                }
            }
            Ok(Val::Num(acc))
        })(),
        "MROUND" => (|| {
            count(args, 2, 2)?;
            let (x, m) = (num(args, 0)?, num(args, 1)?);
            if m == 0.0 || x == 0.0 {
                return Ok(Val::Num(0.0));
            }
            if (x > 0.0) != (m > 0.0) {
                return err("#NUM!");
            }
            fin(p15(x / m).round() * m)
        })(),
        "QUOTIENT" => (|| {
            count(args, 2, 2)?;
            let (x, d) = (num(args, 0)?, num(args, 1)?);
            fin(p15(x / nonzero(d)?).trunc())
        })(),
        "CEILING.MATH" | "FLOOR.MATH" => (|| {
            count(args, 1, 3)?;
            let x = num(args, 0)?;
            let sig = opt(args, 1, 1.0)?.abs();
            let mode = opt(args, 2, 0.0)?;
            if sig == 0.0 || x == 0.0 {
                return Ok(Val::Num(0.0));
            }
            // For a negative number, mode 0 rounds CEILING toward zero and FLOOR away from zero; another mode the other way.
            let up = (name == "CEILING.MATH") == (x > 0.0 || mode == 0.0);
            fin(multiple(x, sig, if up { f64::ceil } else { f64::floor }))
        })(),
        "CEILING.PRECISE" | "ISO.CEILING" | "FLOOR.PRECISE" => (|| {
            count(args, 1, 2)?;
            let x = num(args, 0)?;
            let sig = opt(args, 1, 1.0)?.abs();
            if sig == 0.0 || x == 0.0 {
                return Ok(Val::Num(0.0));
            }
            fin(multiple(x, sig, if name == "FLOOR.PRECISE" { f64::floor } else { f64::ceil }))
        })(),
        // Better versions of base.rs functions: base cuts ROUND's number * 10^digits to the i32 range (ROUND(2.966, 12) gave
        // 0.002147483647), and snaps values within 1e-9 of an integer (INT(0.9999999999) is 0 in Excel); Excel rounds at 15
        // significant digits.
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => (|| {
            count(args, 1, 2)?;
            let x = num(args, 0)?;
            let d = opt(args, 1, 0.0)?;
            let mode = match name {
                "ROUND" => Mode::Near,
                "ROUNDUP" => Mode::Away,
                _ => Mode::Zero,
            };
            fin(round_to(x, d, mode))
        })(),
        "INT" => one(&|x| Ok(p15(x).floor())),
        // Base gives 0 for FLOOR(x, 0); Excel gives #DIV/0!.
        "CEILING" | "FLOOR" => (|| {
            count(args, 1, 2)?;
            let (x, sig) = (num(args, 0)?, opt(args, 1, 1.0)?);
            if sig == 0.0 {
                return if name == "FLOOR" && x != 0.0 { err("#DIV/0!") } else { Ok(Val::Num(0.0)) };
            }
            if x > 0.0 && sig < 0.0 {
                return err("#NUM!");
            }
            fin(multiple(x, sig, if name == "CEILING" { f64::ceil } else { f64::floor }))
        })(),
        // Base counts only numbers in typed arguments too (SUM(TRUE, "2") is 3 in Excel) and gives 1 for a PRODUCT of no numbers.
        "SUM" | "PRODUCT" | "SUMSQ" => (|| {
            let mut v = Vec::new();
            nums(args, cx, false, &mut v)?;
            fin(match name {
                "SUM" => v.iter().sum(),
                "SUMSQ" => v.iter().map(|x| x * x).sum(),
                _ if v.is_empty() => 0.0,
                _ => v.iter().product(),
            })
        })(),
        "SUMX2MY2" => sum_pairs(args, |x, y| x * x - y * y),
        "SUMX2PY2" => sum_pairs(args, |x, y| x * x + y * y),
        "SUMXMY2" => sum_pairs(args, |x, y| (x - y) * (x - y)),
        "SERIESSUM" => (|| {
            count(args, 4, 4)?;
            let (x, n, m) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            let range = matches!(args[3], Val::Grid(_));
            let mut s = 0.0;
            for (i, c) in cells(&args[3]).iter().enumerate() {
                let a = match c {
                    Val::Num(a) => *a,
                    Val::Err(e) => return Err(e.clone()),
                    _ if !range => Parser::num(c)?,
                    _ => return err("#VALUE!"),
                };
                s += a * crate::parser::power(x, n + i as f64 * m)?;
            }
            fin(s)
        })(),
        "MULTINOMIAL" => (|| {
            let mut v = Vec::new();
            nums(args, cx, false, &mut v)?;
            let (mut total, mut r) = (0.0, 1.0);
            for x in v {
                let x = x.trunc();
                if x < 0.0 {
                    return err("#NUM!");
                }
                total += x;
                if total > 1e7 {
                    return err("#NUM!");
                }
                r *= choose(total, x);
            }
            fin(r)
        })(),
        "ROUNDSIG" => (|| {
            count(args, 2, 2)?;
            let (x, d) = (num(args, 0)?, num(args, 1)?.floor());
            if d < 1.0 {
                return err("#VALUE!");
            }
            // The digits as text give the nearest number with that many digits.
            fin(if d > 16.0 { x } else { format!("{x:.*e}", d as usize - 1).parse().unwrap_or(x) })
        })(),
        "RAND" | "RAND.NV" => (|| {
            count(args, 0, 0)?;
            Ok(Val::Num(random()))
        })(),
        "RANDBETWEEN" | "RANDBETWEEN.NV" => (|| {
            count(args, 2, 2)?;
            let (lo, hi) = (num(args, 0)?.ceil(), num(args, 1)?.floor());
            if lo > hi {
                return err("#NUM!");
            }
            fin(lo + (random() * (hi - lo + 1.0)).floor().min(hi - lo))
        })(),
        "ROMAN" => (|| {
            count(args, 1, 2)?;
            let n = num(args, 0)?.trunc();
            let form = match args.get(1) {
                None => 0.0,
                Some(Val::Bool(true)) => 0.0,
                Some(Val::Bool(false)) => 4.0,
                Some(v) => Parser::num(v)?.trunc(),
            };
            if !(0.0..=3999.0).contains(&n) || !(0.0..=4.0).contains(&form) {
                return err("#VALUE!");
            }
            Ok(Val::Text(roman(n as u32, form as u32)))
        })(),
        "ARABIC" => (|| {
            count(args, 1, 1)?;
            Ok(Val::Num(arabic(&Parser::text(&args[0])?)?))
        })(),
        "BASE" => (|| {
            count(args, 2, 3)?;
            let n = num(args, 0)?.trunc();
            let radix = num(args, 1)?.trunc();
            let min = opt(args, 2, 0.0)?.trunc();
            if !(0.0..EXACT).contains(&n) || !(2.0..=36.0).contains(&radix) || !(0.0..=255.0).contains(&min) {
                return err("#NUM!");
            }
            let s = eng::digits(n as u64, radix as u64);
            Ok(Val::Text(format!("{s:0>w$}", w = min as usize)))
        })(),
        "DECIMAL" => (|| {
            count(args, 2, 2)?;
            let t = Parser::text(&args[0])?;
            let radix = num(args, 1)?.trunc();
            if !(2.0..=36.0).contains(&radix) {
                return err("#NUM!");
            }
            if t.chars().count() > 255 {
                return err("#VALUE!");
            }
            let mut v = 0.0;
            for ch in t.chars() {
                match ch.to_digit(36) {
                    Some(d) if (d as f64) < radix => v = v * radix + d as f64,
                    _ => return err("#NUM!"),
                }
            }
            if v >= EXACT {
                return err("#NUM!");
            }
            Ok(Val::Num(v))
        })(),
        _ => return None,
    })
}
