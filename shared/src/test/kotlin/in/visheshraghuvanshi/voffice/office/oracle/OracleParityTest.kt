package `in`.visheshraghuvanshi.voffice.office.oracle

import `in`.visheshraghuvanshi.voffice.office.Formats
import `in`.visheshraghuvanshi.voffice.office.Sheet
import `in`.visheshraghuvanshi.voffice.office.Workbook
import `in`.visheshraghuvanshi.voffice.office.parseNumber
import `in`.visheshraghuvanshi.voffice.office.parseRef
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import kotlin.random.Random

/**
 * Parity of the sheet editor's engine (now Rust, rust/core/src/book.rs) with the Kotlin engine it replaced (KotlinEngine.kt, kept
 * only as this reference): the spreadsheet files of the corpus, the shared cases, and many generated formulas give the same values.
 */
class OracleParityTest {
    private val corpus = File(System.getProperty("corpus.dir") ?: "app/src/test/resources/corpus")

    @Test fun corpusSheetsAgree() {
        assumeTrue(corpus.isDirectory)
        val files = corpus.listFiles()!!.filter { it.extension in setOf("xlsx", "ods", "fods", "xls", "csv") }
        assertTrue(files.size >= 6)
        for (f in files) {
            val wb = Formats.readSheet(f.inputStream(), Formats.detect(f.name) { f.inputStream() })
            assertEquals(f.name, emptyList<String>(), Oracle.diff(wb.sheets))
        }
    }

    @Test fun sharedCasesAgree() {
        val file = listOf("../rust/testdata/engine_cases.tsv", "rust/testdata/engine_cases.tsv").map { File(it) }.firstOrNull { it.exists() }
        assumeTrue(file != null)
        val diffs = ArrayList<String>(); var sheet = Sheet("S"); var n = 0
        fun check() { if (sheet.cells.isNotEmpty()) { diffs += Oracle.diff(sheet); n++ } }
        for (line in file!!.readLines()) {
            if (line.startsWith("#") || line.isBlank()) continue
            val p = line.split('\t', limit = 3)
            when (p[0]) {
                "case" -> { check(); sheet = Sheet("S") }
                "cell" -> { val (r, c) = parseRef(p[1])!!; sheet.set(r, c, p.getOrElse(2) { "" }) }
            }
        }
        check()
        assertTrue(n > 20)
        assertEquals(emptyList<String>(), diffs)
    }

    /** Thousands of random formulas over numbers, text, booleans, blanks and errors, on two sheets that refer to each other. */
    @Test fun generatedFormulasAgree() {
        val rnd = Random(20261213)
        val inputs = listOf("1", "2.5", "-3", "0", "1e3", "abc", "ABC", "", "TRUE", "false", " 7 ", "1/2", "12%", "=1/0", "=\"5\"", "2026-01-31")
        // AND and OR are left out: the Rust engine now follows Excel there (text in a range is skipped, typed text is #VALUE!),
        // and the old Kotlin engine does not. rust/core/tests/funcs_info.rs tests them against Excel.
        val funcs = listOf("SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "ABS", "ROUND", "INT", "MOD", "POWER", "SQRT", "IF", "NOT",
            "LEN", "UPPER", "LOWER", "TRIM", "LEFT", "RIGHT", "MID", "CONCATENATE", "IFERROR", "ISNUMBER", "ISTEXT", "ISBLANK", "VALUE", "TEXT")
        val ops = listOf("+", "-", "*", "/", "^", "&", "=", "<>", "<", ">", "<=", ">=")
        fun ref(): String = listOf("A", "B", "C").random(rnd) + (1 + rnd.nextInt(6))
        fun atom(d: Int): String = when (rnd.nextInt(if (d > 2) 3 else 6)) {
            0 -> ref(); 1 -> rnd.nextInt(-5, 20).toString(); 2 -> "\"" + listOf("x", "1", "", "Ab").random(rnd) + "\""
            3 -> funcs.random(rnd) + "(" + (1..1 + rnd.nextInt(3)).joinToString(",") { atom(d + 1) } + ")"
            4 -> "SUM(" + ref() + ":" + ref() + ")"
            else -> atom(d + 1) + ops.random(rnd) + atom(d + 1)
        }
        val wb = Workbook(mutableListOf(Sheet("One"), Sheet("Two")))
        for (sh in wb.sheets) for (r in 0 until 6) for (c in 0 until 3) inputs.random(rnd).let { if (it.isNotEmpty()) sh.set(r, c, it) }
        for (sh in wb.sheets) for (r in 0 until 400) sh.set(r, 4, "=" + atom(0) + (if (rnd.nextInt(5) == 0) "+" + (if (sh.name == "One") "Two" else "One") + "!" + ref() else ""))
        assertEquals(emptyList<String>(), Oracle.diff(wb.sheets))
        // And after edits, structural changes and a sort.
        wb.sheets[0].set(0, 0, "42"); wb.sheets[1].insertRow(2); wb.sheets[0].deleteCol(1); wb.sheets[1].sortBy(4, true, false)
        assertEquals(emptyList<String>(), Oracle.diff(wb.sheets))
    }

    /** Typed numbers follow the Rust rule (formulas read text the same way); the old engine also took Java's "1d" and hex forms. */
    @Test fun typedNumbers() {
        for (t in listOf("1", " 2 ", "-3.5", "1e3", "1E-2", ".5", "5.", "+4", "NaN", "Infinity", "-Infinity", "1,000", "12%", "1d", "0x10", "abc", "", "1e", "--1"))
            assertEquals(t, documents.core.BookEngine(true).use { e ->
                e.reset(listOf("S")); e.setCells(0u, listOf(documents.core.CellEntry(0u, 0u, t), documents.core.CellEntry(0u, 1u, "=ISNUMBER(A1)")))
                if (t.isEmpty()) null else e.value(0u, 0u, 1u).let { (it as documents.core.CellValue.Bool).value }
            }, if (t.isEmpty()) null else parseNumber(t) != null)
    }
}
