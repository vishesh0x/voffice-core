package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Paragraph formatting of slide text: numbered and bulleted lists, indent levels, fonts and line spacing, through save and reopen. */
class SlideParagraphTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-para").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }
    private fun lines(d: DeckDoc, slide: Int) = d.deck().slides[slide].shapes.flatMap { it.lines }

    @Test fun pptx() = paragraphs("launch.pptx")
    @Test fun odp() = paragraphs("launch.odp")

    private fun paragraphs(name: String) {
        val d = load(name, File(dir, name).readBytes())
        d.addSlide(0, SlideLayouts.CONTENT, listOf("Plan", "", "One\nTwo\nThree"))
        fun line(dd: DeckDoc, t: String) = lines(dd, 1).first { it.words == t }
        // numbered: One, Two; Three one level deeper as a bullet
        d.formatLine(line(d, "One"), LineFmt(list = Lists.NUMBER))
        d.formatLine(line(d, "Two"), LineFmt(list = Lists.NUMBER))
        d.formatLine(line(d, "Three"), LineFmt(list = Lists.BULLET, level = 1))
        d.formatLine(line(d, "Plan"), LineFmt(font = "Georgia", spacing = 1.5f))
        var back = reopen(d, "lists-$name")
        assertEquals(name, "1. ", line(back, "One").prefix)
        assertEquals(name, "2. ", line(back, "Two").prefix)
        val three = line(back, "Three")
        assertEquals(name, 1, three.level); assertTrue(name, three.bullet); assertFalse(name, three.numbered)
        val plan = line(back, "Plan")
        assertEquals(name, "Georgia", plan.font); assertEquals(name, 1.5f, plan.spacing, 0.01f)
        // editing a numbered line's words leaves its number out of the file
        back.setText(line(back, "Two"), "Second")
        // and lists off again
        back.formatLine(line(back, "One"), LineFmt(list = Lists.NONE))
        back = reopen(back, "nolist-$name")
        val one = line(back, "One")
        assertFalse(name, one.bullet); assertFalse(name, one.numbered); assertEquals(name, 0, one.level)
        assertEquals(name, "1. ", line(back, "Second").prefix)   // now the first numbered line
        assertEquals(name, "1. Second", line(back, "Second").text)
    }
}
