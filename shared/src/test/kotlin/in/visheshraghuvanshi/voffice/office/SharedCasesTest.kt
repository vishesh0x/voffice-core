package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

/** Runs rust/testdata/engine_cases.tsv, the file the Rust engine's tests also run, so both engines must agree. */
class SharedCasesTest {
    @Test fun sharedEngineCases() {
        val file = listOf("../rust/testdata/engine_cases.tsv", "rust/testdata/engine_cases.tsv").map { File(it) }.firstOrNull { it.exists() }
        assumeTrue("shared case file not found", file != null)
        val failures = ArrayList<String>(); var name = ""; var sheet = Sheet("S"); var count = 0
        for (line in file!!.readLines()) {
            if (line.startsWith("#") || line.isBlank()) continue
            val p = line.split('\t', limit = 3)
            when (p[0]) {
                "case" -> { name = p[1]; sheet = Sheet("S") }
                "cell" -> { val (r, c) = parseRef(p[1])!!; sheet.set(r, c, p.getOrElse(2) { "" }) }
                "expect" -> {
                    count++
                    val (r, c) = parseRef(p[1])!!
                    val got = sheet.display(r, c)
                    if (got != p[2]) failures += "$name: ${p[1]} expected \"${p[2]}\" got \"$got\""
                }
                else -> error("unknown line kind ${p[0]}")
            }
        }
        assertTrue("only $count expectations ran", count > 60)
        assertTrue("\n" + failures.joinToString("\n"), failures.isEmpty())
    }
}
