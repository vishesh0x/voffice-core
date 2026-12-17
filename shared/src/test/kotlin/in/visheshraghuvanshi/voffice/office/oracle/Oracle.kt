package `in`.visheshraghuvanshi.voffice.office.oracle

import `in`.visheshraghuvanshi.voffice.office.fmt
import `in`.visheshraghuvanshi.voffice.office.refName

/** Compares the app's sheets (calculated by the Rust engine) with the old Kotlin engine, cell by cell. */
object Oracle {
    /**
     * "Sheet!B3 =formula: rust=… kotlin=…" for every cell whose shown value differs; empty when both engines agree. One difference is
     * on purpose: an error typed in a formula ("=#REF!+1", what a deleted reference leaves) is that error in Rust, as in other
     * spreadsheets, and a syntax error (#ERR!) in the old engine, so such formulas are not compared.
     */
    fun diff(sheets: List<`in`.visheshraghuvanshi.voffice.office.Sheet>): List<String> {
        val old = OracleBook(sheets.map { Sheet(it.name, it.cells.toMap()) })
        return sheets.zip(old.sheets).flatMap { (s, o) ->
            s.cells.keys.sorted().mapNotNull { k ->
                val r = (k shr 20).toInt(); val c = (k and 0xFFFFF).toInt()
                if (s.raw(r, c).startsWith("=") && ERROR_LITERAL.containsMatchIn(s.raw(r, c).replace(Regex("\"[^\"]*\""), ""))) return@mapNotNull null
                val a = fmt(s.value(r, c)); val b = fmt(o.value(r, c))
                if (a == b) null else "${s.name}!${refName(r, c)} ${s.raw(r, c)}: rust=$a kotlin=$b"
            }
        }
    }

    private val ERROR_LITERAL = Regex("#(REF!|DIV/0!|VALUE!|NAME\\?|N/A|NUM!|NULL!)", RegexOption.IGNORE_CASE)

    fun diff(s: `in`.visheshraghuvanshi.voffice.office.Sheet) = diff(listOf(s))
}
