#![no_main]
//! Rich Text Format: read, then write again.
use documents_core::doc::rtf;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = rtf::read(data) {
        let _ = rtf::write(&doc);
    }
});
