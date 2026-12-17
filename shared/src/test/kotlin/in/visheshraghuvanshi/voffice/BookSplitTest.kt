package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.BookSplit
import `in`.visheshraghuvanshi.voffice.core.Pt
import org.junit.Assert.assertEquals
import org.junit.Test

class BookSplitTest {
    @Test fun findsTheSpineShadow() {
        val cols = FloatArray(400) { i -> if (i in 212..222) 0.55f else if (i % 37 == 0) 0.7f else 0.9f }
        assertEquals(217.5f / 400, BookSplit.gutter(cols), 0.01f)
    }

    @Test fun noShadowSplitsInTheMiddle() {
        assertEquals(0.5f, BookSplit.gutter(FloatArray(300) { 0.9f }), 0.001f)
        // a dark column far from the middle is not a spine
        assertEquals(0.5f, BookSplit.gutter(FloatArray(300) { i -> if (i in 20..30) 0.3f else 0.9f }), 0.001f)
    }

    @Test fun halvesShareTheCut() {
        val c = listOf(Pt(0.1f, 0.1f), Pt(0.9f, 0.2f), Pt(0.9f, 0.8f), Pt(0.1f, 0.9f))
        val (l, r) = BookSplit.halves(c, 0.5f)
        fun near(a: Pt, b: Pt) { assertEquals(a.x, b.x, 1e-5f); assertEquals(a.y, b.y, 1e-5f) }
        near(Pt(0.5f, 0.15f), l[1]); near(Pt(0.5f, 0.85f), l[2])
        assertEquals(l[1], r[0]); assertEquals(l[2], r[3])
        assertEquals(c[0], l[0]); assertEquals(c[2], r[2])
    }
}
