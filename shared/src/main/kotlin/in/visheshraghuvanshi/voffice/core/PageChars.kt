package `in`.visheshraghuvanshi.voffice.core

import documents.core.pageCharsLineBoxes
import documents.core.pageCharsNearest
import documents.core.pageCharsWordAt

/**
 * The characters of one PDF page in reading order, for selecting text: [cps] are Unicode code points and [boxes] their boxes on the
 * page as displayed (0..1, origin top left), null for the spaces and line breaks that the reader inferred from gaps.
 *
 * The selection geometry lives in the Rust core (`rust/core/src/logic.rs`); this class holds the page data.
 */
class PageChars(val cps: IntArray, val boxes: Array<NRect?>) {
    val size: Int get() = cps.size

    private val flat: List<Float> by lazy {
        boxes.flatMap { b -> if (b == null) listOf(-1f, -1f, -1f, -1f) else listOf(b.l, b.t, b.r, b.b) }
    }

    /** The character whose box is nearest to (x, y) (0 inside a box); -1 when the page has no text. */
    fun nearest(x: Float, y: Float): Int = pageCharsNearest(cps.toList(), flat, x, y)

    /** The word around character [i] (letters, digits, marks, apostrophes and hyphens); just [i] when it is not part of a word. */
    fun wordAt(i: Int): IntRange {
        val w = pageCharsWordAt(cps.toList(), flat, i)
        return if (w.size < 2) IntRange.EMPTY else w[0]..w[1]
    }

    /** The text of [range], with line breaks where the lines end. */
    fun text(range: IntRange): String {
        val sb = StringBuilder()
        for (i in range) if (i in cps.indices) sb.appendCodePoint(cps[i])
        return sb.toString().trim()
    }

    /** One box per line of [range]: the boxes of its characters joined, split at line breaks (as the Rust core does for search). */
    fun lineBoxes(range: IntRange): List<NRect> {
        if (range.isEmpty()) return emptyList()
        val flatBoxes = pageCharsLineBoxes(cps.toList(), flat, range.first, range.last)
        return flatBoxes.chunked(4).map { NRect(it[0], it[1], it[2], it[3]) }
    }

    companion object {
        /** From the Rust core's form: [text] and four numbers per code point, -1 where there is no box. */
        fun of(text: String, flat: List<Float>): PageChars {
            val cps = text.codePoints().toArray()
            val boxes = Array(cps.size) { i ->
                val k = i * 4
                if (k + 3 >= flat.size || flat[k] < 0f) null else NRect(flat[k], flat[k + 1], flat[k + 2], flat[k + 3])
            }
            return PageChars(cps, boxes)
        }
    }
}

/** A text markup annotation to draw over a page: [kind] is Highlight, Underline, StrikeOut or Squiggly; [rgb] 0xRRGGBB. */
data class PdfMarkup(val page: Int, val index: Int, val kind: String, val rgb: Int, val boxes: List<NRect>)
