//! What a file says of its footnotes and endnotes and the app does not show. The app has the text of a note; its formats, links
//! and its own mark ("*") stay here, and go back at a save into the note that still has this text.

use super::{Doc, Para};
use std::sync::Arc;

/// A note of a file.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NoteBody {
    /// An endnote.
    pub end: bool,
    pub text: String,
    /// Its paragraphs in a Word file, with the links that they use: the name and the address of each.
    pub xml: String,
    pub links: Vec<(String, String)>,
    /// Its paragraphs in an OpenDocument file; the style of each is the name in the file.
    pub paras: Vec<Para>,
    /// The mark that a person gave it in place of a number.
    pub mark: String,
}

/// For each footnote of the document, and for each endnote, what is kept of it.
pub(crate) fn of(doc: &Doc) -> (Vec<Option<Arc<NoteBody>>>, Vec<Option<Arc<NoteBody>>>) {
    let mut free: Vec<Option<&Arc<NoteBody>>> = doc.note_bodies.iter().map(Some).collect();
    let mut take = |end: bool, text: &String| free.iter_mut().find(|b| b.is_some_and(|b| b.end == end && b.text == *text)).and_then(Option::take).cloned();
    let feet = doc.footnotes.iter().map(|t| take(false, t)).collect();
    (feet, doc.endnotes.iter().map(|t| take(true, t)).collect())
}
