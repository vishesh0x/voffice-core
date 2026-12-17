package `in`.visheshraghuvanshi.voffice.office

import `in`.visheshraghuvanshi.voffice.core.RustPdf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.LocalDate

/**
 * Real-world files kept outside git (some are tens of megabytes): `./gradlew :shared:test -Psamples=/path/to/folder`. Skipped
 * without it. Every file in the folder must open with content, and survive a save in its own format with the same text.
 * Checked separately against LibreOffice's reading of the same files (word coverage 100 % for every document and deck; see
 * PROJECT_STATUS round 60). Files named like the first sample set get extra checks (the calendar template).
 */
class SampleFilesTest {
    private val dir = System.getProperty("samples.dir")?.let(::File)?.takeIf { it.isDirectory }
    private fun files() = dir!!.listFiles()!!.filter { it.isFile }.sortedBy { it.name }
    private fun format(f: File) = Formats.detect(f.name) { f.inputStream() }
    /** Saved copies go here, for opening in other software (build/samples-saved). */
    private val saved = File("build/samples-saved").apply { mkdirs() }
    private fun keep(name: String, bytes: ByteArray) = File(saved, name).writeBytes(bytes)
    private fun norm(t: String) = t.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")

    @Test fun everyFileOpensAndSurvivesASave() {
        assumeTrue(dir != null)
        for (f in files()) {
            when (val fmt = format(f)) {
                "docx", "odt", "rtf", "doc", "md", "txt" -> {
                    val m = Formats.readDoc(f.inputStream(), fmt)
                    val text = norm(PlainText.of(m)); assertTrue("${f.name} has text", text.isNotEmpty())
                    // .doc is read only: it is saved as .docx
                    val out = if (fmt == "doc") "docx" else fmt
                    val bytes = ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$out", it) }.toByteArray()
                    keep("${f.name}.$out", bytes)
                    val back = Formats.readDoc(bytes.inputStream(), out)
                    assertEquals("${f.name} -> $out text", text, norm(PlainText.of(back)))
                    assertEquals("${f.name} -> $out pictures", m.paras.count { it.image != null }, back.paras.count { it.image != null })
                    assertEquals("${f.name} -> $out tables", m.paras.count { it.table != null }, back.paras.count { it.table != null })
                }
                "xlsx", "ods", "csv", "xls" -> {
                    val wb = Formats.readSheet(f.inputStream(), fmt)
                    assertTrue("${f.name} has cells", wb.sheets.any { it.cells.isNotEmpty() })
                    val shown = PlainText.of(wb)
                    assertTrue("${f.name} has no formula errors: ${Regex("#[A-Z/0]+[!?]?").find(shown)?.value}", !Regex("#(NAME\\?|VALUE!|REF!|DIV/0!|ERR!|N/A)").containsMatchIn(shown))
                    val out = if (fmt == "xls") "xlsx" else fmt
                    val bytes = ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.$out", it) }.toByteArray()
                    keep("${f.name}.$out", bytes)
                    assertEquals("${f.name} -> $out shown values", shown, PlainText.of(Formats.readSheet(bytes.inputStream(), out)))
                }
                "pptx", "odp" -> {
                    val doc: DeckDoc = readZip(f.inputStream()).let { if (fmt == "odp") OdpDoc(it) else PptxDoc(it) }
                    val d = doc.deck(); assertTrue("${f.name} slides", d.slides.isNotEmpty())
                    val bytes = ByteArrayOutputStream().also { doc.write(it) }.toByteArray()
                    keep("${f.name}.$fmt", bytes)
                    val back = readZip(bytes.inputStream()).let { if (fmt == "odp") OdpDoc(it) else PptxDoc(it) }.deck()
                    assertEquals("${f.name} slides after save", d.slides.size, back.slides.size)
                    assertEquals("${f.name} text after save", norm(PlainText.of(d)), norm(PlainText.of(back)))
                    assertEquals("${f.name} pictures after save", d.slides.sumOf { s -> s.shapes.count { it.image != null } }, back.slides.sumOf { s -> s.shapes.count { it.image != null } })
                }
                "pdf" -> assertTrue("${f.name} has text", RustPdf.text(f.path, "").isNotBlank())
                else -> error("${f.name}: unknown format $fmt")
            }
        }
    }

    /** The calendar template (DATEVALUE on text such as "2022JANUARY1", EOMONTH, VALUE("")): every month laid out as the real calendar. */
    @Test fun calendarTemplateShowsTheRealCalendar() {
        assumeTrue(dir != null)
        val months = listOf("JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER")
        for (f in files().filter { it.name.startsWith("sample-5.") && (it.name.endsWith(".xlsx") || it.name.endsWith(".ods")) }) {
            val s = Formats.readSheet(f.inputStream(), format(f)).sheets.first { it.name == "Year" }
            for (year in listOf(2022, 2024, 2026)) {
                s.set(0, 25, "$year")   // Z1, normally =YEAR(TODAY())
                var checked = 0
                for (r in 0 until s.rows) for (c in 0 until s.cols) {
                    val m = months.indexOf(s.shown(r, c).trim()) + 1
                    if (m == 0) continue
                    val first = LocalDate.of(year, m, 1); val lead = first.dayOfWeek.value % 7   // Sunday first
                    for (slot in 0 until 42) {
                        val day = slot - lead + 1
                        val want = if (day in 1..first.lengthOfMonth()) "$day" else ""
                        assertEquals("${f.name} $year ${months[m - 1]} slot $slot", want, s.shown(r + 2 + slot / 7, c + slot % 7))
                    }
                    checked++
                }
                assertEquals("${f.name}: twelve months found", 12, checked)
            }
        }
    }
}
