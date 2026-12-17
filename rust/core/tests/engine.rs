//! The same cases as the Kotlin tests in app/src/test (SheetTest, SheetFeaturesTest), run against the Rust engine.
use documents_core::{col_index, col_name, parse_ref, ref_name, Sheet, Value};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (r, v) in cells {
        let (row, col) = parse_ref(r).unwrap();
        s.set(row, col, v);
    }
    s
}
fn at(s: &Sheet, r: &str) -> String {
    let (row, col) = parse_ref(r).unwrap();
    s.display(row, col)
}

#[test]
fn column_names() {
    assert_eq!(col_name(0), "A");
    assert_eq!(col_name(25), "Z");
    assert_eq!(col_name(26), "AA");
    assert_eq!(col_name(701), "ZZ");
    assert_eq!(col_name(702), "AAA");
    for i in [0, 7, 25, 26, 51, 700, 1000] {
        assert_eq!(col_index(&col_name(i)), i);
    }
}

#[test]
fn references() {
    assert_eq!(parse_ref("B3"), Some((2, 1)));
    assert_eq!(parse_ref("$A$1"), Some((0, 0)));
    assert_eq!(parse_ref("ab5"), Some((4, 27)));
    assert_eq!(parse_ref("1A"), None);
    assert_eq!(parse_ref("A"), None);
    assert_eq!(parse_ref("A0"), None);
    assert_eq!(parse_ref("ABCD1"), None);
    assert_eq!(ref_name(6, 2), "C7");
}

#[test]
fn arithmetic_and_precedence() {
    let s = sheet(&[("A1", "=2+3*4"), ("A2", "=(2+3)*4"), ("A3", "=2^3"), ("A4", "=10/4"), ("A5", "=-3+5"), ("A6", "=2^3^2"), ("A7", "=-2^2")]);
    assert_eq!(at(&s, "A1"), "14");
    assert_eq!(at(&s, "A2"), "20");
    assert_eq!(at(&s, "A3"), "8");
    assert_eq!(at(&s, "A4"), "2.5");
    assert_eq!(at(&s, "A5"), "2");
    assert_eq!(at(&s, "A6"), "64"); // left-associative, like the Kotlin engine and Excel
    assert_eq!(at(&s, "A7"), "4");
}

#[test]
fn cell_references_and_ranges() {
    let s = sheet(&[("A1", "2"), ("A2", "3"), ("A3", "=A1*A2+1"), ("B1", "10"), ("B2", "20"), ("B3", "30"),
        ("C1", "=SUM(B1:B3)"), ("C2", "=AVERAGE(B1:B3)"), ("C3", "=MAX(A1:B3)"), ("C4", "=COUNT(A1:B3)")]);
    assert_eq!(at(&s, "A3"), "7");
    assert_eq!(at(&s, "C1"), "60");
    assert_eq!(at(&s, "C2"), "20");
    assert_eq!(at(&s, "C3"), "30");
    assert_eq!(at(&s, "C4"), "6"); // A1, A2, A3 (a formula) and B1:B3
}

#[test]
fn edits_recalculate() {
    let mut s = sheet(&[("A1", "1"), ("A2", "=A1+1")]);
    assert_eq!(at(&s, "A2"), "2");
    s.set(0, 0, "41");
    assert_eq!(at(&s, "A2"), "42");
}

#[test]
fn logic_and_text() {
    let s = sheet(&[("A1", "5"), ("B1", "=IF(A1>3,\"big\",\"small\")"), ("B2", "=\"a\"&\"b\"&A1"), ("B3", "=LEN(\"hello\")"),
        ("B4", "=UPPER(\"abc\")"), ("B5", "=3>2"), ("B6", "=AND(A1>1,A1<10)"), ("B7", "=ROUND(2.567,2)"), ("B8", "=\"Apple\"=\"apple\""), ("B9", "=LEN(\"é\")")]);
    assert_eq!(at(&s, "B1"), "big");
    assert_eq!(at(&s, "B2"), "ab5");
    assert_eq!(at(&s, "B3"), "5");
    assert_eq!(at(&s, "B4"), "ABC");
    assert_eq!(at(&s, "B5"), "TRUE");
    assert_eq!(at(&s, "B6"), "TRUE");
    assert_eq!(at(&s, "B7"), "2.57");
    assert_eq!(at(&s, "B8"), "TRUE");
    assert_eq!(at(&s, "B9"), "1");
}

#[test]
fn errors() {
    let s = sheet(&[("A1", "=1/0"), ("A2", "=FOO(1)"), ("A3", "=\"x\"+1"), ("A4", "=A1+1"), ("A5", "=AVERAGE(Z1:Z3)"), ("A6", "=1+"), ("A7", "=SQRT(-1)"), ("A8", "=ABS()"), ("A9", "=XYZ")]);
    assert_eq!(at(&s, "A1"), "#DIV/0!");
    assert_eq!(at(&s, "A2"), "#NAME?");
    assert_eq!(at(&s, "A3"), "#VALUE!");
    assert_eq!(at(&s, "A4"), "#DIV/0!");
    assert_eq!(at(&s, "A5"), "#DIV/0!");
    assert_eq!(at(&s, "A6"), "#ERR!");
    assert_eq!(at(&s, "A7"), "#NUM!");
    assert_eq!(at(&s, "A8"), "#ERR!");
    assert_eq!(at(&s, "A9"), "#NAME?");
}

#[test]
fn circular_reference_does_not_hang() {
    let s = sheet(&[("A1", "=A1+1"), ("B1", "=C1"), ("C1", "=B1")]);
    assert_eq!(at(&s, "A1"), "#CIRC!");
    assert_eq!(at(&s, "B1"), "#CIRC!");
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    let f = format!("={}1{}", "(".repeat(5000), ")".repeat(5000));
    let s = sheet(&[("A1", &f)]);
    assert_eq!(at(&s, "A1"), "#ERR!");
    let g = format!("={}1", "-".repeat(5000));
    let s = sheet(&[("A1", &g)]);
    assert_eq!(at(&s, "A1"), "#ERR!");
}

#[test]
fn row_and_column_shifts() {
    let mut s = sheet(&[("A1", "top"), ("A2", "mid"), ("A3", "end")]);
    s.insert_row(1);
    assert_eq!(s.raw(1, 0), "");
    assert_eq!(s.raw(2, 0), "mid");
    assert_eq!(s.raw(3, 0), "end");
    s.delete_row(2);
    assert_eq!(s.raw(2, 0), "end");
    assert_eq!(s.raw(0, 0), "top");
    s.insert_col(0);
    assert_eq!(s.raw(0, 1), "top");
    s.delete_col(1);
    assert_eq!(s.raw(0, 0), "");
}

#[test]
fn plain_values_are_typed() {
    let s = sheet(&[("A1", "12"), ("A2", "TRUE"), ("A3", "hello"), ("A4", "1e3"), ("A5", "5d"), ("A6", "inf")]);
    assert_eq!(s.value(0, 0), Value::Number(12.0));
    assert_eq!(s.value(1, 0), Value::Bool(true));
    assert_eq!(s.value(2, 0), Value::Text("hello".into()));
    assert_eq!(s.value(3, 0), Value::Number(1000.0));
    // Intentional difference: Java would read "5d" as 5.0, Rust keeps it as text
    assert_eq!(s.value(4, 0), Value::Text("5d".into()));
    assert_eq!(s.value(5, 0), Value::Text("inf".into()));
}

#[test]
fn sorting() {
    let mut s = sheet(&[("A1", "Name"), ("A2", "b"), ("A3", "A"), ("A4", "c"), ("B1", "n"), ("B2", "10"), ("B3", "9"), ("B4", "100")]);
    s.sort_by(0, true, true);
    assert_eq!((s.raw(1, 0), s.raw(2, 0), s.raw(3, 0)), ("A".into(), "b".into(), "c".into()));
    s.sort_by(1, false, true); // numeric, descending
    assert_eq!((s.raw(1, 1), s.raw(2, 1), s.raw(3, 1)), ("100".into(), "10".into(), "9".into()));
    assert_eq!(s.raw(0, 0), "Name");
}

#[test]
fn rounding_matches_excel() {
    let s = sheet(&[("A1", "=ROUND(2.5,0)"), ("A2", "=ROUND(-2.5,0)"), ("A3", "=ROUND(1234.5678,-2)"), ("A4", "=ROUND(0.5)")]);
    assert_eq!(at(&s, "A1"), "3");
    assert_eq!(at(&s, "A2"), "-3"); // halves away from zero, as in Excel
    assert_eq!(at(&s, "A3"), "1200");
    assert_eq!(at(&s, "A4"), "1");
}

#[test]
fn cached_values_follow_edits() {
    use documents_core::sheet::Sheet;
    let mut s = Sheet::new();
    s.set(0, 0, "2");
    s.set(0, 1, "=A1*10");
    s.set(1, 1, "=B1+1");
    assert_eq!(s.display(1, 1), "21");
    s.set(0, 0, "5"); // a precedent changes: every dependent must be recomputed
    assert_eq!(s.display(1, 1), "51");
    s.insert_row(0); // structural edits move the formulas' references with their cells
    assert_eq!(s.raw(2, 1), "=B2+1");
    assert_eq!(s.display(2, 1), "51");
    s.set(0, 1, "=B1"); // a new cycle appears after values were cached
    assert_eq!(s.display(0, 1), "#CIRC!");
}

#[test]
fn long_running_total_is_not_circular() {
    use documents_core::sheet::Sheet;
    let mut s = Sheet::new();
    for r in 0..5000u32 {
        s.set(r, 0, "1");
        s.set(r, 1, &if r == 0 { "=A1".to_string() } else { format!("=B{}+A{}", r, r + 1) });
    }
    // Evaluated from the bottom first: the warm-up keeps the recursion shallow, so this neither errors nor overflows the stack.
    assert_eq!(s.display(4999, 1), "5000");
}

#[test]
fn structural_edits_and_sort_keep_formulas_right() {
    use documents_core::sheet::Sheet;
    let mut s = Sheet::new();
    for (r, (name, q, p)) in [("Ink", "3", "4.25"), ("Pens", "1", "3"), ("Paper", "6", "3")].iter().enumerate() {
        let r = r as u32 + 1;
        s.set(r, 0, name); s.set(r, 1, q); s.set(r, 2, p);
        s.set(r, 3, &format!("=B{}*C{}", r + 1, r + 1));
    }
    s.set(0, 0, "Item"); s.set(4, 3, "=SUM(D2:D4)"); s.set(5, 3, "=\"D2 stays\"&$D$2");
    assert_eq!(s.display(4, 3), "33.75");
    s.insert_row(2);
    assert_eq!(s.raw(5, 3), "=SUM(D2:D5)");          // the range grew
    assert_eq!(s.raw(4, 3), "=B5*C5");
    assert_eq!(s.raw(6, 3), "=\"D2 stays\"&$D$2"); // quoted text untouched; $D$2 still the Ink row
    assert_eq!(s.display(5, 3), "33.75");
    s.delete_row(2);
    assert_eq!(s.raw(4, 3), "=SUM(D2:D4)");
    s.set(4, 3, "=D3+D9"); s.delete_row(2);
    assert_eq!(s.raw(3, 3), "=#REF!+D8");             // the deleted cell becomes #REF!
    s.set(3, 3, "=SUM(D2:D3)");
    s.insert_col(1);
    assert_eq!(s.raw(1, 4), "=C2*D2");
    s.delete_col(1);
    // Sorting by a formula column compares values; rows move whole (formulas follow their row, formats too).
    let mut t = Sheet::new();
    t.set(0, 0, "Item");
    for (r, (name, q, p)) in [("Ink", "3", "4.25"), ("Pens", "1", "3"), ("Paper", "6", "3"), ("", "", "")].iter().enumerate() {
        let r = r as u32 + 1;
        if name.is_empty() { t.set(r, 4, "note"); continue; }   // a row with a blank sort key
        t.set(r, 0, name); t.set(r, 1, q); t.set(r, 2, p); t.set(r, 3, &format!("=B{}*C{}", r + 1, r + 1));
    }
    t.set_fmt(2, 0, documents_core::sheet::CellFmt { bold: true, ..Default::default() });   // Pens is bold
    t.sort_by(3, true, true);
    let names: Vec<String> = (1..4).map(|r| t.raw(r, 0)).collect();
    assert_eq!(names, vec!["Pens", "Ink", "Paper"]);
    assert_eq!(t.raw(1, 3), "=B2*C2"); assert_eq!(t.display(1, 3), "3");
    assert_eq!(t.display(2, 3), "12.75"); assert_eq!(t.display(3, 3), "18");
    assert!(t.fmt_of(1, 0).bold && !t.fmt_of(2, 0).bold, "the format moved with Pens");
    assert_eq!(t.raw(4, 4), "note");                                 // blank key last
    t.sort_by(3, false, true);
    assert_eq!(t.raw(1, 0), "Paper"); assert_eq!(t.raw(4, 4), "note"); // still last when descending
}
