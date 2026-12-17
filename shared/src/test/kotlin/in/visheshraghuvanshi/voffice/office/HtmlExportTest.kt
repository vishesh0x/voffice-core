package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertTrue
import org.junit.Test

/** The web page keeps structure (headings, nested lists, code, tables, notes) and formatting, and escapes text. */
class HtmlExportTest {
    @Test fun structureAndFormatting() {
        val m = DocModel(listOf(
            Para(PStyle.TITLE, "A <b> & c"), Para(PStyle.H2, "Part"),
            Para(PStyle.BODY, listOf(Run("bold", b = true), Run(" link", link = "https://example.org"), Run(" red", color = 0xFFFF0000.toInt()))),
            Para(PStyle.NUMBER, "one"), Para(PStyle.NUMBER, "sub").also { it.level = 1 }, Para(PStyle.NUMBER, "two"),
            Para(PStyle.CODE, "x < 1"), Para(PStyle.CODE, "y"),
            Para().also { it.table = TableData(listOf(listOf("a", "b"))) },
        ))
        val h = Html.write(m, "T")
        listOf("<p class=\"title\">A &lt;b&gt; &amp; c</p>", "<h2>Part</h2>", "<b>bold</b>", "<a href=\"https://example.org\"> link</a>", "color:#ff0000",
            "<ol type=\"1\"><li>one<ol type=\"a\"><li>sub</li></ol></li><li>two</li></ol>", "<pre>x &lt; 1\ny", "<td>a</td><td>b</td>").forEach {
            assertTrue("missing $it in\n$h", it in h)
        }
    }
}
