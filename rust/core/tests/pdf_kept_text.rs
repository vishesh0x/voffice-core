//! The text of a redacted page: what no box touches can still be found and selected, what a box covers is nowhere in the file.

use documents_core::pdf::*;
use documents_core::pdf_text::{page, pages_text, PageText, Rect};

const GRAY: &[u8] = include_bytes!("fixtures/tiny_gray.jpg");
const RGB: &[u8] = include_bytes!("fixtures/tiny_rgb.jpg");
const FONTS: &[u8] = include_bytes!("fixtures/fonts.pdf");
const ROTATED: &[u8] = include_bytes!("fixtures/para_rot90.pdf");

/// The picture of a page: ink where a letter is, black in the boxes.
fn picture(t: &PageText, boxes: &[Rect]) -> Gray {
    let (w, h) = (620usize, 877usize);
    let mut g = Gray { px: vec![255; w * h], w, h };
    let mut fill = |r: &Rect, stripes: bool| {
        for y in (r.t * h as f32) as usize..((r.b * h as f32).ceil() as usize).min(h) {
            for x in (r.l * w as f32) as usize..((r.r * w as f32).ceil() as usize).min(w) {
                if !stripes || (x + y) % 2 == 0 {
                    g.px[y * w + x] = 0;
                }
            }
        }
    };
    t.chars.iter().filter_map(|c| c.1).for_each(|r| fill(&r, true));
    boxes.iter().for_each(|b| fill(b, false));
    g
}

/// The file with `boxes` on page 0, the text of that page before and after.
fn redact(pdf: &[u8], boxes: Vec<Rect>) -> (Vec<u8>, PageText, PageText) {
    let before = page(pdf, 0).unwrap();
    let picture = picture(&before, &boxes);
    let out = redact_pages(pdf, &[RedactedPage { index: 0, jpeg: GRAY.to_vec(), boxes, picture }]).unwrap();
    let after = page(&out, 0).unwrap();
    (out, before, after)
}

/// Every stream of a file, unpacked, and all the rest of it.
fn everything(pdf: &[u8]) -> String {
    let d = lopdf::Document::load_mem(pdf).unwrap();
    let mut all = format!("{:?}", d.trailer);
    for o in d.objects.values() {
        all += &format!("{o:?}");
        if let lopdf::Object::Stream(s) = o {
            all += &String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone()));
        }
    }
    all
}

fn near(a: &Rect, b: &Rect) -> bool {
    [(a.l, b.l), (a.t, b.t), (a.r, b.r), (a.b, b.b)].iter().all(|(x, y)| (x - y).abs() < 0.002)
}

#[test]
fn the_other_words_stay_where_they_were() {
    let words = page(FONTS, 0).unwrap();
    let secret = words.find("Café")[0];
    let (_, before, after) = redact(FONTS, vec![secret]);
    let text = after.text();
    assert!(text.contains("Helvetica sample line with"), "{text}");
    assert!(text.contains("and naïve text 12"), "{text}");
    for w in ["Helvetica", "sample", "naïve", "Vera"] {
        let (a, b) = (before.find(w), after.find(w));
        assert!(!b.is_empty(), "{w} is lost");
        assert!(near(&a[0], &b[0]), "{w} moved from {:?} to {:?}", a[0], b[0]);
    }
}

#[test]
fn a_covered_word_is_nowhere_in_the_file() {
    let secret = page(FONTS, 0).unwrap().find("Café");
    assert_eq!(secret.len(), 5, "one on each line");
    let (out, _, after) = redact(FONTS, secret);
    assert!(after.find("Caf").is_empty() && !after.find("sample").is_empty());
    assert!(!everything(&out).contains("Caf"));
}

/// A box over a part of a word takes the whole word, so the rest does not tell what was there.
#[test]
fn a_word_goes_as_a_whole() {
    let b = page(FONTS, 0).unwrap().find("Vera")[0];
    let (_, _, after) = redact(FONTS, vec![Rect { l: b.l + (b.r - b.l) * 0.7, ..b }]);
    assert!(after.find("Ver").is_empty(), "{}", after.text());
    assert_eq!(after.find("sample").len(), 5);
}

/// A box that is a little too high reaches into the line over it. That line can still be read, so it stays.
#[test]
fn a_box_that_only_reaches_a_line_keeps_it() {
    let b = page(FONTS, 0).unwrap().find("Helvetica")[0];
    let h = b.b - b.t;
    let (_, _, after) = redact(FONTS, vec![Rect { t: b.b - h * 0.1, b: b.b + h * 0.5, ..b }]);
    assert!(!after.find("Helvetica").is_empty());
}

/// Text that the page does not show (white on white, or under a picture of one colour) was hidden before; it does not come into the text.
#[test]
fn text_that_does_not_show_goes() {
    let before = page(FONTS, 0).unwrap();
    let hidden = before.find("naïve")[0];
    let mut g = picture(&before, &[]);
    for y in (hidden.t * g.h as f32) as usize - 1..=(hidden.b * g.h as f32) as usize + 1 {
        for x in (hidden.l * g.w as f32) as usize..=(hidden.r * g.w as f32) as usize {
            g.px[y * g.w + x] = 250;
        }
    }
    let far = Rect { l: 0.9, t: 0.95, r: 0.95, b: 0.97 };
    let out = redact_pages(FONTS, &[RedactedPage { index: 0, jpeg: GRAY.to_vec(), boxes: vec![far], picture: g }]).unwrap();
    let after = page(&out, 0).unwrap();
    assert_eq!(after.find("naïve").len(), before.find("naïve").len() - 1);
    assert!(!after.find("Café").is_empty());
}

#[test]
fn turned_pages_and_turned_text_keep_their_places() {
    let (_, before, after) = redact(ROTATED, vec![Rect { l: 0.0, t: 0.98, r: 0.02, b: 1.0 }]);
    let (a, b) = (before.find("Heading"), after.find("Heading"));
    assert!(!a.is_empty() && a.len() == b.len(), "{}", after.text());
    assert!(near(&a[0], &b[0]), "{:?} {:?}", a[0], b[0]);
}

/// The text layer of a scan is only near the words of the picture, so a box takes the whole line of it away, and no other line.
#[test]
fn a_line_of_a_scan_goes_as_a_whole() {
    let mut s = ScanPdf::new();
    let line = |t: &str, top: i32| OcrLine { text: t.into(), l: 2, t: top, r: 30, b: top + 3 };
    s.add_jpeg_page(RGB, false, &[line("account of Asha Rao", 2), line("signed in Indore", 14)]).unwrap();
    let pdf = s.finish().unwrap();
    let t = page(&pdf, 0).unwrap();
    let on = t.find("account")[0];
    // The box is on the line, but not where the layer has the name.
    let (out, _, after) = redact(&pdf, vec![Rect { l: 0.9, r: 0.99, ..on }]);
    assert!(after.find("Asha").is_empty() && after.find("account").is_empty(), "{}", after.text());
    assert!(!everything(&out).contains("Asha"));
    assert!(!after.find("signed in Indore").is_empty(), "{}", after.text());
}

#[test]
fn other_scripts_and_the_other_pages_stay() {
    let mut s = ScanPdf::new();
    let line = |t: &str, top: i32| OcrLine { text: t.into(), l: 2, t: top, r: 30, b: top + 3 };
    s.add_jpeg_page(RGB, false, &[line("नमस्ते दुनिया", 2), line("गुप्त", 14)]).unwrap();
    s.add_jpeg_page(RGB, false, &[line("second page", 2)]).unwrap();
    let pdf = s.finish().unwrap();
    let b = page(&pdf, 0).unwrap().find("गुप्त")[0];
    let (out, _, after) = redact(&pdf, vec![b]);
    assert!(!after.find("नमस्ते").is_empty(), "{}", after.text());
    assert!(after.find("गुप्त").is_empty());
    assert!(pages_text(&out).unwrap()[1].text().contains("second page"));
}

/// A second redaction of the same page works on the text that the first one left.
#[test]
fn a_page_can_be_redacted_again() {
    let first = page(FONTS, 0).unwrap().find("Café");
    let (out, _, after) = redact(FONTS, first);
    let second = after.find("Vera")[0];
    let (_, _, again) = redact(&out, vec![second]);
    assert!(again.find("Vera").is_empty() && again.find("Café").is_empty());
    assert!(!again.find("Helvetica sample").is_empty(), "{}", again.text());
}

/// Without the picture, as before, the page has no text.
#[test]
fn without_a_picture_no_text_stays() {
    let out = replace_pages_with_jpegs(FONTS, &[(0, GRAY.to_vec())]).unwrap();
    assert!(page(&out, 0).unwrap().text().trim().is_empty());
}

#[test]
fn the_grey_picture_is_small() {
    let rgba: Vec<u8> = (0..1240 * 10).flat_map(|i| if i % 1240 < 620 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    let g = Gray::of_rgba(&rgba, 1240, 10, 620);
    assert_eq!((g.w, g.h, g.px.len()), (620, 5, 3100));
    assert_eq!((g.px[0], g.px[619]), (0, 255));
    assert_eq!(Gray::of_rgba(&rgba[..8], 1240, 10, 620).px.len(), 0);
}
