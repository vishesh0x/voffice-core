//! Damaged, unusual and hostile PDF files (rust/testdata/pdf): no PDF function may panic, every file a tool writes must
//! open again with the right pages, and each fault found by these files stays fixed.

use documents_core::{pdf, pdf_a, pdf_annot, pdf_edit, pdf_forms, pdf_repair, pdf_sign, pdf_text};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/pdf/files")
}

fn file(name: &str) -> Vec<u8> {
    std::fs::read(dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Runs `f` on a thread with a large stack (a debug build needs far more stack for deep files than a release build).
fn big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// Every read and write function of the core on one file. Returns the problems found.
fn check_all(name: &str, b: &[u8]) -> Vec<String> {
    let mut bad = Vec::new();
    macro_rules! call {
        ($what:expr, $e:expr) => {
            match catch_unwind(AssertUnwindSafe(|| $e)) {
                Ok(r) => r.ok(),
                Err(_) => {
                    bad.push(format!("{name}: {} panicked", $what));
                    None
                }
            }
        };
    }
    let pages = call!("page_count", pdf::page_count(b));
    call!("security", pdf::security(b));
    call!("outline", pdf::outline(b));
    call!("links", pdf::page_links(b));
    call!("text", pdf_text::pages_text(b));
    call!("search", pdf_text::search(b, "e"));
    call!("annots", pdf_annot::list_annots(b));
    for p in 0..pages.unwrap_or(1).min(5) {
        call!("page_display", pdf_annot::page_display(b, p));
    }
    call!("comments", pdf_edit::comments(b));
    call!("markups", pdf_edit::markup_boxes(b));
    call!("xfdf", pdf_annot::export_xfdf(b));
    call!("fields", pdf_forms::read_fields(b));
    call!("metadata", pdf_edit::metadata(b));
    call!("verify", pdf_sign::verify(b));
    call!("pdfa_report", pdf_a::pdfa_report(b));
    if let Some(im) = call!("images", pdf::PdfImages::open(b)) {
        let ids: Vec<u32> = im.images().iter().take(5).map(|i| i.id).collect();
        for id in ids {
            call!("pixels", im.pixels(id).map(|_| ()));
        }
    }
    let n = pages.unwrap_or(0);
    let mut writes: Vec<(&str, Option<Vec<u8>>, usize)> = vec![
        ("unlock", call!("unlock", pdf::unlock(b, "")), n),
        ("rotate_all", call!("rotate_all", pdf::rotate_all(b, 90)), n),
        ("subset", call!("subset", pdf::subset(b, &[0])), 1),
        ("merge", call!("merge", pdf::merge(&[b.to_vec(), b.to_vec()])), 2 * n),
        ("watermark", call!("watermark", pdf::watermark(b, "DRAFT")), n),
        ("page_numbers", call!("page_numbers", pdf::page_numbers(b)), n),
        ("crop", call!("crop", pdf_edit::crop(b, &[0], 0.1, 0.1, 0.1, 0.1)), n),
        ("set_metadata", call!("set_metadata", pdf_edit::set_metadata(b, "T", "A", "S", "K")), n),
        ("set_outline", call!("set_outline", pdf_edit::set_outline(b, &[pdf_edit::Bookmark { title: "One".into(), page: 0, level: 0 }])), n),
        ("add_note", call!("add_note", pdf_edit::add_note(b, 0, 0.5, 0.5, "note", "me")), n),
        ("markup", call!("markup", pdf_edit::add_text_markup(b, 0, "Highlight", &[(0.1, 0.1, 0.4, 0.2)], [1.0, 1.0, 0.0], "", "me")), n),
        ("add_annots", call!("add_annots", pdf_annot::add_annots(b, 0, &[pdf_annot::NewAnnot { points: vec![0.1, 0.1, 0.3, 0.3], ..Default::default() }], "me")), n),
        ("flatten", call!("flatten", pdf_annot::flatten_annots(b, &[], true)), n),
        ("fill", call!("fill", pdf_forms::fill(b, &BTreeMap::new(), true).map(|r| r.bytes)), n),
        ("pdfa", call!("pdfa", pdf_a::convert_pdfa(b, "t", "a").map(|r| r.0)), n),
        ("optimize", call!("optimize", pdf::optimize(b)), n),
        ("insert_blank", call!("insert_blank", pdf::insert_blank_pages(b, 0, 1)), n + 1),
        ("bates", call!("bates", pdf::bates_numbering(b, "AB", 1, 6, "")), n),
        ("repair", call!("repair", pdf_repair::repair(b)), n),
    ];
    let hf = pdf::HeaderFooter { places: ["{page} of {pages}".into(), String::new(), String::new(), String::new(), String::new(), String::new()], ..Default::default() };
    writes.push(("header_footer", call!("header_footer", pdf::header_footer(b, &hf)), n));
    if let Some(parts) = call!("split_every", pdf::split_every(b, 1)) {
        if parts.len() != n {
            bad.push(format!("{name}: split_every gave {} parts for {n} pages", parts.len()));
        }
    }
    for (what, out, want) in writes {
        let Some(out) = out else { continue };
        match pdf::page_count(&out) {
            Ok(got) if got == want && got > 0 => {}
            Ok(got) => bad.push(format!("{name}: {what} wrote {got} pages, want {want}")),
            Err(e) => bad.push(format!("{name}: {what} wrote a file that does not open: {e}")),
        }
    }
    bad
}

#[test]
fn no_file_makes_a_function_panic_or_write_a_broken_file() {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "pdf")).collect();
    names.sort();
    assert!(names.len() > 150, "test files missing: {}", names.len());
    let bad = big_stack(move || {
        let mut bad = Vec::new();
        for p in names {
            let b = std::fs::read(&p).unwrap();
            bad.extend(check_all(&p.file_name().unwrap().to_string_lossy(), &b));
        }
        bad
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The larger generated files (not kept in git): PDF_TORTURE_DIR=folder from make_pdfs.py.
#[test]
fn torture_folder() {
    let Ok(d) = std::env::var("PDF_TORTURE_DIR") else { return };
    let bad = big_stack(move || {
        let mut bad = Vec::new();
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|e| e == "pdf") {
                bad.extend(check_all(&p.file_name().unwrap().to_string_lossy(), &std::fs::read(&p).unwrap()));
            }
        }
        bad
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn text(b: &[u8]) -> String {
    pdf_text::pages_text(b).unwrap().iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
}

#[test]
fn numbers_with_exponents_or_two_signs_do_not_lose_the_page() {
    // lopdf drops a whole object with such a number; PDFium shows the page. Before the fix every tool failed with
    // "object ID 3 0 not found", the text was empty and "Bookmarks" saved a file with no pages.
    for name in ["number_exponent_in_page.pdf", "number_exponent_in_annot.pdf", "annots_bad_rects.pdf", "box_overflow.pdf"] {
        let b = file(name);
        assert_eq!(text(&b), "Hello Voffice", "{name}");
        assert_eq!(pdf::page_count(&pdf_edit::set_outline(&b, &[pdf_edit::Bookmark { title: "A".into(), page: 0, level: 0 }]).unwrap()).unwrap(), 1, "{name}");
        assert_eq!(pdf::page_count(&pdf::rotate_all(&b, 90).unwrap()).unwrap(), 1, "{name}");
    }
    assert_eq!(pdf_annot::list_annots(&file("number_exponent_in_annot.pdf")).unwrap().len(), 1);
    // In the content stream too: lopdf could not read the content, so the page had no text.
    assert_eq!(text(&file("number_two_signs.pdf")), "Two signs");
}

#[test]
fn an_array_nested_too_deep_does_not_lose_the_page() {
    // lopdf gives up at 100 levels and dropped the whole page; PDFium shows it. The deep arrays are opened up now.
    let b = file("nested_array_in_page.pdf");
    let (t, n) = big_stack(move || (text(&b), pdf::page_count(&pdf::rotate_all(&b, 90).unwrap()).unwrap()));
    assert_eq!((t.as_str(), n), ("Hello Voffice", 1));
}

#[test]
fn a_page_that_cannot_be_read_is_not_saved_away() {
    // A dictionary nested 200 deep in the page: lopdf cannot read the page, so a tool must refuse to save rather than
    // write a file with no pages.
    let b = file("nested_dict_in_page.pdf");
    let r = big_stack(move || pdf_edit::set_outline(&b, &[pdf_edit::Bookmark { title: "A".into(), page: 0, level: 0 }]));
    assert_eq!(r.unwrap_err(), pdf::UNSAFE_SAVE);
}

#[test]
fn xfa_forms_are_named_and_hybrid_forms_fill() {
    // An XFA-only form has no normal fields: say so, instead of "no form fields".
    let xfa = file("form_xfa_only.pdf");
    assert!(pdf_forms::has_xfa(&xfa).unwrap());
    assert_eq!(pdf_forms::fill(&xfa, &BTreeMap::new(), false).err().as_deref(), Some(pdf_forms::XFA_ONLY));
    // A form with XFA and normal fields: Adobe's reader would show the old XFA data, so the XFA part is dropped.
    let hybrid = file("form_xfa_hybrid.pdf");
    let mut v = BTreeMap::new();
    v.insert("name".to_string(), "Ann".to_string());
    let out = pdf_forms::fill(&hybrid, &v, false).unwrap().bytes;
    assert!(!pdf_forms::has_xfa(&out).unwrap());
    assert_eq!(pdf_forms::read_fields(&out).unwrap().iter().find(|f| f.name == "name").unwrap().value, "Ann");
    assert!(!pdf_forms::has_xfa(&file("form_mixed.pdf")).unwrap());
}

#[test]
fn a_broken_encrypt_entry_is_ignored() {
    // /Encrypt points at a missing object or a number: nothing is encrypted, and PDFium shows the file.
    for name in ["encrypt_missing.pdf", "encrypt_not_dict.pdf"] {
        let b = file(name);
        assert_eq!(pdf::page_count(&b).unwrap(), 1, "{name}");
        assert_eq!(text(&b), "Hello Voffice", "{name}");
        assert_eq!(pdf::page_count(&pdf::watermark(&b, "X").unwrap()).unwrap(), 1, "{name}");
    }
}

#[test]
fn protection_that_no_password_opens_says_so() {
    for name in ["encrypt_pubsec.pdf", "encrypt_unknown_handler.pdf", "encrypt_r99.pdf"] {
        assert_eq!(pdf::page_count(&file(name)).unwrap_err(), pdf::UNSUPPORTED_PROTECTION, "{name}");
        assert_eq!(pdf::unlock(&file(name), "x").unwrap_err(), pdf::UNSUPPORTED_PROTECTION, "{name}");
    }
    // Real password protection still asks for the password.
    assert_eq!(pdf::page_count(&file("encrypt_aes_128_userpw.pdf")).unwrap_err(), "This PDF is password protected");
}

#[test]
fn every_encryption_method_unlocks() {
    for alg in ["rc4_40", "rc4_128", "aes_128", "aes_256_r5", "aes_256"] {
        for (tag, pw) in [("userpw", "user"), ("owneronly", ""), ("unicode", if alg.starts_with("rc4") { "pässwörd" } else { "pässwörd€" })] {
            let name = format!("encrypt_{alg}_{tag}.pdf");
            let out = pdf::unlock(&file(&name), pw).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(text(&out), "Hello Voffice", "{name}");
            assert_eq!(pdf::unlock(&file(&name), "owner").map(|o| text(&o)).as_deref(), Ok("Hello Voffice"), "{name} owner");
        }
        assert_eq!(pdf::unlock(&file(&format!("encrypt_{alg}_userpw.pdf")), "wrong").unwrap_err(), "Incorrect password");
    }
}

#[test]
fn text_in_a_hidden_layer_is_not_found() {
    let b = file("layers_off.pdf");
    assert_eq!(text(&b), "Hello Voffice");
    assert!(pdf_text::search(&b, "Hidden").unwrap().is_empty());
}

#[test]
fn a_zip_bomb_in_the_content_is_not_read_into_memory() {
    // 100 MB of spaces inflate from about 100 KB. Reading it all is what stopped the app with a bomb of 512 MB.
    let mut doc = lopdf::Document::load_mem(&file("good_minimal.pdf")).unwrap();
    let page = *doc.get_pages().values().next().unwrap();
    let mut s = lopdf::Stream::new(lopdf::Dictionary::new(), vec![b' '; 100 << 20]);
    s.compress().unwrap();
    let id = doc.add_object(s);
    doc.get_dictionary_mut(page).unwrap().set("Contents", lopdf::Object::Reference(id));
    let mut b = Vec::new();
    doc.save_to(&mut b).unwrap();
    assert!(b.len() < 2 << 20);
    assert_eq!(text(&b), "");
    assert!(pdf_a::pdfa_report(&b).is_ok());
}

#[test]
fn loops_and_junk_in_the_page_tree_give_the_real_pages() {
    // Before: 3 pages for a tree that lists itself, 3 for Kids with junk, 0 for Kids that is not an array, 0 for a
    // /Root that is not a catalog. Each file has one page.
    for name in ["pages_kids_cycle.pdf", "pages_kids_bad_items.pdf", "pages_kids_not_array.pdf", "root_not_catalog.pdf", "root_missing_object.pdf", "trailer_no_root.pdf"] {
        let b = file(name);
        assert_eq!(pdf::page_count(&b).unwrap(), 1, "{name}");
        assert_eq!(text(&b), "Hello Voffice", "{name}");
        assert_eq!(pdf::page_count(&pdf::page_numbers(&b).unwrap()).unwrap(), 1, "{name}");
    }
}

#[test]
fn repair_makes_a_clean_page_tree() {
    for name in ["pages_kids_cycle.pdf", "truncated_half.pdf", "truncated_no_xref.pdf", "box_zero.pdf", "cropbox_outside.pdf", "rotate_45.pdf", "objstm_n_huge.pdf"] {
        let out = pdf_repair::repair(&file(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let d = lopdf::Document::load_mem(&out).unwrap();
        let pages: Vec<_> = d.get_pages().into_values().collect();
        assert!(!pages.is_empty(), "{name}");
        for id in pages {
            let p = d.get_dictionary(id).unwrap();
            let mb: Vec<f32> = p.get(b"MediaBox").unwrap().as_array().unwrap().iter().map(|o| o.as_float().unwrap()).collect();
            assert!(mb[2] - mb[0] >= 1.0 && mb[3] - mb[1] >= 1.0, "{name}: {mb:?}");
            assert!([0, 90, 180, 270].contains(&p.get(b"Rotate").unwrap().as_i64().unwrap()), "{name}");
        }
    }
    // A page that no page tree lists is still found and shown; a file with no page at all gives an error.
    assert_eq!(pdf::page_count(&pdf_repair::repair(&file("pages_empty.pdf")).unwrap()).unwrap(), 1);
    assert!(pdf_repair::repair(&file("header_only.pdf")).is_err());
}

#[test]
fn split_every_page_of_a_long_file_is_fast_and_keeps_each_page() {
    let mut doc = lopdf::Document::load_mem(&file("links_mixed.pdf")).unwrap();
    let page = *doc.get_pages().values().next().unwrap();
    let pages_id = doc.get_dictionary(page).unwrap().get(b"Parent").unwrap().as_reference().unwrap();
    let base = doc.get_dictionary(page).unwrap().clone();
    let kids: Vec<lopdf::Object> = (0..2000).map(|_| lopdf::Object::Reference(doc.add_object(base.clone()))).collect();
    let pages = doc.get_dictionary_mut(pages_id).unwrap();
    pages.set("Kids", kids);
    pages.set("Count", 2000);
    let mut b = Vec::new();
    doc.save_to(&mut b).unwrap();
    let t = std::time::Instant::now();
    let parts = pdf::split_every(&b, 1).unwrap();
    // Reading the whole file again for each part took 66 s for 5,000 pages (release build).
    assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
    assert_eq!(parts.len(), 2000);
    for part in [&parts[0], &parts[1999]] {
        assert_eq!(pdf::page_count(part).unwrap(), 1);
        assert_eq!(text(part), "Hello Voffice");
        assert!(part.len() < 20_000, "a part holds other pages: {} bytes", part.len());
        assert!(pdf::page_links(part).unwrap().iter().any(|l| l.uri == "https://example.com/ok"));
    }
}
