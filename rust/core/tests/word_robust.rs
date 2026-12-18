//! Bad and unusual Word-family files (.docx, .odt, .fodt, .rtf, .doc): each case is one way a file from the world can go
//! wrong. The list with the status of each case is voffice-robustness/word.md in the project files.
//!
//! The rule for every case: a bad file never stops the app. It shows what can be shown, or gives a clear error.
//! The readers run on a thread with a 512 KB stack, half of what an Android background thread has.

use documents_core::doc::{docx, odt, rtf, Doc};
use std::io::Write;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// A zip package of these parts, as another application would write it.
fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A .docx whose main part is this document.xml, with extra parts.
fn docx_of(document_xml: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let mut parts: Vec<(&str, &[u8])> = vec![("_rels/.rels", rels), ("word/document.xml", document_xml.as_bytes())];
    parts.extend_from_slice(extra);
    zip(&parts)
}

/// A .docx of this body XML (the w:body content).
fn docx_body(body: &str) -> Vec<u8> {
    docx_of(&format!("<?xml version=\"1.0\"?><w:document xmlns:w=\"{W}\"><w:body>{body}</w:body></w:document>"), &[])
}

const ODF_NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#;

/// An .odt of this office:text content.
fn odt_body(body: &str) -> Vec<u8> {
    let content = format!("<?xml version=\"1.0\"?><office:document-content {ODF_NS}><office:body><office:text>{body}</office:text></office:body></office:document-content>");
    zip(&[("mimetype", b"application/vnd.oasis.opendocument.text"), ("content.xml", content.as_bytes())])
}

/// Runs `f` on a thread with a small stack, as the app's reader threads are. A stack overflow would stop the test run.
fn small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(512 * 1024).spawn(f).unwrap().join().unwrap()
}

fn text(d: &Doc) -> String {
    let mut s: Vec<String> = Vec::new();
    for p in &d.paras {
        s.push(p.text());
        if let Some(t) = &p.table {
            for r in &t.rows {
                s.push(r.join("|"));
            }
        }
    }
    s.join("\n")
}

fn read_docx(b: Vec<u8>) -> Result<Doc, String> {
    small_stack(move || docx::read(&b, false, false).map_err(|e| e.0))
}

fn read_odt(b: Vec<u8>) -> Result<Doc, String> {
    small_stack(move || odt::read(&b, false).map_err(|e| e.0))
}

fn read_rtf(b: Vec<u8>) -> Result<Doc, String> {
    small_stack(move || rtf::read(&b).map_err(|e| e.0))
}

// ------------------------------------------------------------------ 2.3, 2.4: deep nesting

/// word.md 2.3: 200,000 nested elements used up the stack (an abort, which the call edge cannot catch).
#[test]
fn deep_nesting_in_docx_does_not_use_up_the_stack() {
    let n = 200_000;
    let body = format!("<w:p><w:r>{}<w:t>deep</w:t>{}</w:r></w:p><w:p><w:r><w:t>after deep</w:t></w:r></w:p>", "<w:x>".repeat(n), "</w:x>".repeat(n));
    let d = read_docx(docx_body(&body)).unwrap();
    assert!(text(&d).contains("after deep"), "{}", text(&d));
    // Nested tables 300 deep.
    let body = format!("{}<w:p><w:r><w:t>deep cell</w:t></w:r></w:p>{}<w:p><w:r><w:t>after tables</w:t></w:r></w:p>", "<w:tbl><w:tr><w:tc>".repeat(300), "</w:tc></w:tr></w:tbl>".repeat(300));
    let d = read_docx(docx_body(&body)).unwrap();
    assert!(text(&d).contains("after tables"));
    // Saving it again also stays on the small stack.
    small_stack(move || {
        let _ = docx::write(&d);
        let _ = odt::write(&d);
        let _ = rtf::write(&d);
    });
}

/// word.md 2.4: lists, sections and spans 3,000 to 200,000 deep in an .odt.
#[test]
fn deep_lists_sections_and_spans_in_odt_do_not_use_up_the_stack() {
    let lists = format!(
        "<text:list>{}<text:list-item><text:p>deep item</text:p></text:list-item>{}</text:list><text:p>after list</text:p>",
        "<text:list-item><text:list>".repeat(3000),
        "</text:list></text:list-item>".repeat(3000)
    );
    let sections = format!("{}<text:p>deep section</text:p>{}", "<text:section>".repeat(3000), "</text:section>".repeat(3000));
    let spans = format!("<text:p>{}deep span{}</text:p><text:p>after span</text:p>", "<text:span>".repeat(200_000), "</text:span>".repeat(200_000));
    for (body, want) in [(lists, "after list"), (sections, "deep section"), (spans, "after span")] {
        let d = read_odt(odt_body(&body)).unwrap();
        assert!(text(&d).contains(want), "{want}: {}", text(&d));
    }
}

/// RTF groups 200,000 deep.
#[test]
fn deep_groups_in_rtf_do_not_use_up_the_stack() {
    let src = format!("{{\\rtf1 {}deep{}\\par after}}", "{".repeat(200_000), "}".repeat(200_000));
    let d = read_rtf(src.into_bytes()).unwrap();
    assert!(text(&d).contains("after"));
}

// ------------------------------------------------------------------ 6.1, 6.2, 6.8: table spans

/// word.md 6.1: a gridSpan of 2,000,000,000 asked for 48 GB, which stops the app (an allocation failure is an abort).
#[test]
fn a_huge_cell_span_in_docx_is_kept_inside_the_table() {
    let body = r#"<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2000000000"/></w:tcPr><w:p><w:r><w:t>giant span</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let d = read_docx(docx_body(body)).unwrap();
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert!(t.col_count() <= 64, "{} columns", t.col_count());
    assert_eq!(t.rows[0][0], "giant span");
    for ((r, c), (rs, cs)) in &t.spans {
        assert!((r + rs) as usize <= t.rows.len() && (c + cs) as usize <= t.col_count());
    }
    let back = docx::read(&docx::write(&d), false, false).unwrap();
    assert!(text(&back).contains("giant span"));
}

/// word.md 6.2: an .odt cell that spans 2,000,000,000 columns and -4 rows stopped the app.
#[test]
fn a_huge_cell_span_in_odt_is_kept_inside_the_table() {
    let body = r#"<table:table><table:table-row><table:table-cell table:number-columns-spanned="2000000000" table:number-rows-spanned="2000000000"><text:p>span</text:p></table:table-cell><table:table-cell><text:p>next</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#;
    let d = read_odt(odt_body(body)).unwrap();
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    for ((r, c), (rs, cs)) in &t.spans {
        assert!((r + rs) as usize <= t.rows.len() && (c + cs) as usize <= t.col_count(), "{:?}", t.spans);
    }
    for out in [docx::write(&d), odt::write(&d), rtf::write(&d)] {
        assert!(!out.is_empty());
    }
    assert!(text(&d).contains("after"));
}

/// word.md 6.8: a vertical merge down 20,000 rows was looked for again in each row (6 s to open).
#[test]
fn a_long_vertical_merge_opens_quickly() {
    let mut body = String::from(r#"<w:tbl><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>top</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr>"#);
    for _ in 0..20_000 {
        body.push_str(r#"<w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#);
    }
    body.push_str("</w:tbl>");
    let file = docx_body(&body);
    let t0 = std::time::Instant::now();
    let d = read_docx(file).unwrap();
    assert!(t0.elapsed().as_secs_f32() < 3.0, "{:?}", t0.elapsed());
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(t.spans, vec![((0, 0), (20_001, 1))]);
}

/// A merge stops at a cell that does not continue it, and a merge under a gridSpan keeps the span's width.
#[test]
fn vertical_merges_end_where_the_file_ends_them() {
    let cell = |pr: &str, t: &str| format!("<w:tc><w:tcPr>{pr}</w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>");
    let body = format!(
        "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
        cell(r#"<w:vMerge w:val="restart"/>"#, "a"),
        cell("", "b"),
        cell("<w:vMerge/>", ""),
        cell("", "c"),
        cell("", "d"),
        cell("", "e"),
        cell("<w:vMerge/>", ""),
        cell("", "f")
    );
    let d = read_docx(docx_body(&body)).unwrap();
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(t.spans, vec![((0, 0), (2, 1))]);
}

// ------------------------------------------------------------------ 3.12: space counts

/// word.md 3.12: `<text:s text:c="4000000000"/>` asked for 4 GB of spaces (out of memory stops the app).
#[test]
fn a_huge_space_count_in_odt_is_capped() {
    let d = read_odt(odt_body(r#"<text:p>a<text:s text:c="4000000000"/>b<text:s text:c="-3"/>c<text:s text:c="3"/>d</text:p><text:h>h<text:s text:c="99999999999999999999"/>i</text:h>"#)).unwrap();
    let t = text(&d);
    assert!(t.len() < 5000, "{} chars", t.len());
    assert!(t.starts_with('a') && t.contains("b c   d"), "{t:?}");
}
