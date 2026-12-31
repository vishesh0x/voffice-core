//! Find and replace in the cells of a sheet: the options of the Find bar, and the step from match to match.

use documents_core::core_more::{find_cells_plan, next_cell, replace_cells_plan};

fn key(r: i64, c: i64) -> i64 {
    (r << 20) | c
}

fn texts(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn match_case_and_whole_words_narrow_the_search() {
    let keys = [key(0, 0), key(1, 0), key(2, 0), key(3, 0)];
    let raws = texts(&["Tea", "tea", "teapot", "green TEA, hot"]);
    let find = |q: &str, case: bool, whole: bool| find_cells_plan(&keys, &raws, &raws, q, case, whole, 100);
    assert_eq!(find("tea", false, false), keys);
    assert_eq!(find("tea", true, false), [key(1, 0), key(2, 0)]);
    assert_eq!(find("tea", false, true), [key(0, 0), key(1, 0), key(3, 0)]);
    assert_eq!(find("tea", true, true), [key(1, 0)]);
}

#[test]
fn a_formula_is_found_by_its_text_and_by_its_value() {
    let keys = [key(0, 0), key(0, 1)];
    let (raws, showns) = (texts(&["=A1*2", "x"]), texts(&["1,250.00", "x"]));
    assert_eq!(find_cells_plan(&keys, &raws, &showns, "a1", false, true, 100), [key(0, 0)]);
    assert_eq!(find_cells_plan(&keys, &raws, &showns, "1,250", true, false, 100), [key(0, 0)]);
}

/// Each match that is counted can also be replaced. Letters with marks were found in any case, but replaced only in the same case.
#[test]
fn what_is_found_is_replaced() {
    let raws = texts(&["CAFÉ", "café", "cafés", "ДОМ"]);
    let keys: Vec<i64> = (0..4).map(|r| key(r, 0)).collect();
    for (q, case, whole) in [("café", false, false), ("café", true, false), ("café", false, true), ("дом", false, false), ("дом", true, false)] {
        let new = replace_cells_plan(&raws, q, "#", case, whole);
        let changed: Vec<i64> = (0..4).filter(|r| new[*r as usize] != raws[*r as usize]).map(|r| key(r, 0)).collect();
        assert_eq!(changed, find_cells_plan(&keys, &raws, &raws, q, case, whole, 100), "{q} {case} {whole}");
    }
}

#[test]
fn a_replacement_is_taken_as_it_is() {
    assert_eq!(replace_cells_plan(&texts(&["a (x) A", "b"]), "a", "$1", false, true), texts(&["$1 (x) $1", "b"]));
    assert_eq!(replace_cells_plan(&texts(&["a"]), "", "z", false, false), texts(&["a"]));
}

/// The arrows go from the selected cell, not from the last match, and go round at the ends.
#[test]
fn the_arrows_start_at_the_selected_cell() {
    let hits = [key(1, 1), key(1, 5), key(4, 0)];
    let go = |r: i32, c: i32, step: i32| next_cell(&hits, r, c, step);
    assert_eq!((go(0, 0, 1), go(1, 1, 1), go(1, 3, 1), go(4, 0, 1), go(9, 9, 1)), (0, 1, 1, 0, 0));
    assert_eq!((go(4, 0, -1), go(1, 3, -1), go(1, 1, -1), go(0, 0, -1)), (1, 0, 2, 2));
    // As you type: the match in the selected cell, or the next one.
    assert_eq!((go(1, 5, 0), go(1, 2, 0), go(5, 0, 0)), (1, 1, 0));
    assert_eq!(next_cell(&[], 0, 0, 1), -1);
}
