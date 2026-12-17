package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** The nine slide layouts (geometry in the Rust core): every one adds a slide whose boxes hold the right texts. */
class SlideLayoutTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(f: File): DeckDoc { val b = f.readBytes(); return if (f.name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream())) }
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        val f = File("build/slide-layouts").apply { mkdirs() }.resolve(name).apply { writeBytes(b) }
        return load(f)
    }
    private val texts = listOf("My Title", "My Subtitle", "Alpha\nBeta", "Gamma\nDelta", "First Head", "Second Head", "Picture")

    @Test fun allLayoutsPptx() = allLayouts("launch.pptx")
    @Test fun allLayoutsOdp() = allLayouts("launch.odp")

    private fun allLayouts(name: String) {
        assertEquals(name, listOf(0, 1, 5, 6, 2, 3, 7, 8, 4), SlideLayouts.ALL)
        for (layout in SlideLayouts.ALL) {
            val d = load(File(dir, name))
            val before = d.deck().slides.size
            assertTrue("$name layout $layout added", d.addSlide(0, layout, texts))
            val back = reopen(d, "layout-$layout-$name")
            assertEquals("$name layout $layout count", before + 1, back.deck().slides.size)
            val words = back.deck().slides[1].shapes.flatMap { it.lines }.map { it.words }
            if (layout != SlideLayouts.BLANK) assertTrue("$name layout $layout title in $words", words.any { it.contains("My Title") })
            when (layout) {
                SlideLayouts.TWO_CONTENT, SlideLayouts.COMPARISON -> {
                    assertTrue("$name layout $layout left column $words", words.any { it.contains("Alpha") })
                    assertTrue("$name layout $layout right column $words", words.any { it.contains("Gamma") })
                }
                SlideLayouts.PICTURE_CAPTION -> assertTrue("$name picture box $words", words.any { it.contains("Picture") })
            }
        }
    }

    /** Old callers with only title/subtitle/body still fill two-column layouts: the body lines are split. */
    @Test fun threeTextsFillTwoColumns() {
        val d = load(File(dir, "launch.pptx"))
        assertTrue(d.addSlide(0, SlideLayouts.TWO_CONTENT, listOf("T", "S", "One\nTwo\nThree\nFour")))
        val words = reopen(d, "layout-split.pptx").deck().slides[1].shapes.flatMap { it.lines }.map { it.words }
        assertTrue(words.toString(), words.any { it.contains("One") } && words.any { it.contains("Three") })
    }
}
