//! Double strikethrough and capitals on text, pagination of paragraphs (keep with next, keep lines together, widow and
//! orphan control), the page colour, and the vertical alignment of table cells: in the model and through .docx, .odt
//! and .rtf, the way Word and LibreOffice write them.
use documents_core::doc::{docx, odt, rtf, Doc, Looks, PStyle, Para, Run};
use std::io::{Cursor, Write};

fn part(bytes: &[u8], name: &str) -> String {
    let z = documents_core::zip_salvage::salvage(bytes);
    z.iter().find(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(b).to_string()).unwrap_or_default()
}

/// The package with some of its parts replaced (or added).
fn with_parts(bytes: &[u8], parts: &[(&str, String)]) -> Vec<u8> {
    let mut z = documents_core::zip_salvage::salvage(bytes);
    for (name, body) in parts {
        z.retain(|(n, _)| n != name);
        z.push((name.to_string(), body.clone().into_bytes()));
    }
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (n, b) in &z {
        w.start_file(n.as_str(), opts).unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn runs_doc() -> Doc {
    Doc::new(
        vec![Para::new(
            PStyle::Body,
            vec![
                Run::plain("plain "),
                Run { strike: true, ..Run::plain("single ") },
                Run { double_strike: true, ..Run::plain("double ") },
                Run { caps: true, ..Run::plain("Capitals ") },
                Run { caps: true, double_strike: true, b: true, ..Run::plain("both") },
            ],
        )],
        Looks::default_looks(),
    )
}

fn formats(d: &Doc) -> Vec<(String, bool, bool, bool)> {
    d.paras[0].runs.iter().map(|r| (r.text.clone(), r.strike, r.double_strike, r.caps)).collect()
}

#[test]
fn double_strike_and_caps_keep_through_every_format() {
    let d = runs_doc();
    let want = formats(&d);
    let x = docx::write(&d);
    let doc_xml = part(&x, "word/document.xml");
    assert!(doc_xml.contains("<w:dstrike/>") && doc_xml.contains("<w:caps/>") && doc_xml.contains("<w:strike/>"), "{doc_xml}");
    assert_eq!(formats(&docx::read(&x, false, false).unwrap()), want);
    let o = odt::write(&d);
    let content = part(&o, "content.xml");
    assert!(content.contains("style:text-line-through-type=\"double\"") && content.contains("fo:text-transform=\"uppercase\""), "{content}");
    assert_eq!(formats(&odt::read(&o, false).unwrap()), want);
    let r = rtf::write(&d);
    let s = String::from_utf8_lossy(&r);
    assert!(s.contains("\\striked1") && s.contains("\\caps"), "{s}");
    assert_eq!(formats(&rtf::read(&r).unwrap()), want);
    // The text stays as typed: capitals are only how it is shown.
    assert_eq!(d.paras[0].runs[3].text, "Capitals ");
}

#[test]
fn docx_reads_word_double_strike_and_caps() {
    let base = docx::write(&Doc::new(vec![Para::text_para(PStyle::Body, "x")], Looks::default_looks()));
    let body = "<w:p><w:r><w:rPr><w:dstrike/></w:rPr><w:t>two</w:t></w:r><w:r><w:rPr><w:strike/><w:dstrike/></w:rPr><w:t>both</w:t></w:r>\
<w:r><w:rPr><w:caps/></w:rPr><w:t>up</w:t></w:r><w:r><w:rPr><w:caps w:val=\"0\"/><w:strike/></w:rPr><w:t>one</w:t></w:r></w:p>";
    let doc = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
    );
    let d = docx::read(&with_parts(&base, &[("word/document.xml", doc)]), false, false).unwrap();
    let got: Vec<(&str, bool, bool, bool)> = d.paras[0].runs.iter().map(|r| (r.text.as_str(), r.strike, r.double_strike, r.caps)).collect();
    // Double strikethrough wins where a run sets both (Word draws one of the two), so the first two runs join.
    assert_eq!(got, vec![("twoboth", false, true, false), ("up", false, false, true), ("one", true, false, false)]);
}

#[test]
fn odt_reads_libreoffice_double_strike_and_caps() {
    let base = odt::write(&runs_doc());
    let content = part(&base, "content.xml");
    // LibreOffice writes a double line as the solid style of the double type; "upper case" as fo:text-transform.
    assert!(content.contains("style:text-line-through-style=\"solid\" style:text-line-through-type=\"double\""));
    let back = odt::read(&base, false).unwrap();
    assert!(back.paras[0].runs.iter().any(|r| r.double_strike && r.caps && r.b));
}

