package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream

/** Every template builds, has no formula errors, and saves to every format and opens again. */
class TemplatesTest {
    private val errors = Regex("^#[A-Z/0!?]+[!?]?$|^#CIRC!$")

    @Test fun documents() {
        for (id in Templates.docIds) {
            val m = Templates.doc(id)
            assertTrue(id, m.paras.isNotEmpty())
            for (ext in listOf("docx", "odt", "rtf", "md")) {
                val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$ext", it) }.toByteArray()
                val back = Formats.readDoc(bytes.inputStream(), ext)
                if (id != "blank") assertTrue("$id.$ext keeps text", back.paras.any { it.text.isNotBlank() })
            }
        }
        assertEquals(2, Templates.doc("meeting").paras.count { it.table != null })
    }

    @Test fun sheets() {
        for (id in Templates.sheetIds) {
            val wb = Templates.sheet(id); val s = wb.sheets[0]
            for (k in s.cells.keys) {
                val r = (k shr 20).toInt(); val c = (k and 0xFFFFF).toInt()
                assertFalse("$id ${refName(r, c)} = ${s.raw(r, c)} -> ${s.display(r, c)}", errors.matches(s.display(r, c)))
            }
            for (ext in listOf("xlsx", "ods")) {
                val bytes = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.$ext", it) }.toByteArray()
                assertEquals("$id.$ext", s.cells.size, Formats.readSheet(bytes.inputStream(), ext).sheets[0].cells.size)
            }
        }
        val budget = Templates.sheet("budget").sheets[0]
        assertEquals("65000", budget.display(5, 1)); assertEquals("52500", budget.display(15, 1))
        assertEquals("left over = income - actual spending (none yet)", "65,000.00", budget.shown(17, 1))
        val inv = Templates.sheet("invoice").sheets[0]
        assertEquals("55800", inv.display(16, 3)); assertEquals("65844", inv.display(19, 3))
        val g = Templates.sheet("grades").sheets[0]
        assertEquals("B", g.display(1, 5)); assertEquals("Fail", g.display(5, 6)); assertEquals("4", g.display(9, 1))
        assertEquals("710", Templates.sheet("expenses").sheets[0].display(17, 2))
    }

    @Test fun presentations() {
        for (id in Templates.deckIds) {
            val (outline, theme) = Templates.deck(id)
            val deck = outlineToDeck(outline, BThemes[theme])
            assertEquals(id, outline.size, deck.slides.size)
            val bytes = ByteArrayOutputStream().also { Pptx.write(deck, it) }.toByteArray()
            assertEquals("$id reopens", outline.size, PptxDoc(readZip(bytes.inputStream())).deck().slides.size)
        }
    }
}
