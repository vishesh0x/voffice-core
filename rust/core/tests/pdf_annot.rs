use documents_core::pdf_annot::*;
use lopdf::{dictionary, Dictionary, Document, Object, Stream};

/// One page 600 x 800 with text; `rotated`: crop box [50 60 550 760] and /Rotate 90 (shown 700 x 500).
fn page_pdf(rotated: bool, extra: impl FnOnce(&mut Document, &mut Dictionary)) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let c = doc.add_object(Stream::new(Dictionary::new(), b"BT /F1 14 Tf 100 600 Td (Hello annotations) Tj ET".to_vec()));
    let mut page = dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } };
    if rotated {
        page.set("CropBox", vec![50.into(), 60.into(), 550.into(), 760.into()]);
        page.set("Rotate", 90);
    }
    extra(&mut doc, &mut page);
    let pid = doc.add_object(page);
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![pid.into()], "Count" => 1 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn close(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), tol: f32) -> bool {
    (a.0 - b.0).abs() < tol && (a.1 - b.1).abs() < tol && (a.2 - b.2).abs() < tol && (a.3 - b.3).abs() < tol
}

fn picture() -> (Vec<u8>, u32, u32) {
    let mut px = Vec::new();
    for y in 0..4u8 {
        for x in 0..6u8 {
            px.extend([x * 40, y * 60, 200, if x == 0 { 0 } else { 255 }]);
        }
    }
    (px, 6, 4)
}

fn all_kinds() -> Vec<NewAnnot> {
    vec![
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.1, 0.1, 0.2, 0.15, 0.3, 0.12, 0.1, 0.3, 0.25, 0.32], stroke_lens: vec![3, 2], widths: vec![1.0, 3.0, 2.0, 2.0, 4.0], rgb: 0x1050E0, text: "pen".into(), ..Default::default() },
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.5, 0.1, 0.7, 0.1], width: 8.0, rgb: 0xFFE000, opacity: 0.5, multiply: true, ..Default::default() },
        NewAnnot { kind: AnnotKind::Line, points: vec![0.1, 0.5, 0.4, 0.6], width: 2.0, rgb: 0xE02020, arrow_end: true, ..Default::default() },
        NewAnnot { kind: AnnotKind::Square, rect: (0.5, 0.3, 0.7, 0.45), width: 2.0, rgb: 0x008000, fill: Some(0xC0FFC0), opacity: 0.8, ..Default::default() },
        NewAnnot { kind: AnnotKind::Circle, rect: (0.75, 0.3, 0.95, 0.45), width: 3.0, rgb: 0x800080, ..Default::default() },
        NewAnnot { kind: AnnotKind::FreeText, rect: (0.1, 0.7, 0.45, 0.85), width: 1.0, rgb: 0x202020, fill: Some(0xFFFFE0), text: "Typewriter text that wraps over more than one line — with ünïcode ✓".into(), font_size: 14.0, ..Default::default() },
        NewAnnot { kind: AnnotKind::Callout, rect: (0.55, 0.7, 0.85, 0.8), points: vec![0.95, 0.95], rgb: 0x0000C0, text: "Look here".into(), font_size: 12.0, align: 1, ..Default::default() },
        NewAnnot { kind: AnnotKind::Stamp, rect: (0.55, 0.5, 0.85, 0.62), rgb: 0xC00000, label: "NotApproved".into(), ..Default::default() },
        NewAnnot { kind: AnnotKind::Stamp, rect: (0.88, 0.5, 0.98, 0.6), picture: Some(picture()), label: "Signature".into(), ..Default::default() },
    ]
}

#[test]
fn adds_every_kind_and_lists_them() {
    for rotated in [false, true] {
        let out = add_annots(&page_pdf(rotated, |_, _| {}), 0, &all_kinds(), "Asha").unwrap();
        lopdf::Document::load_mem(&out).unwrap();
        if let Ok(dir) = std::env::var("VO_ANNOT_OUT") {
            std::fs::write(format!("{dir}/kinds-{rotated}.pdf"), &out).unwrap();
            std::fs::write(format!("{dir}/flat-{rotated}.pdf"), flatten_annots(&out, &[], false).unwrap()).unwrap();
        }
        let l = list_annots(&out).unwrap();
        let kinds: Vec<&str> = l.iter().map(|a| a.kind.as_str()).collect();
        assert_eq!(kinds, ["Ink", "Ink", "Line", "Square", "Circle", "FreeText", "FreeTextCallout", "Stamp", "Stamp"]);
        assert!(l.iter().all(|a| a.author == "Asha" && a.page == 0 && a.id.starts_with("voffice-") && a.modified.starts_with("D:")));
        assert_eq!(l.iter().map(|a| a.index).collect::<Vec<_>>(), (0..9).collect::<Vec<_>>());
        let ids: std::collections::BTreeSet<_> = l.iter().map(|a| a.id.clone()).collect();
        assert_eq!(ids.len(), 9);
        assert_eq!(l[0].rgb, 0x1050E0);
        assert_eq!(l[0].contents, "pen");
        assert!(close(l[0].rect, (0.1, 0.1, 0.3, 0.32), 0.01), "{:?}", l[0].rect);
        assert!((l[1].opacity - 0.5).abs() < 0.01);
        assert!(close(l[2].rect, (0.1, 0.5, 0.4, 0.6), 0.04), "{:?}", l[2].rect);
        assert!(close(l[3].rect, (0.5, 0.3, 0.7, 0.45), 0.01) && l[3].rgb == 0x008000, "{:?}", l[3]);
        assert!(close(l[4].rect, (0.75, 0.3, 0.95, 0.45), 0.01));
        assert!(close(l[5].rect, (0.1, 0.7, 0.45, 0.85), 0.01) && l[5].rgb == 0x202020);
        assert!(l[5].contents.contains("ünïcode ✓"), "true text kept: {}", l[5].contents);
        assert!(close(l[6].rect, (0.55, 0.7, 0.85, 0.8), 0.01), "{:?}", l[6].rect);
        assert_eq!((l[7].label.as_str(), l[7].contents.as_str(), l[7].rgb), ("NotApproved", "NotApproved", 0xC00000));
        assert!(close(l[7].rect, (0.55, 0.5, 0.85, 0.62), 0.01));
        // Adding again keeps the earlier ones.
        let more = add_annots(&out, 0, &all_kinds()[..1], "Ravi").unwrap();
        assert_eq!(list_annots(&more).unwrap().len(), 10);
    }
    assert!(add_annots(&page_pdf(false, |_, _| {}), 3, &all_kinds(), "").is_err());
    assert!(add_annots(&page_pdf(false, |_, _| {}), 0, &[NewAnnot { kind: AnnotKind::Square, ..Default::default() }], "").is_err());
}

#[test]
fn display_list_matches_input_on_rotated_cropped_page() {
    let out = add_annots(&page_pdf(true, |_, _| {}), 0, &all_kinds(), "Asha").unwrap();
    let d = page_display(&out, 0).unwrap();
    let kinds: Vec<&str> = d.iter().map(|i| i.kind.as_str()).collect();
    assert_eq!(kinds, ["ink", "ink", "line", "rect", "ellipse", "text", "callout", "stamp", "stamp"]);
    let ink = &d[0];
    assert_eq!(ink.stroke_lens, vec![3, 2]);
    for (a, b) in ink.points.iter().zip(&all_kinds()[0].points) {
        assert!((a - b).abs() < 1e-3, "{:?}", ink.points);
    }
    // Shown width is 700 pt (the crop box turned a quarter).
    assert!((ink.widths[1] - 3.0 / 700.0).abs() < 1e-4, "{:?}", ink.widths);
    assert!(d[1].widths.is_empty() && (d[1].stroke_width - 8.0 / 700.0).abs() < 1e-4 && (d[1].opacity - 0.5).abs() < 0.01);
    let line = &d[2];
    assert!(line.points.iter().zip([0.1, 0.5, 0.4, 0.6]).all(|(a, b)| (a - b).abs() < 1e-3) && line.arrow_end && !line.arrow_start, "{line:?}");
    assert!(close(d[3].rect, (0.5, 0.3, 0.7, 0.45), 1e-3) && d[3].fill == 0xC0FFC0);
    assert_eq!(d[4].fill, -1);
    assert!((d[5].font_size - 14.0 / 700.0).abs() < 1e-4 && d[5].fill == 0xFFFFE0);
    assert!((d[6].points[0] - 0.95).abs() < 1e-3 && (d[6].points[1] - 0.95).abs() < 1e-3 && d[6].arrow_start, "{:?}", d[6]);
    assert!(!d[7].has_picture && d[7].text == "NotApproved");
    assert!(d[8].has_picture);
    assert_eq!(annot_picture(&out, 0, d[8].index).unwrap(), Some(picture()));
    assert_eq!(annot_picture(&out, 0, d[7].index).unwrap(), None);
    assert_eq!(annot_picture(&out, 0, 99).unwrap(), None);
}

#[test]
fn reads_annotations_other_programs_made() {
    let bytes = page_pdf(false, |doc, page| {
        let a = |doc: &mut Document, d: Dictionary| Object::Reference(doc.add_object(d));
        let list = vec![
            a(doc, dictionary! { "Type" => "Annot", "Subtype" => "Polygon", "Rect" => vec![0.into(), 0.into(), 300.into(), 400.into()], "Vertices" => vec![60.into(), 720.into(), 300.into(), 720.into(), 180.into(), 400.into()], "IC" => vec![1.into()] }),
            a(doc, dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![300.into(), 400.into(), 320.into(), 420.into()], "Contents" => Object::string_literal("note") }),
            a(doc, dictionary! { "Type" => "Annot", "Subtype" => "Highlight", "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] }),
            a(doc, dictionary! { "Type" => "Annot", "Subtype" => "Square", "F" => 2, "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] }),
            a(doc, dictionary! { "Type" => "Annot", "Subtype" => "FreeText", "Rect" => vec![60.into(), 600.into(), 300.into(), 700.into()], "DA" => Object::string_literal("/Helv 18 Tf 1 0 0 rg"), "CL" => vec![0.into(), 0.into(), 60.into(), 650.into()] }),
        ];
        page.set("Annots", list);
    });
    let d = page_display(&bytes, 0).unwrap();
    assert_eq!(d.iter().map(|i| (i.index, i.kind.as_str())).collect::<Vec<_>>(), [(0, "polygon"), (1, "note"), (4, "callout")]);
    assert!(d[0].points.iter().zip([0.1, 0.1, 0.5, 0.1, 0.3, 0.5]).all(|(a, b)| (a - b).abs() < 1e-3) && d[0].fill == 0xFFFFFF);
    assert!(close(d[1].rect, (0.5, 0.475, 0.5333, 0.5), 1e-3), "{:?}", d[1].rect);
    assert_eq!((d[2].rgb, d[2].points.len()), (0xFF0000, 4));
    assert!((d[2].font_size - 18.0 / 600.0).abs() < 1e-4);
    let (_, n) = erase_at(&bytes, 0, 0.3, 0.1, 0.01).unwrap();
    assert_eq!(n, 1, "polygon edge");
}

#[test]
fn deletes_exactly_the_given_ones_with_their_popups() {
    let bytes = page_pdf(false, |doc, page| {
        let note = doc.new_object_id();
        let popup = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Popup", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()], "Parent" => note });
        doc.objects.insert(note, Object::Dictionary(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![0.into(), 0.into(), 20.into(), 20.into()], "Popup" => popup, "Contents" => Object::string_literal("a") }));
        let link = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()] });
        // An indirect /Annots array.
        let arr = doc.add_object(vec![Object::Reference(note), Object::Reference(popup), Object::Reference(link)]);
        page.set("Annots", arr);
    });
    let out = add_annots(&bytes, 0, &all_kinds()[..4], "x").unwrap();
    let before = list_annots(&out).unwrap();
    assert_eq!(before.iter().map(|a| a.index).collect::<Vec<_>>(), [0, 3, 4, 5, 6]);
    let gone = delete_annots(&out, &[(0, 0), (0, 4)]).unwrap();
    let after = list_annots(&gone).unwrap();
    assert_eq!(after.iter().map(|a| a.kind.as_str()).collect::<Vec<_>>(), ["Ink", "Line", "Square"]);
    let doc = Document::load_mem(&gone).unwrap();
    let pid = *doc.get_pages().values().next().unwrap();
    let annots = doc.get_dictionary(pid).unwrap().get(b"Annots").unwrap().as_array().unwrap().clone();
    assert_eq!(annots.len(), 4, "link kept, popup gone");
    assert!(delete_annots(&out, &[(0, 99)]).is_err());
    assert!(delete_annots(&out, &[(5, 0)]).is_err());
}

#[test]
fn flatten_moves_appearances_into_the_content() {
    let base = page_pdf(true, |_, _| {});
    let out = add_annots(&base, 0, &all_kinds(), "x").unwrap();
    let flat = flatten_annots(&out, &[], false).unwrap();
    assert!(list_annots(&flat).unwrap().is_empty());
    let doc = Document::load_mem(&flat).unwrap();
    let pid = *doc.get_pages().values().next().unwrap();
    assert!(doc.get_dictionary(pid).unwrap().get(b"Annots").is_err());
    let content = doc.get_page_content(pid);
    assert_eq!(String::from_utf8_lossy(&content).matches(" Do Q").count(), 9);
    let text = |b: &[u8]| documents_core::pdf_text::page(b, 0).unwrap().text();
    let t = text(&flat);
    assert!(t.starts_with(&text(&base)) && t.contains("Look here") && t.contains("NOT APPROVED"), "{t}");
    // Drawings without text leave the page text as it was.
    assert_eq!(text(&flatten_annots(&add_annots(&base, 0, &all_kinds()[..5], "x").unwrap(), &[], false).unwrap()), text(&base));
    assert!(flatten_annots(&out, &[2], false).is_err());
    // A note without appearance stays.
    let with_note = documents_core::pdf_edit::add_note(&out, 0, 0.5, 0.5, "keep", "x").unwrap();
    let l = list_annots(&flatten_annots(&with_note, &[0], true).unwrap()).unwrap();
    assert_eq!(l.iter().map(|a| a.kind.as_str()).collect::<Vec<_>>(), ["Text"]);
}

#[test]
fn erase_removes_only_the_stroke_near_the_point() {
    let strokes = [
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.1, 0.1, 0.4, 0.1], width: 2.0, ..Default::default() },
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.1, 0.5, 0.4, 0.5], width: 2.0, ..Default::default() },
        NewAnnot { kind: AnnotKind::FreeText, rect: (0.1, 0.05, 0.4, 0.15), text: "not erased".into(), ..Default::default() },
    ];
    let out = add_annots(&page_pdf(true, |_, _| {}), 0, &strokes, "x").unwrap();
    let (same, n) = erase_at(&out, 0, 0.8, 0.8, 0.02).unwrap();
    assert_eq!((n, same.len()), (0, out.len()));
    let (left, n) = erase_at(&out, 0, 0.25, 0.505, 0.01).unwrap();
    assert_eq!(n, 1);
    let d = page_display(&left, 0).unwrap();
    assert_eq!(d.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["ink", "text"]);
    assert!((d[0].points[1] - 0.1).abs() < 1e-3);
}

#[test]
fn hostile_input_never_panics() {
    assert!(list_annots(b"not a pdf").is_err());
    let odd = page_pdf(false, |_, page| page.set("Annots", 7));
    assert!(list_annots(&odd).unwrap().is_empty());
    assert!(page_display(&odd, 0).unwrap().is_empty());
    assert_eq!(list_annots(&add_annots(&odd, 0, &all_kinds(), "").unwrap()).unwrap().len(), 9);
    let huge = page_pdf(false, |doc, page| {
        let big: Vec<Object> = (0..300_000).map(|i| Object::Real(i as f64 % 600.0)).collect();
        let a = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Ink", "Rect" => vec![0.into()], "InkList" => vec![Object::Array(big), Object::Null, 3.into()], "AP" => 5 });
        let b = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Stamp", "Rect" => "x", "AP" => dictionary! { "N" => dictionary! { "On" => 1 } }, "AS" => "On" });
        let c = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "FreeText", "DA" => Object::string_literal("rg rg Tf 1 k"), "CL" => vec![1.into()] });
        let e = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Line", "L" => vec![1.into(), 2.into(), 3.into()], "BS" => 4, "LE" => 9 });
        page.set("Annots", vec![Object::Reference(a), Object::Reference(b), Object::Reference(c), Object::Reference(e), 12.into(), Object::Null]);
    });
    assert_eq!(list_annots(&huge).unwrap().len(), 4);
    let d = page_display(&huge, 0).unwrap();
    assert!(d[0].points.len() <= 200_000);
    assert!(flatten_annots(&huge, &[], true).is_ok());
    assert!(erase_at(&huge, 0, 0.5, 0.5, 0.1).is_ok());
    assert_eq!(annot_picture(&huge, 0, 1).unwrap(), None);
    assert!(delete_annots(&huge, &[(0, 4), (0, 5)]).is_ok());
    let nan = NewAnnot { kind: AnnotKind::Ink, points: vec![f32::NAN, 0.5, 0.2, f32::INFINITY, 0.3, 0.3], stroke_lens: vec![100], widths: vec![f32::NAN], width: f32::NAN, opacity: f32::NAN, ..Default::default() };
    assert!(add_annots(&odd, 0, &[nan], "").is_ok());
    let bad_pic = NewAnnot { kind: AnnotKind::Stamp, rect: (0.1, 0.1, 0.2, 0.2), picture: Some((vec![1, 2, 3], 100, 100)), ..Default::default() };
    assert!(add_annots(&odd, 0, &[bad_pic], "").is_err());
}
