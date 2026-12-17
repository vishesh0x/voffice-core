package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Hyperlinks on slide objects and inserted charts: a link is set, changed and removed on a shape added here and on one
 * from the file, in .pptx (a:hlinkClick + an external relationship) and .odp (a presentation:event-listener), and a
 * chart of every kind inserted into .pptx reads back with its kind, categories, series and title, and a chart
 * inserted into .odp (embedded chart document) reads back too.
 */
class SlideLinkChartTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-link-chart").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }

    @Test fun linkPptx() = links("launch.pptx")
    @Test fun linkOdp() = links("launch.odp")

    private fun links(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(name, d.supportsLinks)
        // a shape added here
        assertTrue(d.addShape(0, "ellipse", 0xFF4F7CAC.toInt()))
        val id = d.objects(0).last().id
        assertNull(name, d.linkOf(0, id))
        assertNull(name, d.objects(0).first { it.id == id }.link)
        val url = "https://example.org/launch?ref=slides&lang=en"
        d.setLink(0, id, url)
        assertEquals(name, url, d.linkOf(0, id))
        assertEquals(name, url, d.objects(0).first { it.id == id }.link)
        var back = reopen(d, "link-$name")
        assertEquals(name, url, back.linkOf(0, id))
        assertEquals(name, url, back.objects(0).first { it.id == id }.link)
        assertTrue(name, back.deck().slides[0].shapes.any { it.link == url })
        // changed, then removed (blank removes too)
        back.setLink(0, id, "mailto:team@example.org")
        back = reopen(back, "link2-$name")
        assertEquals(name, "mailto:team@example.org", back.linkOf(0, id))
        back.setLink(0, id, null)
        assertNull(name, back.linkOf(0, id))
        back = reopen(back, "link3-$name")
        assertNull(name, back.linkOf(0, id))
        assertNull(name, back.objects(0).first { it.id == id }.link)
        assertTrue(name, back.deck().slides[0].shapes.none { it.link != null })
        // an object from the file takes a link too, and keeps its place among the objects
        val fileObj = back.objects(0).first { it.id != id }
        back.setLink(0, fileObj.id, "https://example.org/from-file")
        back = reopen(back, "link4-$name")
        assertEquals(name, "https://example.org/from-file", back.linkOf(0, fileObj.id))
        back.setLink(0, fileObj.id, "  ")
        assertNull(name, reopen(back, "link5-$name").linkOf(0, fileObj.id))
    }

    @Test fun chartsPptx() {
        val cats = listOf("Q1", "Q2", "Q3")
        val series = listOf("Sales" to listOf(4.0, 7.5, 9.0), "Costs" to listOf(2.0, 3.0, 3.5))
        for (kind in 0..3) {
            val d = load("launch.pptx", File(dir, "launch.pptx").readBytes())
            assertTrue(d.supportsCharts)
            val before = d.deck().slides[0].shapes.count { it.chart != null }
            val id = d.addChart(0, kind, cats, series, "Launch & growth")
            assertNotNull("kind $kind", id); id!!
            assertTrue("kind $kind", d.objects(0).any { it.id == id && it.kind == "chart" })
            // drawn at once, not only after reopening (the slide's new relationship must be seen)
            assertEquals("kind $kind", before + 1, d.deck().slides[0].shapes.count { it.chart != null })
            val back = reopen(d, "chart$kind-launch.pptx")
            assertTrue("kind $kind", back.objects(0).any { it.id == id && it.kind == "chart" })
            val chart = back.deck().slides[0].shapes.mapNotNull { it.chart }.first { it.title == "Launch & growth" }
            assertEquals("kind $kind", kind, chart.kind)
            assertEquals("kind $kind", cats, chart.categories)
            assertEquals("kind $kind", series, chart.series)
            // a chart can carry a link, and can be removed like any object
            back.setLink(0, id, "https://example.org/chart")
            assertEquals("kind $kind", "https://example.org/chart", reopen(back, "chartlink$kind-launch.pptx").linkOf(0, id))
        }
        // nothing to plot inserts nothing
        val d = load("launch.pptx", File(dir, "launch.pptx").readBytes())
        assertNull(d.addChart(0, 0, emptyList(), series, "x"))
        assertNull(d.addChart(0, 0, cats, emptyList(), "x"))
        // a short series is padded, an untitled chart has no title
        val id = d.addChart(0, 0, cats, listOf("Only" to listOf(1.0)), "")
        assertNotNull(id)
        val chart = reopen(d, "chart-pad-launch.pptx").deck().slides[0].shapes.mapNotNull { it.chart }.first { it.series.firstOrNull()?.first == "Only" }
        assertEquals("", chart.title)
        assertEquals(listOf("Only" to listOf(1.0, 0.0, 0.0)), chart.series)
    }

    @Test fun chartsOdp() {
        val d = load("launch.odp", File(dir, "launch.odp").readBytes())
        assertTrue(d.supportsCharts)
        val cats = listOf("Q1", "Q2", "Q3")
        val series = listOf("Sales" to listOf(4.0, 7.5, 9.0))
        val id = d.addChart(0, 0, cats, series, "Launch & growth")
        assertNotNull(id); id!!
        assertTrue(d.objects(0).any { it.id == id && it.kind == "chart" })
        val back = reopen(d, "chart-launch.odp")
        assertTrue(back.objects(0).any { it.id == id && it.kind == "chart" })
        val chart = back.deck().slides[0].shapes.mapNotNull { it.chart }.first { it.title == "Launch & growth" }
        assertEquals(0, chart.kind)
        assertEquals(cats, chart.categories)
        assertEquals(series, chart.series)
        // nothing to plot inserts nothing
        assertNull(d.addChart(0, 0, emptyList(), series, "x"))
        assertNull(d.addChart(0, 0, cats, emptyList(), "x"))
    }
}
