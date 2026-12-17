//! Text functions: character codes, number-to-text (TEXT, FIXED, DOLLAR), text-to-number, REPLACE and the B versions,
//! TEXTBEFORE / TEXTAFTER / TEXTSPLIT, VALUETOTEXT / ARRAYTOTEXT, ASC / DBCS, the REGEX functions and Google Sheets' SPLIT,
//! JOIN, ISEMAIL and ISURL. Expected values are Excel's (checked against LibreOffice Calc where it agrees with Excel).
use documents_core::{parse_ref, Sheet};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (a, v) in cells {
        let (r, c) = parse_ref(a).unwrap();
        s.set(r, c, v);
    }
    // Evaluate once, so that arrays spill before a covered cell is read.
    if let Some((a, _)) = cells.iter().find(|(_, v)| v.starts_with('=')) {
        let (r, c) = parse_ref(a).unwrap();
        s.display(r, c);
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

/// Checks a list of (formula, expected display) pairs and reports every mismatch at once.
fn check(cases: &[(&str, &str)]) {
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|(f, want)| {
            let got = one(f);
            (got != *want).then(|| format!("{f}: got {got:?}, want {want:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn char_code_unichar_unicode() {
    check(&[
        ("=CHAR(65)", "A"),
        ("=CHAR(65.9)", "A"),
        ("=CHAR(128)", "€"),
        ("=CHAR(150)", "–"),
        ("=CHAR(233)", "é"),
        ("=CHAR(0)", "#VALUE!"),
        ("=CHAR(256)", "#VALUE!"),
        ("=CHAR(\"x\")", "#VALUE!"),
        ("=CODE(\"A\")", "65"),
        ("=CODE(\"Apple\")", "65"),
        ("=CODE(\"€\")", "128"),
        ("=CODE(\"é\")", "233"),
        ("=CODE(\"\")", "#VALUE!"),
        ("=CODE(CHAR(147))", "147"),
        ("=CODE(UNICHAR(8364))", "128"),
        ("=CODE(UNICHAR(1234))", "63"),
        ("=UNICHAR(66)", "B"),
        ("=UNICHAR(8364)", "€"),
        ("=UNICHAR(0)", "#VALUE!"),
        ("=UNICHAR(1114112)", "#VALUE!"),
        ("=UNICHAR(55296)", "#N/A"),
        ("=LEN(UNICHAR(128512))", "2"),
        ("=UNICODE(\"€\")", "8364"),
        ("=UNICODE(\"B\")", "66"),
        ("=UNICODE(UNICHAR(128512))", "128512"),
        ("=UNICODE(\"\")", "#VALUE!"),
        ("=_xlfn.UNICODE(\"a\")", "97"),
    ]);
}

#[test]
fn clean_t_n() {
    check(&[
        ("=CLEAN(\"a\"&CHAR(9)&\"b\"&CHAR(10)&\"c\")", "abc"),
        ("=CLEAN(CHAR(7)&\"text\"&CHAR(7))", "text"),
        ("=LEN(CLEAN(UNICHAR(127)&\"a\"&UNICHAR(129)))", "3"),
        ("=CLEAN(1/0)", "#DIV/0!"),
        ("=T(\"x\")", "x"),
        ("=T(5)", ""),
        ("=T(TRUE)", ""),
        ("=T(1/0)", "#DIV/0!"),
        ("=N(\"x\")", "0"),
        ("=N(TRUE)", "1"),
        ("=N(FALSE)", "0"),
        ("=N(5.5)", "5.5"),
        ("=N(1/0)", "#DIV/0!"),
    ]);
    let s = sheet(&[
        ("A1", "7"),
        ("A2", "hi"),
        ("A3", "TRUE"),
        ("B1", "=N(A1)"),
        ("B2", "=N(A2)"),
        ("B3", "=N(A3)"),
        ("C1", "=T(A1:A2)"),
        ("D1", "=N(A9)"),
        ("D2", "=T(A9)"),
    ]);
    assert_eq!(shown(&s, "B1"), "7");
    assert_eq!(shown(&s, "B2"), "0");
    assert_eq!(shown(&s, "B3"), "1");
    // T spreads over a range.
    assert_eq!(shown(&s, "C1"), "");
    assert_eq!(shown(&s, "C2"), "hi");
    assert_eq!(shown(&s, "D1"), "0");
    assert_eq!(shown(&s, "D2"), "");
}

#[test]
fn dollar_and_fixed() {
    check(&[
        ("=DOLLAR(1234.567)", "$1,234.57"),
        ("=DOLLAR(1234.567,1)", "$1,234.6"),
        ("=DOLLAR(1234.567,-2)", "$1,200"),
        ("=DOLLAR(-1234.567,-2)", "($1,200)"),
        ("=DOLLAR(-0.123,4)", "($0.1230)"),
        ("=DOLLAR(99.888)", "$99.89"),
        ("=DOLLAR(-1234.567,0)", "($1,235)"),
        ("=DOLLAR(0.004)", "$0.00"),
        ("=DOLLAR(1234.5,-5)", "$0"),
        ("=DOLLAR(\"x\")", "#VALUE!"),
        ("=USDOLLAR(1234.567)", "$1,234.57"),
        ("=USDOLLAR(-5,0)", "($5)"),
        ("=FIXED(1234.567,1)", "1,234.6"),
        ("=FIXED(1234.567,-1)", "1,230"),
        ("=FIXED(-1234.567,-1,TRUE)", "-1230"),
        ("=FIXED(44.332)", "44.33"),
        ("=FIXED(1234.567)", "1,234.57"),
        ("=FIXED(1234.567,1,TRUE)", "1234.6"),
        ("=FIXED(-0.004,2)", "0.00"),
        ("=FIXED(1234567.891,0)", "1,234,568"),
        ("=FIXED(5,-3)", "0"),
        ("=FIXED(500,-3)", "1,000"),
        ("=FIXED(2.5,0)", "3"),
        ("=FIXED(-2.5,0)", "-3"),
        ("=FIXED(1.005,2)", "1.01"),
        ("=FIXED(1234.5,,TRUE)", "1235"),
        ("=FIXED(1,128)", "#VALUE!"),
        ("=FIXED(\"a\")", "#VALUE!"),
    ]);
}

#[test]
fn numbervalue() {
    check(&[
        ("=NUMBERVALUE(\"2.500,27\",\",\",\".\")", "2500.27"),
        ("=NUMBERVALUE(\"3.5%\")", "0.035"),
        ("=NUMBERVALUE(\"1,234.5\")", "1234.5"),
        ("=NUMBERVALUE(\" 1 2 3 \")", "123"),
        ("=NUMBERVALUE(\"\")", "0"),
        ("=NUMBERVALUE(\"12%%\")", "0.0012"),
        ("=NUMBERVALUE(\"1 000,5\",\",\",\" \")", "1000.5"),
        ("=NUMBERVALUE(\".5\")", "0.5"),
        ("=NUMBERVALUE(\"1.5e3\")", "1500"),
        ("=NUMBERVALUE(5)", "5"),
        ("=NUMBERVALUE(\"1.2.3\")", "#VALUE!"),
        ("=NUMBERVALUE(\"1,5\",\",\",\",\")", "#VALUE!"),
        ("=NUMBERVALUE(\"1.234,5,6\",\",\",\".\")", "#VALUE!"),
        ("=NUMBERVALUE(\"abc\")", "#VALUE!"),
        ("=NUMBERVALUE(1/0)", "#DIV/0!"),
    ]);
}

#[test]
fn value_reads_currency_percent_dates_and_times() {
    check(&[
        ("=VALUE(\"$1,000\")", "1000"),
        ("=VALUE(\"16:48:00\")-VALUE(\"12:00:00\")", "0.2"),
        ("=VALUE(\"12:30 PM\")", "0.5208333333"),
        ("=VALUE(\"(12)\")", "-12"),
        ("=VALUE(\"15%\")", "0.15"),
        ("=VALUE(\"-$5\")", "-5"),
        ("=VALUE(\"2023-03-15\")", "45000"),
        ("=VALUE(\"Mar 15, 2023\")", "45000"),
        ("=VALUE(\"1e3\")", "1000"),
        ("=VALUE(\"  42  \")", "42"),
        ("=VALUE(\"1,23\")", "#VALUE!"),
        ("=VALUE(\"abc\")", "#VALUE!"),
        ("=VALUE(7)", "7"),
    ]);
}

#[test]
fn replace_and_byte_versions() {
    check(&[
        ("=REPLACE(\"abcdefghijk\",6,5,\"*\")", "abcde*k"),
        ("=REPLACE(\"2009\",3,2,\"10\")", "2010"),
        ("=REPLACE(\"123456\",1,3,\"@\")", "@456"),
        ("=REPLACE(\"abc\",10,2,\"x\")", "abcx"),
        ("=REPLACE(\"abc\",2,0,\"x\")", "axbc"),
        ("=REPLACE(\"abc\",0,2,\"x\")", "#VALUE!"),
        ("=REPLACE(\"abc\",1,-1,\"x\")", "#VALUE!"),
        // Positions count UTF-16 units, as in Excel.
        ("=REPLACE(UNICHAR(128512)&\"ab\",3,1,\"x\")", "😀xb"),
        ("=REPLACEB(\"abc\",2,1,\"X\")", "aXc"),
        ("=LENB(\"abc\")", "3"),
        ("=LEFTB(\"abc\",2)", "ab"),
        ("=LEFTB(\"abc\")", "a"),
        ("=RIGHTB(\"abc\",2)", "bc"),
        ("=MIDB(\"abcdef\",2,3)", "bcd"),
        ("=FINDB(\"c\",\"abc\")", "3"),
        ("=FINDB(\"C\",\"abc\")", "#VALUE!"),
        ("=SEARCHB(\"C\",\"abc\")", "3"),
        ("=SEARCHB(\"b\",\"abc\",0)", "#VALUE!"),
    ]);
    let s = sheet(&[("A1", "ab"), ("A2", "abc"), ("B1", "=LENB(A1:A2)"), ("C1", "=LEFTB(A1:A2,1)"), ("D1", "=REPLACE(A1:A2,1,1,\"X\")")]);
    assert_eq!(shown(&s, "B2"), "3");
    assert_eq!(shown(&s, "C2"), "a");
    assert_eq!(shown(&s, "D2"), "Xbc");
}

#[test]
fn search_has_wildcards() {
    check(&[
        ("=SEARCH(\"b*d\",\"abcde\")", "2"),
        ("=SEARCH(\"?c\",\"abcde\")", "2"),
        ("=SEARCH(\"a?c\",\"xABC\")", "2"),
        ("=SEARCH(\"~*\",\"a*b\")", "2"),
        ("=SEARCH(\"~?\",\"what?\")", "5"),
        ("=SEARCH(\"*\",\"abc\")", "1"),
        ("=SEARCH(\"B\",\"abcB\",3)", "4"),
        ("=SEARCH(\"x\",\"abc\")", "#VALUE!"),
        ("=SEARCH(\"\",\"abc\",2)", "2"),
        ("=SEARCH(\"c\",\"abc\",4)", "#VALUE!"),
        ("=SEARCH(\"margin\",\"Profit Margin\")", "8"),
    ]);
}

#[test]
fn text_numbers() {
    check(&[
        ("=TEXT(1234.567,\"#,##0.00\")", "1,234.57"),
        ("=TEXT(12345.678,\"#,##0.0\")", "12,345.7"),
        ("=TEXT(0.285,\"0.0%\")", "28.5%"),
        ("=TEXT(0.5,\"0%\")", "50%"),
        ("=TEXT(0.123,\"0.0%%\")", "1230.0%%"),
        ("=TEXT(-1234.567,\"$#,##0.00;($#,##0.00)\")", "($1,234.57)"),
        ("=TEXT(1234567,\"#,##0,\")", "1,235"),
        ("=TEXT(1234567,\"0.0,,\")", "1.2"),
        ("=TEXT(5,\"000\")", "005"),
        ("=TEXT(123,\"0000.00\")", "0123.00"),
        ("=TEXT(1234,\"00-00\")", "12-34"),
        ("=TEXT(0,\"0;-0;\"\"zero\"\"\")", "zero"),
        ("=TEXT(-5,\"0;-0;\"\"zero\"\"\")", "-5"),
        ("=TEXT(-5,\"0\")", "-5"),
        ("=TEXT(-5,\"0;0\")", "5"),
        ("=TEXT(-3,\"0.00;(0.00)\")", "(3.00)"),
        ("=TEXT(0.5,\"#.##\")", ".5"),
        // Excel keeps the point when no decimals show (LibreOffice drops it).
        ("=TEXT(12,\"#.##\")", "12."),
        ("=TEXT(1,\"0.###\")", "1."),
        ("=TEXT(1234.5678,\"0.###\")", "1234.568"),
        ("=TEXT(0,\"#\")", ""),
        ("=TEXT(1.2,\"??.??\")", " 1.2 "),
        ("=TEXT(2.5,\"0\")", "3"),
        ("=TEXT(-2.5,\"0\")", "-3"),
        ("=TEXT(-0.5,\"0.0\")", "-0.5"),
        // Excel shows a minus sign on a negative number that rounds to zero.
        ("=TEXT(-0.04,\"0.0\")", "-0.0"),
        ("=TEXT(1234.5,\"\\$0.00\")", "$1234.50"),
        ("=TEXT(3,\"\\A0\")", "A3"),
        ("=TEXT(5,\"0 \"\"pcs\"\"\")", "5 pcs"),
        ("=TEXT(1234.5,\"#,##0.00 \"\"USD\"\"\")", "1,234.50 USD"),
        ("=TEXT(0.5,\"[$€-407] #,##0.00\")", "€ 0.50"),
        ("=TEXT(-1,\"[Red]0;[Blue]-0\")", "-1"),
        ("=TEXT(1234,\"$* #,##0\")", "$1,234"),
        ("=TEXT(1234.5,\"0_)\")", "1235 "),
        ("=TEXT(15,\"[>10]\"\"big\"\";\"\"small\"\"\")", "big"),
        ("=TEXT(5,\"[>10]\"\"big\"\";\"\"small\"\"\")", "small"),
        ("=TEXT(\"12.5\",\"0.00\")", "12.50"),
        ("=TEXT(1,\"\")", ""),
    ]);
}

#[test]
fn text_scientific_fractions_general() {
    check(&[
        ("=TEXT(1234.5,\"0.00E+00\")", "1.23E+03"),
        ("=TEXT(0.000123,\"0.00E+00\")", "1.23E-04"),
        ("=TEXT(12345,\"##0.0E+0\")", "12.3E+3"),
        ("=TEXT(1,\"0.00E-00\")", "1.00E00"),
        ("=TEXT(-1,\"0.00E+00\")", "-1.00E+00"),
        ("=TEXT(0,\"0.00E+00\")", "0.00E+00"),
        ("=TEXT(1.5,\"# ?/?\")", "1 1/2"),
        ("=TEXT(0.75,\"# ??/??\")", "  3/4 "),
        ("=TEXT(3.14159,\"# ???/???\")", "3  16/113"),
        ("=TEXT(0.5,\"?/8\")", "4/8"),
        ("=TEXT(2.25,\"# ?/4\")", "2 1/4"),
        ("=TEXT(1/3,\"# ?/3\")", " 1/3"),
        ("=TEXT(1234.5,\"General\")", "1234.5"),
        // Excel's General keeps 11 characters (LibreOffice shows more digits).
        ("=TEXT(1/3,\"General\")", "0.333333333"),
        ("=TEXT(123456789012,\"General\")", "1.23457E+11"),
        ("=TEXT(0.00001234,\"General\")", "1.234E-05"),
        ("=TEXT(1E+20,\"General\")", "1E+20"),
        ("=TEXT(-7,\"General\")", "-7"),
    ]);
}

#[test]
fn text_dates_and_times() {
    check(&[
        ("=TEXT(45000,\"yyyy-mm-dd\")", "2023-03-15"),
        ("=TEXT(45000,\"d/m/yy\")", "15/3/23"),
        ("=TEXT(45000.75,\"dddd, mmmm d, yyyy h:mm AM/PM\")", "Wednesday, March 15, 2023 6:00 PM"),
        ("=TEXT(45000,\"mmm d\")", "Mar 15"),
        ("=TEXT(45000,\"ddd\")", "Wed"),
        ("=TEXT(45000,\"mmmmm\")", "M"),
        ("=TEXT(45000,\"[$-409]mmmm d, yyyy\")", "March 15, 2023"),
        ("=TEXT(45000.5,\"hh:mm:ss\")", "12:00:00"),
        ("=TEXT(1.25,\"[h]:mm\")", "30:00"),
        ("=TEXT(1.5,\"[mm]:ss\")", "2160:00"),
        ("=TEXT(1.5,\"[ss]\")", "129600"),
        ("=TEXT(0.0001,\"h:mm:ss.00\")", "0:00:08.64"),
        ("=TEXT(0.25,\"h AM/PM\")", "6 AM"),
        ("=TEXT(0.6,\"h:mm a/p\")", "2:24 p"),
        // Excel's 1900 leap-year day and day 0.
        ("=TEXT(60,\"yyyy-mm-dd\")", "1900-02-29"),
        ("=TEXT(0,\"yyyy-mm-dd\")", "1900-01-00"),
        ("=TEXT(61,\"yyyy-mm-dd\")", "1900-03-01"),
        ("=TEXT(-1,\"yyyy\")", "#VALUE!"),
        ("=TEXT(\"2023-03-15\",\"d mmm yyyy\")", "15 Mar 2023"),
    ]);
}

#[test]
fn text_with_text_and_logical_values() {
    check(&[
        ("=TEXT(\"abc\",\"@@\")", "abcabc"),
        ("=TEXT(\"abc\",\"0;0;0;\"\"x\"\"@\")", "xabc"),
        ("=TEXT(\"x\",\"0.00\")", "x"),
        ("=TEXT(\"\",\"0\")", ""),
        ("=TEXT(TRUE,\"0\")", "TRUE"),
        ("=TEXT(1/0,\"0\")", "#DIV/0!"),
    ]);
    let s = sheet(&[("A1", "1"), ("A2", "2.5"), ("B1", "=TEXT(A1:A2,\"0.00\")"), ("C1", "=TEXT(A9,\"0.0\")")]);
    assert_eq!(shown(&s, "B1"), "1.00");
    assert_eq!(shown(&s, "B2"), "2.50");
    assert_eq!(shown(&s, "C1"), "0.0");
}

#[test]
fn textbefore_textafter() {
    let t = "\"Little red riding hood's red hood\"";
    check(&[
        (&format!("=TEXTBEFORE({t},\"red\")"), "Little "),
        (&format!("=TEXTBEFORE({t},\"red\",2)"), "Little red riding hood's "),
        (&format!("=TEXTBEFORE({t},\"red\",-2)"), "Little "),
        (&format!("=TEXTBEFORE({t},\"Red\",,1)"), "Little "),
        (&format!("=TEXTBEFORE({t},\"Red\")"), "#N/A"),
        (&format!("=TEXTBEFORE({t},\"red\",3)"), "#N/A"),
        (&format!("=TEXTAFTER({t},\"red\")"), " riding hood's red hood"),
        (&format!("=TEXTAFTER({t},\"red\",2)"), " hood"),
        (&format!("=TEXTAFTER({t},\"red\",-2)"), " riding hood's red hood"),
        (&format!("=TEXTAFTER({t},\"basket\")"), "#N/A"),
        (&format!("=_xlfn.TEXTAFTER({t},\"hood\",-1)"), ""),
        ("=TEXTBEFORE(\"abc\",\"x\",,,1)", "abc"),
        ("=TEXTBEFORE(\"abc\",\"x\",-1,,1)", ""),
        ("=TEXTAFTER(\"abc\",\"x\",,,1)", ""),
        ("=TEXTAFTER(\"abc\",\"x\",-1,,1)", "abc"),
        ("=TEXTBEFORE(\"abc\",\"x\",,,,\"none\")", "none"),
        ("=TEXTAFTER(\"abc\",\"x\",,,,5)", "5"),
        ("=TEXTBEFORE(\"abc\",\"\")", ""),
        ("=TEXTBEFORE(\"abc\",\"\",-1)", "abc"),
        ("=TEXTAFTER(\"abc\",\"\")", "abc"),
        ("=TEXTAFTER(\"abc\",\"\",-1)", ""),
        ("=TEXTBEFORE(\"a-b_c\",{\"-\",\"_\"},2)", "a-b"),
        ("=TEXTAFTER(\"a-b_c\",{\"-\",\"_\"})", "b_c"),
        ("=TEXTBEFORE(\"abc\",\"b\",0)", "#VALUE!"),
        ("=TEXTBEFORE(\"abc\",\"b\",5)", "#VALUE!"),
        ("=TEXTBEFORE(\"abc\",\"b\",,2)", "#VALUE!"),
        ("=TEXTBEFORE(UNICHAR(128512)&\"-x\",\"-\")", "😀"),
        ("=INDEX(TEXTBEFORE({\"a-b\",\"c-d\"},\"-\"),1,2)", "c"),
        ("=TEXTBEFORE(1/0,\"-\")", "#DIV/0!"),
    ]);
}

#[test]
fn textsplit() {
    check(&[
        ("=ROWS(TEXTSPLIT(\"a,b;c,d\",\",\",\";\"))", "2"),
        ("=COLUMNS(TEXTSPLIT(\"a,b;c,d\",\",\",\";\"))", "2"),
        ("=INDEX(TEXTSPLIT(\"a,b;c,d\",\",\",\";\"),2,1)", "c"),
        ("=INDEX(TEXTSPLIT(\"a,b;c\",\",\",\";\"),2,2)", "#N/A"),
        ("=INDEX(TEXTSPLIT(\"a,b;c\",\",\",\";\",,,\"-\"),2,2)", "-"),
        ("=INDEX(TEXTSPLIT(\"a,,b\",\",\"),1,2)", ""),
        ("=COLUMNS(TEXTSPLIT(\"a,,b\",\",\"))", "3"),
        ("=COLUMNS(TEXTSPLIT(\"a,,b\",\",\",,TRUE))", "2"),
        ("=INDEX(TEXTSPLIT(\"aXbxc\",\"x\",,,1),1,3)", "c"),
        ("=COLUMNS(TEXTSPLIT(\"aXbxc\",\"x\"))", "2"),
        ("=COLUMNS(TEXTSPLIT(\"a-b_c\",{\"-\",\"_\"}))", "3"),
        ("=ROWS(TEXTSPLIT(\"a;b;c\",,\";\"))", "3"),
        ("=TEXTSPLIT(\"abc\",\"\")", "#VALUE!"),
        ("=TEXTSPLIT(\"abc\",\",\")", "abc"),
    ]);
    let s = sheet(&[("A1", "=TEXTSPLIT(\"1,2;3\",\",\",\";\")")]);
    assert_eq!(shown(&s, "A1"), "1");
    assert_eq!(shown(&s, "B1"), "2");
    assert_eq!(shown(&s, "A2"), "3");
    assert_eq!(shown(&s, "B2"), "#N/A");
    // An array of texts gives the first piece of each.
    let s = sheet(&[("A1", "a,b"), ("A2", "c,d"), ("B1", "=TEXTSPLIT(A1:A2,\",\")")]);
    assert_eq!(shown(&s, "B1"), "a");
    assert_eq!(shown(&s, "B2"), "c");
}

#[test]
fn valuetotext_arraytotext() {
    check(&[
        ("=VALUETOTEXT(\"abc\")", "abc"),
        ("=VALUETOTEXT(\"abc\",1)", "\"abc\""),
        ("=VALUETOTEXT(\"say \"\"hi\"\"\",1)", "\"say \"\"hi\"\"\""),
        ("=VALUETOTEXT(12.5,1)", "12.5"),
        ("=VALUETOTEXT(TRUE)", "TRUE"),
        ("=VALUETOTEXT(1/0)", "#DIV/0!"),
        ("=VALUETOTEXT(1,2)", "#VALUE!"),
        ("=ARRAYTOTEXT({1,2;\"a\",TRUE})", "1, 2, a, TRUE"),
        ("=ARRAYTOTEXT({1,2;\"a\",TRUE},1)", "{1,2;\"a\",TRUE}"),
        ("=ARRAYTOTEXT({1,2},2)", "#VALUE!"),
        ("=ARRAYTOTEXT(5)", "5"),
        ("=ARRAYTOTEXT(\"x\",1)", "{\"x\"}"),
    ]);
    let s =
        sheet(&[("A1", "1"), ("A2", "x"), ("B1", "=ARRAYTOTEXT(A1:A3)"), ("C1", "=ARRAYTOTEXT(A1:A2,1)"), ("D1", "=VALUETOTEXT(A1:A2,1)")]);
    assert_eq!(shown(&s, "B1"), "1, x, ");
    assert_eq!(shown(&s, "C1"), "{1;\"x\"}");
    assert_eq!(shown(&s, "D2"), "\"x\"");
}

#[test]
fn asc_dbcs_phonetic() {
    check(&[
        ("=ASC(\"ＡＢＣ　１\")", "ABC 1"),
        ("=ASC(\"Excel\")", "Excel"),
        ("=DBCS(\"AB 1\")", "ＡＢ\u{3000}１"),
        ("=ASC(DBCS(\"Hello, world!\"))", "Hello, world!"),
        ("=LEN(DBCS(\"abc\"))", "3"),
        ("=PHONETIC(\"abc\")", "abc"),
    ]);
    let s = sheet(&[("A1", "東京"), ("A2", "3"), ("A3", "都"), ("B1", "=PHONETIC(A1)"), ("B2", "=PHONETIC(A1:A3)")]);
    assert_eq!(shown(&s, "B1"), "東京");
    assert_eq!(shown(&s, "B2"), "東京都");
}

#[test]
fn bahttext() {
    check(&[
        ("=BAHTTEXT(1234)", "หนึ่งพันสองร้อยสามสิบสี่บาทถ้วน"),
        ("=BAHTTEXT(21.25)", "ยี่สิบเอ็ดบาทยี่สิบห้าสตางค์"),
        ("=BAHTTEXT(0)", "ศูนย์บาทถ้วน"),
        ("=BAHTTEXT(11)", "สิบเอ็ดบาทถ้วน"),
        ("=BAHTTEXT(101)", "หนึ่งร้อยเอ็ดบาทถ้วน"),
        ("=BAHTTEXT(1000000)", "หนึ่งล้านบาทถ้วน"),
    ]);
}

#[test]
fn regextest() {
    check(&[
        ("=REGEXTEST(\"abc123\",\"\\d+\")", "TRUE"),
        ("=REGEXTEST(\"abc\",\"\\d\")", "FALSE"),
        ("=REGEXTEST(\"abc\",\"^B\")", "FALSE"),
        ("=REGEXTEST(\"abc\",\"^A\",1)", "TRUE"),
        ("=REGEXTEST(\"aB\",\"(?i)ab\")", "TRUE"),
        ("=REGEXTEST(\"abc\",\"(\")", "#VALUE!"),
        ("=REGEXTEST(\"abc\",\"[\")", "#VALUE!"),
        ("=REGEXTEST(\"abc\",\"a{3,2}\")", "#VALUE!"),
        ("=REGEXTEST(\"abc\",\"abc\",2)", "#VALUE!"),
        ("=REGEXTEST(\"foo@bar.com\",\"^[\\w.+-]+@[\\w-]+\\.[\\w.]+$\")", "TRUE"),
        ("=REGEXTEST(\"a\"&CHAR(10)&\"b\",\"^b\")", "FALSE"),
        ("=REGEXTEST(\"a\"&CHAR(10)&\"b\",\"(?m)^b\")", "TRUE"),
        ("=REGEXTEST(\"\",\"(a*)*\")", "TRUE"),
        ("=REGEXTEST(\"cat\",\"c(?=a)\")", "TRUE"),
        ("=REGEXTEST(\"cut\",\"c(?!u)\")", "FALSE"),
        ("=_xlfn.REGEXTEST(\"x\",\"x\")", "TRUE"),
        // Long subjects use the heap, not the stack.
        ("=REGEXTEST(REPT(\"ab\",3000),\"^(ab)+$\")", "TRUE"),
        ("=REGEXTEST(REPT(\"a\",5000),\"^(a|b)*$\")", "TRUE"),
        ("=REGEXTEST(REPT(\"a\",5000)&\"c\",\"^a+$\")", "FALSE"),
        // Catastrophic backtracking gives up with an error instead of hanging.
        ("=REGEXTEST(REPT(\"a\",30)&\"b\",\"^(a+)+$\")", "#VALUE!"),
    ]);
    let s = sheet(&[("A1", "a1"), ("A2", "b"), ("B1", "=REGEXTEST(A1:A2,\"\\d\")")]);
    assert_eq!(shown(&s, "B1"), "TRUE");
    assert_eq!(shown(&s, "B2"), "FALSE");
}

#[test]
fn regexextract() {
    check(&[
        ("=REGEXEXTRACT(\"abc123def456\",\"\\d+\")", "123"),
        ("=COLUMNS(REGEXEXTRACT(\"abc123def456\",\"\\d+\",1))", "2"),
        ("=INDEX(REGEXEXTRACT(\"abc123def456\",\"\\d+\",1),1,2)", "456"),
        ("=INDEX(REGEXEXTRACT(\"John Smith\",\"(\\w+) (\\w+)\",2),1,2)", "Smith"),
        ("=COLUMNS(REGEXEXTRACT(\"John Smith\",\"(\\w+) (\\w+)\",2))", "2"),
        ("=REGEXEXTRACT(\"price: $12.50\",\"\\$(\\d+\\.\\d+)\",2)", "12.50"),
        ("=REGEXEXTRACT(\"abc\",\"\\d\")", "#N/A"),
        ("=REGEXEXTRACT(\"abc\",\"B\")", "#N/A"),
        ("=REGEXEXTRACT(\"abc\",\"B\",0,1)", "b"),
        ("=REGEXEXTRACT(\"abc\",\"b\",3)", "#VALUE!"),
        ("=REGEXEXTRACT(\"<a><b>\",\"<.+?>\")", "<a>"),
        ("=REGEXEXTRACT(\"<a><b>\",\"<.+>\")", "<a><b>"),
        ("=INDEX(REGEXEXTRACT(\"abcd\",\"(a|ab)(c|bcd)(d*)\",2),1,2)", "bcd"),
        ("=REGEXEXTRACT(\"aaaa\",\"a{2,3}\")", "aaa"),
        ("=REGEXEXTRACT(\"aaaa\",\"a{2,3}?\")", "aa"),
        ("=REGEXEXTRACT(\"xaaay\",\"(a*)*y\")", "aaay"),
        ("=REGEXEXTRACT(\"foo bar\",\"\\bbar\")", "bar"),
        ("=REGEXEXTRACT(\"foobar\",\"\\Bbar\")", "bar"),
        ("=REGEXEXTRACT(\"a b c\",\"(?x) b \\s c\")", "b c"),
        ("=REGEXEXTRACT(\"price100\",\"(?!price)\\w+\\d\")", "rice100"),
        ("=REGEXEXTRACT(\"foobar\",\"(?<=foo)bar\")", "bar"),
        ("=REGEXEXTRACT(\"xbar foobar\",\"(?<!foo)bar\")", "bar"),
        ("=REGEXEXTRACT(\"abcabc\",\"(abc)\\1\")", "abcabc"),
        ("=REGEXEXTRACT(\"x[y]\",\"\\[y\\]\")", "[y]"),
        ("=REGEXEXTRACT(\"tel 555-1234\",\"[[:digit:]]{3}-\\d{4}\")", "555-1234"),
        ("=REGEXEXTRACT(\"héllo wörld\",\"\\w+\")", "héllo"),
        ("=REGEXEXTRACT(\"abc\",\"a(x)?bc\",2)", ""),
        ("=REGEXEXTRACT(\"Hello World\",\"[A-Z]\\w+\",0)", "Hello"),
        ("=REGEXEXTRACT(\"a1b22\",\"(?<num>\\d+)\",2)", "1"),
    ]);
    // Over an array, each cell gives its first value.
    let s = sheet(&[("A1", "a1"), ("A2", "b22"), ("B1", "=REGEXEXTRACT(A1:A2,\"\\d+\")"), ("C1", "=REGEXEXTRACT(\"1 2 3\",\"\\d\",1)")]);
    assert_eq!(shown(&s, "B1"), "1");
    assert_eq!(shown(&s, "B2"), "22");
    assert_eq!(shown(&s, "E1"), "3");
}

#[test]
fn regexreplace() {
    check(&[
        ("=REGEXREPLACE(\"abc123def456\",\"\\d+\",\"#\")", "abc#def#"),
        ("=REGEXREPLACE(\"abc123def456\",\"\\d+\",\"#\",1)", "abc#def456"),
        ("=REGEXREPLACE(\"abc123def456\",\"\\d+\",\"#\",2)", "abc123def#"),
        ("=REGEXREPLACE(\"abc123def456\",\"\\d+\",\"#\",-1)", "abc123def#"),
        ("=REGEXREPLACE(\"abc123def456\",\"\\d+\",\"#\",3)", "abc123def456"),
        ("=REGEXREPLACE(\"John Smith\",\"(\\w+) (\\w+)\",\"$2, $1\")", "Smith, John"),
        ("=REGEXREPLACE(\"2024-01-15\",\"(\\d{4})-(\\d{2})-(\\d{2})\",\"$3/$2/$1\")", "15/01/2024"),
        ("=REGEXREPLACE(\"abc\",\"(?<x>b)\",\"[${x}]\")", "a[b]c"),
        ("=REGEXREPLACE(\"abc\",\"(b)\",\"[${1}]\")", "a[b]c"),
        ("=REGEXREPLACE(\"abc\",\"b\",\"[$0]\")", "a[b]c"),
        ("=REGEXREPLACE(\"a.b.c\",\"\\.\",\"$$\")", "a$b$c"),
        ("=REGEXREPLACE(\"abc\",\"(x)?b\",\"[$1]\")", "a[]c"),
        ("=REGEXREPLACE(\"abc\",\"b\",\"$9\")", "#VALUE!"),
        ("=REGEXREPLACE(\"aaa\",\"a*\",\"-\")", "--"),
        ("=REGEXREPLACE(\"abc\",\"\",\"-\")", "-a-b-c-"),
        ("=REGEXREPLACE(\"ABC\",\"b\",\"x\")", "ABC"),
        ("=REGEXREPLACE(\"ABC\",\"b\",\"x\",,1)", "AxC"),
        ("=REGEXREPLACE(\"a  b   c\",\"\\s+\",\" \")", "a b c"),
        ("=LEN(REGEXREPLACE(REPT(\"ab\",3000),\"(ab)\",\"x\"))", "3000"),
    ]);
}

#[test]
fn split_and_join() {
    check(&[
        ("=COLUMNS(SPLIT(\"a,b,,c\",\",\"))", "3"),
        ("=COLUMNS(SPLIT(\"a,b,,c\",\",\",TRUE,FALSE))", "4"),
        ("=INDEX(SPLIT(\"1,2.5,x\",\",\"),1,2)+1", "3.5"),
        ("=INDEX(SPLIT(\"a-b_c\",\"-_\"),1,3)", "c"),
        ("=COLUMNS(SPLIT(\"a-b_c\",\"-_\",FALSE))", "1"),
        ("=INDEX(SPLIT(\"a--b\",\"--\",FALSE),1,2)", "b"),
        ("=SPLIT(\"abc\",\"\")", "#VALUE!"),
        ("=JOIN(\"-\",{1,2,3})", "1-2-3"),
        ("=JOIN(\", \",\"a\",\"b\",{\"c\",\"d\"})", "a, b, c, d"),
        ("=JOIN(\"-\",{1;2})", "1-2"),
        ("=JOIN(\"-\",{1,2;3,4})", "#VALUE!"),
        ("=JOIN(\"-\",1/0)", "#DIV/0!"),
    ]);
    let s = sheet(&[("A1", "=SPLIT(\"x y z\",\" \")"), ("B5", "1"), ("B7", "3"), ("C5", "=JOIN(\"|\",B5:B7)")]);
    assert_eq!(shown(&s, "C1"), "z");
    assert_eq!(shown(&s, "C5"), "1||3");
}

#[test]
fn isemail_isurl() {
    check(&[
        ("=ISEMAIL(\"john@example.com\")", "TRUE"),
        ("=ISEMAIL(\"john.doe+x@mail.example.co.uk\")", "TRUE"),
        ("=ISEMAIL(\"john@example\")", "FALSE"),
        ("=ISEMAIL(\"@example.com\")", "FALSE"),
        ("=ISEMAIL(\"a b@example.com\")", "FALSE"),
        ("=ISEMAIL(\"a..b@example.com\")", "FALSE"),
        ("=ISEMAIL(5)", "FALSE"),
        ("=ISURL(\"www.google.com\")", "TRUE"),
        ("=ISURL(\"https://docs.google.com/a?b=c\")", "TRUE"),
        ("=ISURL(\"http://192.168.0.1:8080/x\")", "TRUE"),
        ("=ISURL(\"google\")", "FALSE"),
        ("=ISURL(\"hello world.com\")", "FALSE"),
        ("=ISURL(\"http://example.com:abc\")", "FALSE"),
        ("=ISURL(1)", "FALSE"),
    ]);
    let s = sheet(&[("A1", "x@y.org"), ("A2", "nope"), ("B1", "=ISEMAIL(A1:A2)")]);
    assert_eq!(shown(&s, "B1"), "TRUE");
    assert_eq!(shown(&s, "B2"), "FALSE");
}

#[test]
fn spreads_over_arrays() {
    let s = sheet(&[
        ("A1", "=CHAR({65,66,67})"),
        ("A2", "=CODE({\"a\",\"b\"})"),
        ("A3", "=FIXED({1.5,2.25},1)"),
        ("A4", "=DBCS({\"a\",\"b\"})"),
        ("A5", "=UNICODE({\"A\",\"B\"})"),
        ("A6", "=NUMBERVALUE({\"1%\",\"2\"})"),
        ("A7", "=CLEAN({\"a\",\"b\"})"),
    ]);
    assert_eq!(shown(&s, "C1"), "C");
    assert_eq!(shown(&s, "B2"), "98");
    assert_eq!(shown(&s, "B3"), "2.3");
    assert_eq!(shown(&s, "B4"), "ｂ");
    assert_eq!(shown(&s, "B5"), "66");
    assert_eq!(shown(&s, "A6"), "0.01");
    assert_eq!(shown(&s, "B7"), "b");
}
