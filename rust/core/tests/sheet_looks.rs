//! What the cells of an .xlsx file look like stays in a saved file, also what the apps do not show or change.

use documents_core::cell_look::look;
use documents_core::xlsx;
use std::io::{Read, Write};

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(file: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

const STYLES: &str = r##"<styleSheet xmlns="m"><numFmts count="1"><numFmt numFmtId="170" formatCode="0.00&quot; kg&quot;"/></numFmts>
<fonts count="3"><font><sz val="10"/><color theme="1"/><name val="Arial"/><family val="2"/></font>
<font><strike/><u val="double"/><sz val="10"/><color theme="4" tint="-0.25"/><name val="Georgia"/></font><font><sz val="10"/><color theme="1"/><name val="Courier New"/></font></fonts>
<fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="lightTrellis"><fgColor theme="5"/><bgColor rgb="FFFFFF00"/></patternFill></fill>
<fill><gradientFill degree="90"><stop position="0"><color rgb="FFFF0000"/></stop><stop position="1"><color rgb="FF0000FF"/></stop></gradientFill></fill></fills>
<borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border>
<border diagonalUp="1"><left style="slantDashDot"><color theme="4"/></left><right/><top/><bottom/><diagonal style="thin"><color indexed="10"/></diagonal></border></borders>
<cellStyleXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="2" borderId="0"/></cellStyleXfs>
<cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="170" fontId="1" fillId="2" borderId="1" xfId="1" applyFont="1"><alignment horizontal="justify" indent="2" readingOrder="2"/><protection hidden="1"/></xf>
<xf numFmtId="0" fontId="2" fillId="3" borderId="0" xfId="0"/><xf numFmtId="3" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0"/></cellXfs>
<cellStyles count="2"><cellStyle name="Normal" xfId="0" builtinId="0"/><cellStyle name="Input of Bob" xfId="1"/></cellStyles></styleSheet>"##;

const THEME: &str = r#"<a:theme xmlns:a="d"><a:themeElements><a:clrScheme name="x"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="112233"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2></a:clrScheme></a:themeElements></a:theme>"#;

fn book(sheet: &str) -> Vec<u8> {
    package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="A" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/styles.xml", STYLES),
        ("xl/theme/theme1.xml", THEME),
        ("xl/worksheets/sheet1.xml", &format!(r#"<worksheet xmlns="m">{sheet}</worksheet>"#)),
    ])
}

const CELL: &str = r#"<sheetData><row r="1"><c r="A1" s="1"><v>5</v></c><c r="B1" s="2"><v>6</v></c><c r="C1"><v>7</v></c></row></sheetData>"#;

#[test]
fn the_whole_look_of_a_cell_stays() {
    let wb = xlsx::read(&book(CELL)).unwrap();
    let l = look(wb.sheets[0].fmt_of(0, 0).look).unwrap();
    assert_eq!((l.font_name(), l.strike(), l.double_underline(), l.indent(), l.horizontal(), l.hides_formula()), (Some("Georgia"), true, true, 2, Some("justify"), true));
    assert!(matches!(l.diagonal(), Some((false, true, b)) if b.style == 1));
    let out = xlsx::write(&wb).unwrap();
    let st = part(&out, "xl/styles.xml");
    for x in [
        r#"<font><strike/><u val="double"/><sz val="10"/><color theme="4" tint="-0.25"/><name val="Georgia"/></font>"#,
        r#"<patternFill patternType="lightTrellis"><fgColor theme="5"/>"#,
        r#"<gradientFill degree="90">"#,
        r#"<left style="slantDashDot"><color theme="4"/></left>"#,
        r#"diagonalUp="1""#,
        r#"<alignment horizontal="justify" indent="2" readingOrder="2"/><protection hidden="1"/>"#,
        r#"<cellStyle name="Input of Bob" xfId="1"/>"#,
        r#"<numFmt numFmtId="164" formatCode="0.00&quot; kg&quot;"/>"#,
    ] {
        assert!(st.contains(x), "{x} is not in {st}");
    }
    // The font of a cell with no format gives the width of the columns.
    assert!(st.contains(r#"<fonts count="3"><font><sz val="10"/><color theme="1"/><name val="Arial"/>"#), "{st}");
    assert_eq!(part(&out, "xl/theme/theme1.xml"), THEME);
    // Once more, with no change.
    let again = xlsx::write(&xlsx::read(&out).unwrap()).unwrap();
    assert_eq!(part(&again, "xl/styles.xml"), st);
}

#[test]
fn a_change_of_one_thing_keeps_the_rest_of_the_look() {
    let mut wb = xlsx::read(&book(CELL)).unwrap();
    let s = &mut wb.sheets[0];
    let mut f = s.fmt_of(0, 0);
    f.bold = true;
    f.fill = 0xFF00FF00;
    s.set_fmt(0, 0, f);
    let mut f = s.fmt_of(0, 2);
    f.italic = true;
    s.set_fmt(0, 2, f);
    let st = part(&xlsx::write(&wb).unwrap(), "xl/styles.xml");
    assert!(st.contains(r#"<font><b/><strike/><u val="double"/><sz val="10"/><color theme="4" tint="-0.25"/><name val="Georgia"/></font>"#), "{st}");
    assert!(st.contains(r#"<fgColor rgb="FF00FF00"/>"#));
    // A cell that had no format gets the usual font of the file and not the one of this program.
    assert!(st.contains(r#"<font><i/><sz val="10"/><color theme="1"/><name val="Arial"/>"#), "{st}");
    assert!(!st.contains("Calibri"));
}

#[test]
fn in_another_workbook_the_colours_of_the_theme_are_fixed() {
    let wb = xlsx::read(&book(CELL)).unwrap();
    let mut new = documents_core::Sheet::named("N");
    new.set(0, 0, "1");
    new.set_fmt(0, 0, wb.sheets[0].fmt_of(0, 0));
    let st = part(&xlsx::write(&xlsx::Workbook { sheets: vec![new] }).unwrap(), "xl/styles.xml");
    assert!(st.contains("Georgia") && !st.contains("theme="), "{st}");
    assert!(st.contains(r#"<fgColor rgb="FFED7D31"/>"#), "{st}");
}

#[test]
fn formats_of_whole_columns_and_rows_show_and_stay() {
    let sheet = r#"<cols><col min="2" max="16384" width="9" style="2"/></cols><sheetData><row r="3" s="3" customFormat="1"><c r="A3" s="3"><v>1234</v></c></row><row r="5"><c r="B5" s="0"><v>1</v></c></row></sheetData>"#;
    let mut wb = xlsx::read(&book(sheet)).unwrap();
    let s = &mut wb.sheets[0];
    assert_eq!((s.fmt_of(0, 0).num, s.fmt_of(2, 9).num, s.fmt_of(0, 9).fill != 0), (0, 3, true));
    assert!(s.fmt_of(4, 1).is_plain(), "the cell says that it has no format");
    // A number that is typed in the row takes its format.
    s.set(2, 3, "5000");
    assert_eq!(s.shown(2, 3), "5,000");
    s.insert_row(0);
    s.insert_col(0);
    assert_eq!((s.fmt_of(3, 9).num, s.fmt_of(0, 1).fill, s.fmt_of(0, 2).fill != 0), (3, 0, true));
    let out = xlsx::write(&wb).unwrap();
    let x = part(&out, "xl/worksheets/sheet1.xml");
    assert!(x.contains(r#"<col min="3" max="16384" width="9" style=""#), "{x}");
    let b = xlsx::read(&out).unwrap();
    let s = &b.sheets[0];
    assert_eq!((s.fmt_of(3, 9).num, s.fmt_of(0, 9).fill != 0, s.fmt_of(5, 2).is_plain(), s.shown(3, 4).as_str()), (3, true, true, "5,000"));
}

#[test]
fn the_view_and_the_settings_of_sheet_and_workbook_stay() {
    let sheet = |extra: &str| format!(r#"<worksheet xmlns="m"><sheetPr filterMode="0"><tabColor theme="4"/><outlinePr summaryBelow="0"/><pageSetUpPr autoPageBreaks="0" fitToPage="1"/></sheetPr>
<sheetViews><sheetView showZeros="0" rightToLeft="1" zoomScale="70" view="pageBreakPreview" {extra} workbookViewId="0"><pane xSplit="1200" topLeftCell="C1" activePane="topRight"/><selection pane="topRight" activeCell="D4" sqref="D4:E9"/></sheetView></sheetViews>
<sheetFormatPr baseColWidth="12" defaultRowHeight="15"/><sheetData><row r="1"><c r="A1"><v>0</v></c></row></sheetData>
<sheetProtection algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="100000" sheet="1" formatCells="0"/>
<protectedRanges><protectedRange name="Mine" sqref="B2:B9 D1"/></protectedRanges><ignoredErrors><ignoredError sqref="A5" numberStoredAsText="1"/></ignoredErrors></worksheet>"#);
    let file = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><fileSharing readOnlyRecommended="1"/><workbookPr codeName="Wb" defaultThemeVersion="124226"/><workbookProtection workbookPassword="CC1A" lockStructure="1"/><bookViews><workbookView xWindow="5" tabRatio="700" activeTab="1"/></bookViews><sheets><sheet name="A" sheetId="1" r:id="rId1"/><sheet name="B" sheetId="2" r:id="rId2"/></sheets><calcPr calcId="1" calcMode="manual" iterate="1" iterateCount="7"/></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="t/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", &sheet("")),
        ("xl/worksheets/sheet2.xml", &sheet(r#"tabSelected="1""#)),
    ]);
    let mut wb = xlsx::read(&file).unwrap();
    let s = &mut wb.sheets[0];
    assert_eq!((s.shown(0, 0).as_str(), s.right_to_left, s.kept.zoom(), s.kept.active_cell()), ("", true, Some(70), Some((3, 3))));
    s.insert_row(1);
    let out = xlsx::write(&wb).unwrap();
    let w = part(&out, "xl/workbook.xml");
    for x in [r#"<fileSharing readOnlyRecommended="1"/><workbookPr codeName="Wb" defaultThemeVersion="124226"/><workbookProtection workbookPassword="CC1A" lockStructure="1"/><bookViews><workbookView xWindow="5" tabRatio="700" activeTab="1"/></bookViews><sheets>"#, r#"<calcPr calcMode="manual" iterate="1" iterateCount="7" fullCalcOnLoad="1"/>"#] {
        assert!(w.contains(x), "{w}");
    }
    let (a, b) = (part(&out, "xl/worksheets/sheet1.xml"), part(&out, "xl/worksheets/sheet2.xml"));
    for x in [
        r#"<tabColor theme="4"/><outlinePr summaryBelow="0"/><pageSetUpPr autoPageBreaks="0" fitToPage="1"/></sheetPr><sheetViews>"#,
        r#"<pane xSplit="1200" topLeftCell="C1" activePane="topRight"/><selection pane="topRight" activeCell="D4" sqref="D4:E9"/></sheetView>"#,
        r#"view="pageBreakPreview""#,
        r#"baseColWidth="12""#,
        r#"spinCount="100000" sheet="1" formatCells="0"/><protectedRanges><protectedRange name="Mine" sqref="B3:B10 D1"/></protectedRanges>"#,
        r#"<ignoredErrors><ignoredError sqref="A6" numberStoredAsText="1"/></ignoredErrors></worksheet>"#,
    ] {
        assert!(a.contains(x), "{x} is not in {a}");
    }
    assert!(!a.contains("tabSelected") && b.contains(r#"tabSelected="1""#));
    // Other frozen rows take the place of the split.
    wb.sheets[0].freeze_rows = 2;
    wb.sheets[0].protected = false;
    let a = part(&xlsx::write(&wb).unwrap(), "xl/worksheets/sheet1.xml");
    assert!(a.contains(r#"<pane ySplit="2" topLeftCell="A3" activePane="bottomLeft" state="frozen"/></sheetView>"#) && !a.contains("<sheetProtection"), "{a}");
}
