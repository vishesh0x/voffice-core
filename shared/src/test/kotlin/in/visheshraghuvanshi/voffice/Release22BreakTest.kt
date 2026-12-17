package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.BatchGate
import `in`.visheshraghuvanshi.voffice.core.BookSplit
import `in`.visheshraghuvanshi.voffice.core.BusinessCard
import `in`.visheshraghuvanshi.voffice.core.OcrLine
import `in`.visheshraghuvanshi.voffice.core.PageChars
import `in`.visheshraghuvanshi.voffice.core.Pt
import `in`.visheshraghuvanshi.voffice.core.Reflow
import `in`.visheshraghuvanshi.voffice.core.ScanNames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Worst cases for the 2.1 / 2.2 scanner, reading view and text selection logic. */
class Release22BreakTest {
    private fun line(text: String, h: Int = 20, y: Int = 0) = OcrLine(text, 0, y, 300, y + h)

    @Test fun businessCardWithoutWwwStillFindsTheWebsite() {
        val c = BusinessCard.parse(listOf(line("Ravi Kumar", 40), line("ravi@acme.in"), line("acme.in/contact")))
        assertEquals("ravi@acme.in", c.emails.single())
        assertEquals("acme.in/contact", c.website)
        assertEquals("Ravi Kumar", c.name)
        // Initials and abbreviations with dots are not websites.
        assertNull(BusinessCard.parse(listOf(line("A.K. Sharma", 40), line("Pvt.Ltd"), line("No.12, M.G. Road"))).website)
    }

    @Test fun businessCardSurvivesHostileLines() {
        val lines = listOf(line(""), line("   "), line("😀😀😀"), line("x".repeat(5000)), line("+".repeat(40)), line("0".repeat(40)),
            line("नमस्ते राम कुमार", 40), line("@@@.com"), line("a@b"))
        val c = BusinessCard.parse(lines)
        assertTrue(c.phones.all { p -> p.count(Char::isDigit) in 7..15 })
        assertTrue(c.emails.isEmpty())
        assertTrue(BusinessCard.parse(emptyList()).isEmpty)
    }

    @Test fun scanNameOfHostileLines() {
        assertNull(ScanNames.suggest(emptyList()))
        assertNull(ScanNames.suggest(listOf(line("12345 6789"), line("!!!"), line("😀😀"))))
        val long = ScanNames.suggest(listOf(line("Invoice " + "verylongword".repeat(20), 40)))
        assertTrue(long!!.length <= 48)
        assertEquals("Report Q3 draft", ScanNames.suggest(listOf(line("Report: Q3/<draft>?", 40))))
        val hindi = ScanNames.suggest(listOf(line("वार्षिक रिपोर्ट", 40)))
        assertEquals("वार्षिक रिपोर्ट", hindi)
        assertFalse(ScanNames.clean("a\u0000b\nc/d").any { it.isISOControl() || it == '/' })
    }

    @Test fun bookSplitOnFlatAndTinyInput() {
        assertEquals(0.5f, BookSplit.gutter(FloatArray(0)))
        assertEquals(0.5f, BookSplit.gutter(FloatArray(5) { 0.3f }))
        assertEquals(0.5f, BookSplit.gutter(FloatArray(400) { 0.9f }))      // no shadow: middle
        assertEquals(0.5f, BookSplit.gutter(FloatArray(400) { 0f }))        // all black: middle, no division by zero
        val nan = BookSplit.gutter(FloatArray(400) { if (it == 200) Float.NaN else 0.8f })
        assertTrue(nan in 0.4f..0.6f)
        val withSpine = FloatArray(400) { if (it in 238..242) 0.2f else 0.9f }
        assertEquals(0.6f, BookSplit.gutter(withSpine), 0.01f)
        val (l, r) = BookSplit.halves(listOf(Pt(0f, 0f), Pt(1f, 0f), Pt(1f, 1f), Pt(0f, 1f)), 0.5f)
        assertEquals(Pt(0.5f, 0f), l[1]); assertEquals(Pt(0.5f, 0f), r[0])
    }

    @Test fun batchGateWaitsThenLetsTheNextPageThrough() {
        val g = BatchGate()
        val q = listOf(Pt(.1f, .1f), Pt(.9f, .1f), Pt(.9f, .9f), Pt(.1f, .9f))
        val look = FloatArray(64) { 0.5f }
        assertTrue(g.onFrame(q, look))
        g.onShot(q, look)
        assertTrue(g.waiting)
        assertFalse(g.onFrame(q, look))                                    // same page, same place
        assertTrue(g.onFrame(q, FloatArray(64) { 0.9f }))                  // new content
        assertFalse(g.waiting)
        g.onShot(q, look)
        assertTrue(g.onFrame(q.map { Pt(it.x + 0.2f, it.y) }, look))     // moved
        g.onShot(q, look)
        assertTrue(g.onFrame(q, FloatArray(10)))                           // a look of another size counts as changed, not a crash
        assertEquals(1f, BatchGate.difference(FloatArray(0), FloatArray(0)))
    }

    @Test fun batchGateLookOfOddFrames() {
        assertEquals(64, BatchGate.look(ByteArray(0), 0, 0, 0).size)
        assertEquals(64, BatchGate.look(ByteArray(3), 1, 3, 1).size)
        val short = BatchGate.look(ByteArray(10) { -1 }, 100, 100, 100)    // buffer shorter than the frame says
        assertTrue(short.all { it in 0f..1f })
    }

    @Test fun reflowOfHostileText() {
        assertTrue(Reflow.paragraphs("").isEmpty())
        assertTrue(Reflow.paragraphs("\n\n   \n").isEmpty())
        assertEquals(listOf("-"), Reflow.paragraphs("-"))
        assertEquals(listOf("example text."), Reflow.paragraphs("exam-\nple text."))
        assertEquals(listOf("A-", "B"), Reflow.paragraphs("A-\n\nB"))
        val many = Reflow.paragraphs((1..2000).joinToString("\n") { "line $it of a long page that goes on" })
        assertEquals(2000, many.joinToString(" ").split("line ").size - 1)
        assertEquals(3, Reflow.paragraphs("Intro:\n• one\n• two").size)
    }

    @Test fun pageCharsOnEmptyAndShortBoxLists() {
        val empty = PageChars.of("", emptyList())
        assertEquals(-1, empty.nearest(0.5f, 0.5f))
        assertEquals(IntRange.EMPTY, empty.wordAt(0))
        assertEquals("", empty.text(0..10))
        assertTrue(empty.lineBoxes(0..10).isEmpty())
        // Fewer numbers than characters: the extra characters have no box and are skipped, not a crash.
        val p = PageChars.of("hello world", listOf(0f, 0f, .1f, .1f, .1f, 0f, .2f, .1f))
        assertEquals(0, p.nearest(0f, 0f))
        assertEquals(0..1, p.wordAt(0))
        assertEquals("hello world", p.text(-5..500))
        // Emoji and other characters outside the BMP are one code point each.
        val e = PageChars.of("a😀b", List(12) { 0.1f })
        assertEquals(3, e.size)
        assertEquals("a😀b", e.text(0..2))
    }
}
