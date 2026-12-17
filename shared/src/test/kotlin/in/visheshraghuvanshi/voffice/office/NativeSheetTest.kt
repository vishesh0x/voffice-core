package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Runs the Kotlin <-> Rust glue against the real native library (host build). Guards the record mapping (field order of CellFormat,
 * ChartInfo...) and the codecs the Sheets screen now uses.
 */
class NativeSheetTest {
    private fun sample(): Workbook {
        val a = Sheet("Data")
        a.set(0, 0, "Item"); a.set(0, 1, "Q1"); a.set(0, 2, "Q2")
        a.set(1, 0, "Pens"); a.set(1, 1, "12"); a.set(1, 2, "15.5")
        a.set(2, 0, "Ink, blue"); a.set(2, 1, "8"); a.set(2, 2, "=B3*2")
        a.set(3, 0, "हिंदी ✓"); a.set(3, 1, "=SUM(B2:B3)"); a.set(3, 2, "say \"hi\"")
        a.setFmt(0, 0, CellFmt(bold = true, italic = true, align = 2, num = 0, fill = 0xFFFDE99B.toInt()))
        a.setFmt(1, 2, CellFmt(num = 4, align = 3))
        a.setFmt(2, 0, CellFmt(underline = true, color = 0xFFC00000.toInt()))
        a.setFmt(1, 0, CellFmt(bold = true, color = 0xFF0070C0.toInt()))
        a.charts += ChartSpec(1, 0, 0, 2, 2, header = true, title = "Sales")
        val b = Sheet("Second sheet")
        b.set(4, 3, "=Data!B2")   // a reference to the other sheet: kept as written, evaluated with the workbook
        b.set(0, 0, "TRUE")
        return Workbook(mutableListOf(a, b))
    }

    private fun assertSame(exp: Workbook, act: Workbook, charts: Boolean = true) {
        assertEquals(exp.sheets.map { it.name }, act.sheets.map { it.name })
        for ((e, a) in exp.sheets.zip(act.sheets)) {
            assertEquals("cells of ${e.name}", e.cells.toMap(), a.cells.toMap())
            assertEquals("formats of ${e.name}", e.fmts.toMap(), a.fmts.toMap())
            if (charts) assertEquals("charts of ${e.name}", e.charts.toList(), a.charts.toList())
        }
    }

    @Test fun nativeLibraryLoads() { assertTrue(RustCore.version().isNotBlank()) }

    @Test fun xlsxRoundTrip() {
        val wb = sample()
        val bytes = RustCore.writeXlsx(wb)
        assertEquals('P', bytes[0].toInt().toChar()); assertEquals('K', bytes[1].toInt().toChar())
        assertSame(wb, RustCore.readXlsx(bytes))
    }

    @Test fun odsRoundTrip() {
        val wb = sample()
        // Charts too: ODS keeps them as chart sub-documents over the sheet's cells.
        assertSame(wb, RustCore.readOds(RustCore.writeOds(wb)))
    }

    @Test fun csvWritesDisplayedValuesAndReadsBack() {
        val s = sample().sheets[0]
        val csv = String(RustCore.writeCsv(s), Charsets.UTF_8)
        assertTrue(csv, csv.contains("\"Ink, blue\""))
        assertTrue(csv, csv.contains("\"say \"\"hi\"\"\""))
        val back = RustCore.readCsv(csv.toByteArray()).sheets[0]
        assertEquals("16", back.raw(2, 2))        // the formula's value, not the formula
        assertEquals("20", back.raw(3, 1))
        assertEquals("हिंदी ✓", back.raw(3, 0))
    }

    @Test fun csvBomAndSemicolons() {
        val s = RustCore.readCsv("﻿a;b;c\n1;2;3".toByteArray()).sheets[0]
        assertEquals("a", s.raw(0, 0)); assertEquals("3", s.raw(1, 2))
    }

    @Test fun corruptXlsxIsAnIOException() {
        try { RustCore.readXlsx("not a zip".toByteArray()); throw AssertionError("expected IOException") }
        catch (_: java.io.IOException) {}
    }

    /** The same structural edits and sorts on both engines leave identical cells and formats. */
    @Test fun enginesAgreeAfterEditsAndSorts() {
        val k = sample().sheets[0]
        k.set(5, 3, "=SUM(C2:C4)&\" C2:C4 \"&\$B\$2"); k.set(6, 0, "=A3")
        val r = RustCore.engineFor(k)
        fun same(step: String) {
            val rk = r.entries().associate { cellKey(it.row.toInt(), it.col.toInt()) to it.raw }
            assertEquals("cells after $step", k.cells.toMap(), rk)
            assertEquals("values after $step", emptyList<String>(), k.cells.keys.mapNotNull { key ->
                val row = (key shr 20).toInt(); val col = (key and 0xFFFFF).toInt()
                val a = k.shown(row, col); val b = r.shown(row.toUInt(), col.toUInt()); if (a == b) null else "${refName(row, col)}: $a / $b" })
            assertEquals("formats after $step", k.fmts.toMap(), r.formats().associate { cellKey(it.row.toInt(), it.col.toInt()) to CellFmt(it.format.bold, it.format.italic, it.format.align, it.format.num, it.format.fill, it.format.underline, it.format.color) })
        }
        k.insertRow(2); r.insertRow(2u); same("insertRow")
        k.insertCol(1); r.insertCol(1u); same("insertCol")
        k.deleteRow(3); r.deleteRow(3u); same("deleteRow")
        k.deleteCol(0); r.deleteCol(0u); same("deleteCol")
        k.sortBy(1, true, true); r.sortBy(1u, true, true); same("sort asc")
        k.sortBy(2, false, true); r.sortBy(2u, false, true); same("sort desc")
        r.close()
    }

    @Test fun enginesAgreeOnTheSample() {
        assertEquals(emptyList<String>(), `in`.visheshraghuvanshi.voffice.office.oracle.Oracle.diff(sample().sheets))
    }
}
