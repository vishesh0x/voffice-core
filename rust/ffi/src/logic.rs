//! Small pure-logic modules (batch gate, book split, business card, scan names, reflow, page chars,
//! OCR script, scan quality): thin wrappers over `documents_core::logic`. The Kotlin classes in
//! shared/.../core keep their exact API and delegate here.

use documents_core::logic;
use documents_core::pdf::OcrLine;

use crate::OcrLineRec;

fn lines(v: &[OcrLineRec]) -> Vec<OcrLine> {
    v.iter().map(|l| OcrLine { text: l.text.clone(), l: l.l, t: l.t, r: l.r, b: l.b }).collect()
}

#[uniffi::export]
pub fn batch_difference(a: Vec<f32>, b: Vec<f32>) -> f32 {
    logic::batch_difference(&a, &b)
}

#[uniffi::export]
pub fn batch_look(y: Vec<u8>, width: i32, height: i32, row_stride: i32) -> Vec<f32> {
    logic::batch_look(&y, width, height, row_stride)
}

/// True when Auto may count towards the next shot. Quads are flat corner lists (x0,y0,...).
#[uniffi::export]
pub fn batch_gate_frame(shot_quad: Vec<f32>, shot_look: Vec<f32>, quad: Vec<f32>, look: Vec<f32>) -> bool {
    logic::batch_gate_frame(&shot_quad, &shot_look, &quad, &look)
}

#[uniffi::export]
pub fn book_gutter(columns: Vec<f32>) -> f32 {
    logic::book_gutter(&columns)
}

/// 16 numbers: left quad then right quad, each TL,TR,BR,BL flat.
#[uniffi::export]
pub fn book_halves(corners: Vec<f32>, t: f32) -> Vec<f32> {
    logic::book_halves(&corners, t)
}

#[uniffi::export]
pub fn scan_name_clean(s: String) -> String {
    logic::scan_name_clean(&s)
}

#[uniffi::export]
pub fn scan_name_suggest(lines_: Vec<OcrLineRec>) -> Option<String> {
    logic::scan_name_suggest(&lines(&lines_))
}

/// Contact details read from a scanned business card.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct CardContactRec {
    pub name: Option<String>,
    pub company: Option<String>,
    pub title: Option<String>,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    pub website: Option<String>,
}

#[uniffi::export]
pub fn business_card_parse(lines_: Vec<OcrLineRec>) -> CardContactRec {
    let c = logic::business_card_parse(&lines(&lines_));
    CardContactRec { name: c.name, company: c.company, title: c.title, phones: c.phones, emails: c.emails, website: c.website }
}

#[uniffi::export]
pub fn reflow_paragraphs(page_text: String) -> Vec<String> {
    logic::reflow_paragraphs(&page_text)
}

/// Index of the character nearest to (x, y); -1 when the page has no text. `flat` is four numbers per code point.
#[uniffi::export]
pub fn page_chars_nearest(cps: Vec<i32>, flat: Vec<f32>, x: f32, y: f32) -> i32 {
    logic::page_chars_nearest(&cps, &flat, x, y)
}

/// [start, end] inclusive of the word around `i`; empty when `i` is out of range.
#[uniffi::export]
pub fn page_chars_word_at(cps: Vec<i32>, flat: Vec<f32>, i: i32) -> Vec<i32> {
    logic::page_chars_word_at(&cps, &flat, i)
}

/// One box per line of [from, to], flat (l,t,r,b)*.
#[uniffi::export]
pub fn page_chars_line_boxes(cps: Vec<i32>, flat: Vec<f32>, from: i32, to: i32) -> Vec<f32> {
    logic::page_chars_line_boxes(&cps, &flat, from, to)
}

/// LATIN / DEVANAGARI / CHINESE / JAPANESE / KOREAN for a device language tag.
#[uniffi::export]
pub fn ocr_script_for_language(lang: String) -> String {
    logic::ocr_script_for_language(&lang)
}

/// ScanQuality index with fallback to HIGH (1) when out of range.
#[uniffi::export]
pub fn scan_quality_index(i: i32) -> i32 {
    logic::scan_quality_index(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrappers_round_trip() {
        assert_eq!(ocr_script_for_language("hi".into()), "DEVANAGARI");
        assert_eq!(scan_quality_index(9), 1);
        assert_eq!(reflow_paragraphs("one\ntwo.".into()), vec!["one two."]);
        assert_eq!(scan_name_clean("Report: Q3 / final?".into()), "Report Q3 final");
        let card = business_card_parse(vec![OcrLineRec { text: "Asha Verma".into(), l: 0, t: 0, r: 300, b: 40 }]);
        assert_eq!(card.name.as_deref(), Some("Asha Verma"));
    }
}
