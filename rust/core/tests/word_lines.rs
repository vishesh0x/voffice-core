//! Line numbers in the margin: only where the file turns them on.
use documents_core::doc::{docx, odt, Doc, Looks, PStyle, Para};
use std::io::Write;

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn docx_with(lines: &str, ppr: &str) -> Doc {
    let x = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:sectPr>{lines}</w:sectPr></w:body></w:document>"
    );
    docx::read(&zip(&[("word/document.xml", &x)]), false, true).unwrap()
}

fn odt_with(lines: &str) -> Doc {
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\"";
    let content = format!("<office:document-content {ns}><office:automatic-styles><style:style style:name=\"P1\" style:family=\"paragraph\"><style:paragraph-properties text:number-lines=\"false\"/></style:style></office:automatic-styles><office:body><office:text><text:p>One</text:p><text:p text:style-name=\"P1\">Two</text:p></office:text></office:body></office:document-content>");
    let styles = format!("<office:document-styles {ns}><office:styles>{lines}</office:styles></office:document-styles>");
    odt::read(&zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", &content), ("styles.xml", &styles)]), false).unwrap()
}

/// LibreOffice writes the line number settings into every document, turned off. They showed as numbers beside every line.
#[test]
fn settings_that_are_off_give_no_numbers() {
    assert!(!odt_with("<text:linenumbering-configuration text:number-lines=\"false\" text:offset=\"0.499cm\" style:num-format=\"1\" text:number-position=\"left\" text:increment=\"5\"/>").looks.page.line_numbers);
    assert!(!odt_with("").looks.page.line_numbers);
    // Word shows none without a w:countBy.
    assert!(!docx_with("<w:lnNumType w:distance=\"300\"/>", "").looks.page.line_numbers);
    assert!(!docx_with("<w:lnNumType w:countBy=\"0\"/>", "").looks.page.line_numbers);
}

#[test]
fn settings_that_are_on_are_kept() {
    let d = odt_with("<text:linenumbering-configuration text:increment=\"5\" text:restart-on-page=\"true\"/>");
    assert_eq!((d.looks.page.line_numbers, d.looks.page.line_step, d.looks.page.line_restart), (true, 5, true));
    assert!(d.looks.of(&d.paras[1]).no_line_numbers && !d.looks.of(&d.paras[0]).no_line_numbers);
    let d = docx_with("<w:lnNumType w:countBy=\"5\" w:restart=\"continuous\"/>", "<w:suppressLineNumbers/>");
    assert_eq!((d.looks.page.line_numbers, d.looks.page.line_step, d.looks.page.line_restart, d.paras[0].no_line_numbers), (true, 5, false, true));
    let mut m = Doc::new(vec![Para::text_para(PStyle::Body, "One"), Para { no_line_numbers: true, ..Para::text_para(PStyle::Body, "Two") }], Looks::default_looks());
    (m.looks.page.line_numbers, m.looks.page.line_step, m.looks.page.line_restart) = (true, 3, false);
    for back in [docx::read(&docx::write(&m), false, true).unwrap(), odt::read(&odt::write(&m), false).unwrap()] {
        assert_eq!((back.looks.page.line_numbers, back.looks.page.line_step, back.looks.page.line_restart), (true, 3, false));
        let off: Vec<bool> = back.paras.iter().map(|p| p.no_line_numbers || back.looks.of(p).no_line_numbers).collect();
        assert_eq!(off, [false, true]);
    }
}
