//! Round 2 sheet persistence: sheet state, borders/alignment, number formats, comments, names,
//! conditional-format kinds, colour filters and sparklines through XLSX and ODS write -> read,
//! plus hand-built files in the shapes Excel/LibreOffice write.

use documents_core::sheet::{AutoFilter, Border, CondRule, Sparkline};
use documents_core::xlsx::Workbook;
use documents_core::{ods, xlsx, CellFmt, Sheet};
use std::io::Write;
use std::sync::Arc;

const RED: u32 = 0xFFFF_0000;
const BLUE: u32 = 0xFF00_70C0;
const GREEN: u32 = 0xFF63_BE7B;
const YELLOW: u32 = 0xFFFF_EB84;

fn rich_workbook() -> Workbook {
    let mut s = Sheet::named("Data");
    // Header + data the filter works on. Row 7 (index 6) matches the filter but is hidden by hand.
    for (r, city, sales) in [
        (0, "City", "Sales"),
        (1, "Pune", "10"),
        (2, "Delhi", "20"),
        (3, "Pune", "30"),
        (4, "Pune", "40"),
        (5, "Goa", "50"),
        (6, "Pune", "60"),
    ] {
        s.set(r, 0, city);
        s.set(r, 1, sales);
    }
    // Red fill on the Pune sales cells the colour filter keeps.
    for r in [1, 3, 4, 6] {
        let mut f = s.fmt_of(r, 1);
        f.fill = RED;
        s.set_fmt(r, 1, f);
    }
    s.filter = Some(AutoFilter {
        row: 0,
        c1: 0,
        c2: 1,
        cols: vec![(0, vec!["Pune".to_string()])],
        color_cols: vec![(1, RED, false)], ..Default::default() });
    // Sheet state.
    s.tab_color = BLUE;
    s.protected = true;
    s.hide_gridlines = true;
    s.hidden_rows.insert(6);
    s.hidden_rows.insert(35); // an empty hidden row past the data (and past the filter range)
    s.hidden_cols.insert(3); // D, empty
    s.row_heights.insert(1, 30.0);
    s.row_heights.insert(35, 22.5);
    s.row_outline.insert(2, 1);
    s.row_outline.insert(3, 1);
    s.row_outline.insert(4, 2);
    s.row_outline.insert(35, 1);
    s.col_outline.insert(4, 1); // E
    s.col_outline.insert(5, 2); // F
    s.set_col_width(0, Some(18.0));
    // A fully formatted cell: borders on every side, wrap + shrink, rotation, unlocked, custom format.
    s.set(8, 1, "1234.5");
    s.set_fmt(
        8,
        1,
        CellFmt {
            bold: true,
            italic: true,
            align: 2,
            num: 16,
            fill: YELLOW,
            underline: true,
            color: BLUE,
            valign: 2,
            wrap: true,
            shrink: true,
            rotation: 45,
            unlocked: true,
            size: 0,
            look: 0,
            border: [
                Border { style: 1, color: RED },
                Border { style: 2, color: BLUE },
                Border { style: 3, color: 0 },
                Border { style: 4, color: GREEN },
            ],
        },
    );
    s.num_fmt_text.insert((8, 1), "\"kg\" #,##0.00".to_string());
    // Negative and vertical rotation, dashed/dotted/hair borders.
    s.set(8, 2, "tilted");
    s.set_fmt(8, 2, CellFmt { rotation: -30, valign: 1, border: [Border { style: 5, color: 0 }, Border { style: 6, color: RED }, Border { style: 7, color: 0 }, Border::default()], ..Default::default() });
    s.set(8, 4, "upright");
    s.set_fmt(8, 4, CellFmt { rotation: 255, valign: 3, ..Default::default() });
    // Every built-in number format code, plus another custom pattern.
    for code in 0..=15u8 {
        let r = 14 + code as u32;
        s.set(r, 0, "45296.5625");
        s.set_fmt(r, 0, CellFmt { num: code, ..Default::default() });
    }
    s.set(30, 0, "0.1234");
    s.set_fmt(30, 0, CellFmt { num: 16, ..Default::default() });
    s.num_fmt_text.insert((30, 0), "0.000\" units\";[Red]-0.000\" units\"".to_string());
    // Comments, one on a value cell and one on an empty cell.
    s.comments.insert((1, 1), "Check this\nfigure".to_string());
    s.comments.insert((4, 7), "Empty-cell note".to_string());
    // Conditional formats of every kind.
    s.cond = vec![
        CondRule::cell(1, 1, 6, 1, 0, "25".to_string(), String::new(), YELLOW, RED, true),
        CondRule { r1: 1, c1: 2, r2: 6, c2: 2, kind: 1, v1: "0".to_string(), v2: "100".to_string(), fill: BLUE, ..Default::default() },
        CondRule { r1: 1, c1: 4, r2: 6, c2: 4, kind: 2, v1: "50".to_string(), fill: RED, color2: YELLOW, color3: GREEN, ..Default::default() },
        CondRule { r1: 1, c1: 5, r2: 6, c2: 5, kind: 2, fill: RED, color3: GREEN, ..Default::default() },
        CondRule { r1: 1, c1: 6, r2: 6, c2: 6, kind: 3, op: 0, v1: "20,80".to_string(), ..Default::default() },
        CondRule { r1: 1, c1: 7, r2: 6, c2: 7, kind: 3, op: 2, ..Default::default() },
        CondRule { r1: 1, c1: 1, r2: 6, c2: 1, kind: 4, op: 0, v1: "3".to_string(), fill: GREEN, ..Default::default() },
        CondRule { r1: 1, c1: 1, r2: 6, c2: 1, kind: 4, op: 1, v1: "10".to_string(), v2: "%".to_string(), fill: YELLOW, ..Default::default() },
        CondRule { r1: 1, c1: 1, r2: 6, c2: 1, kind: 4, op: 2, fill: BLUE, color: RED, bold: true, ..Default::default() },
        CondRule { r1: 1, c1: 1, r2: 6, c2: 1, kind: 4, op: 3, fill: RED, ..Default::default() },
    ];
    s.sparklines = vec![
        Sparkline { r: 1, c: 8, kind: 0, r1: 1, c1: 1, r2: 6, c2: 1, color: BLUE, markers: true },
        Sparkline { r: 2, c: 8, kind: 1, r1: 1, c1: 1, r2: 6, c2: 1, color: RED, markers: false },
        Sparkline { r: 3, c: 8, kind: 2, r1: 1, c1: 2, r2: 1, c2: 6, color: 0, markers: false },
    ];
    let names = Arc::new(vec![
        ("Sales".to_string(), "Data!$B$2:$B$7".to_string()),
        ("TaxRate".to_string(), "0.2".to_string()),
        ("Greeting".to_string(), "\"hello\"".to_string()),
        ("DoubleIt".to_string(), "LAMBDA(x,x*2)".to_string()),
    ]);
    s.names = names.clone();
    let mut secret = Sheet::named("Secret");
    secret.set(0, 0, "hidden sheet");
    secret.hidden = true;
    secret.tab_color = RED;
    secret.names = names;
    Workbook { sheets: vec![s, secret] }
}

fn check_rich(wb: &Workbook, sparklines: bool) {
    assert_eq!(wb.sheets.len(), 2);
    let s = &wb.sheets[0];
    assert_eq!(s.name, "Data");
    assert!(!s.hidden);
    assert_eq!(s.tab_color, BLUE);
    assert!(s.protected);
    assert!(s.hide_gridlines);
    assert_eq!(s.hidden_rows.iter().copied().collect::<Vec<_>>(), vec![6, 35]);
    assert_eq!(s.hidden_cols.iter().copied().collect::<Vec<_>>(), vec![3]);
    assert_eq!(s.row_heights.get(&1), Some(&30.0));
    assert_eq!(s.row_heights.get(&35), Some(&22.5));
    assert_eq!(s.row_outline.get(&2), Some(&1));
    assert_eq!(s.row_outline.get(&4), Some(&2));
    assert_eq!(s.row_outline.get(&35), Some(&1));
    assert_eq!(s.col_outline.get(&4), Some(&1));
    assert_eq!(s.col_outline.get(&5), Some(&2));
    assert!((s.col_width(0).unwrap() - 18.0).abs() < 0.01);
    // Filter with its colour column; Delhi/Goa rows are filtered out, row 6 hidden by hand.
    let f = s.filter.clone().expect("filter");
    assert_eq!((f.row, f.c1, f.c2), (0, 0, 1));
    assert_eq!(f.cols, vec![(0, vec!["Pune".to_string()])]);
    assert_eq!(f.color_cols, vec![(1, RED, false)]);
    assert!(s.row_visible(1) && !s.row_visible(2) && s.row_visible(3) && !s.row_visible(6));
    // The fully formatted cell.
    let fmt = s.fmt_of(8, 1);
    assert_eq!(
        fmt,
        CellFmt {
            bold: true,
            italic: true,
            align: 2,
            num: 16,
            fill: YELLOW,
            underline: true,
            color: BLUE,
            valign: 2,
            wrap: true,
            shrink: true,
            rotation: 45,
            unlocked: true,
            size: 0,
            look: 0,
            border: [
                Border { style: 1, color: RED },
                Border { style: 2, color: BLUE },
                Border { style: 3, color: 0 },
                Border { style: 4, color: GREEN },
            ],
        }
    );
    assert_eq!(s.num_fmt_text.get(&(8, 1)).map(String::as_str), Some("\"kg\" #,##0.00"));
    assert_eq!(s.fmt_of(8, 2).rotation, -30);
    assert_eq!(s.fmt_of(8, 2).valign, 1);
    assert_eq!(s.fmt_of(8, 2).border[0].style, 5);
    assert_eq!(s.fmt_of(8, 2).border[1], Border { style: 6, color: RED });
    assert_eq!(s.fmt_of(8, 2).border[2].style, 7);
    assert_eq!(s.fmt_of(8, 4).rotation, 255);
    assert_eq!(s.fmt_of(8, 4).valign, 3);
    // Number format codes 0..=15 and the second custom pattern.
    for code in 0..=15u8 {
        assert_eq!(s.fmt_of(14 + code as u32, 0).num, code, "num code {code}");
    }
    assert_eq!(s.fmt_of(30, 0).num, 16);
    assert_eq!(s.num_fmt_text.get(&(30, 0)).map(String::as_str), Some("0.000\" units\";[Red]-0.000\" units\""));
    // Comments.
    assert_eq!(s.comments.get(&(1, 1)).map(String::as_str), Some("Check this\nfigure"));
    assert_eq!(s.comments.get(&(4, 7)).map(String::as_str), Some("Empty-cell note"));
    // Conditional formats of every kind, in order.
    assert_eq!(s.cond.len(), 10, "{:?}", s.cond);
    assert_eq!(s.cond[0], CondRule::cell(1, 1, 6, 1, 0, "25".to_string(), String::new(), YELLOW, RED, true));
    assert_eq!((s.cond[1].kind, s.cond[1].v1.as_str(), s.cond[1].v2.as_str(), s.cond[1].fill), (1, "0", "100", BLUE));
    assert_eq!((s.cond[2].kind, s.cond[2].v1.as_str(), s.cond[2].fill, s.cond[2].color2, s.cond[2].color3), (2, "50", RED, YELLOW, GREEN));
    assert_eq!((s.cond[3].kind, s.cond[3].v1.as_str(), s.cond[3].fill, s.cond[3].color2, s.cond[3].color3), (2, "", RED, 0, GREEN));
    assert_eq!((s.cond[4].kind, s.cond[4].op, s.cond[4].v1.as_str()), (3, 0, "20,80"));
    assert_eq!((s.cond[5].kind, s.cond[5].op, s.cond[5].v1.as_str()), (3, 2, ""));
    assert_eq!((s.cond[6].kind, s.cond[6].op, s.cond[6].v1.as_str(), s.cond[6].fill), (4, 0, "3", GREEN));
    assert_eq!((s.cond[7].kind, s.cond[7].op, s.cond[7].v1.as_str(), s.cond[7].v2.as_str()), (4, 1, "10", "%"));
    assert_eq!((s.cond[8].kind, s.cond[8].op, s.cond[8].fill, s.cond[8].color, s.cond[8].bold), (4, 2, BLUE, RED, true));
    assert_eq!((s.cond[9].kind, s.cond[9].op), (4, 3));
    // Names on every sheet.
    let expected_names: Vec<(String, String)> = vec![
        ("Sales".to_string(), "Data!$B$2:$B$7".to_string()),
        ("TaxRate".to_string(), "0.2".to_string()),
        ("Greeting".to_string(), "\"hello\"".to_string()),
        ("DoubleIt".to_string(), "LAMBDA(x,x*2)".to_string()),
    ];
    assert_eq!(*s.names, expected_names);
    assert_eq!(*wb.sheets[1].names, expected_names);
    // The hidden sheet.
    assert!(wb.sheets[1].hidden);
    assert_eq!(wb.sheets[1].tab_color, RED);
    assert_eq!(wb.sheets[1].raw(0, 0), "hidden sheet");
    if sparklines {
        assert_eq!(
            s.sparklines,
            vec![
                Sparkline { r: 1, c: 8, kind: 0, r1: 1, c1: 1, r2: 6, c2: 1, color: BLUE, markers: true },
                Sparkline { r: 2, c: 8, kind: 1, r1: 1, c1: 1, r2: 6, c2: 1, color: RED, markers: false },
                Sparkline { r: 3, c: 8, kind: 2, r1: 1, c1: 2, r2: 1, c2: 6, color: 0xFF37_64C8, markers: false },
            ]
        );
    } else {
        // ODS has no standard sparkline form.
        assert!(s.sparklines.is_empty());
    }
}

#[test]
fn rich_workbook_round_trips_in_xlsx() {
    let bytes = xlsx::write(&rich_workbook()).unwrap();
    check_rich(&xlsx::read(&bytes).unwrap(), true);
}

#[test]
fn rich_workbook_round_trips_in_ods() {
    let bytes = ods::write(&rich_workbook()).unwrap();
    check_rich(&ods::read(&bytes).unwrap(), false);
}

fn build(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A file in the shape Excel writes: defined names (incl. built-ins to skip), a comments part,
/// dataBar/colorScale/iconSet/top10 rules, a colour filter and a sparkline extension.
#[test]
fn reads_excel_shapes() {
    let bytes = build(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="rId1"/><sheet name="H" sheetId="2" state="veryHidden" r:id="rId2"/></sheets>
            <definedNames><definedName name="Rates">S!$A$2:$A$9</definedName><definedName name="_xlnm.Print_Titles" localSheetId="0">S!$1:$1</definedName>
            <definedName name="Local" localSheetId="0">S!$B$1</definedName><definedName name="Pi">3.14</definedName></definedNames></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Type="x" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="x" Target="worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r##"<styleSheet><numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/></numFmts>
            <fonts count="1"><font><sz val="11"/></font></fonts>
            <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
            <borders count="2"><border><left/><right/><top/><bottom/></border>
            <border><left style="medium"><color rgb="FFFF0000"/></left><right/><top style="double"/><bottom/></border></borders>
            <cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
            <xf numFmtId="164" fontId="0" fillId="0" borderId="1" applyAlignment="1" applyProtection="1"><alignment vertical="top" wrapText="1" textRotation="135"/><protection locked="0"/></xf></cellXfs>
            <dxfs count="3"><dxf><fill><patternFill><bgColor rgb="FFFFFF00"/></patternFill></fill></dxf>
            <dxf><font><color rgb="FF0000FF"/></font></dxf><dxf><fill><patternFill><bgColor rgb="FF00FF00"/></patternFill></fill></dxf></dxfs></styleSheet>"##,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="m" xmlns:r="r"><sheetPr><tabColor rgb="FF0070C0"/></sheetPr>
            <sheetViews><sheetView workbookViewId="0" showGridLines="0"/></sheetViews>
            <cols><col min="2" max="2" width="8.43" customWidth="0" hidden="1" outlineLevel="1"/></cols>
            <sheetData><row r="1"><c r="A1" s="1"><v>1.5</v></c></row>
            <row r="2" hidden="1" ht="33" customHeight="1" outlineLevel="2"><c r="A2"><v>2</v></c></row>
            <row r="5" hidden="1"/></sheetData>
            <sheetProtection sheet="1"/>
            <autoFilter ref="A1:B1"><filterColumn colId="1"><colorFilter dxfId="1" cellColor="0"/></filterColumn></autoFilter>
            <conditionalFormatting sqref="A2:A9"><cfRule type="dataBar" priority="1"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting>
            <conditionalFormatting sqref="B2:B9"><cfRule type="colorScale" priority="2"><colorScale><cfvo type="min"/><cfvo type="percentile" val="50"/><cfvo type="max"/><color rgb="FFF8696B"/><color rgb="FFFFEB84"/><color rgb="FF63BE7B"/></colorScale></cfRule></conditionalFormatting>
            <conditionalFormatting sqref="C2:C9"><cfRule type="iconSet" priority="3"><iconSet iconSet="3TrafficLights1"><cfvo type="percent" val="0"/><cfvo type="percent" val="33"/><cfvo type="percent" val="67"/></iconSet></cfRule></conditionalFormatting>
            <conditionalFormatting sqref="D2:D9"><cfRule type="top10" priority="4" dxfId="2" rank="5" percent="1" bottom="1"/></conditionalFormatting>
            <legacyDrawing r:id="rId2"/>
            <extLst><ext uri="{05C9690B-825F-41B8-905F-8C0A5F1F1A9C}" xmlns:x14="x14"><x14:sparklineGroups xmlns:xm="xm">
            <x14:sparklineGroup type="column" markers="1"><x14:colorSeries rgb="FFED7D31"/><x14:sparklines><x14:sparkline><xm:f>S!A2:A9</xm:f><xm:sqref>E2</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup>
            </x14:sparklineGroups></ext></extLst></worksheet>"#,
        ),
        ("xl/worksheets/sheet2.xml", r#"<worksheet><sheetData/></worksheet>"#),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/></Relationships>"#,
        ),
        (
            "xl/comments1.xml",
            r#"<comments><authors><author>A</author></authors><commentList><comment ref="A1" authorId="0"><text><r><t>note </t></r><r><t>here</t></r></text></comment></commentList></comments>"#,
        ),
    ]);
    let wb = xlsx::read(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert!(wb.sheets[1].hidden);
    assert_eq!(*s.names, vec![("Rates".to_string(), "S!$A$2:$A$9".to_string()), ("Pi".to_string(), "3.14".to_string())]);
    assert_eq!(s.tab_color, BLUE);
    assert!(s.hide_gridlines && s.protected);
    assert_eq!(s.hidden_cols.iter().copied().collect::<Vec<_>>(), vec![1]);
    assert_eq!(s.col_outline.get(&1), Some(&1));
    assert_eq!(s.col_width(1), None); // customWidth="0" is the default width
    assert!(s.hidden_rows.contains(&1) && s.hidden_rows.contains(&4));
    assert_eq!(s.row_heights.get(&1), Some(&33.0));
    assert_eq!(s.row_outline.get(&1), Some(&2));
    let fmt = s.fmt_of(0, 0);
    assert_eq!((fmt.num, fmt.valign, fmt.wrap, fmt.rotation, fmt.unlocked), (16, 1, true, -45, true));
    assert_eq!(s.num_fmt_text.get(&(0, 0)).map(String::as_str), Some("0.000"));
    assert_eq!(fmt.border[0], Border { style: 2, color: RED });
    assert_eq!(fmt.border[2].style, 4);
    assert_eq!(s.comments.get(&(0, 0)).map(String::as_str), Some("note here"));
    assert_eq!(s.filter.as_ref().unwrap().color_cols, vec![(1, 0xFF00_00FF, true)]); // font colour
    assert_eq!(s.cond.len(), 4);
    assert_eq!((s.cond[0].kind, s.cond[0].v1.as_str(), s.cond[0].fill), (1, "", 0xFF63_8EC6));
    assert_eq!((s.cond[1].kind, s.cond[1].color2, s.cond[1].color3), (2, YELLOW, GREEN));
    assert_eq!((s.cond[2].kind, s.cond[2].op, s.cond[2].v1.as_str()), (3, 1, ""));
    assert_eq!((s.cond[3].kind, s.cond[3].op, s.cond[3].v1.as_str(), s.cond[3].v2.as_str(), s.cond[3].fill), (4, 1, "5", "%", 0xFF00_FF00));
    assert_eq!(
        s.sparklines,
        vec![Sparkline { r: 1, c: 4, kind: 1, r1: 1, c1: 0, r2: 8, c2: 0, color: 0xFFED_7D31, markers: true }]
    );
}

/// A file in the shape LibreOffice writes: table style with display/tab colour, row/column groups,
/// an annotation, named expressions, calcext data-bar/icon-set and a cell-color filter condition.
#[test]
fn reads_libreoffice_shapes() {
    let content = r##"<?xml version="1.0"?><office:document-content
      xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
      xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
      xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"
      xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" office:version="1.2">
    <office:automatic-styles>
      <number:currency-style style:name="cur1"><number:currency-symbol>€</number:currency-symbol><number:number number:decimal-places="2" number:min-integer-digits="1" number:grouping="true"/></number:currency-style>
      <style:style style:name="ta1" style:family="table"><style:table-properties table:display="false" table:tab-color="#ff0000"/></style:style>
      <style:style style:name="ro1" style:family="table-row"><style:table-row-properties style:row-height="0.6in"/></style:style>
      <style:style style:name="ce1" style:family="table-cell" style:data-style-name="cur1">
        <style:table-cell-properties fo:border="0.05pt solid #000000" fo:wrap-option="wrap" style:vertical-align="middle"
          style:text-rotation-angle="315" style:cell-protect="none" style:shrink-to-fit="true"/></style:style>
    </office:automatic-styles>
    <office:body><office:spreadsheet>
    <table:table table:name="S" table:style-name="ta1" table:protected="true">
      <table:table-column-group><table:table-column table:visibility="collapse"/><table:table-column/></table:table-column-group>
      <table:table-row><table:table-cell office:value-type="string"><text:p>City</text:p></table:table-cell>
        <table:table-cell table:style-name="ce1" office:value-type="currency" office:currency="EUR" office:value="9.5"><text:p>€9.50</text:p>
        <office:annotation><text:p>note</text:p><text:p>two</text:p></office:annotation></table:table-cell></table:table-row>
      <table:table-row-group table:visibility="collapse">
        <table:table-row table:style-name="ro1"><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell></table:table-row>
        <table:table-row><table:table-cell office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell></table:table-row>
      </table:table-row-group>
      <calcext:conditional-formats>
        <calcext:conditional-format calcext:target-range-address="S.B2:S.B3">
          <calcext:data-bar calcext:min-type="value" calcext:min-value="0" calcext:max-type="automatic" calcext:positive-color="#638ec6"/>
        </calcext:conditional-format>
        <calcext:conditional-format calcext:target-range-address="S.C2:S.C3">
          <calcext:icon-set calcext:icon-set-type="3Flags"><calcext:icon-set-entry calcext:type="percent" calcext:value="0"/>
          <calcext:icon-set-entry calcext:type="percent" calcext:value="10"/><calcext:icon-set-entry calcext:type="percent" calcext:value="90"/></calcext:icon-set>
        </calcext:conditional-format>
      </calcext:conditional-formats>
    </table:table>
    <table:named-expressions>
      <table:named-range table:name="Rates" table:base-cell-address="S.A1" table:cell-range-address="S.$B$2:S.$B$3"/>
      <table:named-expression table:name="Tax" table:base-cell-address="S.A1" table:expression="of:=0.2"/>
    </table:named-expressions>
    <table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0" table:target-range-address="S.A1:S.B3" table:display-filter-buttons="true">
      <table:filter><table:filter-condition table:field-number="1" table:value="#ffff00" table:operator="cell-color"/></table:filter>
    </table:database-range></table:database-ranges>
    </office:spreadsheet></office:body></office:document-content>"##;
    let bytes = build(&[("mimetype", "application/vnd.oasis.opendocument.spreadsheet"), ("content.xml", content)]);
    let wb = ods::read(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert!(s.hidden);
    assert_eq!(s.tab_color, RED);
    assert!(s.protected);
    assert_eq!(s.hidden_cols.iter().copied().collect::<Vec<_>>(), vec![0]);
    assert_eq!(s.col_outline.get(&0), Some(&1));
    assert_eq!(s.col_outline.get(&1), Some(&1));
    assert_eq!(s.hidden_rows.iter().copied().collect::<Vec<_>>(), vec![1, 2]); // collapsed group
    assert_eq!(s.row_outline.get(&1), Some(&1));
    assert!((s.row_heights[&1] - 43.2).abs() < 0.01);
    let fmt = s.fmt_of(0, 1);
    assert_eq!((fmt.num, fmt.valign, fmt.wrap, fmt.shrink, fmt.rotation, fmt.unlocked), (16, 2, true, true, -45, true));
    assert_eq!(s.num_fmt_text.get(&(0, 1)).map(String::as_str), Some("€#,##0.00"));
    assert_eq!(fmt.border, [Border { style: 7, color: 0xFF00_0000 }; 4]); // 0.05pt is a hairline
    assert_eq!(s.comments.get(&(0, 1)).map(String::as_str), Some("note\ntwo"));
    assert_eq!(*s.names, vec![("Rates".to_string(), "S!$B$2:$B$3".to_string()), ("Tax".to_string(), "0.2".to_string())]);
    assert_eq!(s.filter.as_ref().unwrap().color_cols, vec![(1, 0xFFFF_FF00, false)]);
    assert_eq!(s.cond.len(), 2);
    assert_eq!((s.cond[0].kind, s.cond[0].v1.as_str(), s.cond[0].v2.as_str(), s.cond[0].fill), (1, "0", "", 0xFF63_8EC6));
    assert_eq!((s.cond[1].kind, s.cond[1].op, s.cond[1].v1.as_str()), (3, 2, "10,90"));
}

/// The Virek kit's invoice title ("INVOICE", 20 pt) showed at the normal size: cell font sizes were not read. A size other
/// than the workbook's default is now kept through xlsx and ods, and a cell at the default size stays plain.
#[test]
fn font_sizes_round_trip() {
    let mut s = Sheet::named("S");
    s.set(0, 0, "INVOICE");
    s.set_fmt(0, 0, CellFmt { size: 40, bold: true, ..Default::default() });
    s.set(1, 0, "Half");
    s.set_fmt(1, 0, CellFmt { size: 21, ..Default::default() });
    s.set(2, 0, "Plain");
    let wb = Workbook { sheets: vec![s] };
    for back in [xlsx::read(&xlsx::write(&wb).unwrap()).unwrap(), ods::read(&ods::write(&wb).unwrap()).unwrap()] {
        let sh = &back.sheets[0];
        assert_eq!(sh.fmt_of(0, 0).size, 40);
        assert!(sh.fmt_of(0, 0).bold);
        assert_eq!(sh.fmt_of(1, 0).size, 21);
        assert_eq!(sh.fmt_of(2, 0).size, 0);
    }
}
