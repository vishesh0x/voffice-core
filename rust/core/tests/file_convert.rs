//! What a change of the format loses is said, and an empty text file is a file.
use documents_core::file::{convert::convert, open_bytes, prepare, Content};
use std::io::{Cursor, Write};
use std::path::Path;

fn with_parts(package: &[u8], parts: &[(&str, &str)]) -> Vec<u8> {
    let mut old = zip::ZipArchive::new(Cursor::new(package)).unwrap();
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..old.len() {
        z.raw_copy_file(old.by_index_raw(i).unwrap()).unwrap();
    }
    for (n, d) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn made(name: &str, from: &str, text: &str) -> Vec<u8> {
    let (mut c, o) = open_bytes(from, text.as_bytes().to_vec(), None).unwrap();
    prepare(&mut c, &o, name).unwrap().bytes
}

fn warnings(name: &str, bytes: Vec<u8>, to: &str) -> Vec<String> {
    let (mut c, o) = open_bytes(name, bytes, None).unwrap();
    let no_pdf = |_: &mut Content, _: &str| Err(String::new());
    convert(&mut c, &o, Path::new("out"), to, &no_pdf).unwrap().1
}

#[test]
fn a_change_of_the_format_names_what_is_lost() {
    let doc = with_parts(&made("a.docx", "a.txt", "Text"), &[("word/vbaProject.bin", "x"), ("word/embeddings/a.bin", "x"), ("customXml/item1.xml", "<x/>")]);
    assert_eq!(warnings("a.docx", doc.clone(), "odt"), ["not kept: Macros", "not kept: Embedded objects"]);
    assert_eq!(warnings("a.docx", doc, "txt").len(), 2);
    let sheet = with_parts(&made("a.xlsx", "a.csv", "1,2\n"), &[("xl/pivotTables/pivotTable1.xml", "<x/>"), ("xl/tables/table1.xml", "<x/>"), ("xl/threadedComments/threadedComment1.xml", "<threadedComment id=\"1\">")]);
    assert_eq!(warnings("a.xlsx", sheet, "ods"), ["not kept: Pivot tables", "not kept: Excel tables", "not kept: Comment replies"]);
    // Nothing special in the file: no warning.
    assert!(warnings("a.docx", made("a.docx", "a.txt", "Text"), "odt").is_empty());
    assert!(warnings("a.ods", made("a.ods", "a.csv", "1,2\n"), "xlsx").is_empty());
}

#[test]
fn an_empty_text_file_opens_and_saves() {
    for name in ["a.txt", "a.md", "a.csv"] {
        let (mut c, o) = open_bytes(name, Vec::new(), None).unwrap();
        assert!(prepare(&mut c, &o, name).unwrap().bytes.len() < 3, "{name}");
    }
    assert!(open_bytes("a.docx", Vec::new(), None).is_err());
}
