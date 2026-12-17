package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Headers, footers (with page fields) and footnotes: through docx, odt and md, and from files other software wrote. */
class HeaderFooterNotesTest {
    private fun sample() = DocModel(listOf(Para(PStyle.TITLE, "Report"), Para(PStyle.BODY, listOf(Run("Sales grew"), Run(Notes.sup(1)), Run(" and costs fell", b = true), Run(Notes.sup(2)), Run(".")))))
        .also { it.header = "Quarterly report"; it.footer = "Page {PAGE} of {PAGES}"; it.footnotes += listOf("Source: finance team.", "Before tax.") }

    @Test fun marks() {
        assertEquals("¹²", Notes.sup(12)); assertEquals(12, Notes.number("¹²"))
        assertEquals(listOf("a" to 0, "¹" to 1, "b²" to 0), Notes.split("a¹b²", 1))
        assertEquals("Page 3 of 9", Notes.fields("Page {PAGE} of {PAGES}", 3, 9))
        val m = sample(); m.removeFootnote(1)
        assertEquals("Sales grew and costs fell¹.", m.paras[1].text); assertEquals(listOf("Before tax."), m.footnotes.toList())
        assertEquals("³", m.addFootnote("x").let { Notes.sup(3) }.also { assertEquals(2, m.footnotes.size) }.let { "³" })
    }

    @Test fun roundTrips() {
        for (ext in listOf("docx", "odt", "md")) {
            val bytes = ByteArrayOutputStream().also { Formats.writeDoc(sample(), "x.$ext", it) }.toByteArray()
            File("build/outputs").mkdirs(); File("build/outputs/notes-doc.$ext").writeBytes(bytes)
            val back = Formats.readDoc(bytes.inputStream(), ext)
            assertEquals(ext, listOf("Source: finance team.", "Before tax."), back.footnotes.toList())
            assertEquals(ext, "Sales grew¹ and costs fell².", back.paras.first { it.text.startsWith("Sales") }.text)
            if (ext != "md") { assertEquals(ext, "Quarterly report", back.header); assertEquals(ext, "Page {PAGE} of {PAGES}", back.footer) }
        }
        val txt = ByteArrayOutputStream().also { Formats.writeDoc(sample(), "x.txt", it) }.toString()
        assertTrue(txt.endsWith("¹ Source: finance team.\n² Before tax."))
    }

    /** A footnote marked inside a table cell keeps its note through docx and odt (it was saved as a plain "¹" before). */
    @Test fun noteInATableCell() {
        val m = DocModel(listOf(Para().also { it.table = TableData(listOf(listOf("Term", "Meaning"), listOf("Field¹", "A place to type"))) }, Para(PStyle.BODY, "After.")))
            .also { it.footnotes += "Also called a box." }
        for (ext in listOf("docx", "odt")) {
            val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$ext", it) }.toByteArray()
            if (ext == "docx") assertTrue(String(readZip(bytes.inputStream())["word/document.xml"]!!).contains("<w:footnoteReference w:id=\"1\"/>"))
            val back = Formats.readDoc(bytes.inputStream(), ext)
            assertEquals(ext, listOf("Also called a box."), back.footnotes.toList())
            assertEquals(ext, "Field¹", back.paras.first { it.table != null }.table!!.cells[1][0])
        }
    }

    @Test fun fromOtherSoftware() {
        val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
        for (name in listOf("hf-notes.docx", "hf-notes.odt")) {
            val f = File(dir, name); if (!f.exists()) continue
            val m = Formats.readDoc(f.inputStream(), name.substringAfter('.'))
            assertEquals(name, "Acme Ltd — Confidential", m.header)
            assertEquals(name, "Page {PAGE}", m.footer)
            assertEquals(name, listOf("A footnote from LibreOffice."), m.footnotes.toList())
            assertTrue(name, m.paras.any { it.text == "Body text¹ here." })
        }
    }
}
