package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** Newspaper columns in page setup survive .docx and .odt. */
class ColumnsTest {
    private fun sample() = DocModel(List(60) { Para(PStyle.BODY, "Paragraph $it of a long article that flows from column to column.") },
        DocLooks(DocLooks.Default.byStyle, page = PageSetup(cols = 2, colGap = 24f)))

    @Test fun docx() {
        val out = ByteArrayOutputStream(); Docx.write(sample(), out)
        java.io.File("build/columns.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        val p = Docx.read(ByteArrayInputStream(out.toByteArray())).looks.page
        assertEquals(2, p.cols); assertEquals(24f, p.colGap, 0.1f)
    }

    @Test fun odt() {
        val out = ByteArrayOutputStream(); Odf.writeOdt(sample(), out)
        java.io.File("build/columns.odt").writeBytes(out.toByteArray())
        val p = Odf.readOdt(ByteArrayInputStream(out.toByteArray())).looks.page
        assertEquals(2, p.cols); assertEquals(24f, p.colGap, 0.5f)
    }

    @Test fun oneColumnByDefault() {
        val out = ByteArrayOutputStream(); Docx.write(DocModel(), out)
        assertEquals(1, Docx.read(ByteArrayInputStream(out.toByteArray())).looks.page.cols)
    }
}
