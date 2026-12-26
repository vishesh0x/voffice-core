use documents_core::ods::{self, from_odf_formula, to_odf_formula};
use documents_core::xlsx::Workbook;
use documents_core::{parse_ref, CellFmt, Sheet, Value};
use std::io::{Read, Write};

fn put(sh: &mut Sheet, r: &str, v: &str) {
    let (row, col) = parse_ref(r).unwrap();
    sh.set(row, col, v);
}
fn cell(sh: &Sheet, r: &str) -> String {
    let (row, col) = parse_ref(r).unwrap();
    sh.raw(row, col)
}
fn fmt(sh: &Sheet, r: &str) -> CellFmt {
    let (row, col) = parse_ref(r).unwrap();
    sh.fmt_of(row, col)
}

/// A package written the way LibreOffice does: automatic styles, repeated rows and cells, covered cells, spans.
fn build_content(content: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("mimetype", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.spreadsheet").unwrap();
    z.start_file("content.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(content.as_bytes()).unwrap();
    z.finish().unwrap().into_inner()
}

const OPEN: &str = r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" office:version="1.2">"#;

#[test]
fn formula_conversion() {
    assert_eq!(from_odf_formula("of:=SUM([.A1:.B2];1)"), "=SUM(A1:B2,1)");
    assert_eq!(from_odf_formula("of:=[.$A$1]*2"), "=$A$1*2");
    assert_eq!(from_odf_formula("oooc:=[.A1]+[.B1]"), "=A1+B1");
    assert_eq!(from_odf_formula("of:=IF([.A1]>0;\"a;b\";\"[.x]\")"), "=IF(A1>0,\"a;b\",\"[.x]\")");
    assert_eq!(to_odf_formula("=SUM(A1:B2,1)"), "of:=SUM([.A1:.B2];1)");
    assert_eq!(to_odf_formula("=$A$1*LOG10(B2)"), "of:=[.$A$1]*LOG10([.B2])");
    assert_eq!(to_odf_formula("=IF(A1>0,\"A1,B2\",\"\")"), "of:=IF([.A1]>0;\"A1,B2\";\"\")");
    assert_eq!(to_odf_formula("=A1:B"), "of:=[.A1]:B");
    for f in ["=SUM(A1:B2,1)", "=$A$1*LOG10(B2)", "=IF(A1>0,\"A1,B2\",\"\")", "=A1+B1*C10"] {
        assert_eq!(from_odf_formula(&to_odf_formula(f)), f);
    }
}

#[test]
fn round_trip_values_formulas_and_text() {
    let mut a = Sheet::named("Data & <more>");
    put(&mut a, "A1", "Name");
    put(&mut a, "B1", "Qty");
    put(&mut a, "A2", "Pen & <Ink> \"quoted\" é中");
    put(&mut a, "B2", "3");
    put(&mut a, "A3", "  padded  and   spaced ");
    put(&mut a, "B3", "=B2*2");
    put(&mut a, "C1", "TRUE");
    put(&mut a, "C2", "=B2>1");
    put(&mut a, "C3", "=\"x\"&\"y\"");
    put(&mut a, "D1", "=1/0");
    put(&mut a, "A5", "two\nlines\tand a tab");
    put(&mut a, "F9", "far away");
    let mut b = Sheet::named("Second");
    put(&mut b, "A1", "=SUM(1,2)");
    let bytes = ods::write(&Workbook { sheets: vec![a, b] }).unwrap();
    let wb = ods::read(&bytes).unwrap();
    assert_eq!(wb.sheets.len(), 2);
    assert_eq!(wb.sheets[0].name, "Data & <more>");
    let d = &wb.sheets[0];
    assert_eq!(cell(d, "A2"), "Pen & <Ink> \"quoted\" é中");
    assert_eq!(cell(d, "A3"), "  padded  and   spaced ");
    assert_eq!(cell(d, "A5"), "two\nlines\tand a tab");
    assert_eq!(cell(d, "B3"), "=B2*2");
    assert_eq!(cell(d, "C2"), "=B2>1");
    assert_eq!(cell(d, "C3"), "=\"x\"&\"y\"");
    assert_eq!(cell(d, "F9"), "far away");
    assert_eq!(cell(d, "E5"), "");
    assert_eq!(d.value(2, 1), Value::Number(6.0));
    assert_eq!(d.value(0, 2), Value::Bool(true));
    assert_eq!(cell(&wb.sheets[1], "A1"), "=SUM(1,2)");
}

#[test]
fn round_trip_formats() {
    let mut s = Sheet::named("F");
    put(&mut s, "A1", "0.256");
    s.set_fmt(0, 0, CellFmt { bold: true, italic: true, align: 2, num: 2, fill: 0xFFFFF3C4, underline: true, color: 0xFF0070C0, ..Default::default() });
    put(&mut s, "A2", "1234.5");
    s.set_fmt(1, 0, CellFmt { num: 4, ..Default::default() });
    put(&mut s, "A3", "1234.5");
    s.set_fmt(2, 0, CellFmt { num: 3, align: 3, ..Default::default() });
    put(&mut s, "A4", "2");
    s.set_fmt(3, 0, CellFmt { num: 1, align: 1, ..Default::default() });
    s.set_fmt(4, 2, CellFmt { fill: 0xFF00FF00, ..Default::default() }); // empty but filled
    let bytes = ods::write(&Workbook { sheets: vec![s] }).unwrap();
    let back = &ods::read(&bytes).unwrap().sheets[0];
    assert_eq!(fmt(back, "A1"), CellFmt { bold: true, italic: true, align: 2, num: 2, fill: 0xFFFFF3C4, underline: true, color: 0xFF0070C0, ..Default::default() });
    assert_eq!(fmt(back, "A2").num, 4);
    assert_eq!(fmt(back, "A3"), CellFmt { num: 3, align: 3, ..Default::default() });
    assert_eq!(fmt(back, "A4"), CellFmt { num: 1, align: 1, ..Default::default() });
    assert_eq!(fmt(back, "C5").fill, 0xFF00FF00);
    assert_eq!(back.shown(0, 0), "26%");
    assert_eq!(back.shown(1, 0), "1,234.50");
}

#[test]
fn package_layout() {
    let bytes = ods::write(&Workbook { sheets: vec![Sheet::new()] }).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(z.by_index(0).unwrap().name().unwrap(), "mimetype");
    let mut f = z.by_name("mimetype").unwrap();
    assert_eq!(f.compression(), zip::CompressionMethod::Stored);
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    assert_eq!(s, "application/vnd.oasis.opendocument.spreadsheet");
}

#[test]
fn empty_runs_are_written_compactly() {
    let mut s = Sheet::named("Sparse");
    put(&mut s, "A1", "top");
    put(&mut s, "J1000", "bottom");
    let bytes = ods::write(&Workbook { sheets: vec![s] }).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut xml = String::new();
    z.by_name("content.xml").unwrap().read_to_string(&mut xml).unwrap();
    assert!(xml.contains("table:number-rows-repeated=\"998\""));
    assert!(xml.contains("table:number-columns-repeated=\"9\""));
    assert!(xml.len() < 2000);
    let back = &ods::read(&bytes).unwrap().sheets[0];
    assert_eq!(cell(back, "A1"), "top");
    assert_eq!(cell(back, "J1000"), "bottom");
    assert_eq!(back.rows(), 1000);
}

#[test]
fn reads_what_libreoffice_writes() {
    let content = format!(
        r##"{OPEN}<office:automatic-styles>
<number:number-style style:name="N2"><number:number number:decimal-places="2" number:min-integer-digits="1"/></number:number-style>
<number:percentage-style style:name="N11"><number:number number:decimal-places="1"/><number:text>%</number:text></number:percentage-style>
<style:style style:name="ce1" style:family="table-cell" style:parent-style-name="Default" style:data-style-name="N2"/>
<style:style style:name="ce2" style:family="table-cell" style:parent-style-name="ce3" style:data-style-name="N11"/>
<style:style style:name="ce3" style:family="table-cell" style:parent-style-name="Default"><style:table-cell-properties fo:background-color="#ffff00"/><style:paragraph-properties fo:text-align="end"/><style:text-properties fo:font-weight="700" fo:font-style="italic"/></style:style>
<style:style style:name="ce4" style:family="table-cell"><style:table-cell-properties fo:background-color="transparent"/></style:style>
<style:style style:name="ta1" style:family="table"/>
</office:automatic-styles>
<office:body><office:spreadsheet>
<table:table table:name="Sheet1">
<table:table-column table:number-columns-repeated="3"/>
<table:table-row>
 <table:table-cell office:value-type="string" calcext:value-type="string"><text:p>Hello <text:span>bold</text:span> <text:s text:c="2"/>world<text:tab/>!<text:line-break/>x</text:p><text:p>second</text:p></table:table-cell>
 <table:table-cell table:style-name="ce1" office:value-type="float" office:value="3.14159"><text:p>3.14</text:p></table:table-cell>
 <table:table-cell table:style-name="ce2" table:formula="of:=[.B1]/100" office:value-type="percentage" office:value="0.0314159"><text:p>3.1%</text:p></table:table-cell>
</table:table-row>
<table:table-row table:number-rows-repeated="3">
 <table:table-cell table:number-columns-repeated="2" office:value-type="float" office:value="7"><text:p>7</text:p></table:table-cell>
 <table:covered-table-cell/>
 <table:table-cell office:value-type="boolean" office:boolean-value="true"><text:p>TRUE</text:p></table:table-cell>
</table:table-row>
<table:table-row table:number-rows-repeated="1048000"><table:table-cell table:number-columns-repeated="1024" table:style-name="ce3"/></table:table-row>
</table:table>
<table:table table:name="Dates"><table:table-header-rows><table:table-row>
 <table:table-cell office:value-type="date" office:date-value="2024-01-05"><text:p>01/05/24</text:p></table:table-cell>
 <table:table-cell office:value-type="string" office:string-value="from attr"><text:p>shown</text:p></table:table-cell>
 <table:table-cell office:value-type="currency" office:currency="USD" office:value="9.5"><text:p>$9.50</text:p></table:table-cell>
</table:table-row></table:table-header-rows></table:table>
</office:spreadsheet></office:body></office:document-content>"##
    )
    .replace("<office:document-content ", "<office:document-content xmlns:calcext=\"urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0\" ");
    let wb = ods::read(&build_content(&content)).unwrap();
    assert_eq!(wb.sheets.len(), 2);
    let s = &wb.sheets[0];
    assert_eq!(s.name, "Sheet1");
    assert_eq!(cell(s, "A1"), "Hello bold   world\t!\nx\nsecond");
    assert_eq!(cell(s, "B1"), "3.14159");
    assert_eq!(fmt(s, "B1").num, 1);
    assert_eq!(s.shown(0, 1), "3.14");
    assert_eq!(cell(s, "C1"), "=B1/100");
    assert_eq!(fmt(s, "C1"), CellFmt { bold: true, italic: true, align: 3, num: 16, fill: 0xFFFFFF00, ..Default::default() }); // 1-decimal percent is custom
    assert_eq!(s.num_fmt_text.get(&(0, 2)).map(String::as_str), Some("0.0%"));
    for r in ["A2", "B2", "A3", "B3", "A4", "B4"] {
        assert_eq!(cell(s, r), "7");
    }
    assert_eq!(cell(s, "C2"), "");
    assert_eq!(cell(s, "D2"), "TRUE");
    // The row-wide formatted run is a whole-row format: not expanded.
    assert_eq!(s.rows(), 4);
    assert_eq!(s.fmt_entries().iter().filter(|e| e.0 >= 4).count(), 0);
    let d = &wb.sheets[1];
    assert_eq!(cell(d, "A1"), "45296"); // a date is a day number with the Date format
    assert_eq!(fmt(d, "A1").num, 5);
    assert_eq!(d.shown(0, 0), "2024-01-05");
    assert_eq!(cell(d, "B1"), "from attr");
    assert_eq!(cell(d, "C1"), "9.5");
}

#[test]
fn rejects_non_ods_input() {
    assert!(ods::read(b"nope").is_err());
    let zip_without_content = build_content("<a/>");
    // content.xml exists but holds no spreadsheet: one empty sheet comes back.
    assert_eq!(ods::read(&zip_without_content).unwrap().sheets.len(), 1);
}

#[test]
fn dates_round_trip() {
    let mut wb = Workbook { sheets: vec![Sheet::named("D")] };
    let s = &mut wb.sheets[0];
    s.set(0, 0, "=DATE(2024,2,29)");
    s.set_fmt(0, 0, CellFmt { num: 5, ..Default::default() });
    assert_eq!(s.shown(0, 0), "2024-02-29");
    let back = ods::read(&ods::write(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[0].shown(0, 0), "2024-02-29");
    assert_eq!(back.sheets[0].fmt_of(0, 0).num, 5);
    let x = documents_core::xlsx::read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
    assert_eq!(x.sheets[0].shown(0, 0), "2024-02-29");
}

#[test]
fn declares_the_formula_namespace() {
    // table:formula="of:=..." needs xmlns:of on the root, or LibreOffice shows Err:510 for every formula.
    let mut wb = Workbook { sheets: vec![Sheet::named("F")] };
    wb.sheets[0].set(0, 0, "=1+2");
    let bytes = ods::write(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut c = String::new();
    z.by_name("content.xml").unwrap().read_to_string(&mut c).unwrap();
    assert!(c.contains("xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\""));
    assert!(c.contains("table:formula=\"of:=1+2\""));
}

#[test]
fn sheet_references_in_odf_formulas() {
    assert_eq!(to_odf_formula("=Sales!B2*2"), "of:=[$Sales.B2]*2");
    assert_eq!(to_odf_formula("=SUM('My data'!A1:B2)"), "of:=SUM([$'My data'.A1:.B2])");
    assert_eq!(from_odf_formula("of:=[$Sales.B2]*2"), "=Sales!B2*2");
    assert_eq!(from_odf_formula("of:=SUM([$'My data'.A1:.B2])"), "=SUM('My data'!A1:B2)");
    assert_eq!(from_odf_formula("of:=SUM([.A1:.B2];[Sheet2.C3])"), "=SUM(A1:B2,Sheet2!C3)");
    assert_eq!(from_odf_formula("of:=[$'It''s'.A1]"), "='It''s'!A1");
}

#[test]
fn values_from_other_sheets_are_written() {
    let mut wb = Workbook { sheets: vec![Sheet::named("Sales"), Sheet::named("Sum")] };
    wb.sheets[0].set(0, 0, "21");
    wb.sheets[1].set(0, 0, "=Sales!A1*2");
    assert_eq!(wb.sheets[1].value_in(0, 0, &wb.sheets), Value::Number(42.0));
    assert_eq!(wb.sheets[1].display(0, 0), "#REF!"); // alone, a sheet cannot see the others
    assert_eq!(wb.sheets[1].value_in(0, 0, &wb.sheets), Value::Number(42.0)); // and the cache knows the difference
    let back = ods::read(&ods::write(&wb).unwrap()).unwrap();
    assert_eq!(cell(&back.sheets[1], "A1"), "=Sales!A1*2");
    assert_eq!(back.sheets[1].value_in(0, 0, &back.sheets), Value::Number(42.0));
}

#[test]
fn column_widths_and_frozen_panes() {
    let mut wb = Workbook { sheets: vec![Sheet::named("W")] };
    let s = &mut wb.sheets[0];
    s.set(0, 0, "Name");
    s.set(0, 3, "Total");
    s.set_col_width(0, Some(24.5));
    s.set_col_width(3, Some(12.0));
    s.freeze_rows = 1;
    s.freeze_cols = 1;
    let x = documents_core::xlsx::read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
    assert_eq!(x.sheets[0].col_width_entries(), vec![(0, 24.5), (3, 12.0)]);
    assert_eq!((x.sheets[0].freeze_rows, x.sheets[0].freeze_cols), (1, 1));
    let o = ods::read(&ods::write(&wb).unwrap()).unwrap();
    assert_eq!((o.sheets[0].freeze_rows, o.sheets[0].freeze_cols), (1, 1));
    let w = o.sheets[0].col_width_entries();
    assert_eq!(w.len(), 2);
    assert!((w[0].1 - 24.5).abs() < 0.01 && (w[1].1 - 12.0).abs() < 0.01, "{w:?}");
    // Widths move with inserted columns
    let mut s2 = wb.sheets[0].clone();
    s2.insert_col(1);
    assert_eq!(s2.col_width_entries(), vec![(0, 24.5), (4, 12.0)]);
}

#[test]
fn every_chart_kind_round_trips_in_xlsx() {
    let mut wb = Workbook { sheets: vec![Sheet::named("C")] };
    let s = &mut wb.sheets[0];
    for (r, (a, b)) in [("Item", "Units"), ("A", "3"), ("B", "5"), ("C", "2")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    for kind in 0..=5u8 {
        s.charts.push(documents_core::ChartSpec { kind, r1: 0, c1: 0, r2: 3, c2: 1, header: true, title: format!("K{kind}"), ..Default::default() });
    }
    let back = documents_core::xlsx::read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[0].charts.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4, 5]);
}

#[test]
fn charts_round_trip_in_ods() {
    let mut wb = Workbook { sheets: vec![Sheet::named("My data")] };
    let s = &mut wb.sheets[0];
    for (r, (a, b, c)) in [("Item", "Q1", "Q2"), ("A", "3", "4"), ("B", "5", "1"), ("C", "2", "6")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
        s.set(r as u32, 2, c);
    }
    for kind in 0..=5u8 {
        s.charts.push(documents_core::ChartSpec { kind, r1: 0, c1: 0, r2: 3, c2: if kind == 2 || kind == 5 { 1 } else { 2 }, header: true, title: format!("K{kind}"), ..Default::default() });
    }
    let bytes = ods::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-ods-charts.ods"), &bytes).unwrap();
    let back = ods::read(&bytes).unwrap();
    assert_eq!(bare(&back.sheets[0].charts), bare(&wb.sheets[0].charts));
}

#[test]
fn autofilter_round_trips_in_xlsx() {
    let mut wb = Workbook { sheets: vec![Sheet::named("F")] };
    let s = &mut wb.sheets[0];
    for (r, (a, b)) in [("City", "Sales"), ("Pune", "3"), ("Delhi", "5"), ("Pune", "2"), ("", "9")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    s.filter = Some(documents_core::AutoFilter { row: 0, c1: 0, c2: 1, cols: vec![(0, vec!["Pune".into(), String::new()])], color_cols: Vec::new(), last: Some(4), ..Default::default() });
    assert_eq!((1..=4).map(|r| s.row_visible(r)).collect::<Vec<_>>(), vec![true, false, true, true]);
    let bytes = documents_core::xlsx::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-filter.xlsx"), &bytes).unwrap();
    let back = documents_core::xlsx::read(&bytes).unwrap();
    assert_eq!(back.sheets[0].filter, wb.sheets[0].filter);
    let mut s2 = back.sheets[0].clone();
    s2.insert_col(0);
    assert_eq!(s2.filter.as_ref().map(|f| (f.c1, f.c2, f.cols[0].0)), Some((1, 2, 1)));
}

#[test]
fn filters_round_trip_in_ods() {
    let mut wb = Workbook { sheets: vec![Sheet::named("Plain"), Sheet::named("My data")] };
    let s = &mut wb.sheets[1];
    for (r, (a, b)) in [("Region", "Units"), ("North", "3"), ("South", "5"), ("", "7"), ("East", "2")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    s.filter = Some(documents_core::sheet::AutoFilter { row: 0, c1: 0, c2: 1, cols: vec![(0, vec!["North".into(), "East".into()]), (1, vec!["3".into(), "2".into(), "5".into()])], color_cols: Vec::new(), ..Default::default() });
    let bytes = ods::write(&wb).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut content = String::new();
    zip.by_name("content.xml").unwrap().read_to_string(&mut content).unwrap();
    assert!(content.contains("table:target-range-address=\"'My data'.A1:'My data'.B5\""), "{content}");
    // South and the row with an empty region are hidden
    assert_eq!(content.matches("table:visibility=\"filter\"").count(), 2);
    let back = ods::read(&bytes).unwrap();
    assert!(back.sheets[0].filter.is_none());
    let f = back.sheets[1].filter.clone().unwrap();
    assert_eq!((f.row, f.c1, f.c2), (0, 0, 1));
    assert_eq!(f.cols, vec![(0, vec!["North".to_string(), "East".to_string()]), (1, vec!["3".to_string(), "2".to_string(), "5".to_string()])]);
    assert!(back.sheets[1].row_visible(1) && !back.sheets[1].row_visible(2) && !back.sheets[1].row_visible(3) && back.sheets[1].row_visible(4));
}

#[test]
fn merged_cells_round_trip_in_ods() {
    let mut wb = Workbook { sheets: vec![Sheet::named("Cal")] };
    let s = &mut wb.sheets[0];
    put(s, "B2", "JANUARY");
    put(s, "B3", "S");
    put(s, "H3", "S");
    s.merges = vec![[1, 1, 1, 7], [4, 0, 6, 1]]; // B2:H2, and A5:B7 with no value
    let bytes = ods::write(&wb).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut content = String::new();
    zip.by_name("content.xml").unwrap().read_to_string(&mut content).unwrap();
    assert!(content.contains("table:number-columns-spanned=\"7\" table:number-rows-spanned=\"1\""), "{content}");
    assert!(content.contains("table:number-columns-spanned=\"2\" table:number-rows-spanned=\"3\""), "{content}");
    assert_eq!(content.matches("<table:covered-table-cell/>").count(), 6 + 5);
    let back = ods::read(&bytes).unwrap();
    assert_eq!(back.sheets[0].merges, vec![[1, 1, 1, 7], [4, 0, 6, 1]]);
    assert_eq!(cell(&back.sheets[0], "B2"), "JANUARY");
    assert_eq!(cell(&back.sheets[0], "H3"), "S");
}

/// A number style that asks for billions of digits must not take all memory: the digit counts are capped.
#[test]
fn huge_digit_counts_are_capped() {
    let content = format!(
        r##"{OPEN}<office:automatic-styles>
<number:number-style style:name="N9"><number:number number:decimal-places="4000000000" number:min-decimal-places="4000000000" number:min-integer-digits="4000000000"/></number:number-style>
<number:number-style style:name="N8"><number:scientific-number number:decimal-places="4000000000" number:min-exponent-digits="4000000000"/></number:number-style>
<number:number-style style:name="N7"><number:fraction number:min-numerator-digits="4000000000" number:min-denominator-digits="4000000000"/></number:number-style>
<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N9"/>
<style:style style:name="ce2" style:family="table-cell" style:data-style-name="N8"/>
<style:style style:name="ce3" style:family="table-cell" style:data-style-name="N7"/>
</office:automatic-styles>
<office:body><office:spreadsheet><table:table table:name="S"><table:table-row>
 <table:table-cell table:style-name="ce1" office:value-type="float" office:value="1.5"><text:p>1.5</text:p></table:table-cell>
 <table:table-cell table:style-name="ce2" office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell>
 <table:table-cell table:style-name="ce3" office:value-type="float" office:value="0.5"><text:p>1/2</text:p></table:table-cell>
</table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##
    );
    let wb = ods::read(&build_content(&content)).unwrap();
    let sh = &wb.sheets[0];
    for c in 0..3 {
        let text = sh.num_fmt_text.get(&(0, c)).cloned().unwrap_or_default();
        assert!(text.len() < 200, "format of column {c} is {} bytes long", text.len());
        assert!(sh.display(0, c).len() < 200);
    }
}

/// The charts without their places, and without what the file says about them.
fn bare(l: &[documents_core::ChartSpec]) -> Vec<documents_core::ChartSpec> {
    l.iter().map(|c| documents_core::ChartSpec { place: None, colors: Vec::new(), part: None, ..c.clone() }).collect()
}

#[test]
fn conditions_in_the_styles_of_cells_give_colours() {
    let content = format!(r##"{OPEN}<office:automatic-styles><style:style style:name="hot" style:family="table-cell"><style:table-cell-properties fo:background-color="#ff0000"/></style:style><style:style style:name="cold" style:family="table-cell"><style:text-properties fo:color="#0000ff"/></style:style>
<style:style style:name="c1" style:family="table-cell"><style:map style:condition="cell-content-is-between(3,7)" style:apply-style-name="hot"/><style:map style:condition="of:is-true-formula([.B1]&gt;10)" style:apply-style-name="cold" style:base-cell-address="S.A1"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S">
<table:table-row><table:table-cell table:style-name="c1" office:value-type="float" office:value="5"/></table:table-row><table:table-row><table:table-cell table:style-name="c1" office:value-type="float" office:value="9"/><table:table-cell/><table:table-cell table:style-name="c1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"##);
    let wb = ods::read(&build_content(&content)).unwrap();
    let check = |wb: &Workbook| {
        let l = &wb.sheets[0].cond;
        let of = |r: u32, c: u32| l.iter().filter(|x| (x.r1..=x.r2).contains(&r) && (x.c1..=x.c2).contains(&c)).collect::<Vec<_>>();
        let (a, b) = (of(0, 0), of(1, 2));
        assert_eq!((a.len(), of(1, 0).len(), b.len(), of(1, 1).len()), (2, 2, 2, 0));
        assert_eq!((a[0].op, a[0].v1.as_str(), a[0].v2.as_str(), a[0].fill), (6, "3", "7", 0xFFFF_0000));
        assert_eq!((a[1].kind, a[1].v1.as_str(), a[1].color), (5, "=B1>10", 0xFF00_00FF));
        // The formula is the one of the first cell, moved to this one.
        assert_eq!(b[1].v1, "=D2>10");
    };
    check(&wb);
    check(&ods::read(&ods::write(&wb).unwrap()).unwrap());
}
