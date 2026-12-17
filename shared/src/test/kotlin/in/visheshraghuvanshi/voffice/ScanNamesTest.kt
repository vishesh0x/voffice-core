package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.OcrLine
import `in`.visheshraghuvanshi.voffice.core.ScanNames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScanNamesTest {
    private fun line(text: String, h: Int, y: Int) = OcrLine(text, 0, y, 100, y + h)

    @Test fun picksTheLargestWordyLineNearTheTop() {
        val lines = listOf(line("ACME Corp, 12 Main St", 20, 0), line("TAX INVOICE", 48, 40), line("No. 2024-0012", 20, 100), line("Item description", 20, 140))
        assertEquals("TAX INVOICE", ScanNames.suggest(lines))
    }

    @Test fun skipsNumbersNoiseAndLongSentences() {
        val lines = listOf(line("12/03/2026 10:45", 60, 0), line("~~ |||", 50, 70), line("this line is a long sentence with far too many words in it", 40, 130), line("Lease agreement", 30, 200))
        assertEquals("Lease agreement", ScanNames.suggest(lines))
        assertNull(ScanNames.suggest(listOf(line("0012 3344", 40, 0))))
        assertNull(ScanNames.suggest(emptyList()))
    }

    @Test fun cleansAndShortens() {
        assertEquals("Report Q3 final", ScanNames.clean("Report: Q3 / final?"))
        assertEquals("किराया समझौता", ScanNames.clean("  किराया   समझौता — "))
        val long = ScanNames.suggest(listOf(line("Annual General Meeting Minutes Of The Residents Association", 40, 0)))!!
        assert(long.length <= 48 && !long.endsWith(" ")) { long }
    }
}
