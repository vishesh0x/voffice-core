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
fn a_font_in_a_choice_counts_once() {
    // Hangul writes its fonts two times: for itself, and for all others.
    let choice = r#"<mc:AlternateContent xmlns:mc="c"><mc:Choice Requires="hs"><font><sz val="30"/><name val="Mine"/></font></mc:Choice><mc:Fallback><font><sz val="9"/><name val="Yours"/></font></mc:Fallback></mc:AlternateContent>"#;
    let styles = format!(r#"<styleSheet xmlns="m"><fonts count="3"><font><sz val="11"/><name val="First"/></font>{choice}<font><sz val="17"/><name val="Last"/></font></fonts><fills count="1"><fill/></fills><borders count="1"><border/></borders><cellXfs count="3"><xf fontId="0"/><xf fontId="1"/><xf fontId="2"/></cellXfs></styleSheet>"#);
    let sheet = r#"<sheetData><row r="1"><c r="A1" s="1"><v>5</v></c><c r="B1" s="2"><v>6</v></c></row></sheetData>"#;
    let file = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="A" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/styles.xml", &styles),
        ("xl/worksheets/sheet1.xml", &format!(r#"<worksheet xmlns="m">{sheet}</worksheet>"#)),
    ]);
    let w = xlsx::read(&file).unwrap();
    let name = |c: u32| look(w.sheets[0].fmt_of(0, c).look).and_then(|l| l.font_name().map(String::from));
    assert_eq!((w.sheets[0].fmt_of(0, 0).size, w.sheets[0].fmt_of(0, 1).size), (18, 34));
    assert_eq!((name(0).as_deref(), name(1).as_deref()), (Some("Yours"), Some("Last")));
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

/// A workbook with these elements after its cells A1:A6 (5, 5, "Alpha", empty, #N/A, 9) and B1:B3 (1, 2, 3).
fn ruled(dxfs: &str, after: &str) -> Vec<u8> {
    let cells = r#"<sheetData><row r="1"><c r="A1"><v>5</v></c><c r="B1"><v>1</v></c></row><row r="2"><c r="A2"><v>5</v></c><c r="B2"><v>2</v></c></row><row r="3"><c r="A3" t="str"><v>Alpha</v></c><c r="B3"><v>3</v></c></row><row r="5"><c r="A5" t="e"><v>#N/A</v></c></row><row r="6"><c r="A6"><v>9</v></c></row></sheetData>"#;
    package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="A" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/styles.xml", &STYLES.replace("</styleSheet>", &format!("<dxfs>{dxfs}</dxfs></styleSheet>"))),
        ("xl/theme/theme1.xml", THEME),
        ("xl/worksheets/sheet1.xml", &format!(r#"<worksheet xmlns="m" xmlns:x14="{X14}" xmlns:xm="xm">{cells}{after}</worksheet>"#)),
    ])
}

const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const RED: &str = r#"<dxf><font><strike/><i/></font><border><bottom style="thin"><color rgb="FF0000FF"/></bottom></border><fill><patternFill><bgColor theme="5"/></patternFill></fill></dxf>"#;

/// The rows of column A whose cell gets a fill from the rules.
fn hits(rules: &str) -> Vec<u32> {
    let wb = documents_core::file::workbook::Workbook::from_sheets(xlsx::read(&ruled(RED, rules)).unwrap().sheets);
    let mut looks = documents_core::sheet_grid::CondLooks::default();
    let s = &wb.book.sheets[0];
    (0..6).filter(|r| looks.look(&wb.book, 0, *r, 0, &s.value_in(*r, 0, &wb.book.sheets), &s.shown_in(*r, 0, &wb.book.sheets)).fill != 0).collect()
}

#[test]
fn each_kind_of_conditional_format_finds_its_cells() {
    let rule = |a: &str, f: &str| format!(r#"<conditionalFormatting sqref="A1:A6"><cfRule dxfId="0" priority="1" {a}>{f}</cfRule></conditionalFormatting>"#);
    for (a, f, want) in [
        (r#"type="duplicateValues""#, "", vec![0, 1]),
        (r#"type="uniqueValues""#, "", vec![2, 4, 5]),
        (r#"type="beginsWith" operator="beginsWith" text="al""#, "<formula>LEFT(A1,2)=\"al\"</formula>", vec![2]),
        (r#"type="endsWith" operator="endsWith" text="HA""#, "<formula>1</formula>", vec![2]),
        (r#"type="notContainsText" operator="notContains" text="ph""#, "<formula>1</formula>", vec![0, 1, 3, 4, 5]),
        (r#"type="containsErrors""#, "<formula>ISERROR(A1)</formula>", vec![4]),
        (r#"type="notContainsErrors""#, "<formula>1</formula>", vec![0, 1, 2, 3, 5]),
        (r#"type="expression""#, "<formula>AND(ISNUMBER(A1),A1&gt;B1+3)</formula>", vec![0, 5]),
        (r#"type="cellIs" operator="greaterThan""#, "<formula>MAX($B$1:$B$3)+3</formula>", vec![5]),
        (r#"type="aboveAverage""#, "", vec![5]),
        (r#"type="top10" percent="1" rank="40""#, "", vec![5]),
        (r#"type="top10" bottom="1" rank="1""#, "", vec![0, 1]),
    ] {
        assert_eq!(hits(&rule(a, f)), want, "{a} {f}");
    }
    // A formula is written for the first cell of all ranges.
    let two = r#"<conditionalFormatting sqref="A5:A6 A1:A2"><cfRule dxfId="0" priority="1" type="expression"><formula>ROW(A1)&gt;1</formula></cfRule></conditionalFormatting>"#;
    assert_eq!(hits(two), [1, 4, 5]);
    // Equal values are looked for in all ranges of the rule.
    let two = r#"<conditionalFormatting sqref="A1 A2:A6"><cfRule dxfId="0" priority="1" type="duplicateValues"/></conditionalFormatting>"#;
    assert_eq!(hits(two), [0, 1]);
}

#[test]
fn conditional_formats_and_validations_go_back_as_they_were() {
    let after = format!(
        r#"<conditionalFormatting sqref="A1:A2 A5:A6"><cfRule type="timePeriod" dxfId="0" priority="3" stopIfTrue="1" timePeriod="lastWeek"><formula>A1&gt;TODAY()</formula></cfRule><cfRule type="dataBar" priority="1"><dataBar showValue="0"><cfvo type="percentile" val="10"/><cfvo type="max"/><color theme="4"/></dataBar><extLst><ext uri="u"><x14:id>{{B}}</x14:id></ext></extLst></cfRule></conditionalFormatting>
<dataValidations count="2"><dataValidation type="date" errorStyle="warning" operator="greaterThan" allowBlank="1" showInputMessage="1" showErrorMessage="1" promptTitle="Day" prompt="After B1" sqref="A1:A3 C9"><formula1>B1</formula1></dataValidation><dataValidation type="custom" showErrorMessage="1" error="No" sqref="D1"><formula1>D1&gt;B3</formula1></dataValidation></dataValidations>
<extLst><ext uri="v"><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule type="dataBar" id="{{B}}"><x14:dataBar border="1"><x14:cfvo type="autoMin"/><x14:cfvo type="max"/><x14:negativeFillColor rgb="FFFF0000"/></x14:dataBar></x14:cfRule><xm:sqref>A1:A2 A5:A6</xm:sqref></x14:conditionalFormatting>
<x14:conditionalFormatting><x14:cfRule type="iconSet" priority="2" id="{{I}}"><x14:iconSet iconSet="5Quarters" reverse="1"><x14:cfvo type="percent"><xm:f>0</xm:f></x14:cfvo><x14:cfvo type="num"><xm:f>5</xm:f></x14:cfvo><x14:cfvo type="num" gte="0"><xm:f>5</xm:f></x14:cfvo><x14:cfvo type="num"><xm:f>8</xm:f></x14:cfvo><x14:cfvo type="num"><xm:f>99</xm:f></x14:cfvo></x14:iconSet></x14:cfRule><xm:sqref>A1:A6</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext>
<ext uri="w"><x14:dataValidations count="1"><x14:dataValidation xr:uid="{{9}}" type="list" showErrorMessage="1"><x14:formula1><xm:f>Other!$A$1:$A$3</xm:f></x14:formula1><xm:sqref>E1</xm:sqref></x14:dataValidation></x14:dataValidations></ext></extLst>"#
    );
    let mut wb = xlsx::read(&ruled(RED, &after)).unwrap();
    let s = &mut wb.sheets[0];
    assert_eq!(s.cond.iter().map(|c| (c.kind, c.r1)).collect::<Vec<_>>(), [(1, 0), (1, 4), (3, 0), (6, 0), (6, 4)]);
    assert_eq!(s.validations.iter().map(|v| (v.kind, v.v1.as_str())).collect::<Vec<_>>(), [(4, "=B1"), (4, "=D9"), (6, "=D1>B3"), (0, "=Other!$A$1:$A$3")]);
    assert_eq!(s.validations[0].hint(), Some(("Day", "After B1")));
    s.insert_row(1);
    let out = xlsx::write(&wb).unwrap();
    let x = part(&out, "xl/worksheets/sheet1.xml");
    for want in [
        r#"<conditionalFormatting sqref="A1:A3 A6:A7"><cfRule priority="1" type="dataBar"><dataBar showValue="0"><cfvo type="percentile" val="10"/><cfvo type="max"/><color theme="4"/></dataBar><extLst>"#,
        r#"<cfRule dxfId="0" priority="4" type="timePeriod" stopIfTrue="1" timePeriod="lastWeek"><formula>A1&gt;TODAY()</formula></cfRule>"#,
        r#"promptTitle="Day" prompt="After B1" sqref="A1:A4 C10"><formula1>B1</formula1>"#,
        r#"<formula1>D1&gt;B4</formula1>"#,
        r#"<x14:dataBar border="1"><x14:cfvo type="autoMin"/>"#,
        r#"<x14:iconSet iconSet="5Quarters" reverse="1">"#,
        r#"<x14:formula1><xm:f>Other!$A$1:$A$3</xm:f></x14:formula1><xm:sqref>E1</xm:sqref>"#,
    ] {
        assert!(x.contains(want), "{want} is not in {x}");
    }
    assert_eq!(x.matches("<extLst>").count(), 2, "one in the bar and one for the sheet: {x}");
    assert!(part(&out, "xl/styles.xml").contains(RED));
    // Icons: 5 is over the first limit and not over the second one, which wants more than 5. The set goes the other way.
    let wb = documents_core::file::workbook::Workbook::from_sheets(xlsx::read(&out).unwrap().sheets);
    let mut looks = documents_core::sheet_grid::CondLooks::default();
    let mut icon = |r: u32, n: f64| looks.look(&wb.book, 0, r, 0, &documents_core::Value::Number(n), "").icon.map(|i| i.1);
    assert_eq!((icon(0, 5.0), icon(6, 9.0), icon(3, 1.0)), (Some(2), Some(1), Some(2)));
}

#[test]
fn a_changed_rule_is_written_from_what_it_says_now() {
    let mut wb = xlsx::read(&ruled(RED, r#"<conditionalFormatting sqref="A1:A6"><cfRule type="beginsWith" dxfId="0" priority="1" operator="beginsWith" text="al"><formula>LEFT(A1,2)="al"</formula></cfRule></conditionalFormatting>"#)).unwrap();
    wb.sheets[0].cond[0].v1 = "be".into();
    let out = xlsx::write(&wb).unwrap();
    let x = part(&out, "xl/worksheets/sheet1.xml");
    assert!(x.contains(r#"type="beginsWith" operator="beginsWith" text="be"><formula>LEFT(A1,2)=&quot;be&quot;</formula>"#), "{x}");
    let o = documents_core::ods::read(&documents_core::ods::write(&wb).unwrap()).unwrap();
    assert_eq!((o.sheets[0].cond[0].kind, o.sheets[0].cond[0].op, o.sheets[0].cond[0].v1.as_str()), (6, 3, "be"));
}

#[test]
fn an_error_value_in_a_cell_is_an_error_and_its_text_is_a_text() {
    let mut s = documents_core::Sheet::named("A");
    s.set(0, 0, "#N/A");
    s.set_text(1, 0, "#N/A");
    s.set(2, 0, "=ISERROR(A1)&ISERROR(A2)");
    s.set(3, 0, "=A1");
    let wb = xlsx::Workbook { sheets: vec![s] };
    let x = xlsx::write(&wb).unwrap();
    assert!(part(&x, "xl/worksheets/sheet1.xml").contains(r#"<c r="A1" t="e"><v>#N/A</v></c><"#));
    for b in [xlsx::read(&x).unwrap(), documents_core::ods::read(&documents_core::ods::write(&wb).unwrap()).unwrap()] {
        assert_eq!((b.sheets[0].shown(2, 0).as_str(), b.sheets[0].shown(3, 0).as_str(), b.sheets[0].shown(1, 0).as_str()), ("TRUEFALSE", "#N/A", "#N/A"));
    }
}

#[test]
fn links_formatted_text_and_authors_of_notes_stay() {
    let rich = r#"<r><t xml:space="preserve">Red </t></r><r><rPr><b/><sz val="14"/><color theme="4"/><rFont val="Georgia"/></rPr><t>blue</t></r>"#;
    let file = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns="m" xmlns:r="r"><sheets><sheet name="A" sheetId="1" r:id="rId1"/><sheet name="B" sheetId="2" r:id="rId2"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="t/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#),
        ("xl/theme/theme1.xml", THEME),
        ("xl/styles.xml", STYLES),
        ("xl/sharedStrings.xml", &format!(r#"<sst><si>{rich}</si><si><t>Go</t></si></sst>"#)),
        ("xl/comments1.xml", r#"<comments><authors><author>Ann</author><author>Bob</author></authors><commentList><comment ref="A1" authorId="1"><text><r><rPr><b/></rPr><t>Bob:</t></r><r><t xml:space="preserve"> look</t></r></text></comment></commentList></comments>"#),
        ("xl/worksheets/_rels/sheet1.xml.rels", r#"<Relationships><Relationship Id="rId7" Type="t/hyperlink" Target="https://a.example/?x=1&amp;y=2" TargetMode="External"/><Relationship Id="rId8" Type="t/comments" Target="../comments1.xml"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", r#"<worksheet xmlns="m" xmlns:r="r"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" t="str"><f>HYPERLINK("https://b.example/"&amp;1,"x")</f><v>x</v></c></row></sheetData><hyperlinks><hyperlink ref="A2:B2" location="B!C3" tooltip="Jump"/><hyperlink ref="B1" r:id="rId7"/></hyperlinks></worksheet>"#),
        ("xl/worksheets/sheet2.xml", r#"<worksheet xmlns="m"><sheetData/></worksheet>"#),
    ]);
    let mut wb = documents_core::file::workbook::Workbook::from_sheets(xlsx::read(&file).unwrap().sheets);
    let runs = &wb.book.sheets[0].rich_at(0, 0).unwrap().runs;
    assert_eq!((runs[0].0.as_str(), runs[0].1.is_none(), runs[1].0.as_str(), runs[1].1.as_ref().map(|l| (l.bold, l.size, l.color))), ("Red ", true, "blue", Some((true, 28, 0xFF4472C4))));
    assert!(wb.rename_sheet(1, "Data"));
    wb.book.sheets[0].insert_row(0);
    let all = &wb.book.sheets;
    assert_eq!(all[0].link_at(1, 1, all).unwrap().address, "https://a.example/?x=1&y=2");
    assert_eq!(all[0].link_at(2, 0, all).unwrap().place, "Data!C3");
    let out = wb.write("a.xlsx").unwrap();
    let x = part(&out, "xl/worksheets/sheet1.xml");
    assert!(x.contains(&format!(r#"<c r="A2" t="inlineStr"><is>{}</is></c>"#, rich.replace("<t>blue", r#"<t xml:space="preserve">blue"#))), "{x}");
    assert!(x.contains(r#"<hyperlink ref="A3" location="Data!C3" tooltip="Jump"/>"#) && x.contains(r#"<hyperlink ref="B2" r:id="rIdL0"/>"#), "{x}");
    assert!(part(&out, "xl/worksheets/_rels/sheet1.xml.rels").contains(r#"Target="https://a.example/?x=1&amp;y=2" TargetMode="External""#));
    let c = part(&out, "xl/comments1.xml");
    assert!(c.contains("<author>Bob</author>") && c.contains("<rPr><b/></rPr>") && !c.contains("Ann"), "{c}");
    // A new text has the look of its cell.
    wb.book.sheets[0].set(1, 0, "Green");
    assert!(part(&wb.write("a.xlsx").unwrap(), "xl/worksheets/sheet1.xml").contains(">Green</t></is>"));
    // Through an OpenDocument file.
    let o = documents_core::ods::read(&wb.write("a.ods").unwrap()).unwrap();
    assert_eq!((o.sheets[0].link_at(2, 0, &o.sheets).unwrap().place, o.sheets[0].link_at(1, 1, &o.sheets).unwrap().address), ("Data!C3".to_string(), "https://a.example/?x=1&y=2".to_string()));
}

#[test]
fn a_name_without_dollars_goes_with_the_cell() {
    // In the file such a name is for cell A1, and goes round the edge: XFD1 is the cell at the left, row 1048576 the row above.
    let sheet = r#"<worksheet xmlns="m"><sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>5</v></c><c r="B2"><f>left*10</f></c><c r="C2"><f>above+1</f></c></row>
<row r="3"><c r="A3"><v>7</v></c><c r="B3"><f>left*10</f></c><c r="C3"><f>above+1</f></c><c r="D3"><f>SUM(both)</f></c></row></sheetData></worksheet>"#;
    let names = r#"<definedNames><definedName name="left">S!XFD1</definedName><definedName name="above">S!$A1048576</definedName><definedName name="both">!XFB1:XFC1</definedName></definedNames>"#;
    let file = package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", &format!(r#"<workbook xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets>{names}</workbook>"#)),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="x/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);
    let mut wb = xlsx::read(&file).unwrap();
    let see = |wb: &documents_core::xlsx::Workbook| ["B2", "B3", "C2", "C3", "D3"].map(|a| { let (r, c) = documents_core::parse_ref(a).unwrap(); wb.sheets[0].shown_in(r, c, &wb.sheets) });
    let want = ["50", "70", "2", "6", "77"].map(String::from);
    assert_eq!(see(&wb), want);
    // The two kinds of files say it back.
    assert_eq!(see(&xlsx::read(&xlsx::write(&wb).unwrap()).unwrap()), want);
    let ods = documents_core::ods::write(&wb).unwrap();
    assert_eq!(see(&documents_core::ods::read(&ods).unwrap()), want, "{}", part(&ods, "content.xml"));
    // A new row does not change a distance.
    let sheets = std::mem::take(&mut wb.sheets);
    let mut book = documents_core::Book::new(true);
    let names = sheets[0].names.as_ref().clone();
    book.sheets = sheets;
    book.set_names(names);
    book.insert_row(0, 0);
    assert_eq!((book.sheets[0].shown_in(2, 1, &book.sheets), book.sheets[0].shown_in(3, 2, &book.sheets)), ("50".into(), "6".into()));
}

#[test]
fn filters_of_every_kind_hide_their_rows_and_stay() {
    let rows = |vals: &[&str]| -> String { vals.iter().enumerate().map(|(i, v)| format!("<row r=\"{}\"><c r=\"A{}\"{}</row>", i + 2, i + 2, if v.parse::<f64>().is_ok() { format!("><v>{v}</v></c>") } else { format!(" t=\"inlineStr\"><is><t>{v}</t></is></c>") })).collect() };
    let shown = |filter: &str, vals: &[&str]| -> (Vec<u32>, String) {
        let sheet = format!("<sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>H</t></is></c></row>{}</sheetData><autoFilter ref=\"A1:A{}\"><filterColumn colId=\"0\">{filter}</filterColumn></autoFilter>", rows(vals), vals.len() + 1);
        let wb = xlsx::read(&book(&sheet)).unwrap();
        let s = &wb.sheets[0];
        let saved = part(&xlsx::write(&wb).unwrap(), "xl/worksheets/sheet1.xml");
        ((1..=vals.len() as u32).filter(|r| s.row_visible(*r)).collect(), saved)
    };
    let days = ["45657", "45658", "45689", "text"];
    for (f, want) in [
        (r#"<filters><filter val="TEXT"/><dateGroupItem year="2024" month="12" day="31" dateTimeGrouping="day"/></filters>"#, vec![1, 4]),
        (r#"<filters><dateGroupItem year="2025" dateTimeGrouping="year"/></filters>"#, vec![2, 3]),
        (r#"<customFilters and="1"><customFilter operator="greaterThan" val="45657"/><customFilter operator="lessThanOrEqual" val="45658"/></customFilters>"#, vec![2]),
        (r#"<customFilters><customFilter val="t*t"/><customFilter operator="lessThan" val="45658"/></customFilters>"#, vec![1, 4]),
        (r#"<customFilters><customFilter operator="notEqual" val="*ex*"/></customFilters>"#, vec![1, 2, 3]),
        (r#"<top10 val="2" filterVal="45658"/>"#, vec![2, 3]),
        (r#"<top10 top="0" percent="1" val="34"/>"#, vec![1]),
        (r#"<dynamicFilter type="aboveAverage" val="45668"/>"#, vec![3]),
        (r#"<dynamicFilter type="M1"/>"#, vec![2]),
        (r#"<dynamicFilter type="Q1"/>"#, vec![2, 3]),
    ] {
        let (rows, saved) = shown(f, &days);
        assert_eq!(rows, want, "{f}");
        let start = f.split_whitespace().next().unwrap();
        assert!(saved.contains(start.trim_end_matches('>')), "{f}: {saved}");
        if !f.starts_with("<top10 top=\"0\"") && !f.contains("TEXT") {
            assert!(saved.contains(f), "{f}: {saved}");
        }
    }
    // Rows below the area of the filter are no part of it.
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>0</v></c></row><row r="2"><c r="A2"><v>1</v></c></row><row r="3" hidden="1"><c r="A3"><v>2</v></c></row><row r="4"><c r="A4"><v>3</v></c></row><row r="5"><c r="A5"><v>4</v></c></row></sheetData><autoFilter ref="A1:A3"><filterColumn colId="0" hiddenButton="1"><filters><filter val="1"/></filters></filterColumn></autoFilter>"#;
    let wb = xlsx::read(&book(sheet)).unwrap();
    let s = &wb.sheets[0];
    assert_eq!((1..5).map(|r| s.row_visible(r)).collect::<Vec<_>>(), [true, false, true, true]);
    assert!(!s.filter.as_ref().unwrap().has_button(0));
    let ods = documents_core::ods::read(&documents_core::ods::write(&wb).unwrap()).unwrap();
    assert_eq!((1..5).map(|r| ods.sheets[0].row_visible(r)).collect::<Vec<_>>(), [true, false, true, true]);
}
