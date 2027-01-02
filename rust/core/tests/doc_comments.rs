//! Comments of Word and OpenDocument texts: the words that they are about, their looks and their places stay when the text changes.

use documents_core::doc::{docx, odt, Comment, Doc};
use documents_core::save_loss;
use std::io::{Cursor, Read, Write};

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(z: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(Cursor::new(z)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn t(s: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{s}</w:t></w:r>")
}
fn from(id: u32) -> String {
    format!("<w:commentRangeStart w:id=\"{id}\"/>")
}
fn to(id: u32) -> String {
    format!("<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>")
}

/// A Word file with the comments 3, 5 and 7.
fn word(body: &str) -> Vec<u8> {
    let note = |id: u32, by: &str, runs: &str| format!("<w:comment w:id=\"{id}\" w:author=\"{by}\" w:date=\"2026-01-0{id}T10:00:00Z\" w:initials=\"Q{id}\"><w:p>{runs}</w:p></w:comment>");
    let comments = [note(3, "Ann", "<w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t> words</w:t></w:r>"), note(5, "Ben", "<w:r><w:t>Five</w:t></w:r>"), note(7, "Cy", "<w:r><w:t>Seven</w:t></w:r>")];
    zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/></Types>"),
        ("_rels/.rels", &format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/_rels/document.xml.rels", &format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"c\" Type=\"{REL}/comments\" Target=\"comments.xml\"/></Relationships>")),
        ("word/comments.xml", &format!("<w:comments {W}>{}</w:comments>", comments.concat())),
        ("word/document.xml", &format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ])
}

fn saved(f: &[u8], change: impl FnOnce(&mut Doc)) -> Vec<u8> {
    let mut d = docx::read_whole(f, false, true).unwrap();
    change(&mut d);
    save_loss::report("a.docx", f, docx::write(&d)).bytes
}

/// The words between the marks of a comment in the main part.
fn about(f: &[u8], id: &str) -> Option<String> {
    let x = part(f, "word/document.xml");
    let a = x.find(&format!("<w:commentRangeStart w:id=\"{id}\"/>"))?;
    let b = x.find(&format!("<w:commentRangeEnd w:id=\"{id}\"/>"))?;
    let mut out = String::new();
    for p in x.get(a..b)?.split("<w:t").skip(1) {
        out.push_str(p.split_once('>')?.1.split("</w:t>").next()?);
    }
    Some(out)
}

/// For each comment of a file its text and the words that it is about.
fn all(f: &[u8]) -> Vec<(String, String)> {
    docx::read(f, false, true).unwrap().comments.into_iter().map(|c| (c.text, c.quote)).collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[test]
fn a_comment_stays_on_its_words() {
    let f = word(&format!("<w:p>{}{}{}{}{}</w:p>", t("The "), from(3), t("quick brown"), to(3), t(" fox and the quick brown dog")));
    assert_eq!(all(&f)[0], pair("Bold words", "quick brown"));
    // Typed after it, and before it.
    let a = saved(&f, |d| d.paras[0].runs.last_mut().unwrap().text.push_str(" run"));
    assert_eq!((all(&a)[0].clone(), about(&a, "0").or(about(&a, "3"))), (pair("Bold words", "quick brown"), Some("quick brown".into())));
    assert!(part(&a, "word/document.xml").contains("dog run"));
    let b = saved(&f, |d| d.paras[0].runs[0].text.insert_str(0, "See: a quick look. "));
    assert_eq!(all(&b)[0].1, "quick brown");
    // Its words changed: it stays on what is there now.
    let c = saved(&f, |d| d.paras[0].runs[1].text = "quick and brown".into());
    assert_eq!(all(&c)[0].1, "quick and brown");
    // The looks of the comment and the initials of its author stay.
    for out in [&a, &b, &c] {
        let x = part(out, "word/comments.xml");
        assert!(x.contains("<w:b/>") && x.contains("w:initials=\"Q3\""), "{x}");
    }
    // The second of two equal pieces of text.
    let f = word(&format!("<w:p>{}{}{}{}</w:p>", t("one two one "), from(5), t("two"), to(5)));
    let a = saved(&f, |d| d.paras[0].runs.last_mut().unwrap().text.push_str(" three"));
    let x = part(&a, "word/document.xml");
    assert!(x.find("commentRangeStart w:id=\"5\"").unwrap() > x.find("one two one").unwrap(), "{x}");
}

#[test]
fn a_comment_over_more_paragraphs() {
    let f = word(&format!("<w:p>{}{}{}</w:p><w:p>{}</w:p><w:p>{}{}{}</w:p><w:p>{}</w:p>", t("Start "), from(5), t("here"), t("middle"), t("end"), to(5), t(" of it"), t("After")));
    assert_eq!(all(&f)[1].1, "heremiddleend");
    for (i, n) in [(0, "Start here now"), (1, "middle now"), (2, "end of it now"), (3, "After now")] {
        let a = saved(&f, |d| d.paras[i].runs.last_mut().unwrap().text.push_str(" now"));
        let words = all(&a)[1].1.clone();
        assert!(words.starts_with("here") && words.contains("middle") && words.ends_with("end"), "{i} {n}: {words}");
    }
}

#[test]
fn comments_in_tables_stay() {
    let cell = |x: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr>{x}</w:tc>");
    let f = word(&format!(
        "<w:p>{}</w:p><w:tbl><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl><w:p>{}</w:p>",
        t("Before"),
        cell(&format!("<w:p>{}{}{}{}</w:p>", t("In "), from(7), t("a cell"), to(7))),
        cell(&format!("<w:p>{}</w:p>", t("Other"))),
        t("After")
    ));
    let d = docx::read(&f, false, true).unwrap();
    assert_eq!((d.comments[2].para, d.comments[2].quote.as_str()), (Some(1), "a cell"));
    for (r, c) in [(0usize, 1usize), (0, 0)] {
        let a = saved(&f, |d| {
            let t = d.paras[1].table.as_mut().unwrap();
            let p = &mut t.rich.iter_mut().find(|x| x.0 == (r as u32, c as u32)).unwrap().1[0];
            p.runs.last_mut().unwrap().text.push_str(" now");
            let all = p.text();
            t.rows[r][c] = all;
        });
        assert!(part(&a, "word/document.xml").contains(" now"));
        assert_eq!(all(&a)[2].1, if c == 0 { "a cell now" } else { "a cell" }, "{r} {c}");
    }
}

#[test]
fn comments_of_odt_files_stay_on_their_words() {
    let note = "<office:annotation office:name=\"n1\" loext:resolved=\"false\"><dc:creator>Ann</dc:creator><dc:date>2026-01-01T10:00:00</dc:date><meta:creator-initials>QA</meta:creator-initials><text:p><text:span text:style-name=\"T1\">Bold</text:span> words</text:p></office:annotation>";
    let at_words = format!("<text:p>The {note}quick brown<office:annotation-end office:name=\"n1\"/> fox</text:p>");
    for body in [format!("{at_words}<text:p>Two</text:p>"), format!("<table:table><table:table-column/><table:table-row><table:table-cell office:value-type=\"string\">{at_words}</table:table-cell></table:table-row></table:table><text:p>Two</text:p>")] {
    let ns = ["office", "text", "style", "meta", "table"].map(|n| format!("xmlns:{n}=\"urn:oasis:names:tc:opendocument:xmlns:{n}:1.0\"")).join(" ");
    let f = zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &format!("<office:document-content {ns} xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\"><office:automatic-styles><style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:font-weight=\"bold\"/></style:style></office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>")),
    ]);
    let quote = |b: &[u8]| odt::read(b, false).unwrap().comments[0].quote.clone();
    assert_eq!(quote(&f), "quick brown");
    for (i, at_start) in [(0, false), (0, true), (1, false)] {
        let mut d = odt::read(&f, false).unwrap();
        let p = &mut d.paras[i];
        if let Some(t) = &mut p.table {
            t.rich[0].1[0].runs[0].text.insert_str(0, "Now ");
            t.rows[0][0].insert_str(0, "Now ");
        } else {
        let r = &mut p.runs;
        if at_start { r[0].text.insert_str(0, "Now ") } else { r.last_mut().unwrap().text.push_str(" now") }
        }
        let out = save_loss::report("a.odt", &f, odt::write(&d)).bytes;
        assert_eq!(quote(&out), "quick brown", "{i} {at_start}");
    }
    }
}

#[test]
fn a_new_comment_can_be_about_some_words() {
    let f = word(&format!("<w:p>{}</w:p>", t("One two three")));
    let add = |d: &mut Doc| {
        d.comments.push(Comment { author: "Di".into(), date: "2027-01-01T00:00:00Z".into(), text: "New".into(), para: Some(0), quote: "two".into(), ..Default::default() });
    };
    let a = saved(&f, add);
    assert_eq!(all(&a).last().unwrap(), &pair("New", "two"));
    let mut d = docx::read(&f, false, true).unwrap();
    add(&mut d);
    assert_eq!(odt::read(&odt::write(&d), false).unwrap().comments.last().unwrap().quote, "two");
}

#[test]
fn a_comment_at_a_point_gets_no_words() {
    let f = word(&format!("<w:p>{}<w:r><w:commentReference w:id=\"3\"/></w:r></w:p><w:p>{}<w:commentRangeStart w:id=\"5\"/><w:commentRangeEnd w:id=\"5\"/><w:r><w:commentReference w:id=\"5\"/><w:commentReference w:id=\"7\"/></w:r></w:p>", t("One"), t("Two")));
    let a = saved(&f, |d| d.paras.iter_mut().for_each(|p| p.runs[0].text.push_str(" now")));
    assert_eq!(all(&a), [pair("Bold words", ""), pair("Five", ""), pair("Seven", "")]);
    assert_eq!(docx::read(&a, false, true).unwrap().comments.iter().map(|c| c.para).collect::<Vec<_>>(), [Some(0), Some(1), Some(1)]);
    // The words of a comment are deleted: the comment is still there.
    let f = word(&format!("<w:p>{}{}{}{}</w:p><w:p>{}</w:p>", t("One "), from(3), t("two"), to(3), t("Next")));
    let a = saved(&f, |d| d.paras[0].runs.truncate(1));
    assert_eq!((all(&a)[0].clone(), docx::read(&a, false, true).unwrap().comments[0].para), (pair("Bold words", ""), Some(0)));
}
