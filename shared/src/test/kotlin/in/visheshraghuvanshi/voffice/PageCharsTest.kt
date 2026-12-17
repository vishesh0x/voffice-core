package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.NRect
import `in`.visheshraghuvanshi.voffice.core.PageChars
import org.junit.Assert.assertEquals
import org.junit.Test

class PageCharsTest {
    /** "Hello world" on one line, "next" on the line below; each letter is 0.02 wide. */
    private val page: PageChars = run {
        val text = "Hello world\nnext"
        val flat = ArrayList<Float>()
        var x = 0.1f; var top = 0.1f
        for (c in text) {
            when (c) {
                ' ' -> { flat += listOf(-1f, -1f, -1f, -1f); x += 0.01f }
                '\n' -> { flat += listOf(-1f, -1f, -1f, -1f); x = 0.1f; top = 0.2f }
                else -> { flat += listOf(x, top, x + 0.02f, top + 0.03f); x += 0.02f }
            }
        }
        PageChars.of(text, flat)
    }

    @Test
    fun touchPicksTheNearestLetterAndItsWord() {
        val i = page.nearest(0.11f, 0.11f)
        assertEquals(0, i)
        assertEquals(0..4, page.wordAt(i))
        assertEquals("Hello", page.text(page.wordAt(i)))
        // Below the first line, nearer to the second: "next"
        assertEquals("next", page.text(page.wordAt(page.nearest(0.13f, 0.19f))))
        assertEquals(6..10, page.wordAt(7))
        assertEquals(5..5, page.wordAt(5), "a space is not a word")
    }

    @Test
    fun selectionGivesOneBoxPerLineAndTheText() {
        val boxes = page.lineBoxes(6 until page.size)
        assertEquals(2, boxes.size)
        assertEquals(NRect(0.21f, 0.1f, 0.31f, 0.13f).toString(), boxes[0].round())
        assertEquals("world\nnext", page.text(6 until page.size))
        assertEquals(-1, PageChars.of("", emptyList()).nearest(0.5f, 0.5f))
    }

    private fun NRect.round() = NRect(r(l), r(t), r(this.r), r(b)).toString()
    private fun r(v: Float) = Math.round(v * 100) / 100f
    private fun assertEquals(e: Any, a: Any, msg: String) = org.junit.Assert.assertEquals(msg, e, a)
}
