//! Word 97 to 2003 files (.doc): what a document has beside its words.

use documents_core::doc::docx;
use documents_core::doc::{Doc, PStyle};
use documents_core::legacy::read_doc;

fn garden() -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/old/garden.doc", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn check(d: &Doc) {
    let find = |t: &str| d.paras.iter().find(|p| p.text().contains(t)).unwrap_or_else(|| panic!("{t}: {:?}", d.paras.iter().map(|p| p.text()).collect::<Vec<_>>()));
    let title = find("Garden plan");
    assert_eq!(title.style, PStyle::H1);
    let line = find("The first line");
    let run = |t: &str| line.runs.iter().find(|r| r.text == t).unwrap_or_else(|| panic!("{t}: {:?}", line.runs));
    assert!(run("first").b && !run("The ").b);
    assert!(run("red").u);
    assert_eq!(run("red").color as u32 & 0xFF_FFFF, 0xC0_2010);
    assert_eq!(run("a link").link.as_deref(), Some("https://example.org/a"));
    assert_eq!(d.footnotes.iter().map(|n| n.trim()).collect::<Vec<_>>(), ["Only a little red."]);
    assert!(line.text().contains("word¹"), "{}", line.text());
    let p = d.paras.iter().find_map(|p| p.image.as_ref()).expect("picture");
    assert!((f64::from(p.w) / f64::from(p.h) - 2.0).abs() < 0.05, "{} x {}", p.w, p.h);
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.rows[0], ["Bed", "Plant", "Count"]);
    assert_eq!((t.rows[1][1].as_str(), t.rows[2][1].as_str(), t.rows[2][2].as_str()), ("Beans", "Peas", "12"));
    assert!(t.spans.contains(&((1, 1), (1, 2))) && t.spans.contains(&((1, 0), (2, 1))), "{:?}", t.spans);
    assert!(t.shading.iter().any(|s| s.0 == (0, 0) && s.1 as u32 & 0xFF_FFFF == 0xFF_EEAA), "{:?}", t.shading);
    let sow = find("Sow");
    assert_eq!(sow.style, PStyle::Number);
    assert!(d.paras.iter().any(|p| p.page_break && p.text().contains("The second page.")), "page break");
}

#[test]
fn an_old_document_has_its_looks_table_notes_and_pictures() {
    let d = read_doc(&garden()).unwrap();
    check(&d);
    // And all of it goes into a new file.
    check(&docx::read_whole(&docx::write(&d), false, true).unwrap());
}

#[test]
fn damaged_old_documents_do_no_harm() {
    let b = garden();
    for k in (0..b.len()).step_by(97) {
        let mut c = b.clone();
        for (i, x) in c[k..].iter_mut().take(5).enumerate() {
            *x = [0xFF, 0, 0x7F, 1, 0x80][i];
        }
        let _ = read_doc(&c);
    }
    for k in (512..b.len()).step_by(701) {
        let _ = read_doc(&b[..k]);
    }
}
