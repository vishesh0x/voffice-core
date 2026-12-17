package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test

/** References to other sheets of the workbook: values, ranges, quoted names, updates, missing sheets, row inserts, file round trips. */
class SheetRefsTest {
    private fun book(): Workbook {
        val sales = Sheet("Sales"); sales.set(0, 0, "10"); sales.set(1, 0, "20"); sales.set(2, 0, "=A1+A2")
        val other = Sheet("My Data"); other.set(0, 0, "5")
        val summary = Sheet("Summary")
        return Workbook(mutableListOf(sales, other, summary))
    }

    @Test fun readsOtherSheets() {
        val wb = book(); val s = wb.sheet("summary")!!
        s.set(0, 0, "=Sales!A3*2"); s.set(1, 0, "=SUM(Sales!A1:A2)"); s.set(2, 0, "='My Data'!A1+sales!a1")
        s.set(3, 0, "=Nope!A1"); s.set(4, 0, "=IFERROR(Nope!A1,\"none\")"); s.set(5, 0, "=VLOOKUP(20,Sales!A1:A3,1,FALSE)")
        assertEquals("60", s.display(0, 0)); assertEquals("30", s.display(1, 0)); assertEquals("15", s.display(2, 0))
        assertEquals("#REF!", s.display(3, 0)); assertEquals("none", s.display(4, 0)); assertEquals("20", s.display(5, 0))
        wb.sheet("Sales")!!.set(0, 0, "100")   // an edit on Sales recalculates Summary
        assertEquals("240", s.display(0, 0)); assertEquals("120", s.display(1, 0))
    }

    @Test fun cyclesAcrossSheetsAreFound() {
        val wb = book(); val a = wb.sheet("Sales")!!; val b = wb.sheet("Summary")!!
        a.set(5, 0, "=Summary!A1"); b.set(0, 0, "=Sales!A6+1")
        assertEquals("#CIRC!", b.display(0, 0))
    }

    @Test fun insertingRowsLeavesOtherSheetsReferencesAlone() {
        val s = Sheet("t"); s.set(5, 0, "=Sales!A1+B2"); s.set(6, 0, "='My Data'!A1:A2")
        s.insertRow(0)
        assertEquals("=Sales!A1+B3", s.raw(6, 0))
        assertEquals("='My Data'!A1:A2", s.raw(7, 0))
    }

    @Test fun sheetReferencesSurviveXlsxAndOds() {
        val wb = book(); val s = wb.sheet("Summary")!!
        s.set(0, 0, "=Sales!A3*2"); s.set(1, 0, "=SUM('My Data'!A1:A2)")
        for (ext in listOf("xlsx", "ods")) {
            val bytes = java.io.ByteArrayOutputStream().also { Formats.writeSheet(wb, "x.$ext", it) }.toByteArray()
            val back = Formats.readSheet(bytes.inputStream(), ext)
            val t = back.sheet("Summary")!!
            assertEquals(ext, "=Sales!A3*2", t.raw(0, 0)); assertEquals(ext, "60", t.display(0, 0))
            assertEquals(ext, "=SUM('My Data'!A1:A2)", t.raw(1, 0)); assertEquals(ext, "5", t.display(1, 0))
        }
    }
}
