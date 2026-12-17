package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Shapes that came with the file, not only ones added here: a title placeholder moved and aligned, a shape duplicated, fill and
 * outline set and cleared, rotation (pptx), all kept through saving and reopening. Saved files go to build/shape-edit.
 */
class ShapeEditTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(name: String, b: ByteArray): DeckDoc = if (name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream()))
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        File("build/shape-edit").apply { mkdirs() }.resolve(name).writeBytes(b)
        return load(name, b)
    }

    @Test fun pptx() = shapes("launch.pptx")
    @Test fun odp() = shapes("launch.odp")

    private fun shapes(name: String) {
        val d = load(name, File(dir, name).readBytes())
        assertTrue(d.editsAllObjects)
        val objs = d.objects(0)
        assertTrue("$name: shapes from the file are listed", objs.any { it.fromFile })
        val textBefore = d.deck().slides[0].shapes.flatMap { it.lines }.map { it.text }.filter { it.isNotBlank() }
        val first = objs.first { it.fromFile && it.kind == "text" }
        // move it to the bottom right corner, keeping the size
        d.updateObject(0, first.id, 1f - first.w, 1f - first.h, first.w, first.h, null)
        // a copy, offset from the original
        val copyId = d.duplicateObject(0, first.id)
        assertNotNull(copyId)
        d.setFill(0, first.id, 0xFF4F7CAC.toInt())
        d.setOutline(0, first.id, 0xFFE07A5F.toInt())
        if (d.supportsRotation) d.setRotation(0, first.id, 15f)
        val back = reopen(d, "shapes-$name")
        val moved = back.objects(0).first { it.id == first.id }
        assertEquals(name, 1f - first.w, moved.x, 0.01f); assertEquals(name, 1f - first.h, moved.y, 0.01f); assertEquals(name, first.w, moved.w, 0.01f)
        assertEquals(name, 0xFF4F7CAC.toInt(), moved.color)
        assertEquals(name, 0xFFE07A5F.toInt(), moved.outline)
        if (back.supportsRotation) assertEquals(name, 15f, moved.rotation, 0.1f)
        val copy = back.objects(0).first { it.id == copyId }
        assertEquals(name, first.w, copy.w, 0.01f)
        assertEquals(name, objs.size + 1, back.objects(0).size)
        // the copy carries the text, so it appears twice
        val textAfter = back.deck().slides[0].shapes.flatMap { it.lines }.map { it.text }.filter { it.isNotBlank() }
        assertTrue(name, textAfter.size > textBefore.size)
        // clear them again, and remove the copy
        back.setFill(0, first.id, null); back.setOutline(0, first.id, null); back.removeObject(0, copyId!!)
        val again = reopen(back, "again-$name")
        val o = again.objects(0).first { it.id == first.id }
        assertNull(name, o.color); assertNull(name, o.outline)
        assertEquals(name, objs.size, again.objects(0).size)
    }
}
