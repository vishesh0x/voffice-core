package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64

/**
 * Round 2 slide codec work: embedded audio/video, attached connectors, picture alt text / crop / replace, chart
 * data editing, changing a slide's layout, table merge/split/style, and writing a deck as .odp from scratch.
 * Everything is checked through save and reopen, in .pptx and .odp where the format takes it.
 */
class SlideRound2CodecTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc =
        if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun bytesOf(d: DeckDoc): ByteArray = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = bytesOf(d)
        File("build/slide-round2").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }
    private val png = Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
    private val png2 = Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
    private val mp4 = byteArrayOf(0, 0, 0, 24) + "ftypisom".toByteArray() + ByteArray(64) { it.toByte() }
    private val mp3 = "ID3".toByteArray() + ByteArray(64) { (it * 3).toByte() }

    @Test fun mediaPptx() = media("launch.pptx")
    @Test fun mediaOdp() = media("launch.odp")
    private fun media(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(name, d.supportsMedia)
        assertNull(name, d.addMedia(0, ByteArray(0), "video/mp4", MediaKinds.VIDEO))
        val vid = d.addMedia(0, mp4, "video/mp4", MediaKinds.VIDEO, ImageBlock(png, "png", 1, 1), "launch.mp4")
        assertNotNull(name, vid); vid!!
        val aud = d.addMedia(0, mp3, "audio/mpeg", MediaKinds.AUDIO)
        assertNotNull(name, aud); aud!!
        assertEquals(name, "video", d.objects(0).first { it.id == vid }.kind)
        assertEquals(name, "audio", d.objects(0).first { it.id == aud }.kind)
        val m = d.mediaOf(0, vid)!!
        assertEquals(name, MediaKinds.VIDEO, m.kind); assertEquals(name, "video/mp4", m.mime)
        assertTrue(name, m.bytes.contentEquals(mp4)); assertNotNull(name, m.poster)
        assertTrue(name, d.deck().slides[0].shapes.any { it.media?.bytes?.contentEquals(mp4) == true && it.image != null })
        // the package really holds the media parts
        val entries = readZip(bytesOf(d).inputStream())
        assertTrue(name, entries.keys.any { it.endsWith(".mp4") })
        assertTrue(name, entries.keys.any { it.endsWith(".mp3") })
        if (name.endsWith(".pptx")) {
            val slide = entries.entries.first { it.key.startsWith("ppt/slides/slide") && String(it.value).contains("videoFile") }.value
            assertTrue(name, String(slide).contains("p:video"))
            assertTrue(name, String(entries["[Content_Types].xml"]!!).contains("video/mp4"))
        } else {
            assertTrue(name, String(entries["content.xml"]!!).contains("draw:plugin"))
            assertTrue(name, String(entries["META-INF/manifest.xml"]!!).contains("video/mp4"))
        }
        var back = reopen(d, "media-$name")
        assertTrue(name, back.mediaOf(0, vid)!!.bytes.contentEquals(mp4))
        assertEquals(name, MediaKinds.AUDIO, back.mediaOf(0, aud)!!.kind)
        assertEquals(name, "video", back.objects(0).first { it.id == vid }.kind)
        // setting click animations does not stop the media playing (its timing node survives in .pptx)
        back.setBuilds(0, listOf(back.objects(0).first().id))
        back = reopen(back, "media-builds-$name")
        assertTrue(name, back.mediaOf(0, vid)!!.bytes.contentEquals(mp4))
        if (name.endsWith(".pptx")) {
            val entries2 = readZip(bytesOf(back).inputStream())
            assertTrue(name, entries2.values.any { String(it).contains("mediacall") })
        }
        back.removeObject(0, aud)
        assertNull(name, reopen(back, "media-removed-$name").mediaOf(0, aud))
    }

    @Test fun connectorPptx() = connector("launch.pptx")
    @Test fun connectorOdp() = connector("launch.odp")
    private fun connector(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(name, d.supportsConnectors)
        assertTrue(d.addShape(0, "rect", 0xFF4F7CAC.toInt())); val a = d.objects(0).last().id
        assertTrue(d.addShape(0, "ellipse", 0xFF70AD47.toInt())); val b = d.objects(0).last().id
        d.updateObject(0, a, 0.08f, 0.35f, 0.2f, 0.25f, null)
        d.updateObject(0, b, 0.68f, 0.35f, 0.2f, 0.25f, null)
        assertNull(name, d.connectShapes(0, a, a))
        val conn = d.connectShapes(0, a, b, Sides.RIGHT, Sides.LEFT, 0xFF404040.toInt())
        assertNotNull(name, conn); conn!!
        val c = d.connectorOf(0, conn)!!
        assertEquals(name, a, c.startId); assertEquals(name, b, c.endId)
        assertEquals(name, Sides.RIGHT, c.startSide); assertEquals(name, Sides.LEFT, c.endSide)
        assertEquals(name, a, d.objects(0).first { it.id == conn }.connector?.startId)
        assertTrue(name, d.deck().slides[0].shapes.any { it.connector?.startId == a && it.connector?.endId == b })
        val before = d.objects(0).first { it.id == conn }
        assertTrue("$name connector spans the shapes: $before", before.x < 0.3f && before.x + before.w > 0.65f)
        // moving a shape re-routes the connector
        d.updateObject(0, a, 0.08f, 0.65f, 0.2f, 0.25f, null)
        val after = d.objects(0).first { it.id == conn }
        assertTrue("$name connector followed: $before -> $after", after.y + after.h > before.y + before.h + 0.1f)
        var back = reopen(d, "connector-$name")
        assertEquals(name, a, back.connectorOf(0, conn)?.startId)
        assertEquals(name, b, back.connectorOf(0, conn)?.endId)
        if (name.endsWith(".pptx")) {
            val entries = readZip(bytesOf(back).inputStream())
            assertTrue(name, entries.values.any { String(it).contains("a:stCxn") && String(it).contains("a:endCxn") })
        } else {
            val entries = readZip(bytesOf(back).inputStream())
            assertTrue(name, String(entries["content.xml"]!!).contains("draw:start-shape"))
        }
        // freeing an end, then removing the other shape detaches the connector without deleting it
        assertTrue(name, back.setConnectorEnds(0, conn, a, Sides.BOTTOM, null, Sides.LEFT))
        assertNull(name, back.connectorOf(0, conn)?.endId)
        back.removeObject(0, a)
        back = reopen(back, "connector-detached-$name")
        assertNull(name, back.connectorOf(0, conn)?.startId)
        assertTrue(name, back.objects(0).any { it.id == conn })
    }

    @Test fun altCropReplacePptx() = altCropReplace("launch.pptx")
    @Test fun altCropReplaceOdp() = altCropReplace("launch.odp")
    private fun altCropReplace(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(d.addPicture(0, ImageBlock(png, "png", 1, 1)))
        val id = d.objects(0).last { it.kind == "picture" }.id
        assertNull(name, d.altTextOf(0, id)); assertNull(name, d.cropOf(0, id))
        d.setAltText(0, id, "A chart of the launch")
        assertTrue(name, d.setCrop(0, id, SCrop(0.1f, 0.2f, 0.05f, 0f)))
        var back = reopen(d, "altcrop-$name")
        assertEquals(name, "A chart of the launch", back.altTextOf(0, id))
        assertEquals(name, "A chart of the launch", back.objects(0).first { it.id == id }.altText)
        val crop = back.cropOf(0, id)!!
        assertEquals(name, 0.1, crop.left.toDouble(), 0.01)
        assertEquals(name, 0.2, crop.top.toDouble(), 0.01)
        assertEquals(name, 0.05, crop.right.toDouble(), 0.01)
        assertTrue(name, back.deck().slides[0].shapes.any { it.altText == "A chart of the launch" && it.crop != null })
        // replacing the picture keeps alt text and crop, and the new bytes are drawn
        assertTrue(name, back.replacePicture(0, id, ImageBlock(png2, "png", 1, 1)))
        back = reopen(back, "replaced-$name")
        assertEquals(name, "A chart of the launch", back.altTextOf(0, id))
        assertNotNull(name, back.cropOf(0, id))
        assertTrue(name, back.deck().slides[0].shapes.any { it.image?.bytes?.contentEquals(png2) == true })
        // clearing both
        back.setAltText(0, id, null)
        assertTrue(name, back.setCrop(0, id, null))
        back = reopen(back, "altcrop-cleared-$name")
        assertNull(name, back.altTextOf(0, id)); assertNull(name, back.cropOf(0, id))
        val shape = back.objects(0).first { it.kind != "picture" }
        assertFalse(name, back.setCrop(0, shape.id, SCrop(0.1f, 0f, 0f, 0f)))
        assertFalse(name, back.replacePicture(0, shape.id, ImageBlock(png, "png", 1, 1)))
    }

    @Test fun chartEditPptx() {
        val d = load("launch.pptx", File(dir, "launch.pptx").readBytes())
        assertTrue(d.supportsChartEdit)
        val id = d.objects(3).first { it.kind == "chart" }.id
        val old = d.chartOf(3, id)!!
        assertEquals(listOf("Q1", "Q2", "Q3"), old.categories)
        val cats = listOf("Jan", "Feb", "Mar", "Apr")
        val series = listOf("Sales" to listOf(10.0, 12.5, 9.0, 14.0), "Costs" to listOf(4.0, 5.0, 4.5, 6.0))
        assertFalse(d.updateChart(3, id, emptyList(), series, "x"))
        assertTrue(d.updateChart(3, id, cats, series, "Launch & growth"))
        var chart = d.chartOf(3, id)!!
        assertEquals(cats, chart.categories); assertEquals(series, chart.series); assertEquals("Launch & growth", chart.title)
        assertEquals(old.kind, chart.kind)
        var back = reopen(d, "chart-edit.pptx")
        chart = back.chartOf(3, id)!!
        assertEquals(cats, chart.categories); assertEquals(series, chart.series); assertEquals("Launch & growth", chart.title)
        assertTrue(back.deck().slides[3].shapes.any { it.chart?.title == "Launch & growth" })
        // the embedded workbook behind Edit Data was rewritten too
        val entries = readZip(bytesOf(back).inputStream())
        val book = entries.entries.first { it.key.startsWith("ppt/embeddings/") }.value
        val sheet = readZip(book.inputStream()).values.joinToString("") { String(it) }
        assertTrue(sheet.contains("Jan") && sheet.contains("Costs"))
        // a chart inserted here can be edited, and its title removed
        val added = back.addChart(0, 2, listOf("A", "B"), listOf("S" to listOf(1.0, 2.0)), "T")!!
        assertTrue(back.updateChart(0, added, listOf("A", "B", "C"), listOf("S" to listOf(3.0, 2.0, 1.0)), ""))
        back = reopen(back, "chart-edit2.pptx")
        chart = back.chartOf(0, added)!!
        assertEquals(listOf("A", "B", "C"), chart.categories); assertEquals("", chart.title); assertEquals(2, chart.kind)
    }

    @Test fun chartOdp() {
        val d = load("launch.odp", File(dir, "launch.odp").readBytes())
        assertTrue(d.supportsCharts); assertTrue(d.supportsChartEdit)
        val cats = listOf("Q1", "Q2", "Q3")
        val series = listOf("Sales" to listOf(4.0, 7.5, 9.0), "Costs" to listOf(2.0, 3.0, 3.5))
        for (kind in 0..3) {
            val doc = load("launch.odp", File(dir, "launch.odp").readBytes())
            val id = doc.addChart(0, kind, cats, series, "Launch & growth")
            assertNotNull("kind $kind", id); id!!
            assertEquals("kind $kind", "chart", doc.objects(0).first { it.id == id }.kind)
            val back = reopen(doc, "chart$kind-launch.odp")
            val chart = back.chartOf(0, id)!!
            assertEquals("kind $kind", kind, chart.kind)
            assertEquals("kind $kind", cats, chart.categories)
            assertEquals("kind $kind", series, chart.series)
            assertEquals("kind $kind", "Launch & growth", chart.title)
            assertTrue("kind $kind", back.deck().slides[0].shapes.any { it.chart?.title == "Launch & growth" })
            val entries = readZip(bytesOf(back).inputStream())
            assertTrue("kind $kind", entries.keys.any { it.startsWith("Object ") && it.endsWith("/content.xml") })
            assertTrue("kind $kind", String(entries["META-INF/manifest.xml"]!!).contains("opendocument.chart"))
        }
        // editing the chart that came with the file
        val id = d.objects(3).first { it.kind == "chart" }.id
        assertTrue(d.updateChart(3, id, listOf("Jan", "Feb"), listOf("Units" to listOf(20.0, 25.0)), "Units by month"))
        val back = reopen(d, "chart-edit.odp")
        val chart = back.chartOf(3, id)!!
        assertEquals(listOf("Jan", "Feb"), chart.categories)
        assertEquals(listOf("Units" to listOf(20.0, 25.0)), chart.series)
        assertEquals("Units by month", chart.title)
    }

    @Test fun changeLayoutPptx() = changeLayout("launch.pptx")
    @Test fun changeLayoutOdp() = changeLayout("launch.odp")
    private fun changeLayout(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(name, d.supportsLayoutChange)
        val before = d.objects(1).size
        val wordsBefore = d.deck().slides[1].shapes.flatMap { it.lines }.map { it.words }
        assertTrue(name, d.changeLayout(1, SlideLayouts.TWO_CONTENT))
        val back = reopen(d, "relayout-$name")
        val words = back.deck().slides[1].shapes.flatMap { it.lines }.map { it.words }
        assertTrue("$name words kept: $wordsBefore -> $words", words.containsAll(wordsBefore.filter { it.isNotBlank() }))
        val title = back.objects(1).first { it.label.contains("Agenda") }
        assertEquals(name, 0.06, title.x.toDouble(), 0.03)
        assertEquals(name, 0.06, title.y.toDouble(), 0.03)
        val body = back.objects(1).first { it.label.contains("Where we are") }
        assertEquals(name, 0.06, body.x.toDouble(), 0.03)
        assertEquals(name, 0.43, body.w.toDouble(), 0.04)
        assertTrue("$name a second column box was added", back.objects(1).size > before)
        // and back to a title slide: the title moves to the middle
        assertTrue(name, back.changeLayout(1, SlideLayouts.TITLE))
        val back2 = reopen(back, "relayout2-$name")
        val title2 = back2.objects(1).first { it.label.contains("Agenda") }
        assertTrue("$name title centred lower: $title2", title2.y > 0.2f)
        assertTrue(name, back2.deck().slides[1].shapes.flatMap { it.lines }.any { it.words.contains("Where we are") })
        assertFalse(name, back2.changeLayout(1, 99))
    }

    @Test fun tableMergeStylePptx() = tableMergeStyle("launch.pptx")
    @Test fun tableMergeStyleOdp() = tableMergeStyle("launch.odp")
    private fun tableMergeStyle(name: String) {
        val d = load(name, File(dir, name).readBytes())
        val id = d.addTable(0, 3, 3)!!
        val cells = listOf(listOf("Region", "Sales", "Growth"), listOf("North", "120", "4%"), listOf("South", "95", "2%"))
        assertTrue(name, d.setTable(0, id, cells))
        assertFalse(name, d.mergeTableCells(0, id, 0, 0, 0, 9))
        assertTrue(name, d.mergeTableCells(0, id, 0, 0, 0, 1))
        assertTrue(name, d.mergeTableCells(0, id, 1, 2, 2, 2))
        assertTrue(name, d.tableHasMergedCells(0, id))
        var grid = d.tableCells(0, id)!!
        assertEquals(name, 3, grid.size); assertTrue(name, grid.all { it.size == 3 })
        assertTrue(name, grid[0][0].contains("Region") && grid[0][0].contains("Sales"))
        assertEquals(name, "", grid[0][1]); assertEquals(name, "", grid[2][2])
        var back = reopen(d, "table-merge-$name")
        assertTrue(name, back.tableHasMergedCells(0, id))
        grid = back.tableCells(0, id)!!
        assertTrue(name, grid[0][0].contains("Region")); assertEquals(name, "", grid[0][1])
        val drawn = back.deck().slides[0].shapes.first { it.table != null }
        assertEquals(name, 3, drawn.table!!.size)
        // split both merges again (by a covered cell, and by the anchor)
        assertTrue(name, back.splitTableCell(0, id, 0, 1))
        assertTrue(name, back.splitTableCell(0, id, 1, 2))
        assertFalse(name, back.tableHasMergedCells(0, id))
        back = reopen(back, "table-split-$name")
        assertFalse(name, back.tableHasMergedCells(0, id))
        assertEquals(name, "North", back.tableCells(0, id)!![1][0])
        // style selection
        assertTrue(name, back.setTableStyle(0, id, "orange"))
        assertEquals(name, "orange", back.tableStyleOf(0, id))
        back = reopen(back, "table-style-$name")
        assertEquals(name, "orange", back.tableStyleOf(0, id))
        val styled = back.deck().slides[0].shapes.first { it.table != null }
        assertEquals(name, 0xFFED7D31.toInt(), styled.tableFill!![0][0])
        assertTrue(name, back.setTableStyle(0, id, "none"))
        assertNull(name, reopen(back, "table-nostyle-$name").tableStyleOf(0, id))
        assertFalse(name, back.setTableStyle(0, id, "polka-dot"))
    }

    @Test fun odpWriterFromScratch() {
        val title = SShape(0.06f, 0.06f, 0.88f, 0.16f, listOf(SLine("Written deck", 36f, bold = true))).also { it.key = 10 }
        val box = SShape(0.06f, 0.3f, 0.3f, 0.25f, listOf(SLine("Box", 20f)), fill = 0xFF4F7CAC.toInt(), geom = "roundRect").also { it.key = 11 }
        val oval = SShape(0.65f, 0.3f, 0.25f, 0.25f, fill = 0xFF70AD47.toInt(), geom = "ellipse").also { it.key = 12 }
        val conn = SShape(0.36f, 0.4f, 0.29f, 0.05f, geom = "bentConnector3", line = 0xFF404040.toInt()).also {
            it.key = 13; it.connector = SConnector(11, Sides.RIGHT, 12, Sides.LEFT) }
        val pic = SShape(0.06f, 0.62f, 0.2f, 0.2f, image = Picture(png, 1, 1)).also { it.altText = "A dot"; it.crop = SCrop(0.1f, 0f, 0f, 0f) }
        val table = SShape(0.35f, 0.62f, 0.4f, 0.25f, table = listOf(listOf("A", "B"), listOf("1", "2")))
        val chart = SShape(0.06f, 0.3f, 0.5f, 0.4f, chart = SChart(0, listOf("Q1", "Q2"), listOf("Sales" to listOf(3.0, 5.0)), "Sales"))
        val media = SShape(0.65f, 0.62f, 0.25f, 0.2f, image = Picture(png, 1, 1)).also {
            it.media = SMedia(MediaKinds.VIDEO, "video/mp4", mp4, Picture(png, 1, 1), "clip.mp4") }
        val deck = Deck(listOf(
            SlideM(listOf(title, box, oval, conn, pic, table, chart, media), bg = 0xFFFFF3E7.toInt(), notes = "Say hello\nThen this"),
            SlideM(listOf(SShape(0.06f, 0.06f, 0.88f, 0.16f, listOf(SLine("Hidden one", 32f, bold = true)))), hidden = true)))
        val bytes = ByteArrayOutputStream().also { Odp.write(deck, it) }.toByteArray()
        File("build/slide-round2").apply { mkdirs() }.resolve("written.odp").writeBytes(bytes)
        val entries = readZip(bytes.inputStream())
        assertEquals("application/vnd.oasis.opendocument.presentation", String(entries["mimetype"]!!))
        assertTrue(entries.keys.any { it.endsWith(".mp4") })
        val back = OdpDoc(readZip(bytes.inputStream()))
        val read = back.deck()
        assertEquals(2, read.slides.size)
        assertEquals(0xFFFFF3E7.toInt(), read.slides[0].bg)
        assertTrue(read.slides[1].hidden)
        assertTrue(read.slides[0].notes.contains("Say hello"))
        val words = read.slides[0].shapes.flatMap { it.lines }.map { it.words }
        assertTrue(words.toString(), words.any { it.contains("Written deck") } && words.any { it.contains("Box") })
        assertTrue(read.slides[0].shapes.any { it.fill == 0xFF4F7CAC.toInt() })
        assertTrue(read.slides[0].shapes.any { it.image?.bytes?.contentEquals(png) == true && it.altText == "A dot" })
        assertTrue(read.slides[0].shapes.any { it.table == listOf(listOf("A", "B"), listOf("1", "2")) })
        assertTrue(read.slides[0].shapes.any { it.chart?.title == "Sales" && it.chart?.series == listOf("Sales" to listOf(3.0, 5.0)) })
        assertTrue(read.slides[0].shapes.any { it.media?.bytes?.contentEquals(mp4) == true })
        val connObj = back.objects(0).first { it.connector != null }
        assertNotNull(connObj.connector?.startId); assertNotNull(connObj.connector?.endId)
        // and it edits like any other .odp
        assertTrue(back.addShape(0, "rect", 0xFF000000.toInt()))
        assertEquals(2, reopen(back, "written-edited.odp").deck().slides.size)
    }

    @Test fun pptxWriterMediaConnectorAltCrop() {
        val a = SShape(0.08f, 0.35f, 0.2f, 0.25f, fill = 0xFF4F7CAC.toInt()).also { it.key = 20 }
        val b = SShape(0.68f, 0.35f, 0.2f, 0.25f, fill = 0xFF70AD47.toInt(), geom = "ellipse").also { it.key = 21 }
        val conn = SShape(0.28f, 0.45f, 0.4f, 0.05f, geom = "bentConnector3", line = 0xFF404040.toInt()).also {
            it.key = 22; it.connector = SConnector(20, Sides.RIGHT, 21, Sides.LEFT) }
        val pic = SShape(0.08f, 0.68f, 0.2f, 0.2f, image = Picture(png, 1, 1)).also {
            it.altText = "A dot"; it.crop = SCrop(0.1f, 0.1f, 0f, 0f) }
        val media = SShape(0.4f, 0.65f, 0.35f, 0.25f, image = Picture(png, 1, 1)).also {
            it.media = SMedia(MediaKinds.VIDEO, "video/mp4", mp4, Picture(png, 1, 1), "clip.mp4") }
        val bytes = ByteArrayOutputStream().also { Pptx.write(Deck(listOf(SlideM(listOf(a, b, conn, pic, media)))), it) }.toByteArray()
        File("build/slide-round2").apply { mkdirs() }.resolve("written.pptx").writeBytes(bytes)
        val back = PptxDoc(readZip(bytes.inputStream()))
        val shapes = back.deck().slides[0].shapes
        assertTrue(shapes.any { it.media?.bytes?.contentEquals(mp4) == true })
        assertTrue(shapes.any { it.altText == "A dot" && it.crop != null })
        val connObj = back.objects(0).first { it.connector != null }
        assertEquals(back.objects(0)[0].id, connObj.connector?.startId)
        assertEquals(back.objects(0)[1].id, connObj.connector?.endId)
        val entries = readZip(bytes.inputStream())
        assertTrue(entries.keys.any { it.endsWith(".mp4") })
        assertTrue(entries.values.any { String(it).contains("mediacall") })
    }
}
