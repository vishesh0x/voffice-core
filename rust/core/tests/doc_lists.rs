//! Numbered lists that start again, start at a number, or go on after a paragraph between: in the model, and through
//! .docx and .odt the way Word and LibreOffice number them.
use documents_core::doc::{docx, lists, odt, Doc, Looks, PStyle, Para};

fn item(text: &str, start: i32) -> Para {
    let mut p = Para::text_para(PStyle::Number, text);
    p.start = start;
    p
}

fn body(text: &str) -> Para {
    Para::text_para(PStyle::Body, text)
}

/// A list 1-2, a paragraph, a new list 1-2, a paragraph, a list that goes on at 3, and a list that starts at 7.
fn doc() -> Doc {
    Doc::new(
        vec![
            item("a", 0),
            item("b", 0),
            body("between"),
            item("c", 0),
            item("d", 0),
            body("between"),
            item("e", 3),
            item("f", 0),
            body("between"),
            item("g", 7),
        ],
        Looks::default_looks(),
    )
}

const EXPECT: [i32; 10] = [1, 2, 0, 1, 2, 0, 3, 4, 0, 7];

#[test]
fn the_model_numbers_from_the_start_of_an_item() {
    assert_eq!(lists::numbers(&doc().paras), EXPECT);
    let mut ps = doc().paras;
    ps[1].start = 2;
    lists::drop_needless_starts(&mut ps);
    assert_eq!(ps[1].start, 0, "2 after 1 is what counting on gives");
    assert_eq!(ps[6].start, 3);
}

#[test]
fn docx_keeps_the_numbers() {
    let bytes = docx::write(&doc());
    let back = docx::read(&bytes, false, true).expect("read");
    assert_eq!(lists::numbers(&back.paras), EXPECT);
    // Word counts each list (numId) on through the document: the writer gives a new list where the numbers start again.
    let z = documents_core::zip_salvage::salvage(&bytes);
    let numbering = z.iter().find(|(n, _)| n == "word/numbering.xml").map(|(_, b)| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    assert!(numbering.contains("<w:startOverride w:val=\"7\"/>"), "{numbering}");
}

#[test]
fn odt_keeps_the_numbers() {
    let back = odt::read(&odt::write(&doc()), false).expect("read");
    assert_eq!(lists::numbers(&back.paras), EXPECT);
}
