package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

class MailMergeTest {
    private fun letter() = DocModel(listOf(
        Para(PStyle.H1, listOf(Run("Dear "), Run("«First Name»", b = true), Run(","))),
        Para(PStyle.BODY, "Your order «Order» ships to «City». «Unknown» stays."),
        Para().also { it.table = TableData(listOf(listOf("Item", "«Order»"))) },
    )).also { it.header = "For «First Name»" }

    private val csv = "First Name,City,Order\nAsha,Pune,A-1\n,,\nRavi,Delhi,B-2\n"

    @Test fun recordsFromCsv() {
        val (names, recs) = MailMerge.records(Formats.readSheet(ByteArrayInputStream(csv.toByteArray()), "csv").sheets[0])
        assertEquals(listOf("First Name", "City", "Order"), names)
        assertEquals(2, recs.size)
        assertEquals("Ravi", recs[1]["First Name"])
    }

    @Test fun fieldsAndMerge() {
        val m = letter()
        assertEquals(listOf("First Name", "Order", "City", "Unknown"), MailMerge.fields(m))
        val recs = MailMerge.records(Formats.readSheet(ByteArrayInputStream(csv.toByteArray()), "csv").sheets[0]).second
        val out = MailMerge.merge(m, recs)
        assertEquals(6, out.paras.size)
        assertEquals("Dear Asha,", out.paras[0].text)
        assertTrue(out.paras[0].runs.first { it.text == "Asha" }.b)
        assertEquals("Your order A-1 ships to Pune. «Unknown» stays.", out.paras[1].text)
        assertEquals("B-2", out.paras[5].table!!.cells[0][1])
        assertTrue(out.paras[3].pageBreak)
        assertEquals("Dear Ravi,", out.paras[3].text)
        assertEquals("For «First Name»", out.header)
        assertEquals("For Asha", MailMerge.fillDoc(m, recs[0]).header)
        // The template is unchanged.
        assertEquals("Dear «First Name»,", m.paras[0].text)
    }

    @Test fun footnotesRenumberPerCopy() {
        val m = DocModel(listOf(Para(PStyle.BODY, "Hi «N»" + Notes.sup(1)))); m.footnotes += "Note for «N»"
        val out = MailMerge.merge(m, listOf(mapOf("N" to "A"), mapOf("N" to "B")))
        assertEquals("Hi B" + Notes.sup(2), out.paras[1].text)
        assertEquals(listOf("Note for A", "Note for B"), out.footnotes.toList())
    }

    @Test fun docxKeepsMergeFields() {
        val out = ByteArrayOutputStream(); Docx.write(letter(), out)
        java.io.File("build/merge.docx").also { it.parentFile.mkdirs() }.writeBytes(out.toByteArray())
        val xml = String(readZip(ByteArrayInputStream(out.toByteArray()))["word/document.xml"]!!)
        assertTrue(xml, "MERGEFIELD &quot;First Name&quot;" in xml)
        val back = Docx.read(ByteArrayInputStream(out.toByteArray()))
        assertEquals("Dear «First Name»,", back.paras[0].text)
        assertEquals(listOf("First Name", "Order", "City", "Unknown"), MailMerge.fields(back))
    }
}
