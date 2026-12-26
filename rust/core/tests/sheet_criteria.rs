//! What the conditions of COUNTIF, SUMIF and the like, and the values of MATCH and VLOOKUP find.
use documents_core::{ods, sheet::Sheet, xlsx};
use std::io::Write;

/// The value of a formula in H20.
fn at(s: &Sheet, f: &str) -> String {
    let mut s = s.clone();
    s.set(19, 7, f);
    s.shown(19, 7)
}

/// A1:A10, with the powers of two in B1:B10, so that a sum tells which cells were found.
fn fill(s: &mut Sheet) {
    for (r, t) in ["5", "'5", "", "=TRIM(\" \")", "abc", "ABC", "abcd", "TRUE", "=NA()", "0"].iter().enumerate() {
        s.set(r as u32, 0, t);
        s.set(r as u32, 1, &(1u32 << r).to_string());
    }
}

/// An .ods file with these settings.
fn odf(settings: &str) -> Sheet {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"";
    for (n, t) in [
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet".to_string()),
        ("content.xml", format!("<office:document-content {ns}><office:body><office:spreadsheet>{settings}<table:table table:name=\"S\"><table:table-row><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    let mut s = ods::read(&z.finish().unwrap().into_inner()).unwrap().sheets.remove(0);
    fill(&mut s);
    s
}

fn sums(s: &Sheet, want: &[(&str, u32)]) {
    for (c, n) in want {
        assert_eq!(at(s, &format!("=SUMIF(A1:A10,{c},B1:B10)")), n.to_string(), "{c}");
    }
}

#[test]
fn conditions_of_an_excel_file() {
    let mut s = Sheet::new();
    fill(&mut s);
    sums(&s, &[
        ("5", 1), ("\"5\"", 3), ("\"<>5\"", 1020), ("\">4\"", 1), ("\"\"", 12), ("\"=\"", 4), ("\"<>\"", 1019), ("A3", 512), ("A4", 12),
        ("\"abc\"", 48), ("\"<>abc\"", 975), ("\"a*\"", 112), ("\"<>a*\"", 911), ("\"a?c\"", 48), ("\"~*\"", 0), ("TRUE", 128), ("\"#N/A\"", 256),
        ("\"a.c\"", 0), ("1", 0),
    ]);
    // The cells to add have the size of the first range.
    assert_eq!(at(&s, "=SUMIF(A5:A7,\"abc\",B5)"), "48");
    assert_eq!(at(&s, "=SUM(COUNTIF(A1:A10,{\"abc\",\"abcd\"}))"), "3");
    assert_eq!(at(&s, "=SUM(COUNTIFS(A1:A10,{\"abc\",\"abcd\"},B1:B10,\"<64\"))"), "2");
    // An error in a cell to add is the result, and only there.
    assert_eq!(at(&s, "=SUMIF(B1:B10,\">0\",A1:A10)"), "#N/A");
    assert_eq!(at(&s, "=SUMIF(B1:B10,\"<100\",A1:A10)"), "5");
    // An empty cell that is found adds no 0 to a text.
    assert_eq!(at(&s, "=VLOOKUP(1024,B1:C10,2)&\"x\""), "x");
    assert_eq!(at(&s, "=MATCH(\"5\",A1:A10,0)"), "2");
}

#[test]
fn conditions_of_an_opendocument_file() {
    let s = odf("<table:calculation-settings table:case-sensitive=\"false\" table:use-regular-expressions=\"true\"/>");
    sums(&s, &[("\"a.c\"", 48), ("\"a.*\"", 112), ("\"5*\"", 11), ("\"[ab]b[bc].*\"", 112), ("1", 128)]);
    assert_eq!(at(&s, "=MATCH(\".*d\",A1:A10,0)"), "7");
    assert_eq!(at(&s, "=MATCH(\"5\",A1:A10,0)"), "1");
    assert_eq!(at(&s, "=SEARCH(\"c$\",\"abc\")"), "3");
    assert_eq!(at(&s, "=\"a\"=\"A\""), "TRUE");
    let s = odf("<table:calculation-settings table:use-wildcards=\"true\"/>");
    sums(&s, &[("\"a.c\"", 0), ("\"a*\"", 112), ("\"5*\"", 3)]);
    assert_eq!(at(&s, "=\"a\"=\"A\""), "FALSE");
    let s = odf("<table:calculation-settings table:use-regular-expressions=\"false\" table:search-criteria-must-apply-to-whole-cell=\"false\"/>");
    sums(&s, &[("\"a*\"", 0), ("\"bc\"", 112)]);
    // No word at all: as in Excel.
    sums(&odf(""), &[("\"a*\"", 112)]);
    let s = odf("<table:calculation-settings/>");
    sums(&s, &[("\"a.c\"", 48)]);
}

#[test]
fn a_saved_opendocument_file_keeps_the_rules_of_conditions() {
    let mut s = Sheet::new();
    fill(&mut s);
    s.set(0, 4, "=COUNTIF(A1:A10,\"a*\")");
    let mut wb = xlsx::Workbook { sheets: vec![s] };
    wb.sheets[0].name = "S".into();
    let bytes = ods::write(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut t = String::new();
    std::io::Read::read_to_string(&mut z.by_name("content.xml").unwrap(), &mut t).unwrap();
    assert!(t.contains("table:use-wildcards=\"true\"") && t.contains("table:case-sensitive=\"false\""), "LibreOffice needs these words");
    let again = ods::read(&bytes).unwrap();
    assert_eq!(again.sheets[0].shown(0, 4), "3");
}

#[test]
fn a_list_that_does_not_go_up_is_halved_as_excel_does() {
    let mut s = Sheet::new();
    for (r, t) in ["1", "3", "3", "3", "7", "x", "9", "11"].iter().enumerate() {
        s.set(r as u32, 0, t);
    }
    assert_eq!(at(&s, "=MATCH(3,A1:A8)"), "4");
    assert_eq!(at(&s, "=MATCH(8,A1:A8)"), "5");
    assert_eq!(at(&s, "=MATCH(1E+300,A1:A8)"), "8");
    assert_eq!(at(&s, "=MATCH(\"zz\",A1:A8)"), "6");
    assert_eq!(at(&s, "=LOOKUP(2,1/(A1:A8<>\"\"),A1:A8)"), "11");
    assert_eq!(at(&s, "=MATCH(0,A1:A8)"), "#N/A");
}

#[test]
fn a_function_can_be_the_end_of_a_range() {
    let mut s = Sheet::new();
    for r in 0..4 {
        s.set(r, 0, &(10 * (r + 1)).to_string());
        s.set(r, 1, &(r + 1).to_string());
    }
    for (f, v) in [
        ("=SUM(A1:INDEX(A1:A4,3))", "60"),
        ("=SUM(INDEX(A1:A4,2):INDEX(A1:A4,3))", "50"),
        ("=SUM(OFFSET(A1,1,0):A3)", "50"),
        ("=SUM(A2:XLOOKUP(3,B1:B4,A1:A4))", "50"),
        ("=ROW(INDEX(A1:A4,3))", "3"),
        // Joined references, and the cells that two references have together.
        ("=SUM((A1:A2,B1:B2))", "33"),
        ("=SUM((A1:A2,B1:B2),5)", "38"),
        ("=AREAS((A1:A2,B1,B3))", "3"),
        ("=INDEX((A1:A2,B1:B2),2,1,2)", "2"),
        ("=RANK(2,(A1:A2,B1:B2))", "3"),
        ("=SUM(A1:B4 A2:A3)", "50"),
        ("=SUM(A1:A2 B1:B2)", "#NULL!"),
        ("=A1 + B1", "11"),
        ("=(A1)", "10"),
        ("=COUNT(4,\"4\",TRUE,\"x\")", "3"),
        ("=SEQUENCE(,2)", "1"),
        ("=TEXTJOIN({\"-\",\"+\"},TRUE,\"a\",\"b\",\"c\",\"d\")", "a-b+c-d"),
        ("=MULTINOMIAL(1000,0)", "1"),
        ("=DATEVALUE(\"1954-07-20 16:30:01\")", "19925"),
        ("=ROT13(\"Text\")", "Grkg"),
        ("=ERRORTYPE(NA())", "32767"),
        ("=COLOR(255,255,255,1)", "33554431"),
        ("=ROUND(INDEX(FOURIER({1;2;3;4},TRUE),2,2),6)", "2"),
    ] {
        assert_eq!(at(&s, f), v, "{f}");
    }
}

#[test]
fn days_before_march_1900() {
    // Excel has a day 60 that never was, and no days before 1900.
    let s = Sheet::new();
    for (f, v) in [("=DATE(1900,1,1)", "1"), ("=DATE(1900,2,28)", "59"), ("=DATE(1900,2,29)", "60"), ("=DATE(1900,3,1)", "61"), ("=YEAR(0)", "1900"), ("=DAY(60)", "29"), ("=TEXT(1,\"yyyy-mm-dd\")", "1900-01-01"), ("=DATE(1850,1,1)", "675701")] {
        assert_eq!(at(&s, f), v, "{f}");
    }
    // An OpenDocument file counts from 1899-12-30, also back.
    let s = odf("<table:calculation-settings/>");
    for (f, v) in [("=DATE(1900,1,1)", "2"), ("=DATE(1900,3,1)", "61"), ("=DATE(1850,1,1)", "-18260"), ("=YEAR(-18260)", "1850"), ("=TEXT(-1,\"yyyy-mm-dd\")", "1899-12-29"), ("=DATE(20,1,1)", "43831")] {
        assert_eq!(at(&s, f), v, "{f}");
    }
}

#[test]
fn text_and_truth_in_an_opendocument_file() {
    let (x, o) = (Sheet::new(), odf("<table:calculation-settings/>"));
    for (f, excel, odf) in [
        ("=LEN(\"a😂b\")", "4", "3"),
        ("=FIND(\"b\",\"a😂b\")", "4", "3"),
        ("=REPLACE(\"a😂b\",2,2,\"x\")", "axb", "ax"),
        ("=LENB(\"aあb\")", "3", "4"),
        ("=LEFTB(\"aあb\",3)", "aあb", "aあ"),
        ("=LEFTB(\"aあb\",2)", "aあ", "a "),
        ("=SUMPRODUCT({1;2;3}>1)", "0", "2"),
        ("=ADDRESS(1,1,1,TRUE,\"S\")", "S!$A$1", "S.$A$1"),
    ] {
        assert_eq!((at(&x, f).as_str(), at(&o, f).as_str()), (excel, odf), "{f}");
    }
}

#[test]
fn the_value_so_far_and_a_style() {
    let s = odf("<table:calculation-settings/>");
    assert_eq!(at(&s, "=7+STYLE(IF(CURRENT()>3,\"Red\",\"Green\"))"), "7");
    assert_eq!(at(&s, "=7+CURRENT()*2"), "21");
}
