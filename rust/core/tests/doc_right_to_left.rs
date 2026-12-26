//! Paragraphs that start at the right side, and the looks that files give to Arabic, Hebrew and Hindi letters.

use documents_core::doc::{docx, geo, odt, Doc, Run};
use std::io::{Cursor, Write};

fn package(body: &str) -> Vec<u8> {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, x) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
        ("word/document.xml", format!("<w:document {w}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(x.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn hebrew(d: &Doc) -> &Run {
    d.paras[0].runs.iter().find(|r| r.text.contains('ש')).unwrap()
}

fn check(d: &Doc) {
    let rtl = |i: usize| geo::place(&d.paras[i], &d.looks.of(&d.paras[i])).rtl.unwrap_or(false);
    assert_eq!([0, 1, 2, 3].map(rtl), [true, true, true, false]);
    // The side where the lines start, and the other one.
    assert_eq!((d.paras[0].align, d.paras[1].align, d.paras[2].align), (0, 2, 1));
    let r = hebrew(d);
    assert_eq!((r.size, r.font.as_deref(), r.b, r.i), (20.0, Some("David"), true, false));
    let latin = d.paras[0].runs.iter().find(|r| r.text.contains("Latin")).unwrap();
    assert_eq!((latin.size, latin.font.as_deref(), latin.b, latin.i), (9.0, Some("Arial"), false, true));
    assert_eq!(d.paras[0].text(), "שלום Latin");
}

#[test]
fn docx_keeps_the_side_and_the_looks() {
    let look = r#"<w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="David"/><w:bCs/><w:i/><w:sz w:val="18"/><w:szCs w:val="40"/></w:rPr>"#;
    let d = docx::read_whole(&package(&format!(
        r#"<w:p><w:pPr><w:bidi/></w:pPr><w:r>{look}<w:t>שלום Latin</w:t></w:r></w:p><w:p><w:pPr><w:bidi/><w:jc w:val="right"/></w:pPr><w:r><w:t>ב</w:t></w:r></w:p><w:p><w:pPr><w:bidi/><w:jc w:val="center"/></w:pPr><w:r><w:t>ג</w:t></w:r></w:p><w:p><w:r><w:t>Left</w:t></w:r></w:p>"#
    )), false, true).unwrap();
    check(&d);
    check(&docx::read_whole(&docx::write(&d), false, true).unwrap());
}

#[test]
fn odt_keeps_the_side_and_the_looks() {
    let d = odt::read_whole(r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text"><office:automatic-styles>
<style:style style:name="P1" style:family="paragraph"><style:paragraph-properties style:writing-mode="rl-tb" fo:text-align="end"/></style:style>
<style:style style:name="P2" style:family="paragraph"><style:paragraph-properties style:writing-mode="rl-tb" fo:text-align="left"/></style:style>
<style:style style:name="P3" style:family="paragraph"><style:paragraph-properties style:writing-mode="rl-tb" fo:text-align="center"/></style:style>
<style:style style:name="T1" style:family="text"><style:text-properties fo:font-family="Arial" fo:font-size="9pt" fo:font-style="italic" style:font-family-complex="David" style:font-size-complex="20pt" style:font-weight-complex="bold" style:font-style-complex="normal"/></style:style>
</office:automatic-styles><office:body><office:text><text:p text:style-name="P1"><text:span text:style-name="T1">שלום Latin</text:span></text:p><text:p text:style-name="P2">ב</text:p><text:p text:style-name="P3">ג</text:p><text:p>Left</text:p></office:text></office:body></office:document>"##.as_bytes()).unwrap();
    check(&d);
    check(&odt::read_whole(&odt::write(&d)).unwrap());
    // From one format to the other.
    check(&docx::read_whole(&docx::write(&d), false, true).unwrap());
}
