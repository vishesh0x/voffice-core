//! The letters of the device for the text that the app writes in PDF files (`documents_core::pdf_letters`).

use documents_core::pdf_letters::{set_device, Device, Outline};
use std::sync::Arc;

/// The outline of a line of text in letters that are 1 high. It starts at 0, and y goes down from the line that they stand on.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PdfOutline {
    pub width: f32,
    /// 0: go to a point, 1: a line to a point, 2: a curve with one control point, 3: with two, 4: back to the start of this part.
    pub verbs: Vec<u8>,
    /// The points of the verbs, x and y of each.
    pub points: Vec<f32>,
}

/// What the app draws letters with.
#[uniffi::export(callback_interface)]
pub trait PdfLetters: Send + Sync {
    /// The outline of a text without line breaks. None: it cannot be drawn.
    fn outline(&self, text: String, bold: bool) -> Option<PdfOutline>;
}

struct App(Box<dyn PdfLetters>);

impl Device for App {
    fn outline(&self, text: &str, bold: bool) -> Option<Outline> {
        self.0.outline(text.to_string(), bold).map(|o| Outline { width: o.width, verbs: o.verbs, points: o.points })
    }
}

/// Sets what draws the letters that the standard fonts of a PDF file do not have: for headers, watermarks, notes, stamps, forms and
/// the box of a signature. Once, at the start of the app.
#[uniffi::export]
pub fn pdf_letters_set(letters: Box<dyn PdfLetters>) {
    set_device(Some(Arc::new(App(letters))));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Line;
    impl PdfLetters for Line {
        fn outline(&self, text: String, _bold: bool) -> Option<PdfOutline> {
            (text != "no").then(|| PdfOutline { width: text.chars().count() as f32 * 0.5, verbs: vec![0, 1, 1, 4], points: vec![0.0, 0.0, 0.5, 0.0, 0.5, -0.7] })
        }
    }

    #[test]
    fn the_app_draws_the_letters() {
        let a = App(Box::new(Line));
        assert_eq!(a.outline("नम", false).map(|o| (o.width, o.verbs.len(), o.points.len())), Some((1.0, 4, 6)));
        assert_eq!(a.outline("no", false), None);
    }
}
