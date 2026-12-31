//! "XML Spreadsheet 2003" files, as Excel 2003 and many web programs write them.
use documents_core::file::workbook::Workbook;
use documents_core::{Sheet, Value};

fn book(styles: &str, book: &str, sheet: &str) -> Vec<Sheet> {
    let xml = format!(
        "<?xml version=\"1.0\"?><Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\" \
         xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\" xmlns:html=\"http://www.w3.org/TR/REC-html40\">{book}<Styles>{styles}</Styles>\
         <Worksheet ss:Name=\"One\">{sheet}</Worksheet><Worksheet ss:Name=\"Two\"/></Workbook>"
    );
    Workbook::read(xml.as_bytes(), "xls").unwrap().book.sheets.clone()
}

#[test]
fn styles_with_parents_give_fonts_fills_and_lines() {
    let styles = r##"<Style ss:ID="Default"><Alignment ss:Vertical="Bottom"/><Font ss:FontName="Verdana" ss:Size="9"/></Style>
        <Style ss:ID="head"><Font ss:FontName="Verdana" ss:Size="12" ss:Bold="1" ss:Color="#FF0000" ss:Underline="Single"/><Interior ss:Color="#DDDDDD" ss:Pattern="Solid"/>
        <Borders><Border ss:Position="Bottom" ss:LineStyle="Continuous" ss:Weight="2" ss:Color="#0000FF"/><Border ss:Position="Top" ss:LineStyle="Dash" ss:Weight="1"/></Borders></Style>
        <Style ss:ID="sum" ss:Parent="head"><Alignment ss:Horizontal="Right" ss:Vertical="Center" ss:WrapText="1" ss:Rotate="45"/><NumberFormat ss:Format="0.0"/><Protection ss:Protected="0"/></Style>"##;
    let table = r#"<Table><Column ss:Index="3" ss:StyleID="head" ss:Width="105"/><Row ss:StyleID="head"><Cell><Data ss:Type="String">a</Data></Cell></Row>
        <Row><Cell ss:StyleID="sum"><Data ss:Type="Number">1.25</Data></Cell><Cell><Data ss:Type="String">b</Data></Cell></Row></Table>"#;
    let s = &book(styles, "", table)[0];
    let head = s.fmt_of(0, 0);
    assert_eq!((head.bold, head.underline, head.color, head.fill, head.size), (true, true, 0xFFFF0000, 0xFFDDDDDD, 24));
    assert_eq!((head.border[2].style, head.border[3].style, head.border[3].color), (5, 2, 0xFF0000FF));
    let sum = s.fmt_of(1, 0);
    assert_eq!((sum.bold, sum.align, sum.valign, sum.wrap, sum.rotation, sum.unlocked, sum.fill), (true, 3, 2, true, 45, true, 0xFFDDDDDD));
    // A whole row, and a whole column.
    assert_eq!((s.fmt_of(0, 9).fill, s.fmt_of(7, 2).fill, s.fmt_of(7, 1).fill), (0xFFDDDDDD, 0xFFDDDDDD, 0));
    assert_eq!(s.fmt_of(1, 1).size, 0);
}

#[test]
fn names_links_notes_and_formats_in_a_text() {
    let names = r#"<Names><NamedRange ss:Name="Rates" ss:RefersTo="=One!R1C1:R2C1"/></Names>"#;
    let sheet = r##"<Names><NamedRange ss:Name="Print_Titles" ss:RefersTo="='One'!R1:R2"/><NamedRange ss:Name="Own" ss:RefersTo="=One!C2"/></Names><Table>
        <Row><Cell ss:HRef="https://example.org/a#b" x:HRefScreenTip="Look"><Data ss:Type="Number">4</Data></Cell></Row>
        <Row><Cell ss:HRef="#Two!A1"><Data ss:Type="Number">5</Data><Comment ss:Author="Ann"><ss:Data><html:B>Ann:</html:B> check</ss:Data></Comment></Cell></Row>
        <Row><Cell><ss:Data ss:Type="String">H<html:Sub>2</html:Sub>O <html:Font html:Color="#FF0000">red</html:Font></ss:Data></Cell></Row>
        <Row><Cell ss:Formula="=SUM(Rates)"/><Cell ss:Formula="=SUM(R1:R2)"/></Row></Table>"##;
    let all = book("", names, sheet);
    let s = &all[0];
    assert_eq!(s.names.as_slice(), [("Rates".to_string(), "One!$A$1:$A$2".to_string())]);
    assert_eq!(s.own_names, [("Own".to_string(), "One!$B:$B".to_string())]);
    assert_eq!(s.print.names, [("_xlnm.Print_Titles".to_string(), "'One'!$1:$2".to_string())]);
    let link = s.link_at(0, 0, &all).unwrap();
    assert_eq!((link.address.as_str(), link.place.as_str(), link.tip.as_str()), ("https://example.org/a", "b", "Look"));
    assert_eq!(s.link_at(1, 0, &all).unwrap().place, "Two!A1");
    assert_eq!(s.comments[&(1, 0)], "Ann: check");
    let rich = s.rich_at(2, 0).unwrap();
    assert_eq!(s.raw(2, 0), "H2O red");
    assert!(rich.runs.iter().any(|r| r.0 == "2" && r.1.as_ref().is_some_and(|l| l.raised == -1)));
    assert_eq!((s.value_in(3, 0, &all), s.value_in(3, 1, &all)), (Value::Number(9.0), Value::Number(9.0)));
}

#[test]
fn settings_of_a_sheet() {
    let sheet = r##"<Table><Row><Cell><Data ss:Type="String">Town</Data></Cell><Cell><Data ss:Type="String">No</Data></Cell></Row>
        <Row><Cell><Data ss:Type="String">Pune</Data></Cell><Cell><Data ss:Type="Number">7</Data></Cell></Row>
        <Row ss:Hidden="1"><Cell><Data ss:Type="String">Goa</Data></Cell><Cell><Data ss:Type="Number">2</Data></Cell></Row></Table>
        <WorksheetOptions xmlns="urn:schemas-microsoft-com:office:excel"><PageSetup><Layout x:Orientation="Landscape" x:CenterHorizontal="1"/><Header x:Margin="0.3" x:Data="&amp;CTown list"/>
        <PageMargins x:Left="0.4"/></PageSetup><FitToPage/><Print><FitHeight>0</FitHeight><PaperSizeIndex>9</PaperSizeIndex><Gridlines/></Print><Zoom>85</Zoom><DoNotDisplayGridlines/>
        <FreezePanes/><SplitHorizontal>1</SplitHorizontal></WorksheetOptions>
        <PageBreaks xmlns="urn:schemas-microsoft-com:office:excel"><RowBreaks><RowBreak><Row>20</Row></RowBreak></RowBreaks></PageBreaks>
        <AutoFilter x:Range="R1C1:R3C2" xmlns="urn:schemas-microsoft-com:office:excel"><AutoFilterColumn x:Index="2" x:Type="Custom"><AutoFilterCondition x:Operator="GreaterThan" x:Value="5"/></AutoFilterColumn></AutoFilter>
        <DataValidation xmlns="urn:schemas-microsoft-com:office:excel"><Range>R2C1:R9C1</Range><Type>List</Type><Value>&quot;Pune,Goa&quot;</Value><ErrorMessage>No such town</ErrorMessage></DataValidation>
        <ConditionalFormatting xmlns="urn:schemas-microsoft-com:office:excel"><Range>R2C2:R9C2</Range><Condition><Qualifier>Greater</Qualifier><Value1>RC[1]+5</Value1><Format Style='color:red;font-weight:700;background:#FFFF00'/></Condition></ConditionalFormatting>"##;
    let s = &book("", "", sheet)[0];
    for part in ["horizontalCentered=\"1\"", "gridLines=\"1\"", "left=\"0.4\"", "header=\"0.3\"", "paperSize=\"9\"", "fitToHeight=\"0\"", "orientation=\"landscape\"", "<oddHeader>&amp;CTown list</oddHeader>", "<brk id=\"20\""] {
        assert!(s.print.xml.contains(part), "{part} is not in {}", s.print.xml);
    }
    assert!(s.print.fit && s.hide_gridlines);
    assert_eq!((s.freeze_rows, s.kept.zoom()), (1, Some(85)));
    let f = s.filter.as_ref().unwrap();
    assert_eq!((f.row, f.c1, f.c2), (0, 0, 1));
    // The filter hides the row with 2, and no hand did.
    assert!(!f.passes(s, 2) && f.passes(s, 1) && s.hidden_rows.is_empty());
    assert_eq!((s.validations[0].items.join("|"), s.validations[0].error.as_str(), s.validations[0].r2), ("Pune|Goa".to_string(), "No such town", 8));
    let c = &s.cond[0];
    assert_eq!((c.v1.as_str(), c.fill, c.color, c.bold), ("=C2+5", 0xFFFFFF00, 0xFFFF0000, true));
}

#[test]
fn the_code_page_that_the_file_names() {
    let mut xml = b"<?xml version=\"1.0\" encoding=\"windows-1251\"?><Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\" xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\"><Worksheet ss:Name=\"S\"><Table><Row><Cell><Data ss:Type=\"String\">".to_vec();
    xml.extend([0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
    xml.extend(b"</Data></Cell></Row></Table></Worksheet></Workbook>");
    let w = Workbook::read(&xml, "xls").unwrap();
    assert_eq!(w.book.sheets[0].raw(0, 0), "Привет");
}
