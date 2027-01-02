//! The space between paragraphs that a Word file leaves to Word: automatic space (text from web pages), spaces in lines, indents in
//! letters, and no space between paragraphs of one style.

use documents_core::doc::{docx, odt, Doc, Para};
use documents_core::edit::place::spaces;
use std::io::{Cursor, Write};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn word(body: &str, settings: &str) -> Vec<u8> {
    let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"/>");
    let rels = |s: String| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{s}</Relationships>");
    let style = |id: &str, p: &str| format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{id}\"/><w:basedOn w:val=\"Normal\"/><w:pPr>{p}</w:pPr></w:style>");
    let parts = [
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_string()),
        ("_rels/.rels", rels(rel("a", "officeDocument", "word/document.xml"))),
        ("word/_rels/document.xml.rels", rels(rel("s", "styles", "styles.xml") + &rel("n", "numbering", "numbering.xml") + &rel("e", "settings", "settings.xml"))),
        ("word/settings.xml", format!("<w:settings {W}>{settings}</w:settings>")),
        ("word/styles.xml", format!("<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>{}{}{}", style("Web", "<w:spacing w:before=\"100\" w:beforeAutospacing=\"1\" w:after=\"100\" w:afterAutospacing=\"1\"/>"), style("Chars", "<w:ind w:firstLineChars=\"200\"/>"), style("Ten", "<w:spacing w:before=\"200\" w:after=\"200\"/>")) + "</w:styles>"),
        ("word/numbering.xml", format!("<w:numbering {W}><w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>")),
        ("word/document.xml", format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn p(ppr: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>")
}

fn style(s: &str) -> String {
    format!("<w:pStyle w:val=\"{s}\"/>")
}

/// The space over and under each paragraph as the page has it.
fn room(d: &Doc, ps: &[Para]) -> Vec<(f64, f64)> {
    (0..ps.len()).map(|i| spaces(ps, i, &d.looks.of(&ps[i]), &d.looks)).collect()
}

fn read(body: &str, settings: &str) -> Doc {
    docx::read_whole(&word(body, settings), false, true).unwrap()
}

#[test]
fn automatic_space_is_that_of_web_pages() {
    let auto = "<w:spacing w:before=\"100\" w:beforeAutospacing=\"1\" w:after=\"100\" w:afterAutospacing=\"1\"/>";
    let num = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>";
    let body = p(&style("Web")) + &p(&style("Web")) + &p(auto) + &p(&format!("{num}{auto}")) + &p(&format!("{num}{auto}")) + &p(&(style("Web") + "<w:spacing w:before=\"60\"/>")) + &p(&(style("Web") + "<w:spacing w:before=\"60\" w:beforeAutospacing=\"0\"/>"));
    let d = read(&body, "");
    // 14 points; none over the first paragraph, and none between the items of a list. Of two spaces the larger one counts.
    assert_eq!(room(&d, &d.paras), [(0.0, 14.0), (0.0, 14.0), (0.0, 14.0), (0.0, 0.0), (0.0, 14.0), (0.0, 14.0), (0.0, 14.0)]);
    // Older files do not have the rules of web pages: 5 points, and the spaces add up.
    let d = read(&body, "<w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat>");
    assert_eq!(room(&d, &d.paras), [(5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (3.0, 5.0)]);
}

#[test]
fn automatic_space_in_cells() {
    let d = read(&format!("<w:tbl><w:tr><w:tc>{0}{0}{0}</w:tc></w:tr></w:tbl><w:p/>", p(&style("Web"))), "");
    let t = d.paras[0].table.as_ref().unwrap();
    assert_eq!(room(&d, t.rich_at(0, 0).unwrap()), [(0.0, 14.0), (0.0, 14.0), (0.0, 0.0)]);
}

#[test]
fn it_stays_automatic_in_a_saved_file() {
    let d = read(&(p("") + &p(&style("Web")) + &p(&style("Web"))), "");
    let want = room(&d, &d.paras);
    let back = docx::read_whole(&docx::write(&d), false, true).unwrap();
    assert_eq!(room(&back, &back.paras), want);
    let o = odt::read_whole(&odt::write(&d)).unwrap();
    assert_eq!(room(&o, &o.paras), want);
}

#[test]
fn spaces_in_lines_and_indents_in_letters() {
    let d = read(&(p("<w:spacing w:beforeLines=\"50\" w:afterLines=\"100\"/>") + &p("<w:spacing w:before=\"156\" w:beforeLines=\"50\"/>") + &p("<w:ind w:leftChars=\"200\" w:hangingChars=\"100\"/>") + &p(&style("Chars")) + &p("<w:ind w:left=\"420\" w:leftChars=\"200\" w:rightChars=\"0\" w:right=\"100\"/>")), "");
    assert_eq!((d.paras[0].before, d.paras[0].after, d.paras[1].before), (Some(6.0), Some(12.0), Some(7.8)));
    let at = |i: usize| {
        let l = d.looks.of(&d.paras[i]);
        let g = documents_core::doc::geo::place(&d.paras[i], &l);
        (g.left, g.first, g.right)
    };
    assert_eq!([at(2), at(3), at(4)], [(24.0, -12.0, 0.0), (0.0, 24.0, 0.0), (21.0, 0.0, 5.0)]);
}

#[test]
fn a_paragraph_alone_can_leave_out_the_space_between_one_style() {
    let on = style("Ten") + "<w:contextualSpacing/>";
    let d = read(&(p(&style("Ten")) + &p(&on) + &p(&on) + &p("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>") + &p(&on)), "<w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat>");
    let want = [(10.0, 10.0), (0.0, 0.0), (0.0, 10.0), (0.0, 0.0), (10.0, 10.0)];
    assert_eq!(room(&d, &d.paras), want);
    for back in [docx::read_whole(&docx::write(&d), false, true).unwrap(), odt::read_whole(&odt::write(&d)).unwrap()] {
        assert_eq!(room(&back, &back.paras), want);
    }
}

#[test]
fn a_floating_table_of_an_older_word_stands_by_its_text() {
    let t = "<w:tbl><w:tblPr><w:tblpPr w:horzAnchor=\"page\" w:tblpX=\"2000\" w:vertAnchor=\"page\" w:tblpY=\"600\"/><w:tblCellMar><w:left w:w=\"140\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>";
    let mode = |n: u8| format!("<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"{n}\"/></w:compat>");
    let x = |d: &Doc| d.paras[0].table.as_ref().unwrap().place.as_ref().unwrap().float.unwrap().x.by;
    assert_eq!([x(&read(t, "")), x(&read(t, &mode(14))), x(&read(t, &mode(15)))], [93.0, 93.0, 100.0]);
    assert_eq!(x(&docx::read_whole(&docx::write(&read(t, &mode(14))), false, true).unwrap()), 93.0);
}

#[test]
fn a_paragraph_without_automatic_space_has_that_of_the_file() {
    let d = read(&(p("") + &p(&(style("Web") + "<w:spacing w:beforeAutospacing=\"0\" w:afterAutospacing=\"0\"/>")) + &p(&(style("Web") + "<w:spacing w:after=\"0\" w:afterAutospacing=\"0\"/>"))), "");
    assert_eq!(d.paras[1..].iter().map(|p| (p.before, p.after)).collect::<Vec<_>>(), [(Some(5.0), Some(5.0)), (None, Some(0.0))]);
}
