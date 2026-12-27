//! Mail merge: a letter with fields, and a list of records.

use documents_core::doc::{Doc, Looks, PStyle, Para, Run, Table};
use documents_core::office_more::{merge_doc, merge_file_names, merge_sheet};

fn records(l: &[&str]) -> Vec<Vec<(String, String)>> {
    l.iter().map(|n| vec![("Name".to_string(), n.to_string())]).collect()
}

fn letter() -> Doc {
    let mut t = Table::new(vec![vec!["For «Name»".into()]], true, None);
    let bold = Run { b: true, ..Run::plain("«Name»") };
    t.rich = vec![((0, 0), vec![Para { runs: vec![Run::plain("For "), bold], ..Para::default() }])];
    Doc::new(vec![Para::text_para(PStyle::Body, "Dear «name»,"), Para { table: Some(t), ..Para::default() }, Para::text_para(PStyle::Body, "Bye «Other»")], Looks::default_looks())
}

#[test]
fn each_record_gets_a_copy_with_all_formats() {
    let out = merge_doc(&letter(), &records(&["Ada", "Bo"]));
    let texts: Vec<String> = out.paras.iter().filter(|p| !p.is_block()).map(|p| p.text()).collect();
    assert_eq!(texts, ["Dear Ada,", "Bye «Other»", "Dear Bo,", "Bye «Other»"]);
    assert!(out.paras[3].page_break && !out.paras[0].page_break);
    let t = out.paras[4].table.as_ref().unwrap();
    assert_eq!(t.rows[0][0], "For Bo");
    let cell = &t.rich[0].1[0].runs;
    assert_eq!((cell[1].text.as_str(), cell[1].b), ("Bo", true));
}

#[test]
fn a_field_in_the_header_gives_each_copy_a_header_of_its_own() {
    let mut d = letter();
    d.header = "To «Name»".into();
    let out = merge_doc(&d, &records(&["Ada", "Bo", "Cy"]));
    assert_eq!(out.header, "To Ada");
    assert_eq!(out.sections.iter().map(|s| s.header.as_str()).collect::<Vec<_>>(), ["To Bo", "To Cy"]);
    assert_eq!(out.paras.iter().filter(|p| p.section_break).count(), 2);
    // Each letter starts on a new page, also in an app that shows no sections.
    let starts: Vec<String> = out.paras.iter().filter(|p| p.page_break).map(|p| p.text()).collect();
    assert_eq!(starts, ["Dear Bo,", "Dear Cy,"]);
    // The same after a save as a Word file.
    let back = documents_core::doc::docx::read(&documents_core::doc::docx::write(&out), false, true).unwrap();
    assert_eq!((back.header.as_str(), back.sections.len()), ("To Ada", 2));
    assert_eq!(back.sections[1].header, "To Cy");
}

#[test]
fn a_list_gives_names_and_records() {
    let csv = "Customers\n\nName,City,Name\nAda,London,x\n,,\nBo,Paris,y\n";
    let w = documents_core::file::workbook::Workbook::read(csv.as_bytes(), "csv").unwrap();
    let (names, rows) = merge_sheet(&w, 0);
    assert_eq!(names, ["Name", "City", "Name (2)"]);
    assert_eq!(rows, [["Ada", "London", "x"], ["Bo", "Paris", "y"]]);
    assert_eq!(merge_file_names("Letter", &names, &rows, Some("City")), ["Letter London", "Letter Paris"]);
    let same = vec![vec!["a/b".to_string()], vec!["A b".to_string()], vec![String::new()]];
    assert_eq!(merge_file_names("L", &["N".into()], &same, Some("N")), ["L a b", "L A b 2", "L 3"]);
}
