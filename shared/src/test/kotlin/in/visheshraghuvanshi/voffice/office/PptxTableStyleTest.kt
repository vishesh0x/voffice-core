package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import java.io.File

/** A .pptx table takes the fills of its table style (header row, banded rows), as PowerPoint draws it. */
class PptxTableStyleTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")

    @Test fun tableStyleGivesHeaderAndBands() {
        val deck = PptxDoc(readZip(File(dir, "poi-table_test.pptx").inputStream())).deck()
        val t = deck.slides.flatMap { it.shapes }.first { it.table != null }
        val fills = t.tableFill!!
        val head = fills[0][0]; val band1 = fills[1][0]; val band2 = fills[2][0]
        assertNotNull(head); assertNotNull(band1); assertNotNull(band2)
        // Medium Style 2 - Accent 1: full accent header, 40% and 20% tints in turn below it.
        assertEquals(0xFF5B9BD5.toInt(), head)
        assertNotEquals(band1, band2)
        assertEquals(fills[1][0], fills[3][0])
        assertEquals("white lines between cells", -1, t.line)
    }
}
