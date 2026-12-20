#![no_main]
//! Word (.docx): read the package with each change mode, then write it again.
use documents_core::doc::docx;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = docx::read(data, false, true) {
        let _ = docx::write(&doc);
    }
    let _ = docx::read(data, true, false);
});
