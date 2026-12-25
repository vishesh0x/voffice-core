//! Sheet files as other programs write them, mostly LibreOffice Calc and Excel: number formats, formulas, arrays, long runs.
//! The files here are small copies of what those programs write, made by hand for these tests.

use documents_core::{ods, parse_ref, Sheet};
use std::io::Write;

const OPEN: &str = r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" office:version="1.3">"#;

fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// An .ods package with these automatic styles and tables.
fn ods_file(styles: &str, tables: &str) -> Vec<u8> {
    let content = format!("{OPEN}<office:automatic-styles>{styles}</office:automatic-styles><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>");
    zipped(&[("mimetype", "application/vnd.oasis.opendocument.spreadsheet"), ("content.xml", &content)])
}

fn at(r: &str) -> (u32, u32) {
    parse_ref(r).unwrap()
}

fn raw(s: &Sheet, r: &str) -> String {
    s.raw(at(r).0, at(r).1)
}

#[test]
fn long_runs_of_equal_rows_and_columns_are_all_read() {
    let t = r#"<table:table table:name="A">
<table:table-row table:number-rows-repeated="23000"><table:table-cell office:value-type="string"><text:p>row</text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell table:number-columns-repeated="300" office:value-type="float" office:value="7"><text:p>7</text:p></table:table-cell></table:table-row>
</table:table>"#;
    let wb = ods::read(&ods_file("", t)).unwrap();
    let s = &wb.sheets[0];
    assert_eq!((raw(s, "A1"), raw(s, "A501"), raw(s, "A23000")), ("row".into(), "row".into(), "row".into()));
    assert_eq!((s.raw(23000, 64), s.raw(23000, 299), s.raw(23000, 300)), ("7".into(), "7".into(), String::new()));
    // The same rows after a save.
    let again = ods::read(&ods::write(&wb).unwrap()).unwrap();
    assert_eq!((raw(&again.sheets[0], "A23000"), again.sheets[0].raw(23000, 299)), ("row".into(), "7".into()));
}

#[test]
fn a_run_that_asks_for_billions_of_cells_is_refused() {
    let t = r#"<table:table table:name="A"><table:table-row table:number-rows-repeated="1048576"><table:table-cell table:number-columns-repeated="16384" office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"#;
    assert!(ods::read(&ods_file("", t)).err().unwrap().contains("too many"));
}
