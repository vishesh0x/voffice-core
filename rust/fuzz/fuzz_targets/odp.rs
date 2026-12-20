#![no_main]
//! OpenDocument slides (.odp and flat .fodp): the whole-deck reader and writer, and the in-place editor.
use documents_core::slides::{model, model::DeckEditor, odp};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(deck) = odp::read(data) {
        let _ = odp::write_deck(&deck);
    }
    if let Ok(entries) = model::package_entries(data) {
        if let Ok(mut doc) = odp::OdpDoc::try_new(entries) {
            let deck = doc.deck();
            for i in 0..deck.slides.len().min(4) {
                let _ = doc.objects(i as i32);
            }
            let _ = doc.write();
        }
    }
});
