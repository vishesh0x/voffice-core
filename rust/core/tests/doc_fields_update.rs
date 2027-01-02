//! "Update fields": dates, pages, references, numbers of figures and the calculations in tables are new, as in Word.

use documents_core::doc::fields::Facts;
use documents_core::doc::{docx, Code, Doc, Equation, Looks, PStyle, Para, Run, Table};
use documents_core::edit::word::WordEdit;
use std::sync::Arc;

fn t(s: &str) -> Run {
    Run::plain(s)
}

fn f(instr: &str, old: &str) -> Run {
    let xml = format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r>", instr.replace('"', "&quot;"));
    Run { code: Some(Arc::new(Code { instr: instr.into(), xml, ..Default::default() })), ..Run::plain(old) }
}

fn mark(s: &str, name: &str) -> Run {
    Run { marks: Some(Arc::new(vec![name.into()])), ..Run::plain(s) }
}

fn p(runs: Vec<Run>) -> Para {
    Para::new(PStyle::Body, runs)
}

/// Saturday, 2 January 2027, 15:04:05.
fn facts() -> Facts {
    Facts { now: 46389.0 + (15.0 * 3600.0 + 4.0 * 60.0 + 5.0) / 86400.0, file: "Report.docx".into(), pages: vec![1, 1, 2, 3, 3, 4], count: 5, short_date: "02/01/2027".into(), short_time: "3:04 PM".into(), ..Default::default() }
}

fn updated(paras: Vec<Para>) -> Vec<String> {
    let mut e = WordEdit::new(Doc::new(paras, Looks::default_looks()));
    e.update_fields(&facts());
    e.doc.paras.iter().map(Para::text).collect()
}

fn one(instr: &str, old: &str) -> String {
    updated(vec![p(vec![t("["), f(instr, old), t("]")])])[0].trim_matches(['[', ']']).to_string()
}

#[test]
fn dates_take_their_picture() {
    assert_eq!(one("DATE \\@ \"d MMMM yyyy\"", "1 May 2001"), "2 January 2027");
    assert_eq!(one("DATE \\@ \"dddd, MMM dd, yy\" \\* MERGEFORMAT", "Mon, May 01, 01"), "Saturday, Jan 02, 27");
    assert_eq!(one("TIME \\@ \"HH:mm:ss\"", "1"), "15:04:05");
    assert_eq!(one("TIME \\@ \"h:mm am/pm\"", "1"), "3:04 PM");
    assert_eq!(one("DATE \\@ \"yyyy'T'M\"", "1"), "2027T1");
    assert_eq!(one("DATE", "1/5/2001"), "02/01/2027");
    assert_eq!(one("TIME", "1:00"), "3:04 PM");
    // In another language (the app knows its names), in another calendar, or locked: as it is.
    assert_eq!(one("DATE \\@ \"d MMMM yyyy\"", "1 Mai 2001"), "1 Mai 2001");
    assert_eq!(one("DATE \\h", "x"), "x");
    let mut r = f("DATE", "old");
    let c = r.code.clone().unwrap();
    r.code = Some(Arc::new(Code { xml: c.xml.replace("\"begin\"", "\"begin\" w:fldLock=\"1\""), ..(*c).clone() }));
    assert_eq!(updated(vec![p(vec![r])]), ["old"]);
}

#[test]
fn a_date_in_the_language_of_the_app() {
    let mut e = WordEdit::new(Doc::new(vec![p(vec![f("DATE \\@ \"d MMMM yyyy\"", "1 Mai 2001")])], Looks::default_looks()));
    let months: Vec<String> = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"].map(String::from).to_vec();
    e.update_fields(&Facts { months, ..facts() });
    assert_eq!(e.doc.paras[0].text(), "2 Januar 2027");
}

#[test]
fn pages_names_and_counts() {
    assert_eq!(one("NUMPAGES", "9"), "5");
    assert_eq!(one("PAGE \\* ROMAN", "9"), "I");
    assert_eq!(one("FILENAME \\* MERGEFORMAT", "old.docx"), "Report.docx");
    assert_eq!(one("FILENAME \\p", "C:\\old.docx"), "C:\\old.docx");
    assert_eq!(updated(vec![p(vec![t("One two ")]), p(vec![f("NUMWORDS", "0")])])[1], "3");
    let l = updated(vec![p(vec![t("See "), f("PAGEREF _Ref1 \\h", "9"), t(", "), f("REF _Ref1 \\h", "old"), t(", "), f("REF gone", "as it is"), t(", "), f("_Ref1 \\* Upper", "x")]), p(vec![]), p(vec![]), p(vec![t("The "), mark("Big ", "_Ref1"), mark("house", "_Ref1")])]);
    assert_eq!(l[0], "See 3, Big house, as it is, BIG HOUSE");
}

#[test]
fn figures_count_again() {
    let cap = |kind: &str, sw: &str| p(vec![t(kind), t(" "), f(&format!("SEQ {kind} {sw}"), "7"), t(": text")]);
    let l = updated(vec![cap("Figure", "\\* ARABIC"), cap("Table", "\\* ROMAN"), cap("Figure", "\\* ARABIC"), cap("Figure", "\\c"), cap("Figure", "\\r 10"), cap("figure", "\\n \\* alphabetic"), cap("Table", "")]);
    assert_eq!(l, ["Figure 1: text", "Table I: text", "Figure 2: text", "Figure 2: text", "Figure 10: text", "figure k: text", "Table 2: text"]);
    // A reference to a number that moves shows the new number.
    let l = updated(vec![p(vec![t("See "), f("REF n \\h", "9")]), p(vec![Run { marks: Some(Arc::new(vec!["n".into()])), ..f("SEQ Figure", "9") }])]);
    assert_eq!(l, ["See 1", "1"]);
}

fn sheet(cells: &[&[&str]], formulas: &[(u32, u32, &str)]) -> Vec<Vec<String>> {
    let mut table = Table::new(cells.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect(), true, None);
    for &(r, c, x) in formulas {
        table.rich.push(((r, c), vec![p(vec![f(x, &cells[r as usize][c as usize])])]));
    }
    let mut para = p(vec![]);
    para.table = Some(table);
    let mut e = WordEdit::new(Doc::new(vec![p(vec![]), para, p(vec![])], Looks::default_looks()));
    e.update_fields(&facts());
    e.doc.paras[1].table.as_ref().unwrap().rows.clone()
}

#[test]
fn tables_calculate() {
    let l = sheet(
        &[&["Item", "Qty", "Price", "Total"], &["Pen", "2", "$1.50", "?"], &["Book", "3", "$1,200.00", "?"], &["", "?", "?", "?"]],
        &[(1, 3, "=B2*C2 \\# \"#,##0.00\""), (2, 3, "=PRODUCT(LEFT)"), (3, 1, "=SUM(ABOVE)"), (3, 2, "=MAX(C2:C3)"), (3, 3, "=SUM(ABOVE) \\# \"$#,##0.0\"")],
    );
    assert_eq!(l, [vec!["Item", "Qty", "Price", "Total"], vec!["Pen", "2", "$1.50", "3.00"], vec!["Book", "3", "$1,200.00", "$3,600.00"], vec!["", "5", "$1,200.00", "$3,603.0"]]);
    let l = sheet(&[&["10", "4", "?", "?", "?", "?"], &["(5)", "x", "?", "?", "?", "?"]], &[(0, 2, "=A1/3"), (0, 3, "=IF(A1>B1;1;0)"), (0, 4, "=ROUND(AVERAGE(A1,B1),0)"), (0, 5, "=COUNT(A1:B2)"), (1, 2, "=A2+1"), (1, 3, "=(2+3)*2^2-10%"), (1, 4, "=A1/0"), (1, 5, "=NOTHING(1)")]);
    assert_eq!(l, [["10", "4", "3.33", "1", "7", "3"], ["(5)", "x", "-4", "19.9", "?", "?"]]);
}

#[test]
fn calculations_as_word_does_them() {
    // Beside the cell: empty cells do not count; then up to a text or an empty cell. 400% is 4.
    let l = sheet(
        &[&["1", "?", "2", "3"], &["400%", "?", "?", "5"], &["6", "7", "?", "8"], &["", "text", "", ""], &["", "1000", "", "?"], &["", "", "", "?"]],
        &[(0, 1, "=average( below )"), (1, 1, "=AVERAGE(LEFT)"), (1, 2, "=AVERAGE(RIGHT)"), (2, 2, "=AVERAGE(ABOVE)"), (4, 3, "=AVERAGE(ABOVE)"), (5, 3, "=SUM(LEFT)")],
    );
    assert_eq!([&l[0][1], &l[1][1], &l[1][2], &l[2][2], &l[4][3], &l[5][3]], ["5.5", "4", "5", "3.5", "5.33", "0"]);
    // A cell that waits for a cell after it.
    let l = sheet(&[&["?", "?", "?", "1"]], &[(0, 0, "=B1+1"), (0, 1, "=C1+1"), (0, 2, "=D1+1")]);
    assert_eq!(l[0], ["4", "3", "2", "1"]);
    // Numbers with a comma for the decimals.
    assert_eq!(sheet(&[&["5", "4", "3,3"]], &[(0, 2, "=AVERAGE(LEFT)")])[0][2], "4,5");
    assert_eq!(sheet(&[&["6.12345", "?"]], &[(0, 1, "=INT(A1)")])[0][1], "6");
    let l = sheet(&[&["2,345", "?", "?", "?"]], &[(0, 1, "=ROUND(2,345;1)"), (0, 2, "=ROUND(A1;2)"), (0, 3, "=A1*10,1")]);
    assert_eq!(l[0][1..], ["2,3", "2,35", "23,685"]);
}

#[test]
fn pictures_of_numbers() {
    let w = |p: &str| one(&format!("=50*40 \\# \"{p}\""), "");
    assert_eq!(["#,##0.00", "# ##0,00", "# ##0,00 Ft;(# ##0,00 Ft)", "0%", "0,00", "0,00%", "$#,##0", "+0", "0 'x0'", "000000"].map(w), ["2,000.00", "2\u{a0}000,00", "2\u{a0}000,00 Ft", "2000%", "2000,00", "2000,00%", "$2,000", "+2000", "2000 x0", "002000"]);
    let m = |p: &str| one(&format!("=-1234.5 \\# \"{p}\""), "");
    assert_eq!(["#,##0.00;(#,##0.00)", "$0.0", "-0.0#", "0;0;'none'"].map(m), ["(1,234.50)", "-$1234.5", "-1234.5", "1235"]);
    assert_eq!(one("=0 \\# \"0;0;'none'\"", "x"), "none");
    assert_eq!(one("TIME \\@ \"dd\\/MM\\ H:mm AM/PM\"", "1"), "02/01 15:04 PM");
}

#[test]
fn numbers_in_words() {
    let w = |s: &str| one(&format!("=1234 {s}"), "");
    assert_eq!([w("\\* CardText"), w("\\* Ordinal"), w("\\* OrdText"), w("\\* Hex"), w("\\* CardText \\* Caps")], ["one thousand two hundred thirty-four", "1234th", "one thousand two hundred thirty-fourth", "4D2", "One Thousand Two Hundred Thirty-Four"]);
    assert_eq!(one("=14.55 \\* DollarText", ""), "fourteen and 55/100");
}

#[test]
fn one_undo_takes_all_back_and_the_field_stays() {
    let bold = Run { b: true, ..f("NUMPAGES", "9") };
    let mut e = WordEdit::new(Doc::new(vec![p(vec![t("Of "), bold]), p(vec![f("PAGE", "9")])], Looks::default_looks()));
    assert_eq!(e.update_fields(&facts()), 2);
    assert_eq!(e.update_fields(&facts()), 0);
    assert!(e.doc.paras[0].runs[1].b && e.doc.paras[0].runs[1].code.is_some());
    let back = docx::read_whole(&docx::write(&e.doc), false, true).unwrap();
    assert_eq!((back.paras[0].text(), back.paras[0].runs[1].code.as_ref().unwrap().name()), ("Of 5".to_string(), "NUMPAGES".to_string()));
    e.undo();
    assert_eq!((e.doc.paras[0].text(), e.doc.paras[1].text()), ("Of 9".into(), "9".into()));
    assert!(!e.undo());
}

/// Word shows the date of today when a file opens; the other fields wait for "Update fields".
#[test]
fn dates_are_new_when_a_file_opens() {
    let mut e = WordEdit::new(Doc::new(vec![p(vec![f("DATE \\@ \"yyyy\"", "2001"), t(" "), f("NUMPAGES", "9")])], Looks::default_looks()));
    assert_eq!(e.update_dates(&facts()), 1);
    assert_eq!(e.doc.paras[0].text(), "2027 9");
    assert!(!e.undo());
}

#[test]
fn fields_of_odt_files() {
    let o = |xml: &str, old: &str| Run { field: Some(Arc::new(Equation { text: old.into(), xml: xml.into() })), ..Run::plain(old) };
    let l = updated(vec![
        p(vec![t("Page "), o("<text:page-number text:select-page=\"current\">9</text:page-number>", "9"), t(" of "), o("<text:page-count>9</text:page-count>", "9")]),
        p(vec![t("Table "), o("<text:sequence text:ref-name=\"refTable0\" text:name=\"Table\" text:formula=\"ooow:Table+1\">8</text:sequence>", "8")]),
        p(vec![t("Table "), o("<text:sequence text:ref-name=\"refTable1\" text:name=\"Table\" text:formula=\"ooow:Table+1\">9</text:sequence>", "9")]),
        p(vec![o("<text:date text:fixed=\"true\" text:date-value=\"2001-01-01\">1 May</text:date>", "1 May")]),
    ]);
    assert_eq!(l, ["Page 1 of 5", "Table 1", "Table 2", "1 May"]);
}
