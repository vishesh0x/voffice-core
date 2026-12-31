//! Statistical functions, with SUBTOTAL and AGGREGATE. The distributions are in `stat_prob.rs` (on the special functions of
//! `stat_dist.rs`) and the regression functions in `stat_reg.rs`.

use super::base::{err, grid, sample, snap, up};
use super::search::selected;
use super::Ctx;
use crate::parser::{lift1, Grid, Parser, Val, R};
use std::cmp::Ordering;

#[path = "stat_dist.rs"]
mod dist;
#[path = "stat_prob.rs"]
mod prob;
#[path = "stat_reg.rs"]
mod reg;

/// The functions of this group that work on single values (see `super::elementwise`).
pub(crate) const ELEMENTWISE: &[&str] = &[
    "NORM.DIST", "NORMDIST", "NORM.INV", "NORMINV", "NORM.S.DIST", "NORMSDIST", "NORM.S.INV", "NORMSINV", "LOGNORM.DIST",
    "LOGNORMDIST", "LOGNORM.INV", "LOGINV", "T.DIST", "T.DIST.2T", "T.DIST.RT", "TDIST", "T.INV", "T.INV.2T", "TINV", "CHISQ.DIST",
    "CHISQ.DIST.RT", "CHIDIST", "CHISQ.INV", "CHISQ.INV.RT", "CHIINV", "F.DIST", "F.DIST.RT", "FDIST", "F.INV", "F.INV.RT", "FINV",
    "BINOM.DIST", "BINOMDIST", "BINOM.DIST.RANGE", "BINOM.INV", "CRITBINOM", "NEGBINOM.DIST", "NEGBINOMDIST", "HYPGEOM.DIST",
    "HYPGEOMDIST", "POISSON.DIST", "POISSON", "EXPON.DIST", "EXPONDIST", "GAMMA", "GAMMA.DIST", "GAMMADIST", "GAMMA.INV", "GAMMAINV",
    "GAMMALN", "GAMMALN.PRECISE", "BETA.DIST", "BETADIST", "BETA.INV", "BETAINV", "WEIBULL.DIST", "WEIBULL", "CONFIDENCE",
    "CONFIDENCE.NORM", "CONFIDENCE.T", "PHI", "GAUSS", "FISHER", "FISHERINV", "STANDARDIZE",
];

pub(crate) fn call(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let full = name;
    let name = name.strip_prefix("_XLFN.").unwrap_or(name);
    let name = name.strip_prefix("_XLWS.").unwrap_or(name);
    // `super::elementwise` knows the names without the prefix only, so a prefixed name is spread here.
    if full != name && ELEMENTWISE.contains(&name) && args.iter().any(|a| matches!(a, Val::Grid(g) if g.rows * g.cols > 1)) {
        let refs: Vec<&Val> = args.iter().collect();
        let (rows, cols) = crate::parser::spread_size(&refs).unwrap_or((1, 1));
        return Some(Ok(Val::Grid(Grid::build(rows, cols, |r, c| {
            let one: Vec<Val> = args.iter().map(|a| crate::parser::spread(a, r, c)).collect();
            match call(name, &one, cx) {
                Some(Ok(v)) => v,
                Some(Err(e)) => Val::Err(e),
                None => Val::Err("#NAME?".into()),
            }
        }))));
    }
    if let Some(v) = prob::call(name, args) {
        return Some(v);
    }
    if let Some(v) = reg::call(name, args) {
        return Some(v);
    }
    descriptive(name, args, cx)
}

// ---------------------------------------------------------------------------------------------------------------------------
// Reading arguments.

/// Argument `k`, or #ERR! when it is missing (as in base.rs).
pub(super) fn arg(args: &[Val], k: usize) -> R<&Val> {
    args.get(k).ok_or_else(|| "#ERR!".to_string())
}

/// Argument `k` as a number.
pub(super) fn num(args: &[Val], k: usize) -> R<f64> {
    Parser::num(arg(args, k)?)
}

/// Optional argument `k` as a number, `d` when it is missing or left empty.
pub(super) fn opt_num(args: &[Val], k: usize, d: f64) -> R<f64> {
    match args.get(k) {
        None | Some(Val::Blank) => Ok(d),
        Some(v) => Parser::num(v),
    }
}

/// How the numbers of a range are read: `Plain` takes numbers only (AVERAGE); `A` also takes TRUE as 1, FALSE and text as 0
/// (AVERAGEA).
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    A,
}

/// One value from a range or a referenced cell.
fn push_cell(v: &Val, mode: Mode, out: &mut Vec<f64>) -> R<()> {
    match v {
        Val::Num(n) => out.push(*n),
        Val::Err(c) => return Err(c.clone()),
        Val::Bool(b) if mode == Mode::A => out.push(if *b { 1.0 } else { 0.0 }),
        Val::Text(_) if mode == Mode::A => out.push(0.0),
        _ => {}
    }
    Ok(())
}

/// The numbers of arguments `ks`, as Excel's statistical functions read them: in ranges and arrays numbers only (or, with
/// `Mode::A`, also TRUE / FALSE / text), and an argument typed in the formula converted to a number (text that is no number is
/// #VALUE!). The first error is the result.
fn nums_in(args: &[Val], cx: &Ctx, ks: std::ops::Range<usize>, mode: Mode) -> R<Vec<f64>> {
    let mut out = Vec::new();
    for k in ks {
        let Some(v) = args.get(k) else { continue };
        match v {
            Val::Grid(g) => {
                for c in g.cells.iter().flatten() {
                    push_cell(c, mode, &mut out)?;
                }
            }
            _ if cx.area(k).is_some() => push_cell(v, mode, &mut out)?,
            v => out.push(Parser::num(v)?),
        }
    }
    Ok(out)
}

/// All the numbers of all the arguments.
fn all_nums(args: &[Val], cx: &Ctx, mode: Mode) -> R<Vec<f64>> {
    nums_in(args, cx, 0..args.len(), mode)
}

/// The numbers of argument `k` (an array), sorted.
fn sorted_arg(args: &[Val], cx: &Ctx, k: usize) -> R<Vec<f64>> {
    arg(args, k)?;
    let mut v = nums_in(args, cx, k..k + 1, Mode::Plain)?;
    sort(&mut v);
    Ok(v)
}

pub(super) fn sort(v: &mut [f64]) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
}

pub(super) fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// `f` for each value of argument `k` (so =LARGE(A1:A9, {1,2,3}) gives three values); a missing argument is #ERR!.
pub(super) fn each(args: &[Val], k: usize, f: impl Fn(&Val) -> R<f64>) -> R<Val> {
    lift1(arg(args, k)?, &|v| f(v).map(Val::Num))
}

/// A column of numbers or errors.
fn column(vals: Vec<R<f64>>) -> Val {
    let rows = vals.len();
    let mut cells = Vec::with_capacity(rows);
    for v in vals {
        cells.push(Some(match v {
            Ok(n) => Val::Num(n),
            Err(e) => Val::Err(e),
        }));
    }
    Val::Grid(Grid { rows, cols: 1, cells: cells.into() })
}

// ---------------------------------------------------------------------------------------------------------------------------
// Order statistics, shared with AGGREGATE.

/// The k-th largest (k rounded up, as in Excel).
fn large(s: &[f64], k: f64) -> R<f64> {
    let k = up(k);
    if s.is_empty() || k < 1.0 || k > s.len() as f64 {
        return err("#NUM!");
    }
    Ok(s[s.len() - k as usize])
}

/// The k-th smallest.
fn small(s: &[f64], k: f64) -> R<f64> {
    let k = up(k);
    if s.is_empty() || k < 1.0 || k > s.len() as f64 {
        return err("#NUM!");
    }
    Ok(s[k as usize - 1])
}

/// The value at 0-based position `h` of sorted `s`, between neighbours.
fn interpolate(s: &[f64], h: f64) -> f64 {
    let lo = h.floor();
    let i = lo as usize;
    if i + 1 >= s.len() {
        return s[s.len() - 1];
    }
    s[i] + (h - lo) * (s[i + 1] - s[i])
}

fn percentile_inc(s: &[f64], k: f64) -> R<f64> {
    if s.is_empty() || !(0.0..=1.0).contains(&k) {
        return err("#NUM!");
    }
    Ok(interpolate(s, (s.len() - 1) as f64 * k))
}

fn percentile_exc(s: &[f64], k: f64) -> R<f64> {
    let n = s.len() as f64;
    let h = (n + 1.0) * k;
    if s.is_empty() || k <= 0.0 || k >= 1.0 || h < 1.0 || h > n {
        return err("#NUM!");
    }
    Ok(interpolate(s, h - 1.0))
}

fn quartile_inc(s: &[f64], q: f64) -> R<f64> {
    let q = q.trunc();
    if !(0.0..=4.0).contains(&q) {
        return err("#NUM!");
    }
    percentile_inc(s, q / 4.0)
}

fn quartile_exc(s: &[f64], q: f64) -> R<f64> {
    let q = q.trunc();
    if q <= 0.0 || q >= 4.0 {
        return err("#NUM!");
    }
    percentile_exc(s, q / 4.0)
}

fn median(s: &[f64]) -> R<f64> {
    if s.is_empty() {
        return err("#NUM!");
    }
    let h = s.len() / 2;
    Ok(if s.len() % 2 == 1 { s[h] } else { (s[h - 1] + s[h]) / 2.0 })
}

/// The values that occur most often (at least twice), in the order they first occur.
fn modes(v: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[a].partial_cmp(&v[b]).unwrap_or(Ordering::Equal).then(a.cmp(&b)));
    // (count, first position, value) of each distinct value.
    let mut groups: Vec<(usize, usize, f64)> = Vec::new();
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j < idx.len() && v[idx[j]] == v[idx[i]] {
            j += 1;
        }
        groups.push((j - i, idx[i], v[idx[i]]));
        i = j;
    }
    let best = groups.iter().map(|g| g.0).max().unwrap_or(0);
    if best < 2 {
        return Vec::new();
    }
    groups.retain(|g| g.0 == best);
    groups.sort_by_key(|g| g.1);
    groups.into_iter().map(|g| g.2).collect()
}

fn mode_sngl(v: &[f64]) -> R<f64> {
    modes(v).first().copied().ok_or_else(|| "#N/A".to_string())
}

// ---------------------------------------------------------------------------------------------------------------------------
// The descriptive functions.

fn descriptive(name: &str, args: &[Val], cx: &Ctx) -> Option<R<Val>> {
    let r = match name {
        // These are in base.rs too; here an argument typed in the formula counts as Excel counts it (=AVERAGE(TRUE, "3") is 2),
        // where base.rs leaves typed text and TRUE / FALSE out.
        "AVERAGE" => all_nums(args, cx, Mode::Plain).and_then(|v| if v.is_empty() { err("#DIV/0!") } else { Ok(Val::Num(mean(&v))) }),
        "MAX" => all_nums(args, cx, Mode::Plain).map(|v| Val::Num(v.into_iter().reduce(f64::max).unwrap_or(0.0))),
        "MIN" => all_nums(args, cx, Mode::Plain).map(|v| Val::Num(v.into_iter().reduce(f64::min).unwrap_or(0.0))),
        "MEDIAN" => all_nums(args, cx, Mode::Plain).and_then(|mut v| {
            sort(&mut v);
            median(&v).map(Val::Num)
        }),
        "STDEV" | "STDEV.S" => all_nums(args, cx, Mode::Plain).and_then(|v| Ok(Val::Num(sample(&v, false)?.sqrt()))),
        "STDEVP" | "STDEV.P" => all_nums(args, cx, Mode::Plain).and_then(|v| Ok(Val::Num(sample(&v, true)?.sqrt()))),
        "VAR" | "VAR.S" => all_nums(args, cx, Mode::Plain).and_then(|v| Ok(Val::Num(sample(&v, false)?))),
        "VARP" | "VAR.P" => all_nums(args, cx, Mode::Plain).and_then(|v| Ok(Val::Num(sample(&v, true)?))),
        "AVERAGEA" => all_nums(args, cx, Mode::A).and_then(|v| if v.is_empty() { err("#DIV/0!") } else { Ok(Val::Num(mean(&v))) }),
        "MAXA" => all_nums(args, cx, Mode::A).map(|v| Val::Num(v.into_iter().reduce(f64::max).unwrap_or(0.0))),
        "MINA" => all_nums(args, cx, Mode::A).map(|v| Val::Num(v.into_iter().reduce(f64::min).unwrap_or(0.0))),
        "STDEVA" => all_nums(args, cx, Mode::A).and_then(|v| Ok(Val::Num(sample(&v, false)?.sqrt()))),
        "STDEVPA" => all_nums(args, cx, Mode::A).and_then(|v| Ok(Val::Num(sample(&v, true)?.sqrt()))),
        "VARA" => all_nums(args, cx, Mode::A).and_then(|v| Ok(Val::Num(sample(&v, false)?))),
        "VARPA" => all_nums(args, cx, Mode::A).and_then(|v| Ok(Val::Num(sample(&v, true)?))),
        "MAXIFS" | "MINIFS" => max_ifs(name == "MAXIFS", args),
        "LARGE" | "SMALL" => (|| {
            let s = sorted_arg(args, cx, 0)?;
            let big = name == "LARGE";
            each(args, 1, |k| if big { large(&s, Parser::num(k)?) } else { small(&s, Parser::num(k)?) })
        })(),
        "RANK" | "RANK.EQ" | "RANK.AVG" => rank(name == "RANK.AVG", args, cx),
        "PERCENTILE" | "PERCENTILE.INC" | "PERCENTILE.EXC" | "QUARTILE" | "QUARTILE.INC" | "QUARTILE.EXC" => (|| {
            let s = sorted_arg(args, cx, 0)?;
            let f: fn(&[f64], f64) -> R<f64> = match name {
                "PERCENTILE" | "PERCENTILE.INC" => percentile_inc,
                "PERCENTILE.EXC" => percentile_exc,
                "QUARTILE" | "QUARTILE.INC" => quartile_inc,
                _ => quartile_exc,
            };
            each(args, 1, |k| f(&s, Parser::num(k)?))
        })(),
        "PERCENTRANK" | "PERCENTRANK.INC" | "PERCENTRANK.EXC" => percent_rank(name == "PERCENTRANK.EXC", args, cx),
        "MODE" | "MODE.SNGL" => all_nums(args, cx, Mode::Plain).and_then(|v| mode_sngl(&v).map(Val::Num)),
        "MODE.MULT" => all_nums(args, cx, Mode::Plain).and_then(|v| {
            let m = modes(&v);
            if m.is_empty() {
                err("#N/A")
            } else {
                Ok(column(m.into_iter().map(Ok).collect()))
            }
        }),
        "GEOMEAN" | "HARMEAN" => all_nums(args, cx, Mode::Plain).and_then(|v| {
            if v.is_empty() || v.iter().any(|x| *x <= 0.0) {
                return err("#NUM!");
            }
            let n = v.len() as f64;
            Ok(Val::Num(if name == "GEOMEAN" { (v.iter().map(|x| x.ln()).sum::<f64>() / n).exp() } else { n / v.iter().map(|x| 1.0 / x).sum::<f64>() }))
        }),
        "TRIMMEAN" => (|| {
            let s = sorted_arg(args, cx, 0)?;
            let p = num(args, 1)?;
            if s.is_empty() || !(0.0..1.0).contains(&p) {
                return err("#NUM!");
            }
            // The number left out is rounded down to an even number, half from each end.
            let k = snap(s.len() as f64 * p / 2.0).floor() as usize;
            Ok(Val::Num(mean(&s[k..s.len() - k])))
        })(),
        "AVEDEV" | "DEVSQ" => all_nums(args, cx, Mode::Plain).and_then(|v| {
            if v.is_empty() {
                return err("#NUM!");
            }
            let m = mean(&v);
            Ok(Val::Num(if name == "AVEDEV" { v.iter().map(|x| (x - m).abs()).sum::<f64>() / v.len() as f64 } else { v.iter().map(|x| (x - m) * (x - m)).sum() }))
        }),
        "KURT" | "SKEW" | "SKEW.P" => all_nums(args, cx, Mode::Plain).and_then(|v| moments(name, &v).map(Val::Num)),
        "STANDARDIZE" => (|| {
            let (x, m, s) = (num(args, 0)?, num(args, 1)?, num(args, 2)?);
            if s <= 0.0 {
                return err("#NUM!");
            }
            Ok(Val::Num((x - m) / s))
        })(),
        "COUNT" => Ok(Val::Num(
            args.iter()
                .enumerate()
                .map(|(k, v)| match v {
                    Val::Grid(g) => g.cells.iter().filter(|c| matches!(c, Some(Val::Num(_)))).count(),
                    Val::Num(_) => 1,
                    // Typed in the formula, TRUE and "4" count too.
                    Val::Bool(_) => usize::from(cx.area(k).is_none()),
                    Val::Text(_) => usize::from(cx.area(k).is_none() && Parser::num(v).is_ok()),
                    _ => 0,
                })
                .sum::<usize>() as f64,
        )),
        "FREQUENCY" => frequency(args, cx),
        "COUNTUNIQUE" => count_unique(args),
        "SUBTOTAL" => subtotal(args, cx),
        "AGGREGATE" => aggregate(args, cx),
        _ => return None,
    };
    Some(r)
}

/// MAXIFS / MINIFS: the largest or smallest number of the first range among the cells that meet every criterion (0 when none).
fn max_ifs(max: bool, args: &[Val]) -> R<Val> {
    if args.len() < 3 || args.len() % 2 == 0 {
        return err("#ERR!");
    }
    let vals = grid(&args[0])?;
    let pairs: Vec<(&Val, &Val)> = (1..args.len()).step_by(2).map(|k| (&args[k], &args[k + 1])).collect();
    let mut best: Option<f64> = None;
    for k in selected(&vals, &pairs)? {
        if let Some(Val::Num(n)) = &vals.cells[k] {
            best = Some(match best {
                None => *n,
                Some(b) if max => b.max(*n),
                Some(b) => b.min(*n),
            });
        }
    }
    Ok(Val::Num(best.unwrap_or(0.0)))
}

/// RANK / RANK.EQ / RANK.AVG(number, ref, [order]): the place of number among the numbers of ref, largest first unless order is
/// not 0; ties share the best place (or, for RANK.AVG, the average of their places).
fn rank(avg: bool, args: &[Val], cx: &Ctx) -> R<Val> {
    arg(args, 1)?;
    let data = nums_in(args, cx, 1..2, Mode::Plain)?;
    let asc = opt_num(args, 2, 0.0)? != 0.0;
    each(args, 0, |x| {
        let x = Parser::num(x)?;
        let (mut better, mut same) = (0usize, 0usize);
        for &d in &data {
            if d == x {
                same += 1;
            } else if (d > x) != asc {
                better += 1;
            }
        }
        if same == 0 {
            return err("#N/A");
        }
        Ok(if avg { better as f64 + (same as f64 + 1.0) / 2.0 } else { (better + 1) as f64 })
    })
}

/// PERCENTRANK(.INC / .EXC)(array, x, [significance]): the rank of x in the array as a fraction, interpolated between values,
/// cut (not rounded) to `significance` digits (3).
fn percent_rank(exc: bool, args: &[Val], cx: &Ctx) -> R<Val> {
    let s = sorted_arg(args, cx, 0)?;
    let sig = opt_num(args, 2, 3.0)?.trunc();
    if sig < 1.0 {
        return err("#NUM!");
    }
    let scale = 10f64.powi(sig.min(300.0) as i32);
    each(args, 1, |x| {
        let x = Parser::num(x)?;
        let n = s.len();
        if n == 0 || x < s[0] || x > s[n - 1] {
            return err("#N/A");
        }
        let below = s.partition_point(|v| *v < x);
        let pos = if s[below] == x {
            below as f64
        } else {
            let i = below - 1;
            i as f64 + (x - s[i]) / (s[i + 1] - s[i])
        };
        let r = if exc {
            (pos + 1.0) / (n + 1) as f64
        } else if n == 1 {
            1.0
        } else {
            pos / (n - 1) as f64
        };
        Ok(snap(r * scale).floor() / scale)
    })
}

/// KURT, SKEW and SKEW.P.
fn moments(name: &str, v: &[f64]) -> R<f64> {
    let n = v.len() as f64;
    let need = match name {
        "KURT" => 4.0,
        "SKEW" | "SKEW.P" => 3.0,
        _ => 1.0,
    };
    if n < need {
        return err("#DIV/0!");
    }
    let m = mean(v);
    let ss: f64 = v.iter().map(|x| (x - m) * (x - m)).sum();
    let sd = if name == "SKEW.P" { (ss / n).sqrt() } else { (ss / (n - 1.0)).sqrt() };
    if sd == 0.0 {
        return err("#DIV/0!");
    }
    let sum = |p: i32| v.iter().map(|x| ((x - m) / sd).powi(p)).sum::<f64>();
    Ok(match name {
        "KURT" => n * (n + 1.0) / ((n - 1.0) * (n - 2.0) * (n - 3.0)) * sum(4) - 3.0 * (n - 1.0) * (n - 1.0) / ((n - 2.0) * (n - 3.0)),
        "SKEW" => n / ((n - 1.0) * (n - 2.0)) * sum(3),
        _ => sum(3) / n,
    })
}

/// FREQUENCY(data, bins): a column with, for each bin (in the bins' own order), how many values are above the next smaller bin and
/// at most this one, and last how many are above the largest bin.
fn frequency(args: &[Val], cx: &Ctx) -> R<Val> {
    arg(args, 1)?;
    let mut data = nums_in(args, cx, 0..1, Mode::Plain)?;
    let bins = nums_in(args, cx, 1..2, Mode::Plain)?;
    sort(&mut data);
    let mut order: Vec<usize> = (0..bins.len()).collect();
    order.sort_by(|&a, &b| bins[a].partial_cmp(&bins[b]).unwrap_or(Ordering::Equal));
    let mut counts = vec![0.0; bins.len() + 1];
    let mut done = 0;
    for &i in &order {
        let upto = data.partition_point(|v| *v <= bins[i]);
        counts[i] = upto.saturating_sub(done) as f64;
        done = done.max(upto);
    }
    counts[bins.len()] = (data.len() - done) as f64;
    Ok(column(counts.into_iter().map(Ok).collect()))
}

/// COUNTUNIQUE (Google Sheets): how many different values the arguments hold, empty cells left out. Text is compared with case,
/// as Google's UNIQUE does.
fn count_unique(args: &[Val]) -> R<Val> {
    #[derive(PartialEq, Eq, Hash)]
    enum Key {
        Num(u64),
        Text(String),
        Bool(bool),
    }
    let mut seen = std::collections::HashSet::new();
    let mut add = |v: &Val| -> R<()> {
        match v {
            Val::Num(n) => seen.insert(Key::Num(if *n == 0.0 { 0 } else { n.to_bits() })),
            Val::Text(t) => seen.insert(Key::Text(t.clone())),
            Val::Bool(b) => seen.insert(Key::Bool(*b)),
            Val::Err(c) => return Err(c.clone()),
            _ => false,
        };
        Ok(())
    };
    for v in args {
        match v {
            Val::Grid(g) => {
                for c in g.cells.iter().flatten() {
                    add(c)?;
                }
            }
            v => add(v)?,
        }
    }
    Ok(Val::Num(seen.len() as f64))
}

// ---------------------------------------------------------------------------------------------------------------------------
// SUBTOTAL and AGGREGATE.

/// Whether a cell's formula holds SUBTOTAL or AGGREGATE (such cells are left out, so that subtotals are not counted twice).
fn is_subtotal(raw: &str) -> bool {
    if !raw.starts_with('=') {
        return false;
    }
    let up = raw.to_ascii_uppercase();
    up.contains("SUBTOTAL(") || up.contains("AGGREGATE(")
}

/// Which rows a function leaves out.
#[derive(Clone, Copy, PartialEq)]
enum Rows {
    All,
    /// Not those that the filter hides.
    Filtered,
    /// Only the rows that show.
    Shown,
}

/// The cells of argument `k` (Blank for an empty one), without the rows that `rows` leaves out and the cells whose formula holds
/// SUBTOTAL or AGGREGATE (when `nested`). An argument that is no reference gives its values.
fn ref_cells(args: &[Val], cx: &Ctx, k: usize, rows: Rows, nested: bool) -> R<Vec<Val>> {
    let v = arg(args, k)?;
    let g = grid(v)?;
    let mut out = Vec::with_capacity(g.cells.len());
    let area = cx.area(k).filter(|a| (a.r2 - a.r1 + 1) as usize == g.rows && (a.c2 - a.c1 + 1) as usize == g.cols);
    let Some(a) = area else {
        out.extend(g.cells.iter().map(|c| c.clone().unwrap_or(Val::Blank)));
        return Ok(out);
    };
    let on = cx.area_sheet(a)?;
    for r in 0..g.rows {
        let row = a.r1 + r as u32;
        if rows == Rows::Shown && !on.row_visible(row) || rows == Rows::Filtered && on.filter_hides(row) {
            continue;
        }
        for c in 0..g.cols {
            let col = a.c1 + c as u32;
            let cell = g.at(r, c);
            if nested && cell.is_some() && is_subtotal(&on.raw(row, col)) {
                continue;
            }
            out.push(cell.clone().unwrap_or(Val::Blank));
        }
    }
    Ok(out)
}

/// Function `f` of SUBTOTAL / AGGREGATE (1 AVERAGE, 2 COUNT, 3 COUNTA, 4 MAX, 5 MIN, 6 PRODUCT, 7 STDEV.S, 8 STDEV.P, 9 SUM,
/// 10 VAR.S, 11 VAR.P, 12 MEDIAN, 13 MODE.SNGL) over the values of referenced cells; errors are left out when `skip_err`.
fn agg(f: u32, vals: &[Val], skip_err: bool) -> R<f64> {
    if f == 3 {
        return Ok(vals.iter().filter(|v| !matches!(v, Val::Blank) && !(skip_err && matches!(v, Val::Err(_)))).count() as f64);
    }
    let mut v = Vec::new();
    for x in vals {
        match x {
            Val::Num(n) => v.push(*n),
            Val::Err(c) if !skip_err && f != 2 => return Err(c.clone()),
            _ => {}
        }
    }
    Ok(match f {
        1 => {
            if v.is_empty() {
                return err("#DIV/0!");
            }
            mean(&v)
        }
        2 => v.len() as f64,
        4 => v.into_iter().reduce(f64::max).unwrap_or(0.0),
        5 => v.into_iter().reduce(f64::min).unwrap_or(0.0),
        6 => {
            if v.is_empty() {
                0.0
            } else {
                v.iter().product()
            }
        }
        7 => sample(&v, false)?.sqrt(),
        8 => sample(&v, true)?.sqrt(),
        9 => v.iter().sum(),
        10 => sample(&v, false)?,
        11 => sample(&v, true)?,
        12 => {
            sort(&mut v);
            median(&v)?
        }
        _ => mode_sngl(&v)?,
    })
}

/// SUBTOTAL(function_num, ref1, ...): 1-11 count rows that are hidden by hand or in a closed group, 101-111 do not. Rows the filter
/// hides and cells that hold SUBTOTAL or AGGREGATE are left out.
fn subtotal(args: &[Val], cx: &Ctx) -> R<Val> {
    if args.len() < 2 {
        return err("#ERR!");
    }
    each(args, 0, |f| {
        let f = Parser::num(f)?.trunc();
        let (f, rows) = if (101.0..=111.0).contains(&f) { (f - 100.0, Rows::Shown) } else { (f, Rows::Filtered) };
        if !(1.0..=11.0).contains(&f) {
            return err("#VALUE!");
        }
        let mut cells = Vec::new();
        for k in 1..args.len() {
            cells.extend(ref_cells(args, cx, k, rows, true)?);
        }
        agg(f as u32, &cells, false)
    })
}

/// AGGREGATE(function_num, options, ref1, ...) for functions 1-13, or AGGREGATE(function_num, options, array, k) for 14 LARGE,
/// 15 SMALL, 16 PERCENTILE.INC, 17 QUARTILE.INC, 18 PERCENTILE.EXC, 19 QUARTILE.EXC. Options: 0-3 leave out nested SUBTOTAL and
/// AGGREGATE cells, 1, 3, 5 and 7 hidden (filtered) rows, 2, 3, 6 and 7 errors.
fn aggregate(args: &[Val], cx: &Ctx) -> R<Val> {
    if args.len() < 3 {
        return err("#ERR!");
    }
    let f = num(args, 0)?.trunc();
    let opt = opt_num(args, 1, 0.0)?.trunc();
    if !(1.0..=19.0).contains(&f) || !(0.0..=7.0).contains(&opt) {
        return err("#VALUE!");
    }
    let (f, opt) = (f as u32, opt as u32);
    let nested = opt <= 3;
    let hidden = if opt % 2 == 1 { Rows::Shown } else { Rows::All };
    let skip_err = matches!(opt, 2 | 3 | 6 | 7);
    if f <= 13 {
        let mut cells = Vec::new();
        for k in 2..args.len() {
            cells.extend(ref_cells(args, cx, k, hidden, nested)?);
        }
        return agg(f, &cells, skip_err).map(Val::Num);
    }
    if args.len() < 4 {
        return err("#VALUE!");
    }
    let mut s = Vec::new();
    for v in ref_cells(args, cx, 2, hidden, nested)? {
        match v {
            Val::Num(n) => s.push(n),
            Val::Err(c) if !skip_err => return Err(c),
            _ => {}
        }
    }
    sort(&mut s);
    each(args, 3, |k| {
        let k = Parser::num(k)?;
        match f {
            14 => large(&s, k),
            15 => small(&s, k),
            16 => percentile_inc(&s, k),
            17 => quartile_inc(&s, k),
            18 => percentile_exc(&s, k),
            _ => quartile_exc(&s, k),
        }
    })
}

/// Help for formula autocomplete: (name, signature, what it does). Not read yet: `mod.rs` will collect the groups' lists.
pub(crate) const HELP: &[(&str, &str, &str)] = &[
    ("AVERAGEA", "AVERAGEA(value1, [value2], ...)", "Average, with TRUE as 1 and text and FALSE as 0."),
    ("MAXA", "MAXA(value1, [value2], ...)", "Largest value, with TRUE as 1 and text and FALSE as 0."),
    ("MINA", "MINA(value1, [value2], ...)", "Smallest value, with TRUE as 1 and text and FALSE as 0."),
    ("MAXIFS", "MAXIFS(max_range, criteria_range1, criteria1, ...)", "Largest number among the cells that meet all criteria."),
    ("MINIFS", "MINIFS(min_range, criteria_range1, criteria1, ...)", "Smallest number among the cells that meet all criteria."),
    ("STDEVA", "STDEVA(value1, [value2], ...)", "Sample standard deviation, with TRUE as 1 and text as 0."),
    ("STDEVPA", "STDEVPA(value1, [value2], ...)", "Population standard deviation, with TRUE as 1 and text as 0."),
    ("VARA", "VARA(value1, [value2], ...)", "Sample variance, with TRUE as 1 and text as 0."),
    ("VARPA", "VARPA(value1, [value2], ...)", "Population variance, with TRUE as 1 and text as 0."),
    ("LARGE", "LARGE(array, k)", "The k-th largest value."),
    ("SMALL", "SMALL(array, k)", "The k-th smallest value."),
    ("RANK", "RANK(number, ref, [order])", "Rank of a number in a list (0 = largest first)."),
    ("RANK.EQ", "RANK.EQ(number, ref, [order])", "Rank of a number in a list; ties get the top rank."),
    ("RANK.AVG", "RANK.AVG(number, ref, [order])", "Rank of a number in a list; ties get the average rank."),
    ("PERCENTILE", "PERCENTILE(array, k)", "The k-th percentile (k from 0 to 1)."),
    ("PERCENTILE.INC", "PERCENTILE.INC(array, k)", "The k-th percentile (k from 0 to 1, inclusive)."),
    ("PERCENTILE.EXC", "PERCENTILE.EXC(array, k)", "The k-th percentile (k between 0 and 1, exclusive)."),
    ("QUARTILE", "QUARTILE(array, quart)", "A quartile (0 to 4) of the data."),
    ("QUARTILE.INC", "QUARTILE.INC(array, quart)", "A quartile (0 to 4) of the data, inclusive."),
    ("QUARTILE.EXC", "QUARTILE.EXC(array, quart)", "A quartile (1 to 3) of the data, exclusive."),
    ("PERCENTRANK", "PERCENTRANK(array, x, [significance])", "Rank of x in the data as a fraction from 0 to 1."),
    ("PERCENTRANK.INC", "PERCENTRANK.INC(array, x, [significance])", "Rank of x as a fraction from 0 to 1, inclusive."),
    ("PERCENTRANK.EXC", "PERCENTRANK.EXC(array, x, [significance])", "Rank of x as a fraction between 0 and 1, exclusive."),
    ("MODE", "MODE(number1, [number2], ...)", "The most frequent number."),
    ("MODE.SNGL", "MODE.SNGL(number1, [number2], ...)", "The most frequent number."),
    ("MODE.MULT", "MODE.MULT(number1, [number2], ...)", "A column of all the most frequent numbers."),
    ("GEOMEAN", "GEOMEAN(number1, [number2], ...)", "Geometric mean of positive numbers."),
    ("HARMEAN", "HARMEAN(number1, [number2], ...)", "Harmonic mean of positive numbers."),
    ("TRIMMEAN", "TRIMMEAN(array, percent)", "Mean without a fraction of the data at both ends."),
    ("AVEDEV", "AVEDEV(number1, [number2], ...)", "Average absolute deviation from the mean."),
    ("DEVSQ", "DEVSQ(number1, [number2], ...)", "Sum of squared deviations from the mean."),
    ("KURT", "KURT(number1, [number2], ...)", "Kurtosis (excess) of a sample."),
    ("SKEW", "SKEW(number1, [number2], ...)", "Skewness of a sample."),
    ("SKEW.P", "SKEW.P(number1, [number2], ...)", "Skewness of a population."),
    ("STANDARDIZE", "STANDARDIZE(x, mean, standard_dev)", "The z-score of x."),
    ("FREQUENCY", "FREQUENCY(data_array, bins_array)", "A column of counts of values in each bin."),
    ("COUNTUNIQUE", "COUNTUNIQUE(value1, [value2], ...)", "Number of different values."),
    ("CORREL", "CORREL(array1, array2)", "Correlation coefficient of two data sets."),
    ("PEARSON", "PEARSON(array1, array2)", "Pearson correlation coefficient."),
    ("RSQ", "RSQ(known_y's, known_x's)", "Square of the correlation coefficient."),
    ("SLOPE", "SLOPE(known_y's, known_x's)", "Slope of the linear regression line."),
    ("INTERCEPT", "INTERCEPT(known_y's, known_x's)", "Y-intercept of the linear regression line."),
    ("STEYX", "STEYX(known_y's, known_x's)", "Standard error of the predicted y values."),
    ("COVAR", "COVAR(array1, array2)", "Population covariance."),
    ("COVARIANCE.P", "COVARIANCE.P(array1, array2)", "Population covariance."),
    ("COVARIANCE.S", "COVARIANCE.S(array1, array2)", "Sample covariance."),
    ("FORECAST", "FORECAST(x, known_y's, known_x's)", "Predicted y at x by linear regression."),
    ("FORECAST.LINEAR", "FORECAST.LINEAR(x, known_y's, known_x's)", "Predicted y at x by linear regression."),
    ("TREND", "TREND(known_y's, [known_x's], [new_x's], [const])", "Values on the least squares line."),
    ("GROWTH", "GROWTH(known_y's, [known_x's], [new_x's], [const])", "Values on the fitted exponential curve."),
    ("LINEST", "LINEST(known_y's, [known_x's], [const], [stats])", "Least squares line coefficients, with statistics."),
    ("LOGEST", "LOGEST(known_y's, [known_x's], [const], [stats])", "Exponential curve coefficients, with statistics."),
    ("FISHER", "FISHER(x)", "Fisher transformation of x."),
    ("FISHERINV", "FISHERINV(y)", "Inverse of the Fisher transformation."),
    ("PROB", "PROB(x_range, prob_range, lower_limit, [upper_limit])", "Probability that values are between two limits."),
    ("NORM.DIST", "NORM.DIST(x, mean, standard_dev, cumulative)", "Normal distribution."),
    ("NORMDIST", "NORMDIST(x, mean, standard_dev, cumulative)", "Normal distribution."),
    ("NORM.INV", "NORM.INV(probability, mean, standard_dev)", "Inverse of the normal distribution."),
    ("NORMINV", "NORMINV(probability, mean, standard_dev)", "Inverse of the normal distribution."),
    ("NORM.S.DIST", "NORM.S.DIST(z, cumulative)", "Standard normal distribution."),
    ("NORMSDIST", "NORMSDIST(z)", "Standard normal cumulative distribution."),
    ("NORM.S.INV", "NORM.S.INV(probability)", "Inverse of the standard normal distribution."),
    ("NORMSINV", "NORMSINV(probability)", "Inverse of the standard normal distribution."),
    ("LOGNORM.DIST", "LOGNORM.DIST(x, mean, standard_dev, cumulative)", "Lognormal distribution."),
    ("LOGNORMDIST", "LOGNORMDIST(x, mean, standard_dev)", "Lognormal cumulative distribution."),
    ("LOGNORM.INV", "LOGNORM.INV(probability, mean, standard_dev)", "Inverse of the lognormal distribution."),
    ("LOGINV", "LOGINV(probability, mean, standard_dev)", "Inverse of the lognormal distribution."),
    ("T.DIST", "T.DIST(x, deg_freedom, cumulative)", "Student's t distribution (left tail)."),
    ("T.DIST.2T", "T.DIST.2T(x, deg_freedom)", "Two-tailed Student's t distribution."),
    ("T.DIST.RT", "T.DIST.RT(x, deg_freedom)", "Right-tailed Student's t distribution."),
    ("TDIST", "TDIST(x, deg_freedom, tails)", "Student's t distribution, one or two tails."),
    ("T.INV", "T.INV(probability, deg_freedom)", "Left-tailed inverse of the t distribution."),
    ("T.INV.2T", "T.INV.2T(probability, deg_freedom)", "Two-tailed inverse of the t distribution."),
    ("TINV", "TINV(probability, deg_freedom)", "Two-tailed inverse of the t distribution."),
    ("T.TEST", "T.TEST(array1, array2, tails, type)", "Probability from Student's t-test."),
    ("TTEST", "TTEST(array1, array2, tails, type)", "Probability from Student's t-test."),
    ("CHISQ.DIST", "CHISQ.DIST(x, deg_freedom, cumulative)", "Chi-squared distribution (left tail)."),
    ("CHISQ.DIST.RT", "CHISQ.DIST.RT(x, deg_freedom)", "Right-tailed chi-squared distribution."),
    ("CHIDIST", "CHIDIST(x, deg_freedom)", "Right-tailed chi-squared distribution."),
    ("CHISQ.INV", "CHISQ.INV(probability, deg_freedom)", "Left-tailed inverse of the chi-squared distribution."),
    ("CHISQ.INV.RT", "CHISQ.INV.RT(probability, deg_freedom)", "Right-tailed inverse of the chi-squared distribution."),
    ("CHIINV", "CHIINV(probability, deg_freedom)", "Right-tailed inverse of the chi-squared distribution."),
    ("CHISQ.TEST", "CHISQ.TEST(actual_range, expected_range)", "Probability from the chi-squared test of independence."),
    ("CHITEST", "CHITEST(actual_range, expected_range)", "Probability from the chi-squared test of independence."),
    ("F.DIST", "F.DIST(x, deg_freedom1, deg_freedom2, cumulative)", "F distribution (left tail)."),
    ("F.DIST.RT", "F.DIST.RT(x, deg_freedom1, deg_freedom2)", "Right-tailed F distribution."),
    ("FDIST", "FDIST(x, deg_freedom1, deg_freedom2)", "Right-tailed F distribution."),
    ("F.INV", "F.INV(probability, deg_freedom1, deg_freedom2)", "Left-tailed inverse of the F distribution."),
    ("F.INV.RT", "F.INV.RT(probability, deg_freedom1, deg_freedom2)", "Right-tailed inverse of the F distribution."),
    ("FINV", "FINV(probability, deg_freedom1, deg_freedom2)", "Right-tailed inverse of the F distribution."),
    ("F.TEST", "F.TEST(array1, array2)", "Two-tailed probability from the F-test."),
    ("FTEST", "FTEST(array1, array2)", "Two-tailed probability from the F-test."),
    ("BINOM.DIST", "BINOM.DIST(number_s, trials, probability_s, cumulative)", "Binomial distribution."),
    ("BINOMDIST", "BINOMDIST(number_s, trials, probability_s, cumulative)", "Binomial distribution."),
    ("BINOM.DIST.RANGE", "BINOM.DIST.RANGE(trials, probability_s, number_s, [number_s2])", "Binomial probability of a range of successes."),
    ("BINOM.INV", "BINOM.INV(trials, probability_s, alpha)", "Smallest successes with cumulative binomial at least alpha."),
    ("CRITBINOM", "CRITBINOM(trials, probability_s, alpha)", "Smallest successes with cumulative binomial at least alpha."),
    ("NEGBINOM.DIST", "NEGBINOM.DIST(number_f, number_s, probability_s, cumulative)", "Negative binomial distribution."),
    ("NEGBINOMDIST", "NEGBINOMDIST(number_f, number_s, probability_s)", "Negative binomial probability."),
    ("HYPGEOM.DIST", "HYPGEOM.DIST(sample_s, number_sample, population_s, number_pop, cumulative)", "Hypergeometric distribution."),
    ("HYPGEOMDIST", "HYPGEOMDIST(sample_s, number_sample, population_s, number_pop)", "Hypergeometric probability."),
    ("POISSON.DIST", "POISSON.DIST(x, mean, cumulative)", "Poisson distribution."),
    ("POISSON", "POISSON(x, mean, cumulative)", "Poisson distribution."),
    ("EXPON.DIST", "EXPON.DIST(x, lambda, cumulative)", "Exponential distribution."),
    ("EXPONDIST", "EXPONDIST(x, lambda, cumulative)", "Exponential distribution."),
    ("GAMMA", "GAMMA(number)", "The gamma function."),
    ("GAMMA.DIST", "GAMMA.DIST(x, alpha, beta, cumulative)", "Gamma distribution."),
    ("GAMMADIST", "GAMMADIST(x, alpha, beta, cumulative)", "Gamma distribution."),
    ("GAMMA.INV", "GAMMA.INV(probability, alpha, beta)", "Inverse of the gamma distribution."),
    ("GAMMAINV", "GAMMAINV(probability, alpha, beta)", "Inverse of the gamma distribution."),
    ("GAMMALN", "GAMMALN(x)", "Natural logarithm of the gamma function."),
    ("GAMMALN.PRECISE", "GAMMALN.PRECISE(x)", "Natural logarithm of the gamma function."),
    ("BETA.DIST", "BETA.DIST(x, alpha, beta, cumulative, [A], [B])", "Beta distribution."),
    ("BETADIST", "BETADIST(x, alpha, beta, [A], [B])", "Beta cumulative distribution."),
    ("BETA.INV", "BETA.INV(probability, alpha, beta, [A], [B])", "Inverse of the beta distribution."),
    ("BETAINV", "BETAINV(probability, alpha, beta, [A], [B])", "Inverse of the beta distribution."),
    ("WEIBULL.DIST", "WEIBULL.DIST(x, alpha, beta, cumulative)", "Weibull distribution."),
    ("WEIBULL", "WEIBULL(x, alpha, beta, cumulative)", "Weibull distribution."),
    ("CONFIDENCE", "CONFIDENCE(alpha, standard_dev, size)", "Confidence interval half-width, normal distribution."),
    ("CONFIDENCE.NORM", "CONFIDENCE.NORM(alpha, standard_dev, size)", "Confidence interval half-width, normal distribution."),
    ("CONFIDENCE.T", "CONFIDENCE.T(alpha, standard_dev, size)", "Confidence interval half-width, t distribution."),
    ("Z.TEST", "Z.TEST(array, x, [sigma])", "One-tailed probability from the z-test."),
    ("ZTEST", "ZTEST(array, x, [sigma])", "One-tailed probability from the z-test."),
    ("PHI", "PHI(x)", "Standard normal density at x."),
    ("GAUSS", "GAUSS(z)", "Probability that a standard normal value is between 0 and z."),
    ("SUBTOTAL", "SUBTOTAL(function_num, ref1, [ref2], ...)", "Subtotal of a list, without filtered rows."),
    ("AGGREGATE", "AGGREGATE(function_num, options, ref1, ...)", "Aggregate that can skip errors and hidden rows."),
];
