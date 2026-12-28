//! Rare forms of formulas that files of Excel and LibreOffice have.
use documents_core::{parse_ref, Sheet, Value};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (at, raw) in cells {
        let (r, c) = parse_ref(at).unwrap();
        s.set(r, c, raw);
    }
    s
}

fn all(s: &Sheet, l: &[(&str, &str)]) {
    for (f, want) in l {
        let mut s = s.clone();
        s.set(40, 20, f);
        assert_eq!(s.shown(40, 20), *want, "{f}");
    }
}

#[test]
fn only_the_part_that_counts_is_calculated() {
    // Each part that does not count goes round in a circle.
    let s = sheet(&[
        ("A1", "=IF(TRUE,1,A1)"), ("A2", "=IF(FALSE,A2,2)"), ("A3", "=IFERROR(3,A3)"), ("A4", "=IFNA(4,A4)"), ("A5", "=CHOOSE(2,A5,5,A5)"),
        ("A6", "=IFS(1=2,A6,1=1,6,A6=1,A6)"), ("A7", "=SWITCH(2,1,A7,2,7,3,A7,A7)"), ("A8", "=SWITCH(9,1,A8,2,A8,8)"), ("A9", "=IF(FALSE,A9)"),
        ("B1", "=IF(TRUE,B1,1)"), ("B2", "=IFS(TRUE,B2)"), ("B3", "=IF(TRUE,\"a)\",'x, )'!A1)"),
    ]);
    for (r, want) in ["1", "2", "3", "4", "5", "6", "7", "8", "FALSE"].iter().enumerate() {
        assert_eq!(s.shown(r as u32, 0), *want);
    }
    assert_eq!((s.shown(0, 1).as_str(), s.shown(1, 1).as_str(), s.shown(2, 1).as_str()), ("#CIRC!", "#CIRC!", "a)"));
    // An array needs all parts, and a fault in the test is the result.
    all(&s, &[("=SUM(IF({1,0,1},10,1))", "21"), ("=IF(1/0,1,2)", "#DIV/0!"), ("=IF(\"x\",1,2)", "#VALUE!"), ("=SUM(IFERROR({1,2},9))", "3"), ("=SUM(CHOOSE({1,2},5,6))", "11"), ("=IF(TRUE)", "TRUE")]);
}

#[test]
fn whole_columns_have_all_their_rows() {
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A5", "5"), ("B2", "x")]);
    all(&s, &[
        ("=ROWS(A:A)", "1048576"), ("=ROWS(A$1:A$1048576)", "1048576"), ("=ROWS(A3:A65536)", "65534"), ("=COLUMNS(2:3)", "16384"), ("=COUNTBLANK(A:A)", "1048573"),
        ("=COUNTBLANK(A2:B1048576)", "2097147"), ("=SUM(A$1:A$1048576)", "8"), ("=SUM($A$2:$B$1048576)", "7"), ("=INDEX(A:A,900000)&\"-\"", "-"), ("=INDEX(A1:A9,10)", "#REF!"),
        ("=VLOOKUP(2,$A$1:$B$1048576,2,0)", "x"), ("=SUMIFS(A1:A1048576,B1:B1048576,\"x\")", "2"),
    ]);
}

#[test]
fn rare_forms() {
    let mut s = sheet(&[("A1", "Name"), ("A2", "4"), ("A3", "5"), ("C1", "Name"), ("C2", ">4")]);
    all(&s, &[("=SUM({1,,3})", "4"), ("=COLUMNS({1,,3})", "3"), ("=COUNT({;1})", "1"), ("=DCOUNT(A1:A3,0,C1:C2)", "1"), ("=DSUM(A1:A3,0,C1:C2)", "#VALUE!")]);
    s.names = std::sync::Arc::new(vec![("MIN1".into(), "$A$3".into())]);
    all(&s, &[("=MIN1*2", "10"), ("=MIN2", "0")]);
    assert_eq!(s.value(1, 0), Value::Number(4.0));
}

#[test]
fn hidden_rows_count_in_a_subtotal_from_1_to_11() {
    let mut s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "4")]);
    s.hidden_rows.insert(1);
    all(&s, &[("=SUBTOTAL(9,A1:A3)", "7"), ("=SUBTOTAL(109,A1:A3)", "5"), ("=AGGREGATE(9,5,A1:A3)", "5"), ("=AGGREGATE(9,4,A1:A3)", "7")]);
}
