package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

class TrackChangesTest {
    private fun revs(l: List<Run>) = l.map { it.text to it.rev }

    @Test fun typingIsMarkedInserted() {
        val (r, c) = Runs.editTracked(listOf(Run("Hello world")), "Hello big world", null, 6)
        assertEquals(listOf("Hello " to 0, "big " to 1, "world" to 0), revs(r)); assertEquals(10, c)
    }

    @Test fun backspaceKeepsDeletedText() {
        var runs = listOf(Run("abc"))
        var (r, c) = Runs.editTracked(runs, "ab", null, 3)          // Backspace after c
        assertEquals(listOf("ab" to 0, "c" to 2), revs(r)); assertEquals(2, c)
        val t = Runs.plain(r); runs = r
        val res = Runs.editTracked(runs, t.removeRange(1, 2), null, c)   // Backspace again removes b
        assertEquals(listOf("a" to 0, "bc" to 2), revs(res.first)); assertEquals(1, res.second)
    }

    @Test fun deletingOwnInsertionRemovesIt() {
        val (r, _) = Runs.editTracked(listOf(Run("ab"), Run("XY", rev = 1)), "abX", null, 4)
        assertEquals(listOf("ab" to 0, "X" to 1), revs(r))
    }

    @Test fun replacingSelection() {
        val (r, c) = Runs.editTracked(listOf(Run("the cat sat")), "the dog sat", null, 7)
        assertEquals("the catdog sat", Runs.plain(r)); assertEquals(listOf("the " to 0, "cat" to 2, "dog" to 1, " sat" to 0), revs(r)); assertEquals(10, c)
    }

    @Test fun acceptAndReject() {
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("keep "), Run("old", rev = 2), Run("new", rev = 1)))))
        assertTrue(m.hasRevisions)
        assertEquals("keep new", m.accepted().paras[0].text)
        val r = DocModel(listOf(Para(PStyle.BODY, m.paras[0].runs))); r.resolveChanges(false); assertEquals("keep old", r.paras[0].text)
        m.resolveChanges(true); assertEquals("keep new", m.paras[0].text); assertFalse(m.hasRevisions)
    }

    @Test fun docxRoundTrip() {
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("keep "), Run("old", b = true, rev = 2), Run("new", rev = 1), Run(" end"))))).also { it.revAuthor = "Asha" }
        val out = ByteArrayOutputStream(); Docx.write(m, out)
        java.io.File("build/tracked.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        val xml = String(readZip(ByteArrayInputStream(out.toByteArray()))["word/document.xml"]!!)
        assertTrue(xml, "<w:del " in xml && "<w:delText" in xml && "<w:ins " in xml && "w:author=\"Asha\"" in xml)
        val kept = Docx.read(ByteArrayInputStream(out.toByteArray()), keepChanges = true)
        assertEquals(listOf("keep " to 0, "old" to 2, "new" to 1, " end" to 0), revs(kept.paras[0].runs))
        assertTrue(kept.paras[0].runs[1].b); assertEquals("Asha", kept.revAuthor)
        assertEquals("keep new end", Docx.read(ByteArrayInputStream(out.toByteArray())).paras[0].text)
        assertEquals("keep old end", Docx.read(ByteArrayInputStream(out.toByteArray()), rejectChanges = true).paras[0].text)
        // Other formats get the accepted text.
        val odt = ByteArrayOutputStream(); Formats.writeDoc(kept, "x.odt", odt)
        assertEquals("keep new end", Odf.readOdt(ByteArrayInputStream(odt.toByteArray())).paras[0].text)
    }
}
