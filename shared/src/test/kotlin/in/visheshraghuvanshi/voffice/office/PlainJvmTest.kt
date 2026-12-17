package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * The shared module on a plain desktop JVM (no Android, no Robolectric): every format of the corpus opens, and documents / sheets /
 * decks written here open again. This is what a desktop build of Voffice would run.
 */
class PlainJvmTest {
    private val corpus = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun f(name: String) = File(corpus, name)
    private fun format(name: String) = Formats.detect(name) { f(name).inputStream() }

    @Test fun detectsEveryFormatFromContent() {
        val expect = mapOf("report.docx" to "docx", "report.odt" to "odt", "report.rtf" to "rtf", "report.doc" to "doc", "notes.md" to "md",
            "plain.txt" to "txt", "launch.pptx" to "pptx", "launch.odp" to "odp", "launch.ppt" to "ppt", "sales.xlsx" to "xlsx",
            "sales.ods" to "ods", "sales.xls" to "xls", "table.csv" to "csv", "letter.pdf" to "pdf")
        for ((n, fmt) in expect) assertEquals(n, fmt, format(n))
        assertEquals("docx without extension", "docx", Formats.detect("attachment") { f("report.docx").inputStream() })
    }

    @Test fun documentsOpenAndRoundTrip() {
        for (n in listOf("report.docx", "lo-report.docx", "report.odt", "report.rtf", "report.doc", "notes.md", "plain.txt")) {
            val m = Formats.readDoc(f(n).inputStream(), format(n))
            assertTrue("$n has text", m.paras.any { it.text.isNotBlank() })
            for (out in listOf("x.docx", "x.odt", "x.rtf", "x.md")) {
                val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, out, it) }.toByteArray()
                val back = Formats.readDoc(bytes.inputStream(), Formats.detect(out) { bytes.inputStream() })
                assertTrue("$n -> $out keeps text", back.paras.any { it.text.isNotBlank() })
            }
        }
        val pics = Formats.readDoc(f("report.docx").inputStream(), "docx").paras.count { it.image != null }
        assertEquals("picture kept as PNG/JPEG without a platform codec", 1, pics)
    }

    @Test fun decksOpenWithPictures() {
        for (n in listOf("launch.pptx", "lo-launch.pptx", "classic-4x3.pptx", "launch.odp")) {
            val zip = readZip(f(n).inputStream())
            val doc: DeckDoc = if (n.endsWith(".odp")) OdpDoc(zip) else PptxDoc(zip)
            val d = doc.deck()
            assertTrue("$n slides", d.slides.isNotEmpty())
            assertTrue("$n text", d.slides.any { s -> s.shapes.any { it.lines.isNotEmpty() } })
            val bytes = ByteArrayOutputStream().also { doc.write(it) }.toByteArray()
            assertEquals("$n reopens", d.slides.size, readZip(bytes.inputStream()).let { if (n.endsWith(".odp")) OdpDoc(it) else PptxDoc(it) }.deck().slides.size)
        }
        val pic = PptxDoc(readZip(f("launch.pptx").inputStream())).deck().slides.flatMap { it.shapes }.firstNotNullOf { it.image }
        assertTrue("picture size from its header", pic.width > 0 && pic.height > 0)
    }

    @Test fun sheetsOpenThroughTheRustCore() {
        for (n in listOf("sales.xlsx", "lo-sales.xlsx", "sales.ods", "sales.xls", "table.csv")) {
            val wb = Formats.readSheet(f(n).inputStream(), format(n))
            assertTrue("$n cells", wb.sheets[0].cells.isNotEmpty())
            val bytes = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.xlsx", it) }.toByteArray()
            assertEquals("$n -> xlsx", wb.sheets[0].cells.size, Formats.readSheet(bytes.inputStream(), "xlsx").sheets[0].cells.size)
        }
    }
}
