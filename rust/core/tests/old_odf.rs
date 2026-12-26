//! Files of OpenOffice 1 and OpenOffice 3, and the sections and indexes of a text.

use documents_core::file::{open_bytes, Content};
use documents_core::{doc, odf_crypto};
use std::io::{Cursor, Read, Write};

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, b) in parts {
        let o = zip::write::SimpleFileOptions::default();
        z.start_file(*n, if *n == "mimetype" { o.compression_method(zip::CompressionMethod::Stored) } else { o }).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(b: &[u8], name: &str) -> String {
    let mut s = Vec::new();
    zip::ZipArchive::new(Cursor::new(b)).unwrap().by_name(name).unwrap().read_to_end(&mut s).unwrap();
    String::from_utf8_lossy(&s).into_owned()
}

fn old(class: &str, mime: &str, styles: &str, body: &str) -> Vec<u8> {
    let ns: String = [("office", "2000/office"), ("style", "2000/style"), ("text", "2000/text"), ("table", "2000/table"), ("draw", "2000/drawing")].iter().map(|(p, u)| format!(" xmlns:{p}=\"http://openoffice.org/{u}\"")).collect();
    let content = format!("<office:document-content{ns} xmlns:fo=\"http://www.w3.org/1999/XSL/Format\" xmlns:svg=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" office:class=\"{class}\" office:version=\"1.0\"><office:automatic-styles>{styles}</office:automatic-styles><office:body>{body}</office:body></office:document-content>");
    zip(&[("mimetype", mime), ("content.xml", &content)])
}

#[test]
fn a_text_of_openoffice_1_opens() {
    let f = old(
        "text",
        "application/vnd.sun.xml.writer",
        "<style:style style:name=\"P1\" style:family=\"paragraph\"><style:properties fo:text-align=\"center\" fo:margin-top=\"0.5inch\" fo:font-weight=\"bold\" style:text-underline=\"single\"/></style:style>",
        "<text:h text:level=\"2\">Head</text:h><text:p text:style-name=\"P1\">Body<text:tab-stop/>end<text:footnote><text:footnote-citation>1</text:footnote-citation><text:footnote-body><text:p>Note</text:p></text:footnote-body></text:footnote></text:p><text:ordered-list><text:list-item><text:p>One</text:p></text:list-item></text:ordered-list>",
    );
    let (content, origin) = open_bytes("a.sxw", f, None).unwrap();
    let Content::Word(d) = content else { panic!("no text") };
    assert!(origin.as_copy && origin.format == "odt");
    assert_eq!(d.paras[0].style.outline(), 2);
    let p = &d.paras[1];
    assert_eq!((p.align, Some(d.looks.of(p).before.round())), (1, Some(36.0)));
    assert!(p.runs[0].text.starts_with("Body\tend"));
    assert_eq!(d.footnotes, ["Note"]);
    assert_eq!(d.paras[2].runs[0].text, "One");
}

#[test]
fn a_sheet_of_openoffice_1_opens() {
    let f = old(
        "spreadsheet",
        "application/vnd.sun.xml.calc",
        "",
        "<table:table table:name=\"T\"><table:table-row><table:table-cell table:value-type=\"float\" table:value=\"4\"><text:p>4</text:p></table:table-cell><table:table-cell table:value-type=\"float\" table:formula=\"=[.A1]*2\" table:value=\"8\"><text:p>8</text:p></table:table-cell></table:table-row></table:table>",
    );
    let (content, _) = open_bytes("a.sxc", f, None).unwrap();
    let Content::Sheet(w) = content else { panic!("no sheet") };
    assert_eq!((w.book.sheets[0].raw(0, 0), w.book.sheets[0].raw(0, 1)), ("4".into(), "=A1*2".into()));
}

#[test]
fn sections_and_indexes_stay_around_their_text() {
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"";
    let f = zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &format!("<office:document-content {ns}><office:automatic-styles><style:style style:name=\"Sect1\" style:family=\"section\"><style:section-properties><style:columns fo:column-count=\"2\"/></style:section-properties></style:style></office:automatic-styles><office:body><office:text>\
<text:p>Before</text:p><text:section text:style-name=\"Sect1\" text:name=\"Section1\" text:protected=\"true\"><text:p>In</text:p><text:section text:name=\"Deep\"><text:p>Deeper</text:p></text:section></text:section><text:p>Between</text:p>\
<text:table-of-content text:name=\"Contents\"><text:table-of-content-source text:outline-level=\"3\"/><text:index-body><text:index-title text:name=\"Head\"><text:p>Contents</text:p></text:index-title><text:p>Line 1</text:p></text:index-body></text:table-of-content><text:p>After</text:p></office:text></office:body></office:document-content>")),
    ]);
    let d = doc::odt::read(&f, false).unwrap();
    assert!(d.sections.is_empty() && d.paras.iter().all(|p| !p.section_break));
    let out = doc::odt::write(&d);
    let c = part(&out, "content.xml");
    let order = ["Before<", "text:protected=\"true\"", "In<", "text:name=\"Deep\"", "Deeper<", "</text:section></text:section>", "Between<", "<text:table-of-content ", "text:outline-level=\"3\"", "<text:index-body><text:index-title", "Contents<", "</text:index-title>", "Line 1<", "</text:index-body></text:table-of-content>", "After<"];
    let mut at = 0;
    for w in order {
        at += c[at..].find(w).unwrap_or_else(|| panic!("{w} in {c}"));
    }
    assert!(c.contains("fo:column-count=\"2\"") && !c.contains("master-page-name"));
    // A second save is the same.
    assert_eq!(part(&doc::odt::write(&doc::odt::read(&out, false).unwrap()), "content.xml"), c);
}

#[test]
fn keys_are_no_password() {
    let f = zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", "x"), ("META-INF/manifest.xml", "<m:manifest xmlns:m=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"><m:keyinfo><m:PGPData/></m:keyinfo><m:file-entry m:full-path=\"content.xml\"><m:encryption-data/></m:file-entry></m:manifest>")]);
    assert!(odf_crypto::decrypt(&f, "x").unwrap_err().contains("OpenPGP"));
}

#[test]
fn an_empty_page_style_starts_no_page() {
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"";
    let f = zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &format!("<office:document-content {ns}><office:automatic-styles><style:style style:name=\"P1\" style:family=\"paragraph\" style:master-page-name=\"\"/></office:automatic-styles><office:body><office:text><text:p text:style-name=\"P1\">A</text:p><text:p text:style-name=\"P1\">B</text:p></office:text></office:body></office:document-content>")),
    ]);
    assert!(doc::odt::read(&f, false).unwrap().paras.iter().all(|p| !p.page_break));
}
