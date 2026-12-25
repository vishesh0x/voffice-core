//! Double strikethrough and capitals on text, pagination of paragraphs (keep with next, keep lines together, widow and
//! orphan control), the page colour, and the vertical alignment of table cells: in the model and through .docx, .odt
//! and .rtf, the way Word and LibreOffice write them.
use documents_core::doc::{docx, odt, rtf, Doc, Look, Looks, PStyle, Para, Run, Table};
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

fn keep_doc() -> Doc {
    let mut h = Para::text_para(PStyle::H1, "Heading");
    h.keep_next = None; // the style's
    let mut a = Para::text_para(PStyle::Body, "kept with next");
    a.keep_next = Some(true);
    a.keep_lines = Some(true);
    a.widow = Some(true);
    let mut b = Para::text_para(PStyle::Body, "widow off");
    b.widow = Some(false);
    let mut c = Para::text_para(PStyle::H2, "heading that does not keep");
    c.keep_next = Some(false);
    Doc::new(vec![h, a, b, c, Para::text_para(PStyle::Body, "plain")], Looks::default_looks())
}

fn effective(d: &Doc) -> Vec<(bool, bool, bool)> {
    d.paras.iter().map(|p| p.keeps(&d.looks.of(p))).collect()
}

#[test]
fn headings_keep_with_next_only_as_word_heading_styles_do() {
    let l = Looks::default_looks();
    for s in [PStyle::H1, PStyle::H2, PStyle::H3, PStyle::H4, PStyle::H5, PStyle::H6] {
        let look = l.style(s).unwrap();
        assert!(look.keep_next && look.keep_lines, "{s:?}");
    }
    for s in [PStyle::Body, PStyle::Title, PStyle::Subtitle, PStyle::Quote, PStyle::Bullet, PStyle::Number, PStyle::Code] {
        let look = l.style(s).unwrap();
        assert!(!look.keep_next && !look.keep_lines && !look.widow, "{s:?}");
    }
    // A paragraph's own setting wins over its style's.
    let mut p = Para::text_para(PStyle::H1, "x");
    assert_eq!(p.keeps(l.style(PStyle::H1).unwrap()), (true, true, false));
    p.keep_next = Some(false);
    assert_eq!(p.keeps(l.style(PStyle::H1).unwrap()), (false, true, false));
    assert_eq!(Para::default().keeps(&Look::default()), (false, false, false));
}

#[test]
fn docx_keeps_pagination_of_paragraphs_and_styles() {
    let d = keep_doc();
    let x = docx::write(&d);
    let doc_xml = part(&x, "word/document.xml");
    assert!(doc_xml.contains("<w:keepNext/><w:keepLines/>"), "{doc_xml}");
    assert!(doc_xml.contains("<w:widowControl w:val=\"0\"/>") && doc_xml.contains("<w:keepNext w:val=\"0\"/>"));
    let styles = part(&x, "word/styles.xml");
    assert!(styles.contains("w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/>"), "{styles}");
    // Word turns widow control on where a file says nothing, so Normal says that it is off.
    assert!(styles.contains("<w:widowControl w:val=\"0\"/>") && !styles.contains("<w:widowControl/>"));
    let back = docx::read(&x, false, false).unwrap();
    assert_eq!(effective(&back), effective(&d));
    assert_eq!(effective(&d), vec![(true, true, false), (true, true, true), (false, false, false), (false, true, false), (false, false, false)]);
    let own: Vec<_> = back.paras.iter().map(|p| (p.keep_next, p.keep_lines, p.widow)).collect();
    assert_eq!(own, d.paras.iter().map(|p| (p.keep_next, p.keep_lines, p.widow)).collect::<Vec<_>>());
}

#[test]
fn docx_reads_pagination_from_word_styles_and_doc_defaults() {
    let base = docx::write(&Doc::new(vec![Para::text_para(PStyle::Body, "x")], Looks::default_looks()));
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults><w:pPrDefault><w:pPr><w:widowControl/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:keepLines/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Loose\"><w:name w:val=\"Loose\"/><w:basedOn w:val=\"Heading1\"/><w:pPr><w:keepNext w:val=\"false\"/><w:widowControl w:val=\"0\"/></w:pPr></w:style>\
</w:styles>"
        .to_string();
    let doc = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Head</w:t></w:r></w:p>\
<w:p><w:r><w:t>Body</w:t></w:r></w:p>\
<w:p><w:pPr><w:pStyle w:val=\"Loose\"/></w:pPr><w:r><w:t>Loose</w:t></w:r></w:p>\
<w:p><w:pPr><w:keepLines/><w:widowControl w:val=\"0\"/></w:pPr><w:r><w:t>Own</w:t></w:r></w:p>\
</w:body></w:document>"
        .to_string();
    let d = docx::read(&with_parts(&base, &[("word/styles.xml", styles), ("word/document.xml", doc)]), false, false).unwrap();
    assert_eq!(effective(&d), vec![(true, true, true), (false, false, true), (false, true, false), (false, true, false)]);
    assert_eq!((d.paras[3].keep_lines, d.paras[3].widow, d.paras[3].keep_next), (Some(true), Some(false), None));
    // Saved and read again, each paragraph paginates the same.
    assert_eq!(effective(&docx::read(&docx::write(&d), false, false).unwrap()), effective(&d));
}

#[test]
fn odt_keeps_pagination() {
    let d = keep_doc();
    let o = odt::write(&d);
    let content = part(&o, "content.xml");
    assert!(content.contains("fo:keep-with-next=\"always\" fo:keep-together=\"always\" fo:widows=\"2\" fo:orphans=\"2\""), "{content}");
    assert!(content.contains("fo:widows=\"0\" fo:orphans=\"0\"") && content.contains("fo:keep-with-next=\"auto\""));
    let styles = part(&o, "styles.xml");
    assert!(styles.contains("style:name=\"Heading_20_1\"") && styles.contains("fo:keep-with-next=\"always\""), "{styles}");
    let back = odt::read(&o, false).unwrap();
    assert_eq!(effective(&back), effective(&d));
}

#[test]
fn rtf_keeps_pagination() {
    let d = keep_doc();
    let r = rtf::write(&d);
    let s = String::from_utf8_lossy(&r);
    assert!(s.contains("\\keepn\\keep\\widctlpar") && s.contains("\\nowidctlpar"), "{s}");
    // Only what a paragraph sets itself is written: the heading keeps with next by its style, and RTF has no styles here.
    assert_eq!(s.matches("\\keepn").count(), 1, "{s}");
    let back = rtf::read(&r).unwrap();
    assert_eq!(effective(&back)[1], (true, true, true));
    assert_eq!(effective(&back)[2], (false, false, false));
}

fn colored(color: i32) -> Doc {
    let mut d = Doc::new(vec![Para::text_para(PStyle::Body, "x")], Looks::default_looks());
    d.looks.page.color = color;
    d
}

#[test]
fn page_colour_keeps_through_docx_and_odt() {
    let c = 0xFFFDF2D0u32 as i32;
    let x = docx::write(&colored(c));
    assert!(part(&x, "word/document.xml").contains("<w:background w:color=\"FDF2D0\"/><w:body>"));
    assert!(part(&x, "word/settings.xml").contains("<w:displayBackgroundShape/>"));
    assert!(part(&x, "[Content_Types].xml").contains("/word/settings.xml") && part(&x, "word/_rels/document.xml.rels").contains("settings.xml"));
    assert_eq!(docx::read(&x, false, false).unwrap().looks.page.color, c);
    let o = odt::write(&colored(c));
    assert!(part(&o, "styles.xml").contains("fo:background-color=\"#fdf2d0\"") || part(&o, "styles.xml").contains("fo:background-color=\"#FDF2D0\""));
    assert_eq!(odt::read(&o, false).unwrap().looks.page.color, c);
    // No colour: no background, also not in the settings.
    let plain = docx::write(&colored(0));
    assert!(!part(&plain, "word/document.xml").contains("w:background") && !part(&plain, "word/settings.xml").contains("displayBackgroundShape"));
    assert_eq!(docx::read(&plain, false, false).unwrap().looks.page.color, 0);
    assert_eq!(odt::read(&odt::write(&colored(0)), false).unwrap().looks.page.color, 0);
}

#[test]
fn docx_page_colour_shows_only_where_word_shows_it() {
    let x = docx::write(&colored(0xFF336699u32 as i32));
    // Settings without displayBackgroundShape: Word (and LibreOffice) draw white pages.
    let hidden = with_parts(&x, &[("word/settings.xml", "<?xml version=\"1.0\"?><w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:zoom w:percent=\"100\"/></w:settings>".to_string())]);
    assert_eq!(docx::read(&hidden, false, false).unwrap().looks.page.color, 0);
    assert_eq!(docx::read(&x, false, false).unwrap().looks.page.color, 0xFF336699u32 as i32);
}

fn table_doc() -> Doc {
    let mut t = Table::new(vec![vec!["top".into(), "middle".into(), "bottom".into()], vec!["a".into(), "b".into(), "c".into()]], true, None);
    t.v_align = vec![((0, 1), 1), ((0, 2), 2), ((1, 0), 1)];
    t.shading = vec![((0, 2), 0xFFDDEBF7u32 as i32)];
    let mut p = Para::default();
    p.table = Some(t);
    Doc::new(vec![p], Looks::default_looks())
}

fn v_align(d: &Doc) -> Vec<((u32, u32), i32)> {
    let mut v = d.paras.iter().find_map(|p| p.table.as_ref()).map(|t| t.v_align.clone()).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn cell_vertical_alignment_keeps_through_docx_and_odt() {
    let d = table_doc();
    let x = docx::write(&d);
    let doc_xml = part(&x, "word/document.xml");
    assert!(doc_xml.contains("<w:vAlign w:val=\"center\"/>") && doc_xml.contains("<w:vAlign w:val=\"bottom\"/>"), "{doc_xml}");
    assert_eq!(v_align(&docx::read(&x, false, false).unwrap()), v_align(&d));
    let o = odt::write(&d);
    let content = part(&o, "content.xml");
    assert!(content.contains("style:vertical-align=\"middle\"") && content.contains("style:vertical-align=\"bottom\""), "{content}");
    assert_eq!(v_align(&odt::read(&o, false).unwrap()), v_align(&d));
    // A table with no alignment writes none.
    let mut plain = table_doc();
    plain.paras[0].table.as_mut().unwrap().v_align.clear();
    assert!(!part(&docx::write(&plain), "word/document.xml").contains("w:vAlign"));
    assert!(!part(&odt::write(&plain), "content.xml").contains("vertical-align"));
}

#[test]
fn docx_reads_word_cell_alignment() {
    let base = docx::write(&table_doc());
    let doc = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>\
<w:tc><w:tcPr><w:vAlign w:val=\"top\"/></w:tcPr><w:p><w:r><w:t>t</w:t></w:r></w:p></w:tc>\
<w:tc><w:tcPr><w:vAlign w:val=\"bottom\"/></w:tcPr><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:body></w:document>"
        .to_string();
    let d = docx::read(&with_parts(&base, &[("word/document.xml", doc)]), false, false).unwrap();
    assert_eq!(v_align(&d), vec![((0, 1), 2)]);
}

#[test]
fn a_style_that_turns_off_what_body_text_turns_on_keeps_it_off() {
    let mut looks = Looks::default_looks();
    for (s, l) in looks.by_style.iter_mut() {
        if *s == PStyle::Body {
            l.widow = true;
        }
    }
    looks.by_id.push(("Loose".into(), Look { widow: false, keep_next: true, ..Look::default() }));
    let mut loose = Para::text_para(PStyle::Body, "loose");
    loose.style_id = Some("Loose".into());
    let d = Doc::new(vec![Para::text_para(PStyle::Body, "body"), loose, Para::text_para(PStyle::H1, "head")], looks);
    let want = vec![(false, false, true), (true, false, false), (true, true, false)];
    assert_eq!(effective(&d), want);
    assert_eq!(effective(&odt::read(&odt::write(&d), false).unwrap()), want);
    let x = docx::write(&d);
    assert!(part(&x, "word/styles.xml").contains("<w:widowControl w:val=\"0\"/>"));
    assert_eq!(effective(&docx::read(&x, false, false).unwrap()), want);
}
