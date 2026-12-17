package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SheetTest {
    private fun sheet(vararg cells: Pair<String, String>) = Sheet("S").also { s -> cells.forEach { (ref, v) -> val (r, c) = parseRef(ref)!!; s.set(r, c, v) } }
    private fun Sheet.at(ref: String): String { val (r, c) = parseRef(ref)!!; return display(r, c) }

    @Test fun columnNames() {
        assertEquals("A", colName(0)); assertEquals("Z", colName(25)); assertEquals("AA", colName(26))
        assertEquals("ZZ", colName(701)); assertEquals("AAA", colName(702))
        for (i in listOf(0, 7, 25, 26, 51, 700, 1000)) assertEquals(i, colIndex(colName(i)))
    }

    @Test fun references() {
        assertEquals(2 to 1, parseRef("B3")); assertEquals(0 to 0, parseRef("\$A\$1")); assertEquals(4 to 27, parseRef("ab5"))
        assertNull(parseRef("1A")); assertNull(parseRef("A"))
        assertEquals("C7", refName(6, 2))
    }

    @Test fun arithmeticAndPrecedence() {
        val s = sheet("A1" to "=2+3*4", "A2" to "=(2+3)*4", "A3" to "=2^3", "A4" to "=10/4", "A5" to "=-3+5")
        assertEquals("14", s.at("A1")); assertEquals("20", s.at("A2")); assertEquals("8", s.at("A3")); assertEquals("2.5", s.at("A4")); assertEquals("2", s.at("A5"))
    }

    @Test fun cellReferencesAndRanges() {
        val s = sheet("A1" to "2", "A2" to "3", "A3" to "=A1*A2+1", "B1" to "10", "B2" to "20", "B3" to "30",
            "C1" to "=SUM(B1:B3)", "C2" to "=AVERAGE(B1:B3)", "C3" to "=MAX(A1:B3)", "C4" to "=COUNT(A1:B3)")
        assertEquals("7", s.at("A3")); assertEquals("60", s.at("C1")); assertEquals("20", s.at("C2")); assertEquals("30", s.at("C3")); assertEquals("6", s.at("C4"))
    }

    @Test fun editsRecalculate() {
        val s = sheet("A1" to "1", "A2" to "=A1+1")
        assertEquals("2", s.at("A2"))
        s.set(0, 0, "41"); assertEquals("42", s.at("A2"))
    }

    @Test fun logicAndText() {
        val s = sheet("A1" to "5", "B1" to "=IF(A1>3,\"big\",\"small\")", "B2" to "=\"a\"&\"b\"&A1", "B3" to "=LEN(\"hello\")",
            "B4" to "=UPPER(\"abc\")", "B5" to "=3>2", "B6" to "=AND(A1>1,A1<10)", "B7" to "=ROUND(2.567,2)")
        assertEquals("big", s.at("B1")); assertEquals("ab5", s.at("B2")); assertEquals("5", s.at("B3")); assertEquals("ABC", s.at("B4"))
        assertEquals("TRUE", s.at("B5")); assertEquals("TRUE", s.at("B6")); assertEquals("2.57", s.at("B7"))
    }

    @Test fun errors() {
        val s = sheet("A1" to "=1/0", "A2" to "=FOO(1)", "A3" to "=\"x\"+1", "A4" to "=A1+1", "A5" to "=AVERAGE(Z1:Z3)", "A6" to "=1+")
        assertEquals("#DIV/0!", s.at("A1")); assertEquals("#NAME?", s.at("A2")); assertEquals("#VALUE!", s.at("A3"))
        assertEquals("#DIV/0!", s.at("A4")); assertEquals("#DIV/0!", s.at("A5")); assertEquals("#ERR!", s.at("A6"))
    }

    @Test fun circularReferenceDoesNotHang() {
        val s = sheet("A1" to "=A1+1")
        assertEquals("#CIRC!", s.at("A1"))
    }

    @Test fun rowAndColumnShifts() {
        val s = sheet("A1" to "top", "A2" to "mid", "A3" to "end")
        s.insertRow(1); assertEquals("", s.raw(1, 0)); assertEquals("mid", s.raw(2, 0)); assertEquals("end", s.raw(3, 0))
        s.deleteRow(2); assertEquals("end", s.raw(2, 0)); assertEquals("top", s.raw(0, 0))
        s.insertCol(0); assertEquals("top", s.raw(0, 1))
    }

    @Test fun csvReadHandlesQuotesAndDelimiters() {
        val wb = RustCore.readCsv("a,b\n1,\"x,y\"\n2,\"say \"\"hi\"\"\"\n".toByteArray())
        val s = wb.sheets[0]
        assertEquals("b", s.raw(0, 1)); assertEquals("x,y", s.raw(1, 1)); assertEquals("say \"hi\"", s.raw(2, 1))
        val semi = RustCore.readCsv("a;b;c\n1;2;3".toByteArray()).sheets[0]
        assertEquals("3", semi.raw(1, 2))
        val bom = RustCore.readCsv("\uFEFFh1,h2\n".toByteArray()).sheets[0]
        assertEquals("h1", bom.raw(0, 0))
    }

    @Test fun csvWriteQuotesWhenNeeded() {
        val s = sheet("A1" to "say \"hi\"", "B1" to "a,b", "A2" to "plain", "B2" to "=1+1")
        assertEquals("\"say \"\"hi\"\"\",\"a,b\"\nplain,2\n", String(RustCore.writeCsv(s), Charsets.UTF_8))
    }
}
