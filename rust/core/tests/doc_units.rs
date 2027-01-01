//! Lengths with a unit in Word files ("28.35pt", "2cm"), as the strict form of the format has them.
use documents_core::doc::{docx, Doc};
use std::io::{Cursor, Write};

const NS: &str = "xmlns:w=\"http://purl.oclc.org/ooxml/wordprocessingml/main\"";

fn read(body: &str) -> Doc {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let styles = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:rPr><w:sz w:val=\"12pt\"/></w:rPr></w:style>";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in [
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>")),
        ("_rels/.rels", format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"{rel}/officeDocument\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/_rels/document.xml.rels", format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"s\" Type=\"{rel}/styles\" Target=\"styles.xml\"/></Relationships>")),
        ("word/styles.xml", format!("{head}<w:styles {NS}>{styles}</w:styles>")),
        ("word/document.xml", format!("{head}<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"500pt\" w:h=\"10in\"/><w:pgMar w:top=\"1in\" w:right=\"2.54cm\" w:bottom=\"25.4mm\" w:left=\"3pc\" w:header=\"36pt\" w:footer=\"36pt\"/><w:cols w:num=\"2\" w:space=\"20pt\"/></w:sectPr></w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    docx::read(&z.finish().unwrap().into_inner(), false, false).unwrap()
}

#[test]
fn lengths_can_have_a_unit() {
    let mut d = read(
        "<w:p><w:pPr><w:spacing w:before=\"18pt\" w:after=\"1pi\"/><w:ind w:start=\"2cm\" w:hanging=\"10pt\"/><w:tabs><w:tab w:val=\"start\" w:pos=\"3in\"/></w:tabs></w:pPr>\
         <w:r><w:rPr><w:sz w:val=\"20pt\"/><w:spacing w:val=\"-1pt\"/><w:w w:val=\"80%\"/></w:rPr><w:t>12pt</w:t></w:r><w:r><w:t>x</w:t></w:r></w:p>\
         <w:tbl><w:tblPr><w:tblW w:w=\"50%\" w:type=\"pct\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"100pt\"/><w:gridCol w:w=\"50pt\"/></w:tblGrid>\
         <w:tr><w:trPr><w:trHeight w:val=\"40pt\" w:hRule=\"exact\"/></w:trPr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
    );
    for what in ["read", "saved"] {
        let p = &d.looks.page;
        assert_eq!([p.w, p.h, p.top, p.right, p.bottom, p.left, p.head_at, p.col_gap].map(|v| v.round() as i32), [500, 720, 72, 72, 72, 36, 36, 20], "{what}");
        let q = &d.paras[0];
        let at = documents_core::doc::geo::place(q, &d.looks.of(q));
        assert_eq!((q.before, q.after, at.left.round(), at.first, at.stops[0].at), (Some(18.0), Some(12.0), 57.0, -10.0, 216.0), "{what}");
        assert_eq!((q.runs[0].text.as_str(), q.runs[0].size), ("12pt", 20.0), "{what}");
        assert_eq!(d.looks.of(q).size_pt, 12.0, "{what}");
        let xml = {
            let z = documents_core::platform_logic::zip_read(&docx::write(&d)).unwrap();
            String::from_utf8(z.into_iter().find(|(n, _)| n == "word/document.xml").unwrap().1).unwrap()
        };
        assert!(xml.contains("<w:spacing w:val=\"-20\"/>") && xml.contains("<w:w w:val=\"80\"/>"), "{what}: {xml}");
        let t = d.paras[1].table.as_ref().unwrap();
        assert_eq!(t.fractions().iter().map(|f| (f * 30.0).round()).collect::<Vec<_>>(), [20.0, 10.0], "{what}");
        assert_eq!(t.place.as_ref().unwrap().heights, [(0, 40.0, true)], "{what}");
        d = docx::read(&docx::write(&d), false, false).unwrap();
    }
}

#[test]
fn a_bad_length_is_no_length() {
    let d = read("<w:p><w:pPr><w:spacing w:before=\"pt\" w:after=\"1e99cm\"/><w:ind w:start=\"5 apples\"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>");
    let q = &d.paras[0];
    assert!(q.before.is_none_or(|v| v.is_finite()) && q.after.is_none_or(f32::is_finite));
}
