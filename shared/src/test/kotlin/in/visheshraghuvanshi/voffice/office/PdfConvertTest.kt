package `in`.visheshraghuvanshi.voffice.office

import `in`.visheshraghuvanshi.voffice.office.PdfConvert.Change
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PdfConvertTest {
    private fun text(p: Para) = p.runs.joinToString("") { it.text }

    @Test fun wrappedLinesJoinIntoParagraphs() {
        val page = """
            Annual report for the year ending in March, prepared by the
            finance team with help from every regional office we have.
            Short line.

            • first item
            • second item
            The total came to an exceptionally large amount this year, beat-
            ing every forecast.
        """.trimIndent()
        val d = PdfConvert.toDoc(listOf(page, "Page two"))
        val texts = d.paras.map(::text)
        assertTrue(texts[0], texts[0].startsWith("Annual report") && texts[0].contains("the finance team"))
        assertTrue("a paragraph ends with its short last line", texts[0].endsWith("we have. Short line."))
        assertEquals(listOf("first item", "second item"), d.paras.filter { it.style == PStyle.BULLET }.map(::text))
        assertTrue(texts.any { "beating every forecast." in it })
        val two = d.paras.first { text(it) == "Page two" }
        assertTrue("each page starts on a new page", two.pageBreak)
        assertTrue(!d.paras[0].pageBreak)
    }

    @Test fun emptyAndOddInput() {
        assertEquals(1, PdfConvert.toDoc(emptyList()).paras.size)
        assertEquals(2, PdfConvert.toDoc(listOf("", "")).paras.size)
        val wb = PdfConvert.toWorkbook(emptyList())
        assertEquals(1, wb.sheets.size)
        val w = PdfConvert.toWorkbook(listOf(listOf(listOf("Item", "Price"), listOf("Tea", "1,250.50"), listOf("=cmd", "+x")), emptyList(), listOf(listOf("x"))))
        assertEquals(listOf("Page 1", "Page 3"), w.sheets.map { it.name })
        assertEquals("1250.50", w.sheets[0].cells[cellKey(1, 1)])
        assertEquals("'=cmd", w.sheets[0].cells[cellKey(2, 0)])
        assertEquals("1,2", PdfConvert.cleanCell("1,2"))
    }

    @Test fun compareFindsEdits() {
        val a = listOf("one\ntwo\nthree", "four\nfive")
        val b = listOf("one\ntwo  changed\nthree", "four\nfive\nsix")
        val d = PdfConvert.compare(a, b)
        assertEquals(listOf("two"), d.filter { it.change == Change.REMOVED }.map { it.text })
        assertEquals(listOf("two changed", "six"), d.filter { it.change == Change.ADDED }.map { it.text })
        assertEquals(2, d.first { it.text == "six" }.pageB)
        assertTrue(PdfConvert.report(PdfConvert.compare(a, a), "a", "a").contains("same"))
        assertTrue(PdfConvert.report(d, "a", "b").contains("+ [p2] six"))
    }

    @Test fun myersIsAValidEditScript() {
        val rnd = java.util.Random(7)
        repeat(200) {
            val a = List(rnd.nextInt(30)) { "l${rnd.nextInt(6)}" }
            val b = List(rnd.nextInt(30)) { "l${rnd.nextInt(6)}" }
            for (max in listOf(4000, 3)) {
                val ops = PdfConvert.myers(a, b, max)
                var i = 0; var j = 0; val built = mutableListOf<String>()
                for (op in ops) when (op) {
                    Change.SAME -> { assertEquals(a[i], b[j]); built += b[j]; i++; j++ }
                    Change.REMOVED -> i++
                    Change.ADDED -> { built += b[j]; j++ }
                }
                assertEquals(a.size, i); assertEquals(b, built)
            }
        }
        // optimal on a small case: one change
        assertEquals(1, PdfConvert.myers(listOf("a", "b", "c"), listOf("a", "c")).count { it != Change.SAME })
    }

    @Test fun bigDocumentsStayFast() {
        val a = List(60_000) { "line $it" }
        val b = a.toMutableList().also { it[30_000] = "edited"; it.add(100, "new") }
        val t = System.nanoTime()
        val d = PdfConvert.compare(listOf(a.joinToString("\n")), listOf(b.joinToString("\n")))
        assertTrue((System.nanoTime() - t) / 1e9 < 5)
        assertEquals(2, d.count { it.change == Change.ADDED })
    }

    @Test fun headingsSurviveToDoc() {
        val page = "1 Introduction\n\nSome body text that goes on for a while and ends with a full stop.\n\nRESULTS AND DISCUSSION\n\nMore body text here, also ending properly.\n\n2.1 Methods used\n\nEven more body text follows this heading here."
        val d = PdfConvert.toDoc(listOf(page))
        val byText = d.paras.associateBy(::text)
        assertEquals(PStyle.H1, byText["1 Introduction"]?.style)
        assertEquals(PStyle.H1, byText["RESULTS AND DISCUSSION"]?.style)
        assertEquals(PStyle.H2, byText["2.1 Methods used"]?.style)
        assertTrue(d.paras.any { it.style == PStyle.BODY && text(it).startsWith("Some body") })
        assertEquals(0, PdfConvert.headingLevel("A normal sentence.", firstOnPage = true, moreBelow = true))
    }

    @Test fun pdfPagesBecomeSlides() {
        val longBody = (1..30).joinToString("\n") { "• point $it" }
        val deck = PdfConvert.toDeck(listOf("Quarterly review\nRevenue grew\nCosts fell", "", "Roadmap\n$longBody"))
        // Slide 1, an empty-page slide, then the long page over three slides (12 bullets each).
        assertEquals(5, deck.slides.size)
        val texts = deck.slides.map { s -> s.shapes.flatMap { it.lines }.joinToString(" ") { it.text } }
        assertTrue(texts[0].contains("Quarterly review") && texts[0].contains("Revenue grew"))
        assertTrue(texts[2].contains("Roadmap") && texts[2].contains("point 1"))
        assertTrue(texts[4].contains("continued") && texts[4].contains("point 30"))
        assertEquals(1, PdfConvert.toDeck(emptyList()).slides.size)
        // The deck writes as a real .pptx package.
        val bytes = java.io.ByteArrayOutputStream().also { Pptx.write(deck, it) }.toByteArray()
        assertTrue(bytes.size > 1000 && bytes[0] == 'P'.code.toByte() && bytes[1] == 'K'.code.toByte())
    }
}
