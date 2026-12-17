//! Spreadsheet analysis: pivot tables, conditional formatting results, filters by condition and colour, sparklines.
//!
//! Pure helpers over plain grids: a pivot is computed from a header row plus data rows, the conditional-format
//! helpers turn values into the fractions/colours/buckets a renderer draws, filters return the indices of the
//! rows that stay visible, and sparklines normalise a series to unit-square points/bars. Nothing here mutates a
//! [`Sheet`](crate::Sheet) or knows about pixels.

use crate::sheet_tools::compare_values;
use crate::value::{parse_number, Value};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Pivot tables
// ---------------------------------------------------------------------------

/// How a pivot aggregates its value field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agg {
    /// Sum of the numeric values.
    Sum,
    /// Count of the numeric values.
    Count,
    /// Count of the non-blank values (text included).
    CountA,
    /// Mean of the numeric values.
    Average,
    Min,
    Max,
    /// Product of the numeric values.
    Product,
}

/// Which fields a pivot groups by and aggregates. Field indices are column indices into the header/rows;
/// a missing cell (ragged row, out-of-range field) counts as blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PivotSpec {
    pub row_fields: Vec<usize>,
    pub col_fields: Vec<usize>,
    pub value_field: usize,
    pub agg: Agg,
    /// A total column on the right (each row key aggregated over all column keys).
    pub row_totals: bool,
    /// A total row at the bottom (each column key aggregated over all row keys).
    pub col_totals: bool,
}

impl PivotSpec {
    pub fn new(row_fields: Vec<usize>, col_fields: Vec<usize>, value_field: usize, agg: Agg) -> Self {
        PivotSpec { row_fields, col_fields, value_field, agg, row_totals: true, col_totals: true }
    }
}

/// A computed pivot. `cells[r][c]` aggregates the data rows whose row key is `row_keys[r]` and column key is
/// `col_keys[c]`; `None` means no data row falls in that cell (or, for numeric aggregations, none of its values
/// is numeric) and renders blank. Keys are sorted in Excel order (numbers, then text, blanks last); a blank key
/// component is `""` (render it as "(blank)"). With no row (column) fields there is a single empty key.
#[derive(Debug, Clone, PartialEq)]
pub struct PivotTable {
    pub row_keys: Vec<Vec<String>>,
    pub col_keys: Vec<Vec<String>>,
    pub cells: Vec<Vec<Option<f64>>>,
    /// Per row key, aggregated over all data with that key — from the underlying rows, not the cells, so an
    /// average total is the true mean. Empty unless the spec asked for row totals.
    pub row_totals: Vec<Option<f64>>,
    /// Per column key, aggregated over all data with that key. Empty unless the spec asked for column totals.
    pub col_totals: Vec<Option<f64>>,
    /// Aggregated over every data row; `None` unless both totals were asked for (or there is no data).
    pub grand_total: Option<f64>,
    /// Header of the value field, for labelling.
    pub value_name: String,
}

impl PivotTable {
    /// The pivot as a text grid: a header row (row-field names, then column keys joined with " / ", then
    /// "Grand Total" when row totals are present), one row per row key, and a "Grand Total" row when column
    /// totals are present. Blank keys render as "(blank)" and missing cells as "".
    pub fn to_string_grid(&self, headers: &[String], spec: &PivotSpec) -> Vec<Vec<String>> {
        let name = |f: usize| headers.get(f).cloned().unwrap_or_default();
        let label = |key: &[String]| {
            key.iter().map(|k| if k.is_empty() { "(blank)" } else { k.as_str() }).collect::<Vec<_>>().join(" / ")
        };
        let num = |v: Option<f64>| v.map(crate::numfmt::fmt).unwrap_or_default();
        let mut grid = Vec::new();
        let mut head: Vec<String> = spec.row_fields.iter().map(|&f| name(f)).collect();
        if spec.row_fields.is_empty() {
            head.push(self.value_name.clone());
        }
        head.extend(self.col_keys.iter().map(|k| if k.is_empty() { self.value_name.clone() } else { label(k) }));
        if !self.row_totals.is_empty() {
            head.push("Grand Total".to_string());
        }
        grid.push(head);
        for (r, key) in self.row_keys.iter().enumerate() {
            let mut row: Vec<String> = if key.is_empty() {
                vec![self.value_name.clone()]
            } else {
                key.iter().map(|k| if k.is_empty() { "(blank)".to_string() } else { k.clone() }).collect()
            };
            row.extend(self.cells[r].iter().map(|&v| num(v)));
            if !self.row_totals.is_empty() {
                row.push(num(self.row_totals[r]));
            }
            grid.push(row);
        }
        if !self.col_totals.is_empty() {
            let mut row = vec!["Grand Total".to_string()];
            row.extend(std::iter::repeat_with(String::new).take(spec.row_fields.len().saturating_sub(1)));
            row.extend(self.col_totals.iter().map(|&v| num(v)));
            if !self.row_totals.is_empty() {
                row.push(num(self.grand_total));
            }
            grid.push(row);
        }
        grid
    }
}

/// One source cell, reduced to what grouping/aggregation needs.
#[derive(Clone)]
enum Cell {
    Blank,
    Num(f64),
    Text(String),
}

impl Cell {
    fn key_text(&self) -> String {
        match self {
            Cell::Blank => String::new(),
            Cell::Num(n) => crate::numfmt::fmt(*n),
            Cell::Text(t) => t.clone(),
        }
    }
}

fn aggregate(values: &[Cell], agg: Agg) -> Option<f64> {
    let nums: Vec<f64> = values.iter().filter_map(|c| if let Cell::Num(n) = c { Some(*n) } else { None }).collect();
    match agg {
        Agg::Count => Some(nums.len() as f64),
        Agg::CountA => Some(values.iter().filter(|c| !matches!(c, Cell::Blank)).count() as f64),
        Agg::Sum => (!nums.is_empty()).then(|| nums.iter().sum()),
        Agg::Average => (!nums.is_empty()).then(|| nums.iter().sum::<f64>() / nums.len() as f64),
        Agg::Min => nums.iter().copied().reduce(f64::min),
        Agg::Max => nums.iter().copied().reduce(f64::max),
        Agg::Product => (!nums.is_empty()).then(|| nums.iter().product()),
    }
}

/// Sorts distinct keys in Excel order, component by component (numeric components numerically, blanks last).
fn sort_keys(keys: &mut Vec<Vec<String>>) {
    let as_value = |s: &str| match parse_number(s) {
        Some(n) if !s.is_empty() => Value::Number(n),
        _ => Value::Text(s.to_string()),
    };
    keys.sort_by(|a, b| {
        for (x, y) in a.iter().zip(b.iter()) {
            let ord = compare_values(&as_value(x), &as_value(y), false);
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }
        a.len().cmp(&b.len())
    });
}

fn pivot_cells(headers: &[String], rows: &[Vec<Cell>], spec: &PivotSpec) -> PivotTable {
    let key_of = |row: &[Cell], fields: &[usize]| -> Vec<String> {
        fields.iter().map(|&f| row.get(f).map(Cell::key_text).unwrap_or_default()).collect()
    };
    let mut row_keys: Vec<Vec<String>> = Vec::new();
    let mut col_keys: Vec<Vec<String>> = Vec::new();
    // (row key, col key) -> value cells; row key -> values; col key -> values; all values.
    let mut by_cell: BTreeMap<(Vec<String>, Vec<String>), Vec<Cell>> = BTreeMap::new();
    let mut by_row: BTreeMap<Vec<String>, Vec<Cell>> = BTreeMap::new();
    let mut by_col: BTreeMap<Vec<String>, Vec<Cell>> = BTreeMap::new();
    let mut all: Vec<Cell> = Vec::new();
    for row in rows {
        let rk = key_of(row, &spec.row_fields);
        let ck = key_of(row, &spec.col_fields);
        if !row_keys.contains(&rk) {
            row_keys.push(rk.clone());
        }
        if !col_keys.contains(&ck) {
            col_keys.push(ck.clone());
        }
        let value = row.get(spec.value_field).cloned().unwrap_or(Cell::Blank);
        by_cell.entry((rk.clone(), ck.clone())).or_default().push(value.clone());
        by_row.entry(rk).or_default().push(value.clone());
        by_col.entry(ck).or_default().push(value.clone());
        all.push(value);
    }
    if row_keys.is_empty() {
        row_keys.push(Vec::new());
    }
    if col_keys.is_empty() {
        col_keys.push(Vec::new());
    }
    sort_keys(&mut row_keys);
    sort_keys(&mut col_keys);
    let cells = row_keys
        .iter()
        .map(|rk| {
            col_keys
                .iter()
                .map(|ck| by_cell.get(&(rk.clone(), ck.clone())).and_then(|vs| aggregate(vs, spec.agg)))
                .collect()
        })
        .collect();
    PivotTable {
        row_totals: if spec.row_totals {
            row_keys.iter().map(|rk| by_row.get(rk).and_then(|vs| aggregate(vs, spec.agg))).collect()
        } else {
            Vec::new()
        },
        col_totals: if spec.col_totals {
            col_keys.iter().map(|ck| by_col.get(ck).and_then(|vs| aggregate(vs, spec.agg))).collect()
        } else {
            Vec::new()
        },
        grand_total: if spec.row_totals && spec.col_totals && !all.is_empty() {
            aggregate(&all, spec.agg)
        } else {
            None
        },
        row_keys,
        col_keys,
        cells,
        value_name: headers.get(spec.value_field).cloned().unwrap_or_default(),
    }
}

/// Computes a pivot over text rows (the header row is separate). Cell text that parses as a number aggregates
/// as a number; other text counts only towards [`Agg::CountA`]; `""` is blank.
pub fn pivot(headers: &[String], rows: &[Vec<String>], spec: &PivotSpec) -> PivotTable {
    let cells: Vec<Vec<Cell>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|s| {
                    if s.is_empty() {
                        Cell::Blank
                    } else if let Some(n) = parse_number(s) {
                        Cell::Num(n)
                    } else {
                        Cell::Text(s.clone())
                    }
                })
                .collect()
        })
        .collect();
    pivot_cells(headers, &cells, spec)
}

/// Computes a pivot over evaluated values: numbers aggregate, text/booleans/errors group by their display text
/// and count only towards [`Agg::CountA`], empty text is blank.
pub fn pivot_values(headers: &[String], rows: &[Vec<Value>], spec: &PivotSpec) -> PivotTable {
    let cells: Vec<Vec<Cell>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|v| match v {
                    Value::Number(n) => Cell::Num(*n),
                    Value::Text(t) if t.is_empty() => Cell::Blank,
                    other => Cell::Text(other.display()),
                })
                .collect()
        })
        .collect();
    pivot_cells(headers, &cells, spec)
}

// ---------------------------------------------------------------------------
// Conditional formatting evaluation
// ---------------------------------------------------------------------------

/// An RGB colour (alpha is the renderer's business; `to_argb` writes an opaque alpha).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }
    /// From a packed ARGB word as used by `CellFmt` fills (alpha ignored).
    pub fn from_argb(argb: u32) -> Self {
        Rgb { r: (argb >> 16) as u8, g: (argb >> 8) as u8, b: argb as u8 }
    }
    pub fn to_argb(self) -> u32 {
        0xFF00_0000 | (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }
    /// Linear interpolation towards `other`; `t` is clamped to 0..=1.
    pub fn lerp(self, other: Rgb, t: f64) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
        Rgb { r: mix(self.r, other.r), g: mix(self.g, other.g), b: mix(self.b, other.b) }
    }
}

/// Where `value` sits between `min` and `max`, as a data-bar length fraction in 0..=1 (values outside clamp).
/// A degenerate range (`max <= min`) gives 1 at or above `max`, else 0.
pub fn data_bar_fraction(value: f64, min: f64, max: f64) -> f64 {
    if max <= min {
        return if value >= max { 1.0 } else { 0.0 };
    }
    ((value - min) / (max - min)).clamp(0.0, 1.0)
}

/// Data-bar fractions for a whole range, scaled by its own minimum and maximum. Non-finite values get 0 and do
/// not affect the scale.
pub fn data_bar_fractions(values: &[f64]) -> Vec<f64> {
    let (min, max) = finite_min_max(values).unwrap_or((0.0, 0.0));
    values.iter().map(|&v| if v.is_finite() { data_bar_fraction(v, min, max) } else { 0.0 }).collect()
}

/// A signed data bar as `(start, end)` fractions of the cell width, for ranges spanning zero: the bar runs from
/// the zero axis to the value, so negative bars extend left of the axis. `min`/`max` are widened to include 0.
pub fn data_bar_signed(value: f64, min: f64, max: f64) -> (f64, f64) {
    let (min, max) = (min.min(0.0), max.max(0.0));
    let zero = data_bar_fraction(0.0, min, max);
    let at = data_bar_fraction(value, min, max);
    (zero.min(at), zero.max(at))
}

fn finite_min_max(values: &[f64]) -> Option<(f64, f64)> {
    let mut it = values.iter().copied().filter(|v| v.is_finite());
    let first = it.next()?;
    Some(it.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}

/// The `p`-th percentile (0..=100, clamped) of `values`, linearly interpolated between closest ranks — the
/// method Excel's `PERCENTILE.INC` uses. `None` for no finite values.
pub fn percentile(values: &[f64], p: f64) -> Option<f64> {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = (p.clamp(0.0, 100.0) / 100.0) * (sorted.len() - 1) as f64;
    let (lo, hi) = (rank.floor() as usize, rank.ceil() as usize);
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (rank - lo as f64))
}

/// Where a colour-scale stop sits, as in Excel's rule editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalePoint {
    Min,
    Max,
    Number(f64),
    /// 0..=100.
    Percentile(f64),
    /// 0..=100 percent of the way from the range minimum to its maximum.
    Percent(f64),
}

impl ScalePoint {
    /// The data value this stop sits at, given the range being formatted.
    pub fn resolve(self, values: &[f64]) -> Option<f64> {
        let (min, max) = finite_min_max(values)?;
        Some(match self {
            ScalePoint::Min => min,
            ScalePoint::Max => max,
            ScalePoint::Number(n) => n,
            ScalePoint::Percentile(p) => percentile(values, p)?,
            ScalePoint::Percent(p) => min + (max - min) * (p.clamp(0.0, 100.0) / 100.0),
        })
    }
}

/// Two-colour scale: `low` at/below `min`, `high` at/above `max`, interpolated between.
pub fn color_scale_2(value: f64, min: f64, max: f64, low: Rgb, high: Rgb) -> Rgb {
    low.lerp(high, data_bar_fraction(value, min, max))
}

/// Three-colour scale through a midpoint: `low`→`mid` below `mid_at`, `mid`→`high` above it.
pub fn color_scale_3(value: f64, min: f64, mid_at: f64, max: f64, low: Rgb, mid: Rgb, high: Rgb) -> Rgb {
    if value <= mid_at {
        low.lerp(mid, data_bar_fraction(value, min, mid_at))
    } else {
        mid.lerp(high, data_bar_fraction(value, mid_at, max))
    }
}

/// Colours for a whole range under a colour scale of two or more stops (stops are sorted by resolved value;
/// values beyond the end stops take the end colours). Fewer than two stops, or no finite values, colours
/// everything with the first stop (or black when there are none).
pub fn color_scale(values: &[f64], stops: &[(ScalePoint, Rgb)]) -> Vec<Rgb> {
    let fallback = stops.first().map(|s| s.1).unwrap_or(Rgb::new(0, 0, 0));
    let mut resolved: Vec<(f64, Rgb)> = stops.iter().filter_map(|(p, c)| p.resolve(values).map(|v| (v, *c))).collect();
    if resolved.len() < 2 {
        return vec![fallback; values.len()];
    }
    resolved.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    values
        .iter()
        .map(|&v| {
            if !v.is_finite() || v <= resolved[0].0 {
                return resolved[0].1;
            }
            for pair in resolved.windows(2) {
                let ((at0, c0), (at1, c1)) = (pair[0], pair[1]);
                if v <= at1 {
                    return c0.lerp(c1, data_bar_fraction(v, at0, at1));
                }
            }
            resolved[resolved.len() - 1].1
        })
        .collect()
}

/// Which icon of an icon set `value` gets, given ascending `thresholds`: the count of thresholds the value
/// reaches or passes, so bucket 0 is below the first threshold and the top bucket is `thresholds.len()`.
pub fn icon_bucket(value: f64, thresholds: &[f64]) -> usize {
    thresholds.iter().filter(|&&t| value >= t).count()
}

/// Icon buckets splitting `values` into `icons` equal-width bands between the range minimum and maximum
/// (Excel's default icon-set behaviour). All-equal values land in the top bucket; non-finite values in bucket 0.
pub fn icon_buckets(values: &[f64], icons: usize) -> Vec<usize> {
    if icons == 0 {
        return vec![0; values.len()];
    }
    let Some((min, max)) = finite_min_max(values) else { return vec![0; values.len()] };
    let thresholds: Vec<f64> = (1..icons).map(|i| min + (max - min) * i as f64 / icons as f64).collect();
    values.iter().map(|&v| if v.is_finite() { icon_bucket(v, &thresholds) } else { 0 }).collect()
}

/// A top/bottom/average conditional-format rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RankRule {
    /// The `n` largest values, ties at the cutoff included.
    TopN(usize),
    /// The `n` smallest values, ties at the cutoff included.
    BottomN(usize),
    /// The top `p` percent of values by count (rounded up, at least one), ties included.
    TopPercent(f64),
    BottomPercent(f64),
    AboveAverage,
    BelowAverage,
    /// Exactly the mean (within a relative epsilon, since means rarely land exactly).
    EqualAverage,
}

/// Which of `values` a [`RankRule`] highlights. Non-finite values never match and are excluded from the ranking
/// and the mean.
pub fn rank_rule_matches(values: &[f64], rule: RankRule) -> Vec<bool> {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return vec![false; values.len()];
    }
    let count_for = |p: f64| ((p.clamp(0.0, 100.0) / 100.0) * finite.len() as f64).ceil() as usize;
    let (top, n) = match rule {
        RankRule::TopN(n) => (true, n),
        RankRule::BottomN(n) => (false, n),
        RankRule::TopPercent(p) => (true, count_for(p).max(1)),
        RankRule::BottomPercent(p) => (false, count_for(p).max(1)),
        RankRule::AboveAverage | RankRule::BelowAverage | RankRule::EqualAverage => {
            let mean = finite.iter().sum::<f64>() / finite.len() as f64;
            return values
                .iter()
                .map(|&v| {
                    v.is_finite()
                        && match rule {
                            RankRule::AboveAverage => v > mean,
                            RankRule::BelowAverage => v < mean,
                            _ => (v - mean).abs() <= 1e-9 * mean.abs().max(1.0),
                        }
                })
                .collect();
        }
    };
    if n == 0 {
        return vec![false; values.len()];
    }
    let mut sorted = finite;
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // The cutoff value: the n-th from the relevant end. Ties at the cutoff all match, as in Excel.
    let cutoff = if top { sorted[sorted.len() - n.min(sorted.len())] } else { sorted[n.min(sorted.len()) - 1] };
    values.iter().map(|&v| v.is_finite() && if top { v >= cutoff } else { v <= cutoff }).collect()
}

// ---------------------------------------------------------------------------
// Filters by condition and colour
// ---------------------------------------------------------------------------

/// A custom-filter comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    /// Between `value` and `value2`, inclusive (order does not matter).
    Between,
    NotBetween,
    Contains,
    NotContains,
    BeginsWith,
    EndsWith,
    Blank,
    NotBlank,
}

/// One filter condition on a column. A row stays visible when it meets every criterion (Excel's AND across
/// columns). Comparisons are numeric when both sides parse as numbers, otherwise case-insensitive text;
/// `Eq`/`Ne` on text support Excel wildcards (`*` any run, `?` one character, `~` escapes the next character).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterCriterion {
    pub col: usize,
    pub op: FilterOp,
    pub value: String,
    /// Second bound for `Between` / `NotBetween`; ignored otherwise.
    pub value2: String,
}

impl FilterCriterion {
    pub fn new(col: usize, op: FilterOp, value: &str) -> Self {
        FilterCriterion { col, op, value: value.to_string(), value2: String::new() }
    }
    pub fn between(col: usize, low: &str, high: &str) -> Self {
        FilterCriterion { col, op: FilterOp::Between, value: low.to_string(), value2: high.to_string() }
    }
}

/// Excel wildcard match (`*`, `?`, `~` escape), case-insensitive.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // Classic two-pointer glob match with backtracking on the last '*'.
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut star_t) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '~' && pi + 1 < p.len() {
            if p[pi + 1] == t[ti] {
                pi += 2;
                ti += 1;
                continue;
            }
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
            continue;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            star_t = ti;
            pi += 1;
            continue;
        }
        if star != usize::MAX {
            pi = star + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Whether one cell's shown text meets a criterion (the criterion's column is ignored here).
pub fn matches_criterion(cell: &str, crit: &FilterCriterion) -> bool {
    use FilterOp::*;
    let blank = cell.is_empty();
    match crit.op {
        Blank => return blank,
        NotBlank => return !blank,
        Contains => return cell.to_lowercase().contains(&crit.value.to_lowercase()),
        NotContains => return !cell.to_lowercase().contains(&crit.value.to_lowercase()),
        BeginsWith => return cell.to_lowercase().starts_with(&crit.value.to_lowercase()),
        EndsWith => return cell.to_lowercase().ends_with(&crit.value.to_lowercase()),
        _ => {}
    }
    // Ordering comparisons never match a blank cell (use Blank/NotBlank for those); otherwise numeric when
    // both sides are numbers, else case-insensitive text.
    if blank && matches!(crit.op, Gt | Ge | Lt | Le | Between | NotBetween) {
        return false;
    }
    let cmp = |other: &str| -> std::cmp::Ordering {
        match (parse_number(cell), parse_number(other)) {
            (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
            _ => cell.to_lowercase().cmp(&other.to_lowercase()),
        }
    };
    use std::cmp::Ordering::*;
    match crit.op {
        Eq | Ne => {
            let equal = match (parse_number(cell), parse_number(&crit.value)) {
                (Some(a), Some(b)) => a == b,
                _ => wildcard_match(&crit.value, cell),
            };
            equal == (crit.op == Eq)
        }
        Gt => cmp(&crit.value) == Greater,
        Ge => cmp(&crit.value) != Less,
        Lt => cmp(&crit.value) == Less,
        Le => cmp(&crit.value) != Greater,
        Between | NotBetween => {
            // Bounds given high-first still work.
            let bounds_reversed = match (parse_number(&crit.value), parse_number(&crit.value2)) {
                (Some(a), Some(b)) => a > b,
                _ => crit.value.to_lowercase() > crit.value2.to_lowercase(),
            };
            let (lo, hi) = if bounds_reversed { (&crit.value2, &crit.value) } else { (&crit.value, &crit.value2) };
            let inside = cmp(lo) != Less && cmp(hi) != Greater;
            inside == (crit.op == Between)
        }
        _ => unreachable!("text operators handled above"),
    }
}

/// Indices of the rows that stay visible under `criteria` (all must hold). With `has_header`, row 0 is always
/// visible and included; criteria apply to the rows below it. No criteria means every row is visible.
pub fn filter_rows(rows: &[Vec<String>], criteria: &[FilterCriterion], has_header: bool) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(i, row)| {
            (has_header && *i == 0)
                || criteria.iter().all(|c| matches_criterion(row.get(c.col).map(String::as_str).unwrap_or(""), c))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Indices of rows whose fill in column `col` is one of `colours` (packed ARGB, as in `CellFmt.fill`; 0 means
/// no fill, so including 0 keeps unfilled cells). `fills` is a grid parallel to the data. With `has_header`,
/// row 0 is always visible and included.
pub fn filter_by_colour(fills: &[Vec<u32>], col: usize, colours: &[u32], has_header: bool) -> Vec<usize> {
    fills
        .iter()
        .enumerate()
        .filter(|(i, row)| (has_header && *i == 0) || colours.contains(&row.get(col).copied().unwrap_or(0)))
        .map(|(i, _)| i)
        .collect()
}

/// [`filter_by_colour`] for a single column of fills (or font colours — the comparison is the same).
pub fn filter_by_fill(fills: &[u32], colours: &[u32], has_header: bool) -> Vec<usize> {
    fills
        .iter()
        .enumerate()
        .filter(|(i, f)| (has_header && *i == 0) || colours.contains(f))
        .map(|(i, _)| i)
        .collect()
}

/// The distinct fill colours present in column `col`, in first-appearance order — the choices a
/// filter-by-colour menu offers. `include_none` keeps 0 (no fill) in the list.
pub fn distinct_colours(fills: &[Vec<u32>], col: usize, has_header: bool, include_none: bool) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for (i, row) in fills.iter().enumerate() {
        if has_header && i == 0 {
            continue;
        }
        let c = row.get(col).copied().unwrap_or(0);
        if (include_none || c != 0) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Sparklines
// ---------------------------------------------------------------------------

/// Sparkline style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SparkKind {
    Line,
    Column,
    /// A block above the axis for positive values, below for negative, nothing for zero.
    WinLoss,
}

/// Sparkline axis options. `min`/`max` fix the axis ends (Excel's "custom" axis); unset ends come from the data.
/// For column sparklines the axis always includes zero unless an end is fixed past it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkOptions {
    pub kind: SparkKind,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Default for SparkOptions {
    fn default() -> Self {
        SparkOptions { kind: SparkKind::Line, min: None, max: None }
    }
}

impl SparkOptions {
    pub fn of(kind: SparkKind) -> Self {
        SparkOptions { kind, ..Default::default() }
    }
}

/// One sparkline point in the unit square: `x` across, `y` up from the bottom (both 0..=1). A blank or
/// non-finite value has `y: None` (a gap in a line, no column) and keeps its `x` slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkPoint {
    pub x: f64,
    pub y: Option<f64>,
    pub value: Option<f64>,
}

/// The axis range a sparkline uses: fixed ends where given, data ends otherwise, widened to include zero for
/// column/win-loss. A flat range is padded by 0.5 each side so points sit mid-height.
fn spark_axis(values: &[Option<f64>], opts: &SparkOptions) -> (f64, f64) {
    let finite: Vec<f64> = values.iter().flatten().copied().filter(|v| v.is_finite()).collect();
    let (data_min, data_max) = finite_min_max(&finite).unwrap_or((0.0, 0.0));
    let mut min = opts.min.unwrap_or(data_min);
    let mut max = opts.max.unwrap_or(data_max);
    if opts.kind != SparkKind::Line {
        if opts.min.is_none() {
            min = min.min(0.0);
        }
        if opts.max.is_none() {
            max = max.max(0.0);
        }
    }
    if max <= min {
        min -= 0.5;
        max += 0.5;
    }
    (min, max)
}

/// Normalises a series to sparkline points. `x` spreads evenly across 0..=1 (a single point sits at 0.5); `y`
/// is the value's height between the axis ends, clamped. Win/loss points sit at 1 (positive), 0 (negative) or
/// 0.5 (zero).
pub fn sparkline_points(values: &[Option<f64>], opts: &SparkOptions) -> Vec<SparkPoint> {
    let (min, max) = spark_axis(values, opts);
    let n = values.len();
    values
        .iter()
        .enumerate()
        .map(|(i, &value)| {
            let x = if n <= 1 { 0.5 } else { i as f64 / (n - 1) as f64 };
            let value = value.filter(|v| v.is_finite());
            let y = value.map(|v| match opts.kind {
                SparkKind::WinLoss => {
                    if v > 0.0 {
                        1.0
                    } else if v < 0.0 {
                        0.0
                    } else {
                        0.5
                    }
                }
                _ => data_bar_fraction(v, min, max),
            });
            SparkPoint { x, y, value }
        })
        .collect()
}

/// One sparkline column/win-loss block in the unit square: it spans `bottom..=top` vertically (y up) and
/// `x..=x+width` horizontally.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkBar {
    pub x: f64,
    pub width: f64,
    pub bottom: f64,
    pub top: f64,
    /// Whether the value is positive (colour choice); zero counts as not positive.
    pub positive: bool,
    pub value: f64,
}

/// Bars for a column or win/loss sparkline; blanks (and, for win/loss, zeros) are `None`. Column bars run from
/// the zero line to the value, so negatives hang below the axis. Bars fill 80% of their slot, centred.
/// A [`SparkKind::Line`] option is treated as column.
pub fn sparkline_bars(values: &[Option<f64>], opts: &SparkOptions) -> Vec<Option<SparkBar>> {
    let (min, max) = spark_axis(values, &SparkOptions { kind: SparkKind::Column, ..*opts });
    let zero = data_bar_fraction(0.0, min, max);
    let n = values.len().max(1);
    let slot = 1.0 / n as f64;
    values
        .iter()
        .enumerate()
        .map(|(i, &value)| {
            let v = value.filter(|v| v.is_finite())?;
            let (bottom, top) = match opts.kind {
                SparkKind::WinLoss => {
                    if v > 0.0 {
                        (0.5, 1.0)
                    } else if v < 0.0 {
                        (0.0, 0.5)
                    } else {
                        return None;
                    }
                }
                _ => {
                    let at = data_bar_fraction(v, min, max);
                    (zero.min(at), zero.max(at))
                }
            };
            Some(SparkBar { x: i as f64 * slot + slot * 0.1, width: slot * 0.8, bottom, top, positive: v > 0.0, value: v })
        })
        .collect()
}

/// A sparkline series from cell text: numbers become points, blanks and text become gaps.
pub fn sparkline_from_text(values: &[String]) -> Vec<Option<f64>> {
    values.iter().map(|s| parse_number(s)).collect()
}
