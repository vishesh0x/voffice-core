#![no_main]
//! EPUB books opened as documents.
use documents_core::docs::epub_read;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = epub_read::read_epub(data);
});
