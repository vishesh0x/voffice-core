//! Document helpers the app's screens call: endnote marks.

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
