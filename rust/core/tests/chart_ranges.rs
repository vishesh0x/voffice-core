//! A chart range from a file can name all the rows of a sheet, or billions of cells. The chart reads each row that has
//! something in it, and a range with no end does not fill the memory.
use documents_core::core_more::{chart_data_plan, chart_rect};
use documents_core::sheet::{ChartSpec, Sheet};

fn long_sheet(rows: u32) -> Sheet {
    let mut s = Sheet::new();
    s.set(0, 0, "Day");
    s.set(0, 1, "Sales");
    for r in 1..=rows {
        s.set(r, 0, &format!("d{r}"));
        s.set(r, 1, &r.to_string());
    }
    s
}

#[test]
fn a_chart_of_2500_rows_has_all_its_points() {
    let s = long_sheet(2500);
    assert_eq!(chart_rect(0, 0, 2500, 1, 2501, 2), [0, 0, 2500, 1]);
    let d = s.chart_data(&ChartSpec { r1: 0, c1: 0, r2: 2500, c2: 1, header: true, ..Default::default() });
    assert_eq!(d.categories.len(), 2500);
    assert_eq!(d.series[0].1[2499], 2500.0);
}

#[test]
fn a_range_of_whole_columns_stops_at_the_last_row_in_use() {
    let s = long_sheet(40);
    let d = s.chart_data(&ChartSpec { r1: 0, c1: 0, r2: u32::MAX - 1, c2: 16_383, header: true, ..Default::default() });
    assert_eq!(d.categories.len(), 40);
    assert_eq!(d.series.len(), 1);
    assert_eq!(chart_rect(0, 0, i32::MAX, i32::MAX, 41, 2), [0, 0, 40, 1]);
}

#[test]
fn a_short_range_keeps_its_empty_rows() {
    assert_eq!(chart_rect(0, 0, 19, 3, 5, 2), [0, 0, 19, 3]);
}

#[test]
fn one_cell_in_the_far_corner_does_not_fill_the_memory() {
    let mut s = long_sheet(3);
    s.set(1_048_575, 16_383, "1");
    let d = s.chart_data(&ChartSpec { r1: 0, c1: 0, r2: 1_048_575, c2: 16_383, header: true, ..Default::default() });
    assert!(d.categories.len() * (d.series.len() + 1) <= 1_000_000);
    assert_eq!(d.categories[0], "d1");
}

#[test]
fn a_range_past_the_grid_or_the_wrong_way_round_gives_no_rows_of_air() {
    let shown = vec![vec!["a".to_string(), "1".to_string()]; 3];
    let values = vec![vec![0.0, 1.0]; 3];
    let is = vec![vec![false, true]; 3];
    let (c, n, v) = chart_data_plan(0, 0, i32::MAX, i32::MAX, false, &shown, &values, &is);
    assert_eq!((c.len(), n.len(), v[0].len()), (3, 1, 3));
    let (c, ..) = chart_data_plan(i32::MAX, 0, i32::MIN, 0, true, &[], &[], &[]);
    assert!(c.is_empty());
    assert_eq!(chart_rect(5, 5, 2, 2, 10, 10), [5, 5, 2, 2]);
}
