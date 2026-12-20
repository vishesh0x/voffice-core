#![no_main]
//! PowerPoint (.pptx): the whole-deck reader and writer, and the in-place editor the app uses.
use documents_core::slides::{model, model::DeckEditor, pptx};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(deck) = pptx::read(data) {
        let _ = pptx::write_deck(&deck);
    }
    if let Ok(entries) = model::package_entries(data) {
        if let Ok(mut doc) = pptx::PptxDoc::try_new(entries) {
            let deck = doc.deck();
            for i in 0..deck.slides.len().min(4) {
                let _ = doc.objects(i as i32);
            }
            let _ = doc.write();
        }
    }
});
