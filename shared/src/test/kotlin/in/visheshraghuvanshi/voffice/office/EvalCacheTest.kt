package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Test

/** Kotlin side of rust/core/tests/engine.rs cached_values_follow_edits / long_running_total_is_not_circular. */
class EvalCacheTest {
    @Test fun cachedValuesFollowEdits() {
        val s = Sheet("t")
        s.set(0, 0, "2"); s.set(0, 1, "=A1*10"); s.set(1, 1, "=B1+1")
        assertEquals("21", s.display(1, 1))
        s.set(0, 0, "5"); assertEquals("51", s.display(1, 1))
        s.insertRow(0); assertEquals("=B2+1", s.raw(2, 1)); assertEquals("51", s.display(2, 1))   // references move with their cells
        s.set(0, 1, "=B1"); assertEquals("#CIRC!", s.display(0, 1))
        val snap = s.snapshot(); s.set(5, 5, "=1/0"); s.restore(snap); assertEquals("", s.display(5, 5))
    }

    @Test(timeout = 10_000) fun longRunningTotalIsNotCircular() {
        val s = Sheet("t")
        for (r in 0 until 5000) { s.set(r, 0, "1"); s.set(r, 1, if (r == 0) "=A1" else "=B$r+A${r + 1}") }
        assertEquals("5000", s.display(4999, 1))
    }

    @Test fun bothEnginesAgreeOnLongChains() {
        val s = Sheet("t")
        for (r in 0 until 300) { s.set(r, 0, "$r"); s.set(r, 1, if (r == 0) "=A1" else "=B$r+A${r + 1}"); s.set(r, 2, "=SUM(A\$1:A${r + 1})") }
        assertEquals(emptyList<String>(), `in`.visheshraghuvanshi.voffice.office.oracle.Oracle.diff(s))
    }
}
