//! Runs every PDF function of the core on one file and prints one line per call: ok, err (with the message), or PANIC.
//! A written file is opened again, and its page count is checked. Used to test damaged and unusual files:
//!   cargo run --release --example pdf_probe -- file.pdf [password]
use documents_core::{pdf, pdf_a, pdf_annot, pdf_edit, pdf_forms, pdf_sign, pdf_text};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

fn run<T, F: FnOnce() -> Result<T, String>>(name: &str, f: F) -> Option<T> {
    let t = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(f));
    let ms = t.elapsed().as_millis();
    let slow = if ms > 2000 { " SLOW" } else { "" };
    match r {
        Ok(Ok(v)) => { println!("{name}: ok {ms}ms{slow}"); Some(v) }
        Ok(Err(e)) => { println!("{name}: err {ms}ms{slow} {}", e.chars().take(120).collect::<String>()); None }
        Err(p) => {
            let m = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            println!("{name}: PANIC {ms}ms {m}");
            None
        }
    }
}

fn check(name: &str, out: Option<Vec<u8>>, expect: Option<usize>) {
    let Some(out) = out else { return };
    match catch_unwind(|| pdf::page_count(&out)) {
        Ok(Ok(n)) => {
            if let Some(e) = expect { if n != e { println!("{name}/reopen: BADCOUNT {n} != {e}"); } }
            if n == 0 { println!("{name}/reopen: ZERO pages"); }
        }
        Ok(Err(e)) => println!("{name}/reopen: BADOUT {e}"),
        Err(_) => println!("{name}/reopen: PANIC"),
    }
    if let Ok(dir) = std::env::var("PROBE_OUT") {
        let _ = std::fs::write(format!("{dir}/{}.pdf", name.replace('/', "_")), &out);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("read");
    let pw = args.get(2).cloned().unwrap_or_default();
    let only = std::env::var("PROBE_ONLY").unwrap_or_default();
    let want = |n: &str| only.is_empty() || only.split(',').any(|o| n.starts_with(o));
    let bytes = if !pw.is_empty() { run("unlock_pw", || pdf::unlock(&bytes, &pw)).unwrap_or(bytes) } else { bytes };
    let b = &bytes;
    let n = if want("page_count") { run("page_count", || pdf::page_count(b)) } else { None };
    if let Some(n) = n { println!("pages={n}"); }
    if want("summary") {
        if let Ok(o) = pdf::outline(b) { println!("outline={}", o.len()); }
        if let Ok(l) = pdf::page_links(b) { println!("links={:?}", l.iter().map(|l| (l.uri.clone(), l.target)).collect::<Vec<_>>()); }
        if let Ok(t) = pdf_text::pages_text(b) { println!("text={:?}", t.iter().map(|p| p.text().chars().take(60).collect::<String>()).collect::<Vec<_>>().iter().take(3).collect::<Vec<_>>()); }
        if let Ok(f) = pdf_forms::read_fields(b) { println!("fields={}", f.len()); }
        if let Ok(a) = pdf_annot::list_annots(b) { println!("annots={}", a.len()); }
        if let Ok(s) = pdf::security(b) { println!("security={:?}", (s.0, s.1)); }
    }
    if want("security") { run("security", || pdf::security(b)); }
    if want("outline") { run("outline", || pdf::outline(b)); }
    if want("links") { run("page_links", || pdf::page_links(b)); }
    if want("text") { run("pages_text", || pdf_text::pages_text(b)); run("page0_text", || pdf_text::page(b, 0)); run("search", || pdf_text::search(b, "e")); }
    if want("annots") {
        run("list_annots", || pdf_annot::list_annots(b));
        for p in 0..n.unwrap_or(1).min(20) { run(&format!("page_display{p}"), || pdf_annot::page_display(b, p)); }
        run("annot_picture", || pdf_annot::annot_picture(b, 0, 0));
        run("comments", || pdf_edit::comments(b));
        run("markup_boxes", || pdf_edit::markup_boxes(b));
        run("export_xfdf", || pdf_annot::export_xfdf(b));
    }
    if want("forms") { run("read_fields", || pdf_forms::read_fields(b)); }
    if want("meta") { run("metadata", || pdf_edit::metadata(b)); }
    if want("sign") { run("verify", || pdf_sign::verify(b)); }
    if want("pdfa") { run("pdfa_report", || pdf_a::pdfa_report(b)); }
    if want("images") {
        if let Some(im) = run("images_open", || pdf::PdfImages::open(b)) {
            let ids: Vec<u32> = im.images().iter().take(10).map(|i| i.id).collect();
            for id in ids { run("image_pixels", || im.pixels(id).map(|_| ())); }
        }
    }
    if !want("write") { return; }
    let c = n;
    check("unlock", run("unlock", || pdf::unlock(b, "")), c);
    check("rotate_all", run("rotate_all", || pdf::rotate_all(b, 90)), c);
    check("organize", run("organize", || pdf::organize(b, &[pdf::PageEdit { src: Some(0), rotation: 90 }, pdf::PageEdit { src: None, rotation: 0 }])), Some(2));
    check("subset", run("subset", || pdf::subset(b, &[0])), Some(1));
    check("merge", run("merge", || pdf::merge(&[b.clone(), b.clone()])), c.map(|c| c * 2));
    check("watermark", run("watermark", || pdf::watermark(b, "DRAFT")), c);
    check("page_numbers", run("page_numbers", || pdf::page_numbers(b)), c);
    let mut marks = BTreeMap::new();
    marks.insert(0usize, pdf::PageMarks { strokes: vec![pdf::Stroke { pts: vec![(0.1, 0.1), (0.5, 0.5)], argb: 0xFFFF0000, width_pt: 2.0, alpha: 1.0 }], stamps: vec![] });
    check("annotate", run("annotate", || pdf::annotate(b, &marks)), c);
    let hf = pdf::HeaderFooter { places: ["{page} of {pages}".into(), String::new(), String::new(), String::new(), "x".into(), String::new()], ..Default::default() };
    check("header_footer", run("header_footer", || pdf::header_footer(b, &hf)), c);
    check("crop", run("crop", || pdf_edit::crop(b, &[0], 0.1, 0.1, 0.1, 0.1)), c);
    check("set_metadata", run("set_metadata", || pdf_edit::set_metadata(b, "T", "A", "S", "K")), c);
    check("set_outline", run("set_outline", || pdf_edit::set_outline(b, &[pdf_edit::Bookmark { title: "One".into(), page: 0, level: 0 }])), c);
    check("add_note", run("add_note", || pdf_edit::add_note(b, 0, 0.5, 0.5, "note", "me")), c);
    check("text_markup", run("text_markup", || pdf_edit::add_text_markup(b, 0, "Highlight", &[(0.1, 0.1, 0.4, 0.2)], [1.0, 1.0, 0.0], "", "me")), c);
    let ink = pdf_annot::NewAnnot { points: vec![0.1, 0.1, 0.3, 0.3], ..Default::default() };
    let ft = pdf_annot::NewAnnot { kind: pdf_annot::AnnotKind::FreeText, rect: (0.1, 0.1, 0.5, 0.2), text: "Hello ünï 中文".into(), ..Default::default() };
    let added = run("add_annots", || pdf_annot::add_annots(b, 0, &[ink.clone(), ft.clone()], "me"));
    check("add_annots", added.clone(), c);
    check("flatten", run("flatten", || pdf_annot::flatten_annots(b, &[], true)), c);
    check("delete_annots", run("delete_annots", || pdf_annot::delete_annots(b, &[(0, 0)])), c);
    check("erase_at", run("erase_at", || pdf_annot::erase_at(b, 0, 0.2, 0.2, 0.05).map(|r| r.0)), c);
    if let Some(x) = run("export_xfdf2", || pdf_annot::export_xfdf(b)) { check("import_xfdf", run("import_xfdf", || pdf_annot::import_xfdf(b, &x)), c); }
    check("fill", run("fill", || pdf_forms::fill(b, &BTreeMap::new(), true).map(|r| r.bytes)), c);
    if let Some(id) = run("new_identity", || pdf_sign::new_identity("Test", "t@example.com", "", 1)) {
        let signed = run("sign", || pdf_sign::sign(b, &id, &pdf_sign::SignOptions { page: 0, rect: Some((0.1, 0.1, 0.4, 0.2)), reason: "r".into(), ..Default::default() }));
        check("sign", signed.clone(), c);
        if let Some(s) = signed { if let Some(r) = run("verify_signed", || pdf_sign::verify(&s)) { if r.iter().all(|x| !(x.digest_ok && x.signature_ok)) { println!("verify_signed: NOT_INTACT"); } } }
    }
    check("pdfa", run("convert_pdfa", || pdf_a::convert_pdfa(b, "t", "a").map(|r| r.0)), c);
    check("optimize", run("optimize", || pdf::optimize(b)), c);
    run("split_every", || pdf::split_every(b, 1));
    check("insert_blank", run("insert_blank", || pdf::insert_blank_pages(b, 0, 1)), c.map(|c| c + 1));
    check("insert_pages", run("insert_pages", || pdf::insert_pages(b, b, 0, &[0])), c.map(|c| c + 1));
    check("bates", run("bates", || pdf::bates_numbering(b, "AB", 1, 6, "")), c);
    check("protect", run("protect", || pdf::protect(b, "pw")), None);
    check("protect_with", run("protect_with", || pdf::protect_with(b, "", "owner", pdf::Allowed::ALL, true)), c);
}
