package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Watermark and a different first-page header / footer, through .docx and .odt. */
class WatermarkFirstPageTest {
    private fun sample() = DocModel(listOf(Para(PStyle.TITLE, "Cover"), Para(PStyle.BODY, "Body").also { it.pageBreak = true })).also {
        it.header = "Report"; it.footer = "Page {PAGE}"; it.firstPage = true; it.firstHeader = ""; it.firstFooter = "Company confidential"; it.watermark = "DRAFT"
    }

    @Test fun docx() {
        val out = ByteArrayOutputStream(); Docx.write(sample(), out)
        java.io.File("build/watermark.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        val z = readZip(ByteArrayInputStream(out.toByteArray()))
        assertTrue(String(z["word/document.xml"]!!).contains("<w:titlePg/>"))
        assertTrue(String(z["word/header1.xml"]!!).contains("string=\"DRAFT\""))
        val back = Docx.read(ByteArrayInputStream(out.toByteArray()))
        assertEquals("Report", back.header); assertEquals("Page {PAGE}", back.footer)
        assertTrue(back.firstPage); assertEquals("", back.firstHeader); assertEquals("Company confidential", back.firstFooter)
        assertEquals("DRAFT", back.watermark)
        assertEquals("", back.headerOn(1)); assertEquals("Report", back.headerOn(2))
    }

    @Test fun docxPlain() {
        val m = DocModel(listOf(Para(PStyle.BODY, "x"))).also { it.header = "H" }
        val out = ByteArrayOutputStream(); Docx.write(m, out)
        val back = Docx.read(ByteArrayInputStream(out.toByteArray()))
        assertFalse(back.firstPage); assertEquals("", back.watermark); assertEquals("H", back.headerOn(1))
        assertFalse(String(readZip(ByteArrayInputStream(out.toByteArray()))["word/header1.xml"]!!).contains("textpath"))
    }

    @Test fun odt() {
        val out = ByteArrayOutputStream(); Odf.writeOdt(sample(), out)
        java.io.File("build").mkdirs(); java.io.File("build/firstpage.odt").writeBytes(out.toByteArray())
        val back = Odf.readOdt(ByteArrayInputStream(out.toByteArray()))
        assertEquals("Report", back.header); assertTrue(back.firstPage); assertEquals("Company confidential", back.firstFooter); assertEquals("", back.firstHeader)
    }
}
