//! Comment threads: replies and resolved comments, through .docx (commentsExtended.xml with w14:paraId, as Word 2013 and later
//! write them) and .odt (loext:parent-name and loext:resolved, as LibreOffice writes them).
use documents_core::doc::{docx, odt, threads, Comment, Doc, Looks, PStyle, Para};
use std::io::{Cursor, Read};

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn c(author: &str, text: &str, para: usize, parent: Option<usize>, done: bool) -> Comment {
    Comment { author: author.into(), date: "2026-12-20T10:00:00Z".into(), text: text.into(), para: Some(para), parent, done, ..Default::default() }
}

/// Two threads: one resolved with two replies, one open with a reply; and a plain comment.
fn doc() -> Doc {
    let mut d = Doc::new(
        vec![Para::text_para(PStyle::Body, "First paragraph."), Para::text_para(PStyle::Body, "Second paragraph."), Para::text_para(PStyle::Body, "Third.")],
        Looks::default_looks(),
    );
    d.comments = vec![
        c("Ann", "Is this right?", 0, None, true),
        c("Bob", "Yes, checked.", 0, Some(0), false),
        c("Ann", "Thanks", 0, Some(0), false),
        c("Cy", "Shorten this", 1, None, false),
        c("Dee", "Done in the next draft\nwith two lines", 1, Some(3), false),
        c("Eve", "Plain one", 2, None, false),
    ];
    d
}

fn threads_of(d: &Doc) -> Vec<(String, Option<usize>, bool, Option<usize>)> {
    d.comments.iter().map(|c| (c.text.clone(), c.parent, c.done, c.para)).collect()
}

#[test]
fn docx_keeps_replies_and_resolved_comments() {
    let d = doc();
    let bytes = docx::write(&d);
    let ext = part(&bytes, "word/commentsExtended.xml").expect("commentsExtended.xml");
    assert_eq!(ext.matches("<w15:commentEx ").count(), 6);
    assert_eq!(ext.matches("w15:paraIdParent=").count(), 3);
    assert_eq!(ext.matches("w15:done=\"1\"").count(), 1);
    let comments = part(&bytes, "word/comments.xml").unwrap();
    assert_eq!(comments.matches("w14:paraId=").count(), 6, "one paraId on each comment's last paragraph");
    assert!(part(&bytes, "word/_rels/document.xml.rels").unwrap().contains("relationships/commentsExtended\" Target=\"commentsExtended.xml\""));
    assert!(part(&bytes, "[Content_Types].xml").unwrap().contains("/word/commentsExtended.xml"));
    let back = docx::read(&bytes, false, false).unwrap();
    assert_eq!(threads_of(&back), threads_of(&d));
}

#[test]
fn odt_keeps_replies_and_resolved_comments() {
    let d = doc();
    let bytes = odt::write(&d);
    let content = part(&bytes, "content.xml").unwrap();
    assert_eq!(content.matches("loext:parent-name=").count(), 3, "{content}");
    assert_eq!(content.matches("loext:resolved=\"true\"").count(), 1);
    // A comment that is in no thread is written as before.
    assert!(content.contains("<office:annotation><dc:creator>Eve</dc:creator>"));
    let back = odt::read(&bytes, false).unwrap();
    assert_eq!(threads_of(&back), threads_of(&d));
}

#[test]
fn reads_word_and_writer_threads() {
    // As Word writes them: a reply names its parent by paraId; resolved is w15:done.
    let body = "<w:p><w:commentRangeStart w:id=\"0\"/><w:commentRangeStart w:id=\"1\"/><w:r><w:t>Hello</w:t></w:r><w:commentRangeEnd w:id=\"0\"/>\
                <w:r><w:commentReference w:id=\"0\"/></w:r><w:commentRangeEnd w:id=\"1\"/><w:r><w:commentReference w:id=\"1\"/></w:r></w:p>";
    let comments = "<w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
                    <w:comment w:id=\"0\" w:author=\"A\"><w:p w14:paraId=\"1a2b0001\"><w:r><w:t>Top</w:t></w:r></w:p></w:comment>\
                    <w:comment w:id=\"1\" w:author=\"B\"><w:p w14:paraId=\"0F000001\"><w:r><w:t>first line</w:t></w:r></w:p><w:p w14:paraId=\"1A2B0002\"><w:r><w:t>Reply</w:t></w:r></w:p></w:comment></w:comments>";
    let ext = "<w15:commentsEx xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\"><w15:commentEx w15:paraId=\"1A2B0001\" w15:done=\"1\"/>\
               <w15:commentEx w15:paraId=\"1A2B0002\" w15:paraIdParent=\"1A2B0001\" w15:done=\"0\"/></w15:commentsEx>";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, b) in [
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>".to_string()),
        ("word/document.xml", format!("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>")),
        ("word/comments.xml", comments.to_string()),
        ("word/commentsExtended.xml", ext.to_string()),
    ] {
        z.start_file(n, o).unwrap();
        std::io::Write::write_all(&mut z, b.as_bytes()).unwrap();
    }
    let d = docx::read(&z.finish().unwrap().into_inner(), false, false).unwrap();
    assert_eq!(d.comments.len(), 2);
    assert!(d.comments[0].done && d.comments[0].parent.is_none());
    assert_eq!((d.comments[1].parent, d.comments[1].done, d.comments[1].para), (Some(0), false, Some(0)));
    // As LibreOffice writes them: the reply comes first and names its parent.
    let fodt = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.3">
<office:body><office:text><text:p><office:annotation office:name="r" loext:parent-name="p" loext:resolved="false"><dc:creator>Bob</dc:creator><text:p>A reply</text:p></office:annotation><office:annotation office:name="p" loext:resolved="true"><dc:creator>Ann</dc:creator><text:p>Top</text:p></office:annotation>Hello world<office:annotation-end office:name="p"/><office:annotation-end office:name="r"/></text:p></office:text></office:body></office:document>"#;
    let d = odt::read(fodt.as_bytes(), false).unwrap();
    assert_eq!(d.comments.len(), 2);
    assert_eq!((d.comments[0].text.as_str(), d.comments[0].parent, d.comments[0].done), ("A reply", Some(1), false));
    assert_eq!((d.comments[1].text.as_str(), d.comments[1].parent, d.comments[1].done), ("Top", None, true));
    assert_eq!(d.comments[1].quote, "Hello world");
}

#[test]
fn comments_without_threads_are_written_as_before() {
    let mut d = doc();
    for c in &mut d.comments {
        c.parent = None;
        c.done = false;
    }
    let bytes = docx::write(&d);
    assert!(part(&bytes, "word/commentsExtended.xml").is_none());
    assert!(!part(&bytes, "word/comments.xml").unwrap().contains("paraId"));
    let content = part(&odt::write(&d), "content.xml").unwrap();
    assert!(!content.contains("loext") && !content.contains("office:name"));
}

#[test]
fn a_reply_to_a_comment_that_is_not_saved_stands_alone() {
    // The parent is on a paragraph that is not there, so it is not written: the reply is written as a comment of its own.
    let mut d = doc();
    d.comments[3].para = Some(99);
    let back = docx::read(&docx::write(&d), false, false).unwrap();
    assert_eq!(back.comments.len(), 5);
    let reply = back.comments.iter().find(|c| c.text.starts_with("Done in")).unwrap();
    assert_eq!(reply.parent, None);
}

#[test]
fn list_order_and_delete() {
    let d = doc();
    let paras: Vec<Option<usize>> = d.comments.iter().map(|c| c.para).collect();
    let parents: Vec<Option<usize>> = d.comments.iter().map(|c| c.parent).collect();
    assert_eq!(threads::order(&paras, &parents), vec![(0, 0), (1, 1), (2, 1), (3, 0), (4, 1), (5, 0)]);
    assert_eq!(threads::delete(&parents, 3), vec![0, 1, 2, 5]);
    assert_eq!(threads::in_thread(&d.comments), vec![true, true, true, true, true, false]);
}
