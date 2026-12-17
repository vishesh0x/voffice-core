package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Worst cases for what 2.0 adds: mail merge, tracked changes, watermark, columns, PDF conversion and flat OpenDocument. */
class Release2BreakTest {
    private fun docx(m: DocModel, keep: Boolean = false): DocModel {
        val o = ByteArrayOutputStream(); Docx.write(m, o); return Docx.read(ByteArrayInputStream(o.toByteArray()), keepChanges = keep)
    }
    private fun odt(m: DocModel): DocModel { val o = ByteArrayOutputStream(); Odf.writeOdt(m, o); return Odf.readOdt(ByteArrayInputStream(o.toByteArray())) }
    private fun text(m: DocModel) = m.paras.joinToString("\n") { p -> p.runs.joinToString("") { it.text } }

    @Test fun mergeValuesAreTakenLiterally() {
        val m = DocModel(listOf(Para(PStyle.BODY, "Hi «Name», you owe «Amount». «name» again; «Missing» stays; «» and «unclosed")))
        val odd = listOf("\$1 \\0 \$&", "«Amount»", "👩‍💻 हिंदी العربية", "x".repeat(20_000), "", "<b>&amp;\"'</b>")
        for (v in odd) {
            val out = MailMerge.fillDoc(m, mapOf("Name" to v, "AMOUNT " to "9"))
            val t = text(out)
            assertTrue(v.take(40), t.startsWith("Hi $v, you owe 9. $v again; «Missing» stays; «» and «unclosed"))
            for (back in listOf(docx(out), odt(out))) assertEquals(t, text(back))
        }
    }

    @Test fun mergeDataEdgeCases() {
        val empty = Sheet("S")
        assertEquals(emptyList<String>() to emptyList<Map<String, String>>(), MailMerge.records(empty))
        val headerOnly = Sheet("S").apply { set(0, 0, "Name"); set(0, 2, "City") }
        val (names, recs) = MailMerge.records(headerOnly)
        assertEquals(listOf("Name", "City"), names); assertTrue(recs.isEmpty())
        val dup = Sheet("S").apply { set(0, 0, "A"); set(0, 1, "A"); set(1, 0, "first"); set(1, 1, "second"); set(3, 0, "after a blank row") }
        val r = MailMerge.records(dup).second
        assertEquals(2, r.size)
        assertEquals("a blank row in the data is skipped", "after a blank row", r[1]["A"])
        assertEquals(listOf("A", "A (2)"), MailMerge.records(dup).first)
        assertEquals("second", r[0]["A (2)"])
        val none = MailMerge.merge(DocModel(listOf(Para(PStyle.BODY, "«A»"))), emptyList())
        assertTrue("no records still gives a document", none.paras.isNotEmpty())
        assertTrue(docx(none).paras.isNotEmpty())
    }

    @Test fun fieldNamesWithXmlSpecialsSaveAsMergeFields() {
        val name = "A&B \"q\" <x>"
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(Run("Dear "), Run(MailMerge.mark(name), b = true)))))
        val back = docx(m)
        assertEquals(listOf(name), MailMerge.fields(back))
        assertEquals("Dear Z", text(MailMerge.fillDoc(back, mapOf(name to "Z"))))
    }

    @Test fun bigMergesStayQuick() {
        val doc = DocModel((0 until 30).map { Para(PStyle.BODY, "Line $it for «Name» in «City» with a footnote") })
        val recs = (0 until 2000).map { mapOf("Name" to "Person $it", "City" to "City $it") }
        val t = System.nanoTime()
        val out = MailMerge.merge(doc, recs)
        assertEquals(60_000, out.paras.size)
        assertTrue("2000 letters in ${(System.nanoTime() - t) / 1e9}s", (System.nanoTime() - t) / 1e9 < 10)
        assertEquals(2000, out.paras.count { it.pageBreak } + 1)
    }

    @Test fun trackedEditsAtTheEdges() {
        val start = listOf(Run("Hello world"))
        // delete everything: all kept as deleted
        val (a, _) = Runs.editTracked(start, "", null, 0)
        assertEquals("Hello world", Runs.plain(a)); assertTrue(a.all { it.rev == 2 })
        assertEquals("", Runs.plain(Runs.resolve(a, true))); assertEquals("Hello world", Runs.plain(Runs.resolve(a, false)))
        // insert at the very start and the very end
        val (b0, _) = Runs.editTracked(start, ">Hello world", null, 1)
        val (b, _) = Runs.editTracked(b0, ">Hello world<", null, 13)
        assertEquals(listOf(">", "Hello world", "<"), b.map { it.text }); assertEquals(listOf(1, 0, 1), b.map { it.rev })
        // typing inside one's own insertion keeps it one insertion, nothing marked deleted
        val (c, _) = Runs.editTracked(b, ">>Hello world<", null, 2)
        assertTrue(c.none { it.rev == 2 }); assertEquals(">>", c.first().text)
        // backspace over own insertion removes it outright
        val (d, _) = Runs.editTracked(c, "Hello world<", null, 0)
        assertEquals("Hello world<", Runs.plain(d)); assertTrue(d.none { it.rev == 2 })
        // replacing everything (select all, type): old text deleted, new inserted, both survive docx
        val (e, _) = Runs.editTracked(start, "Bye", null, 3)
        assertEquals(listOf(2, 1), e.map { it.rev }.distinct())
        val m = DocModel(listOf(Para(PStyle.BODY, e)))
        val kept = docx(m, keep = true)
        assertEquals(e.map { it.text to it.rev }, kept.paras[0].runs.map { it.text to it.rev })
        assertEquals("Bye", text(docx(m)))                     // read without keeping: accepted
        assertEquals("other formats get the changes accepted", "Bye", text(odt(m)))
        assertEquals("Bye", Docx.toPlain(m).trim()); assertEquals("Bye", Rtf.read(Rtf.write(m)).paras.joinToString { it.text }.trim())
        // no change at all
        assertEquals(start, Runs.editTracked(start, "Hello world", null, 3).first)
    }

    @Test fun watermarkEdgeCases() {
        for (w in listOf("   ", "<CONFIDENTIAL & \"draft\">", "👩‍💻 हिंदी", "W".repeat(500))) {
            val m = DocModel(listOf(Para(PStyle.BODY, "Body"))).also { it.watermark = w }
            assertEquals(w.trim(), docx(m).watermark.trim())
            assertEquals("Body", text(docx(m)).trim())
        }
    }

    @Test fun hostilePageSetupsAreTamed() {
        val bad = listOf(PageSetup(0f, 0f), PageSetup(1e9f, 1e9f), PageSetup(600f, 800f, 500f, 500f, 700f, 700f), PageSetup(cols = 99, colGap = 1e6f),
            PageSetup(Float.NaN, Float.POSITIVE_INFINITY, -50f, -50f, cols = -3, colGap = -10f))
        for (p in bad) {
            val s = p.sane()
            assertTrue("$p -> $s", s.wPt in 72f..4320f && s.hPt in 72f..4320f && s.wPt - s.left - s.right >= 71.9f && s.hPt - s.top - s.bottom >= 71.9f)
            assertTrue(s.cols in 1..4 && s.colGap >= 0f && s.colGap <= (s.wPt - s.left - s.right) / 3f + 0.01f)
        }
        assertTrue(PageSetup().sane() === PageSetup().sane() || PageSetup().sane() == PageSetup())
        val m = DocModel(listOf(Para(PStyle.BODY, "x")), DocLooks(DocLooks.Default.byStyle, page = PageSetup(cols = 4, colGap = 10f)))
        assertEquals(4, docx(m).looks.page.cols)
    }

    @Test fun pdfConversionOddText() {
        val pages = listOf("   \n\t\n", "x".repeat(1_000_000), "a-\n-b\n\u0000\u0007 ctrl", "")
        val d = PdfConvert.toDoc(pages)
        assertTrue(d.paras.size >= 4)
        assertTrue(text(docx(d)).contains("x".repeat(1000)))
        val w = PdfConvert.toWorkbook(listOf(listOf(listOf("", " ", "\t")), listOf(listOf("1,2,3", "-0", "1e5", "∞"))))
        assertEquals(listOf("Page 1", "Page 2").drop(1), w.sheets.map { it.name }.filter { it == "Page 2" })
        val big = PdfConvert.compare(List(3) { "same\n".repeat(20_000) }, List(3) { "other\n".repeat(20_000) })
        assertTrue(big.isNotEmpty())
    }

    @Test fun brokenFlatOpenDocument() {
        val head = """<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" office:mimetype="application/vnd.oasis.opendocument.text">"""
        val cases = listOf(
            head + "<office:body><office:text><text:p>Hi</text:p></office:text></office:body></office:document>",
            head + "<office:body><office:text><text:p>Hi</text:p><draw:frame><draw:object><office:document><office:body>nested never closed",
            head + "<office:body><office:text><text:p>Hi</text:p><draw:frame><draw:object><office:document><office:body><office:document><office:body/></office:document></office:body></office:document></draw:object></draw:frame></office:text></office:body></office:document>",
            head, head + "<office:body>", "<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\">",
        )
        for ((i, c) in cases.withIndex()) {
            val r = runCatching { Odf.readOdt(ByteArrayInputStream(c.toByteArray())) }
            if (i == 0 || i == 2) assertEquals("case $i", "Hi", r.getOrThrow().paras.first().runs.joinToString("") { it.text })
            else assertTrue("case $i fails cleanly or reads", r.isSuccess || r.exceptionOrNull() is Exception)
        }
        assertEquals(null, FlatOdf.kind("<html>office:document office:mimetype=\"application/vnd.oasis.opendocument.chart\"</html>".toByteArray()))
    }
}
