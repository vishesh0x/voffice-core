//! Word processor features across the boundary: HTML, EPUB, document comparison, grammar and equations. Each works on the
//! app's document record ([`DocData`]) through `documents_core::docs::bridge`.

use crate::doc::{doc_in, doc_out, DocData};
use crate::CoreError;
use documents_core::docs::{bridge, compare, epub, grammar, html, math, thesaurus};

/// The document as one HTML page (pictures inline). `xhtml` writes XML-clean markup (for EPUB chapters and XML tools).
#[uniffi::export]
pub fn doc_to_html(doc: DocData, xhtml: bool) -> String {
    html::to_html(&bridge::from_doc(&doc_in(doc).without_hidden()), xhtml)
}

/// Reads an HTML page (headings, paragraphs, lists, tables, pictures with data URLs, links and inline formats).
#[uniffi::export]
pub fn doc_from_html(html_text: String) -> DocData {
    doc_out(bridge::to_doc(&html::from_html(&html_text), None))
}

/// Reads an EPUB 2 or 3 book: its chapters in reading order, with their pictures. A book with DRM, or with no
/// chapter that can be read, gives an error with a sentence for the user.
#[uniffi::export]
pub fn doc_from_epub(bytes: Vec<u8>) -> Result<DocData, CoreError> {
    let d = documents_core::docs::epub_read::read_epub(&bytes).map_err(CoreError::new)?;
    Ok(doc_out(bridge::to_doc(&d, None)))
}

/// The document as an EPUB 3 book (chapters at each Heading 1). `modified_utc` is "YYYY-MM-DDThh:mm:ssZ".
#[uniffi::export]
pub fn doc_to_epub(doc: DocData, title: String, language: String, id: String, modified_utc: String) -> Result<Vec<u8>, CoreError> {
    epub::write_epub(&bridge::from_doc(&doc_in(doc).without_hidden()), &title, &language, &id, &modified_utc)
        .map_err(CoreError::new)
}

/// The result of a comparison: the revised document with the differences as tracked changes, and counts.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocComparison {
    pub doc: DocData,
    pub insertions: u32,
    pub deletions: u32,
    pub changed_paragraphs: u32,
}

/// Compares two documents. The result is `revised` with inserted text marked as insertions and removed text as deletions,
/// ready to accept or reject change by change. Looks and page setup come from `revised`.
#[uniffi::export]
pub fn doc_compare(original: DocData, revised: DocData, author: String) -> DocComparison {
    let base = doc_in(revised);
    let r = compare::compare(&bridge::from_doc(&doc_in(original)), &bridge::from_doc(&base), &author);
    let mut out = bridge::to_doc(&r.doc, Some(&base));
    out.rev_author = author;
    DocComparison {
        doc: doc_out(out),
        insertions: r.insertions,
        deletions: r.deletions,
        changed_paragraphs: r.changed_paragraphs,
    }
}

/// A possible grammar or typing problem in a text. `start` and `end` count UTF-16 units (as Kotlin and Swift strings do).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct GrammarIssue {
    pub start: u32,
    pub end: u32,
    /// A stable id, such as "a_an", for a translated message.
    pub rule: String,
    pub message: String,
    pub suggestions: Vec<String>,
}

/// Grammar and typing checks for one paragraph's text. `language` is a code such as "en" or "en-GB"; other languages get
/// only the checks that do not depend on a language (repeated words, spaces, brackets and quotes).
#[uniffi::export]
pub fn grammar_check(text: String, language: String) -> Vec<GrammarIssue> {
    grammar::check(&text, &language)
        .into_iter()
        .map(|i| GrammarIssue { start: i.start, end: i.end, rule: i.rule, message: i.message, suggestions: i.suggestions })
        .collect()
}

/// A problem of [`grammar_check_document`], with the number of its paragraph and what a screen shows for it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DocumentGrammarIssue {
    pub paragraph: u32,
    pub issue: GrammarIssue,
    /// The words before the problem, the problem itself, and the words after it.
    pub before: String,
    pub fault: String,
    pub after: String,
    /// The words for the button of each suggestion.
    pub labels: Vec<String>,
}

/// Text of a paragraph that Track Changes marked deleted and that the document still shows. UTF-16 offsets.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct DeletedText {
    pub paragraph: u32,
    pub start: u32,
    pub end: u32,
}

/// Grammar and typing checks for all paragraphs of a document in one call. The text of a paragraph says its language;
/// `language` (that of the app) counts only when the text is too short to tell. `deleted` is the text that Track Changes marked
/// deleted: it is not checked.
#[uniffi::export]
pub fn grammar_check_document(texts: Vec<String>, deleted: Vec<DeletedText>, language: String) -> Vec<DocumentGrammarIssue> {
    let deleted: Vec<_> = deleted.iter().map(|d| grammar::Deleted { paragraph: d.paragraph, start: d.start, end: d.end }).collect();
    grammar::check_tracked(&texts, &deleted, &language)
        .into_iter()
        .map(|(p, i, s)| DocumentGrammarIssue {
            paragraph: p as u32,
            issue: GrammarIssue { start: i.start, end: i.end, rule: i.rule, message: i.message, suggestions: i.suggestions },
            before: s.before,
            fault: s.fault,
            after: s.after,
            labels: s.labels,
        })
        .collect()
}

/// A point of a stroked equation path.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct EquationPoint {
    pub x: f32,
    pub y: f32,
}

/// One thing to draw for an equation. `y` is from the baseline and grows downwards.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum EquationItem {
    /// Text with its baseline at `y`. `error` marks an unknown command (draw it red).
    Glyph { x: f32, y: f32, text: String, size: f32, italic: bool, bold: bool, error: bool },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, width: f32 },
    /// The root sign as an open path.
    Radical { points: Vec<EquationPoint>, width: f32 },
    /// A stretched delimiter or wide accent as an open path.
    Polyline { points: Vec<EquationPoint>, width: f32 },
}

/// A laid-out equation: its box (width, height above and below the baseline) and what to draw.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct EquationLayout {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub items: Vec<EquationItem>,
    /// One line per unknown command.
    pub warnings: Vec<String>,
}

fn points(p: Vec<math::MathPoint>) -> Vec<EquationPoint> {
    p.into_iter().map(|p| EquationPoint { x: p.x, y: p.y }).collect()
}

/// Lays out an equation written in LaTeX at `size` points, with built-in glyph widths.
#[uniffi::export]
pub fn equation_layout(latex: String, size: f32) -> EquationLayout {
    let l = math::layout(&math::parse(&latex), size);
    EquationLayout {
        width: l.width,
        ascent: l.ascent,
        descent: l.descent,
        items: l
            .items
            .into_iter()
            .map(|i| match i {
                math::MathItem::Glyph { x, y, text, size, italic, bold, error } => {
                    EquationItem::Glyph { x, y, text, size, italic, bold, error }
                }
                math::MathItem::Line { x1, y1, x2, y2, width } => EquationItem::Line { x1, y1, x2, y2, width },
                math::MathItem::Radical { points: p, width } => EquationItem::Radical { points: points(p), width },
                math::MathItem::Polyline { points: p, width } => EquationItem::Polyline { points: points(p), width },
            })
            .collect(),
        warnings: l.warnings,
    }
}

/// The equation as Office Math (`m:oMath`) for a .docx paragraph.
#[uniffi::export]
pub fn equation_to_omml(latex: String) -> String {
    math::to_omml(&math::parse(&latex))
}

/// The LaTeX for Office Math read from a .docx (`m:oMath` or `m:oMathPara`).
#[uniffi::export]
pub fn equation_from_omml(xml: String) -> String {
    math::from_omml(&xml)
}

/// The equation as MathML (for HTML and EPUB).
#[uniffi::export]
pub fn equation_to_mathml(latex: String) -> String {
    math::to_mathml(&math::parse(&latex))
}

/// The equation as plain Unicode text ("x² + y² = r²"), for TXT export and screen readers.
#[uniffi::export]
pub fn equation_text(latex: String) -> String {
    math::to_linear_text(&math::parse(&latex))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_of(text: &str) -> DocData {
        doc_from_html(format!("<h1>Title</h1><p>{text}</p>"))
    }

    #[test]
    fn html_both_ways() {
        let d = doc_of("Hello <b>world</b>");
        assert_eq!(d.paras.len(), 2);
        assert_eq!(d.paras[0].style, documents_core::doc::PStyle::H1.index());
        assert!(d.paras[1].runs.iter().any(|r| r.b && r.text == "world"));
        assert!(doc_to_html(d, false).contains("<h1"));
    }

    #[test]
    fn epub_is_a_zip() {
        let b = doc_to_epub(doc_of("x"), "Book".into(), "en".into(), "urn:uuid:1".into(), "2026-12-17T00:00:00Z".into()).unwrap();
        assert_eq!(&b[..2], b"PK");
    }

    #[test]
    fn compare_marks_changes() {
        let c = doc_compare(doc_of("The quick fox"), doc_of("The slow fox"), "Ana".into());
        assert_eq!((c.insertions, c.deletions), (1, 1));
        assert_eq!(c.doc.rev_author, "Ana");
        let runs = &c.doc.paras[1].runs;
        assert!(runs.iter().any(|r| r.rev == 2 && r.text.contains("quick")));
        assert!(runs.iter().any(|r| r.rev == 1 && r.text.contains("slow")));
    }

    #[test]
    fn thesaurus_by_meaning() {
        let l = thesaurus_lookup("Bought".into());
        assert!(l.iter().any(|s| s.kind == 1 && s.words.contains(&"Purchased".to_string())));
        assert_eq!(thesaurus_word_at("a big day".into(), 3, 3), vec![2, 5]);
        assert_eq!(thesaurus_replace("a big day".into(), 2, 5, "enormous".into()), TextChange { start: 0, end: 5, text: "an enormous".into() });
    }

    #[test]
    fn grammar_and_equations() {
        assert!(grammar_check("This is a apple.".into(), "en".into()).iter().any(|i| i.rule == "a_an"));
        let d = grammar_check_document(vec!["All is well.".into(), "He go home.".into()], vec![], "en".into());
        assert_eq!((d.len(), d[0].paragraph, d[0].issue.suggestions[0].as_str()), (1, 1, "goes"));
        assert_eq!((d[0].before.as_str(), d[0].fault.as_str(), d[0].after.as_str()), ("He ", "go", " home."));
        assert_eq!(equation_text("x^2+y^2".into()), "x² + y²");
        let latex = r"\frac{a}{b}".to_string();
        assert_eq!(equation_from_omml(equation_to_omml(latex.clone())), r"\frac{a}{b}");
        assert!(equation_to_mathml(latex.clone()).contains("<mfrac>"));
        let l = equation_layout(latex, 12.0);
        assert!(l.width > 0.0 && l.items.iter().any(|i| matches!(i, EquationItem::Line { .. })));
    }
}

/// Offline thesaurus: words with the same meaning in one list, for a small menu. [`thesaurus_lookup`] gives them by meaning.
#[uniffi::export]
pub fn synonyms(word: String) -> Vec<String> {
    thesaurus::synonyms(&word)
}

/// Words for one meaning of a word.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct ThesaurusSense {
    /// 0 noun, 1 verb, 2 adjective, 3 adverb.
    pub kind: u8,
    /// The meaning in a few words, or empty.
    pub meaning: String,
    pub words: Vec<String>,
}

/// The words for each meaning of `word`, the most common meaning first, with the ending and the capital letters of `word`:
/// "Bought" gives "Purchased". Empty when the word is not known.
#[uniffi::export]
pub fn thesaurus_lookup(word: String) -> Vec<ThesaurusSense> {
    thesaurus::lookup(&word).into_iter().map(|s| ThesaurusSense { kind: s.kind as u8, meaning: s.meaning, words: s.words }).collect()
}

/// The start and the end of the word that a person asks about: the selection without the spaces and signs at its ends, or
/// the word at the caret. All places are UTF-16 units.
#[uniffi::export]
pub fn thesaurus_word_at(text: String, start: u32, end: u32) -> Vec<u32> {
    let (a, b) = thesaurus::word_at(&text, start, end);
    vec![a, b]
}

/// A change in a text: put `text` in the place from `start` to `end` (UTF-16 units).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct TextChange {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

/// The change that puts `with` in the place of a word. "a" or "an" before the word changes too, when it must.
#[uniffi::export]
pub fn thesaurus_replace(text: String, start: u32, end: u32, with: String) -> TextChange {
    let c = thesaurus::replace(&text, start, end, &with);
    TextChange { start: c.start, end: c.end, text: c.text }
}
