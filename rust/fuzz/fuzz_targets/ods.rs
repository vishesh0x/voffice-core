#![no_main]
//! OpenDocument sheets (.ods and flat .fods): read, then write again.
use documents_core::ods;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(wb) = ods::read(data) {
        let _ = ods::write(&wb);
    }
});
