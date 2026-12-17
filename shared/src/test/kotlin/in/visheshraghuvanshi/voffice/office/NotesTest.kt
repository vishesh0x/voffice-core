package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Speaker notes: written with new decks, read from .pptx (ours and python-pptx's) and .odp, kept through in-place editing. */
class NotesTest {
    @Test fun outlineNotesSurviveSaving() {
        val outline = listOf(BSlide("One", "", "Say hello.\nThen the agenda."), BSlide("Two", "point"), BSlide("Three", "x", "Last words"))
        val bytes = ByteArrayOutputStream().also { Pptx.write(outlineToDeck(outline, BThemes[0]), it) }.toByteArray()
        File("build/outputs").mkdirs(); File("build/outputs/notes-deck.pptx").writeBytes(bytes)   // for checks with other software
        val doc = PptxDoc(readZip(bytes.inputStream()))
        assertEquals(listOf("Say hello.\nThen the agenda.", "", "Last words"), doc.deck().slides.map { it.notes })
        // in-place edits keep the notes parts
        doc.move(2, 0)
        val again = ByteArrayOutputStream().also { doc.write(it) }.toByteArray()
        assertEquals(listOf("Last words", "Say hello.\nThen the agenda.", ""), PptxDoc(readZip(again.inputStream())).deck().slides.map { it.notes })
        assertEquals("deckToOutline keeps notes", "Last words", deckToOutline(PptxDoc(readZip(again.inputStream())).deck())[0].notes)
    }

    @Test fun readsNotesFromOtherApps() {
        val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
        val notes = File(dir, "notes.pptx")
        if (notes.exists()) assertEquals("Remember to thank the team.", PptxDoc(readZip(notes.inputStream())).deck().slides[0].notes)
        val odp = File(dir, "notes.odp")
        if (odp.exists()) assertEquals("Remember to thank the team.", OdpDoc(readZip(odp.inputStream())).deck().slides[0].notes)
    }
}
