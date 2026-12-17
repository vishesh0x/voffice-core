package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

/**
 * Old .xls files keep their number formats and their error cells (corpus formats-errors.xls, made with xlwt; LibreOffice shows
 * 6.5%, 12/25/2000 and the seven error codes for it).
 */
class XlsFormatsTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private val sheet by lazy { Legacy.readXls(File(dir, "formats-errors.xls").readBytes()).sheets[0] }

    @Test fun numberFormats() {
        assertEquals(2, sheet.fmtOf(0, 0).num)          // 0.0%
        assertEquals(5, sheet.fmtOf(1, 0).num)          // dd/mm/yyyy
        assertEquals(4, sheet.fmtOf(2, 0).num)          // #,##0.00
        assertEquals(1, sheet.fmtOf(3, 0).num)          // 0.00
        assertEquals(0, sheet.fmtOf(4, 0).num)          // General
        assertEquals(0.065, sheet.value(0, 0))
        assertEquals("7%", sheet.shown(0, 0))   // percent shows whole numbers, as for .xlsx
        assertEquals("1,234.50", sheet.shown(2, 0))
        assertEquals("3.14", sheet.shown(3, 0))
    }

    @Test fun errorCells() {
        val codes = listOf("#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A")
        assertEquals(codes, codes.indices.map { sheet.shown(5, it) })
        assertEquals("TRUE", sheet.shown(6, 0))
    }

    @Test fun formatCodes() {
        assertEquals(5, Legacy.xlsNumCode(164, "[\$-409]mmmm d, yyyy"))
        assertEquals(0, Legacy.xlsNumCode(165, "\"day\" 0"))
        assertEquals(2, Legacy.xlsNumCode(166, "0.000%"))
        assertEquals(0, Legacy.xlsNumCode(167, "h:mm"))
        assertEquals(5, Legacy.xlsNumCode(14, null))
    }
}
