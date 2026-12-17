package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TableTest {
    private fun tableDoc(): DocModel {
        val p = Para().also { it.table = TableData(listOf(listOf("Name", "Qty"), listOf("Pen", "2"))) }
        return DocModel(listOf(Para(PStyle.BODY, "Intro"), p))
    }

    @Test fun blankTableHasRequestedShape() { val t = TableData.blank(2, 3); assertEquals(2, t.rowCount); assertEquals(3, t.colCount) }

    @Test fun rowsAndColumnsCanBeAddedAndRemoved() {
        val t = TableData.blank(2, 2)
        t.addRow(1); t.addCol(1)
        assertEquals(3, t.rowCount); assertEquals(3, t.colCount)
        t.cells.forEach { assertEquals(3, it.size) }
        t.delRow(0); t.delCol(0)
        assertEquals(2, t.rowCount); assertEquals(2, t.colCount)
    }

    @Test fun lastRowAndColumnAreKept() {
        val t = TableData.blank(1, 1); t.delRow(0); t.delCol(0)
        assertEquals(1, t.rowCount); assertEquals(1, t.colCount)
    }

    @Test fun plainTextExportsKeepRows() {
        assertEquals("Intro\nName\tQty\nPen\t2", Docx.toPlain(tableDoc()))
        assertEquals(listOf("Intro", "Name\tQty", "Pen\t2"), tableDoc().flatText().map { it.text })
    }

    @Test fun markdownUsesPipeTable() {
        val md = Docx.toMarkdown(tableDoc())
        assertTrue(md.contains("| Name | Qty |\n| --- | --- |\n| Pen | 2 |"))
    }

    @Test fun tableWordsAreCounted() = assertEquals(5, tableDoc().wordCount)

    @Test fun linesAndColumnWidthsSurviveDocxOdtRtf() {
        for (lines in listOf(false, true)) {
            val t = TableData(listOf(listOf("Your Name", "123 Your Street"), listOf("Experience", "Skills")), lines, listOf(7170f, 3300f))
            assertEquals(listOf(7170f / 10470f, 3300f / 10470f), t.fractions())
            val m = DocModel(listOf(Para(PStyle.BODY, "Intro"), Para().also { it.table = t }))
            for (ext in listOf("docx", "odt", "rtf")) {
                val bytes = java.io.ByteArrayOutputStream().also { Formats.writeDoc(m, "x.$ext", it) }.toByteArray()
                val back = Formats.readDoc(bytes.inputStream(), ext).paras.firstNotNullOfOrNull { it.table } ?: error("$ext lines=$lines: no table in " + String(bytes).takeLast(1500))
                assertEquals("$ext lines=$lines", lines, back.borders)
                back.fractions().zip(t.fractions()).forEach { (a, b) -> assertEquals("$ext widths", b, a, 0.01f) }
                assertEquals(ext, "Skills", back.cells[1][1])
            }
        }
        val t = TableData(listOf(listOf("a", "b", "c")), widths = listOf(1f, 2f, 1f))
        t.delCol(1); assertEquals(listOf(0.5f, 0.5f), t.fractions())
        t.addCol(1); assertEquals(3, t.widths.size)
        val snap = t.snap(); t.borders = false; assertEquals(true, snap.toTable().borders)
    }

    /** Cells keep their own fonts, sizes, colours and alignment through .docx and .odt, until their text is edited. */
    @Test fun formattedCellsSurviveDocxAndOdt() {
        val title = Para(PStyle.H2, listOf(Run("Skills", b = true, size = 14f, color = 0xFF1155CC.toInt()))).also { it.align = 1 }
        val body = Para(PStyle.BODY, listOf(Run("Kotlin, "), Run("Rust", i = true, color = 0xFFC00000.toInt())))
        val t = TableData(listOf(listOf("Skills\nKotlin, Rust", "plain")), borders = false)
        t.rich[TableData.richKey(0, 0)] = listOf(title, body)
        assertEquals(listOf(title, body), t.richAt(0, 0))
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("Before"))), Para().also { it.table = t }))
        for (fmt in listOf("docx", "odt")) {
            val bytes = java.io.ByteArrayOutputStream().also { if (fmt == "docx") Docx.write(m, it) else Odf.writeOdt(m, it) }.toByteArray()
            val back = (if (fmt == "docx") Docx.read(bytes.inputStream()) else Odf.readOdt(bytes.inputStream())).paras.first { it.table != null }.table!!
            assertEquals(fmt, "Skills\nKotlin, Rust", back.cells[0][0]); assertEquals(fmt, "plain", back.cells[0][1])
            val ps = back.richAt(0, 0)!!
            val head = ps[0].runs.single(); assertTrue(fmt, head.b); assertEquals(fmt, 14f, head.size, 0.1f); assertEquals(fmt, 0xFF1155CC.toInt(), head.color); assertEquals(fmt, 1, ps[0].align)
            val rust = ps[1].runs.first { it.text == "Rust" }; assertTrue(fmt, rust.i); assertEquals(fmt, 0xFFC00000.toInt(), rust.color)
            // Editing the text drops the cell's formatting; adding a row above moves it down with its cell.
            back.addRow(0); assertEquals(fmt, "Skills", back.richAt(1, 0)!![0].text)
            back.cells[1][0] = "Changed"; assertEquals(null, back.richAt(1, 0))
        }
    }
}
