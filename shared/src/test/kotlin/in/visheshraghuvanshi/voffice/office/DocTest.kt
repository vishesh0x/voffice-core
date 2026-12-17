package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class DocTest {
    @Test fun toggleBoldOnMiddleSplitsRuns() {
        val r = Runs.toggle(listOf(Run("hello")), 1, 3, 0)
        assertEquals(listOf(Run("h"), Run("el", b = true), Run("lo")), r)
        assertEquals("hello", Runs.plain(r))
    }

    @Test fun toggleTwiceRestoresAndMerges() {
        val once = Runs.toggle(listOf(Run("hello")), 1, 3, 0)
        assertEquals(listOf(Run("hello")), Runs.toggle(once, 1, 3, 0))
    }

    @Test fun typingKeepsFormattingOfSurroundingText() {
        val runs = listOf(Run("ab", b = true), Run("cd"))
        val edited = Runs.edit(runs, "abXcd", null)
        assertEquals("abXcd", Runs.plain(edited))
        assertTrue(edited.first().b); assertTrue(edited.first().text.startsWith("ab"))
        assertEquals("cd", edited.last().text); assertFalse(edited.last().b)
    }

    @Test fun deletingTextKeepsRestIntact() {
        val edited = Runs.edit(listOf(Run("abc", b = true), Run("def")), "abef", null)
        assertEquals("abef", Runs.plain(edited))
        assertEquals(listOf(Run("ab", b = true), Run("ef")), edited)
    }

    @Test fun rtfRoundTripKeepsTextAndBold() {
        val model = DocModel(listOf(Para(PStyle.BODY, listOf(Run("Hi ", b = true), Run("there")))))
        val back = Rtf.read(Rtf.write(model))
        assertEquals("Hi there", back.paras.first { it.text.isNotEmpty() }.text)
        assertTrue(back.paras.first { it.text.isNotEmpty() }.runs.first().b)
    }

    @Test fun rtfEscapesSpecialAndUnicodeCharacters() {
        val text = "caf\u00e9 {x} \\ \u4e2d"
        val back = Rtf.read(Rtf.write(DocModel(listOf(Para(PStyle.BODY, text)))))
        assertEquals(text, back.paras.first { it.text.isNotEmpty() }.text)
    }

    @Test fun rtfRejectsOtherContent() {
        try { Rtf.read("just text"); fail("expected IOException") } catch (_: java.io.IOException) {}
    }
}
