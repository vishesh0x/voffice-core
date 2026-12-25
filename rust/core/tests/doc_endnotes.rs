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

// ---------------------------------------------------------------- RTF

use documents_core::doc::rtf;

/// The document of `doc()` with a line break in the table cell, as the RTF writer before endnotes wrote it.
fn rtf_doc() -> Doc {
    let mut d = doc();
    if let Some(t) = d.paras[2].table.as_mut() {
        t.rows[0][0] = format!("cell{}\nline", endnotes::sup(4));
    }
    d
}

#[test]
fn rtf_keeps_endnotes_apart_from_footnotes() {
    let d = rtf_doc();
    let bytes = rtf::write(&d);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert_eq!(text.matches("\\footnote\\ftnalt").count(), 4, "{text}");
    assert_eq!(text.matches("\\chftn").count(), 10, "a mark in the text and in the note: {text}");
    assert!(text.contains("\\fet2\\aenddoc\\aftnnrlc"), "{text}");
    let back = rtf::read(&bytes).unwrap();
    assert_eq!(back.footnotes, d.footnotes);
    assert_eq!(back.endnotes, d.endnotes);
    assert_eq!(texts(&back)[0], texts(&d)[0]);
    assert_eq!(back.paras[1].text(), d.paras[1].text());
    assert_eq!(back.paras[1].runs.iter().find(|r| r.text.starts_with("site")).and_then(|r| r.link.clone()).as_deref(), Some("https://example.org/"));
    assert_eq!(back.paras[2].table.as_ref().unwrap().rows, vec![vec![format!("cell{}\nline", endnotes::sup(4)), "plain".to_string()]]);
    assert_eq!(back.paras.len(), d.paras.len());
    assert_eq!(back.paras[3].text(), "The end.");
    // Read and written again, the file stays the same (the first read adds the font and size to the runs).
    let again = rtf::write(&back);
    assert_eq!(rtf::write(&rtf::read(&again).unwrap()), again);
}

#[test]
fn rtf_without_endnotes_keeps_its_superscript_letters() {
    // As the writer before endnotes wrote it: with the notes at the end of the file.
    let want = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rtf-without-endnotes.rtf")).unwrap();
    let mut d = rtf_doc();
    d.endnotes.clear();
    // With no endnotes a superscript i is only text, read back as text.
    for back in [rtf::read(&want).unwrap(), rtf::read(&rtf::write(&d)).unwrap()] {
        assert!(back.endnotes.is_empty());
        assert_eq!(back.footnotes, d.footnotes);
        assert!(back.paras[0].text().contains(&endnotes::sup(1)));
    }
}

#[test]
fn rtf_reads_word_endnotes_and_keeps_footnotes() {
    // As Word writes them: the mark, then the note with its own paragraph settings, which must not change the paragraph
    // round it.
    let src = concat!(
        r"{\rtf1\ansi\fet2\aenddoc\aftnnrlc{\*\aftnsep \pard\plain {\chftnsep \par}}",
        r"\pard\qc\sa200\fs24 One{\cs16\super \chftn }{\footnote \ftnalt \pard\plain \s2\ql\li0\sa0\fs20 {\cs16\super \chftn } Endnote ",
        r"\u233?t\u233?.\par Second line.}{\b two} three{\cs16\super\chftn}{\footnote\ftnalt\pard\plain{\cs16\super\chftn} Last.}\par",
        r"\pard after{\cs16\super \chftn }{\footnote \pard\plain {\cs16\super \chftn } A footnote.}\par}"
    );
    let d = rtf::read(src.as_bytes()).unwrap();
    assert_eq!(d.endnotes, ["Endnote été.\nSecond line.", "Last."]);
    assert_eq!(d.footnotes, ["A footnote."]);
    assert_eq!(d.paras.len(), 2);
    assert_eq!(d.paras[0].text(), format!("One{}two three{}", endnotes::sup(1), endnotes::sup(2)));
    assert_eq!(d.paras[0].align, 1, "the endnote's \\ql stays in the endnote");
    assert_eq!(d.paras[0].after, Some(10.0));
    assert!(d.paras[0].runs.iter().any(|r| r.b && r.text == "two"));
    assert_eq!(d.paras[1].text(), format!("after{}", notes::sup(1)));
}

#[test]
fn rtf_footnotes_stand_where_their_mark_is() {
    let d = rtf::read(br"{\rtf1\ansi\pard a{\super\chftn}{\footnote\pard\plain {\super\chftn} note\par} b\par}").unwrap();
    assert_eq!(d.footnotes, ["note"]);
    assert!(d.endnotes.is_empty());
    assert_eq!(d.paras[0].text(), format!("a{} b", notes::sup(1)));
    let back = rtf::read(&rtf::write(&d)).unwrap();
    assert_eq!((back.paras[0].text(), back.footnotes), (d.paras[0].text(), d.footnotes));
}

#[test]
fn rtf_endnotes_in_a_table_cell_keep_the_table() {
    let src = concat!(
        r"{\rtf1\ansi\trowd\cellx2000\cellx4000\pard\intbl A{\super\chftn}{\footnote\ftnalt\pard\plain\fs20 {\super\chftn} In A.\par}\cell ",
        r"B\cell\row\pard after\par}"
    );
    let d = rtf::read(src.as_bytes()).unwrap();
    assert_eq!(d.endnotes, ["In A."]);
    assert_eq!(d.paras[0].table.as_ref().unwrap().rows, vec![vec![format!("A{}", endnotes::sup(1)), "B".to_string()]]);
    assert_eq!(d.paras[1].text(), "after");
}

#[test]
fn rtf_keeps_endnotes_whose_mark_is_gone() {
    let mut d = Doc::new(vec![Para::text_para(PStyle::Body, &format!("Only{}", endnotes::sup(2)))], Looks::default_looks());
    d.endnotes = vec!["No mark.".into(), "Marked.".into()];
    let back = rtf::read(&rtf::write(&d)).unwrap();
    // The marked one keeps its place and comes first; the other is kept in a last paragraph with its mark.
    assert_eq!(back.endnotes, ["Marked.", "No mark."]);
    assert_eq!(back.paras[0].text(), format!("Only{}", endnotes::sup(1)));
    assert_eq!(back.paras.last().unwrap().text(), endnotes::sup(2));
}

// ---------------------------------------------------------------- Markdown and plain text

use documents_core::core_more::{doc_to_markdown, doc_to_markdown_notes, doc_to_plain, doc_to_plain_notes, read_text_doc, read_text_doc_notes, TextPara};

/// A heading, a footnote and endnotes in a paragraph (one in bold, and text that looks like a reference), in a list item,
/// a table cell and a code block.
fn md_paras() -> Vec<TextPara> {
    let p = |style: PStyle, runs: Vec<Run>| TextPara { style: style.index() as i32, runs, ..Default::default() };
    let bold = Run { b: true, ..Run::plain(format!("bold{}", endnotes::sup(2))) };
    vec![
        p(PStyle::H1, vec![Run::plain("Title")]),
        p(PStyle::Body, vec![Run::plain(format!("Foot{} and end{}, ", notes::sup(1), endnotes::sup(1))), bold, Run::plain(" literal [^e1] text.")]),
        p(PStyle::Bullet, vec![Run::plain(format!("item {}", endnotes::sup(3)))]),
        TextPara { table: vec![vec![format!("cell{}", endnotes::sup(4)), "b".into()]], ..Default::default() },
        p(PStyle::Code, vec![Run::plain(format!("code{}", endnotes::sup(1)))]),
    ]
}

fn md_text(p: &TextPara) -> String {
    if !p.table.is_empty() {
        return p.table[0][0].clone();
    }
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

fn four() -> Vec<String> {
    vec!["One".into(), "Two".into(), "Three".into(), "Four".into()]
}

#[test]
fn markdown_keeps_endnotes_apart_from_footnotes() {
    let f = vec!["A footnote.".to_string()];
    let md = doc_to_markdown_notes(&md_paras(), &f, &four());
    assert!(md.contains("Foot[^1] and end[^e1], **bold[^e2]** literal \\[^e1] text."), "{md}");
    assert!(md.contains("- item [^e3]"), "{md}");
    assert!(md.ends_with("[^1]: A footnote.\n\n[^e1]: One\n[^e2]: Two\n[^e3]: Three\n[^e4]: Four\n"), "{md}");
    let (paras, footnotes, endnotes) = read_text_doc_notes(&md, true);
    assert_eq!(footnotes, f);
    assert_eq!(endnotes, four());
    let want: Vec<String> = md_paras().iter().map(md_text).collect();
    assert_eq!(paras.iter().map(md_text).collect::<Vec<_>>(), want);
    assert!(paras[1].runs.iter().any(|r| r.b && r.text == format!("bold{}", endnotes::sup(2))));
    assert_eq!(doc_to_markdown_notes(&paras, &footnotes, &endnotes), md);
    // The two-value reader still gives the paragraphs and footnotes.
    assert_eq!(read_text_doc(&md, true).1, f);
}

#[test]
fn markdown_without_endnotes_is_written_as_before() {
    let f = vec!["A footnote.".to_string()];
    let want = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/md-without-endnotes.md")).unwrap();
    assert_eq!(doc_to_markdown_notes(&md_paras(), &f, &[]), want);
    assert_eq!(doc_to_markdown(&md_paras(), &f), want);
    let (paras, _, endnotes) = read_text_doc_notes(&want, true);
    assert!(endnotes.is_empty());
    assert_eq!(paras[1].runs.iter().map(|r| r.text.as_str()).collect::<String>(), format!("Foot{} and end{}, bold{} literal [^e1] text.", notes::sup(1), endnotes::sup(1), endnotes::sup(2)));
}

#[test]
fn markdown_endnote_labels_need_a_definition() {
    // A reference with no definition stays text; a definition in a code block is code, not an endnote.
    let (paras, _, endnotes) = read_text_doc_notes("A[^e1] B[^e2] C[^e9]\n\n```\n[^e9]: code\n```\n\n[^e2]: Two\n", true);
    assert_eq!(endnotes, ["", "Two"]);
    assert_eq!(md_text(&paras[0]), format!("A{} B{} C[^e9]", endnotes::sup(1), endnotes::sup(2)));
    assert_eq!(md_text(&paras[1]), "[^e9]: code");
    // A definition ends the paragraph before it, as a footnote's does.
    let (paras, _, endnotes) = read_text_doc_notes("Text[^e1]\n[^e1]: Note\n", true);
    assert_eq!(endnotes, ["Note"]);
    assert_eq!(paras.len(), 1);
    // A plain text file has no endnotes.
    assert!(read_text_doc_notes("x[^e1]\n[^e1]: y", false).2.is_empty());
}

#[test]
fn plain_text_lists_endnotes_after_footnotes() {
    let f = vec!["A footnote.".to_string()];
    let before = "Title\nFoot¹ and endⁱ, boldⁱⁱ literal [^e1] text.\nitem ⁱⁱⁱ\ncellⁱᵛ\tb\ncodeⁱ\n\n¹ A footnote.";
    assert_eq!(doc_to_plain(&md_paras(), &f), before);
    assert_eq!(doc_to_plain_notes(&md_paras(), &f, &[]), before);
    assert_eq!(doc_to_plain_notes(&md_paras(), &f, &four()), format!("{before}\n\nⁱ One\nⁱⁱ Two\nⁱⁱⁱ Three\nⁱᵛ Four"));
    assert_eq!(doc_to_plain_notes(&md_paras(), &[], &four()[..1]), "Title\nFoot¹ and endⁱ, boldⁱⁱ literal [^e1] text.\nitem ⁱⁱⁱ\ncellⁱᵛ\tb\ncodeⁱ\n\nⁱ One");
}
