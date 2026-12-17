package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Subtitle, Heading 4 and Code keep their style through docx, odt and markdown (code as a fenced block, written as typed). */
class MoreStylesTest {
    private fun sample() = DocModel(listOf(
        Para(PStyle.TITLE, "Report"), Para(PStyle.SUBTITLE, "Second draft"), Para(PStyle.H1, "Part"), Para(PStyle.H4, "Small heading"),
        Para(PStyle.BODY, "Run this:"), Para(PStyle.CODE, "val x = a * b_c"), Para(PStyle.CODE, "  print(x) # done"), Para(PStyle.BODY, "After"),
    ))
    private fun shape(m: DocModel) = m.paras.filter { it.text.isNotEmpty() }.map { it.style to it.text }

    @Test fun docx() {
        val out = ByteArrayOutputStream(); Docx.write(sample(), out)
        java.io.File("build/styles.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        assertEquals(shape(sample()), shape(Docx.read(ByteArrayInputStream(out.toByteArray()))))
    }

    @Test fun odt() {
        val out = ByteArrayOutputStream(); Odf.writeOdt(sample(), out)
        java.io.File("build/styles.odt").writeBytes(out.toByteArray())
        assertEquals(shape(sample()), shape(Odf.readOdt(ByteArrayInputStream(out.toByteArray()))))
    }

    @Test fun markdown() {
        val md = Docx.toMarkdown(sample())
        assert("```\nval x = a * b_c\n  print(x) # done\n```" in md) { md }
        assert("#### Small heading" in md)
        val back = shape(Docx.readText(ByteArrayInputStream(md.toByteArray()), markdown = true))
        assertEquals(shape(sample()).filter { it.first == PStyle.CODE || it.first == PStyle.H4 }, back.filter { it.first == PStyle.CODE || it.first == PStyle.H4 })
    }
}
