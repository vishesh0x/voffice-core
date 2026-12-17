package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.ArchiveEntry
import `in`.visheshraghuvanshi.voffice.core.FileSort
import `in`.visheshraghuvanshi.voffice.core.FontFiles
import `in`.visheshraghuvanshi.voffice.core.UndoStack
import `in`.visheshraghuvanshi.voffice.core.ZipFiles
import `in`.visheshraghuvanshi.voffice.core.nameMatches
import `in`.visheshraghuvanshi.voffice.core.sortFiles
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class PlatformLogicTest {
    private data class F(val name: String, val size: Long, val time: Long)

    @Test fun sortsEveryWay() {
        val files = listOf(F("b10.txt", 30, 3), F("B2.txt", 10, 1), F("a.pdf", 20, 2))
        fun names(order: FileSort) = sortFiles(files, order, F::name, F::size, F::time).map { it.name }
        assertEquals(listOf("a.pdf", "B2.txt", "b10.txt"), names(FileSort.NAME_ASC))
        assertEquals(listOf("b10.txt", "B2.txt", "a.pdf"), names(FileSort.NAME_DESC))
        assertEquals(listOf("b10.txt", "a.pdf", "B2.txt"), names(FileSort.DATE_DESC))
        assertEquals(listOf("B2.txt", "a.pdf", "b10.txt"), names(FileSort.DATE_ASC))
        assertEquals(listOf("b10.txt", "a.pdf", "B2.txt"), names(FileSort.SIZE_DESC))
        assertEquals(listOf("B2.txt", "a.pdf", "b10.txt"), names(FileSort.SIZE_ASC))
        assertEquals(listOf("a.pdf", "B2.txt", "b10.txt"), names(FileSort.TYPE))
    }

    @Test fun nameSearchNeedsEveryToken() {
        assertTrue(nameMatches("Q3 Report final.docx", "report q3"))
        assertTrue(nameMatches("anything", "  "))
        assertFalse(nameMatches("Q3 Report.docx", "report q4"))
    }

    @Test fun undoRedoStack() {
        val s = UndoStack<String>(limit = 2)
        assertNull(s.undo("now"))
        s.record("a"); s.record("b"); s.record("c") // limit drops "a"
        assertEquals(2, s.undoDepth)
        assertEquals("c", s.undo("d"))
        assertEquals("b", s.undo("c"))
        assertNull(s.undo("b"))
        assertEquals("c", s.redo("b"))
        s.record("x") // new change clears redo
        assertFalse(s.canRedo)
        s.clear(); assertFalse(s.canUndo)
    }

    @Test fun zipRoundTripDedupesAndSanitises() {
        val out = ByteArrayOutputStream()
        val n = ZipFiles.zip(
            listOf(
                ArchiveEntry("a.txt", "one".toByteArray()),
                ArchiveEntry("a.txt", "two".toByteArray()),
                ArchiveEntry("../evil.txt", "x".toByteArray()),
                ArchiveEntry("dir/b.txt", "three".toByteArray()),
            ), out,
        )
        assertEquals(3, n)
        val back = ZipFiles.unzip(ByteArrayInputStream(out.toByteArray()))
        assertEquals(listOf("a.txt", "a (1).txt", "dir/b.txt"), back.map { it.name })
        assertEquals("two", String(back[1].bytes))
    }

    @Test fun zipStreamingOpensLazilyAndSkipsUnopenable() {
        val opened = mutableListOf<String>()
        val big = ByteArray(300_000) { (it % 251).toByte() }   // larger than the copy chunk
        val out = ByteArrayOutputStream()
        val n = ZipFiles.zipStreaming(
            listOf(
                "big.bin" to { opened += "big"; big.inputStream() },
                "gone.txt" to { opened += "gone"; throw java.io.FileNotFoundException("gone") },
                "big.bin" to { opened += "big2"; "small".byteInputStream() },
            ), out,
        )
        assertEquals(2, n)
        assertEquals(listOf("big", "gone", "big2"), opened)
        val back = ZipFiles.unzip(ByteArrayInputStream(out.toByteArray()))
        assertEquals(listOf("big.bin", "big (1).bin"), back.map { it.name })
        assertTrue(big.contentEquals(back[0].bytes))
        assertEquals("small", String(back[1].bytes))
    }

    @Test fun dedupeNameIsCaseInsensitive() {
        val taken = mutableSetOf<String>()
        assertEquals("Report.docx", ZipFiles.dedupeName("Report.docx", taken))
        assertEquals("report (1).docx", ZipFiles.dedupeName("report.docx", taken))
        assertEquals("README (1)", ZipFiles.dedupeName("README", mutableSetOf("readme")))
    }

    @Test fun unzipDropsTraversalAndCapsEntries() {
        val out = ByteArrayOutputStream()
        ZipOutputStream(out).use { z ->
            z.putNextEntry(ZipEntry("../../etc/passwd")); z.write(1); z.closeEntry()
            z.putNextEntry(ZipEntry("ok.txt")); z.write("hi".toByteArray()); z.closeEntry()
        }
        assertEquals(listOf("ok.txt"), ZipFiles.unzip(ByteArrayInputStream(out.toByteArray())).map { it.name })

        val many = ByteArrayOutputStream()
        ZipOutputStream(many).use { z ->
            repeat(ZipFiles.MAX_ENTRIES + 1) { i -> z.putNextEntry(ZipEntry("f$i.txt")); z.write(1); z.closeEntry() }
        }
        try {
            ZipFiles.unzip(ByteArrayInputStream(many.toByteArray())); fail("expected IOException")
        } catch (_: IOException) { }
    }

    @Test fun fontMagicAndFamily() {
        assertTrue(FontFiles.isFont(byteArrayOf(0, 1, 0, 0, 0, 0)))
        assertTrue(FontFiles.isFont("OTTO....".toByteArray()))
        assertTrue(FontFiles.isFont("ttcf....".toByteArray()))
        assertFalse(FontFiles.isFont("PK\u0003\u0004....".toByteArray()))
        assertEquals("otf", FontFiles.extensionFor("OTTO".toByteArray(), "x.ttf"))
        assertNull(FontFiles.familyName(byteArrayOf(0, 1, 0, 0)))
        // Minimal sfnt with one 'name' table: Windows record, nameID 1 = "Test Sans".
        val name = "Test Sans".toByteArray(Charsets.UTF_16BE)
        val table = ByteArrayOutputStream().apply {
            write(byteArrayOf(0, 0, 0, 1, 0, 18)) // format, count=1, storage offset=18
            write(byteArrayOf(0, 3, 0, 1, 0x04, 0x09, 0, 1, 0, name.size.toByte(), 0, 0))
            write(name)
        }.toByteArray()
        val font = ByteArrayOutputStream().apply {
            write(byteArrayOf(0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0)) // sfnt header, 1 table
            write("name".toByteArray()); write(byteArrayOf(0, 0, 0, 0))
            write(byteArrayOf(0, 0, 0, 28)) // offset
            write(byteArrayOf(0, 0, 0, table.size.toByte()))
            write(table)
        }.toByteArray()
        assertEquals("Test Sans", FontFiles.familyName(font))
    }
}
