package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assume.assumeTrue
import org.junit.Test

/** Not a correctness test: run with BENCH=1 to time the sheet engine on the host (numbers are indicative only, not a device). */
class EngineBenchmark {
    @Test fun compare() {
        assumeTrue(System.getenv("BENCH") == "1")
        for (rows in listOf(1_000, 5_000)) {
            val s = Sheet("B"); Workbook(mutableListOf(s))
            for (r in 0 until rows) {
                s.set(r, 0, (r + 1).toString()); s.set(r, 1, "=A${r + 1}*2")
                s.set(r, 2, "=SUM(A\$1:A${r + 1})"); s.set(r, 3, if (r == 0) "=B1" else "=D$r+B${r + 1}")
            }
            val visible = (0 until 40).flatMap { r -> (0 until 4).map { c -> r + rows / 2 to c } }   // one screen of cells mid-sheet
            fun time(label: String, n: Int, f: (Int) -> Unit) {
                repeat(3) { f(it) }
                val t0 = System.nanoTime(); repeat(n) { f(it) }
                println("$rows rows, $label: ${"%.2f".format((System.nanoTime() - t0) / 1e6 / n)} ms")
            }
            time("Rust: edit one cell, then show one screen", 10) { i -> s.set(rows / 3, 0, (i + 7).toString()); visible.forEach { (r, c) -> s.shown(r, c) } }
            time("Rust: show one screen again (memo)", 50) { visible.forEach { (r, c) -> s.shown(r, c) } }
            val cells = HashMap<Long, String>()
            for (r in 0 until rows) for (c in 0 until 4) cells[cellKey(r, c)] = s.raw(r, c)
            time("old Kotlin engine: edit one cell, then show one screen", 10) { i ->
                cells[cellKey(rows / 3, 0)] = (i + 7).toString()
                val o = `in`.visheshraghuvanshi.voffice.office.oracle.Sheet("B", cells); `in`.visheshraghuvanshi.voffice.office.oracle.OracleBook(listOf(o)); visible.forEach { (r, c) -> o.value(r, c) }
            }
            val rt = Runtime.getRuntime(); System.gc()
            println("$rows rows, JVM heap in use: ${(rt.totalMemory() - rt.freeMemory()) / 1_000_000} MB")
        }
    }
}
