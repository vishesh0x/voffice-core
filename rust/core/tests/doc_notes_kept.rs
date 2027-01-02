//! Footnotes and endnotes keep what the app does not show: their formats, links and own marks, also when another note changes.

use documents_core::doc::{docx, odt, Doc};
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
    zip::ZipArchive::new(Cursor::new(z)).unwrap().by_name(name).unwrap_or_else(|_| panic!("no {name}")).read_to_string(&mut s).unwrap();
    s
}

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(l: &str) -> String {
    format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>")
}

/// A Word file with the footnotes 2 (bold, a link), 5 (own mark) and 9, and an endnote.
fn word() -> Vec<u8> {
    let note = |kind: &str, id: i32, more: &str, body: &str| format!("<w:{kind} w:id=\"{id}\"{more}><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr>{body}</w:p></w:{kind}>");
    let mark = "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r>";
    let t = |t: &str, p: &str| format!("<w:r><w:rPr>{p}</w:rPr><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let feet = [
        note("footnote", -1, " w:type=\"separator\"", "<w:r><w:separator/></w:r>"),
        note("footnote", 0, " w:type=\"continuationSeparator\"", "<w:r><w:continuationSeparator/></w:r>"),
        note("footnote", 2, "", &format!("{mark}{}{}<w:hyperlink r:id=\"rId7\">{}</w:hyperlink>", t(" See ", ""), t("the book", "<w:b/>"), t("here", "<w:u w:val=\"single\"/>"))),
        note("footnote", 5, "", &(t("*", "<w:vertAlign w:val=\"superscript\"/>") + &t(" Own", "<w:i/>"))),
        note("footnote", 9, "", &format!("{mark}{}", t(" Third", ""))),
    ]
    .concat();
    let end = note("endnote", 1, "", &format!("<w:r><w:endnoteRef/></w:r>{}", t(" The end", "<w:color w:val=\"FF0000\"/>")));
    let at = |id: u32, more: &str| format!("<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteReference{more} w:id=\"{id}\"/>{}</w:r>", if more.is_empty() { "" } else { "<w:t>*</w:t>" });
    let body = format!(
        "<w:p>{}{}{}</w:p><w:p>{}{}{}{}<w:r><w:endnoteReference w:id=\"1\"/></w:r></w:p><w:sectPr><w:footnotePr><w:pos w:val=\"beneathText\"/><w:numFmt w:val=\"lowerRoman\"/><w:numRestart w:val=\"eachPage\"/></w:footnotePr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>",
        t("One", ""), at(2, ""), t(" more", ""), t("Two", ""), at(5, " w:customMarkFollows=\"1\""), t(" and", ""), at(9, "")
    );
    zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/><Override PartName=\"/word/endnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml\"/></Types>"),
        ("_rels/.rels", &rels(&format!("<Relationship Id=\"a\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/>"))),
        ("word/_rels/document.xml.rels", &rels(&format!("<Relationship Id=\"c\" Type=\"{REL}/footnotes\" Target=\"footnotes.xml\"/><Relationship Id=\"d\" Type=\"{REL}/endnotes\" Target=\"endnotes.xml\"/>"))),
        ("word/_rels/footnotes.xml.rels", &rels(&format!("<Relationship Id=\"rId7\" Type=\"{REL}/hyperlink\" Target=\"https://example.org/x?a=1&amp;b=2\" TargetMode=\"External\"/>"))),
        ("word/footnotes.xml", &format!("<w:footnotes {W}>{feet}</w:footnotes>")),
        ("word/endnotes.xml", &format!("<w:endnotes {W}>{end}</w:endnotes>")),
        ("word/document.xml", &format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ])
}

fn saved(f: &[u8], change: impl FnOnce(&mut Doc)) -> Vec<u8> {
    let mut d = docx::read_whole(f, false, true).unwrap();
    change(&mut d);
    save_loss::report("a.docx", f, docx::write(&d)).bytes
}

fn check(out: &[u8], what: &str) {
    let f = part(out, "word/footnotes.xml");
    assert!(f.contains("<w:b/>") && f.contains("the book"), "{what}: {f}");
    let id = f.split("<w:hyperlink r:id=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let r = part(out, "word/_rels/footnotes.xml.rels");
    assert!(r.contains(&format!("\"{id}\"")) && r.contains("a=1&amp;b=2") && r.contains("External"), "{what}: {r}");
    assert!(f.contains("<w:i/>") && f.contains("<w:separator/>"), "{what}: {f}");
    let d = part(out, "word/document.xml");
    assert!(d.contains("w:customMarkFollows=\"1\"") && d.contains("lowerRoman") && d.contains("beneathText"), "{what}: {d}");
    let (mut a, mut b) = (docx::read(out, false, true).unwrap(), docx::read(&word(), false, true).unwrap());
    assert_eq!((a.footnotes.remove(0), a.footnotes.len(), a.endnotes.len()), (b.footnotes.remove(0), b.footnotes.len(), b.endnotes.len()), "{what}");
}

#[test]
fn the_formats_of_word_notes_stay() {
    let f = word();
    let d = docx::read_whole(&f, false, true).unwrap();
    assert_eq!((d.footnotes.len(), d.endnotes.as_slice()), (3, ["The end".to_string()].as_slice()), "{:?}", d.footnotes);
    assert_eq!(d.footnotes[0], "See the bookhere");
    // Nothing says twice what the mark of the person is.
    assert_eq!(d.paras[1].text().matches('*').count(), 0, "{}", d.paras[1].text());
    assert_eq!(d.footnotes[1], "Own");
    check(&saved(&f, |d| d.paras[0].runs[0].text.push_str(" now")), "the text beside the first");
    check(&saved(&f, |d| d.paras[1].runs[0].text.push_str(" now")), "the text beside the second");
    let last = saved(&f, |d| d.footnotes[2] = "Third & changed".into());
    check(&last, "another note");
    assert!(part(&last, "word/footnotes.xml").contains("Third &amp; changed"));
    let end = part(&saved(&f, |d| d.footnotes[2] = "x".into()), "word/endnotes.xml");
    assert!(end.contains("FF0000"), "{end}");
}

#[test]
fn a_new_note_before_them_changes_only_their_numbers() {
    let f = word();
    let out = saved(&f, |d| {
        // A new first note: the marks after it count on.
        d.footnotes.insert(0, "New".into());
        let up = |t: &str| t.replace('³', "⁴").replace('²', "³").replace('¹', "²");
        for r in d.paras.iter_mut().flat_map(|p| &mut p.runs) {
            r.text = up(&r.text);
        }
        d.paras[0].runs[0].text.insert_str(0, "¹ ");
    });
    let x = part(&out, "word/footnotes.xml");
    assert!(x.contains("New") && x.contains("<w:b/>") && x.contains("<w:i/>"), "{x}");
    assert_eq!(docx::read(&out, false, true).unwrap().footnotes, ["New", "See the bookhere", "Own", "Third"]);
}

#[test]
fn the_formats_of_odt_notes_stay() {
    let note = |id: &str, mark: &str, body: &str| format!("<text:note text:id=\"{id}\" text:note-class=\"footnote\"><text:note-citation{}>{}</text:note-citation><text:note-body><text:p text:style-name=\"Footnote\">{body}</text:p></text:note-body></text:note>", if mark.is_empty() { String::new() } else { format!(" text:label=\"{mark}\"") }, if mark.is_empty() { "1" } else { mark });
    let ns = ["office", "text", "style"].map(|n| format!("xmlns:{n}=\"urn:oasis:names:tc:opendocument:xmlns:{n}:1.0\"")).join(" ");
    let body = format!("<text:p>One{}</text:p><text:p>Two{} and{}</text:p>", note("ftn1", "", "See <text:span text:style-name=\"T1\">the book</text:span> <text:a xlink:href=\"https://example.org/\" xlink:type=\"simple\">here</text:a>"), note("ftn2", "*", "Own"), note("ftn3", "", "Third"));
    let f = zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &format!("<office:document-content {ns} xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"><office:automatic-styles><style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:font-weight=\"bold\" fo:color=\"#00ff00\"/></style:style></office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>")),
    ]);
    let d0 = odt::read_whole(&f).unwrap();
    assert_eq!(d0.footnotes, ["See the book here", "Own", "Third"]);
    for what in 0..3 {
        let mut d = d0.clone();
        match what {
            0 => d.paras[0].runs[0].text.insert_str(0, "Now "),
            1 => d.paras[1].runs[0].text.insert_str(0, "Now "),
            _ => d.footnotes[2] = "Changed".into(),
        }
        let out = save_loss::report("a.odt", &f, odt::write(&d)).bytes;
        let x = part(&out, "content.xml");
        assert!(x.contains("text:label=\"*\"") && x.contains("https://example.org/"), "{what}: {x}");
        let bold = x.split("the book").next().unwrap().rsplit("text:style-name=\"").next().unwrap().split('"').next().unwrap().to_string();
        let style = x.split(&format!("style:name=\"{bold}\"")).nth(1).unwrap_or_else(|| panic!("{what}: no style {bold} in {x}")).split("</style:style>").next().unwrap().to_string();
        assert!(style.contains("bold") && style.contains("#00ff00"), "{what}: {style}");
        assert_eq!(odt::read_whole(&out).unwrap().footnotes.len(), 3);
    }
}

/// Two notes at one place: "12" is not note 12, and neither note is lost at a save.
#[test]
fn notes_side_by_side_stay_two_notes() {
    use documents_core::doc::{rtf, Looks, PStyle, Para};
    use documents_core::edit::{word::WordEdit, Addr, Pos};
    let at = |off| Pos::new(Addr::body(0), off);
    let mut e = WordEdit::new(Doc::new(vec![Para::text_para(PStyle::Body, "One two")], Looks::default_looks()));
    for (k, end) in [("b", false), ("a", false), ("y", true), ("x", true)] {
        e.select(at(3), at(3));
        e.add_note(end, k);
    }
    // One in front of, and one behind, the two that are there.
    let n = e.doc.paras[0].text().find(" two").unwrap();
    e.select(at(n), at(n));
    e.add_note(false, "c");
    assert_eq!((&e.doc.footnotes[..], &e.doc.endnotes[..]), (&["a", "b", "c"].map(String::from)[..], &["x", "y"].map(String::from)[..]));
    let d = e.doc.clone();
    for (name, out) in [("docx", docx::read(&docx::write(&d), false, true).unwrap()), ("odt", odt::read_whole(&odt::write(&d)).unwrap()), ("rtf", rtf::read(&rtf::write(&d)).unwrap())] {
        assert_eq!((&out.footnotes, &out.endnotes), (&d.footnotes, &d.endnotes), "{name}");
        assert_eq!(out.paras[0].text(), d.paras[0].text(), "{name}");
    }
    let x = part(&docx::write(&d), "word/document.xml");
    assert!(!x.contains('\u{2060}') && x.matches("<w:footnoteReference ").count() == 3, "{x}");
    // Without one of them the others stay, and nothing is left between the marks.
    let t = e.doc.paras[0].text();
    let one = t.find('²').unwrap();
    e.select(at(one), at(one + '²'.len_utf8()));
    e.delete_selection();
    assert_eq!((&e.doc.footnotes[..], e.doc.endnotes.len()), (&["a", "c"].map(String::from)[..], 2));
    let back = docx::read(&docx::write(&e.doc), false, true).unwrap();
    assert_eq!((back.footnotes, back.endnotes, back.paras[0].text()), (e.doc.footnotes.clone(), e.doc.endnotes.clone(), e.doc.paras[0].text()));
}
