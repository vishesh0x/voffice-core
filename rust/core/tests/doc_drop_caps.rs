//! The large first letters of a paragraph: Word keeps them in a frame of their own before the paragraph, OpenDocument as a setting
//! of its style. Here they are in their paragraph.

use documents_core::doc::geo::DropCap;
use documents_core::doc::{docx, odt, Doc, Para, Run};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn file(body: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o: zip::write::SimpleFileOptions = Default::default();
    for (n, t) in [
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/></Types>".to_string()),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".to_string()),
        ("word/document.xml", format!("<w:document {NS}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(n, o).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn letter(attrs: &str, t: &str) -> String {
    format!("<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap=\"drop\" w:lines=\"4\" w:hSpace=\"60\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\"{attrs}/><w:spacing w:after=\"0\" w:line=\"1076\" w:lineRule=\"exact\"/><w:textAlignment w:val=\"baseline\"/></w:pPr><w:r><w:rPr><w:color w:val=\"FF0000\"/><w:position w:val=\"-10\"/><w:sz w:val=\"140\"/></w:rPr><w:t>{t}</w:t></w:r></w:p>")
}

const REST: &str = "<w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr><w:bookmarkStart w:id=\"1\" w:name=\"B\"/><w:r><w:rPr><w:sz w:val=\"24\"/></w:rPr><w:t>nce upon a time</w:t></w:r><w:bookmarkEnd w:id=\"1\"/></w:p>";

fn part(pkg: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut t = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(pkg)).unwrap().by_name(name).unwrap().read_to_string(&mut t).unwrap();
    t
}

fn check(d: &Doc) {
    assert_eq!(d.paras.iter().map(Para::text).collect::<Vec<_>>(), ["Before", "Once upon a time", "After"]);
    let p = &d.paras[1];
    let drop = p.drop().unwrap();
    assert_eq!((drop.lines, drop.letters, drop.gap, drop.margin), (4, 1, 3.0, false));
    assert_eq!((p.align, p.runs[0].text.as_str(), p.runs[0].color as u32, p.runs[0].size), (3, "O", 0xFFFF_0000, 12.0));
    assert!(d.bookmarks.iter().all(|b| b.para == Some(1)));
}

#[test]
fn the_letter_of_a_word_file_is_in_its_paragraph() {
    let t = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let f = file(&(t("Before") + &letter("", "O") + REST + &t("After")));
    for d in [docx::read(&f, false, false).unwrap(), docx::read_whole(&f, false, true).unwrap()] {
        check(&d);
        let out = docx::write(&d);
        check(&docx::read(&out, false, false).unwrap());
        // For Word the letter stands in a frame of its own, as high as its lines, with the size of the file.
        let x = part(&out, "word/document.xml");
        let p: Vec<&str> = x.split("<w:p>").filter(|p| p.contains("w:dropCap")).collect();
        assert!(p.len() == 1 && p[0].contains("w:dropCap=\"drop\" w:lines=\"4\" w:hSpace=\"60\"") && p[0].contains("<w:sz w:val=\"140\"/>") && p[0].contains(">O<") && !p[0].contains("nce"), "{x}");
        assert!(p[0].contains("w:lineRule=\"exact\"") && p[0].contains("<w:position w:val=\"-"), "{}", p[0]);
        check(&odt::read(&odt::write(&d), false).unwrap());
    }
}

#[test]
fn letters_in_the_margin_and_words_stay_as_they_are() {
    let f = file(&(letter("", "Once").replace("w:dropCap=\"drop\"", "w:dropCap=\"margin\"").replace("w:lines=\"4\"", "w:lines=\"2\"") + &REST.replace("nce upon", " upon")));
    let d = docx::read(&f, false, false).unwrap();
    assert_eq!((d.paras.len(), d.paras[0].text().as_str()), (1, "Once upon a time"));
    let drop = d.paras[0].drop().unwrap();
    assert_eq!((drop.lines, drop.letters, drop.margin), (2, 4, true));
    let again = docx::read(&docx::write(&d), false, false).unwrap();
    assert_eq!(again.paras[0].drop(), d.paras[0].drop());
}

#[test]
fn a_letter_without_a_paragraph_after_it_stays() {
    let table = "<w:tbl><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let d = docx::read(&file(&(letter("", "O") + table)), false, false).unwrap();
    assert!(d.paras[0].text() == "O" && d.paras[0].drop_cap && d.paras[1].table.is_some());
    let again = docx::read(&docx::write(&d), false, false).unwrap();
    assert!(again.paras[0].text() == "O" && again.paras[0].drop_cap && again.paras[1].table.is_some());
}

#[test]
fn a_drop_cap_of_the_app_is_one_letter_for_word() {
    let mut p = Para { runs: vec![Run::plain("Once "), Run { b: true, ..Run::plain("upon") }], drop_cap: true, page_break: true, ..Default::default() };
    p.set_drop(DropCap { lines: 2, ..DropCap::default() });
    let d = Doc::new(vec![Para::default(), p], Default::default());
    let out = docx::write(&d);
    let x = part(&out, "word/document.xml");
    assert_eq!(x.matches("<w:pageBreakBefore/>").count(), 1);
    let back = docx::read(&out, false, false).unwrap();
    assert_eq!((back.paras.len(), back.paras[1].text().as_str(), back.paras[1].page_break, back.paras[1].drop_cap), (2, "Once upon", true, true));
    assert_eq!(back.paras[1].runs.iter().map(|r| (r.text.as_str(), r.b)).collect::<Vec<_>>(), [("Once ", false), ("upon", true)]);
    assert_eq!(back.paras[1].drop().unwrap().lines, 2);
}

#[test]
fn an_open_text_says_lines_letters_and_room() {
    let text = |props: &str| format!("<office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\" office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles><style:style style:name=\"P1\" style:family=\"paragraph\"><style:paragraph-properties>{props}</style:paragraph-properties></style:style></office:automatic-styles><office:body><office:text><text:p text:style-name=\"P1\">Once upon a time</text:p></office:text></office:body></office:document>");
    let read = |p: &str| odt::read(text(p).as_bytes(), false).unwrap();
    let d = read("<style:drop-cap style:lines=\"5\" style:length=\"2\" style:distance=\"4pt\"/>");
    let drop = d.paras[0].drop().unwrap();
    assert_eq!((drop.lines, drop.letters, drop.gap.round(), d.paras[0].drop_len()), (5, 2, 4.0, 2));
    let again = odt::read(&odt::write(&d), false).unwrap();
    assert_eq!(again.paras[0].drop().map(|d| (d.lines, d.letters, d.gap.round())), Some((5, 2, 4.0)));
    let d = read("<style:drop-cap style:lines=\"3\" style:length=\"word\"/>");
    assert_eq!((d.paras[0].drop().unwrap().letters, d.paras[0].drop_len()), (0, 4));
    assert!(part(&odt::write(&d), "content.xml").contains("style:length=\"word\""));
    // One line or an empty setting is none.
    assert!(read("<style:drop-cap/>").paras[0].drop().is_none() && read("<style:drop-cap style:lines=\"1\" style:length=\"1\"/>").paras[0].drop().is_none());
}

#[test]
fn a_save_over_the_file_keeps_the_frame_that_nobody_changed() {
    use documents_core::save_loss;
    let t = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let f = file(&(t("Before") + &letter("", "O") + REST + &t("After")));
    let save = |change: &dyn Fn(&mut Doc)| {
        let mut d = docx::read_whole(&f, false, true).unwrap();
        change(&mut d);
        part(&save_loss::report("a.docx", &f, docx::write(&d)).bytes, "word/document.xml")
    };
    let other = save(&|d| d.paras[2].runs[0].text = "Changed".into());
    assert!(other.contains("Changed") && other.contains(&letter("", "O")) && other.matches("nce upon a time").count() == 1, "{other}");
    let own = save(&|d| d.paras[1].runs.last_mut().unwrap().text.push_str(" there was"));
    assert!(own.matches("w:dropCap").count() == 1 && own.contains("there was") && own.contains(">O<"), "{own}");
}
