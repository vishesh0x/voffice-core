package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream

/** Very large text files open with little memory, keep their text exactly, and do not make undo copy the whole document. */
class LargeFilesTest {
    private fun used(): Long { repeat(3) { System.gc(); Thread.sleep(80) }; val r = Runtime.getRuntime(); return r.totalMemory() - r.freeMemory() }
    private fun log(lines: Int) = buildString { for (i in 0 until lines) append("Line ").append(i).append(" of a large log file with some words in it, ok.\n") }

    /** 300,000 lines (17.6 MB) used about 400 MB before; each paragraph now costs well under 1 KB. */
    @Test fun aLargeTextFileUsesLittleMemory() {
        val bytes = log(300_000).toByteArray()
        val base = used()
        val m = Formats.readDoc(bytes.inputStream(), "txt")
        val perPara = (used() - base) / m.paras.size
        assertEquals(300_001, m.paras.size)
        assertTrue("$perPara bytes a paragraph", perPara < 700)
        assertEquals(3_900_000, m.wordCount)
    }

    /** A 5 MB line becomes pieces of at most 4,000 characters, and saving as text gives back the same bytes. */
    @Test fun aVeryLongLineIsCutAndSavedBackWhole() {
        val line = buildString { var i = 0; while (length < 5_000_000) { append("word").append(i++ % 97).append(if (i % 13 == 0) "\t" else " ") } }
        val text = "Head\n" + line + "\nTail 😀 end\n"
        val m = Formats.readDoc(text.toByteArray().inputStream(), "txt")
        assertTrue(m.paras.size > 1_000)
        assertTrue(m.paras.all { it.text.length <= Docx.LINE_CUT })
        val out = ByteArrayOutputStream(); Formats.writeDoc(m, "a.txt", out)
        assertEquals(text, out.toString(Charsets.UTF_8.name()))
        assertEquals(text.split(Regex("\\s+")).count { it.isNotEmpty() }, m.wordCount)
    }

    /** A line of emoji is not cut between the two halves of one character. */
    @Test fun aCutDoesNotSplitACharacter() {
        val line = "😀".repeat(5_000)
        val ps = Docx.cutLongLine(line)
        assertTrue(ps.size > 1)
        assertTrue(ps.none { Character.isHighSurrogate(it.text.last()) })
        assertEquals(line, ps.joinToString("") { it.text })
    }

    /** A text file over the limit stops with a plain message instead of filling the memory. */
    @Test fun aHugeTextFileSaysItIsTooLarge() {
        val endless = object : InputStream() {
            var n = 0L
            override fun read(): Int = if (n++ < Docx.TEXT_LIMIT + 10L) 'a'.code else -1
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                val left = Docx.TEXT_LIMIT + 10L - n; if (left <= 0) return -1
                val k = minOf(len.toLong(), left).toInt(); b.fill('a'.code.toByte(), off, off + k); n += k; return k
            }
        }
        val e = runCatching { Formats.readDoc(endless, "txt") }.exceptionOrNull()
        assertTrue("$e", e is IOException && e.message!!.contains("too large"))
    }

    /** Undo steps of a large document share the paragraphs that did not change, and undo still gives back each step. */
    @Test fun undoOfALargeDocumentKeepsLittle() {
        val m = Formats.readDoc(log(100_000).toByteArray().inputStream(), "txt")
        val h = DocHistory(m)
        val base = used()
        for (k in 1..30) { m.paras[k].runs = listOf(Run("edit $k")); h.record() }
        val grown = used() - base
        assertTrue("$grown bytes for 30 steps", grown < 30_000_000)
        assertTrue(h.undo()); assertEquals("Line 30 of a large log file with some words in it, ok.", m.paras[30].text)
        assertEquals("edit 29", m.paras[29].text)
    }

    /** Find in a long document stops at the limit it is given instead of making a million match objects. */
    @Test fun findStopsAtItsLimit() {
        val m = Formats.readDoc(log(100_000).toByteArray().inputStream(), "txt")
        val t = System.nanoTime()
        val hits = m.matches("e", limit = 10_001)
        assertEquals(10_001, hits.size)
        assertTrue("took ${(System.nanoTime() - t) / 1_000_000} ms", (System.nanoTime() - t) / 1_000_000 < 2_000)
        assertEquals(Triple(0, 3, 4), hits.first())                  // the e of "Line"
        assertEquals(m.matches("Line 99999 ").single().first, 99_999)
    }

    /** Find in a large sheet keeps at most the limit, in row order. */
    @Test fun sheetFindKeepsALimit() {
        val sh = Sheet("Big")
        for (r in 0 until 20_000) for (c in 0 until 5) sh.set(r, c, "v$r-$c")
        val hits = findCells(sh, "v", 10_000)
        assertEquals(10_000, hits.size)
        assertEquals(0 to 0, hits.first()); assertEquals(1_999 to 4, hits.last())
    }

    /** Undo of a large sheet keeps fewer steps, so 40 steps of 500,000 cells (about 1.4 GB) cannot fill the memory. */
    @Test fun sheetUndoKeepsLessForLargeSheets() {
        val big = SheetSnap((0L until 500_000L).associateWith { "x" }, emptyMap())
        val stack = ArrayList<Pair<Int, SheetSnap>>()
        repeat(40) { stack += 0 to big; SheetSnap.trim(stack) }
        assertEquals(3, stack.size)
        assertTrue(stack.sumOf { it.second.size } <= SheetSnap.UNDO_ENTRIES)
        val small = ArrayList<Pair<Int, SheetSnap>>()
        repeat(50) { small += 0 to SheetSnap(mapOf(1L to "a"), emptyMap()); SheetSnap.trim(small) }
        assertEquals(40, small.size)
        val huge = arrayListOf(0 to SheetSnap((0L until 2_000_000L).associateWith { "x" }, emptyMap())); SheetSnap.trim(huge)
        assertEquals(1, huge.size)                                     // the newest step stays, even when it is larger than the limit
    }
}
