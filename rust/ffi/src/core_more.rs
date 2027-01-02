//! FFI for `documents_core::core_more`: the shared-core logic ported from Kotlin
//! (PlatformLogic, Docx/DocxPart2 text and Markdown, Xlsx sheet ops, Pptx model ops).
//! Thin wrappers only; the Kotlin API is unchanged and delegates here.

use crate::doc::DocRun;
use documents_core::core_more as cm;
use documents_core::doc::Run;

fn run_of(r: &DocRun) -> Run {
    Run {
        text: r.text.clone(),
        b: r.b,
        i: r.i,
        u: r.u,
        size: r.size,
        color: r.color,
        font: r.font.clone(),
        strike: r.strike,
        hl: r.hl,
        va: r.va,
        link: r.link.clone(),
        rev: r.rev,
        u_style: r.u_style,
        spacing: r.spacing,
        small_caps: r.small_caps,
        double_strike: r.double_strike,
        caps: r.caps,
        hidden: r.hidden,
        off: r.off,
        by: None,
        math: None,
        field: None,
        object: None,
        code: None,
        marks: r.asian.as_ref().map(|x| std::sync::Arc::new(vec![crate::doc_asian::mark(x)])),
        control: None,
        ..Run::default()
    }
}
fn doc_run(r: &Run) -> DocRun {
    DocRun {
        text: r.text.clone(),
        b: r.b,
        i: r.i,
        u: r.u,
        size: r.size,
        color: r.color,
        font: r.font.clone(),
        strike: r.strike,
        hl: r.hl,
        va: r.va,
        link: r.link.clone(),
        rev: r.rev,
        u_style: r.u_style,
        spacing: r.spacing,
        small_caps: r.small_caps,
        double_strike: r.double_strike,
        caps: r.caps,
        hidden: r.hidden,
        off: r.off,
        asian: crate::doc_asian::of_mark(r),
    }
}
fn runs_of(rs: &[DocRun]) -> Vec<Run> {
    rs.iter().map(run_of).collect()
}
fn doc_runs(rs: &[Run]) -> Vec<DocRun> {
    rs.iter().map(doc_run).collect()
}

// ---------------------------------------------------------------- PlatformLogic / PageChars

#[uniffi::export]
pub fn dedupe_name(name: String, taken: Vec<String>) -> String {
    cm::dedupe_name(&name, &taken)
}

#[uniffi::export]
pub fn page_chars_text(cps: Vec<i32>, from: i32, to: i32) -> String {
    cm::page_chars_text(&cps, from, to)
}

// ---------------------------------------------------------------- Runs / Find / TextCase

#[uniffi::export]
pub fn runs_plain(runs: Vec<DocRun>) -> String {
    cm::runs_plain(&runs_of(&runs))
}
#[uniffi::export]
pub fn runs_norm(runs: Vec<DocRun>) -> Vec<DocRun> {
    doc_runs(&cm::runs_norm(runs_of(&runs)))
}
#[uniffi::export]
pub fn runs_slice(runs: Vec<DocRun>, from: i32, to: i32) -> Vec<DocRun> {
    doc_runs(&cm::runs_slice(&runs_of(&runs), from, to))
}
#[uniffi::export]
pub fn runs_format_at(runs: Vec<DocRun>, pos: i32) -> DocRun {
    doc_run(&cm::runs_format_at(&runs_of(&runs), pos))
}
#[uniffi::export]
pub fn runs_edit(runs: Vec<DocRun>, new: String, pending: Option<DocRun>) -> Vec<DocRun> {
    doc_runs(&cm::runs_edit(&runs_of(&runs), &new, pending.as_ref().map(run_of)))
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct EditTrackedResult {
    pub runs: Vec<DocRun>,
    pub cursor: i32,
}

#[uniffi::export]
pub fn runs_edit_tracked(
    runs: Vec<DocRun>,
    new: String,
    pending: Option<DocRun>,
    sel_end: i32,
) -> EditTrackedResult {
    let (runs, cursor) =
        cm::runs_edit_tracked(&runs_of(&runs), &new, pending.as_ref().map(run_of), sel_end);
    EditTrackedResult { runs: doc_runs(&runs), cursor }
}
#[uniffi::export]
pub fn runs_resolve(runs: Vec<DocRun>, accept: bool) -> Vec<DocRun> {
    doc_runs(&cm::runs_resolve(&runs_of(&runs), accept))
}
#[uniffi::export(default(style = 0))]
pub fn runs_all_have(runs: Vec<DocRun>, from: i32, to: i32, attr: i32, style: u8) -> bool {
    cm::runs_all_have(&runs_of(&runs), from, to, attr, style)
}
/// The format of the next letters with one of them on or off.
#[uniffi::export]
pub fn run_toggle(run: DocRun, attr: i32, style: u8) -> DocRun {
    let r = run_of(&run);
    doc_run(&cm::run_with_in(&r, attr, !cm::run_has_in(&r, attr, style), style))
}
#[uniffi::export(default(style = 0))]
pub fn runs_toggle(runs: Vec<DocRun>, from: i32, to: i32, attr: i32, style: u8) -> Vec<DocRun> {
    doc_runs(&cm::runs_toggle(&runs_of(&runs), from, to, attr, style))
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct FindHitRec {
    pub para: i32,
    pub start: i32,
    pub end: i32,
}

#[uniffi::export]
pub fn find_matches(
    texts: Vec<String>,
    find: String,
    match_case: bool,
    whole_words: bool,
    limit: i64,
) -> Vec<FindHitRec> {
    cm::find_matches(&texts, &find, match_case, whole_words, limit)
        .into_iter()
        .map(|h| FindHitRec { para: h.para, start: h.start, end: h.end })
        .collect()
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ReplaceTextsResult {
    pub texts: Vec<String>,
    pub count: i32,
}

#[uniffi::export]
pub fn find_replace_texts(
    texts: Vec<String>,
    find: String,
    replacement: String,
    match_case: bool,
    whole_words: bool,
) -> ReplaceTextsResult {
    let (texts, count) = cm::find_replace_texts(&texts, &find, &replacement, match_case, whole_words);
    ReplaceTextsResult { texts, count }
}

#[uniffi::export]
pub fn text_case_apply(text: String, mode: i32) -> String {
    cm::text_case_apply(&text, mode)
}
#[uniffi::export]
pub fn text_case_change(runs: Vec<DocRun>, from: i32, to: i32, mode: i32) -> Vec<DocRun> {
    doc_runs(&cm::text_case_change(&runs_of(&runs), from, to, mode))
}
#[uniffi::export]
pub fn text_case_word_at(text: String, pos: i32) -> Vec<i32> {
    cm::text_case_word_at(&text, pos)
}

// ---------------------------------------------------------------- DocLists / Notes / TableData

#[uniffi::export]
pub fn doc_list_bullet(level: i32) -> String {
    cm::doc_list_bullet(level)
}
#[uniffi::export]
pub fn doc_list_number(level: i32, n: i32) -> String {
    cm::doc_list_number(level, n)
}
#[uniffi::export]
pub fn doc_list_label(style: i32, level: i32, n: i32) -> String {
    cm::doc_list_label(style, level, n)
}
#[uniffi::export]
pub fn doc_list_numbers(styles: Vec<i32>, levels: Vec<i32>, blocks: Vec<bool>) -> Vec<i32> {
    cm::doc_list_numbers(&styles, &levels, &blocks)
}
/// List numbers where an item with a start above 0 begins its list at that number (Markdown "3.").
#[uniffi::export]
pub fn doc_list_numbers_from(styles: Vec<i32>, levels: Vec<i32>, blocks: Vec<bool>, starts: Vec<i32>) -> Vec<i32> {
    cm::doc_list_numbers_from(&styles, &levels, &blocks, &starts)
}
#[uniffi::export]
pub fn doc_list_alpha(n: i32) -> String {
    cm::doc_list_alpha(n)
}
#[uniffi::export]
pub fn doc_list_roman(n: i32) -> String {
    cm::doc_list_roman(n)
}
#[uniffi::export]
pub fn notes_sup(n: i32) -> String {
    cm::notes_sup(n)
}
#[uniffi::export]
pub fn notes_number(mark: String) -> i32 {
    cm::notes_number(&mark)
}
#[uniffi::export]
pub fn notes_tab_parts(line: String) -> Vec<String> {
    cm::notes_tab_parts(&line)
}
#[uniffi::export]
pub fn notes_fields(text: String, page: i32, pages: i32) -> String {
    cm::notes_fields(&text, page, pages)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct NotePiece {
    pub text: String,
    pub note: i32,
}

#[uniffi::export]
pub fn notes_split(text: String, count: i32) -> Vec<NotePiece> {
    cm::notes_split(&text, count)
        .into_iter()
        .map(|(text, note)| NotePiece { text, note })
        .collect()
}
#[uniffi::export]
pub fn bookmark_clean(name: String) -> String {
    cm::bookmark_clean(&name)
}
#[uniffi::export]
pub fn table_fractions(widths: Vec<f32>, col_count: i32) -> Vec<f32> {
    cm::table_fractions(&widths, col_count)
}
#[uniffi::export]
pub fn table_auto_fit(cells: Vec<Vec<String>>) -> Vec<f32> {
    cm::table_auto_fit(&cells)
}
#[uniffi::export]
pub fn table_sort_order(rows: Vec<Vec<String>>, col: i32, ascending: bool, header: bool) -> Vec<i32> {
    cm::table_sort_order(&rows, col, ascending, header)
}
#[uniffi::export]
pub fn table_transpose(cells: Vec<Vec<String>>) -> Vec<Vec<String>> {
    cm::table_transpose(&cells)
}
#[uniffi::export]
pub fn table_covered_by(keys: Vec<i32>, spans: Vec<i32>, r: i32, c: i32) -> Vec<i32> {
    cm::table_covered_by(&keys, &spans, r, c)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MergePlan {
    pub row_span: i32,
    pub col_span: i32,
    pub text: Option<String>,
}

#[uniffi::export]
pub fn table_merge_plan(
    cells: Vec<Vec<String>>,
    r: i32,
    c: i32,
    row_span: i32,
    col_span: i32,
) -> MergePlan {
    let (row_span, col_span, text) = cm::table_merge_plan(&cells, r, c, row_span, col_span);
    MergePlan { row_span, col_span, text }
}
#[uniffi::export]
pub fn table_shift_keys(keys: Vec<i32>, row: bool, at: i32, by: i32) -> Vec<i32> {
    cm::table_shift_keys(&keys, row, at, by)
}
#[uniffi::export]
pub fn table_plain(cells: Vec<Vec<String>>) -> String {
    cm::table_plain(&cells)
}
#[uniffi::export]
pub fn table_rich_text(texts: Vec<String>, blocks: Vec<bool>) -> String {
    cm::table_rich_text(&texts, &blocks)
}

// ---------------------------------------------------------------- Docx text / Markdown

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct TextPiece {
    pub text: String,
    pub joined: bool,
}

#[uniffi::export]
pub fn cut_long_line(line: String) -> Vec<TextPiece> {
    cm::cut_long_line(&line)
        .into_iter()
        .map(|(text, joined)| TextPiece { text, joined })
        .collect()
}
#[uniffi::export]
pub fn doc_word_count(texts: Vec<String>) -> i32 {
    cm::doc_word_count(&texts)
}
#[uniffi::export]
pub fn md_inline(text: String) -> Vec<DocRun> {
    doc_runs(&cm::md_inline(&text))
}

/// One paragraph across the boundary for text/Markdown reading and writing.
/// `style` is the Kotlin `PStyle` ordinal; `table` empty means no table.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct TextParaRec {
    pub style: i32,
    pub runs: Vec<DocRun>,
    pub level: i32,
    pub joined: bool,
    pub has_image: bool,
    pub table: Vec<Vec<String>>,
    pub text_box: Option<String>,
    /// The number a numbered list starts at, on its first item (0: count on).
    pub start: i32,
    /// Table column alignment: 0 none, 1 left, 2 centre, 3 right.
    pub table_align: Vec<i32>,
}

fn para_of(p: &TextParaRec) -> cm::TextPara {
    cm::TextPara {
        style: p.style,
        // Hidden text does not go into a file that cannot hide it.
        runs: p.runs.iter().filter(|r| !r.hidden).map(run_of).collect(),
        level: p.level,
        joined: p.joined,
        has_image: p.has_image,
        table: p.table.clone(),
        text_box: p.text_box.clone(),
        start: p.start,
        table_align: p.table_align.clone(),
    }
}
fn para_rec(p: &cm::TextPara) -> TextParaRec {
    TextParaRec {
        style: p.style,
        runs: doc_runs(&p.runs),
        level: p.level,
        joined: p.joined,
        has_image: p.has_image,
        table: p.table.clone(),
        text_box: p.text_box.clone(),
        start: p.start,
        table_align: p.table_align.clone(),
    }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct TextDocResult {
    pub paras: Vec<TextParaRec>,
    pub footnotes: Vec<String>,
    /// Endnote texts (Markdown `[^e1]` references and `[^e1]: text` definitions); none for plain text.
    #[uniffi(default = [])]
    pub endnotes: Vec<String>,
}

#[uniffi::export]
pub fn read_text_doc(text: String, markdown: bool) -> TextDocResult {
    let (paras, footnotes, endnotes) = cm::read_text_doc_notes(&text, markdown);
    TextDocResult { paras: paras.iter().map(para_rec).collect(), footnotes, endnotes }
}
/// The document as Markdown; endnote marks (ⁱ, ⁱⁱ...) are written as `[^e1]`, `[^e2]` references.
#[uniffi::export(default(endnotes = []))]
pub fn doc_to_markdown(paras: Vec<TextParaRec>, footnotes: Vec<String>, endnotes: Vec<String>) -> String {
    let paras: Vec<cm::TextPara> = paras.iter().map(para_of).collect();
    cm::doc_to_markdown_notes(&paras, &footnotes, &endnotes)
}
/// The document as plain text; the endnotes come at the end, after the footnotes, each after its mark (ⁱ, ⁱⁱ...).
#[uniffi::export(default(endnotes = []))]
pub fn doc_to_plain(paras: Vec<TextParaRec>, footnotes: Vec<String>, endnotes: Vec<String>) -> String {
    let paras: Vec<cm::TextPara> = paras.iter().map(para_of).collect();
    cm::doc_to_plain_notes(&paras, &footnotes, &endnotes)
}

// ---------------------------------------------------------------- Sheet refs / names / formats

#[uniffi::export]
pub fn sheet_col_name(c: i32) -> String {
    cm::col_name_exact(c)
}
#[uniffi::export]
pub fn sheet_col_index(s: String) -> i32 {
    cm::col_index_exact(&s)
}
#[uniffi::export]
pub fn cell_ref_name(r: i32, c: i32) -> String {
    cm::ref_name_exact(r, c)
}
#[uniffi::export]
pub fn sheet_parse_ref(s: String) -> Vec<i32> {
    cm::parse_ref_exact(&s)
}
#[uniffi::export]
pub fn sheet_parse_range_ref(s: String) -> Vec<i32> {
    cm::parse_range_ref(&s)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct GoToRec {
    pub sheet: Option<String>,
    pub r1: i32,
    pub c1: i32,
    pub r2: i32,
    pub c2: i32,
}

#[uniffi::export]
pub fn resolve_go_to(input: String, name_keys: Vec<String>, name_values: Vec<String>) -> Option<GoToRec> {
    cm::resolve_go_to(&input, &name_keys, &name_values).map(|g| GoToRec {
        sheet: g.sheet,
        r1: g.r1,
        c1: g.c1,
        r2: g.r2,
        c2: g.c2,
    })
}
#[uniffi::export]
pub fn sheet_name_ok(name: String, other_names: Vec<String>) -> bool {
    cm::sheet_name_ok(&name, &other_names)
}
#[uniffi::export]
pub fn duplicate_sheet_name(base: String, existing: Vec<String>) -> String {
    cm::duplicate_sheet_name(&base, &existing)
}
#[uniffi::export]
pub fn snap_trim_drop(sizes: Vec<i64>) -> i32 {
    cm::snap_trim_drop(&sizes)
}
/// The General format of a number (`fmt` for a Double cell value).
#[uniffi::export]
pub fn fmt_general(value: f64) -> String {
    documents_core::numfmt::fmt(value)
}
#[uniffi::export]
pub fn date_text(value: f64) -> Option<String> {
    documents_core::numfmt::date_text(value)
}
/// A number as typed in a cell (`parseNumber`).
#[uniffi::export]
pub fn sheet_parse_number(s: String) -> Option<f64> {
    documents_core::value::parse_number(&s)
}

// ---------------------------------------------------------------- Sheet rules / ops

#[uniffi::export]
pub fn cond_meets(op: i32, v1: String, v2: String, number: Option<f64>, shown: String) -> bool {
    cm::cond_meets(op, &v1, &v2, number, &shown)
}
#[uniffi::export]
pub fn validation_compare(op: i32, n: f64, a: String, b: String) -> bool {
    cm::validation_compare(op, n, &a, &b)
}
#[uniffi::export]
pub fn validation_ok(
    kind: i32,
    op: i32,
    v1: String,
    v2: String,
    text: String,
    choices: Vec<String>,
) -> bool {
    cm::validation_ok(kind, op, &v1, &v2, &text, &choices)
}
#[uniffi::export]
pub fn choices_range(v1: String) -> Vec<i32> {
    cm::choices_range(&v1)
}
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn row_visible_decision(
    hidden: bool,
    has_filter: bool,
    filter_row: i32,
    rows: i32,
    r: i32,
    allowed: Vec<Vec<String>>,
    shown: Vec<String>,
    color_expected: Vec<i32>,
    color_actual: Vec<i32>,
) -> bool {
    cm::row_visible_decision(
        hidden,
        has_filter,
        filter_row,
        rows,
        r,
        &allowed,
        &shown,
        &color_expected,
        &color_actual,
    )
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ChartDataRec {
    pub categories: Vec<String>,
    pub series_names: Vec<String>,
    pub series_values: Vec<Vec<f64>>,
}

/// The pages of a sheet with something on them, as `[row page, column page]` (see the core).
#[uniffi::export]
pub fn sheet_pages_in_use(rows: Vec<i32>, cols: Vec<i32>, cells: Vec<i64>) -> Vec<Vec<i32>> {
    documents_core::sheet_print::pages_in_use(&rows, &cols, &cells).into_iter().map(|p| p.to_vec()).collect()
}

/// The part of a chart's range that the chart reads, as `[r1, c1, r2, c2]` (see the core).
#[uniffi::export]
pub fn chart_rect(r1: i32, c1: i32, r2: i32, c2: i32, rows: i32, cols: i32) -> Vec<i32> {
    cm::chart_rect(r1, c1, r2, c2, rows, cols).to_vec()
}
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn chart_data_plan(
    r1: i32,
    c1: i32,
    r2: i32,
    c2: i32,
    header: bool,
    shown: Vec<Vec<String>>,
    values: Vec<Vec<f64>>,
    is_number: Vec<Vec<bool>>,
) -> ChartDataRec {
    let (categories, series_names, series_values) =
        cm::chart_data_plan(r1, c1, r2, c2, header, &shown, &values, &is_number);
    ChartDataRec { categories, series_names, series_values }
}
#[uniffi::export]
pub fn find_cells_plan(
    keys: Vec<i64>,
    raws: Vec<String>,
    showns: Vec<String>,
    q: String,
    case: bool,
    whole: bool,
    limit: i64,
) -> Vec<i64> {
    cm::find_cells_plan(&keys, &raws, &showns, &q, case, whole, limit)
}
#[uniffi::export]
pub fn next_cell(hits: Vec<i64>, row: i32, col: i32, step: i32) -> i32 {
    cm::next_cell(&hits, row, col, step)
}
#[uniffi::export]
pub fn replace_cells_plan(raws: Vec<String>, q: String, with: String, case: bool, whole: bool) -> Vec<String> {
    cm::replace_cells_plan(&raws, &q, &with, case, whole)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DupPlan {
    pub removed: i32,
    pub keep: Vec<i32>,
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn remove_duplicates_plan(
    shown_rows: Vec<Vec<String>>,
    merges: Vec<i32>,
    r1: i32,
    c1: i32,
    r2: i32,
    c2: i32,
    header: bool,
) -> DupPlan {
    let (removed, keep) = cm::remove_duplicates_plan(&shown_rows, &merges, r1, c1, r2, c2, header);
    DupPlan { removed, keep }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SortValueRec {
    pub number: Option<f64>,
    pub blank: bool,
    pub text: String,
}

#[uniffi::export]
pub fn sort_rows_order(
    values: Vec<Vec<SortValueRec>>,
    ascending: Vec<bool>,
    merges: Vec<i32>,
    start: i32,
    end: i32,
) -> Vec<i32> {
    let values: Vec<Vec<cm::SortValue>> = values
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|v| cm::SortValue { number: v.number, blank: v.blank, text: v.text })
                .collect()
        })
        .collect();
    cm::sort_rows_order(&values, &ascending, &merges, start, end)
}
#[uniffi::export]
pub fn split_delimited(text: String, delim: String) -> Vec<String> {
    cm::split_delimited_exact(&text, delim.chars().next().unwrap_or('\0'))
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CellWriteRec {
    pub r: i32,
    pub c: i32,
    pub value: String,
}

fn write_rec(w: &cm::CellWrite) -> CellWriteRec {
    CellWriteRec { r: w.r, c: w.c, value: w.value.clone() }
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct WritesResult {
    pub writes: Vec<CellWriteRec>,
    pub widest: i32,
}

#[uniffi::export]
pub fn text_to_columns_plan(raws: Vec<String>, merged: Vec<bool>, delim: String) -> WritesResult {
    let (writes, widest) =
        cm::text_to_columns_plan(&raws, &merged, delim.chars().next().unwrap_or('\0'));
    WritesResult { writes: writes.iter().map(write_rec).collect(), widest }
}
/// `fillSeries` with the Kotlin rules (see core_more; `fillSeries` in sheet_tools differs).
#[uniffi::export]
pub fn sheet_fill_series(seeds: Vec<String>, n: i32) -> Vec<String> {
    cm::fill_series_exact(&seeds, n)
}
#[uniffi::export]
pub fn fill_plan(grid: Vec<Vec<String>>, down: bool) -> Vec<CellWriteRec> {
    cm::fill_plan(&grid, down).iter().map(write_rec).collect()
}
#[uniffi::export]
pub fn clip_text(shown: Vec<Vec<String>>) -> String {
    cm::clip_text(&shown)
}
#[uniffi::export]
pub fn clip_parse(text: String) -> Vec<Vec<String>> {
    cm::clip_parse(&text)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PasteResult {
    pub writes: Vec<CellWriteRec>,
    pub rows: i32,
    pub cols: i32,
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn clip_paste_plan(
    text: String,
    own_text: Option<String>,
    own_raw: Vec<Vec<String>>,
    own_r0: i32,
    own_c0: i32,
    r: i32,
    c: i32,
    mode: i32,
) -> PasteResult {
    let (writes, rows, cols) = cm::clip_paste_plan(
        &text,
        own_text.as_deref(),
        &own_raw,
        own_r0,
        own_c0,
        r,
        c,
        mode,
    );
    PasteResult { writes: writes.iter().map(write_rec).collect(), rows, cols }
}

// ---------------------------------------------------------------- Slides / RustDoc

#[uniffi::export]
pub fn effect_from_pptx(id: Option<i32>) -> i32 {
    cm::effect_from_pptx(id)
}
#[uniffi::export]
pub fn effect_from_odf(id: Option<String>) -> i32 {
    cm::effect_from_odf(id.as_deref())
}
#[uniffi::export]
pub fn slide_layout_text_for(layout: i32, which: i32, texts: Vec<String>) -> String {
    cm::slide_layout_text_for(layout, which, &texts)
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct OutlineDeckLineRec {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub color: i32,
    pub bullet: bool,
}
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct OutlineDeckShapeRec {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fill: Option<i32>,
    pub center: bool,
    pub lines: Vec<OutlineDeckLineRec>,
}
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct OutlineDeckSlideRec {
    pub bg: i32,
    pub notes: String,
    pub shapes: Vec<OutlineDeckShapeRec>,
}

#[uniffi::export]
pub fn outline_to_deck_plan(
    titles: Vec<String>,
    bodies: Vec<String>,
    notes: Vec<String>,
    bg: i32,
    title_color: i32,
    body_color: i32,
    accent: i32,
) -> Vec<OutlineDeckSlideRec> {
    cm::outline_to_deck_plan(&titles, &bodies, &notes, (bg, title_color, body_color, accent))
        .into_iter()
        .map(|s| OutlineDeckSlideRec {
            bg: s.bg,
            notes: s.notes,
            shapes: s
                .shapes
                .into_iter()
                .map(|sh| OutlineDeckShapeRec {
                    x: sh.x,
                    y: sh.y,
                    w: sh.w,
                    h: sh.h,
                    fill: sh.fill,
                    center: sh.center,
                    lines: sh
                        .lines
                        .into_iter()
                        .map(|(text, size, bold, color, bullet)| OutlineDeckLineRec {
                            text,
                            size,
                            bold,
                            color,
                            bullet,
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocPlanRec {
    pub keep: Vec<bool>,
    pub clear_break: Vec<bool>,
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn rust_doc_plan(
    stand_in: Vec<bool>,
    has_image: Vec<bool>,
    kept: Vec<bool>,
    page_break: Vec<bool>,
    text_empty: Vec<bool>,
    is_block: Vec<bool>,
    break_block: Vec<bool>,
    trim_end: bool,
) -> DocPlanRec {
    let (keep, clear_break) = cm::rust_doc_plan(
        &stand_in,
        &has_image,
        &kept,
        &page_break,
        &text_empty,
        &is_block,
        &break_block,
        trim_end,
    );
    DocPlanRec { keep, clear_break }
}

#[uniffi::export]
pub fn table_col_width_insert(widths: Vec<f32>, at: i32, col_count: i32) -> Option<Vec<f32>> {
    cm::table_col_width_insert(&widths, at, col_count)
}
#[uniffi::export]
pub fn caption_number(style_ids: Vec<Option<String>>, texts: Vec<String>, kind: String) -> i32 {
    cm::caption_number(&style_ids, &texts, &kind)
}
#[uniffi::export]
pub fn custom_style_names(ids: Vec<String>) -> Vec<String> {
    cm::custom_style_names(&ids)
}
#[uniffi::export]
pub fn hidden_update(list: Vec<i32>, a: i32, b: i32, hide: bool) -> Vec<i32> {
    cm::hidden_update(&list, a, b, hide)
}

/// Panics on purpose. Tests call it to check that a panic in the core reaches Kotlin as an
/// exception and does not stop the app (the release profile must not use panic = "abort").
#[uniffi::export]
pub fn panic_probe() {
    panic!("panic probe");
}

#[cfg(test)]
mod panic_tests {
    /// The release profile keeps unwinding, so the UniFFI edge can catch a panic.
    #[test]
    fn release_profile_does_not_abort_on_panic() {
        let toml = include_str!("../../Cargo.toml");
        let release = toml.split("[profile.release]").nth(1).unwrap_or("");
        let release = release.split("\n[").next().unwrap_or("");
        assert!(!release.lines().any(|l| l.trim_start().starts_with("panic") && l.contains("abort")), "panic = \"abort\" in [profile.release]");
    }

    /// A panic is caught at the call edge and does not go past it.
    #[test]
    fn panic_probe_is_caught() {
        let r = std::panic::catch_unwind(super::panic_probe);
        assert!(r.is_err());
    }
}

// ---------------------------------------------------------------- Cells: what a person types

/// What a person typed in a cell: the content of the cell, and the number format that shows it so (`num` 0: none; `num_fmt` is
/// the text of format 16). For a cell that has no number format yet.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct TypedEntry {
    pub raw: String,
    pub num: i32,
    pub num_fmt: String,
}

/// Dates, times, percents, money and fractions become numbers with their format: "5%", "₹1,200.50", "24/12/2026", "14:30".
#[uniffi::export]
pub fn typed_entry(text: String) -> TypedEntry {
    let (raw, look) = documents_core::typed::entry(&text);
    let (num, code) = look.unwrap_or((0, None));
    TypedEntry { raw, num: num.into(), num_fmt: code.unwrap_or_default() }
}

/// The text to edit of the content of a cell with the number format `num` (`num_fmt` for 16): a date, a time or a percent as a
/// person writes it. Other content stays as it is.
#[uniffi::export]
pub fn editable_entry(raw: String, num: i32, num_fmt: String) -> String {
    let Ok(v) = raw.parse::<f64>() else { return raw };
    let code = if num == 16 { num_fmt.as_str() } else { u8::try_from(num).ok().and_then(documents_core::numfmt::code_text).unwrap_or_default() };
    documents_core::typed::editable(v, code).unwrap_or(raw)
}
