package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * A user's own real files, kept outside git (private documents must never be committed):
 * `./gradlew :shared:test -Psamples=/path/to/folder` (same property as [SampleFilesTest], which checks
 * open + save-in-own-format). This adds the cross-format and editing checks: docx -> odt/rtf/md/txt/html/epub
 * and back where readable, xlsx -> ods/csv and back, header/footer page fields, checkbox content controls,
 * and edit + save + re-open. Skipped without the property.
 */
class UserFilesTest {
    private val dir = (System.getProperty("samples.dir") ?: System.getenv("VOFFICE_SAMPLES"))?.let(::File)?.takeIf { it.isDirectory }
    private fun files() = dir!!.listFiles()!!.filter { it.isFile }.sortedBy { it.name }
    private fun format(f: File) = Formats.detect(f.name) { f.inputStream() }
    private fun norm(t: String) = t.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    private fun text(m: DocModel) = norm(PlainText.of(m))

    @Test fun documentsConvertAndEdit() {
        assumeTrue(dir != null)
        for (f in files().filter { format(it) in setOf("docx", "odt", "rtf", "doc", "md", "txt") }) {
            val m = Formats.readDoc(f.inputStream(), format(f))
            assertTrue("${f.name} has text", text(m).isNotEmpty())
            // Header/footer page fields survive as {PAGE}/{PAGES} tokens, never as raw field instructions.
            assertTrue("${f.name} footer has no raw PAGE field", !m.footer.contains("NUMPAGES"))
            for (ext in listOf("docx", "odt", "rtf", "md", "txt", "html", "epub")) {
                val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$ext", it) }.toByteArray()
                assertTrue("${f.name} -> $ext not empty", bytes.isNotEmpty())
                if (ext in listOf("docx", "odt", "rtf")) {
                    val back = Formats.readDoc(bytes.inputStream(), ext)
                    assertEquals("${f.name} -> $ext tables", m.paras.count { it.table != null }, back.paras.count { it.table != null })
                    assertTrue("${f.name} -> $ext keeps most text", text(back).length >= text(m).length * 9 / 10)
                }
            }
            // Edit + save + re-open.
            val edited = Formats.readDoc(f.inputStream(), format(f))
            edited.paras.add(0, Para(PStyle.BODY, "EDITEDMARKER"))
            val bytes = ByteArrayOutputStream().also { Formats.writeDoc(edited, "x.docx", it) }.toByteArray()
            val back = Formats.readDoc(bytes.inputStream(), "docx")
            assertTrue("${f.name} edit survives", back.paras.any { it.text.contains("EDITEDMARKER") })
            // Checkbox content controls (w14:checkbox) read as glyphs and survive a save.
            val checks = text(m).count { it == '☐' || it == '☑' || it == '☒' }
            if (checks > 0) assertEquals("${f.name} checkboxes after save", checks, text(back).count { it == '☐' || it == '☑' || it == '☒' })
        }
    }

    @Test fun sheetsConvertAndEdit() {
        assumeTrue(dir != null)
        for (f in files().filter { format(it) in setOf("xlsx", "ods", "csv", "xls") }) {
            val wb = Formats.readSheet(f.inputStream(), format(f))
            assertTrue("${f.name} has sheets", wb.sheets.isNotEmpty())
            val shown = PlainText.of(wb)
            assertTrue("${f.name} no formula errors", !Regex("#(NAME\\?|VALUE!|REF!|DIV/0!|ERR!)").containsMatchIn(shown))
            for (ext in listOf("xlsx", "ods")) {
                val bytes = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.$ext", it) }.toByteArray()
                val back = Formats.readSheet(bytes.inputStream(), ext)
                assertEquals("${f.name} -> $ext sheets", wb.sheets.size, back.sheets.size)
                assertEquals("${f.name} -> $ext shown values", shown, PlainText.of(back))
                assertEquals("${f.name} -> $ext merges", wb.sheets.sumOf { it.merges.size }, back.sheets.sumOf { it.merges.size })
            }
            val csv = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.csv", it) }.toByteArray()
            assertTrue("${f.name} -> csv not empty", csv.isNotEmpty())
            // Edit + save + re-open.
            wb.sheets[0].set(0, 0, "EDITEDMARKER")
            val bytes = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.xlsx", it) }.toByteArray()
            assertEquals("${f.name} edit survives", "EDITEDMARKER", Formats.readSheet(bytes.inputStream(), "xlsx").sheets[0].shown(0, 0))
        }
    }
}
