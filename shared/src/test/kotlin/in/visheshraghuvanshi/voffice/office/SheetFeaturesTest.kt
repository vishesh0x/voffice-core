package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SheetFeaturesTest {
    private fun sales() = Sheet("Data").also { s ->
        listOf("A1" to "Month", "B1" to "Sales", "C1" to "Cost", "A2" to "Jan", "B2" to "10", "C2" to "4", "A3" to "Feb", "B3" to "20", "C3" to "5")
            .forEach { (ref, v) -> val (r, c) = parseRef(ref)!!; s.set(r, c, v) }
    }

    @Test fun numberFormats() {
        assertEquals("1,234.50", fmtNum(1234.5, 4)); assertEquals("26%", fmtNum(0.256, 2)); assertEquals("2.00", fmtNum(2.0, 1))
        assertEquals("1,234,567", fmtNum(1234567.0, 3)); assertEquals("3", fmtNum(3.0, 0))
        assertEquals("2024-02-29", fmtNum(45351.0, 5)); assertEquals("1900-03-01", fmtNum(61.0, 5)); assertEquals("-3", fmtNum(-3.0, 5))
        // Dates keep their format through xlsx and ods (Rust codecs) and show the same in both engines
        val s = Sheet("D"); s.set(0, 0, "=DATE(2024,2,29)"); s.setFmt(0, 0, CellFmt(num = 5))
        for (out in listOf("x.xlsx", "x.ods")) {
            val bytes = java.io.ByteArrayOutputStream().also { Formats.writeSheet(Workbook(mutableListOf(s)), out, it) }.toByteArray()
            val back = Formats.readSheet(bytes.inputStream(), out.substringAfter('.')).sheets[0]
            assertEquals(out, "2024-02-29", back.shown(0, 0)); assertEquals(out, 5, back.fmtOf(0, 0).num)
        }
    }

    @Test fun shownAppliesFormatButValueStaysExact() {
        val s = Sheet("S"); s.set(0, 0, "=1/3"); s.setFmt(0, 0, CellFmt(num = 1))
        assertEquals("0.33", s.shown(0, 0)); assertTrue((s.value(0, 0) as Double) > 0.3333)
    }

    @Test fun formatsMoveWithRowsAndUndoRestoresThem() {
        val s = Sheet("S"); s.set(1, 0, "x"); s.setFmt(1, 0, CellFmt(bold = true))
        s.insertRow(0)
        assertTrue(s.fmtOf(2, 0).bold); assertTrue(s.fmtOf(1, 0).plain)
        val snap = s.snapshot(); s.setFmt(2, 0, CellFmt()); assertTrue(s.fmtOf(2, 0).plain)
        s.restore(snap); assertTrue(s.fmtOf(2, 0).bold)
    }

    @Test fun plainFormatIsNotStored() { val s = Sheet("S"); s.setFmt(0, 0, CellFmt()); assertTrue(s.fmts.isEmpty()) }

    @Test fun chartDataWithHeadersAndCategories() {
        val d = sales().chartData(ChartSpec(0, 0, 0, 2, 2, header = true))
        assertEquals(listOf("Jan", "Feb"), d.categories)
        assertEquals(listOf("Sales" to listOf(10.0, 20.0), "Cost" to listOf(4.0, 5.0)), d.series)
    }

    @Test fun chartDataSingleColumnUsesRowNumbers() {
        val d = sales().chartData(ChartSpec(1, 1, 1, 2, 1, header = false))
        assertEquals(listOf("1", "2"), d.categories); assertEquals(listOf("Series 1" to listOf(10.0, 20.0)), d.series)
    }


    @Test fun columnWidthsAndFreezeSurviveFiles() {
        val s = Sheet("W"); s.set(0, 0, "Name"); s.set(0, 3, "x"); s.colWidths[0] = 24.5f; s.colWidths[3] = 12f; s.freezeRows = 1; s.freezeCols = 1
        for (ext in listOf("xlsx", "ods")) {
            val bytes = java.io.ByteArrayOutputStream().also { Formats.writeSheet(Workbook(mutableListOf(s)), "x.$ext", it) }.toByteArray()
            val back = Formats.readSheet(bytes.inputStream(), ext).sheets[0]
            assertEquals(ext, 24.5f, back.colWidths[0]!!, 0.01f); assertEquals(ext, 12f, back.colWidths[3]!!, 0.01f)
            assertEquals(ext, 1, back.freezeRows); assertEquals(ext, 1, back.freezeCols)
        }
        s.insertCol(1); assertEquals(12f, s.colWidths[4]); s.deleteCol(0); assertEquals(null, s.colWidths[0])
    }

    @Test fun autoFilterHidesRowsAndSurvivesXlsxAndOds() {
        val s = Sheet("F"); listOf("City" to "Sales", "Pune" to "3", "Delhi" to "5", "Pune" to "2", "" to "9").forEachIndexed { r, (a, b) -> s.set(r, 0, a); s.set(r, 1, b) }
        s.filter = AutoFilter(0, 0, 1, mapOf(0 to setOf("Pune", "")))
        assertEquals(listOf(true, false, true, true), (1..4).map { s.rowVisible(it) })
        for (ext in listOf("xlsx", "ods")) {
            val bytes = java.io.ByteArrayOutputStream().also { Formats.writeSheet(Workbook(mutableListOf(s)), "x.$ext", it) }.toByteArray()
            assertEquals(ext, s.filter, Formats.readSheet(bytes.inputStream(), ext).sheets[0].filter)
        }
        s.deleteRow(0); assertEquals(null, s.filter)   // its header row went
    }

    @Test fun mergedCellsSurviveXlsxAndOdsAndMoveWithEdits() {
        val s = Sheet("M"); s.set(1, 1, "JANUARY"); s.set(2, 1, "S")
        s.merge(1, 1, 1, 7); s.merge(4, 0, 6, 1)
        s.merge(4, 1, 4, 2)   // overlaps A5:B7, which it replaces
        assertEquals(listOf(Merge(1, 1, 1, 7), Merge(4, 1, 4, 2)), s.merges.toList())
        assertEquals(Merge(1, 1, 1, 7), s.mergeCovering(1, 5)); assertEquals(null, s.mergeAt(1, 5))
        for (ext in listOf("xlsx", "ods")) {
            val bytes = java.io.ByteArrayOutputStream().also { Formats.writeSheet(Workbook(mutableListOf(s)), "x.$ext", it) }.toByteArray()
            val back = Formats.readSheet(bytes.inputStream(), ext).sheets[0]
            assertEquals(ext, s.merges.toList(), back.merges.toList())
            assertEquals(ext, "JANUARY", back.raw(1, 1))
        }
        val snap = s.snapshot()
        s.insertCol(0); assertEquals(Merge(1, 2, 1, 8), s.merges[0])
        s.restore(snap); assertEquals(Merge(1, 1, 1, 7), s.merges[0])
        s.unmerge(1, 4); assertEquals(listOf(Merge(4, 1, 4, 2)), s.merges.toList())
        s.deleteCol(2); assertEquals(emptyList<Merge>(), s.merges.toList())   // B5:C5 became one cell
    }
}
