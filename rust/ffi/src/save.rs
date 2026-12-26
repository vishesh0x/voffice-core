//! The check after a save over an existing file: put back what can go back unchanged, and list what is still lost.

use documents_core::save_loss as s;

/// One kind of content that a save drops (`id` is stable: "pivot_tables", "macros", "excel_tables" ...).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SaveLoss {
    pub id: String,
    /// Items of this kind in the file before the save.
    pub before: u32,
    /// Items left after the save.
    pub after: u32,
}

/// The bytes to write over the original file, what they still drop, and the kinds of content that were put back.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SaveCheck {
    pub bytes: Vec<u8>,
    pub losses: Vec<SaveLoss>,
    pub kept: Vec<String>,
}

/// Checks a save of `file_name` (its extension names the format): `original` is the file as it is now, `saved` what
/// the writer made. For a format this check does not know, or a file that is not a package, the saved bytes come back
/// unchanged with no losses, so the check never stops a save.
#[uniffi::export]
pub fn save_check(file_name: String, original: Vec<u8>, saved: Vec<u8>) -> SaveCheck {
    if documents_core::office_logic::format_ext(&file_name) == "rtf" && original.starts_with(b"{\\rtf") {
        let (bytes, losses) = documents_core::file::rtf_save(&original, saved);
        return SaveCheck { bytes, losses: losses.into_iter().map(loss).collect(), kept: vec!["document_properties".into()] };
    }
    let r = s::report(&file_name, &original, saved);
    SaveCheck {
        bytes: r.bytes,
        losses: r.losses.into_iter().map(loss).collect(),
        kept: r.kept.into_iter().map(str::to_string).collect(),
    }
}

fn loss(l: s::Loss) -> SaveLoss {
    SaveLoss { id: l.id.to_string(), before: l.before, after: l.after }
}

/// What a file loses when it becomes a file of another format: `from` and `to` are file names. Only what a person put into the
/// file counts, not how a format stores it.
#[uniffi::export]
pub fn losses_in_format(from: String, original: Vec<u8>, to: String, saved: Vec<u8>) -> Vec<SaveLoss> {
    s::losses_in_format(&from, &original, &to, &saved).into_iter().map(loss).collect()
}

/// The package that the readers open, for a file of an older or a binary kind: OpenOffice 1 (.sxw, .sxc, .sxi) as
/// OpenDocument, .xlsb as .xlsx, .ppt as .pptx with its masters and effects. Null: open the file as it is.
#[uniffi::export]
pub fn modern_package(data: Vec<u8>) -> Option<Vec<u8>> {
    documents_core::file::modern(&data)
}

/// True when a file with the name of an Excel file is an HTML table or a web archive, as many web sites give them out.
/// Such a file has the format "xls".
#[uniffi::export]
pub fn is_html_sheet(name: String, data: Vec<u8>) -> bool {
    !data.starts_with(b"PK") && !data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) && documents_core::office_logic::format_ext(&name).starts_with("xl") && documents_core::detect::detect_format_bytes(&name, &data) == "xls"
}

/// How a CSV file is written. A save with it makes the same kind of file.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CsvForm {
    /// The sign between the cells.
    pub delim: String,
    /// The first line names that sign ("sep=;").
    pub names_it: bool,
    pub quotes: bool,
    /// Numbers are written 1.234,50.
    pub comma: bool,
    pub closed: bool,
    /// The letters and the line ends, as `text_form` has them.
    pub text: i32,
}

/// A CSV file as a sheet, and how it is written.
#[derive(uniffi::Record)]
pub struct CsvFile {
    pub sheet: std::sync::Arc<crate::SheetEngine>,
    pub form: CsvForm,
}

/// Reads a CSV or TSV file in any encoding. Dates, percents and money become numbers that show the same text; what would lose
/// something as a number (00123, a card number) stays text.
#[uniffi::export]
pub fn read_csv_file(data: Vec<u8>) -> Result<CsvFile, crate::CoreError> {
    use documents_core::file::workbook::Workbook;
    let mut w = Workbook::read(&data, "csv").map_err(|e| crate::CoreError::new(e.to_string()))?;
    let f = w.form.unwrap_or_default();
    let form = CsvForm { delim: f.delim.to_string(), names_it: f.names_it, quotes: f.quotes, comma: f.comma, closed: f.closed, text: f.text };
    let sheet = if w.book.sheets.is_empty() { Default::default() } else { w.book.sheets.remove(0) };
    Ok(CsvFile { sheet: std::sync::Arc::new(crate::SheetEngine::of(sheet)), form })
}

/// Sheet `index` of a workbook as a CSV file (tabs for a name that ends in .tsv), with the values that the whole workbook gives
/// its formulas, in the form of the file that it came from.
#[uniffi::export]
pub fn write_csv_file(sheets: Vec<std::sync::Arc<crate::SheetEngine>>, index: u32, form: Option<CsvForm>, name: String) -> Result<Vec<u8>, crate::CoreError> {
    use documents_core::{csv, file::workbook::Workbook};
    let mut w = Workbook::from_sheets(sheets.iter().map(|s| s.copy()).collect());
    w.current = index as usize;
    w.form = form.map(|f| csv::Form { delim: f.delim.chars().next().unwrap_or(','), names_it: f.names_it, quotes: f.quotes, comma: f.comma, closed: f.closed, text: f.text });
    w.write(&name).map_err(|e| crate::CoreError::new(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_formats_pass_through() {
        let c = save_check("notes.txt".into(), b"a".to_vec(), b"b".to_vec());
        assert_eq!(c.bytes, b"b".to_vec());
        assert!(c.losses.is_empty());
    }
}
