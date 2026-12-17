package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Slide editing in place, on .pptx and .odp from PowerPoint-like and LibreOffice files: new slides with layouts, text boxes, line
 * formatting, background, notes, drawing order and transitions, all kept through saving and reopening. The saved files are left in
 * build/slide-edit for a LibreOffice check.
 */
class SlideEditTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun open(name: String): DeckDoc { val b = File(dir, name).readBytes(); return if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream())) }
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-edit").apply { mkdirs() }.resolve("edited-$name").writeBytes(b)
        return if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    }

    @Test fun pptx() = everything("launch.pptx")
    @Test fun odp() = everything("launch.odp")
    @Test fun notesPptxWithoutNotesMaster() = everything("classic-4x3.pptx")

    private fun everything(name: String) {
        val d = open(name)
        val n0 = d.deck().slides.size
        // a new title-and-content slide after the first
        assertTrue(d.addSlide(0, SlideLayouts.CONTENT, listOf("Agenda", "", "Plan\nBuild\nShip")))
        var s = d.deck().slides[1]
        val texts = s.shapes.flatMap { it.lines }.map { it.text }
        assertEquals(listOf("Agenda", "Plan", "Build", "Ship"), texts)
        assertTrue("body lines are bullets", s.shapes.flatMap { it.lines }.drop(1).all { it.bullet })
        // a text box, formatted
        assertTrue(d.addTextBox(1, "Note this"))
        val line = d.deck().slides[1].shapes.flatMap { it.lines }.first { it.text == "Note this" }
        d.formatLine(line, LineFmt(bold = true, italic = true, sizePt = 32f, color = 0xFFC00000.toInt(), align = 1))
        val box = d.objects(1).first { it.kind == "text" }
        d.updateObject(1, box.id, 0.1f, 0.7f, 0.6f, 0.2f, null)
        d.reorderObject(1, box.id, forward = false)
        d.setBackground(1, 0xFF203040.toInt())
        d.setNotes(1, "Speak slowly.\nThen demo.")
        d.setTransition(1, Transitions.PUSH)
        d.setTransition(0, Transitions.FADE)
        val back = reopen(d, name)
        val deck = back.deck()
        assertEquals(n0 + 1, deck.slides.size)
        s = deck.slides[1]
        val f = s.shapes.flatMap { it.lines }.first { it.text == "Note this" }
        assertTrue(name, f.bold && f.italic); assertEquals(name, 32f, f.sizePt, 0.6f); assertEquals(name, 0xFFC00000.toInt(), f.color); assertEquals(name, 1, f.align)
        val o = back.objects(1).first { it.kind == "text" }
        assertEquals(name, 0.1f, o.x, 0.01f); assertEquals(name, 0.7f, o.y, 0.01f); assertEquals(name, 0.6f, o.w, 0.01f)
        assertEquals(name, 0xFF203040.toInt(), s.bg)
        assertEquals(name, "Speak slowly.\nThen demo.", s.notes)
        assertEquals(name, Transitions.PUSH, s.transition); assertEquals(name, Transitions.FADE, deck.slides[0].transition)
        // removing again
        back.setTransition(1, Transitions.NONE); back.setBackground(1, null); back.setNotes(1, "Changed")
        val again = reopen(back, "again-$name").deck().slides[1]
        assertEquals(Transitions.NONE, again.transition); assertEquals("Changed", again.notes)
    }
}
