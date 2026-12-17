package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Multi-level lists: numbering restarts per level, labels follow the level, and the level survives docx, odt, rtf and markdown. */
class ListLevelsTest {
    private fun item(s: PStyle, t: String, l: Int) = Para(s, t).also { it.level = l }
    private fun sample() = DocModel(listOf(
        Para(PStyle.BODY, "Intro"),
        item(PStyle.NUMBER, "One", 0), item(PStyle.NUMBER, "One a", 1), item(PStyle.NUMBER, "One b", 1),
        item(PStyle.NUMBER, "Deep", 2), item(PStyle.NUMBER, "Two", 0), item(PStyle.NUMBER, "Two a", 1),
        item(PStyle.BULLET, "Dot", 0), item(PStyle.BULLET, "Sub dot", 1),
    ))
    private fun shape(m: DocModel) = m.paras.filter { it.text.isNotBlank() }.map { Triple(it.text, it.style, it.level) }

    @Test fun numbersAndLabels() {
        val m = sample()
        val n = DocLists.numbers(m.paras)
        assertEquals(listOf("", "1.", "a.", "b.", "i.", "2.", "a.", "•", "◦"), m.paras.mapIndexed { i, p -> DocLists.label(p, n[i]) })
        assertEquals("xiv.", DocLists.number(2, 14))
        assertEquals("aa.", DocLists.number(1, 27))
    }

    @Test fun docxRoundTrip() {
        val out = ByteArrayOutputStream(); Docx.write(sample(), out); java.io.File("build/lists.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        assertEquals(shape(sample()), shape(Docx.read(ByteArrayInputStream(out.toByteArray()))))
    }

    @Test fun odtRoundTrip() {
        val out = ByteArrayOutputStream(); Odf.writeOdt(sample(), out); java.io.File("build/lists.odt").writeBytes(out.toByteArray())
        assertEquals(shape(sample()), shape(Odf.readOdt(ByteArrayInputStream(out.toByteArray()))))
    }

    @Test fun rtfKeepsIndentAndLabels() {
        val rtf = Rtf.write(sample())
        assert("\\li1440" in rtf) { "level 2 indent" }
        assert("a." in rtf && "i." in rtf)
    }

    @Test fun markdownRoundTrip() {
        val md = Docx.toMarkdown(sample())
        assert("    1. One a" in md || "    a" in md) { md }
        val back = Docx.readText(ByteArrayInputStream(md.toByteArray()), markdown = true)
        assertEquals(shape(sample()).map { it.third }, shape(back).map { it.third })
    }
}
