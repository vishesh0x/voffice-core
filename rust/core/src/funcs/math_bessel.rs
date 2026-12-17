//! The Bessel functions of whole order: J and I by Miller's backward recurrence, Y from the J values by Neumann's series, K by
//! Excel's polynomial approximations and then a forward recurrence.

use super::super::base::err;
use crate::parser::R;

const EULER: f64 = 0.577_215_664_901_532_9;

/// Values within this size are rescaled during a recurrence so that they do not overflow.
const BIG: f64 = 1e250;

/// J_0(x) .. J_m(x) for x > 0 by Miller's backward recurrence, normalized by J_0 + 2 (J_2 + J_4 + ...) = 1. `m` is chosen so that
/// orders up to `n` are exact to double precision.
fn j_all(x: f64, n: u32) -> Vec<f64> {
    let top = (n as f64).max(x);
    let mut m = (top + 30.0 + 10.0 * top.sqrt()) as usize;
    m += m % 2;
    let mut v = vec![0.0; m + 2];
    v[m] = 1e-300;
    for k in (1..=m).rev() {
        v[k - 1] = 2.0 * k as f64 / x * v[k] - v[k + 1];
        if v[k - 1].abs() > BIG {
            for t in &mut v[k - 1..] {
                *t /= BIG;
            }
        }
    }
    let mut s = v[0];
    for k in (2..=m).step_by(2) {
        s += 2.0 * v[k];
    }
    v.truncate(m + 1);
    for t in &mut v {
        *t /= s;
    }
    v
}

/// J_n(x).
pub(super) fn j(x: f64, n: u32) -> R<f64> {
    if x == 0.0 {
        return Ok(if n == 0 { 1.0 } else { 0.0 });
    }
    let r = j_all(x.abs(), n)[n as usize];
    Ok(if x < 0.0 && n % 2 == 1 { -r } else { r })
}

/// Y_n(x) for x > 0: Y_0 and Y_1 by Neumann's series in the J values (Y_1 is minus the derivative of Y_0), then Y_{k+1} =
/// (2k/x) Y_k - Y_{k-1}, which is stable upward.
pub(super) fn y(x: f64, n: u32) -> R<f64> {
    if x <= 0.0 {
        return err("#NUM!");
    }
    let jv = j_all(x, 1);
    let m = jv.len() - 1;
    let l = (x / 2.0).ln() + EULER;
    let (mut s0, mut s1) = (0.0, 0.0);
    let mut k = 1;
    while 2 * k <= m {
        let sign = if k % 2 == 1 { -1.0 } else { 1.0 };
        s0 += sign * jv[2 * k] / k as f64;
        let next = jv.get(2 * k + 1).copied().unwrap_or(0.0);
        s1 += sign * (jv[2 * k - 1] - next) / k as f64;
        k += 1;
    }
    let c = 2.0 / std::f64::consts::PI;
    let y0 = c * (l * jv[0] - 2.0 * s0);
    let y1 = c * (l * jv[1] - jv[0] / x + s1);
    up(x, n, y0, y1, -1.0)
}

/// The forward recurrence f_{k+1} = (2k/x) f_k + sign f_{k-1} from f_0, f_1 (Y: sign -1; K: sign +1).
fn up(x: f64, n: u32, f0: f64, f1: f64, sign: f64) -> R<f64> {
    if n == 0 {
        return Ok(f0);
    }
    let (mut a, mut b) = (f0, f1);
    for k in 1..n {
        let c = 2.0 * k as f64 / x * b + sign * a;
        a = b;
        b = c;
        if !b.is_finite() {
            return err("#NUM!");
        }
    }
    Ok(b)
}

/// I_n(x): Miller's backward recurrence, normalized by I_0 + 2 (I_1 + I_2 + ...) = e^x.
pub(super) fn i(x: f64, n: u32) -> R<f64> {
    if x == 0.0 {
        return Ok(if n == 0 { 1.0 } else { 0.0 });
    }
    let a = x.abs();
    let mut m = (n as f64 + 30.0 + 10.0 * a.sqrt()) as usize;
    m = m.max(n as usize + 2);
    let (mut hi, mut cur) = (0.0, 1e-300);
    let (mut s, mut at_n) = (0.0, 0.0);
    for k in (1..=m).rev() {
        let lo = 2.0 * k as f64 / a * cur + hi;
        hi = cur;
        cur = lo;
        // `hi` is now I_k, `cur` I_{k-1} (unnormalized).
        s += 2.0 * hi;
        if k == n as usize {
            at_n = hi;
        }
        if cur.abs() > BIG {
            cur /= BIG;
            hi /= BIG;
            s /= BIG;
            at_n /= BIG;
        }
    }
    s += cur;
    if n == 0 {
        at_n = cur;
    }
    // I_n = at_n / s * e^a, done in logarithms so that a large x overflows only when the result does.
    if at_n == 0.0 {
        return Ok(0.0);
    }
    let r = ((at_n / s).abs().ln() + a).exp();
    if !r.is_finite() {
        return err("#NUM!");
    }
    Ok(if x < 0.0 && n % 2 == 1 { -r } else { r })
}

/// K_n(x) for x > 0: K_0 and K_1 by the polynomial approximations of Abramowitz and Stegun (9.8.5 to 9.8.8), good to about
/// 1e-7, then K_{k+1} = (2k/x) K_k + K_{k-1}. Excel uses these approximations: its BESSELK(1.5, 1) is 0.277387804, where the exact
/// value is 0.2773878005 (LibreOffice gives the same as Excel).
pub(super) fn k(x: f64, n: u32) -> R<f64> {
    if x <= 0.0 {
        return err("#NUM!");
    }
    let (k0, k1) = if x <= 2.0 {
        let h = x / 2.0;
        let t = h * h;
        let k0 = -h.ln() * i(x, 0)?
            + (-0.577_215_66
                + t * (0.422_784_20 + t * (0.230_697_56 + t * (0.034_885_90 + t * (0.002_626_98 + t * (0.000_107_50 + t * 0.000_007_4))))));
        let k1 = h.ln() * i(x, 1)?
            + (1.0
                + t * (0.154_431_44
                    + t * (-0.672_785_79 + t * (-0.181_568_97 + t * (-0.019_194_02 + t * (-0.001_104_04 + t * -0.000_046_86))))))
                / x;
        (k0, k1)
    } else {
        let t = 2.0 / x;
        let e = (-x).exp() / x.sqrt();
        let k0 = e
            * (1.253_314_14
                + t * (-0.078_323_58
                    + t * (0.021_895_68 + t * (-0.010_624_46 + t * (0.005_878_72 + t * (-0.002_515_40 + t * 0.000_532_08))))));
        let k1 = e
            * (1.253_314_14
                + t * (0.234_986_19
                    + t * (-0.036_556_20 + t * (0.015_042_68 + t * (-0.007_803_53 + t * (0.003_256_14 + t * -0.000_682_45))))));
        (k0, k1)
    };
    up(x, n, k0, k1, 1.0)
}
