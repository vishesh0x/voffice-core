//! Correlation and regression for `stat.rs`: CORREL, PEARSON, RSQ, SLOPE, INTERCEPT, STEYX, the covariances, FORECAST, PROB, and
//! the least squares fits TREND, GROWTH, LINEST and LOGEST (Householder QR on centred data; an x variable that is a combination of
//! the ones before it is left out with coefficient 0, as Excel does).

use super::{arg, each, mean};
use crate::funcs::base::{boolean, err, grid};
use crate::parser::{Grid, Parser, Val, R};

pub(super) fn call(name: &str, args: &[Val]) -> Option<R<Val>> {
    let r = match name {
        "CORREL" | "PEARSON" | "RSQ" | "SLOPE" | "INTERCEPT" | "STEYX" | "COVAR" | "COVARIANCE.P" | "COVARIANCE.S" => two(name, args),
        "FORECAST" | "FORECAST.LINEAR" => forecast(args),
        "TREND" | "GROWTH" => trend(name == "GROWTH", args),
        "LINEST" | "LOGEST" => linest(name == "LOGEST", args),
        "PROB" => prob(args),
        _ => return None,
    };
    Some(r)
}

/// Optional argument `k`, None when it is missing or left empty.
fn given(a: &[Val], k: usize) -> Option<&Val> {
    a.get(k).filter(|v| !matches!(v, Val::Blank))
}

/// The sums of a set of (y, x) pairs: count, means and the centred sums of squares and products.
struct Sums {
    n: f64,
    mx: f64,
    my: f64,
    sxx: f64,
    syy: f64,
    sxy: f64,
}

/// The pairs of two arrays where both cells are numbers (the arrays must have as many cells: #N/A otherwise).
fn sums(y: &Val, x: &Val) -> R<Sums> {
    let (gy, gx) = (grid(y)?, grid(x)?);
    if gy.cells.len() != gx.cells.len() {
        return err("#N/A");
    }
    let mut ys = Vec::new();
    let mut xs = Vec::new();
    for (p, q) in gy.cells.iter().zip(gx.cells.iter()) {
        match (p, q) {
            (Some(Val::Err(e)), _) | (_, Some(Val::Err(e))) => return Err(e.clone()),
            (Some(Val::Num(p)), Some(Val::Num(q))) => {
                ys.push(*p);
                xs.push(*q);
            }
            _ => {}
        }
    }
    if ys.is_empty() {
        return err("#DIV/0!");
    }
    let (my, mx) = (mean(&ys), mean(&xs));
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for (y, x) in ys.iter().zip(&xs) {
        let (dy, dx) = (y - my, x - mx);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    Ok(Sums { n: ys.len() as f64, mx, my, sxx, syy, sxy })
}

/// The functions of two arrays (for SLOPE, INTERCEPT, RSQ and STEYX the first is y).
fn two(name: &str, a: &[Val]) -> R<Val> {
    let s = sums(arg(a, 0)?, arg(a, 1)?)?;
    let v = match name {
        "CORREL" | "PEARSON" | "RSQ" => {
            if s.sxx == 0.0 || s.syy == 0.0 {
                return err("#DIV/0!");
            }
            let r = s.sxy / (s.sxx * s.syy).sqrt();
            if name == "RSQ" {
                r * r
            } else {
                r
            }
        }
        "SLOPE" | "INTERCEPT" => {
            if s.sxx == 0.0 {
                return err("#DIV/0!");
            }
            let m = s.sxy / s.sxx;
            if name == "SLOPE" {
                m
            } else {
                s.my - m * s.mx
            }
        }
        "STEYX" => {
            if s.n < 3.0 || s.sxx == 0.0 {
                return err("#DIV/0!");
            }
            ((s.syy - s.sxy * s.sxy / s.sxx).max(0.0) / (s.n - 2.0)).sqrt()
        }
        "COVARIANCE.S" => {
            if s.n < 2.0 {
                return err("#DIV/0!");
            }
            s.sxy / (s.n - 1.0)
        }
        _ => s.sxy / s.n,
    };
    Ok(Val::Num(v))
}

/// FORECAST(x, known_y, known_x): the value at x of the least squares line.
fn forecast(a: &[Val]) -> R<Val> {
    let s = sums(arg(a, 1)?, arg(a, 2)?)?;
    if s.sxx == 0.0 {
        return err("#DIV/0!");
    }
    let m = s.sxy / s.sxx;
    let b = s.my - m * s.mx;
    each(a, 0, |x| Ok(b + m * Parser::num(x)?))
}

/// PROB(x_range, prob_range, lower, [upper]): the sum of the probabilities of the x values from lower to upper (only lower when
/// upper is missing). The probabilities must be in [0, 1] and add up to 1.
fn prob(a: &[Val]) -> R<Val> {
    let (gx, gp) = (grid(arg(a, 0)?)?, grid(arg(a, 1)?)?);
    let lo = Parser::num(arg(a, 2)?)?;
    let hi = match given(a, 3) {
        Some(v) => Parser::num(v)?,
        None => lo,
    };
    if gx.cells.len() != gp.cells.len() {
        return err("#N/A");
    }
    let (mut total, mut sum) = (0.0, 0.0);
    for (x, p) in gx.cells.iter().zip(gp.cells.iter()) {
        match (x, p) {
            (Some(Val::Err(e)), _) | (_, Some(Val::Err(e))) => return Err(e.clone()),
            (Some(Val::Num(x)), Some(Val::Num(p))) => {
                if *p < 0.0 || *p > 1.0 {
                    return err("#NUM!");
                }
                total += p;
                if *x >= lo && *x <= hi {
                    sum += p;
                }
            }
            _ => {}
        }
    }
    if (total - 1.0).abs() > 1e-9 {
        return err("#NUM!");
    }
    Ok(Val::Num(sum))
}

// ---------------------------------------------------------------------------------------------------------------------------
// Least squares.

/// All cells as numbers: an empty cell or text is #VALUE!, an error is itself.
fn numbers(g: &Grid) -> R<Vec<f64>> {
    let mut out = Vec::with_capacity(g.cells.len());
    for c in g.cells.iter() {
        match c {
            Some(Val::Num(n)) => out.push(*n),
            Some(Val::Err(e)) => return Err(e.clone()),
            _ => return err("#VALUE!"),
        }
    }
    Ok(out)
}

/// The known data of a fit: the y values (their logarithms for GROWTH / LOGEST), the x variables (each with one value per y), and
/// the shapes of the arguments.
struct Data {
    y: Vec<f64>,
    xs: Vec<Vec<f64>>,
    /// y is one row, so each row of known_x is one variable (else each column is).
    by_row: bool,
    /// The shape of known_x (of known_y when there is none).
    xshape: (usize, usize),
}

fn data(ky: &Val, kx: Option<&Val>, log: bool) -> R<Data> {
    let gy = grid(ky)?;
    let mut y = numbers(&gy)?;
    if log {
        if y.iter().any(|v| *v <= 0.0) {
            return err("#NUM!");
        }
        y.iter_mut().for_each(|v| *v = v.ln());
    }
    let n = y.len();
    let by_row = gy.rows == 1 && gy.cols > 1;
    let Some(kx) = kx else {
        return Ok(Data { y, xs: vec![(1..=n).map(|i| i as f64).collect()], by_row, xshape: (gy.rows, gy.cols) });
    };
    let gx = grid(kx)?;
    let xv = numbers(&gx)?;
    let xs = if xv.len() == n && ((gx.rows == gy.rows && gx.cols == gy.cols) || (gx.is_line() && gy.is_line())) {
        vec![xv]
    } else if gy.cols == 1 && gx.rows == n {
        (0..gx.cols).map(|j| (0..n).map(|i| xv[i * gx.cols + j]).collect()).collect()
    } else if gy.rows == 1 && gx.cols == n {
        (0..gx.rows).map(|j| xv[j * n..(j + 1) * n].to_vec()).collect()
    } else {
        return err("#REF!");
    };
    Ok(Data { y, xs, by_row, xshape: (gx.rows, gx.cols) })
}

/// A least squares fit y = b + Σ m_j x_j, with Excel's LINEST statistics.
struct Fit {
    m: Vec<f64>,
    b: f64,
    se: Vec<R<f64>>,
    se_b: R<f64>,
    r2: f64,
    sey: R<f64>,
    f: R<f64>,
    df: f64,
    ssreg: f64,
    ssresid: f64,
}

fn fit(y: &[f64], xs: &[Vec<f64>], cnst: bool) -> R<Fit> {
    let n = y.len();
    let k = xs.len();
    if n == 0 {
        return err("#VALUE!");
    }
    let ym = if cnst { mean(y) } else { 0.0 };
    let xm: Vec<f64> = xs.iter().map(|x| if cnst { mean(x) } else { 0.0 }).collect();
    let mut a: Vec<Vec<f64>> = xs.iter().zip(&xm).map(|(x, m)| x.iter().map(|v| v - m).collect()).collect();
    let mut z: Vec<f64> = y.iter().map(|v| v - ym).collect();
    let norms: Vec<f64> = a.iter().map(|c| c.iter().map(|v| v * v).sum::<f64>().sqrt()).collect();
    // Householder QR, column by column; a column that is (nearly) a combination of the ones kept before it is left out.
    let mut used: Vec<usize> = Vec::new();
    for j in 0..k {
        let r = used.len();
        if r >= n {
            break;
        }
        let norm = a[j][r..].iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm == 0.0 || norm <= 1e-10 * norms[j] {
            continue;
        }
        let alpha = if a[j][r] > 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = a[j][r..].to_vec();
        v[0] -= alpha;
        let vv: f64 = v.iter().map(|t| t * t).sum();
        if vv > 0.0 {
            let reflect = |col: &mut [f64]| {
                let s: f64 = v.iter().zip(col.iter()).map(|(p, q)| p * q).sum();
                let f = 2.0 * s / vv;
                for (c, p) in col.iter_mut().zip(&v) {
                    *c -= f * p;
                }
            };
            for col in a.iter_mut().skip(j + 1) {
                reflect(&mut col[r..]);
            }
            reflect(&mut z[r..]);
        }
        a[j][r] = alpha;
        a[j][r + 1..].iter_mut().for_each(|t| *t = 0.0);
        used.push(j);
    }
    let rank = used.len();
    // R is upper triangular: R[t][s] = a[used[s]][t].
    let rt = |t: usize, s: usize| a[used[s]][t];
    let mut beta = vec![0.0; rank];
    for t in (0..rank).rev() {
        let mut s = z[t];
        for q in t + 1..rank {
            s -= rt(t, q) * beta[q];
        }
        beta[t] = s / rt(t, t);
    }
    let mut m = vec![0.0; k];
    for (t, &j) in used.iter().enumerate() {
        m[j] = beta[t];
    }
    let b = if cnst { ym - m.iter().zip(&xm).map(|(p, q)| p * q).sum::<f64>() } else { 0.0 };
    let mut ssresid = 0.0;
    for i in 0..n {
        let fitted = b + (0..k).map(|j| m[j] * xs[j][i]).sum::<f64>();
        ssresid += (y[i] - fitted) * (y[i] - fitted);
    }
    let sstot: f64 = y.iter().map(|v| (v - ym) * (v - ym)).sum();
    // An exact fit leaves only rounding in the residuals: that counts as 0 (so F is #NUM! and the standard errors are 0).
    if ssresid <= 1e-24 * y.iter().map(|v| v * v).sum::<f64>() {
        ssresid = 0.0;
    }
    let ssreg = (sstot - ssresid).max(0.0);
    let df = n as f64 - rank as f64 - if cnst { 1.0 } else { 0.0 };
    // The inverse of R gives the coefficients' variances: diag((RᵀR)⁻¹) = squared row lengths of R⁻¹.
    let mut inv = vec![vec![0.0; rank]; rank];
    for t in 0..rank {
        inv[t][t] = 1.0 / rt(t, t);
        for s in t + 1..rank {
            let sum: f64 = (t..s).map(|q| inv[t][q] * rt(q, s)).sum();
            inv[t][s] = -sum / rt(s, s);
        }
    }
    let s2 = if ssresid == 0.0 {
        Ok(0.0)
    } else if df > 0.0 {
        Ok(ssresid / df)
    } else {
        err("#NUM!")
    };
    let mut se: Vec<R<f64>> = vec![Ok(0.0); k];
    for (t, &j) in used.iter().enumerate() {
        let d: f64 = inv[t][t..].iter().map(|v| v * v).sum();
        se[j] = s2.clone().map(|s2| (s2 * d).sqrt());
    }
    let se_b = if cnst {
        let lev: f64 = (0..rank).map(|s| (0..=s).map(|t| inv[t][s] * xm[used[t]]).sum::<f64>().powi(2)).sum();
        s2.clone().map(|s2| (s2 * (1.0 / n as f64 + lev)).sqrt())
    } else {
        err("#N/A")
    };
    // All y equal: the fit is exact (LibreOffice gives r² = 1 too).
    let r2 = if sstot > 0.0 { ssreg / sstot } else { 1.0 };
    let sey = s2.clone().map(f64::sqrt);
    // Excel: F is #NUM! for an exact fit (LibreOffice: #N/A).
    let f = match s2 {
        Ok(s2) if rank > 0 && s2 > 0.0 && df > 0.0 => Ok(ssreg / rank as f64 / s2),
        _ => err("#NUM!"),
    };
    Ok(Fit { m, b, se, se_b, r2, sey, f, df, ssreg, ssresid })
}

/// The const argument (TRUE when missing or empty).
fn constant(a: &[Val], k: usize) -> R<bool> {
    match given(a, k) {
        Some(v) => boolean(v),
        None => Ok(true),
    }
}

/// LINEST / LOGEST(known_y, [known_x], [const], [stats]): one row m_k, ..., m_1, b; with stats four more rows (standard errors;
/// r², the standard error of y; F, the degrees of freedom; the regression and residual sums of squares). LOGEST fits ln y and
/// gives e^m and e^b.
fn linest(log: bool, a: &[Val]) -> R<Val> {
    let d = data(arg(a, 0)?, given(a, 1), log)?;
    let cnst = constant(a, 2)?;
    let stats = match given(a, 3) {
        Some(v) => boolean(v)?,
        None => false,
    };
    let f = fit(&d.y, &d.xs, cnst)?;
    let k = d.xs.len();
    let cols = k + 1;
    let rows = if stats { 5 } else { 1 };
    let na = || Val::Err("#N/A".into());
    let val = |v: &R<f64>| match v {
        Ok(x) => Val::Num(*x),
        Err(e) => Val::Err(e.clone()),
    };
    let tr = |x: f64| if log { x.exp() } else { x };
    Ok(Val::Grid(Grid::build(rows, cols, |r, c| match (r, c) {
        (0, c) if c < k => Val::Num(tr(f.m[k - 1 - c])),
        (0, _) => Val::Num(tr(f.b)),
        (1, c) if c < k => val(&f.se[k - 1 - c]),
        (1, _) => val(&f.se_b),
        (2, 0) => Val::Num(f.r2),
        (2, 1) => val(&f.sey),
        (3, 0) => val(&f.f),
        (3, 1) => Val::Num(f.df),
        (4, 0) => Val::Num(f.ssreg),
        (4, 1) => Val::Num(f.ssresid),
        _ => na(),
    })))
}

/// TREND / GROWTH(known_y, [known_x], [new_x], [const]): the fitted values at new_x (known_x when missing). With one x variable
/// the result has new_x's shape; with several, one value per row of new_x (or per column when known_y is a row).
fn trend(log: bool, a: &[Val]) -> R<Val> {
    let d = data(arg(a, 0)?, given(a, 1), log)?;
    let cnst = constant(a, 3)?;
    let f = fit(&d.y, &d.xs, cnst)?;
    let k = d.xs.len();
    let out = |v: f64| Val::Num(if log { v.exp() } else { v });
    let Some(nx) = given(a, 2) else {
        let n = d.y.len();
        let at = |i: usize| out(f.b + (0..k).map(|j| f.m[j] * d.xs[j][i]).sum::<f64>());
        let (rows, cols) = if k == 1 { d.xshape } else if d.by_row { (1, n) } else { (n, 1) };
        return Ok(Val::Grid(Grid::build(rows, cols, |r, c| at(r * cols + c))));
    };
    let g = grid(nx)?;
    let v = numbers(&g)?;
    if k == 1 {
        return Ok(Val::Grid(Grid::build(g.rows, g.cols, |r, c| out(f.b + f.m[0] * v[r * g.cols + c]))));
    }
    if !d.by_row && g.cols == k {
        Ok(Val::Grid(Grid::build(g.rows, 1, |r, _| out(f.b + (0..k).map(|j| f.m[j] * v[r * k + j]).sum::<f64>()))))
    } else if d.by_row && g.rows == k {
        Ok(Val::Grid(Grid::build(1, g.cols, |_, c| out(f.b + (0..k).map(|j| f.m[j] * v[j * g.cols + c]).sum::<f64>()))))
    } else {
        err("#REF!")
    }
}
