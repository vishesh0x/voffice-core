#![no_main]
//! Excel (.xlsx): read, then write again.
use documents_core::xlsx;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(wb) = xlsx::read(data) {
        let _ = xlsx::write(&wb);
    }
});
