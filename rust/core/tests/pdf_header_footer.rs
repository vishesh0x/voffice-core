//! Headers, footers, page numbers and Bates numbers.
use documents_core::pdf::{header_footer, HeaderFooter};
use documents_core::pdf_text::pages_text;
use lopdf::{dictionary, Document, Object, Stream};

fn sample(n: usize, rotate: i64) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let kids: Vec<Object> = (0..n).map(|_| {
        let c = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
        doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Contents" => c, "Rotate" => rotate }).into()
    }).collect();
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn bates_and_page_numbers_on_chosen_pages() {
    let hf = HeaderFooter {
        places: ["Case 42".into(), String::new(), "{date}".into(), String::new(), "Page {page} of {pages}".into(), "{bates}".into()],
        pages: vec![1, 2],
        first_number: 1,
        bates_prefix: "ABC".into(),
        bates_start: 7,
        bates_digits: 6,
        date: "14 Dec 2026".into(),
        ..Default::default()
    };
    let out = header_footer(&sample(3, 0), &hf).unwrap();
    if let Ok(p) = std::env::var("VO_HF_OUT") { std::fs::write(p, &out).unwrap(); }
    let texts: Vec<String> = pages_text(&out).unwrap().iter().map(|p| p.text()).collect();
    assert!(texts[0].trim().is_empty(), "{texts:?}");
    for (i, bates) in [(1, "ABC000007"), (2, "ABC000008")] {
        let t = &texts[i];
        assert!(t.contains("Case 42") && t.contains("14 Dec 2026") && t.contains(&format!("Page {} of 3", i + 1)) && t.contains(bates), "{t}");
    }
}

#[test]
fn text_stays_inside_the_page_as_shown() {
    let hf = HeaderFooter { places: [String::new(), String::new(), String::new(), String::new(), String::new(), "{bates}".into()], bates_prefix: "X".into(), bates_digits: 3, first_number: 1, ..Default::default() };
    for rot in [0, 90, 180, 270] {
        let out = header_footer(&sample(1, rot), &hf).unwrap();
        let page = &pages_text(&out).unwrap()[0];
        assert!(page.text().contains("X000"), "{rot}: {}", page.text());
        // Every character box is on the page (0..1 as shown) and in the bottom right quarter.
        for (_, r) in &page.chars {
            let r = r.expect("box");
            assert!(r.l > 0.5 && r.r < 1.0 && r.t > 0.85 && r.b <= 1.0, "rotation {rot}: {r:?}");
        }
    }
    assert!(header_footer(&sample(1, 0), &HeaderFooter::default()).is_err());
}
