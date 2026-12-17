package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Find options, replacing one match, and change case: formatting stays on the same characters. */
class DocToolsTest {
    private fun doc(vararg t: String) = DocModel(t.map { Para(PStyle.BODY, it) })

    @Test fun findOptions() {
        val d = doc("Cat catalog CAT cat.", "concat cat")
        assertEquals(6, d.countMatches("cat"))
        assertEquals(4, d.countMatches("cat", matchCase = true))
        assertEquals(4, d.countMatches("cat", wholeWords = true))
        assertEquals(2, d.countMatches("cat", matchCase = true, wholeWords = true))
        assertEquals(listOf(Triple(0, 16, 19), Triple(1, 7, 10)), d.matches("cat", matchCase = true, wholeWords = true))
        // Whole words work in Devanagari too (vowel signs are part of the word).
        assertEquals(1, doc("किताब कि किताबें").countMatches("कि", wholeWords = true))
    }

    @Test fun replaceOneKeepsFormatting() {
        val p = Para(PStyle.BODY, listOf(Run("Hello "), Run("world", b = true), Run(" world")))
        val d = DocModel(listOf(p))
        val (pi, s, e) = d.matches("world", wholeWords = true).first()
        d.replaceAt(pi, s, e, "there")
        assertEquals("Hello there world", p.text)
        assertTrue("replaced text keeps bold", Runs.slice(p.runs, 6, 11).all { it.b })
        assertEquals(1, d.replaceAll("WORLD", "all"))
        assertEquals("Hello there all", p.text)
    }

    @Test fun changeCase() {
        assertEquals("HELLO WORLD", TextCase.UPPER.apply("hello world"))
        assertEquals("Hello World Of O’neil", TextCase.TITLE.apply("hello world of o’neil"))
        assertEquals("First one. Second one! Third?", TextCase.SENTENCE.apply("FIRST ONE. SECOND ONE! THIRD?"))
        assertEquals("hELLO", TextCase.TOGGLE.apply("Hello"))
        val runs = listOf(Run("make "), Run("this", i = true), Run(" loud"))
        val out = TextCase.change(runs, 5, 14, TextCase.UPPER)
        assertEquals("make THIS LOUD", Runs.plain(out))
        assertTrue(Runs.slice(out, 5, 9).all { it.i }); assertTrue(Runs.slice(out, 9, 14).none { it.i })
        assertEquals(5 until 9, TextCase.wordAt("make this loud", 7))
        // Sentence case of a range looks at the text before it.
        assertEquals("Done. Next", Runs.plain(TextCase.change(listOf(Run("done. NEXT")), 6, 10, TextCase.SENTENCE)).let { "Done. " + it.substring(6) })
    }
}
