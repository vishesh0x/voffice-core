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

/// An .xlsx package with one sheet, "S".
fn xlsx_file(sheet: &str, styles: &str) -> Vec<u8> {
    zipped(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
        ("xl/workbook.xml", r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="r1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/styles.xml", styles),
    ])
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
        (12.5, "000 ?/?", "012 1/2"),
        (1234.5, "#,##0 ?/?", "1,234 1/2"),
        (0.25, "000 ?/?", "000 1/4"),
        (1.0 / 3.0, "0.000000000000000000", "0.333333333333333000"),
        (1234.0, "??0E+00", "  1E+03"),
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

#[test]
fn cells_of_old_excel_files_keep_their_look() {
    // Made for this test: fonts, fills, borders, alignment and custom number formats.
    let bytes = std::fs::read(format!("{}/tests/fixtures/corpus/looks.xls", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let s = &documents_core::legacy::read_xls(&bytes).unwrap()[0];
    let f = |r, c| s.fmt_of(r, c);
    assert!(f(0, 0).bold && f(0, 0).size == 28 && f(0, 0).color == 0xFFFF_0000 && f(0, 0).fill == 0xFFFF_FF00);
    assert_eq!((s.shown(0, 1), s.shown(1, 0), s.shown(1, 1)), ("€ 1,234.50".into(), "15 Mar 2023, 6:00 PM".into(), "6.6%".into()));
    assert!(f(2, 0).wrap && f(2, 0).align == 2 && f(2, 0).valign == 1);
    assert!(f(2, 1).italic && f(2, 1).underline && f(2, 1).rotation == 45 && s.shown(2, 1) == "7 pcs");
    // An empty cell with a fill and borders.
    assert_eq!((f(2, 2).fill, f(2, 2).border[0].style, f(2, 2).border[3]), (0xFF99_CC00, 1, documents_core::sheet::Border { style: 4, color: 0xFF00_00FF }));
    assert!(f(3, 0).unlocked && s.shown(3, 0) == "2 1/2");
    // A plain cell has no look of its own.
    assert!(!f(1, 0).unlocked && f(1, 0).fill == 0 && f(1, 0).size == 0);
}

#[test]
fn colour_numbers_and_pattern_fills_of_xlsx_files() {
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1"><v>1</v></c><c r="B1" s="2"><v>45000</v></c></row></sheetData></worksheet>"#;
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/></font><font><sz val="11"/><color indexed="10"/></font></fonts>
<fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor indexed="13"/><bgColor indexed="64"/></patternFill></fill>
<fill><patternFill patternType="mediumGray"><fgColor rgb="FF0000FF"/><bgColor rgb="FFFFFFFF"/></patternFill></fill></fills>
<cellXfs count="3"><xf/><xf fontId="1" fillId="2"/><xf fillId="3" numFmtId="15"/></cellXfs></styleSheet>"#;
    let wb = documents_core::xlsx::read(&xlsx_file(sheet, styles)).unwrap();
    let s = &wb.sheets[0];
    assert_eq!((s.fmt_of(0, 0).color, s.fmt_of(0, 0).fill), (0xFFFF_0000, 0xFFFF_FF00));
    assert_eq!(s.fmt_of(0, 1).fill, 0xFF7F_7FFF);
    assert_eq!(s.shown(0, 1), "15-Mar-23");
}

#[test]
fn quarters_and_weeks_do_not_break_an_xlsx_file() {
    let mut wb = ods::read(&ods_file("", "")).unwrap();
    let mut s = Sheet::named("S");
    s.set(0, 0, "45000");
    s.set_fmt(0, 0, documents_core::CellFmt { num: 16, ..Default::default() });
    s.num_fmt_text.insert((0, 0), "Q yyyy \"Q\"".into());
    wb.sheets = vec![s];
    // Excel has no code for a quarter and calls a file with one damaged: the letter goes in quotes.
    let again = documents_core::xlsx::read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
    assert_eq!(again.sheets[0].num_fmt_text[&(0, 0)], "\"Q\" yyyy \"Q\"");
}

// ------------------------------------------------------------------ array formulas

fn shown(s: &Sheet, r: &str) -> String {
    s.shown(at(r).0, at(r).1)
}

/// The text of one part of a package.
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut t = String::new();
    std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut t).unwrap();
    t
}

const PLAIN_STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="1"><xf/></cellXfs></styleSheet>"#;

fn xlsx_rows(rows: &str) -> Vec<u8> {
    xlsx_file(&format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#), PLAIN_STYLES)
}

#[test]
fn array_formulas_of_xlsx_files_fill_their_range() {
    let bytes = xlsx_rows(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="C1"><v>3</v></c><c r="E1"><f t="array" ref="E1:E3">TRANSPOSE(A1:C1)</f><v>1</v></c><c r="F1" cm="1"><f t="array" ref="F1:F2">_xlfn.SEQUENCE(2)</f><v>1</v></c><c r="G1"><f t="array" ref="G1">SUM(A1:C1*A1:C1)</f><v>14</v></c></row>
<row r="2"><c r="A2"><f>A1:C1*10</f><v>10</v></c><c r="B2"><f>SUM(A1:C1*10)</f><v>20</v></c><c r="E2"><v>2</v></c><c r="F2"><v>2</v></c><c r="H2"><f t="array" ref="H2:H4">NOSUCH(A1)</f><v>7</v></c></row>
<row r="3"><c r="E3"><v>3</v></c><c r="H3"><v>8</v></c></row><row r="4"><c r="H4" t="str"><v>end</v></c></row>"#,
    );
    let wb = documents_core::xlsx::read(&bytes).unwrap();
    let check = |s: &Sheet, plain: &str| {
        assert_eq!((shown(s, "E1"), shown(s, "E2"), shown(s, "E3")), ("1".into(), "2".into(), "3".into()));
        assert_eq!((shown(s, "F1"), shown(s, "F2"), shown(s, "G1")), ("1".into(), "2".into(), "14".into()));
        assert_eq!((raw(s, "E2"), raw(s, "F2")), (String::new(), String::new()));
        // A plain formula takes the cell in its own column.
        assert_eq!((shown(s, "A2"), shown(s, "B2"), raw(s, "A2")), ("10".into(), "20".into(), plain.to_string()));
        // What the file has shows while the function is not known.
        assert_eq!((shown(s, "H2"), shown(s, "H3"), shown(s, "H4")), ("7".into(), "8".into(), "end".into()));
    };
    check(&wb.sheets[0], "=@A1:C1*10");
    let saved = documents_core::xlsx::write(&wb).unwrap();
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<c r="E1"><f t="array" ref="E1:E3">TRANSPOSE(A1:C1)</f><v>1</v></c>"#), "{xml}");
    assert!(xml.contains(r#"<c r="F1" cm="1"><f t="array" ref="F1:F2">_xlfn.SEQUENCE(2)</f><v>1</v></c>"#), "{xml}");
    assert!(xml.contains(r#"<c r="A2"><f>A1:C1*10</f><v>10</v></c>"#) && xml.contains(r#"<c r="E2"><v>2</v></c>"#), "{xml}");
    assert!(part(&saved, "xl/metadata.xml").contains("fDynamic=\"1\"") && part(&saved, "[Content_Types].xml").contains("sheetMetadata"));
    check(&documents_core::xlsx::read(&saved).unwrap().sheets[0], "=@A1:C1*10");
    // The same through an .ods file; there every array has a fixed size.
    let ods = ods::write(&wb).unwrap();
    let xml = part(&ods, "content.xml");
    assert!(xml.contains(r#"table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="3" table:formula="of:=TRANSPOSE([.A1:.C1])""#), "{xml}");
    assert!(xml.contains(r#"table:formula="of:=[.A1:.C1]*10""#), "{xml}");
    check(&ods::read(&ods).unwrap().sheets[0], "=@A1:C1*10");
}

#[test]
fn a_fixed_array_keeps_its_size_and_goes_with_its_formula() {
    let mut s = documents_core::xlsx::read(&xlsx_rows(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="D1"><f t="array" ref="D1:E3">A1:B1*2</f><v>2</v></c><c r="E1"><v>4</v></c><c r="G1"><f t="array" ref="G1:G3">NOSUCH(1)</f><v>5</v></c></row><row r="2"><c r="G2"><v>6</v></c></row>"#,
    ))
    .unwrap()
    .sheets
    .remove(0);
    // One row repeats over the rows of the array.
    assert_eq!((shown(&s, "D1"), shown(&s, "E3")), ("2".into(), "4".into()));
    s.set(0, 0, "10");
    assert_eq!(shown(&s, "D3"), "20");
    // Without its formula, nothing of the array is left.
    s.set(0, 3, "");
    s.set(0, 6, "x");
    assert_eq!((shown(&s, "E1"), shown(&s, "D3"), shown(&s, "G2")), (String::new(), String::new(), String::new()));
}

#[test]
fn a_time_of_day_stays_in_an_ods_file() {
    let mut s = Sheet::named("S");
    for (c, (v, num)) in [("45000.75", 5), ("1.5", 8), ("-0.25", 8), ("45000.520833333336", 9), ("0.00001", 8)].into_iter().enumerate() {
        s.set(0, c as u32, v);
        s.set_fmt(0, c as u32, documents_core::CellFmt { num, ..Default::default() });
    }
    let mut wb = ods::read(&ods_file("", "")).unwrap();
    wb.sheets = vec![s];
    let again = ods::read(&ods::write(&wb).unwrap()).unwrap();
    let near = |c: u32, want: f64| (again.sheets[0].raw(0, c).parse::<f64>().unwrap() - want).abs() < 1e-8;
    assert!(near(0, 45000.75) && near(1, 1.5) && near(2, -0.25) && near(3, 45000.520833333336) && near(4, 0.00001));
}
