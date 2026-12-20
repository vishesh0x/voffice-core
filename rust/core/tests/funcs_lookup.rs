//! Lookup, reference, dynamic-array, matrix and LAMBDA helper functions (rust/core/src/funcs/lookup.rs). Expected values follow
//! Microsoft Excel (its documentation examples) and were checked with LibreOffice Calc where it has the function.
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

/// The values of a spilled block, row by row ("a,b;c,d"), read from the sheet.
fn block(s: &Sheet, from: &str, rows: u32, cols: u32) -> String {
    let (r0, c0) = parse_ref(from).unwrap();
    (0..rows).map(|r| (0..cols).map(|c| s.display(r0 + r, c0 + c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")
}

/// A formula put in Z1 of a sheet with `cells`, and the spilled block it gives.
fn spill(cells: &[(&str, &str)], f: &str, rows: u32, cols: u32) -> String {
    let mut all = cells.to_vec();
    all.push(("Z1", f));
    let s = sheet(&all);
    // The cell after the block must be empty (the array is not larger than expected).
    let (r0, c0) = parse_ref("Z1").unwrap();
    assert_eq!(s.display(r0 + rows, c0), "", "{f}: more rows than {rows}");
    assert_eq!(s.display(r0, c0 + cols), "", "{f}: more columns than {cols}");
    block(&s, "Z1", rows, cols)
}

fn arr(f: &str, rows: u32, cols: u32) -> String {
    spill(&[], f, rows, cols)
}

/// A table in A1:C5: names, numbers, text.
fn table() -> Vec<(&'static str, &'static str)> {
    vec![
        ("A1", "Pear"),
        ("B1", "3"),
        ("C1", "x"),
        ("A2", "apple"),
        ("B2", "1"),
        ("C2", "y"),
        ("A3", "Fig"),
        ("B3", "5"),
        ("C3", "x"),
        ("A4", "Apple"),
        ("B4", "2"),
        ("C4", "z"),
        ("A5", "kiwi"),
        ("B5", "4"),
        ("C5", "x"),
    ]
}

#[test]
fn row_and_column() {
    let s = sheet(&[("C5", "=ROW()"), ("C6", "=COLUMN()"), ("A1", "=ROW(B7)"), ("A2", "=COLUMN(AB1)"), ("A3", "=ROW(D2:F4)")]);
    assert_eq!(shown(&s, "C5"), "5");
    assert_eq!(shown(&s, "C6"), "3");
    assert_eq!(shown(&s, "A1"), "7");
    assert_eq!(shown(&s, "A2"), "28");
    assert_eq!(block(&s, "A3", 3, 1), "2;3;4");
    assert_eq!(arr("=COLUMN(B1:D9)", 1, 3), "2,3,4");
    assert_eq!(one("=SUM(ROW(A1:A10))"), "55");
    assert_eq!(one("=ROW(5)"), "#VALUE!");
    assert_eq!(one("=ROWS(A1:C5)*COLUMNS(A1:C5)"), "15");
}

#[test]
fn address() {
    assert_eq!(one("=ADDRESS(2,3)"), "$C$2");
    assert_eq!(one("=ADDRESS(2,3,2)"), "C$2");
    assert_eq!(one("=ADDRESS(2,3,3)"), "$C2");
    assert_eq!(one("=ADDRESS(2,3,4)"), "C2");
    assert_eq!(one("=ADDRESS(2,3,2,FALSE)"), "R2C[3]");
    assert_eq!(one("=ADDRESS(2,3,1,FALSE)"), "R2C3");
    assert_eq!(one("=ADDRESS(2,3,4,FALSE)"), "R[2]C[3]");
    assert_eq!(one("=ADDRESS(2,3,1,FALSE,\"[Book1]Sheet1\")"), "'[Book1]Sheet1'!R2C3");
    assert_eq!(one("=ADDRESS(2,3,1,FALSE,\"EXCEL SHEET\")"), "'EXCEL SHEET'!R2C3");
    assert_eq!(one("=ADDRESS(1,1,1,TRUE,\"Data\")"), "Data!$A$1");
    assert_eq!(one("=ADDRESS(1,16384)"), "$XFD$1");
    assert_eq!(one("=ADDRESS(1048576,1,4)"), "A1048576");
    assert_eq!(one("=ADDRESS(0,1)"), "#VALUE!");
    assert_eq!(one("=ADDRESS(1,16385)"), "#VALUE!");
    assert_eq!(one("=ADDRESS(1,1,5)"), "#VALUE!");
    assert_eq!(arr("=ADDRESS({1;2},1)", 2, 1), "$A$1;$A$2");
}

#[test]
fn offset() {
    let s = sheet(&[
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("B1", "10"),
        ("B2", "20"),
        ("B3", "30"),
        ("D1", "=OFFSET(A1,1,1)"),
        ("D2", "=SUM(OFFSET(A1,0,0,3,2))"),
        ("D3", "=SUM(OFFSET(B3,-2,0,-2))"),
        ("D4", "=OFFSET(A1,-1,0)"),
        ("D5", "=OFFSET(A1,0,0,0)"),
        ("D6", "=SUM(OFFSET(A1:B1,2,0))"),
        ("D7", "=OFFSET(5,1,1)"),
    ]);
    assert_eq!(shown(&s, "D1"), "20");
    assert_eq!(shown(&s, "D2"), "66");
    // A negative height reaches up from the moved corner (B1 alone: B0 is off the sheet).
    assert_eq!(shown(&s, "D3"), "#REF!");
    assert_eq!(shown(&s, "D4"), "#REF!");
    assert_eq!(shown(&s, "D5"), "#REF!");
    assert_eq!(shown(&s, "D6"), "33");
    assert_eq!(shown(&s, "D7"), "#VALUE!");
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("C1", "=SUM(OFFSET(A3,0,0,-3))"), ("C2", "=OFFSET(A1,0,0,2,1)")]);
    assert_eq!(shown(&s, "C1"), "6");
    assert_eq!(block(&s, "C2", 2, 1), "1;2");
}

#[test]
fn indirect() {
    let mut b = Book::new(false);
    b.reset(&["Main".to_string(), "Sheet 2".to_string()]);
    b.set_cells(1, [(0, 0, "7".to_string()), (1, 0, "8".to_string()), (1, 1, "9".to_string())]);
    b.set_cells(
        0,
        [
            (0, 0, "B2".to_string()),
            (1, 1, "42".to_string()),
            (0, 2, "=INDIRECT(A1)".to_string()),
            (1, 2, "=INDIRECT(\"'Sheet 2'!A2\")".to_string()),
            (2, 2, "=SUM(INDIRECT(\"'Sheet 2'!A1:B2\"))".to_string()),
            (3, 2, "=INDIRECT(\"R2C2\",FALSE)".to_string()),
            (4, 2, "=INDIRECT(\"R[-3]C[-1]\",FALSE)".to_string()),
            (5, 2, "=SUM(INDIRECT(\"'Sheet 2'!A:A\"))".to_string()),
            (6, 2, "=INDIRECT(\"nowhere!A1\")".to_string()),
            (7, 2, "=INDIRECT(\"A1:\")".to_string()),
            (8, 2, "=SUM(INDIRECT(\"Stock\"))".to_string()),
            (9, 2, "=SUM(INDIRECT(\"'Sheet 2'!R1C1:R2C2\",FALSE))".to_string()),
            (10, 2, "=INDIRECT(\"Main!B\"&2)".to_string()),
            (11, 2, "=SUM(INDIRECT(\"2:2\"))".to_string()),
        ],
    );
    b.set_names(vec![("Stock".into(), "'Sheet 2'!$A$1:$A$2".into())]);
    assert_eq!(b.value(0, 0, 2).display(), "42");
    assert_eq!(b.value(0, 1, 2).display(), "8");
    assert_eq!(b.value(0, 2, 2).display(), "24");
    assert_eq!(b.value(0, 3, 2).display(), "42");
    assert_eq!(b.value(0, 4, 2).display(), "42");
    assert_eq!(b.value(0, 5, 2).display(), "15");
    assert_eq!(b.value(0, 6, 2).display(), "#REF!");
    assert_eq!(b.value(0, 7, 2).display(), "#REF!");
    assert_eq!(b.value(0, 8, 2).display(), "15");
    assert_eq!(b.value(0, 9, 2).display(), "24");
    assert_eq!(b.value(0, 10, 2).display(), "42");
    // Row 2: B2 (42) and C2 (8).
    assert_eq!(b.value(0, 11, 2).display(), "50");
}

#[test]
fn areas_formulas_and_links() {
    let s = sheet(&[
        ("A1", "=1+1"),
        ("A2", "5"),
        ("B1", "=FORMULATEXT(A1)"),
        ("B2", "=FORMULATEXT(A2)"),
        ("B3", "=ISFORMULA(A1)"),
        ("B4", "=ISFORMULA(A2)"),
        ("B5", "=AREAS(A1:C9)"),
        ("B6", "=AREAS(5)"),
        ("B7", "=ISFORMULA(A1:A2)"),
        ("B9", "=FORMULATEXT(5)"),
    ]);
    assert_eq!(shown(&s, "B1"), "=1+1");
    assert_eq!(shown(&s, "B2"), "#N/A");
    assert_eq!(shown(&s, "B3"), "TRUE");
    assert_eq!(shown(&s, "B4"), "FALSE");
    assert_eq!(shown(&s, "B5"), "1");
    assert_eq!(shown(&s, "B6"), "#VALUE!");
    assert_eq!(block(&s, "B7", 2, 1), "TRUE;FALSE");
    assert_eq!(shown(&s, "B9"), "#VALUE!");
    assert_eq!(one("=HYPERLINK(\"https://example.com\",\"Site\")"), "Site");
    assert_eq!(one("=HYPERLINK(\"https://example.com\")"), "https://example.com");
    assert_eq!(one("=HYPERLINK(\"x\",42)"), "42");
    assert_eq!(one("=GETPIVOTDATA(\"Sales\",A1)"), "#REF!");
}

#[test]
fn index() {
    let t = table();
    assert_eq!(spill(&t, "=INDEX(A1:C5,3,2)", 1, 1), "5");
    assert_eq!(spill(&t, "=INDEX(A1:C5,0,2)", 5, 1), "3;1;5;2;4");
    assert_eq!(spill(&t, "=INDEX(A1:C5,2,0)", 1, 3), "apple,1,y");
    assert_eq!(spill(&t, "=INDEX(A1:C5,2)", 1, 3), "apple,1,y");
    assert_eq!(spill(&t, "=INDEX(B1:B5,3)", 1, 1), "5");
    assert_eq!(spill(&t, "=SUM(INDEX(A1:C5,0,2))", 1, 1), "15");
    assert_eq!(spill(&t, "=INDEX(A1:C5,{1;3},1)", 2, 1), "Pear;Fig");
    assert_eq!(spill(&t, "=INDEX(A1:C5,6,1)", 1, 1), "#REF!");
    assert_eq!(spill(&t, "=INDEX(A1:C5,1,4)", 1, 1), "#REF!");
    assert_eq!(spill(&t, "=INDEX(A1:C5,-1,1)", 1, 1), "#VALUE!");
    assert_eq!(spill(&t, "=INDEX(A1:C5,1,1,2)", 1, 1), "#REF!");
    assert_eq!(one("=INDEX({1,2,3},2)"), "2");
    assert_eq!(one("=INDEX({1,2;3,4},2,1)"), "3");
    assert_eq!(one("=INDEX({1,2;3,4},1.9,2.9)"), "2");
    assert_eq!(arr("=INDEX({1,2;3,4},0,0)", 2, 2), "1,2;3,4");
    // An empty cell gives 0.
    assert_eq!(spill(&[("A1", "1")], "=INDEX(A1:A3,2)", 1, 1), "0");
}

#[test]
fn match_and_xmatch() {
    let t = table();
    assert_eq!(one("=MATCH(39,{25,38,40,41})"), "2");
    assert_eq!(one("=MATCH(41,{25,38,40,41},0)"), "4");
    assert_eq!(one("=MATCH(40,{25,38,40,41},-1)"), "#N/A");
    assert_eq!(one("=MATCH(3,{5,4,3,2,1},-1)"), "3");
    assert_eq!(one("=MATCH(3.5,{5,4,3,2,1},-1)"), "2");
    assert_eq!(one("=MATCH(\"~*\",{\"a\",\"*\"},0)"), "2");
    assert_eq!(one("=MATCH(\"b\",{\"a\",\"b\",\"c\"},0)"), "2");
    assert_eq!(one("=MATCH(1,{\"1\",1},0)"), "2");
    assert_eq!(one("=MATCH(1,{1,2;3,4},0)"), "#N/A");
    assert_eq!(spill(&t, "=MATCH(\"app*\",A1:A5,0)", 1, 1), "2");
    assert_eq!(spill(&t, "=MATCH({3;5},B1:B5,0)", 2, 1), "1;3");
    assert_eq!(spill(&t, "=VLOOKUP({\"Fig\";\"Pear\"},A1:C5,2,FALSE)", 2, 1), "5;3");
    assert_eq!(spill(&t, "=HLOOKUP(\"b\",{\"a\",\"b\";1,2},2,FALSE)", 1, 1), "2");

    assert_eq!(one("=XMATCH(4,{5,4,3,2,1})"), "2");
    assert_eq!(one("=XMATCH(4.5,{5,4,3,2,1},1)"), "1");
    assert_eq!(one("=XMATCH(4.5,{5,4,3,2,1},-1)"), "2");
    assert_eq!(one("=XMATCH(9,{5,4,3,2,1},1)"), "#N/A");
    assert_eq!(one("=XMATCH(0,{5,4,3,2,1},-1)"), "#N/A");
    assert_eq!(one("=XMATCH(\"Gra?e\",{\"Apple\",\"Grape\",\"Banana\"},2)"), "2");
    assert_eq!(one("=XMATCH(\"Gra?e\",{\"Apple\",\"Grape\",\"Banana\"})"), "#N/A");
    assert_eq!(one("=XMATCH(\"*an*\",{\"Apple\",\"Grape\",\"Banana\"},2,-1)"), "3");
    assert_eq!(one("=XMATCH(2,{2,1,2},0,-1)"), "3");
    assert_eq!(one("=XMATCH(2.5,{3,1,3},1,-1)"), "3");
    assert_eq!(one("=XMATCH(3,{1,2,3,4,5},0,2)"), "3");
    assert_eq!(one("=XMATCH(3.5,{1,2,3,4,5},1,2)"), "4");
    assert_eq!(one("=XMATCH(3.5,{1,2,3,4,5},-1,2)"), "3");
    assert_eq!(one("=XMATCH(3.5,{5,4,3,2,1},1,-2)"), "2");
    assert_eq!(one("=XMATCH(3.5,{5,4,3,2,1},-1,-2)"), "3");
    assert_eq!(one("=XMATCH(6,{1,2,3,4,5},1,2)"), "#N/A");
    assert_eq!(one("=XMATCH(\"B\",{\"a\",\"b\",\"c\"},0,2)"), "2");
    assert_eq!(one("=XMATCH(1,{1,2},3)"), "#VALUE!");
    assert_eq!(one("=XMATCH(1,{1,2},0,0)"), "#VALUE!");
    assert_eq!(one("=XMATCH(1,{1,2;3,4})"), "#VALUE!");
    assert_eq!(one("=XMATCH(1/0,{1,2})"), "#DIV/0!");
    assert_eq!(arr("=XMATCH({3,1},{1,2,3})", 1, 2), "3,1");
}

#[test]
fn xlookup() {
    let t = table();
    assert_eq!(spill(&t, "=XLOOKUP(\"Fig\",A1:A5,B1:B5)", 1, 1), "5");
    assert_eq!(spill(&t, "=XLOOKUP(\"APPLE\",A1:A5,B1:B5)", 1, 1), "1");
    assert_eq!(spill(&t, "=XLOOKUP(\"APPLE\",A1:A5,B1:B5,,0,-1)", 1, 1), "2");
    assert_eq!(spill(&t, "=XLOOKUP(\"Fig\",A1:A5,B1:C5)", 1, 2), "5,x");
    assert_eq!(spill(&t, "=XLOOKUP(\"zz\",A1:A5,B1:B5,\"none\")", 1, 1), "none");
    assert_eq!(spill(&t, "=XLOOKUP(\"zz\",A1:A5,B1:B5)", 1, 1), "#N/A");
    assert_eq!(spill(&t, "=XLOOKUP(\"P*\",A1:A5,B1:B5)", 1, 1), "#N/A");
    assert_eq!(spill(&t, "=XLOOKUP(\"P*\",A1:A5,B1:B5,,2)", 1, 1), "3");
    assert_eq!(spill(&t, "=XLOOKUP(4.5,B1:B5,A1:A5,,-1)", 1, 1), "kiwi");
    assert_eq!(spill(&t, "=XLOOKUP(4.5,B1:B5,A1:A5,,1)", 1, 1), "Fig");
    assert_eq!(spill(&t, "=XLOOKUP({\"Fig\";\"kiwi\"},A1:A5,B1:B5)", 2, 1), "5;4");
    assert_eq!(spill(&t, "=XLOOKUP(\"Fig\",A1:A5,B1:B4)", 1, 1), "#VALUE!");
    assert_eq!(one("=XLOOKUP(2,{1,2,3},{\"a\",\"b\",\"c\"})"), "b");
    assert_eq!(arr("=XLOOKUP(2,{1,2,3},{\"a\",\"b\",\"c\";\"d\",\"e\",\"f\"})", 2, 1), "b;e");
    assert_eq!(one("=XLOOKUP(3,{1,2,3},{\"a\",\"b\",\"c\"},,0,2)"), "c");
    assert_eq!(one("=XLOOKUP(1/0,{1,2,3},{\"a\",\"b\",\"c\"})"), "#DIV/0!");
    // if_not_found given as an empty cell reference is that cell (0), not #N/A.
    assert_eq!(spill(&t, "=XLOOKUP(\"zz\",A1:A5,B1:B5,D9)", 1, 1), "0");
}

#[test]
fn lookup_and_choose() {
    let colors = "{\"red\",\"orange\",\"yellow\",\"green\",\"blue\"}";
    let v = "{4.14,4.19,5.17,5.77,6.39}";
    assert_eq!(one(&format!("=LOOKUP(4.19,{v},{colors})")), "orange");
    assert_eq!(one(&format!("=LOOKUP(5.75,{v},{colors})")), "yellow");
    assert_eq!(one(&format!("=LOOKUP(7.66,{v},{colors})")), "blue");
    assert_eq!(one(&format!("=LOOKUP(0,{v},{colors})")), "#N/A");
    assert_eq!(one("=LOOKUP(\"C\",{\"a\",\"b\",\"c\",\"d\";1,2,3,4})"), "3");
    assert_eq!(one("=LOOKUP(\"bump\",{\"a\",1;\"b\",2;\"c\",3})"), "2");
    assert_eq!(one("=LOOKUP(3,{1,2,3})"), "3");
    let t = table();
    assert_eq!(spill(&t, "=LOOKUP(2,1/(C1:C5=\"x\"),A1:A5)", 1, 1), "kiwi");
    assert_eq!(spill(&t, "=LOOKUP({1.5;9},B2:B2,A2:A2)", 2, 1), "apple;apple");
    assert_eq!(spill(&t, "=CHOOSE({1,2},B1:B5,A1:A5)", 5, 2), "3,Pear;1,apple;5,Fig;2,Apple;4,kiwi");
    assert_eq!(spill(&t, "=VLOOKUP(\"Fig\",CHOOSE({1,2},A1:A5,C1:C5),2,FALSE)", 1, 1), "x");
    assert_eq!(arr("=CHOOSE({1,3},\"a\",\"b\")", 1, 2), "a,#VALUE!");
    assert_eq!(one("=CHOOSE(2,\"a\",\"b\")"), "b");
}

#[test]
fn unique_and_filter() {
    let t = table();
    assert_eq!(arr("=UNIQUE({1;1;2;3;3})", 3, 1), "1;2;3");
    assert_eq!(arr("=UNIQUE({1;1;2;3;3},,TRUE)", 1, 1), "2");
    assert_eq!(arr("=UNIQUE({1,1,2},TRUE)", 1, 2), "1,2");
    assert_eq!(arr("=UNIQUE({1,2;1,2;1,3})", 2, 2), "1,2;1,3");
    assert_eq!(arr("=UNIQUE({1;1},,TRUE)", 1, 1), "#CALC!");
    // Text compares without case; the first one seen is kept.
    assert_eq!(spill(&t, "=UNIQUE(LOWER(A1:A5))", 4, 1), "pear;apple;fig;kiwi");
    assert_eq!(spill(&t, "=UNIQUE(A1:A5)", 4, 1), "Pear;apple;Fig;kiwi");
    assert_eq!(spill(&t, "=UNIQUE(C1:C5)", 3, 1), "x;y;z");
    assert_eq!(arr("=UNIQUE({1;\"1\";TRUE;1})", 3, 1), "1;1;TRUE");

    assert_eq!(spill(&t, "=FILTER(A1:B5,B1:B5>2)", 3, 2), "Pear,3;Fig,5;kiwi,4");
    assert_eq!(spill(&t, "=FILTER(A1:A5,(C1:C5=\"x\")*(B1:B5<5))", 2, 1), "Pear;kiwi");
    assert_eq!(spill(&t, "=FILTER(A1:A5,B1:B5>9)", 1, 1), "#CALC!");
    assert_eq!(spill(&t, "=FILTER(A1:A5,B1:B5>9,\"none\")", 1, 1), "none");
    assert_eq!(spill(&t, "=FILTER(A1:A5,B1:B4>1)", 1, 1), "#VALUE!");
    assert_eq!(arr("=FILTER({1,2,3;4,5,6},{TRUE,FALSE,TRUE})", 2, 2), "1,3;4,6");
    assert_eq!(arr("=FILTER({1;2},1/{1;0})", 1, 1), "#DIV/0!");
    assert_eq!(arr("=FILTER({1;2},{\"a\";1})", 1, 1), "#VALUE!");
}

#[test]
fn sort_and_sortby() {
    let t = table();
    assert_eq!(spill(&t, "=SORT(B1:B5,1,-1)", 5, 1), "5;4;3;2;1");
    assert_eq!(spill(&t, "=SORT(A1:B5,2)", 5, 2), "apple,1;Apple,2;Pear,3;kiwi,4;Fig,5");
    assert_eq!(spill(&t, "=SORT(A1:A5)", 5, 1), "apple;Apple;Fig;kiwi;Pear");
    assert_eq!(spill(&t, "=SORT(A1:C5,{3,2},{1,-1})", 5, 3), "Fig,5,x;kiwi,4,x;Pear,3,x;apple,1,y;Apple,2,z");
    assert_eq!(spill(&t, "=SORT(B1:C5,{2,1},-1)", 5, 2), "2,z;1,y;5,x;4,x;3,x");
    assert_eq!(arr("=SORT({3,1,2;\"c\",\"a\",\"b\"},1,1,TRUE)", 2, 3), "1,2,3;a,b,c");
    assert_eq!(arr("=SORT({\"b\";2;TRUE;\"A\";1;FALSE})", 6, 1), "1;2;A;b;FALSE;TRUE");
    assert_eq!(arr("=SORT({\"b\";2;TRUE;\"A\";1},1,-1)", 5, 1), "TRUE;b;A;2;1");
    assert_eq!(arr("=SORT({1,2},3)", 1, 1), "#VALUE!");
    assert_eq!(arr("=SORT({1;2},1,0)", 1, 1), "#VALUE!");
    assert_eq!(arr("=SORT({1;2},1,{1,-1})", 1, 1), "#VALUE!");

    assert_eq!(spill(&t, "=SORTBY(A1:A5,B1:B5)", 5, 1), "apple;Apple;Pear;kiwi;Fig");
    assert_eq!(spill(&t, "=SORTBY(A1:A5,C1:C5,1,B1:B5,-1)", 5, 1), "Fig;kiwi;Pear;apple;Apple");
    assert_eq!(spill(&t, "=SORTBY(A1:A5,C1:C5,-1)", 5, 1), "Apple;apple;Pear;Fig;kiwi");
    assert_eq!(arr("=SORTBY({\"a\",\"b\",\"c\"},{3,1,2})", 1, 3), "b,c,a");
    assert_eq!(spill(&t, "=SORTBY(A1:A5,B1:B4)", 1, 1), "#VALUE!");
    assert_eq!(spill(&t, "=SORTBY(A1:A5,B1:B5,2)", 1, 1), "#VALUE!");
}

#[test]
fn shaping() {
    assert_eq!(arr("=TRANSPOSE({1,2,3})", 3, 1), "1;2;3");
    assert_eq!(arr("=TRANSPOSE({1,2;3,4;5,6})", 2, 3), "1,3,5;2,4,6");
    assert_eq!(spill(&[("A1", "1"), ("B2", "4")], "=TRANSPOSE(A1:B2)", 2, 2), "1,0;0,4");
    assert_eq!(arr("=SEQUENCE(2,3,10,5)", 2, 3), "10,15,20;25,30,35");
    assert_eq!(arr("=SEQUENCE(3)", 3, 1), "1;2;3");
    assert_eq!(arr("=SEQUENCE(3,,,-1)", 3, 1), "1;0;-1");
    assert_eq!(arr("=SEQUENCE(1,3,0.5,0.25)", 1, 3), "0.5,0.75,1");
    assert_eq!(one("=SEQUENCE(0)"), "#CALC!");
    assert_eq!(one("=SEQUENCE(-1)"), "#VALUE!");
    assert_eq!(one("=SUM(SEQUENCE(100))"), "5050");
    assert_eq!(arr("=RANDARRAY(2,2,5,5)", 2, 2), "5,5;5,5");
    assert_eq!(one("=LET(r,RANDARRAY(300,1,1,6,TRUE),AND(MIN(r)>=1,MAX(r)<=6,SUM(r-INT(r))=0,MAX(r)>MIN(r)))"), "TRUE");
    assert_eq!(one("=LET(r,RANDARRAY(300),AND(MIN(r)>=0,MAX(r)<1,ROWS(r)=300))"), "TRUE");
    assert_eq!(one("=RANDARRAY(1,1,2,1)"), "#VALUE!");
    assert_eq!(one("=RANDARRAY(1,1,1.5,3,TRUE)"), "#VALUE!");

    assert_eq!(arr("=VSTACK({1,2},{3;4})", 3, 2), "1,2;3,#N/A;4,#N/A");
    assert_eq!(arr("=VSTACK(1,\"a\")", 2, 1), "1;a");
    assert_eq!(arr("=HSTACK({1;2},3)", 2, 2), "1,3;2,#N/A");
    assert_eq!(arr("=HSTACK({1,2},{3,4})", 1, 4), "1,2,3,4");

    assert_eq!(arr("=TOCOL({1,2;3,4})", 4, 1), "1;2;3;4");
    assert_eq!(arr("=TOCOL({1,2;3,4},,TRUE)", 4, 1), "1;3;2;4");
    assert_eq!(arr("=TOROW({1,2;3,4},0,TRUE)", 1, 4), "1,3,2,4");
    assert_eq!(arr("=TOCOL(1/{1,0,2},2)", 2, 1), "1;0.5");
    assert_eq!(spill(&[("A1", "1"), ("A3", "3")], "=TOROW(A1:A3,1)", 1, 2), "1,3");
    assert_eq!(spill(&[("A1", "1"), ("A3", "3")], "=TOROW(A1:A3)", 1, 3), "1,0,3");
    assert_eq!(arr("=TOCOL(1/{0,0},3)", 1, 1), "#CALC!");
    assert_eq!(arr("=TOCOL({1,2},4)", 1, 1), "#VALUE!");

    assert_eq!(arr("=WRAPROWS({1,2,3,4,5},2)", 3, 2), "1,2;3,4;5,#N/A");
    assert_eq!(arr("=WRAPROWS({1,2,3,4,5},2,0)", 3, 2), "1,2;3,4;5,0");
    assert_eq!(arr("=WRAPCOLS({1;2;3;4;5},2)", 2, 3), "1,3,5;2,4,#N/A");
    assert_eq!(arr("=WRAPROWS({1,2,3},5)", 1, 5), "1,2,3,#N/A,#N/A");
    assert_eq!(one("=WRAPROWS({1,2;3,4},2)"), "#VALUE!");
    assert_eq!(one("=WRAPROWS({1,2},0)"), "#NUM!");
}

#[test]
fn take_drop_choose_expand() {
    let m = "{1,2,3;4,5,6;7,8,9}";
    assert_eq!(arr(&format!("=TAKE({m},2)"), 2, 3), "1,2,3;4,5,6");
    assert_eq!(arr(&format!("=TAKE({m},,-1)"), 3, 1), "3;6;9");
    assert_eq!(arr(&format!("=TAKE({m},-1,-2)"), 1, 2), "8,9");
    assert_eq!(arr(&format!("=TAKE({m},5)"), 3, 3), "1,2,3;4,5,6;7,8,9");
    assert_eq!(one(&format!("=TAKE({m},0)")), "#CALC!");
    assert_eq!(arr(&format!("=DROP({m},1)"), 2, 3), "4,5,6;7,8,9");
    assert_eq!(arr(&format!("=DROP({m},,-2)"), 3, 1), "1;4;7");
    assert_eq!(arr(&format!("=DROP({m},-1,1)"), 2, 2), "2,3;5,6");
    assert_eq!(arr(&format!("=DROP({m},0)"), 3, 3), "1,2,3;4,5,6;7,8,9");
    assert_eq!(one(&format!("=DROP({m},3)")), "#CALC!");
    assert_eq!(one(&format!("=DROP({m},,-4)")), "#CALC!");

    assert_eq!(arr(&format!("=CHOOSEROWS({m},1,-1)"), 2, 3), "1,2,3;7,8,9");
    assert_eq!(arr(&format!("=CHOOSEROWS({m},{{2,2}})"), 2, 3), "4,5,6;4,5,6");
    assert_eq!(arr(&format!("=CHOOSECOLS({m},{{2,3}})"), 3, 2), "2,3;5,6;8,9");
    assert_eq!(arr(&format!("=CHOOSECOLS({m},-1)"), 3, 1), "3;6;9");
    assert_eq!(one(&format!("=CHOOSEROWS({m},4)")), "#VALUE!");
    assert_eq!(one(&format!("=CHOOSECOLS({m},0)")), "#VALUE!");

    assert_eq!(arr("=EXPAND({1,2;3,4},3,3,0)", 3, 3), "1,2,0;3,4,0;0,0,0");
    assert_eq!(arr("=EXPAND({1,2},2)", 2, 2), "1,2;#N/A,#N/A");
    assert_eq!(arr("=EXPAND({1,2},,3,\"-\")", 1, 3), "1,2,-");
    assert_eq!(one("=EXPAND({1,2;3,4},1)"), "#VALUE!");

    assert_eq!(arr("=FLATTEN({1,2;3,4},5)", 5, 1), "1;2;3;4;5");
    assert_eq!(one("=ARRAYFORMULA(SUM({1,2}*{3,4}))"), "11");
    assert_eq!(arr("=ARRAYFORMULA({1;2}*2)", 2, 1), "2;4");
}

#[test]
fn matrices() {
    assert_eq!(arr("=MMULT({1,3;7,2},{2,0;0,2})", 2, 2), "2,6;14,4");
    assert_eq!(one("=MMULT({1,2},{3;4})"), "11");
    assert_eq!(arr("=MMULT({1;2},{3,4})", 2, 2), "3,4;6,8");
    assert_eq!(one("=MMULT({1,2},{1,2})"), "#VALUE!");
    assert_eq!(one("=MMULT({1,\"a\"},{1;2})"), "#VALUE!");
    assert_eq!(one("=MDETERM({1,3,8,5;1,3,6,1;1,1,1,0;7,3,10,2})"), "88");
    assert_eq!(one("=MDETERM({3,6;1,1})"), "-3");
    assert_eq!(one("=MDETERM({1,2;2,4})"), "0");
    assert_eq!(one("=MDETERM(5)"), "5");
    assert_eq!(one("=ABS(MDETERM({1,2,3;4,5,6;7,8,9}))<1E-14"), "TRUE");
    assert_eq!(one("=MDETERM({1,2})"), "#VALUE!");
    assert_eq!(arr("=MINVERSE({4,-1;2,0})", 2, 2), "0,0.5;-1,2");
    assert_eq!(arr("=ROUND(MINVERSE({1,2,1;3,4,-1;0,2,0}),9)", 3, 3), "0.25,0.25,-0.75;0,0,0.5;0.75,-0.25,-0.25");
    assert_eq!(arr("=ROUND(MMULT({2,1;7,4},MINVERSE({2,1;7,4})),9)", 2, 2), "1,0;0,1");
    assert_eq!(one("=MINVERSE({1,2;2,4})"), "#NUM!");
    assert_eq!(one("=MINVERSE({1,2,3})"), "#VALUE!");
    assert_eq!(arr("=MUNIT(3)", 3, 3), "1,0,0;0,1,0;0,0,1");
    assert_eq!(one("=MUNIT(1)"), "1");
    assert_eq!(one("=MUNIT(0)"), "#VALUE!");
}

#[test]
fn lambda_helpers() {
    assert_eq!(arr("=MAP({1,2;3,4},LAMBDA(x,x*2))", 2, 2), "2,4;6,8");
    assert_eq!(arr("=MAP({1,2},{10,20},LAMBDA(a,b,a+b))", 1, 2), "11,22");
    assert_eq!(one("=MAP({1,2},LAMBDA(a,b,a+b))"), "#VALUE!");
    assert_eq!(arr("=MAP({1,2},LAMBDA(x,{1,2}))", 1, 2), "#CALC!,#CALC!");
    assert_eq!(one("=REDUCE(0,{1,2,3},LAMBDA(a,b,a+b))"), "6");
    assert_eq!(one("=REDUCE(1,{1,2;3,4},LAMBDA(a,b,a*b))"), "24");
    assert_eq!(one("=REDUCE(,{1,2},LAMBDA(a,b,a+b))"), "3");
    assert_eq!(one("=REDUCE(0,{1,2},LAMBDA(a,a))"), "#VALUE!");
    assert_eq!(arr("=SCAN(0,{1,2,3},LAMBDA(a,b,a+b))", 1, 3), "1,3,6");
    assert_eq!(arr("=SCAN(\"\",{\"a\",\"b\";\"c\",\"d\"},LAMBDA(t,i,t&i))", 2, 2), "a,ab;abc,abcd");
    assert_eq!(arr("=BYROW({1,2;3,4},LAMBDA(r,SUM(r)))", 2, 1), "3;7");
    assert_eq!(arr("=BYCOL({1,2;3,4},LAMBDA(c,SUM(c)))", 1, 2), "4,6");
    assert_eq!(arr("=BYROW({1,2;3,4},LAMBDA(r,r))", 2, 1), "#CALC!;#CALC!");
    assert_eq!(arr("=MAKEARRAY(2,3,LAMBDA(r,c,r*c))", 2, 3), "1,2,3;2,4,6");
    assert_eq!(one("=MAKEARRAY(0,1,LAMBDA(r,c,1))"), "#VALUE!");
    assert_eq!(one("=MAKEARRAY(2,2,5)"), "#VALUE!");
    assert_eq!(one("=LAMBDA(a,b,ISOMITTED(b))(1)"), "TRUE");
    assert_eq!(one("=LAMBDA(a,b,ISOMITTED(b))(1,)"), "TRUE");
    assert_eq!(one("=LAMBDA(a,b,ISOMITTED(b))(1,2)"), "FALSE");
    assert_eq!(one("=LAMBDA(a,b,IF(ISOMITTED(b),a,a+b))(5)"), "5");
    let t = table();
    assert_eq!(spill(&t, "=MAP(B1:B5,LAMBDA(v,IF(v>2,\"big\",\"small\")))", 5, 1), "big;small;big;small;big");
}

#[test]
fn prefixed_names() {
    assert_eq!(arr("=_xlfn.SEQUENCE(2)", 2, 1), "1;2");
    assert_eq!(one("=_xlfn.XLOOKUP(2,{1,2},{\"a\",\"b\"})"), "b");
    assert_eq!(arr("=_xlfn._xlws.SORT({2;1})", 2, 1), "1;2");
}

/// GETPIVOTDATA reads a pivot table's cells as Excel shows them (the layouts of Excel's compact form).
#[test]
fn getpivotdata_reads_the_pivot_tables_cells() {
    // One row field, one data field.
    let rows = [
        ("A3", "Row Labels"), ("B3", "Sum of Sales"),
        ("A4", "East"), ("B4", "100"),
        ("A5", "West"), ("B5", "250"),
        ("A6", "Grand Total"), ("B6", "350"),
    ];
    let with = |f: &str| {
        let mut all = rows.to_vec();
        all.push(("Z1", f));
        shown(&sheet(&all), "Z1")
    };
    assert_eq!(with("=GETPIVOTDATA(\"Sales\",$A$3)"), "350");
    assert_eq!(with("=GETPIVOTDATA(\"Sum of Sales\",B5)"), "350");
    assert_eq!(with("=GETPIVOTDATA(\"Sales\",$A$3,\"Region\",\"West\")"), "250");
    assert_eq!(with("=GETPIVOTDATA(\"sales\",$A$3,\"Region\",\"east\")"), "100");
    assert_eq!(with("=GETPIVOTDATA(\"Sales\",$A$3,\"Region\",\"North\")"), "#REF!");
    assert_eq!(with("=GETPIVOTDATA(\"Units\",$A$3)"), "#REF!");
    assert_eq!(with("=GETPIVOTDATA(\"Sales\",$A$3,\"Region\")"), "#REF!");

    // A row field and a column field.
    let grid = [
        ("A1", "Sum of Sales"), ("B1", "Column Labels"),
        ("A2", "Row Labels"), ("B2", "Q1"), ("C2", "Q2"), ("D2", "Grand Total"),
        ("A3", "East"), ("B3", "10"), ("C3", "20"), ("D3", "30"),
        ("A4", "West"), ("B4", "1"), ("C4", "2"), ("D4", "3"),
        ("A5", "Grand Total"), ("B5", "11"), ("C5", "22"), ("D5", "33"),
    ];
    let at = |f: &str| {
        let mut all = grid.to_vec();
        all.push(("Z1", f));
        shown(&sheet(&all), "Z1")
    };
    assert_eq!(at("=GETPIVOTDATA(\"Sales\",A1)"), "33");
    assert_eq!(at("=GETPIVOTDATA(\"Sales\",A1,\"Region\",\"West\",\"Quarter\",\"Q2\")"), "2");
    assert_eq!(at("=GETPIVOTDATA(\"Sales\",A1,\"Quarter\",\"Q1\")"), "11");
    assert_eq!(at("=GETPIVOTDATA(\"Sales\",A1,\"Region\",\"East\")"), "30");

    // Two data fields side by side.
    let two = [
        ("A1", "Row Labels"), ("B1", "Sum of Sales"), ("C1", "Sum of Units"),
        ("A2", "East"), ("B2", "100"), ("C2", "7"),
        ("A3", "Grand Total"), ("B3", "100"), ("C3", "7"),
    ];
    let both = |f: &str| {
        let mut all = two.to_vec();
        all.push(("Z1", f));
        shown(&sheet(&all), "Z1")
    };
    assert_eq!(both("=GETPIVOTDATA(\"Units\",A1)"), "7");
    assert_eq!(both("=GETPIVOTDATA(\"Sales\",A1,\"Region\",\"East\")"), "100");
}
