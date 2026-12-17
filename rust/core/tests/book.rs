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
