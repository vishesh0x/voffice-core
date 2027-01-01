//! Values at the limits: rows and columns past the edge of a sheet, spans and ranges that a damaged file names, and lists that
//! are shorter than they say.
use documents_core::core_more::*;
use documents_core::logic::{batch_look, page_chars_line_boxes};

#[test]
fn hiding_all_rows_of_a_long_sheet_is_quick() {
    let t = std::time::Instant::now();
    let l = hidden_update(&[3, 7, 2_000_000], 0, 200_000, true);
    assert_eq!((l.len(), l[3], *l.last().unwrap()), (200_002, 3, 2_000_000));
    assert!(hidden_update(&[], i32::MIN, i32::MAX, true).len() == 1_048_576);
    assert_eq!(hidden_update(&l, 0, 200_000, false), vec![2_000_000]);
    assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}

#[test]
fn a_paste_over_the_edge_keeps_the_cells_that_have_a_place() {
    let (w, h, _) = clip_paste_plan("a\tb\tc\nd\te\tf", None, &[], 0, 0, 1_048_575, 16_382, 0);
    assert_eq!(w.iter().map(|w| (w.r, w.c, w.value.as_str())).collect::<Vec<_>>(), [(1_048_575, 16_382, "a"), (1_048_575, 16_383, "b")]);
    assert_eq!(h, 2);
    for mode in 0..4 {
        clip_paste_plan("a\tb", Some("a\tb"), &[vec!["=A1".into(), "x".into()]], i32::MIN, 5, i32::MAX, i32::MAX, mode);
    }
}

#[test]
fn spans_and_keys_at_the_limits() {
    assert!(table_covered_by(&[i32::MIN], &[0, 0], i32::MAX, 1).is_empty());
    assert_eq!(table_covered_by(&[1 << 16], &[i32::MAX, i32::MAX], 9, 9), [1, 0]);
    assert!(table_covered_by(&[i32::MIN, 100], &[i32::MIN, 0], 100, 5).is_empty());
    assert_eq!(table_merge_plan(&[vec!["a".into()]], i32::MIN, 0, 2, 2), (1, 1, None));
    table_shift_keys(&[i32::MAX], true, 5, i32::MAX);
    assert_eq!(snap_trim_drop(&[i64::MAX, i64::MAX, 1]), 1);
}

#[test]
fn ranges_longer_than_the_list() {
    assert_eq!(page_chars_text(&[65, 66], i32::MIN, i32::MAX), "AB");
    assert!(page_chars_line_boxes(&[], &[], 0, i32::MAX).is_empty());
    assert_eq!(remove_duplicates_plan(&[vec!["a".into()], vec!["a".into()]], &[], 0, 0, i32::MAX, 0, false), (1, vec![0]));
    assert_eq!(remove_duplicates_plan(&[], &[], i32::MIN, 0, i32::MAX, 0, false).1.len(), 0);
    assert_eq!(batch_look(&[9], i32::MAX, i32::MAX, i32::MAX).len(), batch_look(&[], 4, 4, 4).len());
    assert!(table_fractions(&[1.0], i32::MAX).len() <= 65_536);
    let v = vec![vec![SortValue { number: Some(1.0), blank: false, text: "1".into() }]; 2];
    assert_eq!(sort_rows_order(&v, &[true, true], &[], 0, i32::MAX), [0, 1]);
}
