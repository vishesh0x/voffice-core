//! A plain-text or Markdown file as a whole document and back, for apps that model a document as the core's `Doc`
//! (the macOS app). Android builds its own model from `read_text_doc`'s records (DocxPart2.kt); this is the same
//! mapping in the core: style, runs, list level, cut lines, list start and Markdown tables.

use crate::core_more::{doc_to_markdown, doc_to_plain, read_text_doc, TextPara};
use crate::doc::{Doc, Looks, PStyle, Para, Table};
use crate::office_logic::{decode_text, encode_text, text_form};

/// The text of a .txt or .md file (any encoding the core detects) as a document with the default looks.
pub fn text_file_to_doc(bytes: &[u8], markdown: bool) -> Doc {
    let text = decode_text(bytes);
    let (paras, footnotes) = read_text_doc(&text, markdown);
    let paras: Vec<Para> = paras.into_iter().map(para_of).collect();
    let mut doc = Doc::new(paras, Looks::default_looks());
    doc.footnotes = footnotes;
    doc
}

fn para_of(p: TextPara) -> Para {
    let style = PStyle::ALL.get(p.style.max(0) as usize).copied().unwrap_or(PStyle::Body);
    let mut para = Para::new(style, p.runs);
    para.level = p.level;
    para.joined = p.joined;
    para.start = p.start;
    if !p.table.is_empty() {
        para.table = Some(Table::new(p.table, true, None));
    }
    para
}

/// The document as the bytes of a .md (`markdown`) or .txt file, in the text form `form` (encoding, byte-order mark and
/// line ends, as `text_form` gives it for the opened file; 0 for a new file: UTF-8 with LF). Tracked changes are accepted.
pub fn doc_to_text_file(doc: &Doc, markdown: bool, form: i32) -> Vec<u8> {
    let doc = doc.accepted();
    let paras: Vec<TextPara> = doc
        .paras
        .iter()
        .map(|p| TextPara {
            style: p.style.index() as i32,
            runs: p.runs.clone(),
            level: p.level,
            // The part of a paragraph after a page break has a line of its own.
            joined: p.joined && !p.page_break,
            has_image: p.image.is_some(),
            table: p.table.as_ref().map(|t| t.rows.clone()).unwrap_or_default(),
            text_box: p.text_box.as_ref().map(|t| t.text.clone()),
            start: p.start,
            table_align: Vec::new(),
        })
        .collect();
    let text = if markdown { doc_to_markdown(&paras, &doc.footnotes) } else { doc_to_plain(&paras, &doc.footnotes) };
    encode_text(&text, form)
}

/// The text form (encoding, byte-order mark, line ends) of a text file, to write it back the same way.
pub fn text_file_form(bytes: &[u8]) -> i32 {
    text_form(bytes)
}
