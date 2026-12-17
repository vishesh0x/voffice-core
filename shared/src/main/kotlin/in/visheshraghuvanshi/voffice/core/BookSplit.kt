package `in`.visheshraghuvanshi.voffice.core

import documents.core.bookGutter
import documents.core.bookHalves

/**
 * Book mode: one photo of an open book becomes its left and right pages. The split goes through the gutter, the darkest column
 * (the shadow of the spine) in the middle fifth of the page; with no clear shadow, through the middle.
 *
 * Implemented in the Rust core (`rust/core/src/logic.rs`).
 */
object BookSplit {
    /** Where to split, 0..1 across the page, from the mean brightness of each column of the cropped page (left to right). */
    fun gutter(columns: FloatArray): Float = bookGutter(columns.toList())

    /** The crop of each half: [corners] (TL, TR, BR, BL, 0..1 of the photo) cut along the line [t] across the top and bottom edges. */
    fun halves(corners: List<Pt>, t: Float): Pair<List<Pt>, List<Pt>> {
        val flat = bookHalves(corners.flatMap { listOf(it.x, it.y) }, t)
        fun quad(at: Int) = (0 until 4).map { Pt(flat[at + it * 2], flat[at + it * 2 + 1]) }
        return quad(0) to quad(8)
    }
}
