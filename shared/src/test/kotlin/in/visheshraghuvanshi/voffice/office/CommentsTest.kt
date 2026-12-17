package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Comments and tracked changes: from python-docx and LibreOffice files, and through saving as docx / odt. */
class CommentsTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")

    @Test fun readsCommentsAndCountsChanges() {
        for (name in listOf("comments.docx", "comments.odt")) {
            val m = Formats.readDoc(File(dir, name).inputStream(), name.substringAfter('.'))
            assertEquals(name, 1, m.comments.size)
            val c = m.comments[0]
            assertEquals(name, "Asha Rao", c.author); assertEquals(name, "Please check the travel line.", c.text)
            assertSame(name, m.paras.first { it.text.startsWith("The budget") }, c.para)
            assertEquals(name, "The budget needs review before Friday.", c.quote)
            assertEquals(name, 2, m.trackedChanges)
            // shown accepted: the insertion is in, the deletion is out
            assertEquals(name, "Second paragraph kept added", m.paras.first { it.text.startsWith("Second") }.text)
        }
    }

    @Test fun rejectingChangesShowsTheOriginal() {
        for (name in listOf("comments.docx", "comments.odt")) {
            val m = Formats.readDoc(File(dir, name).inputStream(), name.substringAfter('.'), rejectChanges = true)
            // LibreOffice stored the .odt's deleted text as "removed" (it dropped the leading space when it converted the sample)
            val expected = if (name.endsWith("odt")) "Second paragraph keptremoved" else "Second paragraph kept removed"
            assertEquals(name, expected, m.paras.first { it.text.startsWith("Second") }.text)
            assertEquals(name, 2, m.trackedChanges)
        }
    }

    @Test fun commentsSurviveSaving() {
        val m = DocModel(listOf(Para(PStyle.BODY, "First."), Para(PStyle.BODY, "Second.")))
        m.comments += Comment("Me", "2026-12-03T09:00:00Z", "Looks good\nbut shorten it", m.paras[1])
        m.comments += Comment("Gone", "", "on a deleted paragraph", Para(PStyle.BODY, "x"))
        for (ext in listOf("docx", "odt")) {
            val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$ext", it) }.toByteArray()
            File("build/outputs").mkdirs(); File("build/outputs/comments-out.$ext").writeBytes(bytes)
            val back = Formats.readDoc(bytes.inputStream(), ext)
            assertEquals(ext, 1, back.comments.size)
            assertEquals(ext, "Looks good\nbut shorten it", back.comments[0].text); assertEquals(ext, "Me", back.comments[0].author)
            assertTrue(ext, back.comments[0].para?.text == "Second.")
        }
    }
}
