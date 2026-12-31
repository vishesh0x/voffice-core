//! The remaining office logic (templates, the HTML writer, look resolution, PDF conversion, mail merge,
//! plain text, format dispatch, flat OpenDocument, formula-value decoding): thin wrappers over
//! `documents_core::office_more`. The Kotlin classes keep their exact API and delegate here.

use crate::doc::{doc_in, doc_out, DocData, DocPage};
use crate::{ArchiveEntryRec, CoreError};
use documents_core::doc::PageSetup;
use documents_core::office_more as om;

// ------------------------------------------------------------------ Templates

#[uniffi::export]
pub fn template_doc(id: String) -> DocData {
    doc_out(om::template_doc(&id))
}

/// A document template with the dates of the given day (today).
#[uniffi::export]
pub fn template_doc_on(id: String, year: i32, month: u32, day: u32) -> DocData {
    doc_out(om::template_doc_on(&id, om::Day { year, month, day }))
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct CellTextRec {
    pub row: i32,
    pub col: i32,
    pub value: String,
}

impl From<om::CellText> for CellTextRec {
    fn from(c: om::CellText) -> Self {
        CellTextRec { row: c.row, col: c.col, value: c.value }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct TemplateFmtRec {
    pub row: i32,
    pub col: i32,
    pub bold: bool,
    pub fill: i32,
    pub num: i32,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct TemplateChartRec {
    pub chart_type: i32,
    pub r1: i32,
    pub c1: i32,
    pub r2: i32,
    pub c2: i32,
    pub header: bool,
    pub title: String,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct SheetTemplateRec {
    pub name: String,
    pub cells: Vec<CellTextRec>,
    pub fmts: Vec<TemplateFmtRec>,
    pub charts: Vec<TemplateChartRec>,
}

#[uniffi::export]
pub fn template_sheet(id: String) -> SheetTemplateRec {
    sheet_template_out(om::template_sheet(&id))
}

/// A sheet template with sample dates near the given day (today).
#[uniffi::export]
pub fn template_sheet_on(id: String, year: i32, month: u32, day: u32) -> SheetTemplateRec {
    sheet_template_out(om::template_sheet_on(&id, om::Day { year, month, day }))
}

fn sheet_template_out(s: om::SheetTemplate) -> SheetTemplateRec {
    SheetTemplateRec {
        name: s.name,
        cells: s.cells.into_iter().map(CellTextRec::from).collect(),
        fmts: s.fmts.into_iter().map(|f| TemplateFmtRec { row: f.row, col: f.col, bold: f.bold, fill: f.fill, num: f.num }).collect(),
        charts: s.charts.into_iter().map(|c| TemplateChartRec {
            chart_type: c.chart_type, r1: c.r1, c1: c.c1, r2: c.r2, c2: c.c2, header: c.header, title: c.title,
        }).collect(),
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct OutlineSlideRec {
    pub title: String,
    pub body: String,
    pub notes: String,
}

impl From<om::OutlineSlide> for OutlineSlideRec {
    fn from(s: om::OutlineSlide) -> Self {
        OutlineSlideRec { title: s.title, body: s.body, notes: s.notes }
    }
}

impl From<OutlineSlideRec> for om::OutlineSlide {
    fn from(s: OutlineSlideRec) -> Self {
        om::OutlineSlide { title: s.title, body: s.body, notes: s.notes }
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct DeckTemplateRec {
    pub slides: Vec<OutlineSlideRec>,
    pub theme: i32,
}

#[uniffi::export]
pub fn template_deck(id: String) -> DeckTemplateRec {
    let (slides, theme) = om::template_deck(&id);
    DeckTemplateRec { slides: slides.into_iter().map(OutlineSlideRec::from).collect(), theme }
}

// ------------------------------------------------------------------ Html + DocLook

/// The document as one self-contained web page (`Html.write`, byte-identical to the Kotlin writer).
#[uniffi::export]
pub fn html_write(doc: DocData, title: String) -> String {
    om::html_write(&doc_in(doc).without_hidden(), &title)
}

#[uniffi::export]
pub fn doc_font_family(name: Option<String>) -> i32 {
    om::font_family(name.as_deref())
}

#[uniffi::export]
pub fn doc_font_is_light(name: Option<String>) -> bool {
    om::font_is_light(name.as_deref())
}

fn page_in(p: DocPage) -> PageSetup {
    PageSetup { w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap, line_numbers: p.line_numbers, color: p.color, ..Default::default() }
}

fn page_out(p: PageSetup) -> DocPage {
    DocPage { w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap, line_numbers: p.line_numbers, color: p.color }
}

#[uniffi::export]
pub fn page_setup_sane(page: DocPage) -> DocPage {
    page_out(om::page_sane(&page_in(page)))
}

// ------------------------------------------------------------------ PdfConvert

#[uniffi::export]
pub fn pdf_to_doc(pages: Vec<String>) -> DocData {
    doc_out(om::pdf_to_doc(&pages))
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct PdfSheetRec {
    pub name: String,
    pub cells: Vec<CellTextRec>,
}

#[uniffi::export]
pub fn pdf_to_workbook(pages: Vec<Vec<Vec<String>>>) -> Vec<PdfSheetRec> {
    om::pdf_to_workbook(&pages).into_iter()
        .map(|s| PdfSheetRec { name: s.name, cells: s.cells.into_iter().map(CellTextRec::from).collect() })
        .collect()
}

#[uniffi::export]
pub fn pdf_to_deck_outline(pages: Vec<String>) -> Vec<OutlineSlideRec> {
    om::pdf_to_deck_outline(&pages).into_iter().map(OutlineSlideRec::from).collect()
}

#[uniffi::export]
pub fn pdf_heading_level(text: String, first_on_page: bool, more_below: bool) -> i32 {
    om::pdf_heading_level(&text, first_on_page, more_below)
}

#[uniffi::export]
pub fn pdf_clean_cell(value: String) -> String {
    om::pdf_clean_cell(&value)
}

/// The edit script as `Change` ordinals (0 same, 1 added, 2 removed).
#[uniffi::export]
pub fn pdf_myers(a: Vec<String>, b: Vec<String>, max_d: i32) -> Vec<i32> {
    om::pdf_myers(&a, &b, max_d)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct DiffLineRec {
    pub change: i32,
    pub text: String,
    pub page_a: i32,
    pub page_b: i32,
}

#[uniffi::export]
pub fn pdf_compare(a: Vec<String>, b: Vec<String>) -> Vec<DiffLineRec> {
    om::pdf_compare(&a, &b).into_iter()
        .map(|d| DiffLineRec { change: d.change, text: d.text, page_a: d.page_a, page_b: d.page_b })
        .collect()
}

#[uniffi::export]
pub fn pdf_report(diff: Vec<DiffLineRec>, name_a: String, name_b: String) -> String {
    let diff: Vec<om::DiffLine> = diff.into_iter()
        .map(|d| om::DiffLine { change: d.change, text: d.text, page_a: d.page_a, page_b: d.page_b })
        .collect();
    om::pdf_report(&diff, &name_a, &name_b)
}

// ------------------------------------------------------------------ MailMerge

#[uniffi::export]
pub fn merge_mark(name: String) -> String {
    om::merge_mark(&name)
}

#[uniffi::export]
pub fn merge_doc_field_names(doc: DocData) -> Vec<String> {
    om::merge_doc_field_names(&doc_in(doc))
}

/// One filled copy of the document per record; [keys] and [values] hold one list per record, aligned.
#[uniffi::export]
pub fn merge_doc(doc: DocData, keys: Vec<Vec<String>>, values: Vec<Vec<String>>) -> DocData {
    let records: Vec<Vec<(String, String)>> = keys.into_iter().zip(values)
        .map(|(ks, vs)| ks.into_iter().zip(vs).collect())
        .collect();
    doc_out(om::merge_doc(&doc_in(doc), &records))
}

// ------------------------------------------------------------------ PlainText

#[uniffi::export]
pub fn plain_text_doc(doc: DocData) -> String {
    om::plain_text_doc(&doc_in(doc))
}

#[uniffi::export]
pub fn plain_text_sheets(names: Vec<String>, grids: Vec<Vec<Vec<String>>>) -> String {
    om::plain_text_sheets(&names, &grids)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct PlainShapeRec {
    pub lines: Vec<String>,
    pub table: Option<Vec<Vec<String>>>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct PlainSlideRec {
    pub shapes: Vec<PlainShapeRec>,
    pub notes: String,
}

#[uniffi::export]
pub fn plain_text_deck(slides: Vec<PlainSlideRec>) -> String {
    let slides: Vec<om::PlainSlide> = slides.into_iter().map(|s| om::PlainSlide {
        shapes: s.shapes.into_iter().map(|sh| om::PlainShape { lines: sh.lines, table: sh.table }).collect(),
        notes: s.notes,
    }).collect();
    om::plain_text_deck(&slides)
}

#[uniffi::export]
pub fn plain_text_outline(slides: Vec<OutlineSlideRec>) -> String {
    let slides: Vec<om::OutlineSlide> = slides.into_iter().map(om::OutlineSlide::from).collect();
    om::plain_text_outline(&slides)
}

#[uniffi::export]
pub fn plain_text_kind(format: String) -> i32 {
    om::plain_text_kind(&format)
}

// ------------------------------------------------------------------ Formats decisions

#[uniffi::export]
pub fn format_probes(head: Vec<u8>) -> i32 {
    om::format_probes(&head)
}

#[uniffi::export]
pub fn zip_package_kind(names: Vec<String>, contents: Vec<String>) -> Option<String> {
    om::zip_package_kind(&names, &contents).map(|s| s.to_string())
}

#[uniffi::export]
pub fn ole_package_kind(names: Vec<String>) -> Option<String> {
    om::ole_package_kind(&names).map(|s| s.to_string())
}

#[uniffi::export]
pub fn read_doc_kind(format: String) -> i32 {
    om::read_doc_kind(&format)
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct WriteDocPlanRec {
    pub action: i32,
    pub accept: bool,
    pub title: String,
    pub epub_title: String,
}

#[uniffi::export]
pub fn write_doc_plan(name: String) -> WriteDocPlanRec {
    let p = om::write_doc_plan(&name);
    WriteDocPlanRec { action: p.action, accept: p.accept, title: p.title, epub_title: p.epub_title }
}

#[uniffi::export]
pub fn read_sheet_kind(format: String) -> i32 {
    om::read_sheet_kind(&format)
}

#[uniffi::export]
pub fn write_sheet_kind(name: String) -> i32 {
    om::write_sheet_kind(&name)
}

// ------------------------------------------------------------------ Xml: flat OpenDocument

#[uniffi::export]
pub fn package_head_is_flat(head: Vec<u8>) -> bool {
    om::package_head_is_flat(&head)
}

#[uniffi::export]
pub fn flat_odf_mime(kind: String) -> String {
    om::flat_odf_mime(&kind)
}

#[uniffi::export]
pub fn flat_odf_package(bytes: Vec<u8>) -> Result<Vec<ArchiveEntryRec>, CoreError> {
    om::flat_odf_package(&bytes)
        .map(|entries| entries.into_iter().map(|(name, bytes)| ArchiveEntryRec { name, bytes }).collect())
        .map_err(CoreError::new)
}

// ------------------------------------------------------------------ SheetCalc value decoder

#[derive(uniffi::Record, Clone, Debug)]
pub struct FormulaValueRec {
    pub row: i32,
    pub col: i32,
    pub kind: i32,
    pub num: f64,
    pub text: String,
    pub flag: bool,
}

#[uniffi::export]
pub fn decode_formula_values(bytes: Vec<u8>) -> Result<Vec<FormulaValueRec>, CoreError> {
    om::decode_formula_values(&bytes)
        .map(|values| values.into_iter().map(|v| FormulaValueRec {
            row: v.row, col: v.col, kind: v.kind, num: v.num, text: v.text, flag: v.flag,
        }).collect())
        .map_err(CoreError::new)
}

// ------------------------------------------------------------------ When to ask for a rating

/// The state after the person opened a file. `state` is the text that the app keeps ("" at first), `day` the local date as a
/// count of days.
#[uniffi::export]
pub fn review_ask_opened(state: String, day: i64) -> String {
    let mut a = documents_core::review_ask::ReviewAsk::parse(&state);
    a.opened(day);
    a.text()
}

/// Whether the card that asks for a rating shows on this day.
#[uniffi::export]
pub fn review_ask_due(state: String, day: i64) -> bool {
    documents_core::review_ask::ReviewAsk::parse(&state).due(day)
}

/// The state after the card came on the screen.
#[uniffi::export]
pub fn review_ask_shown(state: String, day: i64) -> String {
    let mut a = documents_core::review_ask::ReviewAsk::parse(&state);
    a.shown(day);
    a.text()
}

/// The state after an answer: 0 rate, 1 not now, 2 don't show again.
#[uniffi::export]
pub fn review_ask_answered(state: String, answer: i32) -> String {
    use documents_core::review_ask::{Answer, ReviewAsk};
    let mut a = ReviewAsk::parse(&state);
    a.answer(match answer {
        0 => Answer::Rate,
        1 => Answer::NotNow,
        _ => Answer::Never,
    });
    a.text()
}
