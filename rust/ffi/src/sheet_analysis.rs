//! FFI for documents_core::sheet_analysis: pivot tables, conditional-format helpers (data bars, colour
//! scales, icon sets, top/bottom rules) and sparkline geometry. All values are plain numbers; a blank or
//! non-numeric cell is passed as NaN and never matches / leaves a gap.

use documents_core as core;
use core::sheet_analysis as analysis;

/// A computed pivot. `headers` + `rows` are the ready-to-paste text grid (header row, one row per row key,
/// a "Grand Total" row/column); the structured fields mirror the core PivotTable: `cells[r][c]` aggregates
/// row key `row_keys[r]` x column key `col_keys[c]`, NaN where there is no data. `row_totals`/`col_totals`
/// align with the keys (NaN = none) and `grand_total` is NaN when there is no data.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PivotRec {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub row_keys: Vec<Vec<String>>,
    pub col_keys: Vec<Vec<String>>,
    pub cells: Vec<Vec<f64>>,
    pub row_totals: Vec<f64>,
    pub col_totals: Vec<f64>,
    pub grand_total: f64,
    pub value_name: String,
}

/// Pivot over a header row plus data rows (shown texts; numeric text aggregates as a number).
/// `row_fields`/`col_fields`/`value_field` are column indices; `agg`: 0 sum, 1 count, 2 counta (non-blank),
/// 3 average, 4 min, 5 max, 6 product. Row and column grand totals are always included.
/// Kotlin: `pivot(headers, rows, rowFields, colFields, valueField, agg)`.
#[uniffi::export]
pub fn pivot(headers: Vec<String>, rows: Vec<Vec<String>>, row_fields: Vec<u32>, col_fields: Vec<u32>, value_field: u32, agg: u8) -> PivotRec {
    let agg = match agg {
        1 => analysis::Agg::Count,
        2 => analysis::Agg::CountA,
        3 => analysis::Agg::Average,
        4 => analysis::Agg::Min,
        5 => analysis::Agg::Max,
        6 => analysis::Agg::Product,
        _ => analysis::Agg::Sum,
    };
    let spec = analysis::PivotSpec::new(
        row_fields.iter().map(|&f| f as usize).collect(),
        col_fields.iter().map(|&f| f as usize).collect(),
        value_field as usize,
        agg,
    );
    let table = analysis::pivot(&headers, &rows, &spec);
    let mut grid = table.to_string_grid(&headers, &spec).into_iter();
    let nan = |v: Option<f64>| v.unwrap_or(f64::NAN);
    PivotRec {
        headers: grid.next().unwrap_or_default(),
        rows: grid.collect(),
        row_keys: table.row_keys,
        col_keys: table.col_keys,
        cells: table.cells.into_iter().map(|row| row.into_iter().map(nan).collect()).collect(),
        row_totals: table.row_totals.into_iter().map(nan).collect(),
        col_totals: table.col_totals.into_iter().map(nan).collect(),
        grand_total: nan(table.grand_total),
        value_name: table.value_name,
    }
}

/// Data-bar length fractions (0..=1) for a range, scaled by its own min/max; NaN values get 0.
/// Kotlin: `dataBarFractions(values)`.
#[uniffi::export]
pub fn data_bar_fractions(values: Vec<f64>) -> Vec<f64> {
    analysis::data_bar_fractions(&values)
}

/// Colour-scale colours (opaque ARGB) for a range: `low` at the minimum, `high` at the maximum.
/// `mid` 0 gives a 2-colour scale; otherwise `mid` sits at the `mid_percentile` percentile (0..=100;
/// values outside (0, 100) mean the median, 50). Kotlin: `colorScaleColors(values, low, mid, high, midPercentile)`.
#[uniffi::export]
pub fn color_scale_colors(values: Vec<f64>, low: u32, mid: u32, high: u32, mid_percentile: f64) -> Vec<u32> {
    use analysis::{Rgb, ScalePoint};
    let mut stops = vec![(ScalePoint::Min, Rgb::from_argb(low))];
    if mid != 0 {
        let p = if mid_percentile > 0.0 && mid_percentile < 100.0 { mid_percentile } else { 50.0 };
        stops.push((ScalePoint::Percentile(p), Rgb::from_argb(mid)));
    }
    stops.push((ScalePoint::Max, Rgb::from_argb(high)));
    analysis::color_scale(&values, &stops).into_iter().map(|c| c.to_argb()).collect()
}

/// Icon-set buckets (0 = lowest band) splitting a range into `icons` equal-width bands; NaN lands in 0.
/// Kotlin: `iconBuckets(values, icons)`.
#[uniffi::export]
pub fn icon_buckets(values: Vec<f64>, icons: u32) -> Vec<u32> {
    analysis::icon_buckets(&values, icons as usize).into_iter().map(|b| b as u32).collect()
}

/// Top/bottom/average rule matches. `op`: 0 top, 1 bottom, 2 above average, 3 below average, 4 equal average.
/// For top/bottom, `count` is how many values match (ties at the cutoff included), or the top/bottom
/// `count` percent when `percent` is true. NaN never matches. Kotlin: `rankMatches(values, op, count, percent)`.
#[uniffi::export]
pub fn rank_matches(values: Vec<f64>, op: u8, count: u32, percent: bool) -> Vec<bool> {
    use analysis::RankRule;
    let rule = match (op, percent) {
        (0, true) => RankRule::TopPercent(count as f64),
        (0, false) => RankRule::TopN(count as usize),
        (1, true) => RankRule::BottomPercent(count as f64),
        (1, false) => RankRule::BottomN(count as usize),
        (2, _) => RankRule::AboveAverage,
        (3, _) => RankRule::BelowAverage,
        _ => RankRule::EqualAverage,
    };
    analysis::rank_rule_matches(&values, rule)
}

fn spark_kind(kind: u8) -> analysis::SparkKind {
    match kind {
        1 => analysis::SparkKind::Column,
        2 => analysis::SparkKind::WinLoss,
        _ => analysis::SparkKind::Line,
    }
}

fn spark_values(values: &[f64]) -> Vec<Option<f64>> {
    values.iter().map(|&v| if v.is_finite() { Some(v) } else { None }).collect()
}

/// Sparkline points in the unit square (y up), flattened x0, y0, x1, y1, ...; NaN input is a blank and its
/// y comes back NaN (a gap). `kind`: 0 line, 1 column, 2 win/loss. Kotlin: `sparklinePoints(values, kind)`.
#[uniffi::export]
pub fn sparkline_points(values: Vec<f64>, kind: u8) -> Vec<f64> {
    let opts = analysis::SparkOptions::of(spark_kind(kind));
    analysis::sparkline_points(&spark_values(&values), &opts)
        .into_iter()
        .flat_map(|p| [p.x, p.y.unwrap_or(f64::NAN)])
        .collect()
}

/// Sparkline bars in the unit square (y up), flattened with stride 5 per input value:
/// x, width, bottom, top, positive (1.0/0.0). A blank (or a win/loss zero) is five NaNs, so indices stay
/// aligned with the input. `kind`: 0 line (drawn as column), 1 column, 2 win/loss.
/// Kotlin: `sparklineBars(values, kind)`.
#[uniffi::export]
pub fn sparkline_bars(values: Vec<f64>, kind: u8) -> Vec<f64> {
    let opts = analysis::SparkOptions::of(spark_kind(kind));
    analysis::sparkline_bars(&spark_values(&values), &opts)
        .into_iter()
        .flat_map(|b| match b {
            Some(b) => [b.x, b.width, b.bottom, b.top, if b.positive { 1.0 } else { 0.0 }],
            None => [f64::NAN; 5],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_and_cond_helpers() {
        let headers = vec!["City".into(), "Q".into(), "Sales".into()];
        let rows = vec![
            vec!["Pune".into(), "Q1".into(), "10".into()],
            vec!["Pune".into(), "Q2".into(), "20".into()],
            vec!["Goa".into(), "Q1".into(), "5".into()],
        ];
        let p = pivot(headers, rows, vec![0], vec![1], 2, 0);
        assert_eq!(p.headers, vec!["City", "Q1", "Q2", "Grand Total"]);
        assert_eq!(p.rows[0], vec!["Goa", "5", "", "5"]);
        assert_eq!(p.grand_total, 35.0);
        assert!(p.cells[0][1].is_nan());

        assert_eq!(data_bar_fractions(vec![0.0, 5.0, 10.0, f64::NAN]), vec![0.0, 0.5, 1.0, 0.0]);
        let two = color_scale_colors(vec![0.0, 10.0], 0xFFFF0000, 0, 0xFF0000FF, 0.0);
        assert_eq!(two, vec![0xFFFF0000, 0xFF0000FF]);
        let three = color_scale_colors(vec![0.0, 5.0, 10.0], 0xFFFF0000, 0xFFFFFF00, 0xFF0000FF, 50.0);
        assert_eq!(three[1], 0xFFFFFF00);
        assert_eq!(icon_buckets(vec![0.0, 9.0], 3), vec![0, 2]);
        assert_eq!(rank_matches(vec![1.0, 9.0, 5.0], 0, 1, false), vec![false, true, false]);
        assert_eq!(rank_matches(vec![1.0, 9.0, 5.0], 2, 0, false), vec![false, true, false]);
    }

    #[test]
    fn sparkline_geometry() {
        let pts = sparkline_points(vec![0.0, f64::NAN, 10.0], 0);
        assert_eq!(pts.len(), 6);
        assert_eq!((pts[0], pts[1]), (0.0, 0.0));
        assert!(pts[3].is_nan());
        assert_eq!((pts[4], pts[5]), (1.0, 1.0));
        let bars = sparkline_bars(vec![5.0, f64::NAN, -5.0], 1);
        assert_eq!(bars.len(), 15);
        assert_eq!(bars[4], 1.0);
        assert!(bars[5..10].iter().all(|v| v.is_nan()));
        assert_eq!(bars[14], 0.0);
        assert!(bars[12] < bars[13]); // negative bar hangs below the axis
    }
}
