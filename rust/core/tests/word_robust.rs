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

// ------------------------------------------------------------------ 4.7, 6.9, 3.10, 3.11: RTF numbers and code pages

/// word.md 4.7 and 6.9: a number larger than 32 bits (\fs99999999999999, \cellx99999999999) refused the whole file.
#[test]
fn rtf_numbers_larger_than_32_bits_do_not_refuse_the_file() {
    let src = r"{\rtf1{\colortbl;\red99999999999\green0\blue-5;}\fs99999999999999 big\fs-20 neg\par\li99999999999\fi-99999999 indent\par\trowd\cellx-500\cellx99999999999 a\cell b\cell\row}";
    let d = read_rtf(src.as_bytes().to_vec()).unwrap();
    let t = text(&d);
    assert!(t.contains("big") && t.contains("indent") && t.contains("a|b"), "{t:?}");
    for p in &d.paras {
        assert!(p.indent.abs() <= 1584.0 && p.first_line.abs() <= 1584.0);
        for r in &p.runs {
            assert!(r.size <= 1638.0, "{}", r.size);
        }
    }
}

/// \uc2000000000 made the reader loop two thousand million times for one character, and the stand-in skip ate the text
/// after the group.
#[test]
fn rtf_unicode_stand_ins_stop_at_the_group_end() {
    let d = read_rtf(br"{\rtf1 {\uc2000000000\u1488 xx}after {\uc1\u1489\'e0}x\par}".to_vec()).unwrap();
    assert_eq!(text(&d), "\u{5D0}after \u{5D1}x");
}

/// word.md 3.10: \'hh bytes are in the document's code page (\ansicpgN, \mac) or the font's (\fcharsetN), not always
/// Windows-1252: a Russian RTF from WordPad showed "Ïðèâåò" for "Привет".
#[test]
fn rtf_bytes_follow_the_code_page_of_the_document_and_the_font() {
    let ru = br"{\rtf1\ansi\ansicpg1251{\fonttbl{\f0\fcharset204 Arial;}}\f0 \'cf\'f0\'e8\'e2\'e5\'f2\par}";
    assert_eq!(text(&read_rtf(ru.to_vec()).unwrap()), "Привет");
    let mac = br"{\rtf1\mac caf\'8e\par}";
    assert_eq!(text(&read_rtf(mac.to_vec()).unwrap()), "café");
    let mixed = b"{\\rtf1\\ansi\\ansicpg1252{\\fonttbl{\\f0\\fcharset0 Arial;}{\\f1\\fcharset161 Arial;}}\\f0 caf\\'e9 \\f1 \\'e1\\'e2 \\f0 raw\xe9\\par}";
    assert_eq!(text(&read_rtf(mixed.to_vec()).unwrap()), "café αβ rawé");
}

/// word.md 3.11: Japanese, Chinese and Korean bytes have no tables in the app yet: each two-byte character is one U+FFFD,
/// not two wrong letters, and the text after it is right.
#[test]
fn rtf_two_byte_code_pages_keep_the_text_length() {
    let ja = br"{\rtf1\ansi\ansicpg932{\fonttbl{\f0\fcharset128 MS Mincho;}}\f0 \'93\'fa\'96\'7b ok\par}";
    assert_eq!(text(&read_rtf(ja.to_vec()).unwrap()), "\u{FFFD}\u{FFFD} ok");
}
