package `in`.visheshraghuvanshi.voffice.core

import documents.core.OcrLineRec
import documents.core.scanNameClean
import documents.core.scanNameSuggest

/** File names for scans taken from what the page says, offered next to the date-based default (never used without the user's tap).
 *  Implemented in the Rust core (`rust/core/src/logic.rs`). */
object ScanNames {
    /**
     * A title for a scanned page from its recognised lines: among the first lines that read like words (3 or more letters, at most
     * 8 words, not mostly digits), the one in the largest type, as titles usually are. Null when no line qualifies.
     */
    fun suggest(lines: List<OcrLine>): String? =
        scanNameSuggest(lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) })

    /** Characters a file name cannot hold or that read as noise are dropped; runs of spaces become one. */
    fun clean(s: String): String = scanNameClean(s)
}
