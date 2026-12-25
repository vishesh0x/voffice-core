//! The formula engine's grammar: array math, array constants, percent, spilled arrays, whole columns, LET and LAMBDA.
use documents_core::{parse_ref, Book, Sheet};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (a, v) in cells {
        let (r, c) = parse_ref(a).unwrap();
        s.set(r, c, v);
    }
    s
}

fn shown(s: &Sheet, a: &str) -> String {
    let (r, c) = parse_ref(a).unwrap();
    s.display(r, c)
}

fn one(f: &str) -> String {
    shown(&sheet(&[("Z1", f)]), "Z1")
}

#[test]
fn array_math() {
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "10"), ("B2", "20"), ("B3", "30"),
        ("C1", "=SUMPRODUCT((A1:A3>1)*B1:B3)"), ("C2", "=SUM(A1:A3*B1:B3)"), ("C3", "=SUM((A1:A3=2)+0)"), ("C4", "=SUM(-A1:A3)"),
        ("C5", "=SUM(A1:A3^2)"), ("C6", "=SUM(ABS(-A1:A3))")]);
    assert_eq!(shown(&s, "C1"), "50");
    assert_eq!(shown(&s, "C2"), "140");
    assert_eq!(shown(&s, "C3"), "1");
    assert_eq!(shown(&s, "C4"), "-6");
    assert_eq!(shown(&s, "C5"), "14");
    assert_eq!(shown(&s, "C6"), "6");
}

#[test]
fn array_constants_percent_and_quotes() {
    assert_eq!(one("=SUM({1,2,3})"), "6");
    assert_eq!(one("=SUM({1,2;3,4})"), "10");
    assert_eq!(one("=ROWS({1,2;3,4})"), "2");
    assert_eq!(one("=SUM({-1,2.5})"), "1.5");
    assert_eq!(one("=50%"), "0.5");
    assert_eq!(one("=200*10%"), "20");
    assert_eq!(one("=\"say \"\"hi\"\"\""), "say \"hi\"");
    assert_eq!(one("=IF(TRUE,,2)"), "0");
    assert_eq!(one("=SUM({1,2}*{3;4})"), "21");
}

#[test]
fn spilled_arrays() {
    let s = sheet(&[("A1", "={1,2,3}"), ("A3", "=B1+C1"), ("E1", "={1;2}*10"), ("F5", "=SUM(E1#)"), ("G1", "=E1:E2")]);
    assert_eq!(shown(&s, "A1"), "1");
    assert_eq!(shown(&s, "B1"), "2");
    assert_eq!(shown(&s, "C1"), "3");
    assert_eq!(shown(&s, "A3"), "5");
    assert_eq!(shown(&s, "E2"), "20");
    assert_eq!(shown(&s, "F5"), "30");
    assert_eq!(shown(&s, "G2"), "20");
    // A cell in the way.
    let s = sheet(&[("A1", "={1,2,3}"), ("C1", "x")]);
    assert_eq!(shown(&s, "A1"), "#SPILL!");
    assert_eq!(shown(&s, "B1"), "");
    // A formula above the array reads it (a second round of evaluation).
    let s = sheet(&[("A1", "=B5+1"), ("B4", "={7;8}")]);
    assert_eq!(shown(&s, "A1"), "9");
}

#[test]
fn spilled_cells_come_back_with_formula_values() {
    let mut b = Book::new(false);
    b.reset(&["S".to_string()]);
    b.set_cells(0, [(0, 0, "={1,2}".to_string())]);
    let v = b.formula_values(0);
    assert_eq!(v.len(), 2);
    assert_eq!((v[1].0, v[1].1), (0, 1));
}

#[test]
fn whole_columns_and_rows() {
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A5", "3"), ("B1", "4"), ("D1", "=SUM(A:A)"), ("D2", "=SUM($A:$B)"), ("D3", "=SUM(1:1)")]);
    assert_eq!(shown(&s, "D1"), "6");
    assert_eq!(shown(&s, "D2"), "10");
    // Row 1 holds A1, B1 and D1 itself: D3 reads D1.
    assert_eq!(shown(&s, "D3"), "11");
}

#[test]
fn let_and_lambda() {
    assert_eq!(one("=LET(x, 2, y, x*3, x+y)"), "8");
    assert_eq!(one("=LET(x,2,LET(x,5,x)+x)"), "7");
    assert_eq!(one("=LAMBDA(a, b, a*b)(6, 7)"), "42");
    assert_eq!(one("=LET(sq, LAMBDA(n, n*n), sq(9))"), "81");
    assert_eq!(one("=LET(x, 1/0, IFERROR(x, \"bad\"))"), "bad");
    assert_eq!(one("=LAMBDA(a, a)"), "#CALC!");
}

#[test]
fn workbook_names() {
    let mut b = Book::new(false);
    b.reset(&["Data".to_string(), "Calc".to_string()]);
    b.set_cells(0, [(0, 0, "5".to_string()), (1, 0, "6".to_string())]);
    b.set_cells(1, [(0, 0, "=SUM(Sales)*Rate".to_string()), (1, 0, "=Twice(4)".to_string())]);
    b.set_names(vec![("Sales".into(), "Data!$A$1:$A$2".into()), ("Rate".into(), "=2".into()), ("Twice".into(), "=LAMBDA(x, x*2)".into())]);
    assert_eq!(b.value(1, 0, 0).display(), "22");
    assert_eq!(b.value(1, 1, 0).display(), "8");
}

#[test]
fn text_numbers_near_equal_numbers_and_week_days() {
    let v = one;
    for (f, want) in [
        ("=\"50%\"*4", "2"),
        ("=\"$1,200\"+1", "1201"),
        ("=\"2024-03-15\"+1", "45367"),
        ("=\"abc\"+1", "#VALUE!"),
        ("=\"\"+1", "#VALUE!"),
        ("=0.1+0.2=0.3", "TRUE"),
        ("=1.1-1-0.1", "0"),
        ("=4503599627370497=4503599627370496", "FALSE"),
        ("=1.0000001=1", "FALSE"),
        // 15 March 2024 is a Friday.
        ("=WEEKDAY(45366)", "6"),
        ("=WEEKDAY(45366,2)", "5"),
        ("=WEEKDAY(45366,3)", "4"),
        ("=WEEKDAY(45366,13)", "3"),
        ("=WEEKDAY(45366,16)", "7"),
        ("=WEEKDAY(45366,4)", "#NUM!"),
        ("=ROUNDSIG(12345.678,3)", "12300"),
        ("=ROUNDSIG(-0.0012345,2)", "-0.0012"),
        ("=ASC(\"ＡＢ　ガパヴ”\")", "AB ｶﾞﾊﾟｳﾞ\""),
        ("=DBCS(\"AB ｶﾞﾊﾟｳﾞ\")", "ＡＢ　ガパヴ"),
    ] {
        assert_eq!(v(f), want, "{f}");
    }
}
