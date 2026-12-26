//! Logical, information and database functions (funcs/info.rs). Expected values are Excel's (LibreOffice Calc as an oracle where
//! the two agree).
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

/// Each formula of `cases` put in Z1 of a sheet with `cells`, against its expected text.
fn check(cells: &[(&str, &str)], cases: &[(&str, &str)]) {
    for (f, want) in cases {
        let mut all: Vec<(&str, &str)> = cells.to_vec();
        all.push(("Z1", f));
        assert_eq!(shown(&sheet(&all), "Z1"), *want, "{f}");
    }
}

#[test]
fn and_or_xor() {
    let cells = [("A1", "TRUE"), ("A2", "abc"), ("A4", "1"), ("B1", "FALSE"), ("B2", "TRUE"), ("C1", "text"), ("D1", "=1/0")];
    check(
        &cells,
        &[
            ("=AND(TRUE,1)", "TRUE"),
            ("=AND(TRUE,0)", "FALSE"),
            ("=AND(A1:A4)", "TRUE"),
            ("=OR(A1:A4)", "TRUE"),
            ("=AND(A1:B2)", "FALSE"),
            ("=OR(B1)", "FALSE"),
            ("=AND(C1)", "#VALUE!"),
            ("=AND(A3)", "#VALUE!"),
            ("=OR(C1,A3)", "#VALUE!"),
            ("=AND(C1,TRUE)", "TRUE"),
            ("=AND(\"TRUE\",1)", "TRUE"),
            ("=OR(\"false\",0)", "FALSE"),
            ("=AND(\"abc\")", "#VALUE!"),
            ("=AND(TRUE,)", "FALSE"),
            ("=AND({1,\"x\",TRUE})", "TRUE"),
            ("=OR({0,\"x\"})", "FALSE"),
            ("=AND(A1:A4>0)", "FALSE"),
            ("=AND(A1,D1)", "#DIV/0!"),
            ("=OR(A1:D1)", "#DIV/0!"),
            ("=XOR(TRUE,TRUE,TRUE)", "TRUE"),
            ("=XOR(TRUE,TRUE)", "FALSE"),
            ("=XOR(A1:B2)", "FALSE"),
            ("=XOR(A1:A4,B1)", "FALSE"),
            ("=XOR({1,0,1,1})", "TRUE"),
            ("=XOR(C1)", "#VALUE!"),
            ("=XOR(1>0,2<1)", "TRUE"),
            ("=_xlfn.XOR(TRUE)", "TRUE"),
        ],
    );
}

#[test]
fn ifs_and_switch() {
    let cells = [("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "x"), ("B2", "y"), ("B3", "z")];
    check(
        &cells,
        &[
            ("=IFS(A1>1,\"a\",A2>1,\"b\")", "b"),
            ("=IFS(FALSE,1,TRUE,2)", "2"),
            ("=IFS(FALSE,1)", "#N/A"),
            ("=IFS(1/0,1,TRUE,2)", "#DIV/0!"),
            ("=IFS(FALSE,1/0,TRUE,2)", "2"),
            ("=IFS(\"abc\",1,TRUE,2)", "#VALUE!"),
            ("=IFS(5,\"five\")", "five"),
            ("=IFS(0,\"zero\",TRUE,\"else\")", "else"),
            ("=IFS(TRUE)", "#ERR!"),
            ("=_xlfn.IFS(A3=3,\"three\")", "three"),
            ("=SWITCH(2,1,\"a\",2,\"b\")", "b"),
            ("=SWITCH(3,1,\"a\",2,\"b\")", "#N/A"),
            ("=SWITCH(3,1,\"a\",2,\"b\",\"other\")", "other"),
            ("=SWITCH(\"B\",\"a\",1,\"b\",2)", "2"),
            ("=SWITCH(1,\"1\",\"text\",\"none\")", "none"),
            ("=SWITCH(1/0,1,\"a\",\"d\")", "#DIV/0!"),
            ("=SWITCH(TRUE,1,\"one\",TRUE,\"yes\")", "yes"),
            ("=SWITCH(A9,0,\"empty\")", "empty"),
            ("=SWITCH(1,2)", "#ERR!"),
            ("=_xlfn.SWITCH(WEEKDAY(1),7,\"Sat\",1,\"Sun\")", "Sun"),
        ],
    );
    // An array condition spills one value for each element.
    let s = sheet(&[
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("B1", "x"),
        ("B2", "y"),
        ("B3", "z"),
        ("C1", "=IFS(A1:A3>1,\"y\",TRUE,\"n\")"),
        ("D1", "=IFS(A1:A3=2,B1:B3,A1:A3=3,\"three\")"),
        ("E1", "=SWITCH(A1:A3,1,\"one\",3,\"three\",\"other\")"),
        ("F5", "=SWITCH(2,{1,2,3},\"hit\",\"miss\")"),
        ("G1", "=IFS(TRUE,A1:A3)"),
    ]);
    assert_eq!([shown(&s, "C1"), shown(&s, "C2"), shown(&s, "C3")], ["n", "y", "y"]);
    assert_eq!([shown(&s, "D1"), shown(&s, "D2"), shown(&s, "D3")], ["#N/A", "y", "three"]);
    assert_eq!([shown(&s, "E1"), shown(&s, "E2"), shown(&s, "E3")], ["one", "other", "three"]);
    assert_eq!([shown(&s, "F5"), shown(&s, "G5"), shown(&s, "H5")], ["miss", "hit", "miss"]);
    assert_eq!([shown(&s, "G1"), shown(&s, "G2"), shown(&s, "G3")], ["1", "2", "3"]);
}

#[test]
fn is_functions() {
    let cells = [("A1", "4"), ("A2", "abc"), ("A3", "=1/0"), ("A4", "=NA()"), ("A5", "TRUE")];
    check(
        &cells,
        &[
            ("=ISERR(A3)", "TRUE"),
            ("=ISERR(A4)", "FALSE"),
            ("=ISERR(A1)", "FALSE"),
            ("=ISERR(#REF!)", "TRUE"),
            ("=ISEVEN(A1)", "TRUE"),
            ("=ISEVEN(-3)", "FALSE"),
            ("=ISEVEN(2.9)", "TRUE"),
            ("=ISEVEN(-2.5)", "TRUE"),
            ("=ISEVEN(A9)", "TRUE"),
            ("=ISEVEN(0)", "TRUE"),
            ("=ISEVEN(\"6\")", "TRUE"),
            ("=ISEVEN(A2)", "#VALUE!"),
            ("=ISEVEN(TRUE)", "#VALUE!"),
            ("=ISEVEN(A3)", "#DIV/0!"),
            ("=ISODD(-3.7)", "TRUE"),
            ("=ISODD(5)", "TRUE"),
            ("=ISODD(4)", "FALSE"),
            ("=ISODD(A9)", "FALSE"),
            ("=ISODD(A5)", "#VALUE!"),
            ("=ISNONTEXT(A1)", "TRUE"),
            ("=ISNONTEXT(A2)", "FALSE"),
            ("=ISNONTEXT(A9)", "TRUE"),
            ("=ISNONTEXT(A3)", "TRUE"),
            ("=ISNONTEXT(\"\")", "FALSE"),
            ("=ISREF(A1)", "TRUE"),
            ("=ISREF(A1:B3)", "TRUE"),
            ("=ISREF(A9)", "TRUE"),
            ("=ISREF(A3)", "TRUE"),
            ("=ISREF(5)", "FALSE"),
            ("=ISREF(\"A1\")", "FALSE"),
            ("=ISREF(A1+1)", "FALSE"),
            ("=ISREF(#REF!)", "FALSE"),
            ("=ISREF(Nope!A1)", "FALSE"),
            ("=ISREF(A1)+ISREF(A1:A2)", "2"),
            ("=SUM(--ISODD(A1:A2))", "#VALUE!"),
            ("=SUM(--ISEVEN({1,2,4}))", "2"),
            ("=SUM(--ISNONTEXT(A1:A5))", "4"),
            ("=SUM(--ISERR(A1:A5))", "1"),
        ],
    );
}

#[test]
fn error_type_na_type() {
    let cells = [("A1", "=1/0"), ("A2", "x"), ("B1", "1"), ("B2", "2")];
    check(
        &cells,
        &[
            ("=ERROR.TYPE(#NULL!)", "1"),
            ("=ERROR.TYPE(A1)", "2"),
            ("=ERROR.TYPE(#VALUE!)", "3"),
            ("=ERROR.TYPE(#REF!)", "4"),
            ("=ERROR.TYPE(#NAME?)", "5"),
            ("=ERROR.TYPE(SQRT(-1))", "6"),
            ("=ERROR.TYPE(NA())", "7"),
            ("=ERROR.TYPE(#SPILL!)", "9"),
            ("=ERROR.TYPE(#CALC!)", "14"),
            ("=ERROR.TYPE(A2)", "#N/A"),
            ("=ERROR.TYPE(5)", "#N/A"),
            ("=ERROR.TYPE(A9)", "#N/A"),
            ("=SUM(IFERROR(ERROR.TYPE({1,\"a\"}),10))", "20"),
            ("=NA()", "#N/A"),
            ("=ISNA(NA())", "TRUE"),
            ("=TYPE(5)", "1"),
            ("=TYPE(A9)", "1"),
            ("=TYPE(A2)", "2"),
            ("=TYPE(\"\")", "2"),
            ("=TYPE(TRUE)", "4"),
            ("=TYPE(A1)", "16"),
            ("=TYPE(NA())", "16"),
            ("=TYPE({1,2})", "64"),
            ("=TYPE(B1:B2)", "64"),
            ("=TYPE(B1)", "1"),
            ("=TYPE(B1:B2*2)", "64"),
        ],
    );
}

#[test]
fn sheet_and_sheets() {
    let mut b = Book::new(false);
    b.reset(&["First".to_string(), "Second".to_string(), "My Data".to_string()]);
    b.set_cells(
        1,
        [
            (0, 0, "=SHEET()".to_string()),
            (0, 1, "=SHEET(First!B3)".to_string()),
            (0, 2, "=SHEET('My Data'!A1:C4)".to_string()),
            (0, 3, "=SHEET(\"my data\")".to_string()),
            (0, 4, "=SHEET(\"Nope\")".to_string()),
            (0, 5, "=SHEET(A5)".to_string()),
            (0, 6, "=SHEETS()".to_string()),
            (0, 7, "=SHEETS(First!A1:B2)".to_string()),
            (0, 8, "=SHEETS(\"First\")".to_string()),
            (0, 9, "=SHEETS(5)".to_string()),
            (0, 10, "=SHEET(Nope!A1)".to_string()),
            (0, 11, "=INFO(\"numfile\")".to_string()),
            (0, 12, "=SHEET(5)".to_string()),
            (0, 13, "=_xlfn.SHEET()".to_string()),
        ],
    );
    let got: Vec<String> = (0..14).map(|c| b.value(1, 0, c).display()).collect();
    assert_eq!(got, ["2", "1", "3", "3", "#N/A", "2", "3", "1", "1", "#REF!", "#REF!", "3", "#N/A", "2"]);
    // A sheet on its own is sheet 1 of 1.
    assert_eq!(one("=SHEET()"), "1");
    assert_eq!(one("=SHEETS()"), "1");
    assert_eq!(one("=SHEET(A1)"), "1");
    assert_eq!(one("=SHEET(\"x\")"), "#N/A");
}

#[test]
fn cell_info() {
    let mut s = sheet(&[("A1", "5"), ("B2", "hello"), ("C3", "=1/0"), ("D4", "TRUE")]);
    s.set_col_width(1, Some(15.7));
    let get = |s: &Sheet, f: &str| {
        let mut t = s.clone();
        t.set(20, 20, f);
        t.display(20, 20)
    };
    let cases = [
        ("=CELL(\"address\",B2)", "$B$2"),
        ("=CELL(\"address\",C3:E9)", "$C$3"),
        ("=CELL(\"Address\",AA100)", "$AA$100"),
        ("=CELL(\"col\",C3)", "3"),
        ("=CELL(\"width\",A:A )", "8"),
        ("=CELL(\"width\",Z:Z)", "8"),
        ("=CELL(\"row\",C3:D9)", "3"),
        ("=CELL(\"row\")", "21"),
        ("=CELL(\"col\")", "21"),
        ("=CELL(\"address\")", "$U$21"),
        ("=CELL(\"contents\",A1)", "5"),
        ("=CELL(\"contents\",B2)", "hello"),
        ("=CELL(\"contents\",C3)", "#DIV/0!"),
        ("=CELL(\"contents\",A9)", "0"),
        ("=CELL(\"contents\",A1:B2)", "5"),
        ("=CELL(\"type\",A1)", "v"),
        ("=CELL(\"type\",B2)", "l"),
        ("=CELL(\"type\",A9)", "b"),
        ("=CELL(\"type\",D4)", "v"),
        ("=CELL(\"type\",C3)", "v"),
        ("=CELL(\"width\",B2)", "15"),
        ("=CELL(\"width\",A1)", "8"),
        ("=CELL(\"filename\",A1)", ""),
        ("=CELL(\"format\",A1)", "G"),
        ("=CELL(\"prefix\",B2)", ""),
        ("=CELL(\"protect\",A1)", "1"),
        ("=CELL(\"parentheses\",A1)", "0"),
        ("=CELL(\"color\",A1)", "0"),
        ("=CELL(\"nonsense\",A1)", "#VALUE!"),
        ("=CELL(\"row\",5)", "#VALUE!"),
        ("=CELL(\"row\",Nope!A1)", "#REF!"),
        ("=CELL(1/0,A1)", "#DIV/0!"),
    ];
    for (f, want) in cases {
        assert_eq!(get(&s, f), want, "{f}");
    }
    // Another sheet of the workbook: its name is part of the address.
    let mut b = Book::new(false);
    b.reset(&["Main".to_string(), "Other Sheet".to_string()]);
    b.set_cells(1, [(1, 1, "x".to_string())]);
    b.set_cells(
        0,
        [
            (0, 0, "=CELL(\"address\",'Other Sheet'!B2)".to_string()),
            (0, 1, "=CELL(\"contents\",'Other Sheet'!B2)".to_string()),
            (0, 2, "=CELL(\"address\",Main!C1)".to_string()),
        ],
    );
    assert_eq!(b.value(0, 0, 0).display(), "'Other Sheet'!$B$2");
    assert_eq!(b.value(0, 0, 1).display(), "x");
    assert_eq!(b.value(0, 0, 2).display(), "$C$1");
}

#[test]
fn info() {
    assert_eq!(one("=INFO(\"recalc\")"), "Automatic");
    assert_eq!(one("=INFO(\"SYSTEM\")"), "pcdos");
    assert_eq!(one("=INFO(\"osversion\")"), "Windows (64-bit) NT 10.00");
    assert_eq!(one("=INFO(\"release\")"), "16.0");
    assert_eq!(one("=INFO(\"directory\")"), "");
    assert_eq!(one("=INFO(\"origin\")"), "$A:$A$1");
    assert_eq!(one("=INFO(\"numfile\")"), "1");
    assert_eq!(one("=INFO(\"memavail\")"), "#N/A");
    assert_eq!(one("=INFO(\"what\")"), "#VALUE!");
    assert_eq!(one("=INFO(NA())"), "#N/A");
}

#[test]
fn isbetween() {
    let cells = [("A1", "5"), ("A2", "10"), ("A3", "15")];
    check(
        &cells,
        &[
            ("=ISBETWEEN(5,1,10)", "TRUE"),
            ("=ISBETWEEN(1,1,10)", "TRUE"),
            ("=ISBETWEEN(10,1,10)", "TRUE"),
            ("=ISBETWEEN(1,1,10,FALSE)", "FALSE"),
            ("=ISBETWEEN(10,1,10,TRUE,FALSE)", "FALSE"),
            ("=ISBETWEEN(9.99,1,10,FALSE,FALSE)", "TRUE"),
            ("=ISBETWEEN(11,1,10)", "FALSE"),
            ("=ISBETWEEN(0,1,10)", "FALSE"),
            ("=ISBETWEEN(5,10,1)", "FALSE"),
            ("=ISBETWEEN(\"5\",1,10)", "TRUE"),
            ("=ISBETWEEN(\"x\",1,10)", "#VALUE!"),
            ("=ISBETWEEN(1/0,1,10)", "#DIV/0!"),
            ("=ISBETWEEN(A9,0,1)", "TRUE"),
            ("=ISBETWEEN(5,1)", "#ERR!"),
            ("=SUM(--ISBETWEEN(A1:A3,6,15))", "2"),
            ("=SUM(--ISBETWEEN(A1:A3,6,15,TRUE,FALSE))", "1"),
        ],
    );
}

/// Microsoft's example for the database functions: criteria in A1:F3, the database in A5:E11.
#[rustfmt::skip]
const TREES: &[(&str, &str)] = &[
    ("A1", "Tree"), ("B1", "Height"), ("C1", "Age"), ("D1", "Yield"), ("E1", "Profit"), ("F1", "Height"),
    ("A2", "=\"=Apple\""), ("B2", ">10"), ("F2", "<16"),
    ("A3", "=\"=Pear\""),
    ("A5", "Tree"), ("B5", "Height"), ("C5", "Age"), ("D5", "Yield"), ("E5", "Profit"),
    ("A6", "Apple"), ("B6", "18"), ("C6", "20"), ("D6", "14"), ("E6", "105"),
    ("A7", "Pear"), ("B7", "12"), ("C7", "12"), ("D7", "10"), ("E7", "96"),
    ("A8", "Cherry"), ("B8", "13"), ("C8", "14"), ("D8", "9"), ("E8", "105"),
    ("A9", "Apple"), ("B9", "14"), ("C9", "15"), ("D9", "10"), ("E9", "75"),
    ("A10", "Pear"), ("B10", "9"), ("C10", "8"), ("D10", "8"), ("E10", "76.8"),
    ("A11", "Apple"), ("B11", "8"), ("C11", "9"), ("D11", "6"), ("E11", "45"),
];

#[test]
fn database_functions() {
    check(
        TREES,
        &[
            ("=DCOUNT(A5:E11,\"Age\",A1:F2)", "1"),
            ("=DCOUNTA(A5:E11,\"Profit\",A1:F2)", "1"),
            ("=DMAX(A5:E11,\"Profit\",A1:A3)", "105"),
            ("=DMIN(A5:E11,\"Profit\",A1:B2)", "75"),
            ("=DSUM(A5:E11,\"Profit\",A1:A2)", "225"),
            ("=DSUM(A5:E11,\"Profit\",A1:F2)", "75"),
            ("=DPRODUCT(A5:E11,\"Yield\",A1:F2)", "10"),
            ("=DPRODUCT(A5:E11,\"Yield\",A1:A3)", "67200"),
            ("=DAVERAGE(A5:E11,\"Yield\",A1:B2)", "12"),
            ("=DAVERAGE(A5:E11,3,A5:E11)", "13"),
            ("=DAVERAGE(A5:E11,\"Profit\",A1:B3)", "88.2"),
            ("=DGET(A5:E11,\"Yield\",A1:A3)", "#NUM!"),
            ("=DGET(A5:E11,\"Yield\",A1:F2)", "10"),
            ("=ABS(DSTDEV(A5:E11,\"Yield\",A1:A3)-2.96647939483827)<1E-13", "TRUE"),
            ("=ABS(DSTDEVP(A5:E11,\"Yield\",A1:A3)-2.65329983228432)<1E-13", "TRUE"),
            ("=DVAR(A5:E11,\"Yield\",A1:A3)", "8.8"),
            ("=DVARP(A5:E11,\"Yield\",A1:A3)", "7.04"),
            ("=DCOUNT(A5:E11,,A1:A3)", "5"),
            ("=DCOUNTA(A5:E11,,A1:A2)", "3"),
            ("=DCOUNTA(A5:E11,\"Tree\",A1:A3)", "5"),
            ("=DCOUNT(A5:E11,\"Tree\",A1:A3)", "0"),
            ("=DSUM(A5:E11,2,A5:A6)", "40"),
            ("=DSUM(A5:E11,\"profit\",A1:A2)", "225"),
            ("=DSUM(A5:E11,5.9,A1:A2)", "225"),
            // No criteria row matches every record; an empty criteria row too.
            ("=DSUM(A5:E11,\"Yield\",A1:A1)", "57"),
            ("=DSUM(A5:E11,\"Yield\",C1:C2)", "57"),
            // Errors.
            ("=DSUM(A5:E11,\"Nope\",A1:A2)", "#VALUE!"),
            ("=DSUM(A5:E11,0,A1:A2)", "#VALUE!"),
            ("=DSUM(A5:E11,6,A1:A2)", "#VALUE!"),
            ("=DSUM(A5:E11,,A1:A2)", "#VALUE!"),
            ("=DSUM(A5:E11,1/0,A1:A2)", "#DIV/0!"),
            ("=DSUM(A5:E11,\"Yield\")", "#ERR!"),
            ("=DSTDEV(A5:E11,\"Yield\",A1:F2)", "#DIV/0!"),
            ("=DVARP(A5:E11,\"Yield\",A1:F2)", "0"),
        ],
    );
}

#[test]
fn database_criteria() {
    // Text with no operator finds text that starts with it, as in Excel; "=x" is the exact text; wildcards work.
    let mut cells: Vec<(&str, &str)> = TREES.to_vec();
    cells.extend([
        ("H1", "Tree"),
        ("H2", "App"),
        ("I1", "Tree"),
        ("I2", "=\"=App\""),
        ("J1", "Tree"),
        ("J2", "*e*"),
        ("K1", "Tree"),
        ("K2", "<>Apple"),
        ("L1", "Profit"),
        ("L2", "105"),
        ("M1", "Profit"),
        ("M2", ">=96"),
        ("M3", "<50"),
        ("N1", "Height"),
        ("N2", ">=9"),
        ("O1", "Height"),
        ("O2", "<=13"),
        ("P1", "Nope"),
        ("P2", "x"),
        ("Q1", "TREE"),
        ("Q2", "=\"=c?erry\""),
        ("R1", "Tree"),
        ("R2", "pear"),
    ]);
    check(
        &cells,
        &[
            ("=DSUM(A5:E11,\"Yield\",H1:H2)", "30"),
            ("=DCOUNT(A5:E11,\"Yield\",I1:I2)", "0"),
            ("=DSUM(A5:E11,\"Yield\",J1:J2)", "57"),
            ("=DSUM(A5:E11,\"Yield\",K1:K2)", "27"),
            ("=DCOUNT(A5:E11,\"Age\",L1:L2)", "2"),
            ("=DSUM(A5:E11,\"Yield\",M1:M3)", "39"),
            ("=DSUM(A5:E11,\"Yield\",N1:O2)", "27"),
            ("=DCOUNT(A5:E11,\"Age\",P1:P2)", "0"),
            ("=DGET(A5:E11,\"Profit\",Q1:Q2)", "105"),
            ("=DGET(A5:E11,\"Profit\",P1:P2)", "#VALUE!"),
            ("=DSUM(A5:E11,\"Yield\",R1:R2)", "18"),
            ("=DMAX(A5:E11,\"Yield\",P1:P2)", "0"),
            ("=DMIN(A5:E11,\"Yield\",P1:P2)", "0"),
            ("=DSUM(A5:E11,\"Yield\",P1:P2)", "0"),
            ("=DPRODUCT(A5:E11,\"Yield\",P1:P2)", "0"),
            ("=DAVERAGE(A5:E11,\"Yield\",P1:P2)", "#DIV/0!"),
            ("=DVAR(A5:E11,\"Yield\",P1:P2)", "#DIV/0!"),
        ],
    );
    // Blank and non-blank cells, booleans, an error in the field column.
    let cells = [
        ("A1", "Name"),
        ("B1", "Score"),
        ("C1", "Done"),
        ("A2", "a"),
        ("B2", "1"),
        ("C2", "TRUE"),
        ("A3", "b"),
        ("B3", "x"),
        ("C3", "FALSE"),
        ("A4", "c"),
        ("C4", "TRUE"),
        ("A5", "d"),
        ("B5", "=1/0"),
        ("C5", "FALSE"),
        ("E1", "Score"),
        ("E2", "=\"=\""),
        ("F1", "Score"),
        ("F2", "<>"),
        ("G1", "Done"),
        ("G2", "TRUE"),
        ("H1", "Name"),
        ("H2", "<>d"),
    ];
    check(
        &cells,
        &[
            ("=DCOUNTA(A1:C5,\"Name\",E1:E2)", "1"),
            ("=DGET(A1:C5,\"Name\",E1:E2)", "c"),
            ("=DCOUNTA(A1:C5,\"Score\",F1:F2)", "3"),
            ("=DCOUNTA(A1:C5,\"Name\",G1:G2)", "2"),
            ("=DCOUNT(A1:C5,\"Score\",G1:G2)", "1"),
            ("=DSUM(A1:C5,2,H1:H2)", "1"),
            ("=DSUM(A1:C5,2,G1:G2)", "1"),
            ("=DSUM(A1:C5,2,A1:A1)", "#DIV/0!"),
            ("=DGET(A1:C5,\"Score\",E1:E2)", "0"),
        ],
    );
}
