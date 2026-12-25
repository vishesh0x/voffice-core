//! Hidden text: read, kept in a save, not in plain formats, and not touched by the caret.

use documents_core::doc::{self, docx, odt, rtf, runs, Doc, PStyle, Para, Run};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::file::{open_bytes, prepare};
use std::io::Write;

fn docx_file(body: &str, styles: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    for (n, t) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.into()),
        ("word/_rels/document.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.into()),
        ("word/styles.xml", format!("<w:styles {w}>{styles}</w:styles>")),
        ("word/document.xml", format!("<w:document {w}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// The runs as (text, hidden), and whether the paragraph end is hidden.
fn shape(d: &Doc) -> Vec<(Vec<(String, bool)>, bool)> {
    d.paras.iter().map(|p| (p.runs.iter().map(|r| (r.text.clone(), r.hidden)).collect(), p.hidden)).collect()
}

fn sample() -> Doc {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">Price: </w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t xml:space="preserve">cost 40 </w:t></w:r><w:r><w:t>100</w:t></w:r></w:p>
<w:p><w:pPr><w:rPr><w:vanish/></w:rPr></w:pPr><w:r><w:rPr><w:vanish/></w:rPr><w:t>Do not tell the client.</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Note"/></w:pPr><w:r><w:t>By style</w:t></w:r><w:r><w:rPr><w:vanish w:val="0"/></w:rPr><w:t xml:space="preserve"> seen</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:rStyle w:val="Secret"/></w:rPr><w:t>char style</w:t></w:r><w:r><w:rPr><w:webHidden/></w:rPr><w:t xml:space="preserve"> end</w:t></w:r></w:p>"#;
    let styles = r#"<w:style w:type="paragraph" w:styleId="Note"><w:name w:val="Note"/><w:rPr><w:vanish/></w:rPr></w:style><w:style w:type="character" w:styleId="Secret"><w:name w:val="Secret"/><w:rPr><w:vanish/></w:rPr></w:style>"#;
    docx::read(&docx_file(body, styles), false, true).unwrap()
}

fn t(s: &str, h: bool) -> (String, bool) {
    (s.to_string(), h)
}

#[test]
fn hidden_text_is_read_and_kept() {
    let d = sample();
    let want = vec![
        (vec![t("Price: ", false), t("cost 40 ", true), t("100", false)], false),
        (vec![t("Do not tell the client.", true)], true),
        (vec![t("By style", true), t(" seen", false)], true),
        (vec![t("char style", true), t(" end", false)], false),
    ];
    assert_eq!(shape(&d), want);
    assert_eq!(d.paras.iter().map(Para::is_hidden).collect::<Vec<_>>(), [false, true, false, false]);
    assert_eq!(shape(&docx::read(&docx::write(&d), false, true).unwrap()), want, "docx");
    assert_eq!(shape(&rtf::read(&rtf::write(&d)).unwrap()), want, "rtf");
    let o = odt::read(&odt::write(&d), false).unwrap();
    assert_eq!(shape(&o)[..2], want[..2], "odt");
    assert_eq!(o.paras.iter().map(Para::shown_text).collect::<Vec<_>>(), ["Price: 100", "", " seen", " end"]);
}

#[test]
fn plain_formats_leave_hidden_text_out() {
    let d = sample();
    let seen = d.without_hidden();
    assert_eq!(seen.paras.iter().map(Para::text).collect::<Vec<_>>(), ["Price: 100", " seen", " end"]);
    let bytes = docx::write(&d);
    for name in ["a.txt", "a.md", "a.html"] {
        let (mut c, o) = open_bytes("a.docx", bytes.clone(), None).unwrap();
        let out = String::from_utf8_lossy(&prepare(&mut c, &o, name).unwrap().bytes).into_owned();
        assert!(out.contains("Price: 100") && !out.contains("client") && !out.contains("cost"), "{name}: {out}");
    }
}

#[test]
fn hidden_sections_and_paragraphs_of_opendocument() {
    let x = r#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>
<text:p>One</text:p><text:section text:name="S" text:display="none"><text:p>In a hidden section</text:p></text:section>
<text:p><text:hidden-paragraph text:condition="ooow:1" text:is-hidden="true"/>A hidden paragraph</text:p><text:p>Two</text:p></office:text></office:body></office:document>"#;
    let documents_core::file::Content::Word(d) = open_bytes("a.fodt", x.as_bytes().to_vec(), None).unwrap().0 else { panic!() };
    assert_eq!(d.paras.iter().map(|p| (p.shown_text(), p.is_hidden())).collect::<Vec<_>>(), [("One".into(), false), (String::new(), true), (String::new(), true), ("Two".to_string(), false)]);
}

#[test]
fn the_caret_and_the_keys_pass_hidden_text() {
    let hid = |s: &str| Run { hidden: true, ..Run::plain(s) };
    let mut secret = Para::new(PStyle::Body, vec![hid("secret")]);
    secret.hidden = true;
    let d = Doc::new(vec![Para::new(PStyle::Body, vec![Run::plain("ab"), hid("XYZ"), Run::plain("cd")]), secret, Para::text_para(PStyle::Body, "end")], doc::Looks::default_looks());
    let mut e = WordEdit::new(d);
    let mut seen = Vec::new();
    let mut p = e.start_of(0);
    loop {
        seen.push((p.at.para, p.off));
        let q = e.step(p, true, false);
        if q == p {
            break;
        }
        p = q;
    }
    assert_eq!(seen, [(0, 0), (0, 1), (0, 2), (0, 6), (0, 7), (2, 0), (2, 1), (2, 2), (2, 3)]);
    // Backspace after the hidden letters takes the letter that shows, and Delete at the end does not touch the secret.
    e.head.off = 5;
    e.anchor = e.head;
    e.erase(false, false);
    assert_eq!(runs::plain(&e.doc.paras[0].runs), "aXYZcd");
    e.insert("n", Kind::Typing);
    assert_eq!(e.doc.paras[0].shown_text(), "ancd");
    assert!(e.find("XYZ", false, false).is_empty() && e.find("secret", false, false).is_empty());
    e.select_all();
    assert_eq!(e.words(), 2);
}
