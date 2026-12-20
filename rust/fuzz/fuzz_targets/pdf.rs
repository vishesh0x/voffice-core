#![no_main]
//! PDF: the readers the app runs when a file opens (pages, text, form fields, signatures, repair).
use documents_core::{pdf, pdf_forms, pdf_repair, pdf_sign, pdf_text};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = pdf::page_count(data);
    let _ = pdf_text::pages_text(data);
    let _ = pdf_forms::read_fields(data);
    let _ = pdf_sign::verify(data);
    let _ = pdf_repair::repair(data);
});
