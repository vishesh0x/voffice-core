package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Legacy .ppt read as real slides (shapes, text, pictures, notes) and opened in the slide editor through a .pptx. */
class PptReadTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun texts(d: Deck) = d.slides.map { s -> s.shapes.flatMap { it.lines }.map { it.words.trim() }.filter { it.isNotEmpty() } }

    @Test fun opensInTheSlideEditorAndSavesAsPptx() {
        for (n in listOf("launch.ppt", "lo-shapes.ppt", "lo-notes.ppt")) {
            val src = PptRead.read(File(dir, n).readBytes()).first
            val doc = PptRead.open(File(dir, n).readBytes())
            assertEquals(n, src.slides.size, doc.deck().slides.size)
            assertEquals("$n texts survive the .pptx", texts(src), texts(doc.deck()))
            assertEquals("$n pictures", src.slides.map { s -> s.shapes.count { it.image != null } }, doc.deck().slides.map { s -> s.shapes.count { it.image != null } })
            assertEquals("$n notes", src.slides.map { it.notes }, doc.deck().slides.map { it.notes })
            // Editable like any .pptx: change a line, save, reopen.
            val first = doc.deck().slides[0].shapes.flatMap { it.lines }.first()
            doc.setText(first, "From a .ppt")
            val out = ByteArrayOutputStream().also { doc.write(it) }.toByteArray()
            File("build/ppt-import").apply { mkdirs() }.resolve(n + "x").writeBytes(out)
            val back = PptxDoc(readZip(out.inputStream())).deck()
            assertEquals(n, "From a .ppt", back.slides[0].shapes.flatMap { it.lines }.first().words)
            assertEquals(n, src.slides.size, back.slides.size)
        }
    }

    @Test fun readsLayoutTextAndPictures() {
        val (d, _) = PptRead.read(File(dir, "launch.ppt").readBytes())
        assertEquals(5, d.slides.size); assertEquals(960f, d.wPt, 1f); assertEquals(540f, d.hPt, 1f)
        val title = d.slides[0].shapes.first { it.lines.any { l -> l.words == "Product launch" } }
        assertEquals(44f, title.lines[0].sizePt, 0.1f); assertEquals("Calibri", title.lines[0].font)
        assertTrue("title sits in the upper half", title.y in 0.2f..0.5f && title.w > 0.5f)
        val agenda = d.slides[1].shapes.flatMap { it.lines }
        assertTrue(agenda.first { it.words == "Where we are" }.bullet)
        assertEquals(1, agenda.first { it.words == "Details for the second level" }.level)
        assertEquals(1, d.slides[2].shapes.count { it.image != null })
        assertTrue("filled box", d.slides[2].shapes.any { it.fill == 0xFFFDE99B.toInt() && it.lines.any { l -> l.words == "Rounded box" } })
        assertEquals("table cells", listOf("Region", "Units", "North", "120", "South", "95"), d.slides[3].shapes.flatMap { it.lines }.map { it.words }.drop(1))
        assertEquals("Thank you — धन्यवाद", d.slides[4].shapes.flatMap { it.lines }.single().words)
        assertEquals("Remember to thank the team.", PptRead.read(File(dir, "lo-notes.ppt").readBytes()).first.slides[0].notes)
    }

    /** Apache POI's SampleShow.ppt has a blue default fill in its drawing group; placeholders must not take it (PowerPoint and LibreOffice draw them unfilled). */
    @Test fun placeholdersIgnoreTheDefaultFill() {
        val (d, _) = PptRead.read(File(dir, "poi-sampleshow.ppt").readBytes())
        val title = d.slides[0].shapes.first { it.lines.any { l -> l.words.startsWith("Title of the first slide") } }
        assertEquals(null, title.fill)
        val sub = d.slides[0].shapes.first { it.lines.any { l -> l.words.startsWith("Subtitle") } }
        assertEquals(null, sub.fill)
        assertTrue("second slide has its bullets", d.slides[1].shapes.flatMap { it.lines }.any { it.words == "It has bullet points on it" && it.bullet })
    }

    @Test fun dump() {
        for (n in listOf("launch.ppt", "lo-shapes.ppt", "lo-notes.ppt", "lo-classic.ppt")) {
            val (d, bad) = PptRead.read(File(dir, n).readBytes())
            println("== $n ${d.wPt}x${d.hPt} slides=${d.slides.size} undrawable=$bad")
            d.slides.forEachIndexed { i, s ->
                println(" slide ${i + 1} bg=${s.bg?.let { "%08X".format(it) }} hidden=${s.hidden} tr=${s.transition} notes=${s.notes.take(40).replace('\n', '|')}")
                for (sh in s.shapes) println("   ${sh.geom} %.2f %.2f %.2f %.2f fill=${sh.fill?.let { "%08X".format(it) }} line=${sh.line?.let { "%08X".format(it) }} img=${sh.image?.width} rot=${sh.rotation} b=${sh.build} ".format(sh.x, sh.y, sh.w, sh.h) +
                    sh.lines.joinToString(" / ") { "${it.words.take(30)}[${it.sizePt}${if (it.bold) "b" else ""}${if (it.bullet) "•" else ""}${it.font ?: ""} ${it.color?.let { c -> "%06X".format(c and 0xFFFFFF) }}]" })
            }
        }
    }
}
