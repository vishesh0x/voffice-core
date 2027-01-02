//! Looks of Japanese and Chinese text: small letters over it that say how it is read, two lines in one, letters one over the other,
//! a sign around a letter, and text that fits a width.

use documents_core::doc::asian::{self, Align, Asian};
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
    zip::ZipArchive::new(Cursor::new(z)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn word(body: &str) -> Vec<u8> {
    zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"),
        ("word/document.xml", &format!("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p>{body}</w:p></w:body></w:document>")),
    ])
}

fn t(s: &str) -> String {
    format!("<w:r><w:t>{s}</w:t></w:r>")
}

fn eq(instr: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>")
}

/// Each part of the first paragraph with its own look.
fn looks(d: &Doc) -> Vec<(String, Option<Asian>)> {
    d.paras[0].runs.iter().map(|r| (r.text.clone(), asian::of(r))).collect()
}

const RUBY: &str = "<w:r><w:rPr><w:b/></w:rPr><w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"12\"/><w:hpsRaise w:val=\"22\"/><w:hpsBaseText w:val=\"24\"/><w:lid w:val=\"ja-JP\"/></w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val=\"12\"/></w:rPr><w:t>にほん</w:t></w:r></w:rt><w:rubyBase><w:r><w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr><w:t>日本</w:t></w:r></w:rubyBase></w:ruby></w:r>";

#[test]
fn small_letters_of_word_files_stand_over_their_text() {
    let f = word(&format!("{}{RUBY}{}", t("a"), t("b")));
    let d = docx::read_whole(&f, false, true).unwrap();
    let want = Asian::Ruby { text: "にほん".into(), size: 6.0, raise: 11.0, align: Align::Center, below: false };
    assert_eq!(looks(&d), [("a".into(), None), ("日本".into(), Some(want.clone())), ("b".into(), None)]);
    assert!(d.paras[0].runs[1].b && d.paras[0].runs[1].color != 0);
    // The text under them changes, and they stay with their settings.
    let mut e = d.clone();
    e.paras[0].runs[1].text = "日本国".into();
    let out = save_loss::report("a.docx", &f, docx::write(&e)).bytes;
    let x = part(&out, "word/document.xml");
    assert!(x.contains("w:hpsRaise w:val=\"22\"") && x.contains("w:rubyAlign w:val=\"center\"") && x.contains("<w:rubyBase><w:r>") && x.contains("日本国</w:t></w:r></w:rubyBase></w:ruby></w:r>"), "{x}");
    assert_eq!(looks(&docx::read(&out, false, true).unwrap())[1], ("日本国".into(), Some(want)));
    // And in an OpenDocument file.
    let o = odt::read_whole(&odt::write(&d)).unwrap();
    assert!(matches!(&looks(&o)[1], (b, Some(Asian::Ruby { text, align: Align::Center, .. })) if b == "日本" && text == "にほん"), "{:?}", looks(&o));
}

#[test]
fn the_older_forms_of_word() {
    let d = |i: &str| {
        let d = docx::read_whole(&word(&eq(i)), false, true).unwrap();
        looks(&d).into_iter().next().unwrap()
    };
    let ruby = |t: &str, raise: f32| Some(Asian::Ruby { text: t.into(), size: 5.0, raise, align: Align::Spread, below: false });
    assert_eq!(d(r#"EQ \* jc2 \* "Font:MS Mincho" \* hps10 \o\ad(\s\up 9(よみ),漢字)"#), ("漢字".into(), ruby("よみ", 9.0)));
    // Letters in two lines, in the room of one or two letters.
    assert_eq!(d(r"EQ \o(\s\up 5(株式),\s\do 2(会社))"), ("株式会社".into(), Some(Asian::Stacked { first: 2 })));
    // A circle around a number.
    assert_eq!(d(r"eq \o\ac(○,12)"), ("○12".into(), Some(Asian::Around { sign: 1 })));
    assert_eq!(d(r"EQ \f(1,2)").1, None);
}

#[test]
fn two_lines_in_one_and_fitted_text() {
    let run = |pr: &str, s: &str| format!("<w:r><w:rPr>{pr}</w:rPr><w:t>{s}</w:t></w:r>");
    let f = word(&(t("a") + &run("<w:eastAsianLayout w:id=\"1\" w:combine=\"1\" w:combineBrackets=\"square\"/>", "二行の文字") + &run("<w:fitText w:val=\"1440\" w:id=\"7\"/>", "均等") + &run("<w:eastAsianLayout w:id=\"2\" w:vert=\"1\"/>", "x")));
    let d = docx::read_whole(&f, false, true).unwrap();
    assert_eq!(
        looks(&d)[1..],
        [("二行の文字".into(), Some(Asian::TwoLines { open: "[".into(), close: "]".into() })), ("均等".into(), Some(Asian::Fit { width: 72.0, id: 7 })), ("x".into(), None)]
    );
    let o = odt::write(&d);
    let x = part(&o, "content.xml");
    assert!(x.contains("style:text-combine=\"lines\"") && x.contains("style:text-combine-start-char=\"[\""), "{x}");
    let back = odt::read_whole(&o).unwrap();
    assert_eq!(looks(&back)[1], looks(&d)[1]);
    assert_eq!(looks(&docx::read(&docx::write(&back), false, true).unwrap())[1], looks(&d)[1]);
}

#[test]
fn small_letters_of_odt_files_keep_their_place() {
    let ns = ["office", "text", "style"].map(|n| format!("xmlns:{n}=\"urn:oasis:names:tc:opendocument:xmlns:{n}:1.0\"")).join(" ");
    let f = zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &format!("<office:document-content {ns}><office:automatic-styles><style:style style:name=\"Ru1\" style:family=\"ruby\"><style:ruby-properties style:ruby-align=\"left\" style:ruby-position=\"below\"/></style:style></office:automatic-styles><office:body><office:text><text:p>a<text:ruby text:style-name=\"Ru1\"><text:ruby-base>漢字</text:ruby-base><text:ruby-text>かんじ</text:ruby-text></text:ruby></text:p></office:text></office:body></office:document-content>")),
    ]);
    let d = odt::read_whole(&f).unwrap();
    let want = Asian::Ruby { text: "かんじ".into(), size: 0.0, raise: 0.0, align: Align::Left, below: true };
    assert_eq!(looks(&d)[1], ("漢字".into(), Some(want.clone())));
    let mut e = d.clone();
    e.paras[0].runs[1].text = "漢".into();
    let back = odt::read_whole(&save_loss::report("a.odt", &f, odt::write(&e)).bytes).unwrap();
    assert_eq!(looks(&back)[1], ("漢".into(), Some(want)));
}
