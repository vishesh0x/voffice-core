package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Hidden slides and slide numbers, through save and reopen. */
class SlideShowSetupTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-setup").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }

    @Test fun pptx() = setup("launch.pptx")
    @Test fun odp() = setup("launch.odp")
    @Test fun findPptx() = find("launch.pptx")
    @Test fun findOdp() = find("launch.odp")

    private fun find(name: String) {
        val d = load(name, File(dir, name).readBytes())
        val word = d.deck().slides.flatMap { s -> s.shapes.flatMap { it.lines } }.filter { it.ref != null }
            .flatMap { it.words.split(' ') }.first { it.length > 3 && it.all(Char::isLetter) }
        val n = d.countMatches(word)
        assertTrue(n > 0)
        assertEquals(n, d.replaceAll(word, "Zqx"))
        val back = reopen(d, "find-$name")
        assertEquals(0, back.countMatches(word))
        assertEquals(n, back.countMatches("Zqx"))
    }

    private fun setup(name: String) {
        val d = load(name, File(dir, name).readBytes())
        d.setHidden(2, true)
        assertFalse(d.hasSlideNumbers)
        d.setSlideNumbers(true)
        var back = reopen(d, "on-$name")
        assertEquals(name, listOf(false, false, true, false, false), back.deck().slides.map { it.hidden })
        assertTrue(name, back.hasSlideNumbers)
        val n = back.deck().slides.size
        for (i in 0 until n) assertTrue("$name slide ${i + 1}", back.deck().slides[i].shapes.flatMap { it.lines }.any { it.text == "${i + 1}" })
        // on again does not double them; off removes them
        back.setSlideNumbers(true)
        assertEquals(name, 1, back.deck().slides[0].shapes.flatMap { it.lines }.count { it.text == "1" })
        back.setHidden(2, false); back.setSlideNumbers(false)
        back = reopen(back, "off-$name")
        assertFalse(name, back.hasSlideNumbers)
        assertTrue(name, back.deck().slides.none { it.hidden })
    }
}
