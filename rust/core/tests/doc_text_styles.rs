//! The format of text that comes from styles, text that switches a format of its style off, and settings that only the file knows.

use documents_core::doc::{docx, odt, rtf, Doc, Run};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn read(body: &str) -> Doc {
    let styles = format!(
        "<w:styles {NS}><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:rPr><w:b/><w:i/><w:caps/><w:u w:val=\"single\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:styleId=\"Base\"><w:name w:val=\"Base\"/><w:rPr><w:smallCaps/><w:color w:val=\"FF0000\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:styleId=\"Mark\"><w:name w:val=\"Mark\"/><w:basedOn w:val=\"Base\"/><w:link w:val=\"X\"/><w:rPr><w:b/><w:u w:val=\"double\"/><w:sz w:val=\"40\"/></w:rPr></w:style></w:styles>"
    );
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [("[Content_Types].xml", "<Types/>".to_string()), ("word/document.xml", format!("<w:document {NS}><w:body>{body}</w:body></w:document>")), ("word/styles.xml", styles)] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    docx::read(&z.finish().unwrap().into_inner(), false, true).unwrap()
}

fn part(d: &Doc, name: &str) -> String {
    let mut out = String::new();
    zip::ZipArchive::new(Cursor::new(docx::write(d))).unwrap().by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn r(pr: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{pr}</w:rPr><w:t>{text}</w:t></w:r>")
}

#[test]
fn text_takes_all_formats_of_its_character_style() {
    let d = read(&format!("<w:p>{}{}</w:p>", r("<w:rStyle w:val=\"Mark\"/>", "a"), r("<w:rStyle w:val=\"Mark\"/><w:u w:val=\"none\"/><w:b w:val=\"0\"/><w:lang w:val=\"de-DE\"/><w:position w:val=\"6\"/>", "b")));
    let (a, b) = (&d.paras[0].runs[0], &d.paras[0].runs[1]);
    assert!(a.b && a.u && a.u_style == 1 && a.small_caps && a.size == 20.0 && a.color == 0xFFFF0000u32 as i32);
    assert!(!b.b && !b.u && b.small_caps && b.size == 20.0);
    // The save names the style, and says only what differs from it.
    let x = part(&d, "word/document.xml");
    assert!(x.contains("<w:rPr><w:rStyle w:val=\"Mark\"/></w:rPr>"), "{x}");
    assert!(x.contains("<w:rPr><w:rStyle w:val=\"Mark\"/><w:b w:val=\"0\"/><w:u w:val=\"none\"/><w:lang w:val=\"de-DE\"/><w:position w:val=\"6\"/></w:rPr>"), "{x}");
    let s = part(&d, "word/styles.xml");
    assert!(s.contains("w:styleId=\"Mark\"") && s.contains("w:styleId=\"Base\"") && !s.contains("<w:link"));
    let again = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(again.paras[0].runs, d.paras[0].runs);
}

#[test]
fn text_can_be_plain_in_a_bold_style_in_each_format() {
    let d = read(&format!("<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>{}{}</w:p>", r("", "A"), r("<w:b w:val=\"0\"/><w:i w:val=\"0\"/><w:caps w:val=\"0\"/>", "b")));
    let check = |d: &Doc| {
        let look = d.looks.of(&d.paras[0]);
        let l: Vec<(String, bool, bool)> = d.paras[0].runs.iter().map(|r| (r.text.clone(), r.bold(&look), r.italic(&look))).collect();
        assert_eq!(l, [("A".to_string(), true, true), ("b".to_string(), false, false)]);
    };
    check(&d);
    assert!(d.paras[0].runs[0].caps && d.paras[0].runs[0].u && !d.paras[0].runs[1].caps && d.paras[0].runs[1].u);
    assert_eq!(d.paras[0].runs[1].off, Run::NOT_BOLD | Run::NOT_ITALIC);
    check(&docx::read(&docx::write(&d), false, true).unwrap());
    check(&odt::read(&odt::write(&d), false).unwrap());
    check(&rtf::read(&rtf::write(&d)).unwrap());
}
