use documents_core::pdf::*;

const RGB: &[u8] = include_bytes!("fixtures/tiny_rgb.jpg");
const GRAY: &[u8] = include_bytes!("fixtures/tiny_gray.jpg");

fn line(text: &str) -> OcrLine {
    OcrLine {
        text: text.into(),
        l: 2,
        t: 2,
        r: 30,
        b: 8,
    }
}

fn doc(pages: usize) -> Vec<u8> {
    let mut s = ScanPdf::new();
    for i in 0..pages {
        s.add_jpeg_page(RGB, i % 2 == 1, &[line(&format!("page {}", i + 1))])
            .unwrap();
    }
    s.finish().unwrap()
}

#[test]
fn scan_pdf_has_pages_with_the_right_geometry() {
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, false, &[]).unwrap(); // 32x24 picture: 595 wide, aspect kept
    s.add_jpeg_page(GRAY, true, &[]).unwrap(); // centred on A4
    assert_eq!(s.page_count(), 2);
    let bytes = s.finish().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(page_count(&bytes).unwrap(), 2);
    let d = lopdf::Document::load_mem(&bytes).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let mb = |i: usize| -> Vec<f32> {
        d.get_dictionary(pages[i])
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_float().unwrap())
            .collect()
    };
    assert_eq!(mb(0), vec![0.0, 0.0, 595.0, 446.25]);
    assert_eq!(mb(1), vec![0.0, 0.0, 595.0, 842.0]);
}

#[test]
fn rejects_unsupported_images() {
    let mut s = ScanPdf::new();
    assert!(s.add_jpeg_page(b"not a jpeg", false, &[]).is_err());
    assert!(s.add_jpeg_page(&RGB[..8], false, &[]).is_err());
}

#[test]
fn organize_reorders_rotates_duplicates_and_inserts_blanks() {
    let src = doc(4);
    let out = organize(
        &src,
        &[
            PageEdit {
                src: Some(2),
                rotation: 90,
            },
            PageEdit {
                src: Some(0),
                rotation: 0,
            },
            PageEdit {
                src: Some(0),
                rotation: 180,
            }, // a duplicate with its own rotation
            PageEdit {
                src: None,
                rotation: 0,
            },
        ],
    )
    .unwrap();
    assert_eq!(page_count(&out).unwrap(), 4);
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let rot = |i: usize| {
        d.get_dictionary(pages[i])
            .unwrap()
            .get(b"Rotate")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0)
    };
    assert_eq!((rot(0), rot(1), rot(2), rot(3)), (90, 0, 180, 0));
    // The blank page takes the size of the page before it.
    let mb = |i: usize| {
        format!(
            "{:?}",
            d.get_dictionary(pages[i])
                .unwrap()
                .get(b"MediaBox")
                .unwrap()
        )
    };
    assert_eq!(mb(3), mb(2));
    assert!(organize(
        &src,
        &[PageEdit {
            src: Some(9),
            rotation: 0
        }]
    )
    .is_err());
}

#[test]
fn subset_and_rotate_all() {
    let src = doc(3);
    let two = subset(&src, &[2, 0]).unwrap();
    assert_eq!(page_count(&two).unwrap(), 2);
    assert!(two.len() < src.len() + 400);
    let turned = rotate_all(&src, 270).unwrap();
    let d = lopdf::Document::load_mem(&turned).unwrap();
    assert!(d.get_pages().values().all(|id| d
        .get_dictionary(*id)
        .unwrap()
        .get(b"Rotate")
        .unwrap()
        .as_i64()
        .unwrap()
        == 270));
    let back = rotate_all(&turned, 90).unwrap();
    let d = lopdf::Document::load_mem(&back).unwrap();
    assert!(d.get_pages().values().all(|id| d
        .get_dictionary(*id)
        .unwrap()
        .get(b"Rotate")
        .unwrap()
        .as_i64()
        .unwrap()
        == 0));
}

#[test]
fn merge_joins_documents_in_order() {
    let merged = merge(&[doc(2), doc(3), doc(1)]).unwrap();
    assert_eq!(page_count(&merged).unwrap(), 6);
    // Merging a merged file again (object numbers collide between parts) still works.
    assert_eq!(
        page_count(&merge(&[merged.clone(), merged]).unwrap()).unwrap(),
        12
    );
    assert!(merge(&[b"nope".to_vec()]).is_err());
}

#[test]
fn text_layer_for_other_scripts_uses_a_tounicode_map() {
    let mut s = ScanPdf::new();
    s.add_jpeg_page(
        RGB,
        false,
        &[
            line("नमस्ते दुनिया"),
            line("你好，世界"),
            line("plain (text) \\ é"),
        ],
    )
    .unwrap();
    let bytes = s.finish().unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("/Identity-H") && text.contains("/ToUnicode") && text.contains("beginbfchar")
    );
    assert!(text.contains("3 Tr"));
}

#[test]
fn encrypted_input_is_reported_not_mangled() {
    assert!(page_count(b"%PDF-1.4\ngarbage").is_err());
}

#[test]
fn page_numbers_sit_at_the_bottom_of_turned_and_cropped_pages() {
    let src = doc(3);
    let mut d = lopdf::Document::load_mem(&src).unwrap();
    let ids: Vec<_> = d.get_pages().into_values().collect();
    // Page 2 is shown turned a quarter clockwise; page 3 shows only a cropped part of its media box.
    d.get_dictionary_mut(ids[1]).unwrap().set("Rotate", 90);
    d.get_dictionary_mut(ids[2]).unwrap().set(
        "CropBox",
        vec![100.into(), 50.into(), 400.into(), 350.into()],
    );
    let mut b = Vec::new();
    d.save_to(&mut b).unwrap();
    let n = page_numbers(&b).unwrap();
    let d = lopdf::Document::load_mem(&n).unwrap();
    let ids: Vec<_> = d.get_pages().into_values().collect();
    let tm = |i: usize| -> Vec<f32> {
        let t = String::from_utf8_lossy(&d.get_page_content(ids[i])).to_string();
        let line = t
            .lines()
            .rev()
            .find(|l| l.contains(" Tm ("))
            .unwrap()
            .to_string();
        let w: Vec<&str> = line.split_whitespace().collect();
        let at = w.iter().position(|x| *x == "Tm").unwrap();
        w[at - 6..at].iter().map(|x| x.parse().unwrap()).collect()
    };
    let a = tm(0);
    assert_eq!(&a[..4], &[1.0, 0.0, 0.0, 1.0]);
    // Turned page: the text runs up the right edge of the media box, so it reads left to right along the bottom on screen.
    let r = tm(1);
    assert_eq!(&r[..4], &[0.0, 1.0, -1.0, 0.0]);
    assert!(r[4] > 595.0 - 60.0, "{r:?}");
    // Cropped page: centred in the crop box, just above its bottom.
    let c = tm(2);
    let width = 0.556 * 2.0 + 0.278 * 3.0; // "3 / 3" in Helvetica at 1 pt
    let size = (300.0_f32 / 60.0).clamp(8.0, 24.0);
    assert!((c[4] + width * size / 2.0 - 250.0).abs() < 1.0, "{c:?}");
    assert!(c[5] > 50.0 && c[5] < 80.0, "{c:?}");
}

#[test]
fn watermark_and_page_numbers_keep_the_pages_and_add_text() {
    let src = doc(3);
    let w = watermark(&src, "DRAFT (internal) é").unwrap();
    assert_eq!(page_count(&w).unwrap(), 3);
    let d = lopdf::Document::load_mem(&w).unwrap();
    let id = *d.get_pages().values().next().unwrap();
    let content = d.get_page_content(id);
    let text = String::from_utf8_lossy(&content);
    assert!(
        text.contains("/DocGS gs") && text.contains("DRAFT \\(internal\\) \\351"),
        "{text}"
    );
    assert!(text.trim_start().starts_with('q') && text.contains("\nQ\n"));
    // Non-Latin text cannot be drawn with Helvetica and becomes '?'.
    let z = watermark(&src, "水印").unwrap();
    assert!(
        String::from_utf8_lossy(&lopdf::Document::load_mem(&z).unwrap().get_page_content(id))
            .contains("(??)")
    );
    let n = page_numbers(&w).unwrap();
    assert_eq!(page_count(&n).unwrap(), 3);
    let d = lopdf::Document::load_mem(&n).unwrap();
    let last = *d.get_pages().values().last().unwrap();
    assert!(String::from_utf8_lossy(&d.get_page_content(last)).contains("(3 / 3)"));
    assert!(watermark(b"nope", "x").is_err());
}

#[test]
fn annotate_draws_strokes_and_stamps_on_the_chosen_pages() {
    use std::collections::BTreeMap;
    let src = doc(3);
    let mut marks = BTreeMap::new();
    marks.insert(
        1,
        PageMarks {
            strokes: vec![
                Stroke {
                    pts: vec![(0.1, 0.1), (0.5, 0.5), (0.9, 0.2)],
                    argb: 0xFFFF0000,
                    width_pt: 3.0,
                    alpha: 1.0,
                },
                Stroke {
                    pts: vec![(0.2, 0.8), (0.8, 0.8)],
                    argb: 0xFF00FF00,
                    width_pt: 12.0,
                    alpha: 0.4,
                },
                Stroke {
                    pts: vec![(0.3, 0.3)],
                    argb: 0xFF000000,
                    width_pt: 1.0,
                    alpha: 1.0,
                }, // a single point is skipped
            ],
            stamps: vec![Stamp {
                rgba: [255u8, 0, 0, 128].repeat(4 * 3),
                width: 4,
                height: 3,
                cx: 0.5,
                cy: 0.5,
                w: 0.25,
            }],
        },
    );
    let out = annotate(&src, &marks).unwrap();
    assert_eq!(page_count(&out).unwrap(), 3);
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let c = |i: usize| String::from_utf8_lossy(&d.get_page_content(pages[i])).to_string();
    assert!(
        !c(0).contains(" RG") && !c(2).contains(" RG"),
        "other pages are untouched"
    );
    let p = c(1);
    assert_eq!(p.matches(" S Q").count(), 2);
    assert!(
        p.contains("1.0000 0.0000 0.0000 RG 3.00 w") && p.contains("/DocIm0 Do"),
        "{p}"
    );
    assert_eq!(
        p.matches("gs").count(),
        2,
        "one graphics state per distinct opacity"
    );
    // Bad stamp data is skipped rather than failing the whole save.
    marks.get_mut(&1).unwrap().stamps[0].rgba.truncate(5);
    assert!(annotate(&src, &marks).is_ok());
    assert_eq!(
        page_count(&annotate(&src, &BTreeMap::new()).unwrap()).unwrap(),
        3
    );
}

#[test]
fn redaction_replaces_pages_and_leaves_no_trace_of_the_old_content() {
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, false, &[line("TOP-SECRET-ALPHA")])
        .unwrap();
    s.add_jpeg_page(RGB, true, &[line("KEEP-THIS-BRAVO")])
        .unwrap();
    let src = s.finish().unwrap();
    assert!(String::from_utf8_lossy(&src).contains("TOP-SECRET-ALPHA"));
    let out = replace_pages_with_jpegs(&src, &[(0, GRAY.to_vec())]).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert!(
        !text.contains("TOP-SECRET-ALPHA"),
        "the original text is gone from the file"
    );
    assert!(
        text.contains("KEEP-THIS-BRAVO"),
        "other pages are untouched"
    );
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let mb: Vec<f32> = d
        .get_dictionary(pages[0])
        .unwrap()
        .get(b"MediaBox")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    assert_eq!(mb, vec![0.0, 0.0, 595.0, 446.25]);
    assert!(replace_pages_with_jpegs(&src, &[(5, GRAY.to_vec())]).is_err());
    assert!(replace_pages_with_jpegs(&src, &[(0, b"junk".to_vec())]).is_err());
}

#[test]
fn redaction_removes_metadata_xmp_and_structure_text() {
    use lopdf::{dictionary, Object, Stream};
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, false, &[line("page text")]).unwrap();
    let src = s.finish().unwrap();
    let mut d = lopdf::Document::load_mem(&src).unwrap();
    let info = d.add_object(dictionary! { "Title" => Object::string_literal("SECRET-TITLE"), "Keywords" => Object::string_literal("SECRET-KEYWORD") });
    d.trailer.set("Info", info);
    let mut xmp = Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        b"<x:xmpmeta><dc:title>SECRET-XMP</dc:title></x:xmpmeta>".to_vec(),
    );
    xmp.allows_compression = false;
    let xmp = d.add_object(xmp);
    let tree = d.add_object(dictionary! { "Type" => "StructTreeRoot", "K" => dictionary! { "S" => "P", "ActualText" => Object::string_literal("SECRET-ACTUAL") } });
    let outline = d.add_object(
        dictionary! { "Title" => Object::string_literal("SECRET-BOOKMARK"), "Count" => 0 },
    );
    let embedded = d.add_object(dictionary! { "Type" => "Filespec", "F" => Object::string_literal("SECRET-FILE.txt"), "Desc" => Object::string_literal("SECRET-DESC") });
    let names = d.add_object(dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![Object::string_literal("SECRET-FILE.txt"), embedded.into()] } });
    let action = d.add_object(dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("app.alert('SECRET-JS')") });
    d.trailer.set(
        "ID",
        vec![
            Object::string_literal("SECRET-ID-ONE"),
            Object::string_literal("SECRET-ID-TWO"),
        ],
    );
    let root = d.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let cat = d.get_object_mut(root).unwrap().as_dict_mut().unwrap();
    cat.set("Metadata", xmp);
    cat.set("StructTreeRoot", tree);
    cat.set("Outlines", outline);
    cat.set("Names", names);
    cat.set("OpenAction", action);
    let mut with = Vec::new();
    d.save_to(&mut with).unwrap();
    assert!(String::from_utf8_lossy(&with).contains("SECRET-XMP"));
    let out = replace_pages_with_jpegs(&with, &[(0, GRAY.to_vec())]).unwrap();
    let text = String::from_utf8_lossy(&out);
    for secret in [
        "SECRET-TITLE",
        "SECRET-KEYWORD",
        "SECRET-XMP",
        "SECRET-ACTUAL",
        "SECRET-BOOKMARK",
        "SECRET-FILE",
        "SECRET-DESC",
        "SECRET-JS",
        "SECRET-ID",
    ] {
        assert!(
            !text.contains(secret),
            "{secret} is still in the redacted file"
        );
    }
    assert_eq!(page_count(&out).unwrap(), 1);
}

#[test]
fn protect_and_unlock_round_trip() {
    let src = doc(3);
    let locked = protect(&src, "s3cret").unwrap();
    assert!(String::from_utf8_lossy(&locked).contains("/Encrypt"));
    assert!(
        !String::from_utf8_lossy(&locked).contains("page 1"),
        "text is not readable in the file"
    );
    assert_eq!(
        page_count(&locked).unwrap_err(),
        "This PDF is password protected"
    );
    assert_eq!(unlock(&locked, "wrong").unwrap_err(), "Incorrect password");
    let open = unlock(&locked, "s3cret").unwrap();
    assert_eq!(page_count(&open).unwrap(), 3);
    assert!(!String::from_utf8_lossy(&open).contains("/Encrypt"));
    assert!(String::from_utf8_lossy(&open).contains("page 1"));
    assert!(protect(&src, "").is_err());
    // Protecting a protected file with a new password needs the old one first: refused here, works after unlock.
    assert!(protect(&locked, "other").is_err());
    assert_eq!(
        page_count(&unlock(&protect(&open, "other").unwrap(), "other").unwrap()).unwrap(),
        3
    );
}

/// A one-page PDF holding a Flate-compressed RGB image with PNG "Up" prediction, plus a masked image.
fn raw_image_pdf(w: usize, h: usize) -> (Vec<u8>, Vec<u8>) {
    use lopdf::{dictionary, Document, Object, Stream};
    let pixels: Vec<u8> = (0..w * h * 3).map(|i| ((i * 7) % 251) as u8).collect();
    let mut predicted = Vec::new();
    for y in 0..h {
        predicted.push(2u8); // PNG filter "Up"
        for x in 0..w * 3 {
            let above = if y == 0 {
                0
            } else {
                pixels[(y - 1) * w * 3 + x]
            };
            predicted.push(pixels[y * w * 3 + x].wrapping_sub(above));
        }
    }
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let mut img = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        "DecodeParms" => dictionary! { "Predictor" => 15, "Colors" => 3, "Columns" => w as i64, "BitsPerComponent" => 8 } },
        predicted,
    );
    img.compress().unwrap();
    let img_id = doc.add_object(img);
    let mut masked = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8, "SMask" => img_id },
        vec![0u8; 4],
    );
    masked.allows_compression = false;
    let masked_id = doc.add_object(masked);
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 100 0 0 100 10 10 cm /Im0 Do /Im1 Do Q".to_vec(),
    ));
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()], "Contents" => content,
        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img_id, "Im1" => masked_id } } });
    doc.objects.insert(pages, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    (out, pixels)
}

#[test]
fn images_are_listed_read_and_replaced() {
    let (pdf, pixels) = raw_image_pdf(40, 30);
    let mut imgs = PdfImages::open(&pdf).unwrap();
    let list = imgs.images().to_vec();
    assert_eq!(list.len(), 2);
    let raw = list.iter().find(|i| i.width == 40).unwrap();
    assert_eq!(
        (raw.height, raw.jpeg, raw.comps, raw.recompressible),
        (30, false, 3, true)
    );
    let masked = list.iter().find(|i| i.width == 2).unwrap();
    assert!(
        !masked.recompressible,
        "an image with a soft mask is left alone"
    );
    let px = imgs.pixels(raw.id).unwrap();
    assert_eq!(
        px.data, pixels,
        "Flate and the PNG predictor are undone exactly"
    );
    assert!(imgs.replace(masked.id, RGB).is_err());
    imgs.replace(raw.id, RGB).unwrap();
    let out = imgs.save().unwrap();
    let again = PdfImages::open(&out).unwrap();
    let swapped = again.images().iter().find(|i| i.jpeg).expect("now a JPEG");
    assert_eq!((swapped.width, swapped.height, swapped.comps), (32, 24, 3));
    assert_eq!(again.pixels(swapped.id).unwrap().data, RGB);
    assert_eq!(page_count(&out).unwrap(), 1);
}

#[test]
fn scanned_pages_expose_their_jpegs() {
    let imgs = PdfImages::open(&doc(2)).unwrap();
    assert_eq!(imgs.images().len(), 2);
    assert!(imgs
        .images()
        .iter()
        .all(|i| i.jpeg && i.comps == 3 && i.recompressible));
    assert_eq!(imgs.pixels(imgs.images()[0].id).unwrap().data, RGB);
    assert!(imgs.pixels(9999).is_err());
}

#[test]
fn outline_with_nesting_actions_named_destinations_and_unicode() {
    let o = outline(include_bytes!("fixtures/outline.pdf")).unwrap();
    let got: Vec<(&str, i32, u32)> = o
        .iter()
        .map(|e| (e.title.as_str(), e.page, e.level))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Chapter 1", 0, 0),
            ("Section 1.1 é中", 1, 1),
            ("Via action", 2, 1),
            ("Named dest", 1, 0),
            ("Bad target", -1, 0)
        ]
    );
    assert!(outline(&doc(2)).unwrap().is_empty());
    assert!(outline(b"nope").is_err());
}

/// A 3-page file where page 2 is turned a quarter clockwise and page 3 shows only a cropped part of its media box.
fn turned_and_cropped() -> Vec<u8> {
    let src = doc(3);
    let mut d = lopdf::Document::load_mem(&src).unwrap();
    let ids: Vec<_> = d.get_pages().into_values().collect();
    d.get_dictionary_mut(ids[1]).unwrap().set("Rotate", 90);
    d.get_dictionary_mut(ids[2]).unwrap().set(
        "CropBox",
        vec![100.into(), 50.into(), 400.into(), 350.into()],
    );
    let mut b = Vec::new();
    d.save_to(&mut b).unwrap();
    b
}

fn numbers_before(line: &str, op: &str, n: usize) -> Vec<f32> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let at = w.iter().position(|x| *x == op).unwrap();
    w[at - n..at].iter().map(|x| x.parse().unwrap()).collect()
}

#[test]
fn ink_and_signatures_land_where_they_were_drawn_on_turned_and_cropped_pages() {
    use std::collections::BTreeMap;
    let src = turned_and_cropped();
    let first = lopdf::Document::load_mem(&src).unwrap();
    let ids: Vec<_> = first.get_pages().into_values().collect();
    let media = |i: usize| -> Vec<f32> {
        first
            .get_dictionary(ids[i])
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_float().unwrap())
            .collect()
    };
    let m2 = media(1);
    let mark = PageMarks {
        strokes: vec![Stroke {
            pts: vec![(0.1, 0.2), (0.9, 0.2)],
            argb: 0xFF000000,
            width_pt: 2.0,
            alpha: 1.0,
        }],
        stamps: vec![Stamp {
            rgba: [0u8, 0, 0, 255].repeat(4 * 2),
            width: 4,
            height: 2,
            cx: 0.5,
            cy: 0.5,
            w: 0.5,
        }],
    };
    let mut marks = BTreeMap::new();
    marks.insert(1, mark.clone());
    marks.insert(2, mark);
    let out = annotate(&src, &marks).unwrap();
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let content = |i: usize| String::from_utf8_lossy(&d.get_page_content(pages[i])).to_string();

    // Turned page: shown point (u, v) is page point (x0 + v * w, y0 + u * h). A line across the top as shown runs up the left edge.
    let p = content(1);
    let line = p.lines().find(|l| l.contains(" m ")).unwrap();
    let start = numbers_before(line, "m", 2);
    let (w, h) = (m2[2] - m2[0], m2[3] - m2[1]);
    assert!(
        (start[0] - (m2[0] + 0.2 * w)).abs() < 0.5 && (start[1] - (m2[1] + 0.1 * h)).abs() < 0.5,
        "{line}"
    );
    let end = numbers_before(line, "l", 2);
    assert!(
        (end[0] - start[0]).abs() < 0.5 && end[1] > start[1],
        "{line}"
    );
    // The signature turns with the page so it stays upright as shown: its x axis runs up the page.
    let cm = numbers_before(
        p.lines().find(|l| l.contains(" cm /DocIm")).unwrap(),
        "cm",
        6,
    );
    assert!(
        cm[0].abs() < 0.01 && cm[1] > 0.0 && cm[2] < 0.0 && cm[3].abs() < 0.01,
        "{cm:?}"
    );
    assert!(
        (cm[1] - 0.5 * h).abs() < 0.5,
        "half the shown width, which is the page height: {cm:?}"
    );

    // Cropped page: the marks are placed inside the crop box, not the media box.
    let c = content(2);
    let line = c.lines().find(|l| l.contains(" m ")).unwrap();
    let start = numbers_before(line, "m", 2);
    assert!(
        (start[0] - 130.0).abs() < 0.5 && (start[1] - 290.0).abs() < 0.5,
        "{line}"
    );
    let cm = numbers_before(
        c.lines().find(|l| l.contains(" cm /DocIm")).unwrap(),
        "cm",
        6,
    );
    assert!(
        (cm[0] - 150.0).abs() < 0.5 && (cm[4] - 175.0).abs() < 0.5,
        "{cm:?}"
    );
}

#[test]
fn watermark_is_centred_and_rises_on_turned_and_cropped_pages() {
    let src = turned_and_cropped();
    let first = lopdf::Document::load_mem(&src).unwrap();
    let ids: Vec<_> = first.get_pages().into_values().collect();
    let m2: Vec<f32> = first
        .get_dictionary(ids[1])
        .unwrap()
        .get(b"MediaBox")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    let out = watermark(&src, "DRAFT").unwrap();
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let tm = |i: usize| -> (Vec<f32>, f32) {
        let t = String::from_utf8_lossy(&d.get_page_content(pages[i])).to_string();
        let line = t
            .lines()
            .rev()
            .find(|l| l.contains(" Tm ("))
            .unwrap()
            .to_string();
        (
            numbers_before(&line, "Tm", 6),
            numbers_before(&line, "Tf", 1)[0],
        )
    };
    // The middle of the text (half its width along the text, a third of its size up) is the middle of the page as shown.
    let middle = |m: &[f32], size: f32| {
        (
            m[4] + m[0] * 5.0 * 0.62 * size / 2.0 + m[2] * size * 0.35,
            m[5] + m[1] * 5.0 * 0.62 * size / 2.0 + m[3] * size * 0.35,
        )
    };
    let (r, size) = tm(1);
    // Turned page: up the page is left to right as shown, so a text rising on screen runs up and to the left on the page.
    assert!(r[0] < 0.0 && r[1] > 0.0, "{r:?}");
    let (mx, my) = middle(&r, size);
    assert!(
        (mx - (m2[0] + m2[2]) / 2.0).abs() < 1.0 && (my - (m2[1] + m2[3]) / 2.0).abs() < 1.0,
        "{r:?}"
    );
    let (c, size) = tm(2);
    assert!(c[0] > 0.0 && c[1] > 0.0, "{c:?}");
    let (mx, my) = middle(&c, size);
    assert!(
        (mx - 250.0).abs() < 1.0 && (my - 200.0).abs() < 1.0,
        "{c:?}"
    );
}

// ------------------------------------------------------------------ scan page sizes

/// The fixture with another size in its frame header (the picture data is not decoded by these tests).
fn resized(jpeg: &[u8], w: u16, h: u16) -> Vec<u8> {
    let mut d = jpeg.to_vec();
    let mut i = 2;
    while i + 9 < d.len() {
        let m = d[i + 1];
        if d[i] == 0xFF && matches!(m, 0xC0..=0xC2) {
            d[i + 5..i + 7].copy_from_slice(&h.to_be_bytes());
            d[i + 7..i + 9].copy_from_slice(&w.to_be_bytes());
            return d;
        }
        i += 2 + u16::from_be_bytes([d[i + 2], d[i + 3]]) as usize;
    }
    panic!("no frame header");
}

fn media_boxes(pdf: &[u8]) -> Vec<Vec<f32>> {
    let d = lopdf::Document::load_mem(pdf).unwrap();
    d.get_pages()
        .into_values()
        .map(|p| {
            d.get_dictionary(p)
                .unwrap()
                .get(b"MediaBox")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o.as_float().unwrap())
                .collect()
        })
        .collect()
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

#[test]
fn scan_page_sizes_and_target_pixels() {
    assert_eq!(ScanPageSize::A4.points(), Some((595.0, 842.0)));
    assert_eq!(ScanPageSize::Letter.points(), Some((612.0, 792.0)));
    assert_eq!(ScanPageSize::Legal.points(), Some((612.0, 1008.0)));
    assert_eq!(ScanPageSize::A5.points(), Some((420.0, 595.0)));
    assert_eq!(ScanPageSize::Fit.points(), None);
    // A4 portrait picture at 300 dpi: the whole sheet.
    assert_eq!(
        scan_target_pixels(ScanPageSize::A4, 300, 595.0 / 842.0),
        (2479, 3508)
    );
    // A wide picture on Letter goes landscape (11 x 8.5 in): a 3:2 picture is limited by the width, a 6:5 one by the height.
    assert_eq!(
        scan_target_pixels(ScanPageSize::Letter, 200, 1.5),
        (2200, 1467)
    );
    assert_eq!(
        scan_target_pixels(ScanPageSize::Letter, 200, 1.2),
        (2040, 1700)
    );
    // Fit: 8.27 in wide.
    assert_eq!(
        scan_target_pixels(ScanPageSize::Fit, 300, 0.5),
        (2481, 4962)
    );
    // dpi is kept in 72..=600, bad aspects fall back to A4's.
    assert_eq!(
        scan_target_pixels(ScanPageSize::A5, 10, 595.0 / 420.0 / 2.0),
        scan_target_pixels(ScanPageSize::A5, 72, 595.0 / 420.0 / 2.0)
    );
    assert_eq!(
        scan_target_pixels(ScanPageSize::A4, 9000, f32::NAN),
        scan_target_pixels(ScanPageSize::A4, 600, 595.0 / 842.0)
    );
}

#[test]
fn letter_turns_landscape_for_a_wide_picture_and_keeps_the_text_layer() {
    let mut s = ScanPdf::new();
    let l = OcrLine {
        text: "letter landscape".into(),
        l: 2,
        t: 2,
        r: 30,
        b: 8,
    };
    s.add_jpeg_page_sized(RGB, ScanPageSize::Letter, 300, std::slice::from_ref(&l))
        .unwrap(); // 32x24: wide
    let tall = resized(RGB, 24, 32);
    s.add_jpeg_page_sized(
        &tall,
        ScanPageSize::Legal,
        300,
        &[OcrLine {
            text: "legal portrait".into(),
            ..l
        }],
    )
    .unwrap();
    let pdf = s.finish().unwrap();
    let mb = media_boxes(&pdf);
    assert!(close(&mb[0], &[0.0, 0.0, 792.0, 612.0]), "{mb:?}");
    assert!(close(&mb[1], &[0.0, 0.0, 612.0, 1008.0]), "{mb:?}");
    // Picture fills the width of the landscape sheet (scale 792/32) and is centred vertically: (612 - 594) / 2.
    let d = lopdf::Document::load_mem(&pdf).unwrap();
    let first = *d.get_pages().get(&1).unwrap();
    let content = String::from_utf8(d.get_page_content(first)).unwrap();
    assert!(
        content.starts_with("q 792.00 0 0 594.00 0.00 9.00 cm /Im0 Do Q"),
        "{content}"
    );
    let hits = documents_core::pdf_text::search(&pdf, "letter landscape").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0, 0);
    let b = hits[0].1[0];
    // The line sits at x 2..30 of 32 px and near the top of the picture.
    assert!(
        b.l > 0.03 && b.l < 0.1 && b.t > 0.0 && b.t < 0.35 && b.b <= 1.0,
        "{b:?}"
    );
    assert_eq!(
        documents_core::pdf_text::search(&pdf, "legal portrait").unwrap()[0].0,
        1
    );
}

#[test]
fn fit_at_a_dpi_gives_the_real_page_size() {
    let big = resized(RGB, 2480, 3508);
    let mut s = ScanPdf::new();
    s.add_jpeg_page_sized(
        &big,
        ScanPageSize::Fit,
        300,
        &[OcrLine {
            text: "real size".into(),
            l: 200,
            t: 300,
            r: 1200,
            b: 360,
        }],
    )
    .unwrap();
    s.add_jpeg_page_sized(RGB, ScanPageSize::Fit, 150, &[])
        .unwrap();
    s.add_jpeg_page_sized(RGB, ScanPageSize::Fit, 5, &[])
        .unwrap(); // dpi kept at 72 or more: 1 px = 1 pt
    let pdf = s.finish().unwrap();
    let mb = media_boxes(&pdf);
    assert!(
        close(
            &mb[0],
            &[0.0, 0.0, 2480.0 * 72.0 / 300.0, 3508.0 * 72.0 / 300.0]
        ),
        "{mb:?}"
    );
    assert!(
        close(
            &mb[1],
            &[0.0, 0.0, 32.0 * 72.0 / 150.0, 24.0 * 72.0 / 150.0]
        ),
        "{mb:?}"
    );
    assert!(close(&mb[2], &[0.0, 0.0, 32.0, 24.0]), "{mb:?}");
    let hits = documents_core::pdf_text::search(&pdf, "real size").unwrap();
    assert_eq!(hits.len(), 1);
    let b = hits[0].1[0];
    assert!((b.l - 200.0 / 2480.0).abs() < 0.01, "{b:?}");
    assert!(
        b.t > 0.07 && b.b < 0.12,
        "line at 300..360 of 3508 px: {b:?}"
    );
}

#[test]
fn old_scan_page_calls_give_the_same_bytes() {
    let lines = [
        OcrLine {
            text: "Invoice (paid) é".into(),
            l: 2,
            t: 2,
            r: 30,
            b: 7,
        },
        OcrLine {
            text: "नमस्ते दुनिया".into(),
            l: 2,
            t: 9,
            r: 30,
            b: 14,
        },
    ];
    let build = |f: &dyn Fn(&mut ScanPdf)| {
        let mut s = ScanPdf::new();
        f(&mut s);
        s.finish().unwrap()
    };
    // Fit with dpi 0 is the old "aspect ratio, 595 pt wide" page.
    assert_eq!(
        build(&|s| s.add_jpeg_page(RGB, false, &lines).unwrap()),
        build(&|s| s
            .add_jpeg_page_sized(RGB, ScanPageSize::Fit, 0, &lines)
            .unwrap())
    );
    // For a tall picture the old A4 page and the new A4 size are the same.
    let tall = resized(RGB, 24, 32);
    assert_eq!(
        build(&|s| s.add_jpeg_page(&tall, true, &lines).unwrap()),
        build(&|s| s
            .add_jpeg_page_sized(&tall, ScanPageSize::A4, 300, &lines)
            .unwrap())
    );
    // The old A4 call keeps a wide picture on a portrait sheet.
    let old = build(&|s| s.add_jpeg_page(RGB, true, &lines).unwrap());
    assert!(close(&media_boxes(&old)[0], &[0.0, 0.0, 595.0, 842.0]));
    assert!(close(
        &media_boxes(&build(&|s| s
            .add_jpeg_page_sized(RGB, ScanPageSize::A4, 300, &lines)
            .unwrap()))[0],
        &[0.0, 0.0, 842.0, 595.0]
    ));
}

#[test]
fn insert_pages_from_another_pdf_and_blanks() {
    let a = doc(3);
    let b = doc(2);
    // Insert both pages of b before page 2 of a: 5 pages, order a1 b1 b2 a2 a3 (page text proves it).
    let out = insert_pages(&a, &b, 1, &[]).unwrap();
    assert_eq!(page_count(&out).unwrap(), 5);
    let texts = documents_core::pdf_text::pages_text(&out).unwrap();
    let page_texts: Vec<String> = texts.iter().map(|p| p.text()).collect();
    assert!(
        page_texts[0].contains("page 1")
            && page_texts[3].contains("page 2")
            && page_texts[4].contains("page 3"),
        "{page_texts:?}"
    );
    // One selected page appended at the end.
    let out = insert_pages(&a, &b, 3, &[1]).unwrap();
    assert_eq!(page_count(&out).unwrap(), 4);
    assert!(insert_pages(&a, &b, 4, &[]).is_err());
    assert!(insert_pages(&a, &b, 0, &[2]).is_err());
    assert!(insert_pages(&a, &b, 0, &[0, 0]).is_ok()); // a page may be inserted twice
                                                       // Blank pages at the start, middle and end.
    for at in [0, 1, 3] {
        let out = insert_blank_pages(&a, at, 2).unwrap();
        assert_eq!(page_count(&out).unwrap(), 5);
    }
    assert!(insert_blank_pages(&a, 4, 1).is_err());
    assert!(insert_blank_pages(&a, 0, 0).is_err());
}

#[test]
fn split_every_n_pages() {
    let src = doc(7);
    let parts = split_every(&src, 3).unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts
            .iter()
            .map(|p| page_count(p).unwrap())
            .collect::<Vec<_>>(),
        vec![3, 3, 1]
    );
    for p in &parts {
        assert!(p.starts_with(b"%PDF-"));
    }
    assert_eq!(split_every(&src, 100).unwrap().len(), 1);
    assert_eq!(split_every(&src, 1).unwrap().len(), 7);
    assert!(split_every(&src, 0).is_err());
}

#[test]
fn bates_numbering_counts_with_prefix_and_padding() {
    let src = doc(3);
    let out = bates_numbering(&src, "ACME-", 98, 6, "").unwrap();
    let texts = documents_core::pdf_text::pages_text(&out).unwrap();
    let all: Vec<String> = texts.iter().map(|p| p.text()).collect();
    assert!(all[0].contains("ACME-000098"), "{all:?}");
    assert!(all[1].contains("ACME-000099"), "{all:?}");
    assert!(all[2].contains("ACME-000100"), "{all:?}");
}

#[test]
fn optimize_keeps_pages_and_text() {
    let src = doc(4);
    let out = optimize(&src).unwrap();
    assert_eq!(page_count(&out).unwrap(), 4);
    let texts = documents_core::pdf_text::pages_text(&out).unwrap();
    assert!(texts[0].text().contains("page 1"));
    // Optimising twice is stable and never grows the file by more than a header's worth.
    let twice = optimize(&out).unwrap();
    assert!(
        twice.len() <= out.len() + 64,
        "{} -> {}",
        out.len(),
        twice.len()
    );
}

/// A two-page form with one field over all others, as Adobe LiveCycle makes them. Redact page 1: its values go, and the value of
/// page 2 stays as text on the page.
#[test]
fn redaction_removes_the_form_values_of_the_page() {
    use lopdf::{dictionary, Object, Stream};
    let mut s = ScanPdf::new();
    s.add_jpeg_page(RGB, false, &[line("one")]).unwrap();
    s.add_jpeg_page(RGB, true, &[line("two")]).unwrap();
    let mut d = lopdf::Document::load_mem(&s.finish().unwrap()).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let text = |s: &str| Object::string_literal(s);
    let plain = |d: &mut lopdf::Document, s: String| {
        let mut x = Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()] }, s.into_bytes());
        x.allows_compression = false;
        d.add_object(x)
    };
    let top = d.new_object_id();
    let mut kids = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let ap = plain(&mut d, format!("BT (VALUE-LOOK-{i}) Tj ET"));
        let w = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => text(&format!("NAME-{i}")), "TU" => text(&format!("TIP-{i}")),
            "V" => text(&format!("VALUE-{i}")), "DV" => text(&format!("OLD-{i}")), "Parent" => top, "P" => *page, "Rect" => vec![10.into(), 10.into(), 110.into(), 30.into()], "AP" => dictionary! { "N" => ap } });
        // A field that no program drew yet, and a note that answers nothing of the form.
        let bare = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => text(&format!("BARE-{i}")), "V" => text(&format!("UNDRAWN-{i}")), "Parent" => top,
            "Rect" => vec![10.into(), 50.into(), 210.into(), 70.into()] });
        let popup = d.new_object_id();
        let note = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Contents" => text(&format!("NOTE-{i}")), "Popup" => popup, "P" => *page, "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] });
        d.objects.insert(popup, dictionary! { "Type" => "Annot", "Subtype" => "Popup", "Parent" => note, "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()] }.into());
        kids.extend([Object::from(w), bare.into()]);
        d.get_object_mut(*page).unwrap().as_dict_mut().unwrap().set("Annots", vec![w.into(), bare.into(), note.into(), popup.into()]);
    }
    d.objects.insert(top, dictionary! { "T" => text("TOP"), "Kids" => kids }.into());
    let root = d.trailer.get(b"Root").unwrap().as_reference().unwrap();
    d.get_object_mut(root).unwrap().as_dict_mut().unwrap().set("AcroForm", dictionary! { "Fields" => vec![top.into()], "DA" => text("/Helv 0 Tf 0 g") });
    let mut with = Vec::new();
    d.save_to(&mut with).unwrap();

    let out = replace_pages_with_jpegs(&with, &[(0, GRAY.to_vec())]).unwrap();
    let all = everything(&out);
    for secret in ["VALUE-0", "VALUE-LOOK-0", "NAME-0", "TIP-0", "OLD-0", "UNDRAWN-0", "BARE-0", "NOTE-0"] {
        assert!(!all.contains(secret), "{secret} is still in the redacted file");
    }
    for stays in ["VALUE-LOOK-1", "UNDRAWN-1", "NOTE-1"] {
        assert!(all.contains(stays), "{stays} of the other page is lost");
    }
    // Both pages redacted: nothing of the form is left.
    let all = everything(&replace_pages_with_jpegs(&with, &[(0, GRAY.to_vec()), (1, GRAY.to_vec())]).unwrap());
    assert!(!all.contains("VALUE") && !all.contains("UNDRAWN") && !all.contains("NOTE"));
}

/// Every string and every stream of a file, with the streams unpacked.
fn everything(bytes: &[u8]) -> String {
    fn walk(o: &lopdf::Object, out: &mut String) {
        use lopdf::Object;
        let mut dict = |d: &lopdf::Dictionary, out: &mut String| {
            for (k, v) in d {
                *out += &format!(" /{} ", String::from_utf8_lossy(k));
                walk(v, out);
            }
        };
        match o {
            Object::String(s, _) | Object::Name(s) => *out += &String::from_utf8_lossy(s),
            Object::Array(a) => a.iter().for_each(|o| walk(o, out)),
            Object::Dictionary(d) => dict(d, out),
            Object::Stream(s) => {
                dict(&s.dict, out);
                *out += &String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone()));
            }
            _ => {}
        }
        *out += "\n";
    }
    let d = lopdf::Document::load_mem(bytes).unwrap();
    let mut out = String::from_utf8_lossy(bytes).into_owned();
    d.objects.values().for_each(|o| walk(o, &mut out));
    out
}

/// One list of pictures for all pages, layer names, page labels, article titles and named places.
#[test]
fn redaction_removes_shared_pictures_and_the_other_names() {
    use lopdf::{dictionary, Object, Stream};
    let text = |s: &str| Object::string_literal(s);
    let mut d = lopdf::Document::with_version("1.7");
    let tree = d.new_object_id();
    let form = |d: &mut lopdf::Document, s: &str| {
        let mut x = Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()] }, format!("BT ({s}) Tj ET").into_bytes());
        x.allows_compression = false;
        d.add_object(x)
    };
    let (one, two, both) = (form(&mut d, "PIC-ONE"), form(&mut d, "PIC-TWO"), form(&mut d, "PIC-BOTH"));
    let layer = d.add_object(dictionary! { "Type" => "OCG", "Name" => text("LAYER-NAME") });
    let shared = d.add_object(dictionary! {
        "XObject" => dictionary! { "A" => one, "B#" => two, "P" => both },
        "Properties" => dictionary! { "L" => layer, "S1" => dictionary! { "ActualText" => text("SAID-ONE") }, "S2" => dictionary! { "ActualText" => text("SAID-TWO") } },
    });
    let mut pages = Vec::new();
    for c in ["/A Do /P Do /Span /S1 BDC EMC", "/B#23 Do /P Do /Span /S2 BDC EMC /OC /L BDC EMC"] {
        let content = d.add_object(Stream::new(dictionary! {}, c.as_bytes().to_vec()));
        pages.push(d.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content }));
    }
    let thread = d.new_object_id();
    let bead = d.add_object(dictionary! { "T" => thread, "P" => pages[1] });
    d.objects.insert(thread, dictionary! { "F" => bead, "I" => dictionary! { "Title" => text("ARTICLE-TITLE") } }.into());
    let link = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()], "A" => dictionary! { "S" => "GoTo", "D" => text("PLACE-NAME") } });
    let old = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()], "Dest" => "OLD-PLACE" });
    let page = d.get_object_mut(pages[1]).unwrap().as_dict_mut().unwrap();
    page.set("B", vec![bead.into()]);
    page.set("Annots", vec![link.into(), old.into()]);
    let count = pages.len() as i64;
    d.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => pages.iter().map(|p| (*p).into()).collect::<Vec<Object>>(), "Count" => count, "Resources" => shared, "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()] }.into());
    let root = d.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => tree, "Threads" => vec![thread.into()],
        "PageLabels" => dictionary! { "Nums" => vec![0.into(), dictionary! { "P" => text("LABEL-") }.into()] },
        "Dests" => dictionary! { "OLD-PLACE" => vec![pages[0].into(), "Fit".into()] },
        "Names" => dictionary! { "Dests" => dictionary! { "Names" => vec![text("PLACE-NAME"), dictionary! { "D" => vec![pages[0].into(), "Fit".into()] }.into()] } },
        "OCProperties" => dictionary! { "OCGs" => vec![layer.into()], "D" => dictionary! { "Name" => text("CONFIG-NAME"), "OFF" => vec![layer.into()], "Order" => vec![text("ORDER-NAME"), layer.into()] } },
    });
    d.trailer.set("Root", root);
    let mut with = Vec::new();
    d.save_to(&mut with).unwrap();

    let out = replace_pages_with_jpegs(&with, &[(0, GRAY.to_vec())]).unwrap();
    let all = everything(&out);
    for secret in ["PIC-ONE", "SAID-ONE", "LAYER-NAME", "ARTICLE-TITLE", "LABEL-", "PLACE-NAME", "OLD-PLACE", "CONFIG-NAME", "ORDER-NAME"] {
        assert!(!all.contains(secret), "{secret} is still in the redacted file");
    }
    for stays in ["PIC-TWO", "PIC-BOTH", "SAID-TWO"] {
        assert!(all.contains(stays), "{stays} of the other page is lost");
    }
    // The two links still go to page 1, and the layer is still off.
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    let links = d.get_dictionary(pages[1]).unwrap().get(b"Annots").unwrap().as_array().unwrap().clone();
    for (l, k) in links.iter().zip(["A", "Dest"]) {
        let l = d.get_dictionary(l.as_reference().unwrap()).unwrap();
        let to = if k == "A" { l.get(b"A").unwrap().as_dict().unwrap().get(b"D").unwrap() } else { l.get(b"Dest").unwrap() };
        assert_eq!(to.as_array().unwrap()[0].as_reference().unwrap(), pages[0]);
    }
    assert!(all.contains("/OFF") && all.contains("Layer 1"));
}
