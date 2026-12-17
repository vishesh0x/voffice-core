//! Special functions and probability distributions for `stat.rs`: log-gamma, the regularized incomplete gamma and beta functions
//! (their power terms by Loader's saddle-point method, as in R's nmath, so that large parameters keep full precision), the normal,
//! t, chi-squared, F, gamma and beta distributions, and their inverses (bracketed Newton steps with an iteration limit).

use std::f64::consts::PI;

/// ln(sqrt(2π)).
const LN_SQRT_2PI: f64 = 0.918_938_533_204_672_8;
const EPS: f64 = f64::EPSILON;

/// The Stirling series 1/(12n) - 1/(360n³) + ... (five terms), the error of Stirling's formula for ln Γ(n) and ln n!.
fn stirling_series(n: f64) -> f64 {
    const S0: f64 = 1.0 / 12.0;
    const S1: f64 = 1.0 / 360.0;
    const S2: f64 = 1.0 / 1260.0;
    const S3: f64 = 1.0 / 1680.0;
    const S4: f64 = 1.0 / 1188.0;
    let nn = n * n;
    (S0 - (S1 - (S2 - (S3 - S4 / nn) / nn) / nn) / nn) / n
}

/// ln Γ(x) for x > 0 (exact for small whole numbers, Lanczos below 15, Stirling above).
pub(super) fn lgamma(x: f64) -> f64 {
    if x == x.floor() && (1.0..=20.0).contains(&x) {
        let mut f = 1.0;
        let mut k = 2.0;
        while k < x {
            f *= k;
            k += 1.0;
        }
        return f.ln();
    }
    if x >= 15.0 {
        return (x - 0.5) * x.ln() - x + LN_SQRT_2PI + stirling_series(x);
    }
    if x < 0.5 {
        // Reflection: Γ(x) Γ(1 - x) = π / sin(πx).
        return (PI / (PI * x).sin().abs()).ln() - lgamma(1.0 - x);
    }
    let (t, a) = lanczos(x);
    LN_SQRT_2PI + (x - 0.5) * t.ln() - t + a.ln()
}

/// Lanczos' approximation (g = 7, nine terms) for x >= 0.5: Γ(x) = sqrt(2π) t^(x - 1/2) e^-t a, with t and a returned.
fn lanczos(x: f64) -> (f64, f64) {
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let z = x - 1.0;
    let mut a = C[0];
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (z + i as f64);
    }
    (z + 7.5, a)
}

/// Γ(x); None at 0, the negative whole numbers and on overflow.
pub(super) fn gamma(x: f64) -> Option<f64> {
    if x == x.floor() && x <= 0.0 {
        return None;
    }
    let v = if x == x.floor() && x <= 171.0 {
        let mut f = 1.0;
        let mut k = 2.0;
        while k < x {
            f *= k;
            k += 1.0;
        }
        f
    } else if x > 0.0 {
        lgamma(x).exp()
    } else {
        PI / ((PI * x).sin() * gamma(1.0 - x)?)
    };
    if v.is_finite() { Some(v) } else { None }
}

/// ln B(a, b).
pub(super) fn lbeta(a: f64, b: f64) -> f64 {
    lgamma(a) + lgamma(b) - lgamma(a + b)
}

/// stirlerr(n) = ln n! - ln(sqrt(2πn) (n/e)^n), for n >= 0.
fn stirlerr(n: f64) -> f64 {
    if n <= 15.0 {
        if n == 0.0 {
            return 0.0;
        }
        return lgamma(n + 1.0) - (n + 0.5) * n.ln() + n - LN_SQRT_2PI;
    }
    stirling_series(n)
}

/// bd0(x, np) = x ln(x / np) + np - x, without cancellation when x is near np (Loader).
fn bd0(x: f64, np: f64) -> f64 {
    if x == 0.0 {
        return np;
    }
    if (x - np).abs() < 0.1 * (x + np) {
        let v = (x - np) / (x + np);
        let mut s = (x - np) * v;
        let mut ej = 2.0 * x * v;
        let v2 = v * v;
        for j in 1..1000 {
            ej *= v2;
            let s1 = s + ej / (2 * j + 1) as f64;
            if s1 == s {
                return s1;
            }
            s = s1;
        }
        return s;
    }
    x * (x / np).ln() + np - x
}

/// λ^x e^-λ / Γ(x + 1) for real x >= 0 (the Poisson probability, and the power term of the incomplete gamma function).
pub(super) fn dpois_raw(x: f64, lambda: f64) -> f64 {
    if lambda == 0.0 {
        return if x == 0.0 { 1.0 } else { 0.0 };
    }
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return (-lambda).exp();
    }
    if !lambda.is_finite() {
        return 0.0;
    }
    (-stirlerr(x) - bd0(x, lambda)).exp() / (2.0 * PI * x).sqrt()
}

/// C(n, x) p^x q^(n - x) for real 0 <= x <= n, with q = 1 - p given separately (Loader).
pub(super) fn dbinom_raw(x: f64, n: f64, p: f64, q: f64) -> f64 {
    if p == 0.0 {
        return if x == 0.0 { 1.0 } else { 0.0 };
    }
    if q == 0.0 {
        return if x == n { 1.0 } else { 0.0 };
    }
    if x == 0.0 {
        if n == 0.0 {
            return 1.0;
        }
        let lc = if p < 0.1 { -bd0(n, n * q) - n * p } else { n * q.ln() };
        return lc.exp();
    }
    if x == n {
        let lc = if q < 0.1 { -bd0(n, n * p) - n * q } else { n * p.ln() };
        return lc.exp();
    }
    if x < 0.0 || x > n {
        return 0.0;
    }
    let lc = stirlerr(n) - stirlerr(x) - stirlerr(n - x) - bd0(x, n * p) - bd0(n - x, n * q);
    let lf = (2.0 * PI).ln() + x.ln() + (-x / n).ln_1p();
    (lc - 0.5 * lf).exp()
}

/// The regularized incomplete gamma functions (P(a, x), Q(a, x)), each computed directly (not as 1 - the other) where it is small.
pub(super) fn inc_gamma(a: f64, x: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    if x < a + 1.0 {
        // Series: P = x^a e^-x / Γ(a + 1) Σ x^n / ((a + 1)...(a + n)).
        let (mut sum, mut term, mut ap) = (1.0, 1.0, a);
        for _ in 0..2_000_000 {
            ap += 1.0;
            term *= x / ap;
            sum += term;
            if term < sum * EPS * 0.5 {
                break;
            }
        }
        let p = (dpois_raw(a, x) * sum).min(1.0);
        (p, 1.0 - p)
    } else {
        // Continued fraction (modified Lentz): Q = x^a e^-x / Γ(a) / (x + 1 - a - 1(1 - a) / (x + 3 - a - ...)).
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..2_000_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < tiny {
                d = tiny;
            }
            c = b + an / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() <= EPS {
                break;
            }
        }
        let q = (a * dpois_raw(a, x) * h).min(1.0);
        (1.0 - q, q)
    }
}

/// x^a y^b / B(a, b) with y = 1 - x, by way of `dbinom_raw` (R's choice too).
fn beta_power(a: f64, b: f64, x: f64, y: f64) -> f64 {
    dbinom_raw(a, a + b, x, y) * (a * b / (a + b))
}

/// The continued fraction of the incomplete beta function (Numerical Recipes' betacf, modified Lentz).
fn betacf(a: f64, b: f64, x: f64) -> f64 {
    let tiny = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < tiny {
        d = tiny;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..2_000_000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = 1.0 + aa / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = 1.0 + aa / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() <= EPS {
            break;
        }
    }
    h
}

/// The regularized incomplete beta function (I_x(a, b), 1 - I_x(a, b)), with y = 1 - x given separately for precision.
pub(super) fn inc_beta(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if y <= 0.0 {
        return (1.0, 0.0);
    }
    if x < (a + 1.0) / (a + b + 2.0) {
        let i = (beta_power(a, b, x, y) * betacf(a, b, x) / a).min(1.0);
        (i, 1.0 - i)
    } else {
        let j = (beta_power(b, a, y, x) * betacf(b, a, y) / b).min(1.0);
        (1.0 - j, j)
    }
}

/// The normal density at z.
pub(super) fn norm_pdf(z: f64) -> f64 {
    (-0.5 * z * z).exp() / (2.0 * PI).sqrt()
}

/// Φ(z), the standard normal distribution: erfc(-z/√2)/2 with erfc(t) = Q(1/2, t²).
pub(super) fn norm_cdf(z: f64) -> f64 {
    if z.is_nan() {
        return z;
    }
    let t2 = 0.5 * z * z;
    let (p, q) = inc_gamma(0.5, t2);
    if z < 0.0 { 0.5 * q } else { 0.5 + 0.5 * p }
}

/// The inverse of Φ for 0 < p < 1: Acklam's rational approximation, then Halley steps on the exact Φ.
pub(super) fn norm_inv(p: f64) -> f64 {
    if p > 0.5 {
        return -norm_inv(1.0 - p);
    }
    if p == 0.5 {
        return 0.0;
    }
    const A: [f64; 6] = [-39.696_830_286_653_76, 220.946_098_424_520_5, -275.928_510_446_968_7, 138.357_751_867_269, -30.664_798_066_147_16, 2.506_628_277_459_239];
    const B: [f64; 5] = [-54.476_098_798_224_06, 161.585_836_858_040_9, -155.698_979_859_886_6, 66.801_311_887_719_72, -13.280_681_552_885_72];
    const C: [f64; 6] = [-0.007_784_894_002_430_293, -0.322_396_458_041_136_5, -2.400_758_277_161_838, -2.549_732_539_343_734, 4.374_664_141_464_968, 2.938_163_982_698_783];
    const D: [f64; 4] = [0.007_784_695_709_041_462, 0.322_467_129_070_039_8, 2.445_134_137_142_996, 3.754_408_661_907_416];
    let mut x = if p < 0.02425 {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5]) / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    };
    for _ in 0..3 {
        let e = norm_cdf(x) - p;
        let u = e * (2.0 * PI).sqrt() * (0.5 * x * x).exp();
        let nx = x - u / (1.0 + x * u / 2.0);
        if !nx.is_finite() {
            break;
        }
        let done = (nx - x).abs() <= EPS * x.abs();
        x = nx;
        if done {
            break;
        }
    }
    x
}

/// The density of Student's t with n degrees of freedom (R's dt, without cancellation for large n).
pub(super) fn t_pdf(x: f64, n: f64) -> f64 {
    let t = -bd0(n / 2.0, (n + 1.0) / 2.0) + stirlerr((n + 1.0) / 2.0) - stirlerr(n / 2.0);
    let x2n = x * x / n;
    let (l_x2n, u, large) = if x2n > 1.0 / EPS {
        let l = x.abs().ln() - n.ln() / 2.0;
        (l, n * l, true)
    } else if x2n > 0.2 {
        let l = (1.0 + x2n).ln() / 2.0;
        (l, n * l, false)
    } else {
        (x2n.ln_1p() / 2.0, -bd0(n / 2.0, (n + x * x) / 2.0) + x * x / 2.0, false)
    };
    let i_sqrt = if large { n.sqrt() / x.abs() } else { (-l_x2n).exp() };
    (t - u).exp() / (2.0 * PI).sqrt() * i_sqrt
}

/// Student's t distribution: (P(T <= x), P(T > x)).
pub(super) fn t_cdf(x: f64, n: f64) -> (f64, f64) {
    if x == 0.0 {
        return (0.5, 0.5);
    }
    let d = n + x * x;
    // i = P(|T| > |x|).
    let (i, _) = inc_beta(n / 2.0, 0.5, n / d, x * x / d);
    if x > 0.0 { (1.0 - i / 2.0, i / 2.0) } else { (i / 2.0, 1.0 - i / 2.0) }
}

/// The t with P(|T| > t) = p, for 0 < p <= 1.
pub(super) fn t_inv_2t(p: f64, n: f64) -> Option<f64> {
    if p >= 1.0 {
        return Some(0.0);
    }
    let (x, y) = inv_beta(n / 2.0, 0.5, p, 1.0 - p)?;
    Some((n * y / x).sqrt())
}

/// The gamma density with shape a and scale 1 (R's dgamma).
pub(super) fn gamma_pdf(x: f64, a: f64) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if a < 1.0 {
            f64::INFINITY
        } else if a > 1.0 {
            0.0
        } else {
            1.0
        };
    }
    if a < 1.0 { dpois_raw(a, x) * a / x } else { dpois_raw(a - 1.0, x) }
}

/// The beta density at x (y = 1 - x).
pub(super) fn beta_pdf(x: f64, y: f64, a: f64, b: f64) -> f64 {
    if x < 0.0 || y < 0.0 {
        return 0.0;
    }
    if a >= 1.0 && b >= 1.0 {
        return (a + b - 1.0) * dbinom_raw(a - 1.0, a + b - 2.0, x, y);
    }
    if x == 0.0 || y == 0.0 {
        return f64::INFINITY;
    }
    let ly = if x < 0.5 { (-x).ln_1p() } else { y.ln() };
    ((a - 1.0) * x.ln() + (b - 1.0) * ly - lbeta(a, b)).exp()
}

/// The F density with m and n degrees of freedom (R's df).
pub(super) fn f_pdf(x: f64, m: f64, n: f64) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if m > 2.0 {
            0.0
        } else if m == 2.0 {
            1.0
        } else {
            f64::INFINITY
        };
    }
    let f = 1.0 / (n + x * m);
    let q = n * f;
    let p = x * m * f;
    if m >= 2.0 {
        m * q / 2.0 * dbinom_raw((m - 2.0) / 2.0, (m + n - 2.0) / 2.0, p, q)
    } else {
        m * m * q / (2.0 * p * (m + n)) * dbinom_raw(m / 2.0, (m + n) / 2.0, p, q)
    }
}

/// The F distribution: (P(F <= x), P(F > x)).
pub(super) fn f_cdf(x: f64, m: f64, n: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    let d = m * x + n;
    inc_beta(m / 2.0, n / 2.0, m * x / d, n / d)
}

/// The root of an increasing function `f` (giving its value and slope) between `lo` and `hi`, from `x`: Newton steps, falling back
/// to bisection (by halves of the decade span near 0, or doubling toward an open upper end) when a step leaves the bracket. None when
/// it does not converge in 1000 steps.
fn solve(f: impl Fn(f64) -> (f64, f64), mut lo: f64, mut hi: f64, mut x: f64) -> Option<f64> {
    for _ in 0..1000 {
        let (g, d) = f(x);
        if g == 0.0 {
            return Some(x);
        }
        if g.is_nan() {
            return None;
        }
        if g < 0.0 {
            lo = x;
        } else {
            hi = x;
        }
        if hi.is_finite() && hi - lo <= 2.0 * EPS * hi.abs().max(lo.abs()) {
            return Some(x);
        }
        let mut nx = x - g / d;
        if !(nx > lo && nx < hi) {
            nx = if hi.is_infinite() {
                if x > 0.0 { x * 4.0 } else { 1.0 }
            } else if lo > 0.0 && hi > 4.0 * lo {
                (lo * hi).sqrt()
            } else if lo <= 0.0 && hi > 0.0 && lo == 0.0 {
                hi / 16.0
            } else {
                0.5 * (lo + hi)
            };
        }
        if (nx - x).abs() <= 2.0 * EPS * nx.abs() {
            return Some(nx);
        }
        x = nx;
    }
    None
}

/// The x with P(a, x) = p (and Q(a, x) = q = 1 - p, given separately for precision), for the gamma distribution with scale 1.
pub(super) fn inv_gamma(a: f64, p: f64, q: f64) -> Option<f64> {
    if p <= 0.0 {
        return Some(0.0);
    }
    if q <= 0.0 {
        return None;
    }
    let lower = p <= q;
    let f = |x: f64| {
        let (pp, qq) = inc_gamma(a, x);
        let d = gamma_pdf(x, a);
        if lower { (pp - p, d) } else { (q - qq, d) }
    };
    // Wilson-Hilferty, or the small-x form P ≈ x^a / Γ(a + 1) when that fails.
    let z = if lower { norm_inv(p) } else { -norm_inv(q) };
    let w = 1.0 - 1.0 / (9.0 * a) + z / (3.0 * a.sqrt());
    let small = ((p.ln() + lgamma(a + 1.0)) / a).exp();
    let mut x0 = a * w * w * w;
    if !(x0 > 0.0) || !x0.is_finite() || (a < 1.0 && lower) {
        x0 = small;
    }
    if !(x0 > 0.0) || !x0.is_finite() {
        x0 = a.max(1e-300);
    }
    solve(f, 0.0, f64::INFINITY, x0)
}

/// The (x, 1 - x) with I_x(a, b) = p (and 1 - I = q = 1 - p, given separately for precision). The solver works on whichever of x
/// and 1 - x is at most 1/2, so that the small one keeps its full relative precision.
pub(super) fn inv_beta(a: f64, b: f64, p: f64, q: f64) -> Option<(f64, f64)> {
    if p <= 0.0 {
        return Some((0.0, 1.0));
    }
    if q <= 0.0 {
        return Some((1.0, 0.0));
    }
    if inc_beta(a, b, 0.5, 0.5).0 < p {
        // The root is above 1/2: solve I_y(b, a) = q for y = 1 - x.
        let y = inv_beta_low(b, a, q, p)?;
        return Some((1.0 - y, y));
    }
    let x = inv_beta_low(a, b, p, q)?;
    Some((x, 1.0 - x))
}

/// The x in (0, 1/2] with I_x(a, b) = p.
fn inv_beta_low(a: f64, b: f64, p: f64, q: f64) -> Option<f64> {
    let lower = p <= q;
    let f = |x: f64| {
        let y = 1.0 - x;
        let (i, j) = inc_beta(a, b, x, y);
        let d = beta_pdf(x, y, a, b);
        if lower { (i - p, d) } else { (q - j, d) }
    };
    let mut x0 = (a / (a + b)).min(0.25);
    if lower {
        // I_x(a, b) ≈ x^a / (a B(a, b)) for small x.
        let small = ((p.ln() + a.ln() + lbeta(a, b)) / a).exp();
        if small > 0.0 && small < x0 {
            x0 = small;
        }
    }
    solve(f, 0.0, 0.5, x0)
}
