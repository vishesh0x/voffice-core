//! The workbook engine the sheet editor calculates with.
use documents_core::{rename_sheet_refs, sheet_ref_name, Book, Sheet, Value};

fn book(standalone: bool, sheets: &[(&str, &[(u32, u32, &str)])]) -> Book {
    let mut b = Book::new(standalone);
    for (i, (name, cells)) in sheets.iter().enumerate() {
        let mut s = Sheet::named(name);
        for (r, c, v) in cells.iter() {
            s.set(*r, *c, v);
        }
        b.put(i, s);
    }
    b
}

#[test]
fn formulas_read_other_sheets_and_follow_changes() {
    let mut b = book(false, &[("Sales", &[(0, 0, "5")]), ("Sum", &[(0, 0, "=Sales!A1*2"), (1, 0, "=A1+1")])]);
    assert_eq!(b.value(1, 0, 0), Value::Number(10.0));
    b.set_cells(0, [(0, 0, "7".to_string())]);
    assert_eq!(b.value(1, 0, 0), Value::Number(14.0));
    assert_eq!(b.formula_values(1), vec![(0, 0, Value::Number(14.0)), (1, 0, Value::Number(15.0))]);
    b.rename(&["Data".to_string(), "Sum".to_string()]);
    assert_eq!(b.value(1, 0, 0), Value::Error("#REF!".into()));
}

#[test]
fn standalone_sheet_sees_no_other_sheets() {
    let b = book(true, &[("Sheet1", &[(0, 0, "1"), (0, 1, "=Sheet1!A1"), (0, 2, "=A1+1")])]);
    assert_eq!(b.value(0, 0, 1), Value::Error("#REF!".into()));
    assert_eq!(b.value(0, 0, 2), Value::Number(2.0));
}

#[test]
fn sort_uses_values_from_other_sheets() {
    let mut b = book(false, &[
        ("Keys", &[(0, 0, "3"), (1, 0, "1"), (2, 0, "2")]),
        ("Rows", &[(0, 0, "=Keys!A1"), (0, 1, "c"), (1, 0, "=Keys!A2"), (1, 1, "a"), (2, 0, "=Keys!A3"), (2, 1, "b")]),
    ]);
    b.sort_by(1, 0, true, false);
    let col_b: Vec<String> = (0..3).map(|r| b.sheets[1].raw(r, 1)).collect();
    assert_eq!(col_b, vec!["a", "b", "c"]);
    // Relative references move with their row, as in the single-sheet sort (the row of "a" came from row 2 to row 1).
    assert_eq!(b.sheets[1].raw(0, 0), "=Keys!A1");
}

#[test]
fn sheet_names_in_formulas() {
    assert_eq!(sheet_ref_name("Sales"), "Sales");
    assert_eq!(sheet_ref_name("My Data"), "'My Data'");
    assert_eq!(sheet_ref_name("AB12"), "'AB12'");
    assert_eq!(sheet_ref_name("O'Hara"), "'O''Hara'");
    assert_eq!(rename_sheet_refs("=Sales!A1+sales!B2&\"Sales!C3\"", "Sales", "My Data"), "='My Data'!A1+'My Data'!B2&\"Sales!C3\"");
    assert_eq!(rename_sheet_refs("='Old one'!A1:B3+Other!A1", "old one", "New"), "=New!A1:B3+Other!A1");
}

/// A sheet called "Q1 2026" (or Q1) looks like a cell reference in part: its name must not change when rows move.
#[test]
fn names_of_sheets_that_look_like_cells_stay() {
    use documents_core::refs::{offset, rewrite_refs};
    let down = |f: &str| rewrite_refs(f, |r1, c1, r2, c2| Some([r1 + 1, c1, r2 + 1, c2]));
    for (f, want) in [
        ("='Q1 2026'!B2+B2", "='Q1 2026'!B2+B3"),
        ("='A1'!B2", "='A1'!B2"),
        ("='It''s A1'!B2+A1", "='It''s A1'!B2+A2"),
        ("=Q1!B2", "=Q1!B2"),
        ("=[1]Sales!B2+[Book.xlsx]Q1!C3+C3", "=[1]Sales!B2+[Book.xlsx]Q1!C3+C4"),
        ("=SUM(Table1[Q1])+SUM(Table1[[#All],[A1]])+A1", "=SUM(Table1[Q1])+SUM(Table1[[#All],[A1]])+A2"),
        ("=LOG10(A1)&\"A1\"&_A1&A1b", "=LOG10(A2)&\"A1\"&_A1&A1b"),
        ("=SUM(A1:B2)*$C$3", "=SUM(A2:B3)*$C$4"),
    ] {
        assert_eq!(down(f), want, "{f}");
    }
    assert_eq!(offset("='Q1 2026'!B2+Q1!$B2+Table1[Q1]", 1, 1), "='Q1 2026'!C3+Q1!$B3+Table1[Q1]");
}

#[test]
fn whole_columns_and_rows_move() {
    let mut s = Sheet::named("S");
    s.set(0, 0, "5");
    s.set(1, 0, "6");
    s.set(0, 3, "=SUM(A:A)");
    s.set(0, 4, "=SUM($A:$B)+SUM(2:3)");
    s.insert_col(0);
    assert_eq!((s.raw(0, 4).as_str(), s.raw(0, 5).as_str(), s.display(0, 4).as_str()), ("=SUM(B:B)", "=SUM($B:$C)+SUM(2:3)", "11"));
    s.insert_row(1);
    assert_eq!((s.raw(0, 4).as_str(), s.raw(0, 5).as_str()), ("=SUM(B:B)", "=SUM($B:$C)+SUM(3:4)"));
    s.delete_col(1);
    assert_eq!((s.raw(0, 3).as_str(), s.raw(0, 4).as_str()), ("=SUM(#REF!)", "=SUM($B:$B)+SUM(3:4)"));
    assert_eq!(documents_core::refs::offset("=SUM(A:A)+SUM($A:B)+SUM(1:$2)", 1, 1), "=SUM(B:B)+SUM($A:C)+SUM(2:$2)");
    assert_eq!(documents_core::refs::offset("=SUM(A:A)", 0, -1), "=SUM(#REF!)");
}

/// Rows and columns that move on one sheet take the references of the other sheets, the names and the lists of choices with them.
#[test]
fn other_sheets_follow_a_sheet_whose_rows_move() {
    let mut b = Book::new(false);
    b.reset(&["Q1 2026".into(), "Sum".into()]);
    b.set_cells(0, [(0, 0, "10".into()), (1, 0, "20".into()), (2, 0, "='Q1 2026'!A1+A2".into())]);
    b.set_cells(1, [(0, 0, "=SUM('Q1 2026'!A1:A2)".into()), (1, 0, "='q1 2026'!A2*2+A1".into()), (2, 0, "=Total".into()), (3, 0, "=SUM('Q1 2026'!A:A)".into())]);
    b.set_names(vec![("Total".into(), "'Q1 2026'!$A$1:$A$2".into())]);
    b.sheets[1].validations.push(documents_core::Validation { r2: 5, c2: 5, v1: "='Q1 2026'!$A$1:$A$2".into(), ..Default::default() });
    let before: Vec<String> = [0, 1].iter().map(|r| b.value(1, *r, 0).display()).collect();
    b.insert_row(0, 0);
    assert_eq!(b.sheets[1].raw(0, 0), "=SUM('Q1 2026'!A2:A3)");
    assert_eq!(b.sheets[1].raw(1, 0), "='q1 2026'!A3*2+A1");
    assert_eq!(b.sheets[0].raw(3, 0), "='Q1 2026'!A2+A3");
    assert_eq!(b.sheets[1].validations[0].v1, "='Q1 2026'!$A$2:$A$3");
    assert_eq!(b.sheets[0].names[0].1, "'Q1 2026'!$A$2:$A$3");
    assert_eq!([0, 1].iter().map(|r| b.value(1, *r, 0).display()).collect::<Vec<_>>(), before);
    b.insert_col(0, 0);
    assert_eq!(b.sheets[1].raw(3, 0), "=SUM('Q1 2026'!B:B)");
    b.delete_col(0, 0);
    b.delete_row(0, 0);
    assert_eq!([0, 1].iter().map(|r| b.value(1, *r, 0).display()).collect::<Vec<_>>(), before);
    // Rows of the other sheet do not move references to this one.
    b.insert_row(1, 0);
    assert_eq!(b.sheets[1].raw(1, 0), "=SUM('Q1 2026'!A1:A2)");
    b.delete_row(0, 0);
    b.delete_row(0, 0);
    assert_eq!(b.sheets[1].raw(1, 0), "=SUM(#REF!)".replace("#REF!", "'Q1 2026'!#REF!"));
}

/// The choices of a list on the same sheet stay with their cells.
#[test]
fn the_source_of_a_list_moves_with_its_cells() {
    let mut s = Sheet::named("S");
    s.validations.push(documents_core::Validation { r2: 5, c2: 0, v1: "=$F$1:$F$3".into(), ..Default::default() });
    s.insert_row(0);
    assert_eq!((s.validations[0].r1, s.validations[0].v1.as_str()), (1, "=$F$2:$F$4"));
    s.insert_col(2);
    assert_eq!(s.validations[0].v1, "=$G$2:$G$4");
}
