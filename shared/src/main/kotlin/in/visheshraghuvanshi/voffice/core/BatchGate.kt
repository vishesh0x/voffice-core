package `in`.visheshraghuvanshi.voffice.core

import documents.core.batchDifference
import documents.core.batchGateFrame
import documents.core.batchLook

/**
 * Smart batch scanning: after Auto takes a page, it waits until the next page is there before it can take another, so a page that
 * stays under the camera is not taken twice. The next page is there when the page leaves the frame, moves to a new place, or
 * what the camera sees changes (a turned book page, a new sheet put on the same spot).
 *
 * The decision logic lives in the Rust core (`rust/core/src/logic.rs`); this class only holds the state.
 */
class BatchGate {
    private var shotQuad: List<Pt>? = null
    private var shotLook: FloatArray? = null

    /** True while Auto waits for a new page. */
    val waiting get() = shotQuad != null

    fun onShot(quad: List<Pt>, look: FloatArray) { shotQuad = quad; shotLook = look }

    /** No page in the frame for a moment: the page was taken away. */
    fun onPageGone() { shotQuad = null; shotLook = null }

    /** A frame with the page at [quad]; returns true when Auto may count towards the next shot. */
    fun onFrame(quad: List<Pt>, look: FloatArray): Boolean {
        val q = shotQuad ?: return true
        val may = batchGateFrame(q.flat(), shotLook?.toList() ?: emptyList(), quad.flat(), look.toList())
        if (may) onPageGone()
        return may
    }

    companion object {
        /** Average corner move (share of the frame) that counts as a new place. */
        const val MOVED = 0.08
        /** Mean change of the cell brightness (0..1) that counts as new content. */
        const val CHANGED = 0.05f
        const val GRID = 8

        fun difference(a: FloatArray, b: FloatArray): Float = batchDifference(a.toList(), b.toList())

        /**
         * What the camera sees, in short: the mean brightness (0..1) of [GRID] x [GRID] cells of a Y plane, from a sparse sample so it is
         * cheap on every analysed frame. Taken over the whole frame, so it does not depend on the rotation.
         */
        fun look(y: ByteArray, w: Int, h: Int, rowStride: Int): FloatArray =
            batchLook(y, w, h, rowStride).toFloatArray()
    }
}

private fun List<Pt>.flat(): List<Float> = flatMap { listOf(it.x, it.y) }
