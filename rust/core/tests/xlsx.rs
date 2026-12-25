use documents_core::xlsx::{self, Workbook};
use documents_core::{parse_ref, CellFmt, ChartSpec, Sheet, Value};
use std::io::Write;

fn put(sh: &mut Sheet, r: &str, v: &str) {
    let (row, col) = parse_ref(r).unwrap();
    sh.set(row, col, v);
}
fn cell(sh: &Sheet, r: &str) -> String {
    let (row, col) = parse_ref(r).unwrap();
    sh.raw(row, col)
}

/// Builds a minimal .xlsx from raw parts, the way another application would write it.
fn build(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn round_trip_values_formulas_and_text() {
    let mut a = Sheet::named("Data");
    put(&mut a, "A1", "Name");
    put(&mut a, "B1", "Qty");
    put(&mut a, "A2", "Pen & <Ink> \"quoted\" é中");
    put(&mut a, "B2", "3");
    put(&mut a, "A3", "  padded  ");
    put(&mut a, "B3", "=B2*2");
    put(&mut a, "C1", "TRUE");
    put(&mut a, "C2", "=B2>1");
    put(&mut a, "C3", "=\"x\"&\"y\"");
    put(&mut a, "D1", "=1/0");
    let mut b = Sheet::named("Second sheet");
    put(&mut b, "A1", "=SUM(1,2)");
    let bytes = xlsx::write(&Workbook { sheets: vec![a, b] }).unwrap();
    let wb = xlsx::read(&bytes).unwrap();
    assert_eq!(wb.sheets.len(), 2);
    assert_eq!(wb.sheets[0].name, "Data");
    assert_eq!(wb.sheets[1].name, "Second sheet");
    let d = &wb.sheets[0];
    assert_eq!(cell(d, "A2"), "Pen & <Ink> \"quoted\" é中");
    assert_eq!(cell(d, "A3"), "  padded  ");
    assert_eq!(cell(d, "B3"), "=B2*2");
    assert_eq!(cell(d, "C2"), "=B2>1");
    assert_eq!(cell(d, "C3"), "=\"x\"&\"y\"");
    assert_eq!(d.value(2, 1), Value::Number(6.0));
    assert_eq!(d.value(0, 2), Value::Bool(true));
    assert_eq!(d.value(0, 3), Value::Error("#DIV/0!".into()));
    assert_eq!(cell(&wb.sheets[1], "A1"), "=SUM(1,2)");
}

#[test]
fn round_trip_formats() {
    let mut s = Sheet::named("F");
    put(&mut s, "A1", "0.256");
    s.set_fmt(0, 0, CellFmt { bold: true, italic: true, align: 2, num: 2, fill: 0xFFFFF3C4, underline: true, color: 0xFF0070C0, ..Default::default() });
    s.set_fmt(5, 5, CellFmt { fill: 0xFFCDEFD1, ..Default::default() }); // formatted but empty
    put(&mut s, "B1", "7");
    s.set_fmt(0, 1, CellFmt { num: 4, align: 3, ..Default::default() });
    let wb = xlsx::read(&xlsx::write(&Workbook { sheets: vec![s] }).unwrap()).unwrap();
    let r = &wb.sheets[0];
    assert_eq!(r.fmt_of(0, 0), CellFmt { bold: true, italic: true, align: 2, num: 2, fill: 0xFFFFF3C4, underline: true, color: 0xFF0070C0, ..Default::default() });
    assert_eq!(r.fmt_of(5, 5).fill, 0xFFCDEFD1);
    assert_eq!(r.fmt_of(0, 1), CellFmt { num: 4, align: 3, ..Default::default() });
    assert!(r.fmt_of(3, 3).is_plain());
    assert_eq!(r.shown(0, 0), "26%");
    assert_eq!(r.shown(0, 1), "7.00");
}

#[test]
fn round_trip_charts() {
    let mut s = Sheet::named("Q1 'sales'");
    for (r, v) in [("A1", "Month"), ("B1", "Sales"), ("C1", "Cost"), ("A2", "Jan"), ("B2", "10"), ("C2", "4"), ("A3", "Feb"), ("B3", "20"), ("C3", "5")] {
        put(&mut s, r, v);
    }
    s.charts.push(ChartSpec { kind: 0, r1: 0, c1: 0, r2: 2, c2: 2, header: true, title: "Q1 & more".into(), ..Default::default() });
    s.charts.push(ChartSpec { kind: 1, r1: 1, c1: 1, r2: 2, c2: 1, header: false, title: String::new(), ..Default::default() });
    s.charts.push(ChartSpec { kind: 2, r1: 0, c1: 0, r2: 2, c2: 1, header: true, title: "Share".into(), ..Default::default() });
    let wb = xlsx::read(&xlsx::write(&Workbook { sheets: vec![s] }).unwrap()).unwrap();
    assert_eq!(bare(&wb.sheets[0].charts), vec![
        ChartSpec { kind: 0, r1: 0, c1: 0, r2: 2, c2: 2, header: true, title: "Q1 & more".into(), ..Default::default() },
        ChartSpec { kind: 1, r1: 1, c1: 1, r2: 2, c2: 1, header: false, title: String::new(), ..Default::default() },
        ChartSpec { kind: 2, r1: 0, c1: 0, r2: 2, c2: 1, header: true, title: "Share".into(), ..Default::default() },
    ]);
    let d = wb.sheets[0].chart_data(&wb.sheets[0].charts[0]);
    assert_eq!(d.categories, vec!["Jan", "Feb"]);
    assert_eq!(d.series, vec![("Sales".to_string(), vec![10.0, 20.0]), ("Cost".to_string(), vec![4.0, 5.0])]);
}

#[test]
fn chart_xml_points_at_cells() {
    let x = xlsx::chart_xml("Data", &ChartSpec { kind: 0, r1: 0, c1: 0, r2: 2, c2: 2, header: true, title: "Q1".into(), ..Default::default() });
    assert!(x.contains("<c:barChart>") && x.contains("!$B$2:$B$3") && x.contains("!$C$2:$C$3") && x.contains("!$A$2:$A$3") && x.contains("<a:t>Q1</a:t>"));
    let pie = xlsx::chart_xml("Data", &ChartSpec { kind: 2, r1: 0, c1: 0, r2: 2, c2: 2, header: true, title: String::new(), ..Default::default() });
    assert_eq!(pie.matches("<c:ser>").count(), 1);
    let line = xlsx::chart_xml("Data", &ChartSpec { kind: 1, r1: 0, c1: 0, r2: 2, c2: 2, header: true, title: String::new(), ..Default::default() });
    assert_eq!(line.matches("<c:ser>").count(), 2);
}

#[test]
fn reads_a_file_written_by_another_application() {
    let bytes = build(&[
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/><sheet name="Notes" sheetId="2" r:id="rId2"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="x" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="x" Target="/xl/worksheets/s2.xml"/></Relationships>"#),
        ("xl/sharedStrings.xml", r#"<sst><si><t>Item</t></si><si><r><t>Rich </t></r><r><rPr><b/></rPr><t>text</t></r></si></sst>"#),
        ("xl/styles.xml", r#"<styleSheet><numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts>
            <fonts count="2"><font><sz val="11"/></font><font><b/><i/></font></fonts>
            <fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/></patternFill></fill></fills>
            <cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0"/><xf numFmtId="164" fontId="1" fillId="2"><alignment horizontal="center"/></xf><xf numFmtId="4" fontId="0" fillId="0"/></cellXfs></styleSheet>"#),
        ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData>
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" s="1"><v>0.5</v></c></row>
            <row r="2"><c r="A2" t="inlineStr"><is><t>inline</t></is></c><c r="B2" t="b"><v>1</v></c><c r="C2" s="2"><v>1234.5</v></c><c r="D2"><f>SUM(C1:C2)</f><v>1235</v></c></row>
            <row r="3"><c r="A3" t="str"><f>"a"&amp;"b"</f><v>ab</v></c><c r="B3" t="e"><v>#REF!</v></c><c r="C3" t="b"><v>0</v></c><c r="D3"><f t="shared" si="0"/><v>9</v></c></row></sheetData></worksheet>"#),
        ("xl/worksheets/s2.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>99</v></c></row></sheetData></worksheet>"#),
    ]);
    let wb = xlsx::read(&bytes).unwrap();
    assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Budget", "Notes"]);
    let b = &wb.sheets[0];
    assert_eq!(cell(b, "A1"), "Item");
    assert_eq!(cell(b, "B1"), "Rich text");
    assert_eq!(cell(b, "A2"), "inline");
    assert_eq!(cell(b, "B2"), "TRUE");
    assert_eq!(cell(b, "D2"), "=SUM(C1:C2)");
    assert_eq!(cell(b, "A3"), "=\"a\"&\"b\"");
    assert_eq!(cell(b, "B3"), "#REF!");
    assert_eq!(cell(b, "C3"), "FALSE");
    assert_eq!(cell(b, "D3"), "9"); // shared-formula dependents keep their cached value
    let plain = |r, c| CellFmt { look: 0, ..b.fmt_of(r, c) };
    assert_eq!(plain(0, 2), CellFmt { bold: true, italic: true, align: 2, num: 16, fill: 0xFFFF0000, ..Default::default() }); // "0.0%" is a custom format
    assert_eq!(b.num_fmt_text.get(&(0, 2)).map(String::as_str), Some("0.0%"));
    assert_eq!(plain(1, 2), CellFmt { num: 4, ..Default::default() });
    assert_eq!(b.shown(1, 2), "1,234.50");
    assert_eq!(cell(&wb.sheets[1], "A1"), ""); // out-of-range shared string index
}

#[test]
fn rejects_files_that_are_not_xlsx() {
    assert!(xlsx::read(b"hello").is_err());
    assert!(xlsx::read(&build(&[("readme.txt", "no workbook here")])).is_err());
    assert!(xlsx::read(&build(&[("xl/workbook.xml", "<workbook><sheets></workbook>")])).is_err());
}

#[test]
fn empty_workbook_gets_a_sheet() {
    let bytes = build(&[("xl/workbook.xml", "<workbook><sheets/></workbook>")]);
    let wb = xlsx::read(&bytes).unwrap();
    assert_eq!(wb.sheets.len(), 1);
    assert_eq!(wb.sheets[0].name, "Sheet1");
}

#[test]
fn long_sheet_names_are_cut_to_31_characters() {
    let name = "x".repeat(40);
    let wb = xlsx::read(&xlsx::write(&Workbook { sheets: vec![Sheet::named(&name)] }).unwrap()).unwrap();
    assert_eq!(wb.sheets[0].name.chars().count(), 31);
}

#[test]
fn large_sheet_round_trip() {
    let mut s = Sheet::named("Big");
    for r in 0..2000u32 {
        for c in 0..10u32 {
            s.set(r, c, &format!("{}", r * 10 + c));
        }
    }
    let wb = xlsx::read(&xlsx::write(&Workbook { sheets: vec![s] }).unwrap()).unwrap();
    assert_eq!(wb.sheets[0].rows(), 2000);
    assert_eq!(wb.sheets[0].raw(1999, 9), "19999");
}

#[test]
fn shared_formulas_are_expanded() {
    // Excel writes a formula copied across cells once (t="shared" with ref and si) and the other cells with si only.
    let bytes = build(&[
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="x" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData>
            <row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:D1" si="0">A1+1</f><v>2</v></c><c r="C1"><f t="shared" si="0"/><v>9</v></c><c r="D1"><f t="shared" si="0"/><v>9</v></c></row>
            <row r="2"><c r="A2"><f t="shared" ref="A2:A4" si="1">$A$1*10+SUM(A$1:B1)</f></c></row>
            <row r="3"><c r="A3"><f t="shared" si="1"/></c></row>
            <row r="4"><c r="A4"><f t="shared" si="1"/></c><c r="B4"><f>EOMONTH(1,0)</f></c></row>
        </sheetData></worksheet>"#),
    ]);
    let s = &xlsx::read(&bytes).unwrap().sheets[0];
    assert_eq!(cell(s, "C1"), "=B1+1");
    assert_eq!(cell(s, "D1"), "=C1+1");
    assert_eq!(cell(s, "A3"), "=$A$1*10+SUM(A$1:B2)");
    assert_eq!(cell(s, "A4"), "=$A$1*10+SUM(A$1:B3)");
    assert_eq!(s.shown(0, 3), "4");
    assert_eq!(cell(s, "B4"), "=EOMONTH(1,0)");
}

#[test]
fn merged_cells_round_trip_and_move_with_rows_and_columns() {
    let mut wb = Workbook { sheets: vec![Sheet::named("Cal")] };
    let s = &mut wb.sheets[0];
    put(s, "B2", "JANUARY");
    s.merges = vec![[1, 1, 1, 7], [3, 0, 5, 0]]; // B2:H2, A4:A6
    let bytes = xlsx::write(&wb).unwrap();
    let back = xlsx::read(&bytes).unwrap();
    assert_eq!(back.sheets[0].merges, vec![[1, 1, 1, 7], [3, 0, 5, 0]]);
    let mut s = back.sheets[0].clone();
    s.insert_row(0); // both move down
    assert_eq!(s.merges, vec![[2, 1, 2, 7], [4, 0, 6, 0]]);
    s.delete_col(3); // B..H shrinks to B..G
    assert_eq!(s.merges, vec![[2, 1, 2, 6], [4, 0, 6, 0]]);
    s.delete_row(5);
    s.delete_row(5); // A5:A7 shrinks to a single cell and goes
    assert_eq!(s.merges, vec![[2, 1, 2, 6]]);
}

/// A logo in a one-cell anchor (as the Virek invoices have it) is read with its cell, size and bytes,
/// and a save writes it back. Before, the picture was dropped on read.
#[test]
fn sheet_logo_picture_is_kept() {
    let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-image-bytes".to_vec();
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("xl/workbook.xml", br#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="Invoice" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec()),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="x" Target="/xl/worksheets/sheet1.xml"/></Relationships>"#.to_vec()),
        ("xl/worksheets/sheet1.xml", br#"<worksheet xmlns:r="r"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>x</t></is></c></row></sheetData><drawing r:id="rId1"/></worksheet>"#.to_vec()),
        ("xl/worksheets/_rels/sheet1.xml.rels", br#"<Relationships><Relationship Type="d" Target="/xl/drawings/drawing1.xml" Id="rId1"/></Relationships>"#.to_vec()),
        ("xl/drawings/drawing1.xml", br#"<wsDr xmlns="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"><oneCellAnchor><from><col>1</col><colOff>0</colOff><row>1</row><rowOff>0</rowOff></from><ext cx="1676400" cy="257175"/><pic><nvPicPr><cNvPr id="1" name="Image 1"/><cNvPicPr/></nvPicPr><blipFill><a:blip xmlns:a="a" xmlns:r="r" r:embed="rId1"/></blipFill><spPr/></pic><clientData/></oneCellAnchor></wsDr>"#.to_vec()),
        ("xl/drawings/_rels/drawing1.xml.rels", br#"<Relationships><Relationship Type="i" Target="/xl/media/image1.png" Id="rId1"/></Relationships>"#.to_vec()),
        ("xl/media/image1.png", png.clone()),
    ];
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in &parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    let bytes = z.finish().unwrap().into_inner();
    let wb = xlsx::read(&bytes).unwrap();
    let p = &wb.sheets[0].pictures;
    assert_eq!(p.len(), 1, "the logo must be read");
    assert_eq!((p[0].row, p[0].col, p[0].cx, p[0].cy), (1, 1, 1676400, 257175));
    assert_eq!(p[0].data, png);
    assert_eq!(p[0].ext, "png");
    let again = xlsx::read(&xlsx::write(&wb).unwrap()).unwrap();
    assert_eq!(again.sheets[0].pictures, wb.sheets[0].pictures, "a save must keep the logo");
}

#[test]
fn two_cell_picture_and_chart_share_a_drawing() {
    let mut s = Sheet::named("S");
    put(&mut s, "A1", "Month");
    put(&mut s, "B1", "Sales");
    put(&mut s, "A2", "Jan");
    put(&mut s, "B2", "5");
    s.charts.push(ChartSpec { kind: 0, r1: 0, c1: 0, r2: 1, c2: 1, header: true, title: "T".into(), ..Default::default() });
    s.pictures.push(documents_core::SheetPic { row: 3, col: 2, dx: 9525, dy: 0, cx: 914400, cy: 457200, data: vec![1, 2, 3], ext: "jpg".into(), file: None });
    let wb = xlsx::read(&xlsx::write(&Workbook { sheets: vec![s] }).unwrap()).unwrap();
    assert_eq!(wb.sheets[0].charts.len(), 1);
    let p = &wb.sheets[0].pictures;
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].row, p[0].col, p[0].dx, p[0].cx, p[0].cy), (3, 2, 9525, 914400, 457200));
    assert_eq!(p[0].ext, "jpeg");
}

/// The charts without their places, and without what the file says about them.
fn bare(l: &[ChartSpec]) -> Vec<ChartSpec> {
    l.iter().map(|c| ChartSpec { place: None, colors: Vec::new(), part: None, ..c.clone() }).collect()
}
