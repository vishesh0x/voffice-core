//! The probability distributions (density, distribution and inverse), the hypothesis tests (T.TEST, CHISQ.TEST, F.TEST, Z.TEST)
//! and the single-value helpers FISHER, FISHERINV, PHI, GAUSS and GAMMA, for `stat.rs`. Degrees of freedom and counts are cut to
//! whole numbers, as in Excel.

use super::dist::*;
use super::{arg, mean, num, opt_num};
use crate::funcs::base::{boolean, err, grid};
use crate::parser::{Val, R};

pub(super) fn call(name: &str, args: &[Val]) -> Option<R<Val>> {
    let f: fn(&[Val]) -> R<f64> = match name {
        "NORM.DIST" | "NORMDIST" => norm_dist,
        "NORM.INV" | "NORMINV" => |a| {
            let (p, m, s) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            if p <= 0.0 || p >= 1.0 || s <= 0.0 {
                return err("#NUM!");
            }
            Ok(m + s * norm_inv(p))
        },
        "NORM.S.DIST" => |a| {
            let (z, c) = (num(a, 0)?, cumulative(a, 1)?);
            Ok(if c { norm_cdf(z) } else { norm_pdf(z) })
        },
        "NORMSDIST" => |a| Ok(norm_cdf(num(a, 0)?)),
        "NORM.S.INV" | "NORMSINV" => |a| {
            let p = num(a, 0)?;
            if p <= 0.0 || p >= 1.0 {
                return err("#NUM!");
            }
            Ok(norm_inv(p))
        },
        "LOGNORM.DIST" | "LOGNORMDIST" => |a| {
            let (x, m, s) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            let c = a.len() < 4 || cumulative(a, 3)?;
            if x <= 0.0 || s <= 0.0 {
                return err("#NUM!");
            }
            let z = (x.ln() - m) / s;
            Ok(if c { norm_cdf(z) } else { norm_pdf(z) / (x * s) })
        },
        "LOGNORM.INV" | "LOGINV" => |a| {
            let (p, m, s) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            if p <= 0.0 || p >= 1.0 || s <= 0.0 {
                return err("#NUM!");
            }
            Ok((m + s * norm_inv(p)).exp())
        },
        "T.DIST" => |a| {
            let (x, n, c) = (num(a, 0)?, df(a, 1)?, cumulative(a, 2)?);
            if n < 1.0 {
                return err("#NUM!");
            }
            Ok(if c { t_cdf(x, n).0 } else { t_pdf(x, n) })
        },
        "T.DIST.2T" => |a| {
            let (x, n) = (num(a, 0)?, df(a, 1)?);
            if x < 0.0 || n < 1.0 {
                return err("#NUM!");
            }
            Ok((2.0 * t_cdf(x, n).1).min(1.0))
        },
        "T.DIST.RT" => |a| {
            let (x, n) = (num(a, 0)?, df(a, 1)?);
            if n < 1.0 {
                return err("#NUM!");
            }
            Ok(t_cdf(x, n).1)
        },
        "TDIST" => |a| {
            let (x, n, tails) = (num(a, 0)?, df(a, 1)?, num(a, 2)?.trunc());
            if x < 0.0 || n < 1.0 || !(tails == 1.0 || tails == 2.0) {
                return err("#NUM!");
            }
            Ok((tails * t_cdf(x, n).1).min(1.0))
        },
        "T.INV" => |a| {
            let (p, n) = (num(a, 0)?, df(a, 1)?);
            if p <= 0.0 || p >= 1.0 || n < 1.0 {
                return err("#NUM!");
            }
            if p == 0.5 {
                return Ok(0.0);
            }
            let t = t_inv_2t(2.0 * p.min(1.0 - p), n).ok_or("#NUM!")?;
            Ok(if p < 0.5 { -t } else { t })
        },
        "T.INV.2T" | "TINV" => |a| {
            let (p, n) = (num(a, 0)?, df(a, 1)?);
            if p <= 0.0 || p > 1.0 || n < 1.0 {
                return err("#NUM!");
            }
            Ok(t_inv_2t(p, n).ok_or("#NUM!")?)
        },
        "CHISQ.DIST" => |a| {
            // CHISQDIST of OpenDocument needs no third argument.
            let (x, n, c) = (num(a, 0)?, df(a, 1)?, if a.len() == 2 { true } else { cumulative(a, 2)? });
            chi_check(x, n)?;
            Ok(if c { inc_gamma(n / 2.0, x / 2.0).0 } else { gamma_pdf(x / 2.0, n / 2.0) / 2.0 })
        },
        "CHISQ.DIST.RT" | "CHIDIST" => |a| {
            let (x, n) = (num(a, 0)?, df(a, 1)?);
            chi_check(x, n)?;
            Ok(inc_gamma(n / 2.0, x / 2.0).1)
        },
        "CHISQ.INV" => |a| {
            let (p, n) = (num(a, 0)?, df(a, 1)?);
            chi_check(p, n)?;
            if p > 1.0 {
                return err("#NUM!");
            }
            Ok(2.0 * inv_gamma(n / 2.0, p, 1.0 - p).ok_or("#NUM!")?)
        },
        "CHISQ.INV.RT" | "CHIINV" => |a| {
            let (p, n) = (num(a, 0)?, df(a, 1)?);
            chi_check(p, n)?;
            if p > 1.0 {
                return err("#NUM!");
            }
            Ok(2.0 * inv_gamma(n / 2.0, 1.0 - p, p).ok_or("#NUM!")?)
        },
        "F.DIST" => |a| {
            let (x, m, n, c) = (num(a, 0)?, df(a, 1)?, df(a, 2)?, cumulative(a, 3)?);
            f_check(x, m, n)?;
            Ok(if c { f_cdf(x, m, n).0 } else { f_pdf(x, m, n) })
        },
        "F.DIST.RT" | "FDIST" => |a| {
            let (x, m, n) = (num(a, 0)?, df(a, 1)?, df(a, 2)?);
            f_check(x, m, n)?;
            Ok(f_cdf(x, m, n).1)
        },
        "F.INV" => |a| f_inv(a, false),
        "F.INV.RT" | "FINV" => |a| f_inv(a, true),
        "BINOM.DIST" | "BINOMDIST" => |a| {
            let (k, n, p, c) = (num(a, 0)?.trunc(), num(a, 1)?.trunc(), num(a, 2)?, cumulative(a, 3)?);
            if k < 0.0 || k > n || !(0.0..=1.0).contains(&p) {
                return err("#NUM!");
            }
            Ok(if c { binom_cdf(k, n, p) } else { dbinom_raw(k, n, p, 1.0 - p) })
        },
        "BINOM.DIST.RANGE" => |a| {
            let (n, p, s) = (num(a, 0)?.trunc(), num(a, 1)?, num(a, 2)?.trunc());
            let s2 = opt_num(a, 3, s)?.trunc();
            if n < 0.0 || !(0.0..=1.0).contains(&p) || s < 0.0 || s > n || s2 < s || s2 > n {
                return err("#NUM!");
            }
            if s2 - s < 1000.0 {
                let mut sum = 0.0;
                let mut k = s;
                while k <= s2 {
                    sum += dbinom_raw(k, n, p, 1.0 - p);
                    k += 1.0;
                }
                return Ok(sum.min(1.0));
            }
            let below = if s > 0.0 { binom_cdf(s - 1.0, n, p) } else { 0.0 };
            Ok((binom_cdf(s2, n, p) - below).max(0.0))
        },
        "BINOM.INV" | "CRITBINOM" => |a| {
            let (n, p, alpha) = (num(a, 0)?.trunc(), num(a, 1)?, num(a, 2)?);
            if n < 0.0 || !(0.0..=1.0).contains(&p) || !(0.0..=1.0).contains(&alpha) {
                return err("#NUM!");
            }
            // The smallest k with P(X <= k) >= alpha, by halving [0, n].
            let (mut lo, mut hi) = (0.0f64, n);
            while lo < hi {
                let mid = ((lo + hi) / 2.0).floor();
                if binom_cdf(mid, n, p) >= alpha {
                    hi = mid;
                } else {
                    lo = mid + 1.0;
                }
            }
            Ok(lo)
        },
        "NEGBINOM.DIST" | "NEGBINOMDIST" => |a| {
            let (f, s, p) = (num(a, 0)?.trunc(), num(a, 1)?.trunc(), num(a, 2)?);
            let c = a.len() > 3 && cumulative(a, 3)?;
            if f < 0.0 || s < 1.0 || !(0.0..=1.0).contains(&p) {
                return err("#NUM!");
            }
            Ok(if c { inc_beta(s, f + 1.0, p, 1.0 - p).0 } else { s / (s + f) * dbinom_raw(s, f + s, p, 1.0 - p) })
        },
        "HYPGEOM.DIST" | "HYPGEOMDIST" => hypgeom,
        "POISSON.DIST" | "POISSON" => |a| {
            let (x, m, c) = (num(a, 0)?.trunc(), num(a, 1)?, cumulative(a, 2)?);
            if x < 0.0 || m < 0.0 {
                return err("#NUM!");
            }
            Ok(if c { inc_gamma(x + 1.0, m).1 } else { dpois_raw(x, m) })
        },
        "EXPON.DIST" | "EXPONDIST" => |a| {
            let (x, l, c) = (num(a, 0)?, num(a, 1)?, cumulative(a, 2)?);
            if x < 0.0 || l <= 0.0 {
                return err("#NUM!");
            }
            Ok(if c { -(-l * x).exp_m1() } else { l * (-l * x).exp() })
        },
        "GAMMA" => |a| gamma(num(a, 0)?).ok_or_else(|| "#NUM!".to_string()),
        "GAMMALN" | "GAMMALN.PRECISE" => |a| {
            let x = num(a, 0)?;
            if x <= 0.0 {
                return err("#NUM!");
            }
            Ok(lgamma(x))
        },
        "GAMMA.DIST" | "GAMMADIST" => |a| {
            let (x, al, b, c) = (num(a, 0)?, num(a, 1)?, num(a, 2)?, cumulative(a, 3)?);
            if x < 0.0 || al <= 0.0 || b <= 0.0 {
                return err("#NUM!");
            }
            Ok(if c { inc_gamma(al, x / b).0 } else { gamma_pdf(x / b, al) / b })
        },
        "GAMMA.INV" | "GAMMAINV" => |a| {
            let (p, al, b) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            if !(0.0..=1.0).contains(&p) || al <= 0.0 || b <= 0.0 {
                return err("#NUM!");
            }
            Ok(b * inv_gamma(al, p, 1.0 - p).ok_or("#NUM!")?)
        },
        "BETA.DIST" => |a| {
            let (x, al, b, c) = (num(a, 0)?, num(a, 1)?, num(a, 2)?, cumulative(a, 3)?);
            beta_dist(x, al, b, c, opt_num(a, 4, 0.0)?, opt_num(a, 5, 1.0)?)
        },
        "BETADIST" => |a| {
            let (x, al, b) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            // LibreOffice has one more: FALSE gives the density.
            beta_dist(x, al, b, a.len() < 6 || cumulative(a, 5)?, opt_num(a, 3, 0.0)?, opt_num(a, 4, 1.0)?)
        },
        "BETA.INV" | "BETAINV" => |a| {
            let (p, al, b) = (num(a, 0)?, num(a, 1)?, num(a, 2)?);
            let (lo, hi) = (opt_num(a, 3, 0.0)?, opt_num(a, 4, 1.0)?);
            if p <= 0.0 || p > 1.0 || al <= 0.0 || b <= 0.0 || lo >= hi {
                return err("#NUM!");
            }
            let (x, _) = inv_beta(al, b, p, 1.0 - p).ok_or("#NUM!")?;
            Ok(lo + (hi - lo) * x)
        },
        "WEIBULL.DIST" | "WEIBULL" => |a| {
            let (x, al, b, c) = (num(a, 0)?, num(a, 1)?, num(a, 2)?, cumulative(a, 3)?);
            if x < 0.0 || al <= 0.0 || b <= 0.0 {
                return err("#NUM!");
            }
            let t = (x / b).powf(al);
            Ok(if c { -(-t).exp_m1() } else { al / b * (x / b).powf(al - 1.0) * (-t).exp() })
        },
        "CONFIDENCE.T" => confidence_t,
        "CONFIDENCE" | "CONFIDENCE.NORM" => |a| {
            let (alpha, sd, n) = (num(a, 0)?, num(a, 1)?, num(a, 2)?.trunc());
            if alpha <= 0.0 || alpha >= 1.0 || sd <= 0.0 || n < 1.0 {
                return err("#NUM!");
            }
            Ok(-norm_inv(alpha / 2.0) * sd / n.sqrt())
        },
        "PHI" => |a| Ok(norm_pdf(num(a, 0)?)),
        "GAUSS" => |a| {
            let z = num(a, 0)?;
            // Φ(z) - 1/2 without cancellation near 0: half of P(1/2, z²/2) with z's sign.
            let half = 0.5 * inc_gamma(0.5, 0.5 * z * z).0;
            Ok(if z < 0.0 { -half } else { half })
        },
        "FISHER" => |a| {
            let x = num(a, 0)?;
            if x <= -1.0 || x >= 1.0 {
                return err("#NUM!");
            }
            Ok(x.atanh())
        },
        "FISHERINV" => |a| Ok(num(a, 0)?.tanh()),
        "T.TEST" | "TTEST" => t_test,
        "CHISQ.TEST" | "CHITEST" => chisq_test,
        "F.TEST" | "FTEST" => f_test,
        "Z.TEST" | "ZTEST" => z_test,
        _ => return None,
    };
    Some(f(args).and_then(|v| if v.is_finite() { Ok(Val::Num(v)) } else { err("#NUM!") }))
}

/// Argument `k` as TRUE / FALSE.
fn cumulative(a: &[Val], k: usize) -> R<bool> {
    boolean(arg(a, k)?)
}

/// Argument `k` as degrees of freedom: cut to a whole number.
fn df(a: &[Val], k: usize) -> R<f64> {
    Ok(num(a, k)?.trunc())
}

fn chi_check(x: f64, n: f64) -> R<()> {
    if x < 0.0 || !(1.0..=1e10).contains(&n) {
        return err("#NUM!");
    }
    Ok(())
}

fn f_check(x: f64, m: f64, n: f64) -> R<()> {
    if x < 0.0 || !(1.0..=1e10).contains(&m) || !(1.0..=1e10).contains(&n) {
        return err("#NUM!");
    }
    Ok(())
}

fn norm_dist(a: &[Val]) -> R<f64> {
    let (x, m, s, c) = (num(a, 0)?, num(a, 1)?, num(a, 2)?, cumulative(a, 3)?);
    if s <= 0.0 {
        return err("#NUM!");
    }
    let z = (x - m) / s;
    Ok(if c { norm_cdf(z) } else { norm_pdf(z) / s })
}

/// P(X <= k) for the binomial distribution: 1 - I_p(k + 1, n - k).
fn binom_cdf(k: f64, n: f64, p: f64) -> f64 {
    if k >= n {
        return 1.0;
    }
    inc_beta(n - k, k + 1.0, 1.0 - p, p).0
}

/// The inverse of the F distribution, left tail (F.INV) or right tail (F.INV.RT, FINV).
fn f_inv(a: &[Val], right: bool) -> R<f64> {
    let (p, m, n) = (num(a, 0)?, df(a, 1)?, df(a, 2)?);
    f_check(p, m, n)?;
    if p > 1.0 {
        return err("#NUM!");
    }
    let (lp, rp) = if right { (1.0 - p, p) } else { (p, 1.0 - p) };
    let (x, y) = inv_beta(m / 2.0, n / 2.0, lp, rp).ok_or("#NUM!")?;
    if y <= 0.0 {
        return err("#NUM!");
    }
    Ok(n * x / (m * y))
}

/// CONFIDENCE.T(alpha, sd, size): the half width of the confidence interval by Student's t with size - 1 degrees of freedom.
fn confidence_t(a: &[Val]) -> R<f64> {
    let (alpha, sd, n) = (num(a, 0)?, num(a, 1)?, num(a, 2)?.trunc());
    if alpha <= 0.0 || alpha >= 1.0 || sd <= 0.0 || n < 1.0 {
        return err("#NUM!");
    }
    if n == 1.0 {
        return err("#DIV/0!");
    }
    Ok(t_inv_2t(alpha, n - 1.0).ok_or("#NUM!")? * sd / n.sqrt())
}

/// BETA.DIST / BETADIST on [lo, hi].
fn beta_dist(x: f64, a: f64, b: f64, c: bool, lo: f64, hi: f64) -> R<f64> {
    if a <= 0.0 || b <= 0.0 || x < lo || x > hi || lo >= hi {
        return err("#NUM!");
    }
    let w = hi - lo;
    let (t, u) = ((x - lo) / w, (hi - x) / w);
    Ok(if c { inc_beta(a, b, t, u).0 } else { beta_pdf(t, u, a, b) / w })
}

/// HYPGEOM.DIST(sample_s, number_sample, population_s, number_pop, [cumulative]); the sum for the distribution runs as in R's
/// phyper (from the shorter tail, by ratios of neighbouring terms).
fn hypgeom(a: &[Val]) -> R<f64> {
    let (x, n, r, t) = (num(a, 0)?.trunc(), num(a, 1)?.trunc(), num(a, 2)?.trunc(), num(a, 3)?.trunc());
    let c = a.len() > 4 && cumulative(a, 4)?;
    if x < 0.0 || x > n.min(r) || x < 0f64.max(n - t + r) || n <= 0.0 || n > t || r <= 0.0 || r > t || t <= 0.0 {
        return err("#NUM!");
    }
    let b = t - r;
    let dens = |x: f64, nr: f64, nb: f64| -> f64 {
        let p = n / (nr + nb);
        let q = (nr + nb - n) / (nr + nb);
        let p1 = dbinom_raw(x, nr, p, q);
        let p2 = dbinom_raw(n - x, nb, p, q);
        let p3 = dbinom_raw(n, nr + nb, p, q);
        p1 * p2 / p3
    };
    if !c {
        return Ok(dens(x, r, b));
    }
    if x >= n.min(r) {
        return Ok(1.0);
    }
    let (mut x, mut nr, mut nb, mut lower) = (x, r, b, true);
    if x * (nr + nb) > n * nr {
        std::mem::swap(&mut nr, &mut nb);
        x = n - x - 1.0;
        lower = false;
    }
    if x < 0.0 || x < n - nb {
        return Ok(if lower { 0.0 } else { 1.0 });
    }
    let d = dens(x, nr, nb);
    let (mut sum, mut term, mut k) = (0.0, 1.0, x);
    while k > 0.0 && term >= f64::EPSILON * sum {
        term *= k * (nb - n + k) / (n + 1.0 - k) / (nr + 1.0 - k);
        sum += term;
        k -= 1.0;
    }
    let pd = d * (1.0 + sum);
    Ok(if lower { pd } else { 1.0 - pd })
}

/// The numbers of an array argument (text and empty cells left out; the first error is the result).
fn array_nums(v: &Val) -> R<Vec<f64>> {
    let g = grid(v)?;
    let mut out = Vec::with_capacity(g.cells.len());
    for c in g.cells.iter().flatten() {
        match c {
            Val::Num(n) => out.push(*n),
            Val::Err(e) => return Err(e.clone()),
            _ => {}
        }
    }
    Ok(out)
}

/// Mean and sample variance.
fn mean_var(v: &[f64]) -> (f64, f64) {
    let m = mean(v);
    (m, v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (v.len() as f64 - 1.0))
}

/// T.TEST(array1, array2, tails, type): type 1 paired, 2 two samples with equal variance, 3 with unequal variance (Welch).
fn t_test(a: &[Val]) -> R<f64> {
    let (x, y) = (arg(a, 0)?, arg(a, 1)?);
    let (tails, kind) = (num(a, 2)?.trunc(), num(a, 3)?.trunc());
    if !(tails == 1.0 || tails == 2.0) || !(1.0..=3.0).contains(&kind) {
        return err("#NUM!");
    }
    let (t, n) = if kind == 1.0 {
        let (gx, gy) = (grid(x)?, grid(y)?);
        if gx.cells.len() != gy.cells.len() {
            return err("#N/A");
        }
        let mut d = Vec::new();
        for (p, q) in gx.cells.iter().zip(gy.cells.iter()) {
            match (p, q) {
                (Some(Val::Err(e)), _) | (_, Some(Val::Err(e))) => return Err(e.clone()),
                (Some(Val::Num(p)), Some(Val::Num(q))) => d.push(p - q),
                _ => {}
            }
        }
        if d.len() < 2 {
            return err("#DIV/0!");
        }
        let (m, v) = mean_var(&d);
        if v == 0.0 {
            return err("#DIV/0!");
        }
        (m / (v / d.len() as f64).sqrt(), d.len() as f64 - 1.0)
    } else {
        let (u, w) = (array_nums(x)?, array_nums(y)?);
        if u.len() < 2 || w.len() < 2 {
            return err("#DIV/0!");
        }
        let (n1, n2) = (u.len() as f64, w.len() as f64);
        let ((m1, v1), (m2, v2)) = (mean_var(&u), mean_var(&w));
        if kind == 2.0 {
            let pooled = ((n1 - 1.0) * v1 + (n2 - 1.0) * v2) / (n1 + n2 - 2.0);
            let se = (pooled * (1.0 / n1 + 1.0 / n2)).sqrt();
            if se == 0.0 {
                return err("#DIV/0!");
            }
            ((m1 - m2) / se, n1 + n2 - 2.0)
        } else {
            let (a1, a2) = (v1 / n1, v2 / n2);
            if a1 + a2 == 0.0 {
                return err("#DIV/0!");
            }
            let dfw = (a1 + a2) * (a1 + a2) / (a1 * a1 / (n1 - 1.0) + a2 * a2 / (n2 - 1.0));
            ((m1 - m2) / (a1 + a2).sqrt(), dfw)
        }
    };
    Ok((tails * t_cdf(t.abs(), n).1).min(1.0))
}

/// CHISQ.TEST(actual, expected): the chi-squared statistic with (rows - 1)(columns - 1) degrees of freedom (or count - 1 for a
/// single row or column).
fn chisq_test(a: &[Val]) -> R<f64> {
    let (ga, ge) = (grid(arg(a, 0)?)?, grid(arg(a, 1)?)?);
    if ga.rows != ge.rows || ga.cols != ge.cols {
        return err("#N/A");
    }
    let df = if ga.rows > 1 && ga.cols > 1 { ((ga.rows - 1) * (ga.cols - 1)) as f64 } else { (ga.cells.len() - 1) as f64 };
    if df < 1.0 {
        return err("#N/A");
    }
    let mut stat = 0.0;
    for (p, q) in ga.cells.iter().zip(ge.cells.iter()) {
        match (p, q) {
            (Some(Val::Err(e)), _) | (_, Some(Val::Err(e))) => return Err(e.clone()),
            (Some(Val::Num(o)), Some(Val::Num(e))) => {
                if *e == 0.0 {
                    return err("#DIV/0!");
                }
                stat += (o - e) * (o - e) / e;
            }
            _ => {}
        }
    }
    Ok(inc_gamma(df / 2.0, stat / 2.0).1)
}

/// F.TEST(array1, array2): the two-tailed probability that the variances differ.
fn f_test(a: &[Val]) -> R<f64> {
    let (u, w) = (array_nums(arg(a, 0)?)?, array_nums(arg(a, 1)?)?);
    if u.len() < 2 || w.len() < 2 {
        return err("#DIV/0!");
    }
    let ((_, v1), (_, v2)) = (mean_var(&u), mean_var(&w));
    if v1 == 0.0 || v2 == 0.0 {
        return err("#DIV/0!");
    }
    let (lo, hi) = f_cdf(v1 / v2, u.len() as f64 - 1.0, w.len() as f64 - 1.0);
    Ok((2.0 * lo.min(hi)).min(1.0))
}

/// Z.TEST(array, x, [sigma]): the one-tailed probability of a mean at least this far above x.
fn z_test(a: &[Val]) -> R<f64> {
    let v = array_nums(arg(a, 0)?)?;
    let x = num(a, 1)?;
    let given = match a.get(2) {
        None | Some(Val::Blank) => None,
        Some(s) => Some(crate::parser::Parser::num(s)?),
    };
    if v.is_empty() {
        return err("#N/A");
    }
    let n = v.len() as f64;
    let sigma = match given {
        Some(s) => s,
        None => {
            if v.len() < 2 {
                return err("#DIV/0!");
            }
            mean_var(&v).1.sqrt()
        }
    };
    if sigma <= 0.0 {
        return err(if given.is_some() { "#NUM!" } else { "#DIV/0!" });
    }
    Ok(norm_cdf(-(mean(&v) - x) / (sigma / n.sqrt())))
}
