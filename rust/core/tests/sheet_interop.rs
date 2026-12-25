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

// ------------------------------------------------------------------ number formats

#[test]
fn custom_formats_show_as_in_excel_and_libreoffice() {
    use documents_core::numfmt::fmt_custom as f;
    for (v, code, want) in [
        // Fractions with a fixed denominator, engineering notation, literal text between placeholders.
        (0.375, "# ?/8", "3/8"),
        (2.0, "# ?/?", "2"),
        (-1.5, "# ?/?", "-1 1/2"),
        (12345.0, "##0.0E+0", "12.3E+3"),
        (1234.0, "0.0000E+00", "1.2340E+03"),
        (0.05, "0.0\"x\"", "0.1x"),
        // Two sections: the second writes its own sign, with or without conditions.
        (-5.0, "0;(0)", "(5)"),
        (-5.0, "[>=0]0;(0)", "(5)"),
        (-5.0, "[>100]0;0", "-5"),
        (-5.0, "[>=1000]0.0,\"K\";0", "-5"),
        (0.0, "[>0]\"up\";[<0]\"down\";\"same\"", "same"),
        (5.0, "[=1]\"one\";[=2]\"two\";0", "5"),
        (7.0, "0;-0;0;@", "7"),
        (7.0, ";;;", ""),
        (7.0, "0;@", "7"),
        // Elapsed time below zero; parts of a second.
        (-0.25, "[h]:mm", "-6:00"),
        (0.5 + 0.12345 / 86400.0, "hh:mm:ss.00", "12:00:00.12"),
        (0.75, "h AM/PM \"and\" mm", "6 PM and 00"),
        // Names in the language of the format.
        (46402.0, "[$-407]dddd, d. mmmm yyyy", "Freitag, 15. Januar 2027"),
        (46402.0, "[$-40C]ddd d mmm yy", "ven. 15 janv. 27"),
        (46402.0, "[$-419]d mmmm yyyy", "15 января 2027"),
        (46402.0, "[$-419]mmmm", "Январь"),
        (46402.0, "[$-F800]dddd, mmmm dd, yyyy", "Friday, January 15, 2027"),
        (46402.0, "[$-107041E]d/m/yyyy", "15/1/2570"),
        (46402.0, "d/m/bbbb", "15/1/2570"),
        (46402.0, "[$-411]ggge\"年\"m\"月\"d\"日\"", "令和9年1月15日"),
        (32000.0, "[$-411]ge.m.d", "S62.8.11"),
        (46402.0, "e", "2027"),
        (1234.5, "[$€-407] #,##0.00", "€ 1,234.50"),
        (1234.5, "#,##0.00 [$zł-415]", "1,234.50 zł"),
        // Quarters and weeks (from OpenDocument files).
        (46402.0, "Q yyyy", "Q1 2027"),
        (46402.0, "WW", "2"),
    ] {
        assert_eq!(f(v, code), want, "{v} as {code}");
    }
}

#[test]
fn a_custom_format_changes_text_and_gives_a_colour() {
    use documents_core::numfmt::{shown_custom, shown_custom_text};
    assert_eq!(shown_custom_text("Ada", "0;-0;0;\"Dear \"@").text, "Dear Ada");
    assert_eq!(shown_custom_text("Ada", "\"Dear \"@").text, "Dear Ada");
    assert_eq!(shown_custom_text("Ada", "0;@\"!\"").text, "Ada!");
    assert_eq!(shown_custom_text("Ada", ";;;").text, "");
    assert_eq!(shown_custom_text("Ada", "0.00").text, "Ada");
    assert_eq!(shown_custom(-2.0, "0;[Red]-0").color, Some(0xFF0000));
    assert_eq!(shown_custom(2.0, "0;[Red]-0").color, None);
    assert_eq!(shown_custom(2.0, "[Color10]0").color, Some(0x008000));
    assert_eq!(shown_custom_text("x", "0;0;0;[Blue]@").color, Some(0x0000FF));
}

#[test]
fn a_number_as_text_in_a_formula_has_fifteen_digits() {
    use documents_core::numfmt::fmt_full as f;
    for (v, want) in [
        (1.0 / 3.0, "0.333333333333333"),
        (-1.0 / 7.0, "-0.142857142857143"),
        (0.1 + 0.2, "0.3"),
        (1234567890123.45678, "1234567890123.46"),
        (0.00001234, "0.00001234"),
        (1e-10, "0.0000000001"),
        (1.0 / 3.0 * 1e-9, "3.33333333333333E-10"),
        (1e16, "10000000000000000"),
        (1e20, "100000000000000000000"),
        (1.5e22, "1.5E+22"),
        (-0.0, "0"),
    ] {
        assert_eq!(f(v), want);
    }
}

#[test]
fn cells_without_a_style_take_the_one_of_their_row_or_column() {
    let styles = r##"<number:percentage-style style:name="N9"><number:number number:decimal-places="0" number:min-integer-digits="1"/><number:text>%</number:text></number:percentage-style>
<number:number-style style:name="N8P0"><number:number number:decimal-places="1" number:min-integer-digits="1"/></number:number-style>
<number:number-style style:name="N8"><style:text-properties fo:color="#ff0000"/><number:text>(</number:text><number:number number:decimal-places="1" number:min-integer-digits="1"/><number:text>)</number:text><style:map style:condition="value()&gt;=0" style:apply-style-name="N8P0"/></number:number-style>
<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N9"/>
<style:style style:name="ce2" style:family="table-cell" style:data-style-name="N8"/>
<style:style style:name="ce3" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style>"##;
    let table = r#"<table:table table:name="S"><table:table-column table:default-cell-style-name="ce1"/><table:table-column table:number-columns-repeated="2" table:default-cell-style-name="ce2"/>
<table:table-row><table:table-cell table:number-columns-repeated="4" office:value-type="float" office:value="-0.25"/></table:table-row>
<table:table-row table:default-cell-style-name="ce3"><table:table-cell office:value-type="float" office:value="0.5"/><table:table-cell table:style-name="ce2" office:value-type="float" office:value="0.5"/></table:table-row>
<table:table-row><table:table-cell office:value-type="time" office:time-value="-PT36H30M0S"/></table:table-row></table:table>"#;
    let wb = documents_core::ods::read(&ods_file(styles, table)).unwrap();
    let s = &wb.sheets[0];
    let shown: Vec<String> = (0..4).map(|c| s.shown(0, c)).collect();
    assert_eq!(shown, ["-25%", "(0.3)", "(0.3)", "-0.25"]);
    assert!(s.fmt_of(1, 0).bold && s.shown(1, 0) == "0.5" && s.shown(1, 1) == "0.5");
    assert_eq!(s.raw(2, 0), "-1.5208333333333333");
}
