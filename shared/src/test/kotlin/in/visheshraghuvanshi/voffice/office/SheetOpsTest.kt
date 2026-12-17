package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Sheet tab operations (rename rules, duplicate, delete) and find & replace across cells. */
class SheetOpsTest {
    private fun book(): Workbook {
        val a = Sheet("Data"); a.set(0, 0, "Apple pie"); a.set(1, 0, "apple"); a.set(2, 0, "Pear"); a.set(3, 0, "=LEN(A1)")
        a.setFmt(0, 0, CellFmt(bold = true, underline = true, color = 0xFFC00000.toInt()))
        val b = Sheet("Sum"); b.set(0, 0, "=Data!A4")
        return Workbook(mutableListOf(a, b))
    }

    @Test fun findIgnoresCaseAndGoesRowByRow() {
        val s = book().sheets[0]
        assertEquals(listOf(0 to 0, 1 to 0), findCells(s, "APPLE"))
        assertEquals(listOf(3 to 0), findCells(s, "len("))   // formulas are searched as written
        assertTrue(findCells(s, "").isEmpty())
    }

    @Test fun replaceAllChangesEveryMatchAndFormulasFollow() {
        val wb = book(); val s = wb.sheets[0]
        assertEquals(2, replaceCells(s, "apple", "Plum $1"))
        assertEquals("Plum $1 pie", s.cells[cellKey(0, 0)]); assertEquals("Plum $1", s.cells[cellKey(1, 0)])
        assertEquals("11", s.shown(3, 0))
        assertEquals("11", wb.sheets[1].shown(0, 0))
        assertEquals(0, replaceCells(s, "nothing", "x"))
    }

    @Test fun duplicateCopiesCellsAndFormats() {
        val wb = book()
        val c = wb.duplicateSheet(0)!!
        assertEquals(listOf("Data", "Data (2)", "Sum"), wb.sheets.map { it.name })
        assertEquals(wb.sheets[0].cells.toMap(), c.cells.toMap())
        assertTrue(c.fmtOf(0, 0).underline); assertEquals(0xFFC00000.toInt(), c.fmtOf(0, 0).color)
        c.set(2, 0, "Changed"); assertEquals("Pear", wb.sheets[0].cells[cellKey(2, 0)])
        assertEquals("Data (3)", wb.duplicateSheet(0)!!.name)
        assertNull(wb.duplicateSheet(9))
    }

    @Test fun deleteKeepsOneSheet() {
        val wb = book()
        assertTrue(wb.removeSheet(1)); assertEquals(listOf("Data"), wb.sheets.map { it.name })
        assertFalse(wb.removeSheet(0)); assertFalse(wb.removeSheet(5))
    }

    @Test fun goToResolvesRefsRangesSheetsAndNames() {
        assertEquals(GoToTarget(null, 11, 1, 11, 1), resolveGoTo("b12"))
        assertEquals(GoToTarget(null, 1, 0, 8, 2), resolveGoTo("\$C\$9:A2"))
        assertEquals(GoToTarget("My data", 0, 1, 2, 3), resolveGoTo("'My data'!\$B\$1:D3"))
        assertEquals(GoToTarget("Data", 0, 0, 8, 0), resolveGoTo("sales", mapOf("Sales" to "Data!\$A\$1:\$A\$9")))
        assertNull(resolveGoTo("nowhere")); assertNull(resolveGoTo("")); assertNull(resolveGoTo("A0"))
    }

    @Test fun moveSheetReordersTabs() {
        val wb = Workbook(mutableListOf(Sheet("A"), Sheet("B"), Sheet("C")))
        assertTrue(wb.moveSheet(2, -1)); assertEquals(listOf("A", "C", "B"), wb.sheets.map { it.name })
        assertFalse(wb.moveSheet(0, -1)); assertFalse(wb.moveSheet(2, 1)); assertFalse(wb.moveSheet(9, -1))
    }

    @Test fun hiddenRowsColsAndCommentsSurviveUndo() {
        val s = Sheet("S"); s.set(0, 0, "x"); s.setRowsHidden(2, 3, true); s.setColsHidden(1, 1, true)
        s.setComment(0, 0, "note")
        assertFalse(s.rowVisible(2)); assertTrue(s.rowVisible(4)); assertFalse(s.colVisible(1))
        val snap = s.snapshot(); s.setRowsHidden(2, 3, false); s.setComment(0, 0, "")
        s.restore(snap)
        assertEquals(listOf(2, 3), s.hiddenRows.toList()); assertEquals("note", s.commentAt(0, 0))
    }

    @Test fun removeDuplicatesShiftsRowsUp() {
        val s = Sheet("S")
        listOf("Name" to "Qty", "Tea" to "2", "Rice" to "5", "Tea" to "2", "Tea" to "3").forEachIndexed { r, (a, b) -> s.set(r, 0, a); s.set(r, 1, b) }
        s.setComment(2, 0, "keep me")
        assertEquals(1, removeDuplicates(s, 0, 0, 4, 1, header = true))
        assertEquals(listOf("Name", "Tea", "Rice", "Tea"), (0..3).map { s.raw(it, 0) })
        assertEquals("", s.raw(4, 0)); assertEquals("keep me", s.commentAt(2, 0))
        assertEquals(0, removeDuplicates(s, 0, 0, 3, 1, header = true))
    }

    @Test fun multiColumnSortUsesLaterKeys() {
        val s = Sheet("S")
        listOf("City" to "Sales", "Pune" to "3", "Delhi" to "5", "Pune" to "9", "Delhi" to "1")
            .forEachIndexed { r, (a, b) -> s.set(r, 0, a); s.set(r, 1, b) }
        assertTrue(sortRowsBy(s, listOf(0 to true, 1 to false), header = true))
        assertEquals(listOf("Delhi" to "5", "Delhi" to "1", "Pune" to "9", "Pune" to "3"),
            (1..4).map { s.raw(it, 0) to s.raw(it, 1) })
    }

    @Test fun textToColumnsSplitsOnDelimiter() {
        val s = Sheet("S"); s.set(0, 0, "Tea, 2, \"big, bag\""); s.set(1, 0, "=A1"); s.set(2, 0, "Rice;5")
        assertEquals(3, textToColumns(s, 0, 0, 2, ','))
        assertEquals(listOf("Tea", "2", "big, bag"), (0..2).map { s.raw(0, it) })
        assertEquals("=A1", s.raw(1, 0))
        assertEquals(2, textToColumns(s, 2, 0, 2, ';')); assertEquals("5", s.raw(2, 1))
    }

    @Test fun fillExtendsSeries() {
        assertEquals(listOf("1", "3", "5", "7"), fillSeries(listOf("1", "3"), 4))
        assertEquals(listOf("Item 09", "Item 10", "Item 11"), fillSeries(listOf("Item 09"), 3))
        assertEquals(listOf("Nov", "Dec", "Jan"), fillSeries(listOf("Nov"), 3))
        assertEquals(listOf("Tea", "Tea"), fillSeries(listOf("Tea"), 2))
        val s = Sheet("S"); s.set(0, 0, "10"); s.set(1, 0, "20")
        assertEquals(2, fillDown(s, 0, 0, 3, 0)); assertEquals(listOf("10", "20", "30", "40"), (0..3).map { s.raw(it, 0) })
    }

    @Test fun pasteSpecialValuesTransposeAndFormats() {
        val s = Sheet("S"); s.set(0, 0, "2"); s.set(0, 1, "=A1*3"); s.set(1, 0, "x"); s.set(1, 1, "y")
        s.setFmt(0, 0, CellFmt(bold = true))
        val block = SheetClip.copy(s, 0, 0, 1, 1)
        assertEquals(2 to 2, SheetClip.pasteValues(s, 3, 0, block.text, block))
        assertEquals("6", s.raw(3, 1))   // the shown value, not the formula
        assertEquals(2 to 2, SheetClip.pasteTransposed(s, 6, 0, block.text, block))
        assertEquals("x", s.raw(6, 1)); assertEquals("y", s.raw(7, 1))
        assertTrue(SheetClip.pasteFormats(s, 9, 0, block.text, block)); assertTrue(s.fmtOf(9, 0).bold)
        assertFalse(SheetClip.pasteFormats(s, 9, 0, "other", block))
    }

    @Test fun sheetNames() {
        val wb = book()
        assertTrue(wb.nameOk("Totals")); assertFalse(wb.nameOk("sum")); assertTrue(wb.nameOk("Sum", wb.sheets[1]))
        assertFalse(wb.nameOk("")); assertFalse(wb.nameOk("a/b")); assertFalse(wb.nameOk("x".repeat(32)))
    }
}
