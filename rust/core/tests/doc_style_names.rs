//! Word in other languages gives its own styles other ids ("berschrift1", "Titre1", "1"), and only the name says what they are.

use documents_core::doc::{docx, Doc, PStyle, Para};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

const STYLES: [(&str, &str, &str); 8] = [
    ("a", "Normal", "<w:sz w:val=\"22\"/>"),
    ("berschrift1", "heading 1", "<w:sz w:val=\"40\"/>"),
    ("2", "heading 2", "<w:sz w:val=\"36\"/>"),
    ("Titre7", "heading 7", "<w:sz w:val=\"34\"/>"),
    ("Titel", "Title", "<w:sz w:val=\"60\"/>"),
    ("Zitat", "Quote", "<w:sz w:val=\"26\"/>"),
    ("HTMLVorformatiert", "HTML Preformatted", "<w:sz w:val=\"18\"/>"),
    ("a5", "My own", "<w:sz w:val=\"28\"/>"),
];

fn file() -> Vec<u8> {
    let styles: String = STYLES
        .iter()
        .enumerate()
        .map(|(i, (id, name, pr))| format!("<w:style w:type=\"paragraph\"{} w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:rPr>{pr}</w:rPr></w:style>", if i == 0 { " w:default=\"1\"" } else { "" }))
        .collect();
    let body: String = STYLES.iter().skip(1).map(|(id, name, _)| format!("<w:p><w:pPr><w:pStyle w:val=\"{id}\"/></w:pPr><w:r><w:t>{name}</w:t></w:r></w:p>")).collect();
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("[Content_Types].xml", "<Types/>".to_string()),
        ("word/document.xml", format!("<w:document {NS}><w:body>{body}<w:p><w:r><w:t>plain</w:t></w:r></w:p></w:body></w:document>")),
        ("word/styles.xml", format!("<w:styles {NS}>{styles}</w:styles>")),
    ] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn kinds(d: &Doc) -> Vec<(PStyle, f32)> {
    d.paras.iter().map(|p| (p.style, d.looks.of(p).size_pt)).collect()
}

fn styles(b: &[u8]) -> String {
    let mut out = String::new();
    zip::ZipArchive::new(Cursor::new(b)).unwrap().by_name("word/styles.xml").unwrap().read_to_string(&mut out).unwrap();
    out
}

#[test]
fn the_name_says_what_a_style_is() {
    let d = docx::read(&file(), false, true).unwrap();
    let want = [
        (PStyle::H1, 20.0), (PStyle::H2, 18.0), (PStyle::H6, 17.0), (PStyle::Title, 30.0), (PStyle::Quote, 13.0), (PStyle::Code, 9.0), (PStyle::Body, 14.0), (PStyle::Body, 11.0),
    ];
    assert_eq!(kinds(&d), want);

    // A save keeps the ids and the names, and it makes no second style with the same name.
    let mut d = d;
    d.paras.push(Para::text_para(PStyle::H1, "New"));
    let b = docx::write(&d);
    let x = styles(&b);
    for (id, name, _) in &STYLES[1..] {
        assert!(x.contains(&format!("w:styleId=\"{id}\"><w:name w:val=\"{name}\"/>")), "{id}: {x}");
        assert_eq!(x.matches(&format!("<w:name w:val=\"{name}\"/>")).count(), 1, "{name}: {x}");
    }
    let again = docx::read(&b, false, true).unwrap();
    assert_eq!(kinds(&again)[..8], want);
    assert_eq!(kinds(&again)[8], (PStyle::H1, 20.0));
    assert_eq!(again.paras[8].style_id.as_deref(), Some("berschrift1"));
    assert_eq!(again.looks, docx::read(&docx::write(&again), false, true).unwrap().looks);
}

#[test]
fn a_new_kind_takes_the_style_of_the_file() {
    let mut d = docx::read(&file(), false, true).unwrap();
    d.paras[7].style = PStyle::H2;
    let again = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(kinds(&again)[7], (PStyle::H2, d.looks.of(&d.paras[7]).size_pt));
}
