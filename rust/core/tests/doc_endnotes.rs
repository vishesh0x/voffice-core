//! Endnotes: their own marks (superscript Roman numerals) and their own list, apart from footnotes, through .docx and .odt.
use documents_core::doc::{docx, endnotes, notes, odt, Doc, Looks, PStyle, Para, Run, Table};
use std::io::{Cursor, Read};

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// A footnote and two endnotes in the body, an endnote in a link and one in a table cell.
fn doc() -> Doc {
    let mut link = Run::plain(format!("site{}", endnotes::sup(3)));
    link.link = Some("https://example.org/".into());
    let mut cells = Para::default();
    cells.table = Some(Table::new(vec![vec![format!("cell{}", endnotes::sup(4)), "plain".into()]], true, None));
    let mut d = Doc::new(
        vec![
            Para::text_para(PStyle::Body, &format!("Foot{} and end{} and end{} again.", notes::sup(1), endnotes::sup(1), endnotes::sup(2))),
            Para::new(PStyle::Body, vec![Run::plain("See "), link]),
            cells,
            Para::text_para(PStyle::Body, "The end."),
        ],
        Looks::default_looks(),
    );
    d.footnotes = vec!["A footnote.".into()];
    d.endnotes = vec!["First endnote.".into(), "Second endnote.".into(), "On a link.".into(), "In a cell.".into()];
    d
}

fn texts(d: &Doc) -> Vec<String> {
    d.paras.iter().map(|p| p.table.as_ref().map(|t| t.rows[0][0].clone()).unwrap_or_else(|| p.text())).collect()
}

#[test]
fn docx_keeps_endnotes_apart_from_footnotes() {
    let d = doc();
    let bytes = docx::write(&d);
    let body = part(&bytes, "word/document.xml").unwrap();
    assert_eq!(body.matches("<w:endnoteReference").count(), 4, "{body}");
    assert_eq!(body.matches("<w:footnoteReference").count(), 1);
    let notes = part(&bytes, "word/endnotes.xml").expect("an endnotes part");
    assert!(notes.contains("First endnote.") && notes.contains("In a cell."));
    assert!(part(&bytes, "word/_rels/document.xml.rels").unwrap().contains("relationships/endnotes\" Target=\"endnotes.xml\""));
    assert!(part(&bytes, "[Content_Types].xml").unwrap().contains("/word/endnotes.xml"));
    let back = docx::read(&bytes, false, false).unwrap();
    assert_eq!(back.footnotes, d.footnotes);
    assert_eq!(back.endnotes, d.endnotes);
    assert_eq!(texts(&back), texts(&d));
    // The link keeps its address round the mark.
    assert_eq!(back.paras[1].runs.iter().find(|r| r.text == "site").and_then(|r| r.link.clone()).as_deref(), Some("https://example.org/"));
}

#[test]
fn odt_keeps_endnotes_apart_from_footnotes() {
    let d = doc();
    let bytes = odt::write(&d);
    let content = part(&bytes, "content.xml").unwrap();
    assert_eq!(content.matches("text:note-class=\"endnote\"").count(), 4, "{content}");
    assert!(content.contains("<text:note-citation>ii</text:note-citation>"));
    assert_eq!(content.matches("text:note-class=\"footnote\"").count(), 1);
    let back = odt::read(&bytes, false).unwrap();
    assert_eq!(back.footnotes, d.footnotes);
    assert_eq!(back.endnotes, d.endnotes);
    assert_eq!(texts(&back), texts(&d));
}

#[test]
fn a_document_without_endnotes_is_written_as_before() {
    let mut d = doc();
    d.endnotes.clear();
    let bytes = docx::write(&d);
    assert!(part(&bytes, "word/endnotes.xml").is_none());
    assert!(!part(&bytes, "word/document.xml").unwrap().contains("endnoteReference"));
    // With no endnotes a superscript i is only text.
    let back = docx::read(&bytes, false, false).unwrap();
    assert!(back.paras[0].text().contains(&endnotes::sup(1)));
    let o = odt::write(&d);
    assert!(!part(&o, "content.xml").unwrap().contains("endnote"));
    assert!(!part(&o, "styles.xml").unwrap().contains("Endnote"));
}

#[test]
fn removing_an_endnote_moves_the_later_marks_down() {
    let t = format!("a{} b{} c{}", endnotes::sup(1), endnotes::sup(2), endnotes::sup(3));
    assert_eq!(endnotes::remove_mark(&t, 3, 1), format!("a b{} c{}", endnotes::sup(1), endnotes::sup(2)));
}

#[test]
fn mail_merge_gives_each_copy_its_own_endnotes() {
    let mut d = Doc::new(vec![Para::text_para(PStyle::Body, &format!("Hi «N»{}", endnotes::sup(1)))], Looks::default_looks());
    d.endnotes = vec!["For «N»".into()];
    let recs = vec![vec![("N".to_string(), "A".to_string())], vec![("N".to_string(), "B".to_string())]];
    let out = documents_core::office_more::merge_doc(&d, &recs);
    assert_eq!(out.endnotes, ["For A", "For B"]);
    assert_eq!(out.paras[1].text(), format!("Hi B{}", endnotes::sup(2)));
}
