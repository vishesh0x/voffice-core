//! Shapes, form controls, embedded documents and what a file says about its pictures stay in a saved .xlsx file, and go
//! with the cells. The file here is made by hand.
use documents_core::xlsx;
use std::collections::BTreeMap;
use std::io::{Read, Write};

fn unzip(b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), v)
        })
        .collect()
}

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn corner(tag: &str, c: u32, r: u32) -> String {
    format!("<xdr:{tag}><xdr:col>{c}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>")
}

fn file() -> Vec<u8> {
    let rels = |list: &[(&str, &str, &str)]| {
        let l: String = list.iter().map(|(id, kind, to)| format!("<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{to}\"{}/>", if to.starts_with("https:") { " TargetMode=\"External\"" } else { "" })).collect();
        format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>")
    };
    let button = "<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"1025\" name=\"Check Box 1\"><a:extLst><a:ext uri=\"{63B3BB69-23CF-44E3-9099-C40C66FF867C}\"><a14:compatExt spid=\"_x0000_s1025\"/></a:ext></a:extLst></xdr:cNvPr><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:rPr lang=\"en\"/><a:t>I agree</a:t></a:r></a:p></xdr:txBody></xdr:sp>";
    let drawing = format!(
        "<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{R}\">\
<xdr:twoCellAnchor editAs=\"absolute\">{}{}<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"2\" name=\"Arrow\" descr=\"To the total\"><a:hlinkClick r:id=\"rId2\"/></xdr:cNvPr><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x=\"1\" y=\"1\"/><a:ext cx=\"5\" cy=\"5\"/></a:xfrm><a:prstGeom prst=\"rightArrow\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"FF8800\"/></a:solidFill></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:rPr lang=\"en\" sz=\"1400\"/><a:t>Look &amp; see</a:t></a:r></a:p></xdr:txBody></xdr:sp><xdr:clientData fPrintsWithSheet=\"0\"/></xdr:twoCellAnchor>\
<xdr:twoCellAnchor editAs=\"oneCell\">{}{}<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"3\" name=\"Logo\" descr=\"Our logo\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"rId1\"/><a:srcRect l=\"10000\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"914400\" cy=\"914400\"/></a:xfrm><a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:twoCellAnchor>\
<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" Requires=\"a14\"><xdr:twoCellAnchor>{}{}{button}<xdr:clientData/></xdr:twoCellAnchor></mc:Choice><mc:Fallback/></mc:AlternateContent></xdr:wsDr>",
        corner("from", 1, 2), corner("to", 4, 6), corner("from", 5, 2), corner("to", 6, 5), corner("from", 1, 8), corner("to", 3, 9)
    );
    let vml = "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><v:shapetype id=\"_x0000_t201\" o:spt=\"201\"/>\
<v:shape id=\"_x0000_s1025\" type=\"#_x0000_t201\" style=\"position:absolute\"><v:textbox><div>I agree</div></v:textbox><x:ClientData ObjectType=\"Checkbox\"><x:Anchor>1, 0, 8, 0, 3, 0, 9, 0</x:Anchor><x:Checked>1</x:Checked></x:ClientData></v:shape>\
<v:shape id=\"_x0000_s1026\" type=\"#_x0000_t202\"><x:ClientData ObjectType=\"Note\"><x:Row>0</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>";
    let sheet = format!(
        "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{R}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData>\
<drawing r:id=\"rId1\"/><legacyDrawing r:id=\"rId2\"/><mc:AlternateContent><mc:Choice Requires=\"x14\"><controls><mc:AlternateContent><mc:Choice Requires=\"x14\"><control shapeId=\"1025\" r:id=\"rId4\" name=\"Check Box 1\"><controlPr defaultSize=\"0\"><anchor moveWithCells=\"1\"><from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></from><to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>9</xdr:row><xdr:rowOff>0</xdr:rowOff></to></anchor></controlPr></control></mc:Choice></mc:AlternateContent></controls></mc:Choice></mc:AlternateContent></worksheet>"
    );
    let parts: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/xl/ctrlProps/ctrlProp1.xml\" ContentType=\"application/vnd.ms-excel.controlproperties+xml\"/></Types>".into()),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!("<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{R}\"><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(&[("rId1", "drawing", "../drawings/drawing1.xml"), ("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"), ("rId3", "comments", "../comments1.xml"), ("rId4", "ctrlProp", "../ctrlProps/ctrlProp1.xml")])),
        ("xl/comments1.xml", "<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors><author>A</author></authors><commentList><comment ref=\"A1\" authorId=\"0\"><text><t>Hi</t></text></comment></commentList></comments>".into()),
        ("xl/ctrlProps/ctrlProp1.xml", "<formControlPr xmlns=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\" objectType=\"CheckBox\" checked=\"Checked\" lockText=\"1\"/>".into()),
        ("xl/drawings/drawing1.xml", drawing),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "image", "../media/image1.png"), ("rId2", "hyperlink", "https://example.com/total")])),
        ("xl/drawings/vmlDrawing1.vml", vml.into()),
        ("xl/media/image1.png", "not a real picture".into()),
    ];
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn text(z: &BTreeMap<String, Vec<u8>>, n: &str) -> String {
    String::from_utf8(z.get(n).unwrap_or_else(|| panic!("no part {n} in {:?}", z.keys())).clone()).unwrap()
}

#[test]
fn shapes_controls_and_the_look_of_pictures_stay_in_a_saved_file() {
    let wb = xlsx::read(&file()).unwrap();
    let s = &wb.sheets[0];
    assert_eq!((s.objects.len(), s.pictures.len()), (2, 1));
    assert_eq!(s.objects[0].name, "To the total");
    assert_eq!(s.objects[0].shapes[0].lines[0].text, "Look & see");
    assert!((s.objects[0].shapes[0].w - 1.0).abs() < 1e-3, "the shape fills its place");
    assert_eq!((s.objects[1].place.row, s.objects[1].place.col), (8, 1));

    let out = xlsx::write(&wb).unwrap();
    let z = unzip(&out);
    for (n, b) in &z {
        if n.ends_with("xml") || n.ends_with("rels") || n.ends_with("vml") {
            assert_eq!(String::from_utf8_lossy(b).matches("{rel:").count(), 0, "{n}");
        }
    }
    let d = text(&z, "xl/drawings/drawing1.xml");
    for t in ["editAs=\"absolute\"", "fPrintsWithSheet=\"0\"", "rightArrow", "Look &amp; see", "descr=\"Our logo\"", "<a:srcRect l=\"10000\"/>", "prst=\"ellipse\"", "editAs=\"oneCell\"", "_x0000_s1025"] {
        assert!(d.contains(t), "{t} in {d}");
    }
    assert!(text(&z, "xl/drawings/_rels/drawing1.xml.rels").contains("https://example.com/total"));
    let sheet = text(&z, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<control shapeId=\"1025\"") && sheet.find("<legacyDrawing ") < sheet.find("<controls>"), "{sheet}");
    let vml = text(&z, "xl/drawings/vmlDrawing1.vml");
    assert!(vml.contains("ObjectType=\"Checkbox\"") && vml.contains("I agree"), "{vml}");
    assert_eq!(vml.matches("ObjectType=\"Note\"").count(), 1, "the note is there once");
    assert!(vml.contains("id=\"_x0000_s1026\""), "the note has a number of its own: {vml}");
    let ctrl = z.keys().find(|n| n.starts_with("xl/ctrlProps/")).unwrap();
    assert!(text(&z, ctrl).contains("checked=\"Checked\""));
    assert!(text(&z, "[Content_Types].xml").contains("controlproperties+xml"));

    // A second save writes the same.
    let again = unzip(&xlsx::write(&xlsx::read(&out).unwrap()).unwrap());
    assert_eq!(text(&again, "xl/drawings/drawing1.xml"), d);
    assert_eq!(text(&again, "xl/worksheets/sheet1.xml"), sheet);
}

#[test]
fn objects_go_with_their_rows() {
    let mut wb = xlsx::read(&file()).unwrap();
    wb.sheets[0].insert_row(1);
    wb.sheets[0].insert_row(1);
    assert_eq!(wb.sheets[0].objects[1].place.row, 10);
    let z = unzip(&xlsx::write(&wb).unwrap());
    let sheet = text(&z, "xl/worksheets/sheet1.xml");
    let from = &sheet[sheet.find("<from").unwrap()..sheet.find("</from>").unwrap()];
    assert!(from.contains("<xdr:row>10</xdr:row>"), "{from}");
    assert!(text(&z, "xl/drawings/vmlDrawing1.vml").contains("<x:Anchor>1, 0, 10, 0, 3, 0, 11, 0</x:Anchor>"));
}

#[test]
fn a_picture_with_a_new_size_keeps_its_crop() {
    let mut wb = xlsx::read(&file()).unwrap();
    let p = &mut wb.sheets[0].pictures[0];
    (p.cx, p.cy) = (1_828_800, 1_000_000);
    let z = unzip(&xlsx::write(&wb).unwrap());
    let d = text(&z, "xl/drawings/drawing1.xml");
    assert!(d.contains("<a:ext cx=\"1828800\" cy=\"1000000\"/>") && d.contains("srcRect"), "{d}");
}

#[test]
fn what_is_over_the_cells_has_the_order_of_the_file() {
    use documents_core::charts::KeptChart;
    use documents_core::sheet_objects::{over_cells, Over, SheetObject};
    let object = |over| {
        let mut o = SheetObject::default();
        o.name = "Note".into();
        (o.place.cx, o.place.cy) = (10, 10);
        o.over = over;
        o
    };
    let mut s = documents_core::sheet::Sheet::default();
    s.charts = vec![Default::default()];
    s.kept_charts = vec![KeptChart::default()];
    s.objects = vec![object((1, 0)), SheetObject::default(), object((1, 1)), object((9, 9))];
    assert_eq!(
        over_cells(&s, 2),
        [Over::Picture(0), Over::Object(0), Over::Chart(0), Over::Object(2), Over::Picture(1), Over::Chart(1), Over::Object(3)],
        "an object without a size does not show; one over more pictures than there are comes last"
    );
    s.objects.clear();
    assert_eq!(over_cells(&s, 1), [Over::Picture(0), Over::Chart(0), Over::Chart(1)]);
}
