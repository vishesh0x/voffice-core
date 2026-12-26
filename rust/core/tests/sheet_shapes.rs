//! Shapes on sheets, and the fonts of cells, in the files of each program.

use documents_core::cell_look::look;
use documents_core::xlsx::{self, Workbook};
use documents_core::{ods, Book};
use std::io::{Cursor, Write};

const CT: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn file(drawing: &str) -> Vec<u8> {
    let rel = |list: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{list}</Relationships>"#);
    package(&[
        ("[Content_Types].xml", CT),
        ("_rels/.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml"/>"#))),
        ("xl/workbook.xml", &format!(r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{R}"><sheets><sheet name="One" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{R}/styles" Target="styles.xml"/>"#))),
        (
            "xl/styles.xml",
            r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="10"/><name val="Arial"/></font><font><strike/><sz val="14"/><name val="Georgia"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0"><alignment horizontal="left" indent="2"/></xf></cellXfs></styleSheet>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            &format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{R}"><cols><col min="1" max="1" width="20" customWidth="1"/></cols><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Hello</t></is></c></row></sheetData><drawing r:id="rId1"/></worksheet>"#),
        ),
        ("xl/worksheets/_rels/sheet1.xml.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/drawing" Target="../drawings/drawing1.xml"/>"#))),
        ("xl/drawings/drawing1.xml", drawing),
        ("xl/drawings/_rels/drawing1.xml.rels", &rel(&format!(r#"<Relationship Id="rId7" Type="{R}/hyperlink" Target="https://example.org/?a=1&amp;b=2" TargetMode="External"/><Relationship Id="rId8" Type="{R}/image" Target="../media/image1.png"/>"#))),
        ("xl/media/image1.png", "not a picture"),
    ])
}

fn drawing() -> String {
    format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{R}"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="Box 1" descr="A note"><a:hlinkClick r:id="rId7"/></xdr:cNvPr><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="5000000" y="700000"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Words &amp; more</a:t></a:r></a:p></xdr:txBody></xdr:sp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    )
}

fn check(w: &Workbook) {
    let s = &w.sheets[0];
    assert_eq!(s.objects.len(), 1);
    let o = &s.objects[0];
    assert_eq!((o.place.col, o.place.row), (1, 2));
    let p = &o.shapes[0];
    // The shape fills its box, whatever size the file says beside it.
    assert!(p.x.abs() < 1e-3 && p.y.abs() < 1e-3 && (p.w - 1.0).abs() < 1e-3 && (p.h - 1.0).abs() < 1e-3, "{p:?}");
    assert_eq!((p.lines[0].text.as_str(), p.fill), ("Words & more", Some(0xFFFF_0000u32 as i32)));
}

#[test]
fn a_text_box_shows_and_goes_back_into_the_file() {
    let w = xlsx::read(&file(&drawing())).unwrap();
    check(&w);
    let saved = xlsx::write(&w).unwrap();
    let again = xlsx::read(&saved).unwrap();
    check(&again);
    // The link of the shape stays.
    let mut z = zip::ZipArchive::new(Cursor::new(saved)).unwrap();
    let mut t = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/drawings/_rels/drawing1.xml.rels").unwrap(), &mut t).unwrap();
    assert!(t.contains("https://example.org/?a=1&amp;b=2"), "{t}");
    // A row above it moves it.
    let mut b = Book::new(false);
    b.sheets = again.sheets;
    b.sheets[0].insert_row(0);
    assert_eq!(b.sheets[0].objects[0].place.row, 3);
}

#[test]
fn an_object_only_for_the_screen_says_so_and_a_hidden_one_does_not_show() {
    let open = |from: &str, to: &str| {
        let d = drawing();
        assert!(d.contains(from));
        xlsx::read(&file(&d.replace(from, to))).unwrap()
    };
    assert!(!open("Box 1", "Box 1").sheets[0].objects[0].screen_only);
    let w = open("<xdr:clientData/>", r#"<xdr:clientData fPrintsWithSheet="0"/>"#);
    assert!(w.sheets[0].objects[0].screen_only);
    let again = xlsx::read(&xlsx::write(&w).unwrap()).unwrap();
    assert!(again.sheets[0].objects[0].screen_only);
    // The hidden one stays in the file.
    let w = open(r#"name="Box 1""#, r#"name="Box 1" hidden="1""#);
    assert!(w.sheets[0].objects[0].shapes.is_empty() && w.sheets[0].objects[0].name.is_empty());
    let again = xlsx::read(&xlsx::write(&w).unwrap()).unwrap();
    assert!(again.sheets[0].objects.len() == 1 && again.sheets[0].objects[0].shapes.is_empty());
}

#[test]
fn damaged_drawings_do_no_harm() {
    for d in [String::new(), "<x".into(), drawing().replace("<xdr:col>1</xdr:col>", "<xdr:col>99999999999</xdr:col>"), drawing().replace("cx=\"100\"", "cx=\"-1e99\""), drawing().replace("</xdr:twoCellAnchor>", ""), drawing().replace("rId7", "rId8")] {
        if let Ok(w) = xlsx::read(&file(&d)) {
            xlsx::read(&xlsx::write(&w).unwrap()).unwrap();
        }
    }
}

#[test]
fn cells_keep_their_font_in_open_document_files() {
    let w = xlsx::read(&file(&drawing())).unwrap();
    let s = &w.sheets[0];
    assert_eq!(s.usual_font(), ("Arial".to_string(), 20));
    let o = ods::read(&ods::write(&w).unwrap()).unwrap();
    let t = &o.sheets[0];
    assert_eq!(t.usual_font(), ("Arial".to_string(), 20));
    let f = t.fmt_of(0, 0);
    let l = look(f.look).unwrap();
    assert_eq!((f.size, l.font_name(), l.strike(), l.indent()), (28, Some("Georgia"), true, 2));
    assert!((t.col_width(0).unwrap() - 20.0).abs() < 0.01);
    // And from there back into an Excel file.
    let x = xlsx::read(&xlsx::write(&o).unwrap()).unwrap();
    let (f, s) = (x.sheets[0].fmt_of(0, 0), &x.sheets[0]);
    assert_eq!((s.usual_font(), look(f.look).unwrap().font_name().map(str::to_string)), (("Arial".to_string(), 20), Some("Georgia".to_string())));
}
