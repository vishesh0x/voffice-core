package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.BatchGate
import `in`.visheshraghuvanshi.voffice.core.Pt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BatchGateTest {
    private val quad = listOf(Pt(0.1f, 0.1f), Pt(0.9f, 0.1f), Pt(0.9f, 0.9f), Pt(0.1f, 0.9f))
    private fun plane(w: Int, h: Int, f: (Int, Int) -> Int) = ByteArray(w * h) { f(it % w, it / w).toByte() }

    @Test fun samePageIsNotTakenTwice() {
        val g = BatchGate(); val look = FloatArray(64) { 0.8f }
        assertTrue(g.onFrame(quad, look))
        g.onShot(quad, look)
        assertTrue(g.waiting)
        val shaken = quad.map { Pt(it.x + 0.01f, it.y - 0.01f) }
        assertFalse(g.onFrame(shaken, FloatArray(64) { 0.81f }))
        assertTrue(g.waiting)
    }

    @Test fun aTurnedPageOrANewPlaceOrNoPageLetsItGo() {
        val g = BatchGate(); val look = FloatArray(64) { 0.8f }
        g.onShot(quad, look)
        assertTrue("new content", g.onFrame(quad, FloatArray(64) { if (it < 32) 0.6f else 0.8f }))
        g.onShot(quad, look)
        assertTrue("moved", g.onFrame(quad.map { Pt(it.x + 0.15f, it.y) }, look))
        g.onShot(quad, look); g.onPageGone()
        assertFalse(g.waiting)
    }

    @Test fun lookSeesWhereTheLightIs() {
        val (w, h) = 320 to 240
        val left = BatchGate.look(plane(w, h) { x, _ -> if (x < w / 2) 230 else 20 }, w, h, w)
        assertEquals(230 / 255f, left[0], 0.01f); assertEquals(20 / 255f, left[7], 0.01f)
        val same = BatchGate.look(plane(w, h) { x, _ -> if (x < w / 2) 230 else 20 }, w, h, w)
        assertEquals(0f, BatchGate.difference(left, same), 1e-6f)
        val text = BatchGate.look(plane(w, h) { x, y -> if (x < w / 2 && y % 6 < 2) 40 else if (x < w / 2) 230 else 20 }, w, h, w)
        assertTrue(BatchGate.difference(left, text) > BatchGate.CHANGED)
    }
}
