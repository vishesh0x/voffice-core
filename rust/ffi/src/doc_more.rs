//! Document helpers the app's screens call: endnote marks, the header and footer of a page, comment threads.

use documents_core::doc as d;

/// The mark of endnote `n` (1-based) in the text: superscript Roman numerals (ⁱ, ⁱⁱ, ⁱⁱⁱ...).
#[uniffi::export]
pub fn endnote_sup(n: i32) -> String {
    d::endnotes::sup(n.max(1) as usize)
}

/// The number of an endnote mark, or 0 when it is not one.
#[uniffi::export]
pub fn endnote_number(mark: String) -> i32 {
    d::endnotes::number(&mark) as i32
}

/// The text with the mark of endnote `k` (of `count`) taken out and the marks of later endnotes moved down by one.
#[uniffi::export]
pub fn endnote_remove_mark(text: String, count: i32, k: i32) -> String {
    if count <= 0 || k <= 0 {
        return text;
    }
    d::endnotes::remove_mark(&text, count as usize, k as usize)
}

/// Which header and footer page `page` (1-based) shows: 0 the default (odd pages'), 1 the first page's, 2 the even pages'.
#[uniffi::export]
pub fn hf_kind_on_page(page: i32, first_page: bool, even_odd: bool) -> i32 {
    d::hf::kind_on_page(page.max(1) as u32, first_page, even_odd)
}

/// A row of the comments list: the comment (index into the document's comments) and its depth (0 a thread's first comment,
/// 1 a reply).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CommentRow {
    pub index: u32,
    pub depth: u32,
}

/// The order of the comments list: each thread's first comment by its paragraph, its replies under it. `paras` and `parents`
/// are each comment's paragraph and the comment it answers (an index into the same lists).
#[uniffi::export]
pub fn comment_thread_order(paras: Vec<Option<u32>>, parents: Vec<Option<u32>>) -> Vec<CommentRow> {
    let paras: Vec<Option<usize>> = paras.into_iter().map(|p| p.map(|i| i as usize)).collect();
    let parents: Vec<Option<usize>> = parents.into_iter().map(|p| p.map(|i| i as usize)).collect();
    d::threads::order(&paras, &parents).into_iter().map(|(index, depth)| CommentRow { index: index as u32, depth }).collect()
}

/// The comments left when comment `k` is deleted with its replies: their indexes, in order.
#[uniffi::export]
pub fn comment_delete(parents: Vec<Option<u32>>, k: u32) -> Vec<u32> {
    let parents: Vec<Option<usize>> = parents.into_iter().map(|p| p.map(|i| i as usize)).collect();
    d::threads::delete(&parents, k as usize).into_iter().map(|i| i as u32).collect()
}

/// A .txt or .md file (any encoding the core detects) as a whole document with the default looks: the mapping that
/// Android's DocxPart2.readText does over `read_text_doc`, for apps that keep the document as `DocData` (macOS).
#[uniffi::export]
pub fn text_file_to_doc(bytes: Vec<u8>, markdown: bool) -> crate::DocData {
    crate::doc::doc_out(documents_core::text_doc::text_file_to_doc(&bytes, markdown))
}

/// The document as the bytes of a .md (`markdown`) or .txt file in text form `form` (see `text_form`; 0 for a new file).
/// Tracked changes are accepted.
#[uniffi::export]
pub fn doc_to_text_file(mut doc: crate::DocData, markdown: bool, form: i32) -> Vec<u8> {
    doc.paras.iter_mut().for_each(|p| crate::doc_asian::in_brackets(&mut p.runs));
    documents_core::text_doc::doc_to_text_file(&crate::doc::doc_in(doc).without_hidden(), markdown, form)
}
