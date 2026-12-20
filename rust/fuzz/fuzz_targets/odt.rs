#![no_main]
//! OpenDocument text (.odt and flat .fodt): read, then write again.
use documents_core::doc::odt;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = odt::read(data, false) {
        let _ = odt::write(&doc);
    }
});
