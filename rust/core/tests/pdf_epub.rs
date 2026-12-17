//! PDF to EPUB: the text layer in reflowing chapters.
use documents_core::epub::from_pdf;
use lopdf::{dictionary, Document, Object, Stream};
use std::io::Read;

fn sample(texts: &[&str]) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let kids: Vec<Object> = texts.iter().map(|t| {
        let mut ops = String::from("BT /F1 12 Tf 14 TL 72 760 Td ");
        for line in t.lines() {
            ops.push_str(&format!("({line}) Tj T* "));
        }
        ops.push_str("ET");
        let c = doc.add_object(Stream::new(dictionary! {}, ops.into_bytes()));
        doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Contents" => c,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } }).into()
    }).collect();
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => texts.len() as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn pages_become_chapters_and_a_cut_paragraph_is_joined() {
    let pdf = sample(&["A long first line that fills the whole width of the page here", "and it goes on to the next page.", "Third page text."]);
    let book = from_pdf(&pdf, "My book", "Ana", "en").unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut s = String::new();
    z.by_name("OEBPS/c0001.xhtml").unwrap().read_to_string(&mut s).unwrap();
    assert!(s.contains("<p>A long first line that fills the whole width of the page here and it goes on to the next page.</p>"), "{s}");
    assert!(s.contains("<p>Third page text.</p>"));
    assert!(from_pdf(&sample(&[""]), "x", "", "en").is_err());
}
