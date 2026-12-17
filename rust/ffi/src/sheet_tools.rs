//! FFI for documents_core::sheet_tools (flash fill, series fill) and number-format text (core::numfmt).

use documents_core as core;

/// Flash Fill: learns the transformation from examples (`examples_src[k]` -> `examples_out[k]`, each source row
/// holding the input cells) and applies it to every row of `rows`. Null when no pattern fits the examples or
/// the example lists differ in length. Kotlin: `flashFill(examplesSrc, examplesOut, rows)`.
#[uniffi::export]
pub fn flash_fill(examples_src: Vec<Vec<String>>, examples_out: Vec<String>, rows: Vec<Vec<String>>) -> Option<Vec<String>> {
    if examples_src.len() != examples_out.len() {
        return None;
    }
    let examples: Vec<(Vec<String>, String)> = examples_src.into_iter().zip(examples_out).collect();
    core::sheet_tools::flash_fill(&examples, &rows)
}

/// The series `seeds` start, extended to `count` entries (numeric step, trailing number, month/weekday cycle,
/// dates, else the first seed repeated). Kotlin: `fillSeries(seeds, count)`.
#[uniffi::export]
pub fn fill_series(seeds: Vec<String>, count: u32) -> Vec<String> {
    core::sheet_tools::fill_series(&seeds, count as usize)
}

/// A number with an Excel-style custom format string (the text of a `num` 16 cell format).
/// Kotlin: `fmtCustom(value, code)`.
#[uniffi::export]
pub fn fmt_custom(value: f64, code: String) -> String {
    core::numfmt::fmt_custom(value, &code)
}

/// A number with a built-in format code 0..=15 (see `CellFormat`); other codes give the General format.
/// Kotlin: `fmtNumCode(value, code)`.
#[uniffi::export]
pub fn fmt_num_code(value: f64, code: i32) -> String {
    core::numfmt::fmt_num(value, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_fill_and_formats() {
        let src = vec![vec!["John Smith".to_string()], vec!["Jane Doe".to_string()]];
        let out = vec!["Smith".to_string(), "Doe".to_string()];
        let rows = vec![vec!["Bob Brown".to_string()]];
        assert_eq!(flash_fill(src.clone(), out, rows), Some(vec!["Brown".to_string()]));
        assert_eq!(flash_fill(src, vec!["only".to_string()], vec![]), None);
        assert_eq!(fill_series(vec!["1".into(), "3".into()], 4), vec!["1", "3", "5", "7"]);
        assert_eq!(fmt_custom(1234.5, "#,##0.00".into()), "1,234.50");
        assert_eq!(fmt_num_code(0.256, 13), "25.60%");
        assert_eq!(fmt_num_code(1234.5, 7), "$1,234.50");
    }
}
