//! Links that a viewer can follow: web addresses and pages in the file, also on turned pages.
use documents_core::pdf::page_links;
use lopdf::{dictionary, Document, Object, Stream};

fn sample(rotate: i64) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    let mut page_ids = Vec::new();
    for _ in 0..2 {
        let c = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
        let p = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()], "Contents" => c, "Rotate" => rotate });
        page_ids.push(p);
        kids.push(Object::Reference(p));
    }
    let web = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![60.into(), 700.into(), 300.into(), 760.into()],
        "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.com/a") } });
    let go = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 600.into(), 80.into()],
        "Dest" => vec![Object::Reference(page_ids[1]), "Fit".into()] });
    let bad = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
        "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("javascript:alert(1)") } });
    let launch = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
        "A" => dictionary! { "S" => "Launch", "F" => Object::string_literal("calc.exe") } });
    if let Ok(Object::Dictionary(p)) = doc.get_object_mut(page_ids[0]) {
        p.set("Annots", vec![web.into(), go.into(), bad.into(), launch.into(), Object::Integer(7)]);
    }
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn close(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)].iter().all(|(x, y)| (x - y).abs() < 0.002)
}

#[test]
fn web_and_page_links_only() {
    let links = page_links(&sample(0)).unwrap();
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[0].uri, "https://example.com/a");
    assert!(close(links[0].rect, (0.1, 0.05, 0.5, 0.125)), "{:?}", links[0].rect);
    assert_eq!((links[1].target, links[1].uri.as_str()), (1, ""));
    assert!(close(links[1].rect, (0.0, 0.9, 1.0, 1.0)));
}

#[test]
fn boxes_follow_the_page_turn() {
    // Turned a quarter clockwise: the bottom band of the page is shown on the left.
    let links = page_links(&sample(90)).unwrap();
    assert!(close(links[1].rect, (0.0, 0.0, 0.1, 1.0)), "{:?}", links[1].rect);
    let links = page_links(&sample(270)).unwrap();
    assert!(close(links[1].rect, (0.9, 0.0, 1.0, 1.0)), "{:?}", links[1].rect);
    assert!(page_links(b"%PDF-1.4 junk").is_err());
}
