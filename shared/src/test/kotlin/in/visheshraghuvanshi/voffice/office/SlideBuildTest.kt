package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Shapes that appear on click: set, saved, read back, kept by transitions, and read from LibreOffice's own files. */
class SlideBuildTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private val fixtures = File("src/test/resources/fixtures")
    private fun load(f: File): DeckDoc { val b = f.readBytes(); return if (f.name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream())) }
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        val f = File("build/slide-builds").apply { mkdirs() }.resolve(name).apply { writeBytes(b) }
        return load(f)
    }

    @Test fun pptx() = roundTrip("launch.pptx")
    @Test fun odp() = roundTrip("launch.odp")

    private fun roundTrip(name: String) {
        val d = load(File(dir, name))
        assertTrue(d.supportsBuilds)
        val keyed = d.deck().slides[1].shapes.filter { it.key != null }.distinctBy { it.key }
        assertTrue("$name: slide 2 has its own shapes", keyed.size >= 2)
        assertEquals(0, d.deck().slides[1].clicks)
        val (a, b) = keyed.takeLast(2)
        d.setBuilds(1, listOf(b.key!!, a.key!!))      // the last shape first
        d.setTransition(1, Transitions.PUSH)          // a transition set afterwards keeps the animations
        val back = reopen(d, "builds-$name")
        val s = back.deck().slides[1]
        assertEquals(name, 2, s.clicks)
        assertEquals(name, 1, s.shapes.first { it.key == b.key }.build)
        assertEquals(name, 2, s.shapes.first { it.key == a.key }.build)
        assertEquals(name, Transitions.PUSH, s.transition)
        assertTrue("$name: before any click both are hidden", s.atStep(0).shapes.none { it.key == a.key || it.key == b.key })
        assertTrue(s.atStep(1).shapes.any { it.key == b.key } && s.atStep(1).shapes.none { it.key == a.key })
        assertTrue("same object each time, for the picture cache", s.atStep(1) === s.atStep(1) && s.atStep(2) === s)
        assertEquals("other slides untouched", 0, back.deck().slides[0].clicks)
        // and taken off again
        back.setBuilds(1, emptyList())
        val clear = reopen(back, "cleared-$name").deck().slides[1]
        assertEquals(0, clear.clicks); assertEquals(Transitions.PUSH, clear.transition)
    }

    @Test fun effectsPptx() = effects("launch.pptx")
    @Test fun effectsOdp() = effects("launch.odp")

    /** Every entrance effect, one per click on slide 3, comes back as written. */
    private fun effects(name: String) {
        val d = load(File(dir, name))
        val slide = d.deck().slides.indexOfFirst { s -> s.shapes.filter { it.key != null }.distinctBy { it.key }.size >= 3 }
        val keys = d.deck().slides[slide].shapes.mapNotNull { it.key }.distinct()
        val fx = keys.indices.map { Effects.ALL[it % Effects.ALL.size] }
        d.setBuilds(slide, keys, fx)
        val s = reopen(d, "effects-$name").deck().slides[slide]
        assertEquals(name, keys.size, s.clicks)
        for ((i, k) in keys.withIndex()) assertEquals("$name shape $k", fx[i], s.shapes.first { it.key == k }.effect)
        assertEquals(fx[0], s.effectAt(1))
        assertTrue(s.layerAt(1).layer && s.layerAt(1).shapes.all { it.build == 1 })
    }

    /** Our files converted by LibreOffice to the other format keep the clicks (fixtures made with soffice --convert-to). */
    @Test fun libreOfficeKeepsThem() {
        for (f in listOf("lo-builds-from-pptx.odp", "lo-builds-from-odp.pptx")) {
            val s = load(File(fixtures, f)).deck().slides[1]
            assertEquals(f, 2, s.clicks)
            assertEquals(f, listOf(1, 2), s.shapes.filter { it.build > 0 }.map { it.build }.distinct().sorted())
        }
    }
}
