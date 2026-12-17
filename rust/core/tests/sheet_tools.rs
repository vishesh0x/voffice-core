use documents_core::sheet_tools::*;
use documents_core::{CellFmt, Sheet, Value};

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|r| v(r)).collect()
}

// --- fill series -----------------------------------------------------------

#[test]
fn fill_linear_from_two_seeds() {
    assert_eq!(fill_series(&v(&["2", "5"]), 5), v(&["2", "5", "8", "11", "14"]));
    assert_eq!(fill_series(&v(&["10", "7"]), 4), v(&["10", "7", "4", "1"]));
    assert_eq!(fill_series(&v(&["0.5", "1"]), 4), v(&["0.5", "1", "1.5", "2"]));
}

#[test]
fn fill_linear_from_one_seed_steps_by_one() {
    assert_eq!(fill_series(&v(&["3"]), 4), v(&["3", "4", "5", "6"]));
    assert_eq!(fill_series(&v(&["-2"]), 3), v(&["-2", "-1", "0"]));
}

#[test]
fn fill_dates_step_by_seed_gap() {
    assert_eq!(
        fill_series(&v(&["2024-01-01", "2024-01-08"]), 4),
        v(&["2024-01-01", "2024-01-08", "2024-01-15", "2024-01-22"])
    );
    assert_eq!(fill_series(&v(&["2024-02-28"]), 3), v(&["2024-02-28", "2024-02-29", "2024-03-01"]));
}

#[test]
fn fill_weekday_and_month_names_wrap_and_keep_case() {
    assert_eq!(fill_series(&v(&["Fri"]), 4), v(&["Fri", "Sat", "Sun", "Mon"]));
    assert_eq!(fill_series(&v(&["monday", "wednesday"]), 4), v(&["monday", "wednesday", "friday", "sunday"]));
    assert_eq!(fill_series(&v(&["DEC"]), 3), v(&["DEC", "JAN", "FEB"]));
    assert_eq!(fill_series(&v(&["January", "March"]), 4), v(&["January", "March", "May", "July"]));
    // Backwards: the short way round the list.
    assert_eq!(fill_series(&v(&["Thu", "Wed"]), 3), v(&["Thu", "Wed", "Tue"]));
}

#[test]
fn fill_custom_lists() {
    let list = v(&["Low", "Medium", "High"]);
    assert_eq!(fill_series_custom(&v(&["Medium"]), 4, &[list.clone()]), v(&["Medium", "High", "Low", "Medium"]));
    assert_eq!(fill_custom_list(&list, &v(&["high", "medium"]), 3), Some(v(&["high", "medium", "low"])));
    assert_eq!(fill_custom_list(&list, &v(&["Nope"]), 3), None);
    assert_eq!(
        fill_series_with(&v(&["Low"]), 3, &SeriesKind::CustomList(list), None),
        Some(v(&["Low", "Medium", "High"]))
    );
}

#[test]
fn fill_trailing_number_keeps_padding() {
    assert_eq!(fill_series(&v(&["Item 007"]), 3), v(&["Item 007", "Item 008", "Item 009"]));
    assert_eq!(fill_series(&v(&["Q1", "Q3"]), 4), v(&["Q1", "Q3", "Q5", "Q7"]));
    assert_eq!(fill_series(&v(&["Row-9"]), 3), v(&["Row-9", "Row-10", "Row-11"]));
}

#[test]
fn fill_plain_text_copies() {
    assert_eq!(fill_series(&v(&["yes", "no"]), 5), v(&["yes", "no", "yes", "no", "yes"]));
    assert_eq!(fill_series(&v(&["x"]), 3), v(&["x", "x", "x"]));
    assert_eq!(fill_series(&[], 2), v(&["", ""]));
    assert_eq!(fill_series(&v(&["1", "2"]), 0), Vec::<String>::new());
    assert_eq!(fill_series(&v(&["1", "2", "3"]), 2), v(&["1", "2"]));
}

#[test]
fn fill_growth_series() {
    assert_eq!(growth_series(3.0, 2.0, 4), vec![3.0, 6.0, 12.0, 24.0]);
    assert_eq!(fill_series_with(&v(&["3", "6"]), 4, &SeriesKind::Growth, None), Some(v(&["3", "6", "12", "24"])));
    assert_eq!(fill_series_with(&v(&["100"]), 3, &SeriesKind::Growth, Some(1.1)), Some(v(&["100", "110", "121"])));
    assert_eq!(fill_series_with(&v(&["abc"]), 3, &SeriesKind::Growth, None), None);
}

#[test]
fn fill_explicit_step_overrides_inference() {
    assert_eq!(fill_series_with(&v(&["0", "1"]), 4, &SeriesKind::Linear, Some(0.25)), Some(v(&["0", "0.25", "0.5", "0.75"])));
    assert_eq!(fill_series_with(&v(&["Item 1"]), 3, &SeriesKind::Linear, Some(10.0)), Some(v(&["Item 1", "Item 11", "Item 21"])));
    assert_eq!(fill_series_with(&v(&["abc"]), 3, &SeriesKind::Linear, None), None);
    assert_eq!(fill_series_with(&v(&["a", "b"]), 4, &SeriesKind::Copy, None), Some(v(&["a", "b", "a", "b"])));
}

#[test]
fn fill_weekdays_skips_weekends() {
    // 2024-01-05 is a Friday.
    assert_eq!(
        fill_series_with(&v(&["2024-01-05"]), 4, &SeriesKind::Weekdays, None),
        Some(v(&["2024-01-05", "2024-01-08", "2024-01-09", "2024-01-10"]))
    );
    assert_eq!(
        fill_series_with(&v(&["2024-01-08"]), 3, &SeriesKind::Weekdays, Some(-1.0)),
        Some(v(&["2024-01-08", "2024-01-05", "2024-01-04"]))
    );
    let friday = documents_core::numfmt::date_serial("2024-01-05").unwrap();
    assert_eq!(weekday_of_serial(friday), 4);
    assert_eq!(date_series(friday, 1, 3, true).len(), 3);
}

#[test]
fn fill_months_and_years_clamp_the_day() {
    assert_eq!(
        fill_series_with(&v(&["2024-01-31"]), 4, &SeriesKind::Months, None),
        Some(v(&["2024-01-31", "2024-02-29", "2024-03-31", "2024-04-30"]))
    );
    assert_eq!(
        fill_series_with(&v(&["2024-01-15", "2024-04-15"]), 3, &SeriesKind::Months, None),
        Some(v(&["2024-01-15", "2024-04-15", "2024-07-15"]))
    );
    assert_eq!(
        fill_series_with(&v(&["2024-02-29"]), 3, &SeriesKind::Years, None),
        Some(v(&["2024-02-29", "2025-02-28", "2026-02-28"]))
    );
    // Serial-number seeds stay serial numbers.
    let start = documents_core::numfmt::date_serial("2024-01-01").unwrap();
    let out = fill_series_with(&[documents_core::numfmt::fmt(start)], 2, &SeriesKind::DateDays, Some(7.0)).unwrap();
    assert_eq!(out[1], documents_core::numfmt::fmt(start + 7.0));
}

#[test]
fn linear_series_helper() {
    assert_eq!(linear_series(1.0, 0.5, 4), vec![1.0, 1.5, 2.0, 2.5]);
    assert_eq!(linear_series(1.0, 1.0, 0), Vec::<f64>::new());
}

// --- flash fill ------------------------------------------------------------

fn examples(pairs: &[(&[&str], &str)]) -> Vec<(Vec<String>, String)> {
    pairs.iter().map(|(inputs, out)| (v(inputs), out.to_string())).collect()
}

#[test]
fn flash_first_and_last_word() {
    let ex = examples(&[(&["John Smith"], "John"), (&["Jane Doe"], "Jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob Brown"], &["Al Green"]])), Some(v(&["Bob", "Al"])));
    let ex = examples(&[(&["John Smith"], "Smith"), (&["Jane Doe"], "Doe")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob van Brown"]])), Some(v(&["Brown"])));
}

#[test]
fn flash_case_transforms() {
    let ex = examples(&[(&["John Smith"], "SMITH"), (&["Jane Doe"], "DOE")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob Brown"]])), Some(v(&["BROWN"])));
    let ex = examples(&[(&["JOHN SMITH"], "john"), (&["JANE DOE"], "jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["BOB BROWN"]])), Some(v(&["bob"])));
    let ex = examples(&[(&["john smith"], "John Smith"), (&["jane doe"], "Jane Doe")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["bob brown"]])), Some(v(&["Bob Brown"])));
    assert_eq!(proper_case("o'brien-smith"), "O'Brien-Smith");
}

#[test]
fn flash_delimiter_parts() {
    let ex = examples(&[(&["john@example.com"], "john"), (&["jane@test.org"], "jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["bob@x.io"]])), Some(v(&["bob"])));
    let ex = examples(&[(&["john@example.com"], "example.com"), (&["jane@test.org"], "test.org")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["bob@x.io"], &["no-at-sign"]])), Some(v(&["x.io", ""])));
    let ex = examples(&[(&["Smith, John"], "John"), (&["Doe, Jane"], "Jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Brown, Bob"]])), Some(v(&["Bob"])));
}

#[test]
fn flash_concatenation_and_literals() {
    let ex = examples(&[(&["John", "Smith"], "John Smith"), (&["Jane", "Doe"], "Jane Doe")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob", "Brown"]])), Some(v(&["Bob Brown"])));
    let ex = examples(&[(&["John Smith"], "Smith, John"), (&["Jane Doe"], "Doe, Jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob Brown"]])), Some(v(&["Brown, Bob"])));
    let ex = examples(&[(&["John Smith"], "Mr. John"), (&["Jane Doe"], "Mr. Jane")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob Brown"]])), Some(v(&["Mr. Bob"])));
    let ex = examples(&[(&["John Smith"], "J. Smith"), (&["Mary Doe"], "M. Doe")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob Brown"]])), Some(v(&["B. Brown"])));
}

#[test]
fn flash_number_extraction() {
    let ex = examples(&[(&["Order #1234"], "1234"), (&["Order #56"], "56")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Order #789"]])), Some(v(&["789"])));
    // The second example rules out a fixed-width suffix in favour of the number itself.
    let ex = examples(&[(&["SKU12345"], "12345"), (&["SKU678"], "678")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["SKU42"]])), Some(v(&["42"])));
}

#[test]
fn flash_fixed_position_and_initials() {
    let ex = examples(&[(&["2024-01-15"], "01"), (&["2023-12-01"], "12")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["2025-06-30"]])), Some(v(&["06"])));
    let ex = examples(&[(&["John Smith"], "JS"), (&["Jane Doe"], "JD")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Bob van Brown"]])), Some(v(&["BVB"])));
}

#[test]
fn flash_single_example_and_no_pattern() {
    let ex = examples(&[(&["John Smith"], "John")]);
    assert_eq!(flash_fill(&ex, &grid(&[&["Jane Doe"]])), Some(v(&["Jane"])));
    // Inconsistent examples: first word, then last word.
    let ex = examples(&[(&["John Smith"], "John"), (&["Jane Doe"], "Doe")]);
    assert_eq!(infer_flash_fill(&ex), None);
    // Output unrelated to the input.
    let ex = examples(&[(&["abc"], "xyz"), (&["def"], "uvw")]);
    assert_eq!(infer_flash_fill(&ex), None);
    assert_eq!(infer_flash_fill(&[]), None);
    assert_eq!(infer_flash_fill(&examples(&[(&["abc"], "")])), None);
}

// --- remove duplicates -----------------------------------------------------

#[test]
fn dedup_keeps_first_and_reports_indices() {
    let rows = grid(&[&["a", "1"], &["b", "2"], &["a", "1"], &["a", "9"], &["b", "2"]]);
    let out = remove_duplicates(&rows, &[], false, true);
    assert_eq!(out.rows, grid(&[&["a", "1"], &["b", "2"], &["a", "9"]]));
    assert_eq!(out.removed_indices, vec![2, 4]);
    assert_eq!(out.removed_count(), 2);
}

#[test]
fn dedup_by_selected_columns_with_header() {
    let rows = grid(&[&["Name", "City"], &["Ann", "Oslo"], &["Ann", "Bergen"], &["Bob", "Oslo"], &["Name", "City"]]);
    let out = remove_duplicates(&rows, &[0], true, true);
    // The last row equals the header, but the header does not make it a duplicate.
    assert_eq!(out.rows, grid(&[&["Name", "City"], &["Ann", "Oslo"], &["Bob", "Oslo"], &["Name", "City"]]));
    assert_eq!(out.removed_indices, vec![2]);
}

#[test]
fn dedup_case_and_ragged_rows() {
    let rows = grid(&[&["Apple"], &["apple"], &["APPLE"], &["Pear"]]);
    assert_eq!(remove_duplicates(&rows, &[], false, false).rows, grid(&[&["Apple"], &["Pear"]]));
    assert_eq!(remove_duplicates(&rows, &[], false, true).removed_count(), 0);
    // A missing cell counts as blank.
    let rows = grid(&[&["a"], &["a", ""], &["a", "b"]]);
    assert_eq!(remove_duplicates(&rows, &[], false, true).removed_indices, vec![1]);
    assert_eq!(remove_duplicates(&[], &[], false, true).rows.len(), 0);
}

// --- text to columns -------------------------------------------------------

#[test]
fn text_to_columns_delimiters_and_quotes() {
    let opts = TextToColumnsOptions::default();
    assert_eq!(
        text_to_columns(&v(&["a,b,c", "x,,z", "only"]), &opts),
        grid(&[&["a", "b", "c"], &["x", "", "z"], &["only"]])
    );
    assert_eq!(split_delimited("\"a,b\",c", &[','], Some('"')), v(&["a,b", "c"]));
    assert_eq!(split_delimited("\"say \"\"hi\"\"\",x", &[','], Some('"')), v(&["say \"hi\"", "x"]));
    assert_eq!(split_delimited("a,b,", &[','], Some('"')), v(&["a", "b", ""]));
    assert_eq!(split_delimited("\"unterminated", &[','], Some('"')), v(&["unterminated"]));
    // A quote mid-field is literal.
    assert_eq!(split_delimited("a\"b,c", &[','], Some('"')), v(&["a\"b", "c"]));
}

#[test]
fn text_to_columns_options() {
    let opts = TextToColumnsOptions { delimiters: vec![',', ';', '\t'], quote: None, trim: true, consecutive_as_one: true };
    assert_eq!(text_to_columns(&v(&[" a ,; b\t\tc "]), &opts), grid(&[&["a", "b", "c"]]));
    let no_trim = TextToColumnsOptions { trim: false, ..TextToColumnsOptions::default() };
    assert_eq!(text_to_columns(&v(&[" a , b "]), &no_trim), grid(&[&[" a ", " b "]]));
    // Quoted inner spaces survive trimming.
    assert_eq!(text_to_columns(&v(&["\" a \", b"]), &TextToColumnsOptions::default()), grid(&[&["a", "b"]]));
}

#[test]
fn text_to_columns_fixed_width() {
    assert_eq!(split_fixed_width("abcdef", &[2, 3]), v(&["ab", "cde", "f"]));
    assert_eq!(split_fixed_width("ab", &[2, 3]), v(&["ab", ""]));
    assert_eq!(split_fixed_width("", &[2]), v(&[""]));
    // Widths count characters, not bytes.
    assert_eq!(split_fixed_width("héllo", &[2, 2]), v(&["hé", "ll", "o"]));
    assert_eq!(split_at_positions("abcdef", &[4, 2, 2, 0, 99]), v(&["ab", "cd", "ef"]));
    assert_eq!(text_to_columns_fixed(&v(&["John  42", "Al    7 "]), &[6, 3], true), grid(&[&["John", "42"], &["Al", "7"]]));
}

// --- transpose and paste special -------------------------------------------

#[test]
fn transpose_pads_ragged_rows() {
    assert_eq!(transpose(&grid(&[&["a", "b", "c"], &["d", "e"]])), grid(&[&["a", "d"], &["b", "e"], &["c", ""]]));
    assert_eq!(transpose::<String>(&[]), Vec::<Vec<String>>::new());
    let values = vec![vec![Value::Number(1.0), Value::Text("x".into())], vec![Value::Bool(true)]];
    assert_eq!(
        transpose_values(&values),
        vec![
            vec![Value::Number(1.0), Value::Bool(true)],
            vec![Value::Text("x".into()), Value::Text(String::new())],
        ]
    );
}

#[test]
fn paste_values_skip_blanks_and_transpose() {
    let dest = grid(&[&["1", "2"], &["3", "4"]]);
    let src = grid(&[&["9", ""], &["", "8"]]);
    assert_eq!(paste_special_values(&dest, &src, PasteOperation::None, true, false), grid(&[&["9", "2"], &["3", "8"]]));
    assert_eq!(paste_special_values(&dest, &src, PasteOperation::None, false, false), grid(&[&["9", ""], &["", "8"]]));
    let src = grid(&[&["a", "b", "c"]]);
    assert_eq!(
        paste_special_values(&grid(&[&["x"]]), &src, PasteOperation::None, false, true),
        grid(&[&["a"], &["b"], &["c"]])
    );
}

#[test]
fn paste_arithmetic_operations() {
    let dest = grid(&[&["10", "text", ""], &["5", "5", "5"]]);
    let src = grid(&[&["2", "2", "3"], &["0", "x", "4"]]);
    // Add: text destination and non-numeric source are left alone; blank counts as 0.
    assert_eq!(
        paste_special_values(&dest, &src, PasteOperation::Add, false, false),
        grid(&[&["12", "text", "3"], &["5", "5", "9"]])
    );
    assert_eq!(
        paste_special_values(&grid(&[&["10"]]), &grid(&[&["4"]]), PasteOperation::Subtract, false, false),
        grid(&[&["6"]])
    );
    assert_eq!(
        paste_special_values(&grid(&[&["10"]]), &grid(&[&["4"]]), PasteOperation::Multiply, false, false),
        grid(&[&["40"]])
    );
    assert_eq!(
        paste_special_values(&grid(&[&["10"]]), &grid(&[&["4"]]), PasteOperation::Divide, false, false),
        grid(&[&["2.5"]])
    );
    assert_eq!(
        paste_special_values(&grid(&[&["10"]]), &grid(&[&["0"]]), PasteOperation::Divide, false, false),
        grid(&[&["#DIV/0!"]])
    );
}

#[test]
fn paste_modes_with_formats_and_formulas() {
    let bold = CellFmt { bold: true, ..Default::default() };
    let src = vec![vec![PasteCell { raw: "=A1+B1".into(), value: Value::Number(3.0), fmt: bold }]];
    let dest = vec![vec![PasteCell::literal("old")]];
    let run = |mode| paste_special(&dest, &src, &PasteOptions { mode, ..Default::default() })[0][0].clone();
    assert_eq!(run(PasteMode::All), src[0][0]);
    let values = run(PasteMode::ValuesOnly);
    assert_eq!((values.raw.as_str(), values.fmt), ("3", CellFmt::default()));
    let values_fmt = run(PasteMode::ValuesAndFormats);
    assert_eq!((values_fmt.raw.as_str(), values_fmt.fmt), ("3", bold));
    let formulas = run(PasteMode::FormulasOnly);
    assert_eq!((formulas.raw.as_str(), formulas.fmt), ("=A1+B1", CellFmt::default()));
    let formats = run(PasteMode::FormatsOnly);
    assert_eq!((formats.raw.as_str(), formats.fmt), ("old", bold));
    // Formats-only ignores arithmetic.
    let opts = PasteOptions { mode: PasteMode::FormatsOnly, operation: PasteOperation::Add, ..Default::default() };
    assert_eq!(paste_special(&dest, &src, &opts)[0][0].raw, "old");
}

// --- sort ------------------------------------------------------------------

#[test]
fn sort_excel_ordering_blanks_last_both_ways() {
    let rows = grid(&[&["banana"], &["10"], &[""], &["TRUE"], &["2"], &["Apple"], &["FALSE"]]);
    assert_eq!(
        sort_rows(&rows, &[SortKey::asc(0)], false),
        grid(&[&["2"], &["10"], &["Apple"], &["banana"], &["FALSE"], &["TRUE"], &[""]])
    );
    assert_eq!(
        sort_rows(&rows, &[SortKey::desc(0)], false),
        grid(&[&["TRUE"], &["FALSE"], &["banana"], &["Apple"], &["10"], &["2"], &[""]])
    );
}

#[test]
fn sort_multi_key_with_header_is_stable() {
    let rows = grid(&[
        &["City", "Name", "Age"],
        &["Oslo", "Bob", "30"],
        &["Bergen", "Ann", "25"],
        &["Oslo", "Ann", "41"],
        &["Oslo", "Ann", "22"],
    ]);
    let keys = [SortKey::asc(0), SortKey::asc(1), SortKey::desc(2)];
    assert_eq!(
        sort_rows(&rows, &keys, true),
        grid(&[
            &["City", "Name", "Age"],
            &["Bergen", "Ann", "25"],
            &["Oslo", "Ann", "41"],
            &["Oslo", "Ann", "22"],
            &["Oslo", "Bob", "30"],
        ])
    );
    // Equal on every key: original order kept.
    let rows = grid(&[&["a", "1"], &["a", "2"], &["a", "3"]]);
    assert_eq!(sort_rows(&rows, &[SortKey::asc(0)], false), rows);
}

#[test]
fn sort_case_sensitive_and_values() {
    let rows = grid(&[&["banana"], &["Apple"], &["cherry"]]);
    let sensitive = SortKey { col: 0, ascending: true, case_sensitive: true };
    assert_eq!(sort_rows(&rows, &[sensitive], false), grid(&[&["Apple"], &["banana"], &["cherry"]]));
    assert_eq!(compare_cell_text("2", "10", false), std::cmp::Ordering::Less);
    assert_eq!(compare_values(&Value::Number(1.0), &Value::Text("a".into()), false), std::cmp::Ordering::Less);
    assert_eq!(compare_values(&Value::Bool(true), &Value::Error("#DIV/0!".into()), false), std::cmp::Ordering::Less);
    let rows = vec![
        vec![Value::Text("b".into())],
        vec![Value::Number(5.0)],
        vec![Value::Text(String::new())],
    ];
    assert_eq!(
        sort_value_rows(&rows, &[SortKey::asc(0)], false),
        vec![vec![Value::Number(5.0)], vec![Value::Text("b".into())], vec![Value::Text(String::new())]]
    );
}

// --- find and replace ------------------------------------------------------

#[test]
fn find_and_replace_basics() {
    let g = grid(&[&["Cat cat CAT"], &["dog"], &["concatenate"]]);
    let opts = FindOptions::default();
    assert_eq!(find_all(&g, "cat", &opts).len(), 4);
    let (out, n) = replace_all(&g, "cat", "fox", &opts);
    assert_eq!(n, 4);
    assert_eq!(out, grid(&[&["fox fox fox"], &["dog"], &["confoxenate"]]));
    // Original untouched, empty needle is a no-op.
    assert_eq!(g[0][0], "Cat cat CAT");
    assert_eq!(replace_all(&g, "", "x", &opts).1, 0);
}

#[test]
fn find_options_case_whole_cell_and_formulas() {
    let g = grid(&[&["Cat", "cat", "cats"], &["=SUM(A1:A2)", "=cat+1"]]);
    let sensitive = FindOptions { case_sensitive: true, ..Default::default() };
    assert_eq!(find_all(&g, "cat", &sensitive).len(), 2); // "cat" and "cats"; formulas excluded
    let whole = FindOptions { whole_cell: true, ..Default::default() };
    assert_eq!(find_all(&g, "cat", &whole), vec![FindMatch { row: 0, col: 0, start: 0, end: 3 }, FindMatch { row: 0, col: 1, start: 0, end: 3 }]);
    let formulas = FindOptions { search_in: SearchIn::Formulas, ..Default::default() };
    assert_eq!(find_all(&g, "cat", &formulas).len(), 1);
    let (out, n) = replace_all(&g, "A1", "B1", &formulas);
    assert_eq!((n, out[1][0].as_str()), (1, "=SUM(B1:A2)"));
    let all = FindOptions { search_in: SearchIn::All, ..Default::default() };
    assert_eq!(find_all(&g, "cat", &all).len(), 4);
}

#[test]
fn find_unicode_byte_ranges() {
    let g = grid(&[&["héllo HÉLLO"]]);
    let matches = find_all(&g, "héllo", &FindOptions::default());
    assert_eq!(matches.len(), 2);
    assert_eq!(&g[0][0][matches[1].start..matches[1].end], "HÉLLO");
}

// --- autocomplete ----------------------------------------------------------

#[test]
fn autocomplete_ranks_by_frequency_then_recency() {
    let column = v(&["Apple", "Apricot", "Apple", "Avocado", "Apricot", "Apple", "Banana"]);
    assert_eq!(autocomplete(&column, "Ap", 10), v(&["Apple", "Apricot"]));
    assert_eq!(autocomplete(&column, "a", 2), v(&["Apple", "Apricot"]));
    // Equal frequency: the more recently typed wins.
    let column = v(&["Pear", "Peach"]);
    assert_eq!(autocomplete(&column, "Pe", 10), v(&["Peach", "Pear"]));
}

#[test]
fn autocomplete_edge_cases() {
    let column = v(&["Apple", "", "apple pie", "APPLE"]);
    // The prefix itself is excluded; casing comes from the most recent occurrence.
    assert_eq!(autocomplete(&column, "apple", 10), v(&["apple pie"]));
    assert_eq!(autocomplete(&column, "", 10), Vec::<String>::new());
    assert_eq!(autocomplete(&column, "zz", 10), Vec::<String>::new());
    assert_eq!(autocomplete(&column, "app", 0), Vec::<String>::new());
    assert_eq!(autocomplete(&[], "a", 10), Vec::<String>::new());
}

// --- sheet grids -----------------------------------------------------------

#[test]
fn grids_from_a_sheet() {
    let mut sheet = Sheet::new();
    sheet.set(0, 0, "2");
    sheet.set(0, 1, "=A1*3");
    sheet.set(1, 0, "x");
    assert_eq!(raw_grid(&sheet, 0, 0, 1, 1), grid(&[&["2", "=A1*3"], &["x", ""]]));
    assert_eq!(
        value_grid(&sheet, 0, 0, 0, 1),
        vec![vec![Value::Number(2.0), Value::Number(6.0)]]
    );
}
