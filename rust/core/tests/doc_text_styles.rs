//! The format of text that comes from styles, text that switches a format of its style off, and settings that only the file knows.

use documents_core::doc::{docx, odt, rtf, Doc, Run};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn read(body: &str) -> Doc {
    let styles = format!(
        "<w:styles {NS}><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:rPr><w:b/><w:i/><w:caps/><w:u w:val=\"single\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Blue\"><w:name w:val=\"Blue\"/><w:rPr><w:color w:val=\"0000FF\"/></w:rPr></w:style>\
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
fn text_can_have_the_automatic_colour_in_a_coloured_style_in_each_format() {
    let d = read(&format!("<w:p><w:pPr><w:pStyle w:val=\"Blue\"/></w:pPr>{}{}{}</w:p>", r("", "a"), r("<w:color w:val=\"auto\"/>", "b"), r("<w:rStyle w:val=\"Mark\"/><w:color w:val=\"auto\"/>", "c")));
    let check = |d: &Doc| {
        let look = d.looks.of(&d.paras[0]);
        let l: Vec<(String, i32)> = d.paras[0].runs.iter().map(|r| (r.text.clone(), r.ink(&look))).collect();
        assert_eq!(l, [("a".to_string(), 0xFF0000FFu32 as i32), ("b".to_string(), 0), ("c".to_string(), 0)]);
    };
    check(&d);
    assert_eq!(d.paras[0].runs[1].off, Run::NOT_COLOR);
    assert_eq!(part(&d, "word/document.xml").matches("<w:color w:val=\"auto\"/>").count(), 2);
    check(&docx::read(&docx::write(&d), false, true).unwrap());
    check(&odt::read(&odt::write(&d), false).unwrap());
    check(&rtf::read(&rtf::write(&d)).unwrap());
    // In a style without a colour there is nothing to switch off.
    assert_eq!(read(&format!("<w:p>{}</w:p>", r("<w:color w:val=\"auto\"/>", "a"))).paras[0].runs[0].off, 0);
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

#[test]
fn bold_switches_off_and_on_in_a_bold_style() {
    use documents_core::core_more::{runs_all_have, runs_toggle};
    let bold = Run::NOT_BOLD;   // the style gives bold
    let one = [Run::plain("abcd")];
    assert!(runs_all_have(&one, 0, 4, 0, bold) && !runs_all_have(&one, 0, 4, 1, bold) && !runs_all_have(&one, 0, 4, 0, 0));
    let cut = runs_toggle(&one, 1, 3, 0, bold);
    assert_eq!(cut.iter().map(|r| (r.text.as_str(), r.b, r.off)).collect::<Vec<_>>(), [("a", false, 0), ("bc", false, bold), ("d", false, 0)]);
    assert!(!runs_all_have(&cut, 0, 4, 0, bold) && !runs_all_have(&cut, 1, 3, 0, bold));
    // All of it bold again is the text as it was.
    assert_eq!(runs_toggle(&cut, 0, 4, 0, bold), one);
    // Without such a style, and for italic in it, as before.
    let b = runs_toggle(&one, 0, 4, 0, 0);
    assert!(b[0].b && b[0].off == 0 && !runs_toggle(&b, 0, 4, 0, 0)[0].b);
    assert!(runs_toggle(&one, 0, 4, 1, bold)[0].i);
}
