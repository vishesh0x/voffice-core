use documents_core::sheet_analysis::*;
use documents_core::Value;

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|r| v(r)).collect()
}

fn sales() -> (Vec<String>, Vec<Vec<String>>) {
    (
        v(&["Region", "Product", "Sales"]),
        grid(&[
            &["East", "Apples", "10"],
            &["East", "Pears", "5"],
            &["West", "Apples", "7"],
            &["East", "Apples", "3"],
            &["West", "Pears", ""],
            &["", "Apples", "2"],
        ]),
    )
}

// --- pivot tables ----------------------------------------------------------

#[test]
fn pivot_sum_with_totals_and_sorted_keys() {
    let (headers, rows) = sales();
    let spec = PivotSpec::new(vec![0], vec![1], 2, Agg::Sum);
    let p = pivot(&headers, &rows, &spec);
    assert_eq!(p.row_keys, grid(&[&["East"], &["West"], &[""]]));
    assert_eq!(p.col_keys, grid(&[&["Apples"], &["Pears"]]));
    assert_eq!(
        p.cells,
        vec![
            vec![Some(13.0), Some(5.0)],
            vec![Some(7.0), None], // West/Pears exists but has no numeric value
            vec![Some(2.0), None], // no (blank)/Pears row at all
        ]
    );
    assert_eq!(p.row_totals, vec![Some(18.0), Some(7.0), Some(2.0)]);
    assert_eq!(p.col_totals, vec![Some(22.0), Some(5.0)]);
    assert_eq!(p.grand_total, Some(27.0));
    assert_eq!(p.value_name, "Sales");
}

#[test]
fn pivot_aggregations() {
    let (headers, rows) = sales();
    let run = |agg| pivot(&headers, &rows, &PivotSpec::new(vec![0], vec![1], 2, agg));
    let count = run(Agg::Count);
    assert_eq!(count.cells[0], vec![Some(2.0), Some(1.0)]);
    assert_eq!(count.cells[1][1], Some(0.0)); // present group, no numbers
    assert_eq!(count.cells[2][1], None); // absent group
    assert_eq!(count.grand_total, Some(5.0));
    assert_eq!(run(Agg::CountA).grand_total, Some(5.0));
    let avg = run(Agg::Average);
    assert_eq!(avg.cells[0][0], Some(6.5));
    assert_eq!(avg.row_totals[0], Some(6.0)); // mean of 10, 5, 3 — not of the cell averages
    assert_eq!(avg.grand_total, Some(27.0 / 5.0));
    assert_eq!(run(Agg::Min).grand_total, Some(2.0));
    assert_eq!(run(Agg::Max).grand_total, Some(10.0));
    assert_eq!(run(Agg::Product).cells[0][0], Some(30.0));
}

#[test]
fn pivot_counta_counts_text() {
    let headers = v(&["Group", "Note"]);
    let rows = grid(&[&["a", "x"], &["a", ""], &["a", "y"], &["b", "z"]]);
    let p = pivot(&headers, &rows, &PivotSpec::new(vec![0], vec![], 1, Agg::CountA));
    assert_eq!(p.col_keys, vec![Vec::<String>::new()]);
    assert_eq!(p.cells, vec![vec![Some(2.0)], vec![Some(1.0)]]);
    // Sum over text is blank, not zero.
    let p = pivot(&headers, &rows, &PivotSpec::new(vec![0], vec![], 1, Agg::Sum));
    assert_eq!(p.cells, vec![vec![None], vec![None]]);
}

#[test]
fn pivot_multiple_row_fields_and_numeric_key_order() {
    let headers = v(&["Year", "Region", "Sales"]);
    let rows = grid(&[&["2024", "East", "1"], &["2023", "West", "2"], &["2024", "East", "4"], &["2024", "West", "8"]]);
    let p = pivot(&headers, &rows, &PivotSpec::new(vec![0, 1], vec![], 2, Agg::Sum));
    assert_eq!(p.row_keys, grid(&[&["2023", "West"], &["2024", "East"], &["2024", "West"]]));
    assert_eq!(p.cells, vec![vec![Some(2.0)], vec![Some(5.0)], vec![Some(8.0)]]);

    // Numeric keys sort numerically, before text, blanks last.
    let headers = v(&["K", "V"]);
    let rows = grid(&[&["10", "1"], &["2", "1"], &["apple", "1"], &["", "1"]]);
    let p = pivot(&headers, &rows, &PivotSpec::new(vec![0], vec![], 1, Agg::Sum));
    assert_eq!(p.row_keys, grid(&[&["2"], &["10"], &["apple"], &[""]]));
}

#[test]
fn pivot_without_totals_and_empty_data() {
    let (headers, rows) = sales();
    let mut spec = PivotSpec::new(vec![0], vec![1], 2, Agg::Sum);
    spec.row_totals = false;
    spec.col_totals = false;
    let p = pivot(&headers, &rows, &spec);
    assert!(p.row_totals.is_empty() && p.col_totals.is_empty());
    assert_eq!(p.grand_total, None);

    let p = pivot(&headers, &[], &PivotSpec::new(vec![0], vec![1], 2, Agg::Sum));
    assert_eq!(p.row_keys, vec![Vec::<String>::new()]);
    assert_eq!(p.cells, vec![vec![None]]);
    assert_eq!(p.grand_total, None);
}

#[test]
fn pivot_over_values_and_string_grid() {
    let headers = v(&["Region", "Sales"]);
    let rows = vec![
        vec![Value::Text("East".into()), Value::Number(1.5)],
        vec![Value::Text("East".into()), Value::Number(2.5)],
        vec![Value::Text("West".into()), Value::Text("n/a".into())],
    ];
    let spec = PivotSpec::new(vec![0], vec![], 1, Agg::Sum);
    let p = pivot_values(&headers, &rows, &spec);
    assert_eq!(p.cells, vec![vec![Some(4.0)], vec![None]]);

    let (headers, rows) = sales();
    let spec = PivotSpec::new(vec![0], vec![1], 2, Agg::Sum);
    let p = pivot(&headers, &rows, &spec);
    assert_eq!(
        p.to_string_grid(&headers, &spec),
        grid(&[
            &["Region", "Apples", "Pears", "Grand Total"],
            &["East", "13", "5", "18"],
            &["West", "7", "", "7"],
            &["(blank)", "2", "", "2"],
            &["Grand Total", "22", "5", "27"],
        ])
    );
}

// --- conditional formatting ------------------------------------------------

#[test]
fn data_bar_fractions_clamp() {
    assert_eq!(data_bar_fraction(5.0, 0.0, 10.0), 0.5);
    assert_eq!(data_bar_fraction(-3.0, 0.0, 10.0), 0.0);
    assert_eq!(data_bar_fraction(99.0, 0.0, 10.0), 1.0);
    assert_eq!(data_bar_fraction(5.0, 5.0, 5.0), 1.0);
    assert_eq!(data_bar_fraction(4.0, 5.0, 5.0), 0.0);
    assert_eq!(data_bar_fractions(&[0.0, 5.0, 10.0]), vec![0.0, 0.5, 1.0]);
    assert_eq!(data_bar_fractions(&[]), Vec::<f64>::new());
}

#[test]
fn data_bar_signed_spans_the_zero_axis() {
    assert_eq!(data_bar_signed(10.0, -10.0, 10.0), (0.5, 1.0));
    assert_eq!(data_bar_signed(-10.0, -10.0, 10.0), (0.0, 0.5));
    assert_eq!(data_bar_signed(0.0, -10.0, 10.0), (0.5, 0.5));
    // All-positive range: the axis sits at the left edge.
    assert_eq!(data_bar_signed(5.0, 0.0, 10.0), (0.0, 0.5));
}

#[test]
fn colour_scales_interpolate() {
    let (red, white, green) = (Rgb::new(255, 0, 0), Rgb::new(255, 255, 255), Rgb::new(0, 255, 0));
    assert_eq!(color_scale_2(0.0, 0.0, 10.0, red, green), red);
    assert_eq!(color_scale_2(10.0, 0.0, 10.0, red, green), green);
    assert_eq!(color_scale_2(5.0, 0.0, 10.0, red, green), Rgb::new(128, 128, 0));
    assert_eq!(color_scale_3(5.0, 0.0, 5.0, 10.0, red, white, green), white);
    assert_eq!(color_scale_3(2.5, 0.0, 5.0, 10.0, red, white, green), Rgb::new(255, 128, 128));
    assert_eq!(color_scale_3(99.0, 0.0, 5.0, 10.0, red, white, green), green);
    assert_eq!(Rgb::from_argb(0xFF11_2233), Rgb::new(0x11, 0x22, 0x33));
    assert_eq!(Rgb::new(0x11, 0x22, 0x33).to_argb(), 0xFF11_2233);
}

#[test]
fn percentile_and_scale_points() {
    let values = [1.0, 2.0, 3.0, 4.0];
    assert_eq!(percentile(&values, 0.0), Some(1.0));
    assert_eq!(percentile(&values, 50.0), Some(2.5));
    assert_eq!(percentile(&values, 100.0), Some(4.0));
    assert_eq!(percentile(&values, 25.0), Some(1.75));
    assert_eq!(percentile(&[], 50.0), None);
    assert_eq!(ScalePoint::Percentile(50.0).resolve(&values), Some(2.5));
    assert_eq!(ScalePoint::Percent(50.0).resolve(&values), Some(2.5));
    assert_eq!(ScalePoint::Min.resolve(&values), Some(1.0));
    assert_eq!(ScalePoint::Number(9.0).resolve(&values), Some(9.0));
}

#[test]
fn colour_scale_over_a_range_with_percentile_midpoint() {
    let (red, white, green) = (Rgb::new(255, 0, 0), Rgb::new(255, 255, 255), Rgb::new(0, 255, 0));
    let stops = [(ScalePoint::Min, red), (ScalePoint::Percentile(50.0), white), (ScalePoint::Max, green)];
    let colours = color_scale(&[0.0, 5.0, 10.0], &stops);
    assert_eq!(colours, vec![red, white, green]);
    assert_eq!(color_scale(&[1.0], &[]), vec![Rgb::new(0, 0, 0)]);
}

#[test]
fn icon_bucket_bands() {
    assert_eq!(icon_bucket(0.5, &[1.0, 2.0]), 0);
    assert_eq!(icon_bucket(1.0, &[1.0, 2.0]), 1); // reaching a threshold moves up
    assert_eq!(icon_bucket(9.0, &[1.0, 2.0]), 2);
    assert_eq!(icon_buckets(&[0.0, 1.0, 2.0, 3.0], 3), vec![0, 1, 2, 2]);
    assert_eq!(icon_buckets(&[5.0, 5.0], 3), vec![2, 2]);
    assert_eq!(icon_buckets(&[], 3), Vec::<usize>::new());
}

#[test]
fn rank_rules_top_bottom_and_average() {
    let values = [10.0, 30.0, 20.0, 30.0, 5.0];
    // Ties at the cutoff are all included: top 2 highlights both 30s and nothing else here,
    // top 3 reaches down to 20.
    assert_eq!(rank_rule_matches(&values, RankRule::TopN(2)), vec![false, true, false, true, false]);
    assert_eq!(rank_rule_matches(&values, RankRule::TopN(3)), vec![false, true, true, true, false]);
    assert_eq!(rank_rule_matches(&values, RankRule::BottomN(1)), vec![false, false, false, false, true]);
    assert_eq!(rank_rule_matches(&values, RankRule::TopN(0)), vec![false; 5]);
    assert_eq!(rank_rule_matches(&values, RankRule::TopN(99)), vec![true; 5]);
    // Top 40% of 5 values = top 2.
    assert_eq!(rank_rule_matches(&values, RankRule::TopPercent(40.0)), vec![false, true, false, true, false]);
    assert_eq!(rank_rule_matches(&values, RankRule::BottomPercent(20.0)), vec![false, false, false, false, true]);
    let values = [1.0, 2.0, 3.0];
    assert_eq!(rank_rule_matches(&values, RankRule::AboveAverage), vec![false, false, true]);
    assert_eq!(rank_rule_matches(&values, RankRule::BelowAverage), vec![true, false, false]);
    assert_eq!(rank_rule_matches(&values, RankRule::EqualAverage), vec![false, true, false]);
    assert_eq!(rank_rule_matches(&[], RankRule::TopN(1)), Vec::<bool>::new());
}

// --- filters ---------------------------------------------------------------

#[test]
fn filter_by_condition_operators() {
    let rows = grid(&[&["Name", "Age"], &["Ann", "30"], &["Bob", "25"], &["Cid", "40"], &["Dee", ""]]);
    let run = |crit: FilterCriterion| filter_rows(&rows, &[crit], true);
    assert_eq!(run(FilterCriterion::new(1, FilterOp::Gt, "28")), vec![0, 1, 3]);
    assert_eq!(run(FilterCriterion::new(1, FilterOp::Le, "30")), vec![0, 1, 2]);
    assert_eq!(run(FilterCriterion::between(1, "26", "35")), vec![0, 1]);
    assert_eq!(run(FilterCriterion::between(1, "35", "26")), vec![0, 1]); // bounds either way
    assert_eq!(
        run(FilterCriterion { col: 1, op: FilterOp::NotBetween, value: "26".into(), value2: "35".into() }),
        vec![0, 2, 3] // the blank age matches no ordering comparison
    );
    assert_eq!(run(FilterCriterion::new(0, FilterOp::Eq, "ann")), vec![0, 1]);
    assert_eq!(run(FilterCriterion::new(0, FilterOp::Ne, "ann")), vec![0, 2, 3, 4]);
    assert_eq!(run(FilterCriterion::new(1, FilterOp::Blank, "")), vec![0, 4]);
    assert_eq!(run(FilterCriterion::new(1, FilterOp::NotBlank, "")), vec![0, 1, 2, 3]);
}

#[test]
fn filter_text_operators_and_wildcards() {
    let rows = grid(&[&["apple"], &["Apricot"], &["banana"], &["grape"]]);
    let run = |op, value| filter_rows(&rows, &[FilterCriterion::new(0, op, value)], false);
    assert_eq!(run(FilterOp::Contains, "AP"), vec![0, 1, 3]);
    assert_eq!(run(FilterOp::NotContains, "ap"), vec![2]);
    assert_eq!(run(FilterOp::BeginsWith, "ap"), vec![0, 1]);
    assert_eq!(run(FilterOp::EndsWith, "E"), vec![0, 3]);
    assert_eq!(run(FilterOp::Eq, "a*"), vec![0, 1]);
    assert_eq!(run(FilterOp::Eq, "?????"), vec![0, 3]);
    assert_eq!(run(FilterOp::Eq, "a~*"), Vec::<usize>::new());
}

#[test]
fn filter_combines_criteria_and_handles_no_header() {
    let rows = grid(&[&["East", "10"], &["East", "3"], &["West", "9"]]);
    let criteria = [FilterCriterion::new(0, FilterOp::Eq, "East"), FilterCriterion::new(1, FilterOp::Gt, "5")];
    assert_eq!(filter_rows(&rows, &criteria, false), vec![0]);
    assert_eq!(filter_rows(&rows, &[], false), vec![0, 1, 2]);
    assert_eq!(filter_rows(&[], &criteria, true), Vec::<usize>::new());
    // A column past the row width reads as blank.
    assert_eq!(filter_rows(&rows, &[FilterCriterion::new(7, FilterOp::Blank, "")], false), vec![0, 1, 2]);
}

#[test]
fn filter_rows_by_colour() {
    let (red, green) = (0xFFFF_0000u32, 0xFF00_FF00u32);
    let fills = vec![vec![0, red], vec![red, 0], vec![green, 0], vec![0, 0], vec![red, green]];
    assert_eq!(filter_by_colour(&fills, 0, &[red], true), vec![0, 1, 4]);
    assert_eq!(filter_by_colour(&fills, 0, &[0], false), vec![0, 3]);
    assert_eq!(filter_by_colour(&fills, 0, &[red, green], false), vec![1, 2, 4]);
    assert_eq!(filter_by_fill(&[red, 0, green], &[green], true), vec![0, 2]);
    assert_eq!(distinct_colours(&fills, 0, true, false), vec![red, green]);
    assert_eq!(distinct_colours(&fills, 0, true, true), vec![red, green, 0]);
}

// --- sparklines ------------------------------------------------------------

#[test]
fn sparkline_line_points() {
    let points = sparkline_points(&[Some(0.0), Some(5.0), Some(10.0)], &SparkOptions::default());
    assert_eq!(points.iter().map(|p| p.x).collect::<Vec<_>>(), vec![0.0, 0.5, 1.0]);
    assert_eq!(points.iter().map(|p| p.y).collect::<Vec<_>>(), vec![Some(0.0), Some(0.5), Some(1.0)]);
    // Blanks keep their slot as gaps.
    let points = sparkline_points(&[Some(1.0), None, Some(3.0)], &SparkOptions::default());
    assert_eq!(points[1].y, None);
    assert_eq!(points[1].x, 0.5);
    // A single point centres; a flat series sits mid-height.
    assert_eq!(sparkline_points(&[Some(7.0)], &SparkOptions::default())[0].x, 0.5);
    assert_eq!(sparkline_points(&[Some(7.0), Some(7.0)], &SparkOptions::default())[0].y, Some(0.5));
    assert!(sparkline_points(&[], &SparkOptions::default()).is_empty());
}

#[test]
fn sparkline_custom_axis_clamps() {
    let opts = SparkOptions { kind: SparkKind::Line, min: Some(0.0), max: Some(100.0) };
    let points = sparkline_points(&[Some(25.0), Some(150.0)], &opts);
    assert_eq!(points[0].y, Some(0.25));
    assert_eq!(points[1].y, Some(1.0));
    // One fixed end only: the other comes from the data.
    let opts = SparkOptions { kind: SparkKind::Line, min: Some(0.0), max: None };
    assert_eq!(sparkline_points(&[Some(5.0), Some(10.0)], &opts)[0].y, Some(0.5));
}

#[test]
fn sparkline_column_bars_handle_negatives() {
    let bars = sparkline_bars(&[Some(10.0), Some(-10.0), None, Some(0.0)], &SparkOptions::of(SparkKind::Column));
    let up = bars[0].unwrap();
    assert_eq!((up.bottom, up.top, up.positive), (0.5, 1.0, true));
    let down = bars[1].unwrap();
    assert_eq!((down.bottom, down.top, down.positive), (0.0, 0.5, false));
    assert_eq!(bars[2], None);
    let zero = bars[3].unwrap();
    assert_eq!((zero.bottom, zero.top), (0.5, 0.5));
    assert!(up.width > 0.0 && up.x >= 0.0 && up.x + up.width <= 0.25);
}

#[test]
fn sparkline_win_loss() {
    let values = [Some(3.0), Some(-1.0), Some(0.0), None];
    let bars = sparkline_bars(&values, &SparkOptions::of(SparkKind::WinLoss));
    assert_eq!((bars[0].unwrap().bottom, bars[0].unwrap().top), (0.5, 1.0));
    assert_eq!((bars[1].unwrap().bottom, bars[1].unwrap().top), (0.0, 0.5));
    assert_eq!(bars[2], None);
    assert_eq!(bars[3], None);
    let points = sparkline_points(&values, &SparkOptions::of(SparkKind::WinLoss));
    assert_eq!(points.iter().map(|p| p.y).collect::<Vec<_>>(), vec![Some(1.0), Some(0.0), Some(0.5), None]);
}

#[test]
fn sparkline_series_from_text() {
    assert_eq!(sparkline_from_text(&v(&["1", "", "x", "-2.5"])), vec![Some(1.0), None, None, Some(-2.5)]);
}
