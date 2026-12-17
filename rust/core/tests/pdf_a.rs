use documents_core::pdf::protect;
use documents_core::pdf_a::{convert_pdfa, pdfa_report};
use lopdf::{dictionary, Dictionary, Document, Object, Stream};

/// A one-page PDF. `with_font` adds an unembedded standard-14 Helvetica and text using it;
/// otherwise the page is blank and the file has no fonts at all. `catalog_extra` is merged into
/// the catalog (JavaScript name tree, embedded files, …).
fn make_pdf(with_font: bool, catalog_extra: Vec<(&str, Object)>) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let content = if with_font { "BT /F1 24 Tf 72 720 Td (Hello) Tj ET" } else { "" };
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let mut page = dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_id),
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Contents" => Object::Reference(content_id),
    };
    if with_font {
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        page.set("Resources", dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font_id) } });
    }
    let page_id = doc.add_object(page);
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page_id)],
            "Count" => 1,
        }),
    );
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => Object::Reference(pages_id) };
    for (key, value) in catalog_extra {
        catalog.set(key, value);
    }
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn xmp_of(bytes: &[u8]) -> String {
    let doc = Document::load_mem(bytes).unwrap();
    let cat = doc.catalog().unwrap();
    let Object::Stream(s) = doc.get_object(cat.get(b"Metadata").unwrap().as_reference().unwrap()).unwrap() else { panic!("no metadata stream") };
    assert!(!s.dict.has(b"Filter"), "XMP stream must be unfiltered");
    String::from_utf8_lossy(&s.content).into_owned()
}

#[test]
fn plain_pdf_is_not_compliant() {
    let report = pdfa_report(&make_pdf(true, vec![])).unwrap();
    assert!(!report.compliant);
    assert_eq!(report.part, "");
    assert!(!report.has_xmp && !report.has_output_intent && !report.encrypted);
    assert_eq!((report.fonts_total, report.fonts_embedded), (1, 0));
    assert_eq!(report.unembedded_fonts, vec!["Helvetica"]);
    assert!(report.issues.iter().any(|i| i.contains("No XMP")), "{:?}", report.issues);
    assert!(report.issues.iter().any(|i| i.contains("output intent")), "{:?}", report.issues);
    assert!(report.issues.iter().any(|i| i.contains("Helvetica")), "{:?}", report.issues);
}

#[test]
fn convert_with_unembedded_font_adds_xmp_and_intent_but_claims_nothing() {
    let (out, report) = convert_pdfa(&make_pdf(true, vec![]), "My <Title> & Co", "Ada \"A\" Lovelace").unwrap();
    assert!(report.has_xmp && report.has_output_intent);
    // Helvetica has no embedded program, so claiming pdfaid would be a lie.
    assert!(!report.compliant);
    assert_eq!(report.part, "");
    assert_eq!(report.unembedded_fonts, vec!["Helvetica"]);
    assert!(report.issues.iter().any(|i| i.contains("not claimed")), "{:?}", report.issues);

    let xmp = xmp_of(&out);
    assert!(xmp.contains("My &lt;Title&gt; &amp; Co"), "{xmp}");
    assert!(xmp.contains("Ada &quot;A&quot; Lovelace"), "{xmp}");
    assert!(xmp.contains("<pdf:Producer>Voffice</pdf:Producer>"));
    assert!(!xmp.contains("pdfaid"), "{xmp}");
    // A fresh report on the output agrees with the conversion report.
    let again = pdfa_report(&out).unwrap();
    assert_eq!(again.part, report.part);
    assert_eq!(again.compliant, report.compliant);
}

#[test]
fn convert_blank_page_claims_pdfa2b() {
    let (out, report) = convert_pdfa(&make_pdf(false, vec![]), "Blank", "Ada").unwrap();
    assert!(report.compliant, "{:?}", report.issues);
    assert_eq!(report.part, "2b");
    assert!(report.has_xmp && report.has_output_intent);
    assert_eq!(report.fonts_total, 0);
    let xmp = xmp_of(&out);
    assert!(xmp.contains("<pdfaid:part>2</pdfaid:part>") && xmp.contains("<pdfaid:conformance>B</pdfaid:conformance>"), "{xmp}");
    assert!(out.starts_with(b"%PDF-1.7"));
    // Round-trip: the claim survives a re-check of the saved bytes.
    let again = pdfa_report(&out).unwrap();
    assert!(again.compliant && again.part == "2b", "{:?}", again.issues);
}

#[test]
fn embedded_font_counts_and_allows_claim() {
    // Same blank page, plus a TrueType font whose descriptor carries a FontFile2 program
    // (referenced from the page resources so it is not pruned as unused).
    let mut doc = Document::load_mem(&make_pdf(false, vec![])).unwrap();
    let program = doc.add_object(Stream::new(dictionary! { "Length1" => 4 }, vec![0, 1, 0, 0]));
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "FakeSans", "Flags" => 4,
        "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
        "Ascent" => 800, "Descent" => -200, "CapHeight" => 700, "StemV" => 80,
        "FontFile2" => Object::Reference(program),
    });
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ABCDEF+FakeSans",
        "FirstChar" => 32, "LastChar" => 32, "Widths" => vec![500.into()],
        "FontDescriptor" => Object::Reference(descriptor),
    });
    let page_id = *doc.get_pages().values().next().unwrap();
    doc.get_dictionary_mut(page_id).unwrap().set("Resources", dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font) } });
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();

    let report = pdfa_report(&bytes).unwrap();
    assert_eq!((report.fonts_total, report.fonts_embedded), (1, 1));
    assert!(report.unembedded_fonts.is_empty());
    let (_, converted) = convert_pdfa(&bytes, "Embedded", "Ada").unwrap();
    assert!(converted.compliant && converted.part == "2b", "{:?}", converted.issues);
}

#[test]
fn encrypted_input_is_refused_and_reported() {
    let encrypted = protect(&make_pdf(false, vec![]), "secret").unwrap();
    let report = pdfa_report(&encrypted).unwrap();
    assert!(report.encrypted && !report.compliant);
    assert!(report.issues.iter().any(|i| i.contains("encrypted")), "{:?}", report.issues);
    let err = convert_pdfa(&encrypted, "T", "A").unwrap_err();
    assert!(err.contains("remove password first"), "{err}");
}

#[test]
fn javascript_is_reported_and_removed() {
    let js = dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("app.alert(1)") };
    let names = dictionary! { "JavaScript" => dictionary! { "Names" => vec![Object::string_literal("x"), Object::Dictionary(js.clone())] } };
    let bytes = make_pdf(false, vec![("Names", Object::Dictionary(names)), ("OpenAction", Object::Dictionary(js))]);
    let report = pdfa_report(&bytes).unwrap();
    assert!(report.issues.iter().any(|i| i.contains("JavaScript present")), "{:?}", report.issues);

    let (out, converted) = convert_pdfa(&bytes, "Clean", "Ada").unwrap();
    assert!(converted.compliant, "{:?}", converted.issues);
    assert!(converted.issues.iter().any(|i| i.contains("JavaScript removed")), "{:?}", converted.issues);
    let again = pdfa_report(&out).unwrap();
    assert!(!again.issues.iter().any(|i| i.contains("JavaScript present")), "{:?}", again.issues);
}

#[test]
fn embedded_files_block_the_claim() {
    let ef_stream = Stream::new(dictionary! { "Type" => "EmbeddedFile" }, b"data".to_vec());
    // Build by hand: the filespec needs a reference to the embedded-file stream.
    let mut doc = Document::load_mem(&make_pdf(false, vec![])).unwrap();
    let ef_id = doc.add_object(ef_stream);
    let spec_id = doc.add_object(dictionary! {
        "Type" => "Filespec", "F" => Object::string_literal("data.txt"),
        "EF" => dictionary! { "F" => Object::Reference(ef_id) },
    });
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root).unwrap().set(
        "Names",
        dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![Object::string_literal("data.txt"), Object::Reference(spec_id)] } },
    );
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();

    let report = pdfa_report(&bytes).unwrap();
    assert!(report.issues.iter().any(|i| i.contains("Embedded files")), "{:?}", report.issues);
    let (_, converted) = convert_pdfa(&bytes, "With attachment", "Ada").unwrap();
    assert!(!converted.compliant && converted.part.is_empty(), "{:?}", converted.issues);
}

#[test]
fn icc_profile_is_structurally_sound() {
    let (out, _) = convert_pdfa(&make_pdf(false, vec![]), "Blank", "Ada").unwrap();
    let doc = Document::load_mem(&out).unwrap();
    let cat = doc.catalog().unwrap();
    let intents = cat.get(b"OutputIntents").unwrap().as_array().unwrap();
    let intent = intents[0].as_dict().unwrap();
    assert_eq!(intent.get(b"S").unwrap().as_name().unwrap(), b"GTS_PDFA1");
    let profile_id = intent.get(b"DestOutputProfile").unwrap().as_reference().unwrap();
    let Object::Stream(profile) = doc.get_object(profile_id).unwrap() else { panic!("profile is not a stream") };
    assert_eq!(profile.dict.get(b"N").unwrap().as_i64().unwrap(), 3);
    let icc = profile.decompressed_content().unwrap_or_else(|_| profile.content.clone());

    assert!((500..=800).contains(&icc.len()), "profile is {} bytes", icc.len());
    let u32_at = |at: usize| u32::from_be_bytes(icc[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(u32_at(0), icc.len(), "header size field");
    assert_eq!(&icc[12..16], b"mntr");
    assert_eq!(&icc[16..20], b"RGB ");
    assert_eq!(&icc[20..24], b"XYZ ");
    assert_eq!(&icc[36..40], b"acsp");
    // PCS illuminant is D50: X≈0.9642, Y=1, Z≈0.8249 in s15Fixed16.
    let fixed = |at: usize| i32::from_be_bytes(icc[at..at + 4].try_into().unwrap()) as f64 / 65536.0;
    assert!((fixed(68) - 0.9642).abs() < 0.001 && (fixed(72) - 1.0).abs() < 0.001 && (fixed(76) - 0.8249).abs() < 0.001);

    let count = u32_at(128);
    assert!(count >= 8);
    let mut sigs = Vec::new();
    for i in 0..count {
        let at = 132 + i * 12;
        sigs.push(String::from_utf8_lossy(&icc[at..at + 4]).into_owned());
        let (offset, size) = (u32_at(at + 4), u32_at(at + 8));
        assert!(offset + size <= icc.len(), "tag {} out of bounds", sigs[i]);
        assert_eq!(offset % 4, 0, "tag {} offset unaligned", sigs[i]);
    }
    for needed in ["desc", "rXYZ", "gXYZ", "bXYZ", "rTRC", "gTRC", "bTRC", "wtpt"] {
        assert!(sigs.iter().any(|s| s == needed), "missing tag {needed}: {sigs:?}");
    }
}
