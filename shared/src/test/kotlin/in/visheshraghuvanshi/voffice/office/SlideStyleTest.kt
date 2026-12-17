package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideFill
import documents.core.SlideLine
import documents.core.SlideRect
import documents.core.SlideShapeStyle
import documents.core.slideBuiltinThemes
import documents.core.slideDefaultShadow
import documents.core.slideRescale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Shape look (gradient and radial fills, transparency, outline width, the seven dashes, arrow ends, drop shadow), slide backgrounds
 * (gradient, picture, apply to all), themes and slide size, each kept through saving and reopening a .pptx and an .odp. Saved files
 * go to build/slide-style, to open in PowerPoint and LibreOffice.
 */
class SlideStyleTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun open(name: String) = load(name, File(dir, name).readBytes())
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-style").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }
    private fun newShape(d: DeckDoc, kind: String = "rect"): Int { assertTrue(d.addShape(0, kind, 0xFF4F7CAC.toInt())); return d.objects(0).last().id }
    private fun style(fill: SlideFill? = null, line: SlideLine? = null, shadow: Boolean = false) = SlideShapeStyle(fill, line, if (shadow) slideDefaultShadow() else null, false, false)
    private fun line(color: Int, width: Float, dash: Int = 0, head: Int = 0, tail: Int = 0) = SlideLine(color, width, dash.toUByte(), head.toUByte(), tail.toUByte())

    @Test fun pptxLook() = look("launch.pptx")
    @Test fun odpLook() = look("launch.odp")

    private fun look(name: String) {
        val d = open(name)
        assertTrue(d.supportsStyles)
        val grad = newShape(d); val radial = newShape(d); val clear = newShape(d); val arrow = newShape(d, "line")
        d.setShapeStyle(0, grad, style(SlideLook.linear(0xFF102030.toInt(), 0xFFF0E0D0.toInt(), 90f), line(0xFFC4421A.toInt(), 3f, dash = 2), shadow = true))
        d.setShapeStyle(0, radial, style(SlideLook.radial(0xFFFFFFFF.toInt(), 0xFF2E7D32.toInt())))
        d.setShapeStyle(0, clear, style(SlideLook.solid(0x80FF0000.toInt()), line(0xFF000000.toInt(), 0.75f)))
        d.setShapeStyle(0, arrow, style(line = line(0xFF000000.toInt(), 2.25f, head = 3, tail = 1)))
        val back = reopen(d, "look-$name")

        val g = back.shapeStyle(0, grad)!!
        assertEquals(name, SlideLook.LINEAR, g.fill!!.kind.toInt())
        assertEquals(name, 90f, g.fill!!.angleDeg, 0.5f)
        assertEquals(name, listOf(0xFF102030.toInt(), 0xFFF0E0D0.toInt()), g.fill!!.stops.map { it.color })
        assertEquals(name, 3f, g.line!!.widthPt, 0.05f); assertEquals(name, 2, g.line!!.dash.toInt()); assertEquals(name, 0xFFC4421A.toInt(), g.line!!.color)
        val sh = g.shadow; assertNotNull("$name shadow", sh)
        assertEquals(name, slideDefaultShadow().distPt, sh!!.distPt, 0.1f); assertTrue(name, (sh.color ushr 24) in 0x64..0x68)

        val r = back.shapeStyle(0, radial)!!.fill!!
        assertEquals(name, SlideLook.RADIAL, r.kind.toInt())
        assertEquals(name, setOf(0xFFFFFFFF.toInt(), 0xFF2E7D32.toInt()), r.stops.map { it.color }.toSet())

        val c = back.shapeStyle(0, clear)!!
        assertEquals(name, 0xFF0000, c.fill!!.color and 0xFFFFFF); assertTrue(name, (c.fill!!.color ushr 24) in 0x7E..0x82)
        assertNull("$name: shadow off", c.shadow)

        val a = back.shapeStyle(0, arrow)!!.line!!
        assertEquals(name, 3, a.head.toInt()); assertEquals(name, 1, a.tail.toInt())

        // drawn with the look: the shapes on the slide carry it
        val drawn = back.deck().slides[0].shapes.mapNotNull { it.look }
        assertTrue(name, drawn.any { it.fill?.kind?.toInt() == SlideLook.LINEAR && it.shadow != null })
        assertTrue(name, drawn.any { it.fill?.kind?.toInt() == SlideLook.RADIAL })
        assertTrue(name, drawn.any { it.fill?.kind?.toInt() == SlideLook.SOLID && (it.fill!!.color ushr 24) in 0x7E..0x82 })

        // every dash, and taking the shadow off again
        for (k in 0..6) {
            d.setShapeStyle(0, grad, style(line = line(0xFF000000.toInt(), 1.5f, dash = k)))
            assertEquals("$name dash $k", k, d.shapeStyle(0, grad)!!.line!!.dash.toInt())
        }
        assertNull(name, d.shapeStyle(0, grad)!!.shadow)
        assertEquals("$name: fill kept when only the line changes", SlideLook.LINEAR, d.shapeStyle(0, grad)!!.fill!!.kind.toInt())
        assertEquals(name, 6, reopen(d, "dash-$name").shapeStyle(0, grad)!!.line!!.dash.toInt())
    }

    @Test fun pptxBackgrounds() = backgrounds("launch.pptx")
    @Test fun odpBackgrounds() = backgrounds("launch.odp")

    private fun png(): ImageBlock {
        val img = java.awt.image.BufferedImage(8, 4, java.awt.image.BufferedImage.TYPE_INT_RGB).apply { for (x in 0 until 8) for (y in 0 until 4) setRGB(x, y, 0x3366AA) }
        val b = ByteArrayOutputStream().also { javax.imageio.ImageIO.write(img, "png", it) }.toByteArray()
        return ImageBlock.from(b)!!
    }

    private fun backgrounds(name: String) {
        val d = open(name)
        val n = d.deck().slides.size
        assertTrue("$name needs two slides", n >= 2)
        d.setBackgroundFill(0, SlideLook.linear(0xFF0B1020.toInt(), 0xFF5B8DEF.toInt(), 45f))
        d.setBackgroundPicture(1, png())
        var back = reopen(d, "bg-$name")
        val first = back.deck().slides[0].shapes.first()
        assertEquals(name, SlideLook.LINEAR, first.look?.fill?.kind?.toInt())
        assertEquals(name, 0xFF0B1020.toInt(), first.look!!.fill!!.stops.first().color)
        assertNotNull("$name picture background", back.deck().slides[1].shapes.first().image)
        // the picture on every slide
        back.applyBackgroundToAll(1)
        back = reopen(back, "bg-all-$name")
        for (i in 0 until n) assertNotNull("$name slide $i", back.deck().slides[i].shapes.first().image)
        // a plain colour takes the picture's place
        back.setBackgroundFill(0, SlideLook.solid(0xFF203040.toInt()))
        back = reopen(back, "bg-solid-$name")
        assertEquals(name, 0xFF203040.toInt(), back.deck().slides[0].bg)
    }

    @Test fun pptxTheme() = theme("launch.pptx")
    @Test fun odpTheme() = theme("launch.odp")

    private fun theme(name: String) {
        val d = open(name)
        val t = slideBuiltinThemes().first { it.name == "Midnight" }
        d.applyTheme(t)
        val back = reopen(d, "theme-$name")
        val got = back.theme()
        assertNotNull(name, got)
        assertEquals(name, t.colors.map { it and 0xFFFFFF }, got!!.colors.map { it and 0xFFFFFF })
        if (name.endsWith(".pptx")) { assertEquals(name, t.majorFont, got.majorFont); assertEquals(name, t.minorFont, got.minorFont) }
        else assertEquals("$name master background", t.colors[1], back.deck().slides.last().bg)
    }

    @Test fun pptxSize() = size("launch.pptx")
    @Test fun odpSize() = size("launch.odp")

    private fun size(name: String) {
        val d = open(name)
        val before = d.deck(); val o = d.objects(0).first()
        d.setSlideSize(720f, 540f, 1)
        val back = reopen(d, "size-$name")
        val after = back.deck()
        assertEquals(name, 720f, after.wPt, 0.5f); assertEquals(name, 540f, after.hPt, 0.5f)
        assertEquals(name, "4:3", documents.core.slideRatioLabel(after.wPt, after.hPt))
        val want = slideRescale(SlideRect(o.x, o.y, o.w, o.h), before.wPt, before.hPt, 720f, 540f, 1.toUByte())
        val got = back.objects(0).first { it.id == o.id }
        assertEquals(name, want.x, got.x, 0.01f); assertEquals(name, want.y, got.y, 0.01f); assertEquals(name, want.w, got.w, 0.01f); assertEquals(name, want.h, got.h, 0.01f)
        // stretching keeps every object where it was on the slide
        back.setSlideSize(960f, 540f, 0)
        val s = reopen(back, "size2-$name").objects(0).first { it.id == o.id }
        assertEquals(name, got.x, s.x, 0.01f); assertEquals(name, got.w, s.w, 0.01f)
    }
}
