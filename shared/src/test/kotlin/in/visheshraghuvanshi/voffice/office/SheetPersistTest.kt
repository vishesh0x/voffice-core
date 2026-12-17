package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Round-2 sheet state: the extended cell format (valign/wrap/rotation/unlocked/borders/custom number format),
 * row heights, outlines, sparklines, conditional-format kinds, filter-by-colour and workbook names — through
 * snapshot/restore, duplicate, structural edits and the Rust engine copy in/out.
 */
class SheetPersistTest {
    private fun rich(): Sheet {
        val s = Sheet("Data")
        s.set(0, 0, "1234.5"); s.set(1, 0, "5"); s.set(2, 0, "9")
        s.setFmt(0, 0, CellFmt(num = 16, numFmt = "#,##0.00", valign = 1, wrap = true, rotation = 45, unlocked = true,
            borderLeft = BorderFmt(1, 0xFFFF0000.toInt()), borderBottom = BorderFmt(4, 0)))
        s.rowHeights[1] = 30f; s.rowOutline[1] = 2; s.colOutline[0] = 1
        s.sparklines += SparklineSpec(0, 1, kind = 1, r1 = 0, c1 = 0, r2 = 2, c2 = 0, color = 0xFF0070C0.toInt(), markers = true)
        s.cond += CondRule(0, 0, 2, 0, op = 0, fill = 0xFF0000FF.toInt(), kind = CondRule.KIND_COLOR_SCALE,
            color2 = 0xFFFFFF00.toInt(), color3 = 0xFFFF0000.toInt(), v1 = "50")
        s.filter = AutoFilter(0, 0, 0, colorCols = listOf(FilterColorCol(0, 0xFFFFFF00.toInt(), font = false)))
        s.setComment(1, 0, "note"); s.hiddenRows += 2; s.hiddenCols += 3
        s.hidden = true; s.tabColor = 0xFF00FF00.toInt(); s.sheetProtected = true; s.showGridlines = false
        return s
    }

    @Test fun snapshotRestoreCarriesNewState() {
        val s = rich(); val snap = s.snapshot()
        s.rowHeights.clear(); s.rowOutline.clear(); s.colOutline.clear(); s.sparklines.clear(); s.filter = null
        s.restore(snap)
        assertEquals(30f, s.rowHeights[1]); assertEquals(2, s.rowOutline[1]); assertEquals(1, s.colOutline[0])
        assertEquals(1, s.sparklines.size); assertEquals(1, s.sparklines[0].kind); assertTrue(s.sparklines[0].markers)
        assertEquals(listOf(FilterColorCol(0, 0xFFFFFF00.toInt(), false)), s.filter?.colorCols)
        assertEquals(CondRule.KIND_COLOR_SCALE, s.cond[0].kind); assertEquals(0xFFFF0000.toInt(), s.cond[0].color3)
        assertEquals("#,##0.00", s.fmtOf(0, 0).numFmt); assertEquals(BorderFmt(1, 0xFFFF0000.toInt()), s.fmtOf(0, 0).borderLeft)
    }

    @Test fun duplicateCarriesNewState() {
        val wb = Workbook(mutableListOf(rich()))
        val c = wb.duplicateSheet(0)!!
        assertEquals(30f, c.rowHeights[1]); assertEquals(2, c.rowOutline[1]); assertEquals(1, c.colOutline[0])
        assertEquals(1, c.sparklines.size); assertEquals("note", c.commentAt(1, 0))
        assertEquals(listOf(2), c.hiddenRows.toList()); assertEquals(listOf(3), c.hiddenCols.toList())
        assertFalse(c.hidden)   // the copy is shown even when the original is hidden
        assertEquals(0xFF00FF00.toInt(), c.tabColor); assertTrue(c.sheetProtected); assertFalse(c.showGridlines)
        c.rowHeights[1] = 10f; assertEquals(30f, wb.sheets[0].rowHeights[1])
    }

    @Test fun shiftMovesNewState() {
        val s = rich()
        s.insertRow(0)
        assertEquals(30f, s.rowHeights[2]); assertEquals(2, s.rowOutline[2]); assertEquals(1, s.colOutline[0])
        assertEquals(1, s.sparklines[0].r); assertEquals(1, s.sparklines[0].r1); assertEquals(3, s.sparklines[0].r2)
        assertEquals("note", s.commentAt(2, 0)); assertEquals(listOf(3), s.hiddenRows.toList())
        assertEquals("#,##0.00", s.fmtOf(1, 0).numFmt)
        assertEquals(1, s.filter?.row); assertEquals(1, s.cond[0].r1)
        s.deleteRow(0)
        assertEquals(30f, s.rowHeights[1]); assertEquals(0, s.sparklines[0].r); assertEquals(listOf(2), s.hiddenRows.toList())
        s.insertCol(0)
        assertEquals(1, s.colOutline[1]); assertEquals(listOf(4), s.hiddenCols.toList()); assertEquals(2, s.sparklines[0].c)
        assertEquals(1, s.filter?.colorCols?.get(0)?.col)
    }

    @Test fun fmtNumCodesAndCustomShown() {
        assertEquals("₹1,234.50", fmtNum(1234.5, 6))
        assertEquals("$1,234.50", fmtNum(1234.5, 7))
        assertEquals("12:00:00", fmtNum(0.5, 8))
        assertEquals("2023-01-01 12:00", fmtNum(44927.5, 9))
        assertEquals("1 1/2", fmtNum(1.5, 10))
        assertEquals("1.23E+04", fmtNum(12345.0, 11))
        assertEquals("42", fmtNum(42.0, 12))
        assertEquals("25.60%", fmtNum(0.256, 13))
        assertEquals("$  1,234.50 ", fmtNum(1234.5, 14))
        assertEquals("$ (1,234.50)", fmtNum(-1234.5, 14))
        assertEquals("1,234.50", fmtNum(1234.5, 15))
        val s = rich()
        assertEquals("1,234.50", s.shown(0, 0))   // num 16 with numFmt "#,##0.00", via the Rust fmtCustom
    }

    @Test fun lockedAndColourFilterAndCondKinds() {
        val s = rich()
        assertFalse(s.isLocked(0, 0))   // unlocked in its format
        assertTrue(s.isLocked(1, 0))    // locked by default
        // Filter by fill colour: no cell has the yellow fill, so data rows hide; the header stays.
        assertTrue(s.rowVisible(0)); assertFalse(s.rowVisible(1))
        s.setFmt(1, 0, CellFmt(fill = 0xFFFFFF00.toInt()))
        assertTrue(s.rowVisible(1))
        // A colour-scale rule is not a cell look: condFor only returns cell-value rules.
        assertNull(s.condFor(1, 0))
        s.cond += CondRule(0, 0, 2, 0, CondRule.GT, "4", fill = 0xFFC6EFCE.toInt())
        assertEquals(CondRule.KIND_CELL, s.condFor(1, 0)?.kind)
    }

    @Test fun rustEngineRoundTripCarriesEverything() {
        val wb = Workbook(mutableListOf(rich()))
        wb.names["Rate"] = "=0.18"; wb.names["Sales"] = "Data!\$A\$1:\$A\$3"
        RustCore.engineFor(wb.sheets[0]).use { e ->
            assertEquals(setOf("Rate", "Sales"), e.names().map { it.name }.toSet())
            assertEquals("=0.18", e.names().first { it.name == "Rate" }.formula)
            val back = RustCore.sheetOf(e)
            assertEquals(wb.sheets[0].fmtOf(0, 0), back.fmtOf(0, 0))
            assertEquals(30f, back.rowHeights[1]); assertEquals(2, back.rowOutline[1]); assertEquals(1, back.colOutline[0])
            assertEquals(wb.sheets[0].sparklines.toList(), back.sparklines.toList())
            assertEquals(wb.sheets[0].cond.toList(), back.cond.toList())
            assertEquals(wb.sheets[0].filter, back.filter)
            assertEquals("note", back.commentAt(1, 0))
            assertEquals(listOf(2), back.hiddenRows.toList()); assertEquals(listOf(3), back.hiddenCols.toList())
            assertTrue(back.hidden); assertEquals(0xFF00FF00.toInt(), back.tabColor)
            assertTrue(back.sheetProtected); assertFalse(back.showGridlines)
            // copyInto clears state that is no longer there.
            back.rowHeights[9] = 99f; back.sparklines.clear()
            RustCore.copyInto(e, back)
            assertNull(back.rowHeights[9]); assertEquals(1, back.sparklines.size)
        }
        // Workbook names reach formula evaluation.
        wb.sheets[0].set(3, 0, "=Rate*100")
        assertEquals("18", wb.sheets[0].shown(3, 0))
    }
}
