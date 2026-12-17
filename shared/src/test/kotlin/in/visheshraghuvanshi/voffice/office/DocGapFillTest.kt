package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.util.zip.ZipInputStream

/** HTML/EPUB/compare/grammar/thesaurus/equations through the Rust core, .wps detection, and table operations. */
class DocGapFillTest {
    private fun doc() = DocModel(listOf(
        Para(PStyle.H1, "Chapter One"),
        Para(PStyle.BODY, listOf(Run("The quick "), Run("brown", b = true), Run(" fox."))),
        Para(PStyle.BULLET, "first"), Para(PStyle.BULLET, "second"),
    ))

    @Test fun htmlRoundTripThroughFormats() {
        val out = ByteArrayOutputStream()
        Formats.writeDoc(doc(), "page.html", out)
        val html = out.toString(Charsets.UTF_8)
        assertTrue(html.contains("<h1"))
        assertEquals("html", Formats.detect("page.html") { ByteArrayInputStream(out.toByteArray()) })
        assertEquals("html", Formats.detect("download") { ByteArrayInputStream(out.toByteArray()) })
        val back = Formats.readDoc(ByteArrayInputStream(out.toByteArray()), "html")
        assertTrue(back.paras.any { it.text.contains("quick") && it.text.contains("fox") })
        assertTrue(back.paras.any { it.style == PStyle.H1 && it.text.contains("Chapter") })
    }

    @Test fun epubExportIsABook() {
        val out = ByteArrayOutputStream()
        Formats.writeDoc(doc(), "book.epub", out)
        val names = ArrayList<String>()
        ZipInputStream(ByteArrayInputStream(out.toByteArray())).use { z ->
            var e = z.nextEntry
            while (e != null) { names += e.name; e = z.nextEntry }
        }
        assertTrue("mimetype first: $names", names.firstOrNull() == "mimetype")
        assertTrue(names.any { it.endsWith(".opf") })
        assertTrue(names.any { it.endsWith(".xhtml") || it.endsWith(".html") })
    }

    @Test fun wpsOpensAsLegacyDocCopy() {
        // A .wps name maps to the legacy Word reader and always opens as an editable copy.
        assertTrue(Formats.opensAsCopy("letter.wps", "doc"))
    }

    @Test fun grammarAndThesaurus() {
        val issues = RustDoc.grammar("This is a apple. The the fox.", "en")
        assertTrue("issues: $issues", issues.any { it.rule == "a_an" })
        assertTrue(RustDoc.synonyms("happy").contains("glad"))
        assertTrue(RustDoc.synonyms("Happy").contains("Glad"))
        assertTrue(RustDoc.synonyms("notawordxyz").isEmpty())
    }

    @Test fun compareMarksChanges() {
        val a = DocModel(listOf(Para(PStyle.BODY, "The quick fox jumps.")))
        val b = DocModel(listOf(Para(PStyle.BODY, "The slow fox jumps high.")))
        val r = RustDoc.compare(a, b, "Ana")
        assertTrue("insertions=${r.insertions} deletions=${r.deletions}", r.insertions > 0 && r.deletions > 0)
        assertTrue(r.doc.hasRevisions)
        assertEquals("The slow fox jumps high.", r.doc.accepted().paras[0].text)
    }

    @Test fun equations() {
        assertTrue(RustDoc.equationText("x^2 + y^2 = r^2").contains("x²"))
        assertTrue(RustDoc.equationMathml("\\frac{a}{b}").contains("<mfrac>"))
        assertTrue(RustDoc.equationOmml("\\frac{a}{b}").contains("m:f"))
    }

    @Test fun tableSortTransposeAutoFit() {
        val t = TableData(listOf(
            listOf("Name", "Score"),
            listOf("bob", "10"),
            listOf("Ana", "2"),
            listOf("cy", "30"),
        ))
        t.sortBy(1)
        assertEquals(listOf("Name", "Ana", "bob", "cy"), t.cells.map { it[0] })
        t.sortBy(0, ascending = false)
        assertEquals(listOf("Name", "cy", "bob", "Ana"), t.cells.map { it[0] })
        t.transpose()
        assertEquals(2, t.rowCount); assertEquals(4, t.colCount)
        assertEquals("Name", t.cells[0][0]); assertEquals("Score", t.cells[1][0])
        val wide = TableData(listOf(listOf("a", "a much longer cell of text"), listOf("b", "x")))
        wide.autoFitWidths()
        assertTrue(wide.fractions()[1] > wide.fractions()[0])
    }
}
