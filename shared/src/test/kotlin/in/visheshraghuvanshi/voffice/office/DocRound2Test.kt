package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Round 2: H5/H6, underline styles/spacing/small caps, bookmarks/captions, custom styles, table merges, sections, drop caps. */
class DocRound2Test {
    private fun docxRoundTrip(m: DocModel): DocModel {
        val out = ByteArrayOutputStream(); Docx.write(m, out)
        return Docx.read(ByteArrayInputStream(out.toByteArray()))
    }
    private fun odtRoundTrip(m: DocModel): DocModel {
        val out = ByteArrayOutputStream(); Odf.writeOdt(m, out)
        return Odf.readOdt(ByteArrayInputStream(out.toByteArray()))
    }

    @Test fun headings5And6DocxOdtMarkdownHtml() {
        val m = DocModel(listOf(Para(PStyle.H5, "Five"), Para(PStyle.H6, "Six"), Para(PStyle.BODY, "body")))
        assertEquals(listOf(PStyle.H5, PStyle.H6), docxRoundTrip(m).paras.take(2).map { it.style })
        assertEquals(listOf(PStyle.H5, PStyle.H6), odtRoundTrip(m).paras.take(2).map { it.style })
        val md = Docx.toMarkdown(m)
        assertTrue(md.contains("##### Five") && md.contains("###### Six"))
        val back = Docx.readText(ByteArrayInputStream(md.toByteArray()), markdown = true)
        assertEquals(listOf(PStyle.H5, PStyle.H6), back.paras.take(2).map { it.style })
        val html = Html.write(m)
        assertTrue(html.contains("<h5") && html.contains("<h6"))
        assertEquals(11, PStyle.H5.ordinal); assertEquals(12, PStyle.H6.ordinal)
    }

    @Test fun runExtensionsDocxOdt() {
        val m = DocModel(listOf(Para(PStyle.BODY, listOf(
            Run("wavy ", u = true, uStyle = 3), Run("wide ", spacing = 1.5f), Run("caps", smallCaps = true),
            Run(" dbl", u = true, uStyle = 1)))))
        for (back in listOf(docxRoundTrip(m), odtRoundTrip(m))) {
            val runs = back.paras[0].runs
            assertEquals(3, runs.first { it.text.contains("wavy") }.uStyle)
            assertEquals(1, runs.first { it.text.contains("dbl") }.uStyle)
            assertEquals(1.5f, runs.first { it.text.contains("wide") }.spacing, 0.01f)
            assertTrue(runs.first { it.text.contains("caps") }.smallCaps)
        }
        assertTrue(Html.write(m).contains("text-decoration-style:wavy"))
        assertTrue(Html.write(m).contains("font-variant:small-caps"))
    }

    @Test fun bookmarksCaptionsCrossRefs() {
        val m = DocModel(listOf(Para(PStyle.BODY, "intro"), Para(PStyle.BODY, "picture here")))
        m.setBookmark("Start Here", m.paras[0])
        val bm = m.addCaption("Figure", "A chart", after = 1)
        assertEquals("Figure_1", bm)
        assertEquals("Figure 1", m.crossRefText(bm))
        assertEquals(2, m.bookmarkAt(bm))
        val back = docxRoundTrip(m)
        assertTrue("bookmarks: ${back.bookmarks.map { it.name }}", back.bookmarks.any { it.name == "Start_Here" })
        assertTrue(back.bookmarks.any { it.name == "Figure_1" })
        assertTrue(back.paras.any { it.text.startsWith("Figure 1") })
        val backOdt = odtRoundTrip(m)
        assertTrue(backOdt.bookmarks.any { it.name == "Figure_1" })
    }

    @Test fun customStyleRoundTrip() {
        val m = DocModel(listOf(Para(PStyle.BODY, "styled"), Para(PStyle.BODY, "plain")))
        m.createCustomStyle("My Quote", Look(font = "Georgia", sizePt = 14f, italic = true, color = 0xFFAA0000.toInt()))
        m.applyCustomStyle(m.paras[0], "My Quote")
        assertEquals(listOf("My Quote"), m.customStyles())
        val back = docxRoundTrip(m)
        val p = back.paras.first { it.text == "styled" }
        assertNotNull(p.styleId)
        assertEquals(14f, back.looks.of(p).sizePt, 0.1f)
        assertTrue(back.looks.of(p).italic)
    }

    @Test fun tableMergeShadingRepeatHeader() {
        val t = TableData(listOf(listOf("A", "B", "C"), listOf("1", "2", "3"), listOf("4", "5", "6")))
        t.mergeCells(1, 0, 1, 2)
        t.shading[TableData.richKey(0, 0)] = 0xFFDDEEFF.toInt()
        t.repeatHeader = true; t.borderStyle = 1; t.cellPad = 8f
        t.textDir[TableData.richKey(2, 2)] = 2
        val m = DocModel(listOf(Para().also { it.table = t }))
        for (back in listOf(docxRoundTrip(m), odtRoundTrip(m))) {
            val bt = back.paras.firstNotNullOf { it.table }
            assertEquals(1 to 2, bt.spanAt(1, 0))
            assertTrue(bt.isCovered(1, 1))
            assertTrue("repeatHeader", bt.repeatHeader)
            assertEquals(0xFFDDEEFF.toInt(), bt.shading[TableData.richKey(0, 0)])
        }
        val bt = docxRoundTrip(m).paras.firstNotNullOf { it.table }
        assertEquals(1, bt.borderStyle)
        assertEquals(8f, bt.cellPad, 0.1f)
        assertEquals(2, bt.textDir[TableData.richKey(2, 2)])
    }

    @Test fun sectionsDropCapLineNumbersTextBox() {
        val m = DocModel(listOf(Para(PStyle.BODY, "Once upon a time"), Para(PStyle.BODY, "second section")))
        m.paras[0].dropCap = true; m.paras[0].sectionBreak = true
        m.header = "First header"; m.footer = "First footer"
        m.syncSections(); m.sections[0] = SectionProps("Second header", "Second footer")
        m.paras += Para().also { it.textBox = TextBoxBlock("boxed text", 1, 0xFFEEEEEE.toInt()) }
        m.looks = DocLooks(m.looks.byStyle, m.looks.byId, m.looks.page.copy(lineNumbers = true))
        val back = docxRoundTrip(m)
        assertTrue(back.paras[0].dropCap)
        assertTrue(back.paras[0].sectionBreak)
        assertEquals("First header", back.header)
        assertEquals("Second header", back.sections.firstOrNull()?.header)
        assertTrue(back.looks.page.lineNumbers)
        assertTrue(back.paras.any { it.textBox?.text == "boxed text" })
    }
}
