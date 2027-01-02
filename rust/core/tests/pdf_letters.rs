//! PDF text that the app writes in any language: the device draws the letters that the standard fonts do not have.
use documents_core::pdf::{header_footer, watermark, HeaderFooter};
use documents_core::pdf_annot::{add_annots, flatten_annots, list_annots, AnnotKind, NewAnnot};
use documents_core::pdf_letters::{set_device, Device, Outline};
use documents_core::{pdf_forms, pdf_sign, pdf_text};
use lopdf::{dictionary, Document, Object, Stream};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Draws each letter as a box of 0.6 em by 0.7 em, and nothing for a space.
struct Boxes;
impl Device for Boxes {
    fn outline(&self, text: &str, _bold: bool) -> Option<Outline> {
        let mut o = Outline { width: text.chars().count() as f32 * 0.6, ..Outline::default() };
        for (i, _) in text.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let x = i as f32 * 0.6;
            o.verbs.extend([0, 1, 1, 1, 4]);
            o.points.extend([x + 0.05, 0.0, x + 0.55, 0.0, x + 0.55, -0.7, x + 0.05, -0.7]);
        }
        Some(o)
    }
}

/// What a broken device says.
struct Broken(Outline);
impl Device for Broken {
    fn outline(&self, _: &str, _: bool) -> Option<Outline> {
        Some(self.0.clone())
    }
}

static ONE: Mutex<()> = Mutex::new(());
/// The device is one for the whole program, so these tests run one after the other.
fn device(d: Option<Arc<dyn Device>>) -> MutexGuard<'static, ()> {
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set_device(d);
    g
}
fn boxes() -> MutexGuard<'static, ()> {
    device(Some(Arc::new(Boxes)))
}

fn blank(pages: usize) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pid = doc.new_object_id();
    let kids: Vec<Object> = (0..pages)
        .map(|_| {
            let c = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
            doc.add_object(dictionary! { "Type" => "Page", "Parent" => pid, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()], "Contents" => c }).into()
        })
        .collect();
    doc.objects.insert(pid, Object::Dictionary(dictionary! { "Type" => "Pages", "Count" => pages as i64, "Kids" => kids }));
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pid });
    doc.trailer.set("Root", root);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}
fn text(pdf: &[u8], page: usize) -> String {
    pdf_text::page(pdf, page).unwrap().text().trim().to_string()
}
fn header(place: usize, t: &str) -> HeaderFooter {
    let mut h = HeaderFooter { first_number: 1, ..HeaderFooter::default() };
    h.places[place] = t.to_string();
    h
}
/// All streams of the file, unpacked.
fn streams(pdf: &[u8]) -> String {
    let d = Document::load_mem(pdf).unwrap();
    d.objects.values().filter_map(|o| o.as_stream().ok()).map(|s| String::from_utf8_lossy(&s.decompressed_content().unwrap_or(s.content.clone())).into_owned() + "\n").collect()
}

#[test]
fn a_header_in_any_language_shows_and_can_be_found() {
    let _g = boxes();
    let t = "पृष्ठ {page} / {pages}";
    let out = header_footer(&blank(3), &header(1, t)).unwrap();
    for p in 0..3 {
        assert_eq!(text(&out, p), format!("पृष्ठ {} / 3", p + 1));
    }
    assert_eq!(pdf_text::search(&out, "पृष्ठ 2").unwrap().len(), 1);
    // In the middle of the page, at the place of the letters.
    let words = pdf_text::page(&out, 0).unwrap();
    let r = words.find("पृष्ठ 1 / 3")[0];
    let wide = 11.0 * 0.6 * 600.0 / 66.0 / 600.0;
    assert!((r.l + r.r - 1.0).abs() < 0.01 && (r.r - r.l - wide).abs() < 0.02, "{r:?} {wide}");
    let s = streams(&out);
    assert!(s.contains(" re") || s.contains(" l"), "the letters are drawn");
    assert!(!s.contains('?'));
}

#[test]
fn text_from_right_to_left_keeps_its_order() {
    let _g = boxes();
    for t in ["مسودة سرية 12", "טיוטה (סודי)"] {
        assert_eq!(text(&header_footer(&blank(1), &header(0, t)).unwrap(), 0), t);
        assert_eq!(text(&watermark(&blank(1), t).unwrap(), 0).replace('\n', " "), t, "a watermark");
    }
}

#[test]
fn the_standard_fonts_write_what_they_have() {
    let _g = boxes();
    let out = header_footer(&blank(1), &header(0, "5 € – “été” • 10 ™")).unwrap();
    assert_eq!(text(&out, 0), "5 € – “été” • 10 ™");
    let d = Document::load_mem(&out).unwrap();
    assert!(!d.objects.values().any(|o| o.as_stream().is_ok_and(|s| s.dict.get(b"Subtype").is_ok_and(|n| n.as_name().is_ok_and(|n| n == b"Form")))), "no drawn letters");
    // A letter with its mark as two signs is the one letter of the font.
    assert_eq!(text(&header_footer(&blank(1), &header(0, "e\u{301}te\u{301}")).unwrap(), 0), "été");
}

#[test]
fn with_no_device_other_letters_are_question_marks() {
    let _g = device(None);
    assert_eq!(text(&header_footer(&blank(1), &header(0, "नम 1")).unwrap(), 0), "?? 1");
}

/// A device that has no outline for a small picture (emoji).
struct NoPictures;
impl Device for NoPictures {
    fn outline(&self, text: &str, bold: bool) -> Option<Outline> {
        if text.contains('😀') { None } else { Boxes.outline(text, bold) }
    }
}

#[test]
fn a_letter_that_cannot_show_leaves_the_others() {
    let _g = device(Some(Arc::new(NoPictures)));
    assert_eq!(text(&header_footer(&blank(1), &header(0, "नम 😀 स्ते")).unwrap(), 0), "नम ? स्ते");
    assert_eq!(text(&header_footer(&blank(1), &header(0, "Hi 😀")).unwrap(), 0), "Hi ?");
    // A form says that it cannot, so that the app can give a picture.
    let v = BTreeMap::from([("name".to_string(), "नम 😀".to_string())]);
    assert_eq!(pdf_forms::fill(&form(), &v, false).unwrap().skipped, ["name"]);
}

#[test]
fn a_broken_device_does_no_harm() {
    let ok = Outline { width: 1.0, verbs: vec![0, 1], points: vec![0.0, 0.0, 1.0, 1.0] };
    for bad in [
        Outline { width: f32::NAN, ..ok.clone() },
        Outline { width: -1.0, ..ok.clone() },
        Outline { width: 1e30, ..ok.clone() },
        Outline { points: vec![0.0, f32::INFINITY, 1.0, 1.0], ..ok.clone() },
        Outline { points: vec![0.0], ..ok.clone() },
        Outline { verbs: vec![0, 9], ..ok.clone() },
        Outline { verbs: vec![1, 1], ..ok.clone() },
        Outline { verbs: vec![], points: vec![], ..ok },
    ] {
        let _g = device(Some(Arc::new(Broken(bad.clone()))));
        assert_eq!(text(&header_footer(&blank(1), &header(0, "नम 1")).unwrap(), 0), "?? 1", "{bad:?}");
    }
}

#[test]
fn many_pages_share_what_they_can() {
    let _g = boxes();
    let n = |pdf: &[u8]| Document::load_mem(pdf).unwrap().objects.len();
    let plain = n(&header_footer(&blank(50), &header(1, "Draft")).unwrap());
    let same = n(&header_footer(&blank(50), &header(1, "मसौदा")).unwrap());
    assert!(same <= plain + 6, "{same} {plain}");
    let each = header_footer(&blank(50), &header(1, "पृष्ठ {page}")).unwrap();
    assert!(n(&each) <= plain + 56, "{} {plain}", n(&each));
    let fonts = Document::load_mem(&each).unwrap().objects.values().filter(|o| o.as_dict().is_ok_and(|d| d.get(b"Type").is_ok_and(|t| t.as_name().is_ok_and(|t| t == b"FontDescriptor")))).count();
    assert_eq!(fonts, 1);
}

#[test]
fn a_second_header_keeps_the_first() {
    let _g = boxes();
    let one = header_footer(&blank(2), &header(0, "पहला")).unwrap();
    let two = header_footer(&one, &header(5, "दूसरा {page}")).unwrap();
    let t = text(&two, 1);
    assert!(t.contains("पहला") && t.contains("दूसरा 2"), "{t}");
}

fn note(kind: AnnotKind, text: &str, label: &str) -> NewAnnot {
    NewAnnot { kind, rect: (0.1, 0.1, 0.5, 0.3), text: text.into(), label: label.into(), font_size: 10.0, rgb: 0xFF0000, opacity: 1.0, ..NewAnnot::default() }
}

#[test]
fn notes_and_stamps_show_their_language() {
    let _g = boxes();
    let long = "यह एक लंबी टिप्पणी है ".repeat(6).trim().to_string();
    let out = add_annots(&blank(1), 0, &[note(AnnotKind::FreeText, &format!("{long}\nplain – line"), "")], "आशा").unwrap();
    assert_eq!(list_annots(&out).unwrap()[0].contents, format!("{long}\nplain – line"));
    let flat = flatten_annots(&out, &[], false).unwrap();
    let t = text(&flat, 0);
    assert!(t.lines().count() >= 4, "the box is 240 points wide, and the text is broken: {t}");
    assert_eq!(t.split_whitespace().collect::<Vec<_>>().join(" "), format!("{long} plain – line"));
    let boxes_of = pdf_text::page(&flat, 0).unwrap().find("लंबी");
    assert!(boxes_of.len() >= 3 && boxes_of.iter().all(|r| r.l >= 0.1 && r.r <= 0.5), "{boxes_of:?}");
    let stamp = add_annots(&blank(1), 0, &[note(AnnotKind::Stamp, "", "स्वीकृत")], "").unwrap();
    assert_eq!(text(&flatten_annots(&stamp, &[], false).unwrap(), 0), "स्वीकृत");
}

fn form() -> Vec<u8> {
    let mut doc = Document::load_mem(&blank(1)).unwrap();
    let page = *doc.get_pages().values().next().unwrap();
    let f = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => Object::string_literal("name"), "Ff" => 4096, "DA" => Object::string_literal("/Helv 10 Tf 0 g"), "Rect" => vec![50.into(), 600.into(), 200.into(), 700.into()] });
    doc.get_dictionary_mut(page).unwrap().set("Annots", vec![f.into()]);
    doc.catalog_mut().unwrap().set("AcroForm", dictionary! { "Fields" => vec![Object::Reference(f)] });
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn a_form_takes_any_language() {
    let _g = boxes();
    let long = "आशा वर्मा इंदौर मध्य प्रदेश भारत आशा वर्मा इंदौर";
    let v = BTreeMap::from([("name".to_string(), long.to_string())]);
    for flat in [false, true] {
        let r = pdf_forms::fill(&form(), &v, flat).unwrap();
        assert!(r.skipped.is_empty(), "{:?}", r.skipped);
        if flat {
            let t = text(&r.bytes, 0);
            assert_eq!(t.split_whitespace().collect::<Vec<_>>().join(" "), long);
            assert!(t.lines().count() >= 2);
        } else {
            assert_eq!(pdf_forms::read_fields(&r.bytes).unwrap()[0].value, long);
        }
    }
}

#[test]
fn a_line_that_chooses_its_size_fits_the_field() {
    let _g = boxes();
    let one = |size: &str, v: &str| {
        let mut doc = Document::load_mem(&form()).unwrap();
        let f = doc.objects.iter().find(|(_, o)| o.as_dict().is_ok_and(|d| d.has(b"FT"))).map(|(i, _)| *i).unwrap();
        let d = doc.get_dictionary_mut(f).unwrap();
        d.set("Ff", 0);
        d.set("DA", Object::string_literal(format!("/Helv {size} Tf 0 g")));
        let mut b = Vec::new();
        doc.save_to(&mut b).unwrap();
        let out = pdf_forms::fill(&b, &BTreeMap::from([("name".to_string(), v.to_string())]), true).unwrap().bytes;
        pdf_text::page(&out, 0).unwrap().find(v)[0]
    };
    // The field goes from 50 to 200 of 600.
    for v in ["आशावर्माइंदौरमध्यप्रदेशभारतआशावर्माइंदौर", "a rather long name that is much too wide"] {
        let r = one("0", v);
        assert!(r.r * 600.0 <= 199.0, "{v} {}", r.r * 600.0);
        assert!(one("12", v).r * 600.0 > 200.0, "a size of the file stays");
    }
}

#[test]
fn a_signature_shows_the_name_and_stays_valid() {
    let _g = boxes();
    let id = pdf_sign::new_identity("आशा वर्मा", "", "", 1).unwrap();
    let out = pdf_sign::sign(&blank(1), &id, &pdf_sign::SignOptions { rect: Some((0.1, 0.1, 0.6, 0.2)), reason: "मैं सहमत हूँ".into(), ..Default::default() }).unwrap();
    let s = streams(&out);
    assert!(!s.contains('?') && s.contains("/F0"), "{s}");
    let v = &pdf_sign::verify(&out).unwrap()[0];
    assert!(v.digest_ok && v.signature_ok && v.covers_whole_file, "{v:?}");
}
