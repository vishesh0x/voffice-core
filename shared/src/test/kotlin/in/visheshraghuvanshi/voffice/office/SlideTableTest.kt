package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Tables on slides: inserted, cells typed (with a line break), rows and columns added and removed, kept through save and reopen. */
class SlideTableTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-table").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }

    @Test fun pptx() = tables("launch.pptx")
    @Test fun odp() = tables("launch.odp")

    private fun tables(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(d.supportsTables)
        val id = d.addTable(0, 3, 2)
        assertNotNull(id); id!!
        assertEquals(listOf(listOf("", ""), listOf("", ""), listOf("", "")), d.tableCells(0, id))
        assertTrue(name, !d.tableHasMergedCells(0, id))   // a new table can change size
        val cells = listOf(listOf("Region", "Sales"), listOf("North", "120"), listOf("South\nEast", "95"))
        assertTrue(d.setTable(0, id, cells))
        var back = reopen(d, "new-$name")
        assertEquals(name, cells, back.tableCells(0, id))
        val drawn = back.deck().slides[0].shapes.first { it.table != null }
        assertEquals(name, "Region", drawn.table!![0][0])
        assertNotNull(name, drawn.tableFill)
        assertTrue(name, back.objects(0).any { it.id == id && it.kind == "table" })
        // a column and a row more, then one row fewer
        val wider = listOf(listOf("Region", "Sales", "Growth"), listOf("North", "120", "4%"), listOf("South\nEast", "95", "2%"), listOf("West", "80", "1%"))
        assertTrue(back.setTable(0, id, wider))
        back = reopen(back, "wider-$name")
        assertEquals(name, wider, back.tableCells(0, id))
        val o = back.objects(0).first { it.id == id }
        assertTrue(name, back.setTable(0, id, wider.take(2)))
        back = reopen(back, "shorter-$name")
        assertEquals(name, wider.take(2), back.tableCells(0, id))
        assertTrue("$name: the table gets shorter with fewer rows", back.objects(0).first { it.id == id }.h < o.h)
        // an existing table from the file (slide 4) takes edits too
        val t4 = back.objects(3).firstOrNull { it.kind == "table" }
        assertNotNull(name, t4)
        val old = back.tableCells(3, t4!!.id)!!
        val edited = old.mapIndexed { r, row -> row.mapIndexed { c, v -> if (r == 1 && c == 0) "Changed" else v } }
        assertTrue(back.setTable(3, t4.id, edited))
        assertEquals(name, edited, reopen(back, "file-$name").tableCells(3, t4.id))
    }

    /** Every preset shape from the Shape menu comes back as the same kind after saving. */
    @Test fun everyShapePptx() = shapes("launch.pptx")
    @Test fun everyShapeOdp() = shapes("launch.odp")
    private fun shapes(name: String) {
        val d = load(name, File(dir, name).readBytes())
        d.addSlide(0, SlideLayouts.BLANK, emptyList())
        SlideShapes.ALL.forEachIndexed { i, k ->
            assertTrue(d.addShape(1, k, 0xFF4F7CAC.toInt()))
            val o = d.objects(1).last()
            d.updateObject(1, o.id, 0.03f + (i % 6) * 0.16f, 0.05f + (i / 6) * 0.3f, 0.13f, 0.22f, null)
        }
        val back = reopen(d, "shapes-$name")
        assertEquals(name, SlideShapes.ALL, back.objects(1).map { it.kind })
    }
}
