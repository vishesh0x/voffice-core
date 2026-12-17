package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream

/** Character formatting from the format bar survives a save and reopen in every word-processing format that can hold it. */
class CharFormatTest {
    private val yellow = 0xFFFFFF00.toInt(); private val red = 0xFFC00000.toInt()
    private fun model() = DocModel(listOf(
        Para(PStyle.BODY, listOf(Run("Plain "), Run("big red", size = 18f, color = red), Run(" "), Run("marked", hl = yellow), Run(" H"),
            Run("2", va = 2), Run("O and x"), Run("2", va = 1), Run(" "), Run("gone", strike = true), Run(" "), Run("Georgia", font = "Georgia"))),
        Para(PStyle.BODY, listOf(Run("See "), Run("the site", u = true, color = 0xFF1155CC.toInt(), link = "https://example.com/a?b=1&c=2"), Run(" now.")))))

    private fun round(ext: String): DocModel {
        val bo = ByteArrayOutputStream(); Formats.writeDoc(model(), "x.$ext", bo)
        java.io.File("build/char-format").apply { mkdirs() }.resolve("charformat.$ext").writeBytes(bo.toByteArray())   // for a LibreOffice check
        return Formats.readDoc(bo.toByteArray().inputStream(), ext)
    }
    private fun run(m: DocModel, text: String) = m.paras.flatMap { it.runs }.first { it.text == text }

    @Test fun docxOdtRtfKeepEverything() {
        for (ext in listOf("docx", "odt", "rtf")) {
            val m = round(ext)
            assertEquals(ext, "Plain big red marked H2O and x2 gone Georgia", m.paras[0].text)
            assertEquals("$ext size", 18f, run(m, "big red").size); assertEquals("$ext colour", red, run(m, "big red").color)
            assertEquals("$ext highlight", yellow, run(m, "marked").hl)
            val twos = m.paras[0].runs.filter { it.text == "2" }.map { it.va }
            assertEquals("$ext sub / super", listOf(2, 1), twos)
            assertTrue("$ext strike", run(m, "gone").strike)
            assertEquals("$ext font", "Georgia", run(m, "Georgia").font)
            assertEquals("$ext link", "https://example.com/a?b=1&c=2", run(m, "the site").link)
            assertEquals("$ext link ends", null, run(m, " now.").link)
        }
    }

    @Test fun markdownKeepsLinksAndStrike() {
        val m = round("md")
        assertTrue(run(m, "gone").strike)
        assertEquals("https://example.com/a?b=1&c=2", run(m, "the site").link)
        assertEquals("See the site now.", m.paras.last().text)
    }

    @Test fun formatAppliesToSelectionOrArmsIt() {
        val p = Para(PStyle.BODY, "Hello world")
        p.sel = androidx.compose.ui.text.TextRange(6, 11); p.format { it.copy(hl = yellow) }
        assertEquals(listOf("Hello " to 0, "world" to yellow), p.runs.map { it.text to it.hl })
        p.sel = androidx.compose.ui.text.TextRange(11); p.format { it.copy(va = 1) }
        p.runs = Runs.edit(p.runs, "Hello world2", p.pending)
        assertEquals(1, p.runs.last().va)
        p.sel = androidx.compose.ui.text.TextRange(0, 12); p.format { it.plainFmt() }
        assertTrue(p.runs.none { it.formatted })
    }
}
