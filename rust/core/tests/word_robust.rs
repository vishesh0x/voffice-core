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

/// word.md 3.11: Japanese, Chinese and Korean text written as \'hh bytes (WordPad and older programs) showed two wrong letters
/// for each character. The two-byte code pages are read with the tables in doc/cjk.
#[test]
fn rtf_two_byte_code_pages_are_read() {
    let cases: [(&[u8], &str); 6] = [
        (br"{\rtf1\ansi\ansicpg932{\fonttbl{\f0\fcharset128 MS Mincho;}}\f0 \'93\'fa\'96\'7b\'8c\'ea ok\par}", "日本語 ok"),
        (br"{\rtf1\ansi\ansicpg932 \'83\'5c\'83\'74\'83\'67\'b1\'b2\'b3\par}", "ソフトｱｲｳ"),
        // The second byte can be a plain letter in the text: 0x83 'A' is "ア".
        (br"{\rtf1\ansi\ansicpg932 \'83A\par}", "ア"),
        (br"{\rtf1\ansi\ansicpg949{\fonttbl{\f0\fcharset129 Gulim;}}\f0 \'c7\'d1\'b1\'b9\'be\'ee\par}", "한국어"),
        (br"{\rtf1\ansi\ansicpg950 \'a4\'a4\'a4\'e5\'c1\'63\'c5\'e9\par}", "中文繁體"),
        (br"{\rtf1\ansi{\fonttbl{\f0\fcharset0 Arial;}{\f1\fcharset134 SimSun;}}\f0 latin \f1 \'bc\'f2\'cc\'e5\'d6\'d0\'ce\'c4\par}", "latin 简体中文"),
    ];
    for (src, want) in cases {
        assert_eq!(text(&read_rtf(src.to_vec()).unwrap()), want, "{}", String::from_utf8_lossy(src));
    }
    // A code with no character is one U+FFFD, and the text after it is right.
    assert_eq!(text(&read_rtf(br"{\rtf1\ansicpg936 \'81\'7f ok\par}".to_vec()).unwrap()), "\u{FFFD} ok");
}

// ------------------------------------------------------------------ 1.4, 1.6 to 1.8, 2.1, 2.2: damaged and unusual packages

const P1: &str = "<w:p><w:r><w:t>first paragraph</w:t></w:r></w:p>";

/// word.md 2.1, 2.2: bad XML in the main part, or a main part cut short, refused the whole file. The text up to the fault is
/// shown, and the document is marked damaged (the app opens it as a copy).
#[test]
fn a_damaged_main_part_shows_the_text_up_to_the_fault() {
    let head = format!("<?xml version=\"1.0\"?><w:document xmlns:w=\"{W}\"><w:body>{P1}");
    for (tail, want) in [
        ("<w:p><w:r><w:t>third is cu", "third is cu"),
        ("<w:p><w:r><w:t>a & b</w:t></w:r></w:p><w:p><w:r><w:t>after the damage</w:t></w:r></w:p></w:body></w:document>", "after the damage"),
        ("<w:p><w:r><w:t>x</w:r></w:t></w:p><w:p><w:r><w:t>after the wrong tag</w:t></w:r></w:p></w:body></w:document>", "after the wrong tag"),
    ] {
        let d = read_docx(docx_of(&format!("{head}{tail}"), &[])).unwrap();
        assert!(d.damaged, "{tail}");
        let t = text(&d);
        assert!(t.contains("first paragraph") && t.contains(want), "{t:?}");
    }
    let whole = read_docx(docx_body(P1)).unwrap();
    assert!(!whole.damaged);
}

/// word.md 1.4: one part with a bad checksum (here a picture) refused the whole file.
#[test]
fn a_part_with_a_bad_checksum_does_not_refuse_the_file() {
    let doc = format!("<w:document xmlns:w=\"{W}\"><w:body>{P1}</w:body></w:document>");
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, b) in [("word/document.xml", doc.as_bytes()), ("word/media/x.png", b"not really a picture, but some bytes".as_slice())] {
        z.start_file(n, stored).unwrap();
        z.write_all(b).unwrap();
    }
    let mut file = z.finish().unwrap().into_inner();
    // Change one byte of the stored picture: its checksum no longer fits.
    let at = file.windows(8).position(|w| w == b"not real").unwrap();
    file[at] = b'N';
    let d = read_docx(file).unwrap();
    assert!(text(&d).contains("first paragraph"));
    assert!(!d.damaged, "only a picture was damaged");
}

/// word.md 1.6, 1.7: the main part where the package's own list says it is, in any letter case.
#[test]
fn the_main_part_is_found_where_the_package_says() {
    let rels = |target: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{target}"/></Relationships>"#);
    let doc = format!("<w:document xmlns:w=\"{W}\"><w:body>{P1}<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>styled</w:t></w:r></w:p></w:body></w:document>");
    let styles = format!("<w:styles xmlns:w=\"{W}\"><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/></w:style></w:styles>");
    for (main, styles_at) in [("word/document2.xml", "word/styles.xml"), ("document.xml", "styles.xml"), ("Word/Document.xml", "Word/Styles.xml")] {
        let r = rels(main);
        let file = zip(&[("_rels/.rels", r.as_bytes()), (main, doc.as_bytes()), (styles_at, styles.as_bytes())]);
        let d = read_docx(file).unwrap_or_else(|e| panic!("{main}: {e}"));
        assert!(text(&d).contains("first paragraph"), "{main}");
        assert_eq!(d.paras[1].style, documents_core::doc::PStyle::H1, "{main}: styles beside the main part are used");
    }
}

/// word.md 1.8: picture targets with "../", %20 and back slashes.
#[test]
fn picture_targets_with_dots_escapes_and_back_slashes_are_found() {
    // A 1x1 PNG.
    let pic: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53,
        0xDE, 0, 0, 0, 12, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0, 0, 3, 1, 1, 0, 0x18, 0xDD, 0x8D, 0xB0, 0, 0, 0, 0, 0x49, 0x45,
        0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let blip = |id: &str| format!(r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="x"><wp:extent cx="914400" cy="914400"/><a:graphic xmlns:a="y"><a:graphicData><a:blip r:embed="{id}" xmlns:r="z"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#);
    let doc = format!("<w:document xmlns:w=\"{W}\"><w:body>{}{}{}</w:body></w:document>", blip("a"), blip("b"), blip("c"));
    let rel = |id: &str, t: &str| format!(r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{t}"/>"#);
    let rels = format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}{}{}</Relationships>"#, rel("a", "../media/up.png"), rel("b", "media/b%20c.png"), rel("c", "media/slash.png"));
    let file = docx_of(&doc, &[("word/_rels/document.xml.rels", rels.as_bytes()), ("media/up.png", pic), ("word/media/b c.png", pic), ("word\\media\\slash.png", pic)]);
    let d = read_docx(file).unwrap();
    assert_eq!(d.paras.iter().filter(|p| p.image.is_some()).count(), 3);
}

/// word.md 1.2: a flat .fodt cut short opened as an empty document with no message.
#[test]
fn a_flat_odt_cut_short_shows_its_text() {
    let flat = format!("<?xml version=\"1.0\"?><office:document {ODF_NS} office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:body><office:text><text:p>flat whole</text:p><text:p>flat cu");
    let d = read_odt(flat.into_bytes()).unwrap();
    assert!(d.damaged);
    assert_eq!(text(&d), "flat whole\nflat cu");
}

/// word.md 1.12, 2.1: an .odt with damaged content XML shows what was read; one with a password says so.
#[test]
fn damaged_and_password_odt_files() {
    let content = format!("<office:document-content {ODF_NS}><office:body><office:text><text:p>before</text:p><text:p>bad & amp</text:p><text:p>after</text:p></office:text></office:body></office:document-content>");
    let file = zip(&[("mimetype", b"application/vnd.oasis.opendocument.text"), ("content.xml", content.as_bytes())]);
    let d = read_odt(file).unwrap();
    assert!(d.damaged);
    assert_eq!(text(&d), "before\nbad & amp\nafter");
    let manifest = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"><manifest:encryption-data manifest:checksum-type="SHA1/1K"/></manifest:file-entry></manifest:manifest>"#;
    let file = zip(&[("mimetype", b"application/vnd.oasis.opendocument.text"), ("META-INF/manifest.xml", manifest), ("content.xml", b"\x93\x01 encrypted bytes")]);
    let e = read_odt(file).unwrap_err();
    assert!(e.contains("password"), "{e}");
}

// ------------------------------------------------------------------ 1.11, 1.13: passwords

/// word.md 1.13: a .doc with a password (the fEncrypted flag) showed its encrypted bytes as garbage text.
#[test]
fn a_doc_with_a_password_says_so() {
    let mut b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/corpus/report.doc")).unwrap();
    assert!(documents_core::legacy::read_doc(&b).is_ok());
    // The Word stream starts at a sector boundary with 0xA5EC; set fEncrypted (bit 0x0100 of the flags at 0x0A).
    let fib = (512..b.len() - 2).step_by(512).find(|&i| b[i] == 0xEC && b[i + 1] == 0xA5).unwrap();
    b[fib + 0x0B] |= 0x01;
    let e = documents_core::legacy::read_doc(&b).unwrap_err();
    assert!(e.contains("password"), "{e}");
}

/// word.md 1.11: a .docx with a password is an OLE file; it said "Not a .docx file".
#[test]
fn a_docx_with_a_password_says_so() {
    // An OLE file with an EncryptionInfo stream, made from a real .doc by renaming its Word stream.
    let mut b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/corpus/report.doc")).unwrap();
    let e = read_docx(b.clone()).unwrap_err();
    assert!(e.contains(".doc"), "a .doc named .docx: {e}");
    // A directory entry is 128 bytes: the name in UTF-16 with its end NUL, and at byte 64 the name's length in bytes.
    let name: Vec<u8> = "WordDocument".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let entry = b.windows(name.len()).position(|w| w == name.as_slice()).unwrap();
    let full: Vec<u8> = "EncryptionInfo\0".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b[entry..entry + full.len()].copy_from_slice(&full);
    b[entry + 64] = full.len() as u8;
    let e = read_docx(b).unwrap_err();
    assert!(e.contains("password"), "{e}");
}

// ------------------------------------------------------------------ 2.5, 2.9, 2.10: prefixes and alternate content

/// word.md 2.5: a .docx with another prefix (`ns0:`, from some XML libraries) or the default namespace opened as an empty
/// document with no message.
#[test]
fn other_xml_prefixes_and_the_default_namespace_are_read() {
    for doc in [
        format!("<ns0:document xmlns:ns0=\"{W}\"><ns0:body><ns0:p><ns0:pPr><ns0:jc ns0:val=\"center\"/></ns0:pPr><ns0:r><ns0:t>prefix ns0</ns0:t></ns0:r></ns0:p></ns0:body></ns0:document>"),
        format!("<document xmlns=\"{W}\"><body><p><r><t>default namespace</t></r></p></body></document>"),
        "<w:document xmlns:w=\"http://purl.oclc.org/ooxml/wordprocessingml/main\"><w:body><w:p><w:r><w:t>strict</w:t></w:r></w:p></w:body></w:document>".to_string(),
    ] {
        let d = read_docx(docx_of(&doc, &[])).unwrap();
        assert!(!text(&d).is_empty(), "{doc}");
    }
    let d = read_docx(docx_of(&format!("<ns0:document xmlns:ns0=\"{W}\"><ns0:body><ns0:p><ns0:pPr><ns0:jc ns0:val=\"center\"/></ns0:pPr><ns0:r><ns0:t>x</ns0:t></ns0:r></ns0:p></ns0:body></ns0:document>"), &[])).unwrap();
    assert_eq!(d.paras[0].align, 1, "attributes get the usual prefix too");
}

/// word.md 2.9, 2.10: a text box in mc:AlternateContent shows once; when Word would not know the Choice, the Fallback is used.
#[test]
fn alternate_content_shows_one_branch() {
    let ns = "xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
    let alt = |requires: &str| {
        format!(
            "<w:document xmlns:w=\"{W}\" {ns}><w:body><w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"{requires}\"><w:drawing><wp:anchor><wp:extent cx=\"900000\" cy=\"300000\"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>choice box</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>fallback box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r><w:r><w:t>after</w:t></w:r></w:p></w:body></w:document>"
        )
    };
    let all = |d: &Doc| d.paras.iter().map(|p| format!("{}{}", p.text(), p.text_box.as_ref().map(|t| t.text.clone()).unwrap_or_default())).collect::<Vec<_>>().join("|");
    let known = all(&read_docx(docx_of(&alt("wps"), &[])).unwrap());
    assert!(known.contains("choice box") && !known.contains("fallback box"), "{known}");
    let unknown = all(&read_docx(docx_of(&alt("w99"), &[])).unwrap());
    assert!(unknown.contains("fallback box") && !unknown.contains("choice box"), "{unknown}");
}

// ------------------------------------------------------------------ 6.7: long tables

/// word.md 6.7: each cell of a table looked for its own paragraphs one by one, so saving a 50,000-row table took 2 s as
/// .docx and 8 s as .odt.
#[test]
fn a_long_table_saves_quickly() {
    let mut body = String::from("<w:tbl>");
    for i in 0..20_000 {
        body.push_str(&format!("<w:tr><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>row {i}</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr>"));
    }
    body.push_str("</w:tbl>");
    let d = read_docx(docx_body(&body)).unwrap();
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert!(t.rich_at(19_999, 0).is_some(), "the last cell keeps its bold run");
    let t0 = std::time::Instant::now();
    let out = docx::write(&d);
    assert!(t0.elapsed().as_secs_f32() < 4.0, "{:?}", t0.elapsed());
    let back = docx::read(&out, false, false).unwrap();
    let bt = back.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(bt.rows[19_999][0], "row 19999");
    assert!(bt.rich_at(19_999, 0).unwrap()[0].runs[0].b);
}

/// word.md 6.7: the .odt writer counted the columns again for each row (a look at every row), so a 50,000-row table took
/// 3 s to save. Time grows with the rows, not with their square; merges and shading stay on the right cells.
#[test]
fn a_long_table_saves_quickly_as_odt() {
    let table = |rows: usize| {
        let mut body = String::from("<w:tbl>");
        for i in 0..rows {
            let shade = if i == rows - 1 { "<w:tcPr><w:shd w:fill=\"FF0000\"/></w:tcPr>" } else { "" };
            body.push_str(&format!("<w:tr><w:tc>{shade}<w:p><w:r><w:t>row {i}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr>"));
        }
        body.push_str("<w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc></w:tr></w:tbl>");
        read_docx(docx_body(&body)).unwrap()
    };
    let time = |d: &Doc| {
        let t0 = std::time::Instant::now();
        let out = odt::write(d);
        (t0.elapsed().as_secs_f64(), out)
    };
    let (small, big) = (table(2_000), table(16_000));
    let _ = time(&small);
    let (ts, _) = time(&small);
    let (tb, out) = time(&big);
    assert!(tb < ts * 20.0 + 0.5, "8 times the rows took {:.1} times as long ({ts:.3} s, {tb:.3} s)", tb / ts);
    let back = read_odt(out).unwrap();
    let t = back.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(t.rows[15_999][0], "row 15999");
    assert_eq!(t.rows[16_000][0], "wide");
    assert!(t.spans.iter().any(|&(at, (_, cs))| at == (16_000, 0) && cs == 2), "{:?}", t.spans);
    assert!(t.shading.iter().any(|&(at, c)| at == (15_999, 0) && c & 0xFF_FFFF == 0xFF0000), "{:?}", &t.shading);
}

// ------------------------------------------------------------------ 9.1, 9.2: saving

/// The body text of every paragraph and table cell, with characters that XML 1.0 does not allow left out.
fn body_text(d: &Doc) -> String {
    text(d).chars().filter(|&c| matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)).collect()
}

/// word.md 9.2: text with a control character (from a damaged file or pasted text) made a saved file with invalid XML, which
/// Word and LibreOffice refuse to open.
#[test]
fn a_saved_file_is_valid_xml_whatever_the_text_holds() {
    let mut d = Doc::new(vec![documents_core::doc::Para::text_para(documents_core::doc::PStyle::Body, "ctl\u{1}\u{2}\u{B}end \u{FFFF} 😀 \u{5D0} & <tag>")], documents_core::doc::Looks::default_looks());
    d.header = "head\u{7}er".into();
    for out in [docx::write(&d), odt::write(&d)] {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            if !name.ends_with(".xml") {
                continue;
            }
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            assert!(!s.chars().any(|c| (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') || c == '\u{FFFF}'), "{name}");
        }
    }
    let back = docx::read(&docx::write(&d), false, false).unwrap();
    assert_eq!(text(&back), "ctlend  😀 \u{5D0} & <tag>");
}

/// word.md 9.1: every sample file keeps its body text when it is saved as .docx, .odt and .rtf and read again.
#[test]
fn every_sample_file_keeps_its_text_through_each_writer() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for sub in ["corpus", "complex"] {
        for e in std::fs::read_dir(format!("{dir}/{sub}")).unwrap() {
            files.push(e.unwrap().path());
        }
    }
    let mut checked = 0;
    for f in files {
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("").to_string();
        let b = std::fs::read(&f).unwrap();
        let d = match ext.as_str() {
            "docx" => docx::read(&b, false, false).unwrap(),
            "odt" | "fodt" => odt::read(&b, false).unwrap(),
            "rtf" => rtf::read(&b).unwrap(),
            "doc" => documents_core::legacy::read_doc(&b).unwrap(),
            _ => continue,
        };
        let want = body_text(&d.accepted());
        // Words only: a writer may keep a cell's empty last paragraph or not.
        let words = |s: &str| s.replace('|', " ").split_whitespace().map(|w| w.to_string()).collect::<Vec<_>>();
        let same = |got: &str, how: &str| {
            let (a, b) = (words(got), words(&want));
            if a != b {
                let i = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                panic!("{} through {how} at word {i}: {:?} vs {:?}", f.display(), &a[i.saturating_sub(3)..(i + 5).min(a.len())], &b[i.saturating_sub(3)..(i + 5).min(b.len())]);
            }
        };
        same(&body_text(&docx::read(&docx::write(&d), false, false).unwrap().accepted()), ".docx");
        same(&body_text(&odt::read(&odt::write(&d.accepted()), false).unwrap()), ".odt");
        same(&body_text(&rtf::read(&rtf::write(&d.accepted())).unwrap()), ".rtf");
        checked += 1;
    }
    assert!(checked >= 10, "{checked} files");
}

// ------------------------------------------------------------------ 1.16, 3.8: Word XML files and imported parts

/// word.md 1.16: Word 2003 XML and Word 2007 flat XML are read by the .docx reader (they opened as raw XML text).
#[test]
fn word_xml_files_are_read() {
    let w2003 = r#"<?xml version="1.0"?><?mso-application progid="Word.Document"?><w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml" xmlns:wx="http://schemas.microsoft.com/office/word/2003/auxHint"><w:body><wx:sect><w:p><w:r><w:t>word 2003</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl></wx:sect></w:body></w:wordDocument>"#;
    assert_eq!(documents_core::office_logic::flat_word_kind(w2003.as_bytes()), Some("docx"));
    let d = read_docx(w2003.as_bytes().to_vec()).unwrap();
    assert_eq!(text(&d), "word 2003\n\ncell");
    let flat = format!(r#"<?xml version="1.0"?><?mso-application progid="Word.Document"?><pkg:package xmlns:pkg="http://schemas.microsoft.com/office/2006/xmlPackage"><pkg:part pkg:name="/word/document.xml"><pkg:xmlData><w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>flat package</w:t></w:r></w:p></w:body></w:document></pkg:xmlData></pkg:part><pkg:part pkg:name="/word/styles.xml"><pkg:xmlData><w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style></w:styles></pkg:xmlData></pkg:part></pkg:package>"#);
    let d = read_docx(flat.into_bytes()).unwrap();
    assert_eq!(text(&d), "flat package");
    assert_eq!(d.paras[0].style, documents_core::doc::PStyle::H1);
    // Other XML is not a Word file.
    assert_eq!(documents_core::office_logic::flat_word_kind(b"<html><body>x</body></html>"), None);
}

/// word.md 3.8: an imported HTML or RTF part (w:altChunk) showed nothing.
#[test]
fn imported_html_and_rtf_parts_are_shown_in_place() {
    let doc = format!("<w:document xmlns:w=\"{W}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body>{P1}<w:altChunk r:id=\"h\"/><w:altChunk r:id=\"t\"/><w:p><w:r><w:t>last</w:t></w:r></w:p></w:body></w:document>");
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="h" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/aFChunk" Target="chunk.htm"/><Relationship Id="t" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/aFChunk" Target="chunk.rtf"/></Relationships>"#;
    let file = docx_of(&doc, &[("word/_rels/document.xml.rels", rels.as_bytes()), ("word/chunk.htm", b"<html><body><p>from html</p></body></html>"), ("word/chunk.rtf", br"{\rtf1 from rtf\par}")]);
    let d = read_docx(file).unwrap();
    assert_eq!(text(&d), "first paragraph\nfrom html\nfrom rtf\nlast");
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// word.md 1.2: a .doc file cut short (a download that stopped) was refused, because its directory is at the end.
#[test]
fn a_doc_cut_short_shows_the_text_up_to_the_cut() {
    use documents_core::legacy::{read_doc, DOC_DAMAGED};
    let full = fixture("corpus/report.doc");
    let whole = read_doc(&full).unwrap();
    assert!(!whole.damaged);
    let cut = read_doc(&full[..full.len() * 9 / 10]).unwrap();
    assert!(cut.damaged, "a cut file opens as a copy");
    assert_eq!(text(&cut), text(&whole), "the text is before the cut, so all of it shows");

    let big = fixture("complex/complex.doc");
    let doc = read_doc(&big).unwrap();
    let all = text(&doc);
    // With the tables in cells.
    let deep = format!("{:?}", doc.paras);
    for pct in [70, 50, 30] {
        let d = read_doc(&big[..big.len() * pct / 100]).unwrap();
        assert!(d.damaged);
        let t = text(&d);
        assert!(t.contains("COMPLEX-DOCX-TITLE"), "{pct}%: the start of the text shows");
        assert!(t.len() < all.len(), "{pct}%: the text after the cut is gone");
        let lines: Vec<&str> = t.lines().collect();
        for line in &lines[..lines.len() - 1] {
            assert!(line.split(['\t', '|']).all(|w| all.contains(w) || deep.contains(w)), "{pct}%: only text that was in the file: {line}");
        }
    }
    // When the cut is before the text, say that the file is damaged (it said "Not a Word document").
    assert_eq!(read_doc(&full[..full.len() / 3]).unwrap_err(), DOC_DAMAGED);
}

/// A Compound File with one stream, WordDocument, of at least 4 KB (so it is in the main FAT).
fn cfb_with(word: &[u8]) -> Vec<u8> {
    let mut wd = word.to_vec();
    wd.resize(wd.len().max(4096).div_ceil(512) * 512, 0);
    let n = wd.len() / 512;
    let mut h = vec![0u8; 512];
    h[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let put16 = |b: &mut Vec<u8>, o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put16(&mut h, 0x18, 0x3E);
    put16(&mut h, 0x1A, 3);
    put16(&mut h, 0x1C, 0xFFFE);
    put16(&mut h, 0x1E, 9);
    put16(&mut h, 0x20, 6);
    put32(&mut h, 0x2C, 1);
    put32(&mut h, 0x30, 1);
    put32(&mut h, 0x38, 4096);
    put32(&mut h, 0x3C, -2);
    put32(&mut h, 0x44, -2);
    for i in 0..109 {
        put32(&mut h, 0x4C + i * 4, if i == 0 { 0 } else { -1 });
    }
    // Sector 0: the FAT. Sector 1: the directory. Sectors 2..: the Word stream.
    let mut fat = vec![0u8; 512];
    let mut entries = vec![-3, -2];
    for s in 0..n {
        entries.push(if s + 1 < n { s as i32 + 3 } else { -2 });
    }
    entries.resize(128, -1);
    for (i, v) in entries.iter().enumerate() {
        put32(&mut fat, i * 4, *v);
    }
    let mut dir = vec![0u8; 512];
    let entry = |dir: &mut Vec<u8>, at: usize, name: &str, kind: u8, child: i32, start: i32, size: i32| {
        let u: Vec<u8> = name.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
        dir[at..at + u.len()].copy_from_slice(&u);
        dir[at + 0x40..at + 0x42].copy_from_slice(&(u.len() as u16).to_le_bytes());
        dir[at + 0x42] = kind;
        dir[at + 0x44..at + 0x48].copy_from_slice(&(-1i32).to_le_bytes());
        dir[at + 0x48..at + 0x4C].copy_from_slice(&(-1i32).to_le_bytes());
        dir[at + 0x4C..at + 0x50].copy_from_slice(&child.to_le_bytes());
        dir[at + 0x74..at + 0x78].copy_from_slice(&start.to_le_bytes());
        dir[at + 0x78..at + 0x7C].copy_from_slice(&size.to_le_bytes());
    };
    entry(&mut dir, 0, "Root Entry", 5, 1, -2, 0);
    entry(&mut dir, 128, "WordDocument", 2, -1, 2, wd.len() as i32);
    [h, fat, dir, wd].concat()
}

/// A Word 6 / Word 95 text stream: the header, the text at 0x300, a font table, and one page of character formats.
/// `runs` are (bytes, bold, font).
fn word6(lid: u16, fonts: &[(&str, u8)], runs: &[(&[u8], bool, u16)]) -> Vec<u8> {
    let mut w = vec![0u8; 0x300];
    let text: Vec<u8> = runs.iter().flat_map(|r| r.0.iter().copied()).collect();
    let put16 = |b: &mut Vec<u8>, o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put16(&mut w, 0, 0xA5DC);
    put16(&mut w, 2, 104);
    put16(&mut w, 6, lid);
    put32(&mut w, 0x18, 0x300);
    put32(&mut w, 0x1C, 0x300 + text.len() as i32);
    put32(&mut w, 0x34, text.len() as i32);
    w.extend_from_slice(&text);
    // Font table: a 2-byte total, then for each font cbFfnM1, flags, weight (2), charset, alt, name, NUL.
    let mut ft = vec![0u8, 0];
    for (name, chs) in fonts {
        let mut f = vec![0u8, 0, 0x90, 0x01, *chs, 0];
        f.extend_from_slice(name.as_bytes());
        f.push(0);
        f[0] = (f.len() - 1) as u8;
        ft.extend(f);
    }
    let total = ft.len() as u16;
    ft[..2].copy_from_slice(&total.to_le_bytes());
    let fc_ft = w.len();
    w.extend_from_slice(&ft);
    put32(&mut w, 0xD0, fc_ft as i32);
    put32(&mut w, 0xD4, ft.len() as i32);
    // One CHPX page: run limits (byte offsets), then one offset byte for each run, then the CHPX at the end.
    w.resize(w.len().div_ceil(512) * 512, 0);
    let page = w.len();
    w.resize(page + 512, 0);
    let mut fc = 0x300i32;
    let crun = runs.len();
    for (j, r) in runs.iter().enumerate() {
        put32(&mut w, page + 4 * j, fc);
        fc += r.0.len() as i32;
    }
    put32(&mut w, page + 4 * crun, fc);
    let mut at = 510usize;
    for (j, r) in runs.iter().enumerate() {
        // sprmCFBold (85) and sprmCFtc (93, two bytes).
        let grpprl = [85u8, r.1 as u8, 93, (r.2 & 0xFF) as u8, (r.2 >> 8) as u8];
        at -= grpprl.len() + 1;
        at &= !1;
        w[page + at] = grpprl.len() as u8;
        w[page + at + 1..page + at + 1 + grpprl.len()].copy_from_slice(&grpprl);
        w[page + 4 * (crun + 1) + j] = (at / 2) as u8;
    }
    w[page + 511] = crun as u8;
    // The bin table: the first and last text offset, and the page number (2 bytes).
    let bin = w.len();
    w.extend_from_slice(&0x300i32.to_le_bytes());
    w.extend_from_slice(&fc.to_le_bytes());
    w.extend_from_slice(&((page / 512) as u16).to_le_bytes());
    put32(&mut w, 0xB8, bin as i32);
    put32(&mut w, 0xBC, 10);
    w
}

/// Gives the paragraphs of such a stream their settings: the length of each one with its end mark, and the settings.
fn word6_paragraphs(w: &mut Vec<u8>, ps: &[(usize, Vec<u8>)]) {
    w.resize(w.len().div_ceil(512) * 512, 0);
    let page = w.len();
    w.resize(page + 512, 0);
    let mut fc = 0x300usize;
    let mut at = 511usize;
    for (j, (n, set)) in ps.iter().enumerate() {
        w[page + 4 * j..page + 4 * j + 4].copy_from_slice(&(fc as i32).to_le_bytes());
        fc += n;
        // Its length in words, the number of the style, the settings.
        let words = (set.len() + 3) / 2;
        at = (at - 1 - words * 2) & !1;
        w[page + at] = words as u8;
        w[page + at + 3..page + at + 3 + set.len()].copy_from_slice(set);
        w[page + 4 * (ps.len() + 1) + 7 * j] = (at / 2) as u8;
    }
    w[page + 4 * ps.len()..page + 4 * ps.len() + 4].copy_from_slice(&(fc as i32).to_le_bytes());
    w[page + 511] = ps.len() as u8;
    let bin = w.len() as i32;
    w.extend_from_slice(&0x300i32.to_le_bytes());
    w.extend_from_slice(&(fc as i32).to_le_bytes());
    w.extend_from_slice(&((page / 512) as u16).to_le_bytes());
    w[0xC0..0xC4].copy_from_slice(&bin.to_le_bytes());
    w[0xC4..0xC8].copy_from_slice(&10i32.to_le_bytes());
}

/// Files of Word 1 and 2 are one plain stream; their words show.
#[test]
fn a_word_2_file_shows_its_words() {
    use documents_core::legacy::read_doc;
    let words = b"Date \x13 DATE \x1412 May\x15\r\nA\x07B\x07\x07\r\nCaf\xE9\r\n";
    let mut b = vec![0u8; 0x180];
    b[0..2].copy_from_slice(&0xA5DBu16.to_le_bytes());
    b[2..4].copy_from_slice(&45u16.to_le_bytes());
    b[6..8].copy_from_slice(&0x409u16.to_le_bytes());
    b[0x18..0x1C].copy_from_slice(&0x180i32.to_le_bytes());
    b[0x34..0x38].copy_from_slice(&(words.len() as i32 - 2).to_le_bytes());
    b.extend_from_slice(words);
    let d = read_doc(&b).unwrap();
    assert_eq!(text(&d), "Date 12 May\nA\tB\nCafé");
    assert!(!d.damaged);
    let d = read_doc(&b[..0x180 + 12]).unwrap();
    assert!(d.damaged);
    b[0x0B] |= 1;
    assert!(read_doc(&b).unwrap_err().contains("password"));
}

#[test]
fn a_word_6_file_has_its_places_lists_and_tables() {
    use documents_core::legacy::read_doc;
    let mut w = word6(0x409, &[("Arial", 0)], &[(b"Middle\rOne\rTwo\rA\x07B\x07\x07End\r", false, 0)]);
    // A list: a number, a point after it, from 4.
    let mut list = vec![13u8, 10, 12, 52];
    let mut look = vec![0u8; 52];
    (look[2], look[10], look[20]) = (1, 4, b'.');
    list.extend(look);
    // The end of a row: two cells of an inch and two inches.
    let mut row = vec![24u8, 1, 25, 1, 190];
    let cells: Vec<u8> = [vec![2u8], [0i16, 1440, 4320].iter().flat_map(|v| v.to_le_bytes()).collect(), vec![0; 20]].concat();
    row.extend((cells.len() as u16 + 1).to_le_bytes());
    row.extend(cells);
    // In the middle, a half inch from the left, with a line under it.
    let first = vec![5u8, 1, 17, 0xD0, 0x02, 40, 0x09, 0x00];
    word6_paragraphs(&mut w, &[(7, first), (4, list.clone()), (4, list), (2, vec![24, 1]), (2, vec![24, 1]), (1, row), (4, vec![])]);
    let d = read_doc(&cfb_with(&w)).unwrap();
    assert_eq!((d.paras[0].text().as_str(), d.paras[0].align), ("Middle", 1));
    let g = d.paras[0].geo.as_deref().unwrap();
    assert_eq!(g.left, Some(36.0));
    assert!(g.rules[2].is_some_and(|r| r.width > 0.0), "{:?}", g.rules);
    let labels = documents_core::doc::geo::labels(&d.paras, &|_| "*".into());
    assert_eq!((d.paras[1].text().as_str(), &*labels[1], &*labels[2]), ("One", "4.", "5."));
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(t.rows, [["A", "B"]]);
    assert_eq!(d.paras.last().unwrap().text(), "End");
}

/// word.md 1.14: Word 6 and Word 95 .doc files said "Unsupported Word version".
#[test]
fn word_6_and_word_95_files_are_read() {
    use documents_core::legacy::read_doc;
    // English text, a bold run and a plain run.
    let d = read_doc(&cfb_with(&word6(0x409, &[("Times New Roman", 0)], &[(b"Plain ", false, 0), (b"bold\rNext", true, 0)]))).unwrap();
    assert_eq!(text(&d), "Plain bold\nNext");
    assert!(d.paras[0].runs.iter().any(|r| r.text == "bold" && r.b), "{:?}", d.paras[0].runs);
    assert!(d.paras[0].runs.iter().any(|r| r.text == "Plain " && !r.b));
    // Russian: the code page comes from the run's font (charset 204), or from the language (lid 0x0419).
    let ru = "Привет".chars().map(|c| 0xC0 + (c as u32 - 0x410) as u8).collect::<Vec<u8>>();
    let d = read_doc(&cfb_with(&word6(0x409, &[("Arial", 0), ("Arial Cyr", 204)], &[(b"Hi ", false, 0), (&ru, false, 1)]))).unwrap();
    assert_eq!(text(&d), "Hi Привет");
    let d = read_doc(&cfb_with(&word6(0x419, &[("Arial", 0)], &[(&ru, false, 0)]))).unwrap();
    assert_eq!(text(&d), "Привет");
    // Japanese (Shift-JIS, charset 128): two bytes for each character.
    let ja = [0x93u8, 0xFA, 0x96, 0x7B];
    let d = read_doc(&cfb_with(&word6(0x409, &[("MS Mincho", 128)], &[(&ja, false, 0)]))).unwrap();
    assert_eq!(text(&d), "日本");
    // A Word 6 file with a password says so, and one cut short shows its text and opens as a copy.
    let mut pw = cfb_with(&word6(0x409, &[("Arial", 0)], &[(b"secret", false, 0)]));
    pw[1536 + 0x0B] |= 0x01;
    assert!(read_doc(&pw).unwrap_err().contains("password"));
    let whole = cfb_with(&word6(0x409, &[("Arial", 0)], &[(b"Kept text", false, 0)]));
    let mut cut = whole[..1536 + 0x300 + 9].to_vec();
    cut[512 + 128 + 0x78..512 + 128 + 0x7C].copy_from_slice(&(4096i32).to_le_bytes());
    let d = read_doc(&cut).unwrap();
    assert!(d.damaged);
    assert_eq!(text(&d), "Kept text");
}
