package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * The grouped Shape menu, flips, drawing order and groups, in .pptx and .odp: each survives saving and opening again (in the
 * objects list the editor shows and in the slide as drawn).
 */
class SlideShapesArrangeTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun open(name: String) = load(name, File(dir, name).readBytes())
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/slide-shapes").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }
    private val blue = 0xFF4F7CAC.toInt()

    @Test fun everyMenuShapePptx() = menu("launch.pptx")
    @Test fun everyMenuShapeOdp() = menu("launch.odp")
    /** Every preset of every menu group comes back with the same preset name, as an object and as drawn. */
    private fun menu(name: String) {
        val all = SlideShapes.menu.flatMap { it.second }
        assertTrue("the menu has the shared engine's presets", all.size > 100)
        val d = open(name)
        d.addSlide(0, SlideLayouts.BLANK, emptyList())
        val ends = HashMap<Int, Pair<Int, Int>>()
        all.forEachIndexed { i, k ->
            val id = if (SlideShapes.isLine(k)) d.addLine(1, k, blue, if (k == "straightConnector1") 4 else 0, if (k == "straightConnector1") 1 else 0)?.also { ends[it] = d.objects(1).first { o -> o.id == it }.head to d.objects(1).first { o -> o.id == it }.tail }
                else { assertTrue(d.addShape(1, k, blue)); d.objects(1).last().id }
            assertNotNull("$name $k", id)
            d.updateObject(1, id!!, (i % 12) * 0.08f, (i / 12) * 0.08f, 0.07f, 0.07f, null)
        }
        val back = reopen(d, "menu-$name")
        val objs = back.objects(1)
        assertEquals(name, all, objs.map { it.kind })
        assertEquals(name, all, back.deck().slides[1].shapes.map { it.geom })
        val arrow = objs.first { it.kind == "straightConnector1" }
        assertEquals("$name arrow ends", 4 to 1, arrow.head to arrow.tail)
        assertEquals(4 to 1, back.deck().slides[1].shapes.first { it.geom == "straightConnector1" }.let { it.head to it.tail })
        // line ends change and stay
        back.setLineEnds(1, arrow.id, 0, 5)
        val again = reopen(back, "ends-$name").objects(1).first { it.id == arrow.id }
        assertEquals(name, 0 to 5, again.head to again.tail)
    }

    @Test fun flipPptx() = flip("launch.pptx")
    @Test fun flipOdp() = flip("launch.odp")
    private fun flip(name: String) {
        val d = open(name)
        assertTrue(d.supportsFlip)
        d.addShape(0, "rightArrow", blue); val id = d.objects(0).last().id
        d.flipObject(0, id, true)
        var back = reopen(d, "flip-$name")
        back.objects(0).first { it.id == id }.let { assertTrue(name, it.flipH); assertFalse(name, it.flipV) }
        back.deck().slides[0].shapes.last { it.geom == "rightArrow" }.let { assertTrue(name, it.flipH) }
        back.flipObject(0, id, false); back.flipObject(0, id, true)
        back = reopen(back, "flip2-$name")
        back.objects(0).first { it.id == id }.let { assertFalse(name, it.flipH); assertTrue(name, it.flipV) }
        assertTrue(name, back.deck().slides[0].shapes.last { it.geom == "rightArrow" }.flipV)
    }

    @Test fun orderPptx() = order("launch.pptx")
    @Test fun orderOdp() = order("launch.odp")
    private fun order(name: String) {
        val d = open(name)
        d.addSlide(0, SlideLayouts.BLANK, emptyList())
        listOf("rect", "ellipse", "triangle", "star5").forEach { d.addShape(1, it, blue) }
        fun kinds(x: DeckDoc) = x.objects(1).map { it.kind }
        val star = d.objects(1).first { it.kind == "star5" }.id
        d.orderObjects(1, listOf(star), 3)   // to the back
        var back = reopen(d, "back-$name")
        assertEquals(name, listOf("star5", "rect", "ellipse", "triangle"), kinds(back))
        val rect = back.objects(1).first { it.kind == "rect" }.id
        back.orderObjects(1, listOf(rect), 2)   // to the front
        back = reopen(back, "front-$name")
        assertEquals(name, listOf("star5", "ellipse", "triangle", "rect"), kinds(back))
        assertEquals(name, listOf("star5", "ellipse", "triangle", "rect"), back.deck().slides[1].shapes.map { it.geom })
        val tri = back.objects(1).first { it.kind == "triangle" }.id
        back.orderObjects(1, listOf(tri), 1)   // one step back
        assertEquals(name, listOf("star5", "triangle", "ellipse", "rect"), kinds(back))
    }

    @Test fun groupPptx() = group("launch.pptx")
    @Test fun groupOdp() = group("launch.odp")
    private fun group(name: String) {
        val d = open(name)
        assertTrue(d.supportsGroups)
        d.addSlide(0, SlideLayouts.BLANK, emptyList())
        d.addShape(1, "rect", blue); val a = d.objects(1).last().id
        d.updateObject(1, a, 0.1f, 0.1f, 0.2f, 0.2f, null)
        d.addShape(1, "ellipse", blue); val b = d.objects(1).last().id
        d.updateObject(1, b, 0.5f, 0.4f, 0.2f, 0.3f, null)
        val g = d.groupObjects(1, listOf(a, b))
        assertNotNull(name, g)
        var back = reopen(d, "group-$name")
        val go = back.objects(1).single()
        assertEquals(name, "group", go.kind)
        assertEquals(name, 0.1f, go.x, 0.005f); assertEquals(name, 0.1f, go.y, 0.005f); assertEquals(name, 0.6f, go.w, 0.005f); assertEquals(name, 0.6f, go.h, 0.005f)
        assertEquals(name, listOf("rect", "ellipse"), back.deck().slides[1].shapes.map { it.geom })
        // the group moves and grows as one, then comes apart where it was put
        back.updateObject(1, go.id, 0.2f, 0.2f, 0.3f, 0.3f, null)
        back = reopen(back, "moved-$name")
        val kids = back.ungroupObject(1, back.objects(1).single().id)
        assertEquals(name, 2, kids.size)
        back = reopen(back, "ungroup-$name")
        val objs = back.objects(1)
        assertEquals(name, listOf("rect", "ellipse"), objs.map { it.kind })
        assertEquals(name, 0.2f, objs[0].x, 0.005f); assertEquals(name, 0.1f, objs[0].w, 0.005f)
        assertEquals(name, 0.4f, objs[1].x, 0.005f); assertEquals(name, 0.35f, objs[1].y, 0.005f); assertEquals(name, 0.15f, objs[1].h, 0.005f)
    }
}
