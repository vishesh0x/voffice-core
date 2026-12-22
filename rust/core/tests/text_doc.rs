//! A text or Markdown file read as a whole document and written back.

use documents_core::doc::PStyle;
use documents_core::text_doc::{doc_to_text_file, text_file_to_doc, text_file_form};

#[test]
fn markdown_reads_as_styled_paragraphs_and_writes_back() {
    let md = "# Title here\n\nSome **bold** text.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    let doc = text_file_to_doc(md.as_bytes(), true);
    assert_eq!(doc.paras[0].style, PStyle::H1);
    assert!(doc.paras.iter().any(|p| p.style == PStyle::Bullet));
    assert!(doc.paras.iter().any(|p| p.table.is_some()));
    assert!(doc.paras.iter().any(|p| p.runs.iter().any(|r| r.b && r.text == "bold")));
    let out = String::from_utf8(doc_to_text_file(&doc, true, 0)).unwrap();
    assert!(out.contains("# Title here"));
    assert!(out.contains("**bold**"));
    assert!(out.contains("- one"));
    assert!(out.contains("| 1"));
}

#[test]
fn plain_text_keeps_its_encoding_and_line_ends() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(b"first line\r\nsecond line\r\n");
    let form = text_file_form(&bytes);
    let doc = text_file_to_doc(&bytes, false);
    assert_eq!(doc.paras[0].text(), "first line");
    let out = doc_to_text_file(&doc, false, form);
    assert_eq!(&out[..3], &[0xEF, 0xBB, 0xBF]);
    assert!(String::from_utf8_lossy(&out).contains("first line\r\nsecond line"));
}

#[test]
fn empty_files_give_one_empty_paragraph() {
    let doc = text_file_to_doc(&[], false);
    assert_eq!(doc.paras.len(), 1);
    let _ = doc_to_text_file(&doc, true, 0);
}
