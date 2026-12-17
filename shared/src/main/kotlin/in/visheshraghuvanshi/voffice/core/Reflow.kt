package `in`.visheshraghuvanshi.voffice.core

import documents.core.reflowParagraphs

/**
 * Text of a PDF page as paragraphs for the reading view, where the text wraps to the screen and not to the printed line: lines of a
 * paragraph are joined, words broken with a hyphen at a line end are put back together.
 *
 * Implemented in the Rust core (`rust/core/src/logic.rs`).
 */
object Reflow {
    fun paragraphs(pageText: String): List<String> = reflowParagraphs(pageText)
}
