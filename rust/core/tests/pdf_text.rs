use documents_core::pdf::*;
use documents_core::pdf_text::*;

const RGB: &[u8] = include_bytes!("fixtures/tiny_rgb.jpg");
const FONTS: &[u8] = include_bytes!("fixtures/fonts.pdf");
const ROTATED: &[u8] = include_bytes!("fixtures/para_rot90.pdf");

fn hits(pdf: &[u8], q: &str) -> Vec<(usize, Vec<Rect>)> {
    search(pdf, q).unwrap()
}

#[test]
fn standard_and_embedded_fonts_are_searchable() {
    let pages = pages_text(FONTS).unwrap();
    let text = pages[0].text();
    assert!(text.contains("Helvetica sample line with Café and naïve text 12"), "{text}");
    assert!(text.contains("Vera sample line"), "an embedded TrueType font decodes through its ToUnicode map");
    assert_eq!(pages[0].find("naïve").len(), 5);
    assert_eq!(pages[0].find("NAÏVE TEXT").len(), 5, "case-insensitive, also for accented letters");
    assert_eq!(pages[0].find("  sample   line  ").len(), 5, "whitespace in the query is normalised");
    assert!(pages[0].find("").is_empty() && pages[0].find("   ").is_empty());
    assert!(pages[0].find("not on the page").is_empty());
}

#[test]
fn rotated_text_stays_on_one_line() {
    let r = hits(FONTS, "rotated thirty degrees");
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].1.len(), 1, "one box, not one per word");
    let b = r[0].1[0];
    assert!(b.r - b.l > 0.1 && b.b - b.t > 0.05, "a 30 degree line has a tall box: {b:?}");
}

#[test]
fn boxes_are_in_the_displayed_page() {
    // Page rotated by 90 degrees: the heading that sits top left in the file is top right when displayed.
    let r = hits(ROTATED, "Heading");
    let b = r[0].1[0];
    assert!(b.l > 0.8 && b.t < 0.3, "{b:?}");
    let n = hits(include_bytes!("fixtures/fonts.pdf"), "Helvetica sample");
    let u = n[0].1[0];
    assert!(u.l < 0.2 && u.t < 0.15 && u.r < 0.6, "unrotated page: top left, {u:?}");
    assert!(hits(ROTATED, "Heading")[0].0 == 0);
}

#[test]
fn scanned_pages_with_a_text_layer_are_searchable_in_any_script() {
    let line = |t: &str, y: i32| OcrLine { text: t.into(), l: 2, t: y, r: 30, b: y + 5 };
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, true, &[line("Invoice (paid) é", 2), line("नमस्ते दुनिया", 9), line("你好，世界", 15)]).unwrap();
    s.add_jpeg_page(RGB, true, &[line("second page", 5)]).unwrap();
    let pdf = s.finish().unwrap();
    assert_eq!(hits(&pdf, "invoice (PAID)").len(), 1);
    assert_eq!(hits(&pdf, "नमस्ते").len(), 1);
    assert_eq!(hits(&pdf, "世界").len(), 1);
    let r = hits(&pdf, "second");
    assert_eq!(r.iter().map(|h| h.0).collect::<Vec<_>>(), vec![1]);
    let b = r[0].1[0];
    assert!(b.l >= 0.0 && b.r <= 1.0 && b.t >= 0.0 && b.b <= 1.0 && b.l < b.r && b.t < b.b);
}

#[test]
fn matches_on_several_pages_and_in_merged_documents() {
    let mk = |t: &str| {
        let mut s = ScanPdf::new();
        s.add_jpeg_page(RGB, false, &[OcrLine { text: t.into(), l: 2, t: 2, r: 30, b: 8 }]).unwrap();
        s.finish().unwrap()
    };
    let merged = merge(&[mk("alpha beta"), mk("gamma"), mk("beta again")]).unwrap();
    assert_eq!(search(&merged, "beta").unwrap().iter().map(|h| h.0).collect::<Vec<_>>(), vec![0, 2]);
    assert!(search(&merged, "delta").unwrap().is_empty());
    assert!(search(b"nope", "x").is_err());
}

#[test]
fn encrypted_documents_are_searched_after_unlocking() {
    let locked = protect(FONTS, "pw").unwrap();
    assert!(search(&locked, "naïve").is_err());
    assert_eq!(search(&unlock(&locked, "pw").unwrap(), "naïve").unwrap().len(), 1);
}

#[test]
fn rows_split_cells_at_wide_gaps() {
    let cell = |t: &str, l: i32, y: i32| OcrLine { text: t.into(), l, t: y, r: l + 8, b: y + 3 };
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, true, &[cell("Name", 1, 2), cell("Qty", 20, 2), cell("Apple", 1, 8), cell("12", 20, 8)]).unwrap();
    let pdf = s.finish().unwrap();
    let rows = pages_text(&pdf).unwrap()[0].rows();
    assert_eq!(rows, vec![vec!["Name".to_string(), "Qty".into()], vec!["Apple".into(), "12".into()]], "{rows:?}");
    let plain = pages_text(FONTS).unwrap()[0].rows();
    assert!(plain.iter().any(|r| r.len() == 1 && r[0].contains("Helvetica sample line")), "ordinary prose stays one cell: {plain:?}");
}

#[test]
fn one_page_matches_the_whole_document_read() {
    let all = pages_text(FONTS).unwrap();
    let one = page(FONTS, 0).unwrap();
    assert_eq!(one.text(), all[0].text());
    assert_eq!(one.chars.len(), all[0].chars.len());
    assert!(page(FONTS, all.len()).is_err(), "a page past the end is an error");
}
