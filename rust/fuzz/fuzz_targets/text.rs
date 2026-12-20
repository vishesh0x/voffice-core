#![no_main]
//! Plain-text inputs: CSV, Markdown and text documents, and SpreadsheetML (Excel 2003 XML).
use documents_core::{core_more, csv, spreadsheetml};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let sheet = csv::read(&text);
    let _ = csv::write(&sheet);
    let _ = core_more::read_text_doc(&text, true);
    let _ = spreadsheetml::read(data);
});
