//! The newest Excel functions (GROUPBY, PIVOTBY, TRIMRANGE, PERCENTOF, FORECAST.ETS, EUROCONVERT, ENCODEURL,
//! FILTERXML) and the offline Google Sheets / LibreOffice functions (QUERY, SORTN, REGEXMATCH, REGEX, SPARKLINE,
//! TO_*, operators, EASTERSUNDAY...) in rust/core/src/funcs/extra.rs. Expected values follow Microsoft / Google /
//! LibreOffice documentation examples where they exist.
use documents_core::{parse_ref, Sheet};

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

fn block(s: &Sheet, from: &str, rows: u32, cols: u32) -> String {
    let (r0, c0) = parse_ref(from).unwrap();
    (0..rows).map(|r| (0..cols).map(|c| s.display(r0 + r, c0 + c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")
}

fn spill(cells: &[(&str, &str)], f: &str, rows: u32, cols: u32) -> String {
    let mut all = cells.to_vec();
    all.push(("Z1", f));
    let s = sheet(&all);
    let (r0, c0) = parse_ref("Z1").unwrap();
    assert_eq!(s.display(r0 + rows, c0), "", "{f}: more rows than {rows}");
    assert_eq!(s.display(r0, c0 + cols), "", "{f}: more columns than {cols}");
    block(&s, "Z1", rows, cols)
}

fn arr(f: &str, rows: u32, cols: u32) -> String {
    spill(&[], f, rows, cols)
}

/// Region / product / sales table with headers, A1:C7.
fn sales() -> Vec<(&'static str, &'static str)> {
    vec![
        ("A1", "Region"), ("B1", "Product"), ("C1", "Sales"),
        ("A2", "East"), ("B2", "Apple"), ("C2", "10"),
        ("A3", "West"), ("B3", "Apple"), ("C3", "20"),
        ("A4", "East"), ("B4", "Pear"), ("C4", "5"),
        ("A5", "West"), ("B5", "Pear"), ("C5", "7"),
        ("A6", "East"), ("B6", "Apple"), ("C6", "3"),
        ("A7", "West"), ("B7", "Apple"), ("C7", "1"),
    ]
}

#[test]
fn groupby_eta_and_lambda() {
    // Eta-reduced SUM, headers shown, grand total at the bottom (the defaults).
    assert_eq!(
        spill(&sales(), "=GROUPBY(A1:A7,C1:C7,SUM,3)", 4, 2),
        "Region,Sales;East,18;West,28;Total,46"
    );
    // No headers, no totals, descending.
    assert_eq!(spill(&sales(), "=GROUPBY(A2:A7,C2:C7,SUM,0,0,-1)", 2, 2), "West,28;East,18");
    // A LAMBDA aggregator and a filter array.
    assert_eq!(
        spill(&sales(), "=GROUPBY(A2:A7,C2:C7,LAMBDA(x,AVERAGE(x)),0,0,1,B2:B7=\"Apple\")", 2, 2),
        "East,6.5;West,10.5"
    );
    // Several values columns and several functions.
    assert_eq!(
        spill(&sales(), "=GROUPBY(A2:A7,HSTACK(C2:C7,C2:C7),HSTACK(SUM,COUNT),0,0)", 2, 3),
        "East,18,3;West,28,3"
    );
    // PERCENTOF as the aggregator: each group as a share of the whole.
    assert_eq!(spill(&sales(), "=GROUPBY(A2:A7,C2:C7,PERCENTOF,0,0)", 2, 2), "East,0.3913043478;West,0.6086956522");
    assert_eq!(one("=PERCENTOF({1;2},{1;2;3})"), "0.5");
    assert_eq!(one("=PERCENTOF(1,0)"), "#DIV/0!");
}

#[test]
fn pivotby_table() {
    assert_eq!(
        spill(&sales(), "=PIVOTBY(A2:A7,B2:B7,C2:C7,SUM,0)", 4, 4),
        ",Apple,Pear,Total;East,13,5,18;West,21,7,28;Total,34,12,46"
    );
    // No totals.
    assert_eq!(spill(&sales(), "=PIVOTBY(A2:A7,B2:B7,C2:C7,COUNT,0,0,1,0)", 3, 3), ",Apple,Pear;East,2,1;West,2,1");
}

#[test]
fn trimrange_edges() {
    assert_eq!(arr("=TRIMRANGE({\"\";1;2;\"\"})", 2, 1), "1;2");
    assert_eq!(arr("=TRIMRANGE({\"\",1;\"\",2},3,1)", 2, 1), "1;2");
    assert_eq!(arr("=TRIMRANGE({1,\"\";2,\"\"},0,2)", 2, 1), "1;2");
    assert_eq!(one("=TRIMRANGE({\"\";\"\"})"), "#CALC!");
}

#[test]
fn forecast_ets_family() {
    // A steady series forecasts its continuation; seasonality of a repeating pattern is its period.
    let cells = [
        ("A1", "10"), ("A2", "12"), ("A3", "14"), ("A4", "16"), ("A5", "18"), ("A6", "20"),
        ("B1", "1"), ("B2", "2"), ("B3", "3"), ("B4", "4"), ("B5", "5"), ("B6", "6"),
    ];
    let f: f64 = spill(&cells, "=FORECAST.ETS(7,A1:A6,B1:B6,0)", 1, 1).parse().unwrap();
    assert!((f - 22.0).abs() < 1.5, "forecast {f}");
    let ci: f64 = spill(&cells, "=FORECAST.ETS.CONFINT(7,A1:A6,B1:B6)", 1, 1).parse().unwrap();
    assert!(ci >= 0.0, "confint {ci}");
    let seasonal = [
        ("A1", "10"), ("A2", "20"), ("A3", "10"), ("A4", "20"), ("A5", "10"), ("A6", "20"), ("A7", "10"), ("A8", "20"),
        ("B1", "1"), ("B2", "2"), ("B3", "3"), ("B4", "4"), ("B5", "5"), ("B6", "6"), ("B7", "7"), ("B8", "8"),
    ];
    assert_eq!(spill(&seasonal, "=FORECAST.ETS.SEASONALITY(A1:A8,B1:B8)", 1, 1), "2");
    let alpha: f64 = spill(&cells, "=FORECAST.ETS.STAT(A1:A6,B1:B6,1,0)", 1, 1).parse().unwrap();
    assert!((0.0..=1.0).contains(&alpha), "alpha {alpha}");
    assert_eq!(spill(&cells, "=FORECAST.ETS.STAT(A1:A6,B1:B6,8,0)", 1, 1), "1");
    assert_eq!(spill(&cells, "=FORECAST.ETS.STAT(A1:A6,B1:B6,9,0)", 1, 1), "#VALUE!");
}

#[test]
fn euroconvert_encodeurl_filterxml() {
    // Microsoft's examples: 1.20 DEM in EUR is 0.61; 1 EUR in DEM is 1.96 (rounded), 1.95583 at full precision.
    assert_eq!(one("=EUROCONVERT(1.2,\"DEM\",\"EUR\")"), "0.61");
    assert_eq!(one("=EUROCONVERT(1,\"EUR\",\"DEM\")"), "1.96");
    assert_eq!(one("=EUROCONVERT(1,\"EUR\",\"DEM\",TRUE)"), "1.95583");
    assert_eq!(one("=EUROCONVERT(1,\"XXX\",\"EUR\")"), "#VALUE!");
    assert_eq!(one("=ENCODEURL(\"https://example.com/a b?x=1&y=2\")"), "https%3A%2F%2Fexample.com%2Fa%20b%3Fx%3D1%26y%3D2");
    let xml = "<root><item id=\"1\">10</item><item id=\"2\">20</item><name>fig</name></root>";
    assert_eq!(arr(&format!("=FILTERXML(\"{}\",\"//item\")", xml.replace('"', "\"\"")), 2, 1), "10;20");
    assert_eq!(one(&format!("=FILTERXML(\"{}\",\"//item[@id='2']\")", xml.replace('"', "\"\""))), "20");
    assert_eq!(one(&format!("=FILTERXML(\"{}\",\"/root/name\")", xml.replace('"', "\"\""))), "fig");
    assert_eq!(arr(&format!("=FILTERXML(\"{}\",\"//item/@id\")", xml.replace('"', "\"\"")), 2, 1), "1;2");
    assert_eq!(one("=FILTERXML(\"<a/>\",\"//b\")"), "#N/A");
    assert_eq!(one("=FORMATNUMBER(1234.5,\"#,##0.00\")"), "1,234.50");
}

#[test]
fn regexmatch_and_regex() {
    assert_eq!(one("=REGEXMATCH(\"abc123\",\"[0-9]+\")"), "TRUE");
    assert_eq!(one("=REGEXMATCH(\"abc\",\"[0-9]\")"), "FALSE");
    assert_eq!(one("=REGEX(\"Order 42 of 7\",\"[0-9]+\")"), "42");
    assert_eq!(one("=REGEX(\"Order 42 of 7\",\"[0-9]+\",\"#\",\"g\")"), "Order # of #");
    assert_eq!(one("=REGEX(\"aaa\",\"a\",\"b\",2)"), "aba");
    assert_eq!(one("=REGEX(\"ABC\",\"abc\",,\"i\")"), "ABC");
    assert_eq!(one("=REGEX(\"abc\",\"[0-9]\")"), "#N/A");
}

#[test]
fn query_select_where_group_order() {
    assert_eq!(
        spill(&sales(), "=QUERY(A1:C7,\"select A, C where C > 6 order by C desc\",1)", 4, 2),
        "Region,Sales;West,20;East,10;West,7"
    );
}

#[test]
fn query_group_and_limit() {
    assert_eq!(
        spill(&sales(), "=QUERY(A2:C7,\"select A, sum(C) group by A order by sum(C) desc\")", 2, 2),
        "West,28;East,18"
    );
    assert_eq!(
        spill(&sales(), "=QUERY(A2:C7,\"select B where A = 'East' limit 2\")", 2, 1),
        "Apple;Pear"
    );
    assert_eq!(
        spill(&sales(), "=QUERY(A2:C7,\"select A, count(C) group by A\")", 2, 2),
        "East,3;West,3"
    );
}

#[test]
fn sortn_and_array_constrain() {
    assert_eq!(arr("=SORTN({3;1;2},2)", 2, 1), "1;2");
    assert_eq!(arr("=SORTN({\"b\",2;\"a\",1;\"c\",3},2,0,1,TRUE)", 2, 2), "a,1;b,2");
    assert_eq!(arr("=SORTN({1;1;2},1,1)", 2, 1), "1;1");
    assert_eq!(arr("=ARRAY_CONSTRAIN({1,2,3;4,5,6},1,2)", 1, 2), "1,2");
    assert_eq!(
        spill(&sales(), "=COUNTUNIQUEIFS(B2:B7,A2:A7,\"East\")", 1, 1),
        "2"
    );
}

#[test]
fn google_operators_and_conversions() {
    assert_eq!(one("=ADD(2,3)"), "5");
    assert_eq!(one("=MINUS(2,3)"), "-1");
    assert_eq!(one("=MULTIPLY(2,3)"), "6");
    assert_eq!(one("=DIVIDE(1,4)"), "0.25");
    assert_eq!(one("=DIVIDE(1,0)"), "#DIV/0!");
    assert_eq!(one("=POW(2,10)"), "1024");
    assert_eq!(one("=EQ(1,1)"), "TRUE");
    assert_eq!(one("=NE(1,1)"), "FALSE");
    assert_eq!(one("=GT(2,1)"), "TRUE");
    assert_eq!(one("=GTE(1,1)"), "TRUE");
    assert_eq!(one("=LT(2,1)"), "FALSE");
    assert_eq!(one("=LTE(1,1)"), "TRUE");
    assert_eq!(one("=UMINUS(5)"), "-5");
    assert_eq!(one("=UPLUS(5)"), "5");
    assert_eq!(one("=UNARY_PERCENT(50)"), "0.5");
    assert_eq!(one("=TO_DOLLARS(1234.5)"), "$1,234.50");
    assert_eq!(one("=TO_PERCENT(0.1234)"), "12.34%");
    assert_eq!(one("=TO_PURE_NUMBER(\"42\")"), "42");
    assert_eq!(one("=TO_TEXT(42)"), "42");
    assert_eq!(one("=TO_DATE(DATE(2024,1,2))"), "45293");
    assert_eq!(one("=RAWSUBTRACT(10,1,2)"), "7");
}

#[test]
fn libreoffice_dates_and_misc() {
    // Easter Sunday 2024 was 31 March; 2025 is 20 April.
    assert_eq!(one("=TEXT(EASTERSUNDAY(2024),\"yyyy-mm-dd\")"), "2024-03-31");
    assert_eq!(one("=TEXT(EASTERSUNDAY(2025),\"yyyy-mm-dd\")"), "2025-04-20");
    assert_eq!(one("=DAYSINMONTH(DATE(2024,2,1))"), "29");
    assert_eq!(one("=DAYSINYEAR(DATE(2024,1,1))"), "366");
    assert_eq!(one("=ISLEAPYEAR(DATE(2023,1,1))"), "FALSE");
    assert_eq!(one("=MONTHS(DATE(2024,1,15),DATE(2024,4,14))"), "2");
    assert_eq!(one("=MONTHS(DATE(2024,1,15),DATE(2024,4,15))"), "3");
    assert_eq!(one("=WEEKS(DATE(2024,1,1),DATE(2024,1,22))"), "3");
    assert_eq!(one("=YEARS(DATE(2020,6,1),DATE(2024,5,31))"), "3");
    let s = sheet(&[("A1", "=1+2"), ("B1", "=FORMULA(A1)")]);
    assert_eq!(shown(&s, "B1"), "=1+2");
    assert_eq!(one("=SPARKLINE({1;2;3;4})"), "▁▃▆█");
    assert_eq!(one("=SPARKLINE({1;-1;0},{\"charttype\",\"winloss\"})"), "▄▁▃");
    assert_eq!(one("=DETECTLANGUAGE(\"नमस्ते दुनिया\")"), "hi");
    assert_eq!(one("=DETECTLANGUAGE(\"hello world\")"), "en");
}

#[test]
fn catalog_includes_new_functions() {
    let all = documents_core::formula_help::functions();
    for name in [
        "GROUPBY", "PIVOTBY", "TRIMRANGE", "PERCENTOF", "FORECAST.ETS", "FORECAST.ETS.CONFINT",
        "FORECAST.ETS.SEASONALITY", "FORECAST.ETS.STAT", "EUROCONVERT", "ENCODEURL", "FILTERXML", "QUERY",
        "SORTN", "REGEXMATCH", "REGEX", "SPARKLINE", "EASTERSUNDAY", "DETECTLANGUAGE",
    ] {
        assert!(all.iter().any(|f| f.name == name), "{name} missing from catalog of {}", all.len());
    }
    // 504 before this work + 49 added, then ROUNDSIG and six of LibreOffice.
    assert_eq!(all.len(), 560, "catalog size");
}
