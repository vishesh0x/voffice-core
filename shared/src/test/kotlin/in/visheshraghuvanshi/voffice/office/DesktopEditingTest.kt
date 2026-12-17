package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Editing behaviour expected with a keyboard: copy / paste of cell blocks, and undo / redo in documents. */
class DesktopEditingTest {
    @Test fun formulasMoveWhenPasted() {
        assertEquals("=A2+B2", FormulaRefs.offset("=A1+B1", 1, 0))
        assertEquals("=SUM(B1:B3)*\$A\$1", FormulaRefs.offset("=SUM(A1:A3)*\$A\$1", 0, 1))
        assertEquals("=\$A2+C\$1", FormulaRefs.offset("=\$A1+B\$1", 1, 1))
        assertEquals("=#REF!", FormulaRefs.offset("=A1", -1, 0))
        assertEquals("=\"A1\"&LOG10(B1)", FormulaRefs.offset("=\"A1\"&LOG10(A1)", 0, 1))
    }

    @Test fun tabSeparatedTextRoundTrips() {
        assertEquals(listOf(listOf("a", "b"), listOf("1", "")), SheetClip.parse("a\tb\r\n1\t\n"))
        assertEquals(listOf(listOf("x\ty", "line1\nline2", "say \"hi\"")), SheetClip.parse("\"x\ty\"\t\"line1\nline2\"\t\"say \"\"hi\"\"\""))
        val s = Sheet("S"); s.set(0, 0, "x\ty"); s.set(0, 1, "2"); s.set(1, 1, "=B1*2")
        val b = SheetClip.copy(s, 0, 0, 1, 1)
        assertEquals("\"x\ty\"\t2\n\t4", b.text)
        assertEquals(listOf(listOf("x\ty", "2"), listOf("", "4")), SheetClip.parse(b.text))
    }

    @Test fun pasteKeepsOwnFormulasAndTakesOtherTextAsValues() {
        val s = Sheet("S"); s.set(0, 0, "3"); s.set(1, 0, "=A1*2")
        val b = SheetClip.copy(s, 0, 0, 1, 0)
        assertEquals(2 to 1, SheetClip.paste(s, 0, 2, b.text, b))
        assertEquals("=C1*2", s.raw(1, 2)); assertEquals("6", s.display(1, 2))
        SheetClip.paste(s, 5, 0, "10\t20\n30\t=A6+B6", null)
        assertEquals("20", s.raw(5, 1)); assertEquals("30", s.display(6, 1))
        SheetClip.clear(s, 5, 0, 6, 1); assertEquals("", s.raw(6, 1))
    }

    @Test fun documentUndoAndRedo() {
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("one")))))
        val h = DocHistory(m)
        assertFalse(h.canUndo)
        m.paras[0].setText("one two"); h.record()
        m.paras.add(Para(PStyle.H1, listOf(Run("Heading")))); m.paras[0].align = 1   // not recorded yet: undo records it first
        assertTrue(h.undo()); assertEquals(1, m.paras.size); assertEquals("one two", m.paras[0].text); assertEquals(0, m.paras[0].align)
        assertTrue(h.undo()); assertEquals("one", m.paras[0].text)
        assertFalse(h.undo())
        assertTrue(h.redo()); assertTrue(h.redo()); assertEquals(2, m.paras.size); assertEquals(PStyle.H1, m.paras[1].style); assertEquals(1, m.paras[0].align)
        assertFalse(h.redo())
        m.paras[1].setText("Changed"); h.record(); assertFalse("a new edit drops the redo steps", h.canRedo)
        val t = TableData(listOf(listOf("a", "b"))); m.paras.add(Para().also { it.table = t }); h.record()
        t.cells[0][0] = "z"; h.record(); h.undo(); assertEquals("a", m.paras.last().table!!.cells[0][0])
    }

    @Test fun pageSetupIsUndoneAndLandscapeIsMarked() {
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("text")))))
        val h = DocHistory(m)
        val portrait = m.looks.page
        m.looks = DocLooks(m.looks.byStyle, m.looks.byId, PageSetup(wPt = portrait.hPt, hPt = portrait.wPt)); h.record()
        val xml = java.io.ByteArrayOutputStream().also { Docx.write(m, it) }.toByteArray().let { readZip(it.inputStream()) }["word/document.xml"]!!.decodeToString()
        assertTrue(xml, xml.contains("w:orient=\"landscape\""))
        assertTrue(h.undo()); assertEquals(portrait, m.looks.page)
        assertTrue(h.redo()); assertTrue(m.looks.page.wPt > m.looks.page.hPt)
    }
}
