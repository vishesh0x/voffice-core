package `in`.visheshraghuvanshi.voffice.office.oracle

import `in`.visheshraghuvanshi.voffice.office.SheetErr
import `in`.visheshraghuvanshi.voffice.office.cellKey
import `in`.visheshraghuvanshi.voffice.office.colIndex
import `in`.visheshraghuvanshi.voffice.office.colName
import `in`.visheshraghuvanshi.voffice.office.dateText
import `in`.visheshraghuvanshi.voffice.office.fmt
import `in`.visheshraghuvanshi.voffice.office.parseRef
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sqrt

// The Kotlin formula engine as it was before the sheet editor moved to the Rust engine (rust/core/src/book.rs), kept here only as a
// reference: OracleParityTest checks that the Rust engine gives the same results on the corpus and the shared cases.

/** A read-only sheet for the old engine: raw cells, a memo and the workbook for references to other sheets. */
class Sheet(val name: String, private val cells: Map<Long, String>) {
    var book: OracleBook? = null
    fun raw(r: Int, c: Int) = cells[cellKey(r, c)] ?: ""
    private val memo = HashMap<Long, Any>()
    private val evaluating = HashSet<Long>()
    private var warm = false
    fun value(r: Int, c: Int): Any {
        val t = raw(r, c)
        if (!t.startsWith("=")) return literal(t)
        val depth = DEPTH.get()
        if (!warm && depth == 0) { warm = true; cells.entries.filter { it.value.startsWith("=") }.map { it.key }.sortedWith(compareBy({ it shr 20 }, { it and 0xFFFFF })).forEach { value((it shr 20).toInt(), (it and 0xFFFFF).toInt()) } }
        val k = cellKey(r, c)
        memo[k]?.let { return it }
        if (k in evaluating || depth >= 256) return SheetErr("#CIRC!")
        evaluating += k; DEPTH.set(depth + 1)
        val v = try { Parser(t.substring(1), this).run().let { if (it is Double && !it.isFinite()) SheetErr("#NUM!") else it } } catch (e: SheetErrEx) { SheetErr(e.code) } catch (e: Exception) { SheetErr("#ERR!") } catch (e: StackOverflowError) { SheetErr("#ERR!") }
            finally { DEPTH.set(depth); evaluating -= k }
        memo[k] = v
        return v
    }
    private fun literal(t: String): Any = t.toDoubleOrNull() ?: when (t.lowercase()) { "true" -> true; "false" -> false; else -> t }
    companion object { private val DEPTH: ThreadLocal<Int> = ThreadLocal.withInitial { 0 } }
}

class OracleBook(val sheets: List<Sheet>) {
    init { sheets.forEach { it.book = this } }
    fun sheet(name: String): Sheet? = sheets.firstOrNull { it.name.equals(name, ignoreCase = true) }
}

class SheetErrEx(val code: String) : Exception(code)

private class Parser(val s: String, val sheet: Sheet) {
    var i = 0
    fun run(): Any { val v = cmp(); ws(); if (i < s.length) throw SheetErrEx("#ERR!"); if (v is Grid) throw SheetErrEx("#VALUE!"); return if (v === Blank) 0.0 else v }
    fun ws() { while (i < s.length && s[i] == ' ') i++ }
    fun peek(vararg ops: String): String? { ws(); return ops.firstOrNull { s.startsWith(it, i) } }
    fun num(v: Any?): Double = when (v) {
        is Double -> v; is Boolean -> if (v) 1.0 else 0.0
        // Text that is a number counts as that number; other text, "" included, is #VALUE! as in Excel (="" + 1).
        is String -> v.toDoubleOrNull() ?: throw SheetErrEx("#VALUE!")
        is SheetErr -> throw SheetErrEx(v.code); null, Blank -> 0.0; else -> throw SheetErrEx("#VALUE!")
    }
    fun str(v: Any?): String = if (v is SheetErr) throw SheetErrEx(v.code) else if (v is Grid) throw SheetErrEx("#VALUE!") else if (v == null) "" else fmt(v)
    fun cmp(): Any {
        var l = cat()
        while (true) {
            val op = peek("<>", "<=", ">=", "=", "<", ">") ?: return l
            i += op.length; val r = cat()
            // An empty cell is 0 next to a number, FALSE next to TRUE / FALSE and "" next to text (A1="" is TRUE for an empty A1).
            fun side(v: Any, o: Any): Any = if (v !== Blank) v else when (o) { is Double -> 0.0; is Boolean -> false; else -> "" }
            val a = side(l, r); val b = side(r, l)
            // Different types never match: numbers sort before text and text before TRUE / FALSE, as in Excel ("1.1"=1.1 is FALSE).
            val ra = rank(a); val rb = rank(b)
            val c = if (ra != rb) ra.compareTo(rb) else if (a is Double && b is Double) a.compareTo(b) else if (a is Boolean && b is Boolean) a.compareTo(b) else str(a).compareTo(str(b), true)
            l = when (op) { "=" -> c == 0; "<>" -> c != 0; "<" -> c < 0; ">" -> c > 0; "<=" -> c <= 0; else -> c >= 0 }
        }
    }
    private fun rank(v: Any): Int = when (v) { is Double -> 0; is Boolean -> 2; is SheetErr -> throw SheetErrEx(v.code); is Grid -> throw SheetErrEx("#VALUE!"); else -> 1 }
    fun cat(): Any { var l = add(); while (peek("&") != null) { i++; l = str(l) + str(add()) }; return l }
    fun add(): Any { var l = mul(); while (true) { val op = peek("+", "-") ?: return l; i++; val r = mul(); l = if (op == "+") num(l) + num(r) else num(l) - num(r) } }
    fun mul(): Any { var l = pow(); while (true) { val op = peek("*", "/") ?: return l; i++; val r = pow()
        // The left side is read first, so ="a"/0 is #VALUE! as in Excel.
        l = if (op == "*") num(l) * num(r) else { val n = num(l); val d = num(r); if (d == 0.0) throw SheetErrEx("#DIV/0!"); n / d } } }
    fun pow(): Any { var l = unary(); while (peek("^") != null) { i++; l = power(num(l), num(unary())) }; return l }
    /** Brackets, signs and function calls nested deeper than spreadsheets allow (Excel: 64) are an error, not a stack overflow. */
    private var nest = 0
    fun unary(): Any {
        if (++nest > 128) throw SheetErrEx("#ERR!")
        try { ws(); if (peek("-") != null) { i++; return -num(unary()) }; if (peek("+") != null) { i++; return unary() }; return prim() } finally { nest-- }
    }
    fun prim(): Any {
        ws()
        if (i >= s.length) throw SheetErrEx("#ERR!")
        val ch = s[i]
        if (ch == '(') { i++; val v = cmp(); ws(); if (peek(")") == null) throw SheetErrEx("#ERR!"); i++; return v }
        if (ch == '"') { val j = s.indexOf('"', i + 1); if (j < 0) throw SheetErrEx("#ERR!"); val t = s.substring(i + 1, j); i = j + 1; return t }
        if (ch.isDigit() || ch == '.') { val st = i; while (i < s.length && (s[i].isDigit() || s[i] == '.')) i++
            if (i < s.length && (s[i] == 'e' || s[i] == 'E') && i + 1 < s.length && (s[i + 1].isDigit() || s[i + 1] == '-')) { i += 2; while (i < s.length && s[i].isDigit()) i++ }
            return s.substring(st, i).toDouble() }
        if (ch == '\'') {   // 'Sheet name'!A1
            val sb = StringBuilder(); i++
            while (true) {
                if (i >= s.length) throw SheetErrEx("#ERR!")
                if (s[i] == '\'') { if (i + 1 < s.length && s[i + 1] == '\'') { sb.append('\''); i += 2; continue }; i++; break }
                sb.append(s[i]); i++
            }
            if (i >= s.length || s[i] != '!') throw SheetErrEx("#ERR!")
            i++; return sheetRef(sb.toString())
        }
        if (ch.isLetter() || ch == '$') {
            val st = i; while (i < s.length && (s[i].isLetterOrDigit() || s[i] == '$' || s[i] == '_' || s[i] == '.')) i++
            val word = s.substring(st, i)
            if (i < s.length && s[i] == '!') { i++; return sheetRef(word) }
            if (peek("(") != null) { i++; return call(word.uppercase()) }
            if (peek(":") != null) { i++; val st2 = i; while (i < s.length && (s[i].isLetterOrDigit() || s[i] == '$')) i++
                return range(word, s.substring(st2, i)) }
            if (word.uppercase() == "TRUE") return true
            if (word.uppercase() == "FALSE") return false
            val (r, c) = parseRef(word) ?: throw SheetErrEx("#NAME?")
            return if (sheet.raw(r, c).isEmpty()) Blank else sheet.value(r, c)
        }
        throw SheetErrEx("#ERR!")
    }
    /** A reference after "Sheet!": a cell or a range on that sheet of the workbook (#REF! when there is no such sheet). */
    private fun sheetRef(name: String): Any {
        val st = i; while (i < s.length && (s[i].isLetterOrDigit() || s[i] == '$')) i++
        val a = s.substring(st, i)
        val target = sheet.book?.sheet(name) ?: throw SheetErrEx("#REF!")
        if (peek(":") != null) { i++; val st2 = i; while (i < s.length && (s[i].isLetterOrDigit() || s[i] == '$')) i++; return range(a, s.substring(st2, i), target) }
        val (r, c) = parseRef(a) ?: throw SheetErrEx("#REF!")
        return if (target.raw(r, c).isEmpty()) Blank else target.value(r, c)
    }

    fun range(a: String, b: String, on: Sheet = sheet): Grid {
        val (r1, c1) = parseRef(a) ?: throw SheetErrEx("#REF!"); val (r2, c2) = parseRef(b) ?: throw SheetErrEx("#REF!")
        val rows = maxOf(r1, r2) - minOf(r1, r2) + 1; val cols = maxOf(c1, c2) - minOf(c1, c2) + 1
        if (rows.toLong() * cols > MAX_RANGE) throw SheetErrEx("#REF!")
        val out = ArrayList<Any?>(rows * cols)
        for (r in minOf(r1, r2)..maxOf(r1, r2)) for (c in minOf(c1, c2)..maxOf(c1, c2)) out += if (on.raw(r, c).isEmpty()) null else on.value(r, c)
        return Grid(rows, cols, out)
    }

    /** After an error inside an argument, moves to the end of that argument (the next top-level "," / ";" / ")") from its [start]. */
    private fun skipArg(start: Int) {
        i = start; var depth = 0
        while (i < s.length) {
            val ch = s[i]
            if (ch == '"') { val j = s.indexOf('"', i + 1); i = if (j < 0) s.length else j + 1; continue }
            if (ch == '(') depth++
            else if (ch == ')') { if (depth == 0) return; depth-- }
            else if ((ch == ',' || ch == ';') && depth == 0) return
            i++
        }
    }

    fun call(name: String): Any {
        val args = ArrayList<Any>()
        ws(); if (peek(")") != null) i++ else {
            while (true) {
                // An error in one argument is that argument's value (IF / IFERROR / ISERROR can use it); a syntax error stays fatal.
                val start = i
                args += try { cmp() } catch (e: SheetErrEx) { if (e.code == "#ERR!") throw e; skipArg(start); SheetErr(e.code) }
                ws(); val op = peek(",", ";", ")") ?: throw SheetErrEx("#ERR!"); i += 1; if (op == ")") break
            }
        }
        return Functions.call(name, args, this)
    }
}

/** The value of a reference to an empty cell: 0 in arithmetic, "" in text, and equal to both in comparisons (as in Excel). */
object Blank { override fun toString() = "" }

/** A range argument: its cells row by row, null for an empty cell. */
class Grid(val rows: Int, val cols: Int, val cells: List<Any?>) {
    fun at(r: Int, c: Int): Any? = cells[r * cols + c]
    val isLine get() = rows == 1 || cols == 1
}

private const val MAX_RANGE = 4_000_000L

/** x^y as spreadsheets give it: 0 to a negative power is #DIV/0!; no real result or too large a number is #NUM! (never NaN or Infinity). */
internal fun power(x: Double, y: Double): Double {
    if (x == 0.0 && y < 0.0) throw SheetErrEx("#DIV/0!")
    val r = x.pow(y)
    if (!r.isFinite()) throw SheetErrEx("#NUM!")
    return r
}

/**
 * The function library. The same functions, with the same rules, are in rust/core/src/funcs.rs; rust/testdata/engine_cases.tsv
 * runs on both engines.
 */
private object Functions {
    private fun err(code: String): Nothing = throw SheetErrEx(code)
    private fun truthy(v: Any?) = v == true || (v is Double && v != 0.0)
    private fun bool(p: Parser, v: Any): Boolean = when (v) { is Boolean -> v; is SheetErr -> err(v.code); else -> p.num(v) != 0.0 }
    private fun grid(v: Any): Grid = when (v) { is Grid -> v; is SheetErr -> err(v.code); Blank -> Grid(1, 1, listOf(null)); else -> Grid(1, 1, listOf(v)) }
    private fun cellOut(v: Any?): Any = v ?: 0.0
    private fun intArg(p: Parser, v: Any): Int { val d = p.num(v); if (d.isNaN() || d > Int.MAX_VALUE || d < Int.MIN_VALUE) err("#NUM!"); return kotlin.math.floor(d).toInt() }

    /** Rounds [v] up / down to an integer, treating values within 1e-9 of an integer as that integer (0.1 + 0.2 is 0.3 here). */
    private fun snap(v: Double): Double { val r = Math.rint(v); return if (kotlin.math.abs(v - r) < 1e-9 * maxOf(1.0, kotlin.math.abs(v))) r else v }
    private fun up(v: Double) = kotlin.math.ceil(snap(v)); private fun down(v: Double) = kotlin.math.floor(snap(v))

    /** Ordering inside one type (numbers, text without case, booleans); null when the two cannot be compared. */
    fun order(a: Any?, b: Any?): Int? = when {
        a is Double && b is Double -> a.compareTo(b)
        a is String && b is String -> a.lowercase().compareTo(b.lowercase())
        a is Boolean && b is Boolean -> a.compareTo(b)
        else -> null
    }

    /** Wildcard match without case: * any run, ? one character, ~ escapes the next one. */
    fun wild(pattern: String, text: String): Boolean {
        val p = pattern.lowercase(); val t = text.lowercase()
        // tokens: (char, kind) kind 0 literal, 1 '?', 2 '*'
        val toks = ArrayList<Pair<Char, Int>>(); var k = 0
        while (k < p.length) { val ch = p[k]; when { ch == '~' && k + 1 < p.length -> { toks += p[k + 1] to 0; k += 2; continue }; ch == '*' -> toks += ch to 2; ch == '?' -> toks += ch to 1; else -> toks += ch to 0 }; k++ }
        var ti = 0; var pi = 0; var star = -1; var mark = 0
        while (ti < t.length) {
            if (pi < toks.size && (toks[pi].second == 1 || (toks[pi].second == 0 && toks[pi].first == t[ti]))) { ti++; pi++ }
            else if (pi < toks.size && toks[pi].second == 2) { star = pi++; mark = ti }
            else if (star >= 0) { pi = star + 1; ti = ++mark }
            else return false
        }
        while (pi < toks.size && toks[pi].second == 2) pi++
        return pi == toks.size
    }

    private class Crit(val op: String, val num: Double?, val text: String, val bool: Boolean?)
    private fun crit(p: Parser, v: Any): Crit = when (v) {
        is Double -> Crit("=", v, fmt(v), null)
        is Boolean -> Crit("=", null, fmt(v), v)
        is SheetErr -> err(v.code)
        is Grid -> err("#VALUE!")
        else -> { val s = p.str(v); val op = listOf("<>", ">=", "<=", "=", ">", "<").firstOrNull { s.startsWith(it) } ?: ""
            val rest = s.substring(op.length)
            val n = if (rest.isNotBlank()) rest.trim().toDoubleOrNull() else null
            val b = when (rest.uppercase()) { "TRUE" -> true; "FALSE" -> false; else -> null }
            Crit(op.ifEmpty { "=" }, n, rest, b) }
    }
    private fun test(op: String, c: Int) = when (op) { "=" -> c == 0; "<>" -> c != 0; "<" -> c < 0; ">" -> c > 0; "<=" -> c <= 0; else -> c >= 0 }
    private fun matches(c: Crit, cell: Any?): Boolean {
        if (cell is SheetErr) return false
        if (c.num != null) { val x = cell as? Double ?: return c.op == "<>"; return test(c.op, x.compareTo(c.num)) }
        if (c.bool != null) { val x = cell as? Boolean ?: return c.op == "<>"; return test(c.op, x.compareTo(c.bool)) }
        val blank = cell == null || cell == ""
        if (c.text.isEmpty()) return when (c.op) { "=" -> blank; "<>" -> !blank; else -> false }
        if (cell !is String) return c.op == "<>"
        return when (c.op) { "=" -> wild(c.text, cell); "<>" -> !wild(c.text, cell); else -> test(c.op, cell.lowercase().compareTo(c.text.lowercase())) }
    }

    /** Cells of [g] that meet every (range, criterion) pair, as positions; the ranges must have [g]'s shape. */
    private fun selected(p: Parser, shape: Grid, pairs: List<Pair<Any, Any>>): List<Int> {
        val tests = pairs.map { (r, c) -> val g = grid(r); if (g.rows != shape.rows || g.cols != shape.cols) err("#VALUE!"); g to crit(p, c) }
        return shape.cells.indices.filter { k -> tests.all { (g, c) -> matches(c, g.cells[k]) } }
    }

    private fun sample(n: List<Double>, pop: Boolean): Double {
        if (n.size < (if (pop) 1 else 2)) err("#DIV/0!")
        val m = n.average(); return n.sumOf { (it - m) * (it - m) } / (if (pop) n.size else n.size - 1)
    }

    /** Days from 1970-01-01 to a civil date (proleptic Gregorian), and back. */
    private fun daysFromCivil(y0: Long, m: Int, d: Int): Long {
        val y = if (m <= 2) y0 - 1 else y0
        val era = Math.floorDiv(y, 400L); val yoe = y - era * 400
        val doy = (153 * (if (m > 2) m - 3 else m + 9) + 2) / 5 + d - 1
        val doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
        return era * 146097 + doe - 719468
    }
    private fun civil(z0: Long): IntArray {
        val z = z0 + 719468; val era = Math.floorDiv(z, 146097L); val doe = z - era * 146097
        val yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365
        val doy = doe - (365 * yoe + yoe / 4 - yoe / 100); val mp = (5 * doy + 2) / 153
        val d = (doy - (153 * mp + 2) / 5 + 1).toInt(); val m = (if (mp < 10) mp + 3 else mp - 9).toInt()
        return intArrayOf((yoe + era * 400 + (if (m <= 2) 1 else 0)).toInt(), m, d)
    }
    private val EPOCH = daysFromCivil(1899, 12, 30)   // spreadsheet day 0 (so 1900-03-01 is 61, as in Excel and LibreOffice)
    private fun serialDate(p: Parser, v: Any): IntArray { val d = p.num(v); if (d < 0 || d > 2_958_465) err("#NUM!"); return civil(kotlin.math.floor(d).toLong() + EPOCH) }

    private val MONTHS = listOf("january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december")
    private fun monthDays(y: Long, m: Int): Int = (daysFromCivil(if (m == 12) y + 1 else y, if (m == 12) 1 else m + 1, 1) - daysFromCivil(y, m, 1)).toInt()

    /**
     * DATEVALUE: a date written as text to a day number. Reads "2026-03-14", "3/14/2026" (month first, as Excel in English),
     * "14 March 2026", "March 14, 2026" and run-together forms such as "2026MARCH14" (month names from three letters on, any case);
     * without a year the current year is used. Two-digit years 00-29 are 2000-2029, 30-99 are 1930-1999. Same rules in funcs.rs.
     */
    fun dateValue(text: String, thisYear: Long): Long? {
        val tokens = Regex("[0-9]+|[A-Za-z]+").findAll(text).map { it.value }.toList()
        var month = 0; val nums = mutableListOf<String>()
        for (t in tokens) {
            if (t[0].isDigit()) { nums += t; continue }
            val i = MONTHS.indexOfFirst { t.length >= 3 && it.startsWith(t.lowercase()) }
            if (i < 0 || month != 0) return null
            month = i + 1
        }
        fun year(t: String): Long = t.toLong().let { if (t.length <= 2) (if (it < 30) 2000 + it else 1900 + it) else it }
        val y: Long; val m: Int; val d: Int
        if (month != 0) {
            val yi = nums.indexOfFirst { it.length >= 3 || it.toLong() > 31 }
            val rest = nums.filterIndexed { i, _ -> i != yi }
            when {
                yi >= 0 && rest.size == 1 -> { y = year(nums[yi]); d = rest[0].toInt() }
                yi < 0 && nums.size == 1 -> { y = thisYear; d = nums[0].toInt() }
                yi < 0 && nums.size == 2 -> { y = year(nums[1]); d = nums[0].toInt() }
                else -> return null
            }
            m = month
        } else when {
            nums.size == 3 && nums[0].length >= 3 -> { y = year(nums[0]); m = nums[1].toInt(); d = nums[2].toInt() }
            nums.size == 3 -> { m = nums[0].toInt(); d = nums[1].toInt(); y = year(nums[2]) }
            nums.size == 2 && nums.all { it.length <= 2 } -> { m = nums[0].toInt(); d = nums[1].toInt(); y = thisYear }
            else -> return null
        }
        if (y !in 1900..9999 || m !in 1..12 || d < 1 || d > monthDays(y, m)) return null
        return daysFromCivil(y, m, d) - EPOCH
    }

    private fun u16(s: String) = s   // Kotlin strings are UTF-16: LEN / MID / FIND count UTF-16 units (the Rust engine does the same)

    fun call(name: String, args: List<Any>, p: Parser): Any {
        fun a(k: Int): Any = args.getOrElse(k) { err("#ERR!") }
        fun opt(k: Int): Any? = args.getOrNull(k)
        fun flat(): List<Any> = args.flatMap { if (it is Grid) it.cells.filterNotNull() else if (it === Blank) emptyList() else listOf(it) }
        fun nums(): List<Double> = flat().mapNotNull { when (it) { is Double -> it; is SheetErr -> err(it.code); else -> null } }
        fun need(n: Int) { if (args.size < n) err("#ERR!") }
        return when (name) {
            "SUM" -> nums().sum(); "PRODUCT" -> nums().fold(1.0) { x, y -> x * y }
            "AVERAGE", "AVG" -> nums().let { if (it.isEmpty()) err("#DIV/0!") else it.average() }
            "MIN" -> nums().minOrNull() ?: 0.0; "MAX" -> nums().maxOrNull() ?: 0.0
            "COUNT" -> nums().size.toDouble(); "COUNTA" -> flat().size.toDouble()
            "COUNTBLANK" -> args.sumOf { g -> grid(g).cells.count { it == null || it == "" } }.toDouble()
            "MEDIAN" -> nums().sorted().let { n -> if (n.isEmpty()) err("#NUM!") else if (n.size % 2 == 1) n[n.size / 2] else (n[n.size / 2 - 1] + n[n.size / 2]) / 2 }
            "STDEV", "STDEV.S" -> kotlin.math.sqrt(sample(nums(), false)); "STDEVP", "STDEV.P" -> kotlin.math.sqrt(sample(nums(), true))
            "VAR", "VAR.S" -> sample(nums(), false); "VARP", "VAR.P" -> sample(nums(), true)
            "SUMPRODUCT" -> { need(1); val gs = args.map { grid(it) }; val g0 = gs[0]
                if (gs.any { it.rows != g0.rows || it.cols != g0.cols }) err("#VALUE!")
                g0.cells.indices.sumOf { k -> gs.fold(1.0) { acc, g -> acc * when (val v = g.cells[k]) { is Double -> v; is SheetErr -> err(v.code); else -> 0.0 } } } }
            "ABS" -> kotlin.math.abs(p.num(a(0))); "SQRT" -> p.num(a(0)).let { if (it < 0) err("#NUM!") else sqrt(it) }
            "ROUND" -> { val d = if (args.size > 1) p.num(args[1]).toInt() else 0; val m = 10.0.pow(d); (p.num(a(0)) * m).roundToInt() / m }
            "ROUNDUP", "ROUNDDOWN" -> { val x = p.num(a(0)); val d = if (args.size > 1) intArg(p, args[1]) else 0; val m = 10.0.pow(d)
                val v = kotlin.math.abs(x) * m; val r = if (name == "ROUNDUP") up(v) else down(v); kotlin.math.sign(x) * r / m }
            "TRUNC" -> { val x = p.num(a(0)); val d = if (args.size > 1) intArg(p, args[1]) else 0; val m = 10.0.pow(d); kotlin.math.sign(x) * down(kotlin.math.abs(x) * m) / m }
            "INT" -> down(p.num(a(0)))
            "CEILING", "FLOOR" -> { val x = p.num(a(0)); val sig = if (args.size > 1) p.num(args[1]) else 1.0
                if (sig == 0.0) 0.0 else { if (x > 0 && sig < 0) err("#NUM!"); val q = x / sig; (if (name == "CEILING") up(q) else down(q)) * sig } }
            "SIGN" -> kotlin.math.sign(p.num(a(0)))
            "EXP" -> kotlin.math.exp(p.num(a(0)))
            "LN" -> p.num(a(0)).let { if (it <= 0) err("#NUM!") else kotlin.math.ln(it) }
            "LOG10" -> p.num(a(0)).let { if (it <= 0) err("#NUM!") else kotlin.math.log10(it) }
            "LOG" -> { val x = p.num(a(0)); val b = if (args.size > 1) p.num(args[1]) else 10.0; if (x <= 0 || b <= 0 || b == 1.0) err("#NUM!"); kotlin.math.ln(x) / kotlin.math.ln(b) }
            "PI" -> Math.PI
            "POWER" -> power(p.num(a(0)), p.num(a(1))); "MOD" -> { val d = p.num(a(1)); if (d == 0.0) err("#DIV/0!"); val x = p.num(a(0)); x - d * kotlin.math.floor(x / d) }
            "IF" -> { val t = bool(p, a(0)); if (t) a(1) else args.getOrElse(2) { false } }
            "IFERROR" -> { val v = a(0); if (v is SheetErr) a(1) else v }
            "IFNA" -> { val v = a(0); if (v is SheetErr && v.code == "#N/A") a(1) else v }
            "CHOOSE" -> { val k = intArg(p, a(0)); if (k < 1 || k >= args.size) err("#VALUE!"); args[k] }
            "AND" -> flat().also { l -> l.firstOrNull { it is SheetErr }?.let { err((it as SheetErr).code) } }.all { truthy(it) }
            "OR" -> flat().also { l -> l.firstOrNull { it is SheetErr }?.let { err((it as SheetErr).code) } }.any { truthy(it) }
            "NOT" -> !bool(p, a(0))
            "ISBLANK" -> a(0) === Blank
            "ISNUMBER" -> a(0) is Double; "ISTEXT" -> a(0) is String; "ISLOGICAL" -> a(0) is Boolean
            "ISERROR" -> a(0) is SheetErr; "ISNA" -> (a(0) as? SheetErr)?.code == "#N/A"
            "LEN" -> p.str(a(0)).length.toDouble(); "UPPER" -> p.str(a(0)).uppercase(); "LOWER" -> p.str(a(0)).lowercase()
            "PROPER" -> { val t = p.str(a(0)); val sb = StringBuilder(); var prev = false
                for (ch in t) { sb.append(if (prev) ch.lowercaseChar() else ch.uppercaseChar()); prev = ch.isLetter() }; sb.toString() }
            "TRIM" -> p.str(a(0)).split(' ').filter { it.isNotEmpty() }.joinToString(" ")
            "CONCAT", "CONCATENATE" -> flat().joinToString("") { p.str(it) }
            "TEXTJOIN" -> { need(3); val d = p.str(a(0)); val skip = bool(p, a(1))
                args.drop(2).flatMap { v -> if (v is Grid) v.cells.map { it ?: "" } else listOf(if (v === Blank) "" else v) }.map { p.str(it) }.filter { !skip || it.isNotEmpty() }.joinToString(d) }
            "LEFT", "RIGHT" -> { val t = u16(p.str(a(0))); val n = if (args.size > 1) intArg(p, args[1]) else 1; if (n < 0) err("#VALUE!")
                if (name == "LEFT") t.take(n) else t.takeLast(n) }
            "MID" -> { val t = u16(p.str(a(0))); val st = intArg(p, a(1)); val n = intArg(p, a(2)); if (st < 1 || n < 0) err("#VALUE!")
                if (st > t.length) "" else t.substring(st - 1, minOf(t.length, st - 1 + n)) }
            "FIND", "SEARCH" -> { val needle = p.str(a(0)); val hay = p.str(a(1)); val st = if (args.size > 2) intArg(p, args[2]) else 1
                if (st < 1 || st > hay.length + 1) err("#VALUE!")
                val at = if (name == "FIND") hay.indexOf(needle, st - 1) else hay.lowercase().indexOf(needle.lowercase(), st - 1)
                if (at < 0) err("#VALUE!") else (at + 1).toDouble() }
            "SUBSTITUTE" -> { val t = p.str(a(0)); val old = p.str(a(1)); val new = p.str(a(2))
                if (old.isEmpty()) t else if (args.size > 3) { val n = intArg(p, args[3]); if (n < 1) err("#VALUE!")
                    var at = -1; var k = 0; var from = 0
                    while (true) { val f = t.indexOf(old, from); if (f < 0) break; k++; if (k == n) { at = f; break }; from = f + old.length }
                    if (at < 0) t else t.substring(0, at) + new + t.substring(at + old.length) } else t.replace(old, new) }
            "REPT" -> { val t = p.str(a(0)); val n = intArg(p, a(1)); if (n < 0 || t.length.toLong() * n > 32767) err("#VALUE!"); t.repeat(n) }
            "EXACT" -> p.str(a(0)) == p.str(a(1))
            "VALUE" -> when (val v = a(0)) { is Double -> v; else -> p.str(v).trim().let { t -> if (t.isEmpty()) 0.0 else t.toDoubleOrNull() ?: err("#VALUE!") } }   // "" is 0, as in Google Sheets
            "ROWS" -> grid(a(0)).rows.toDouble(); "COLUMNS" -> grid(a(0)).cols.toDouble()
            "SUMIF", "AVERAGEIF" -> { val r = grid(a(0)); val pick = selected(p, r, listOf(r to a(1))); val vals = grid(opt(2) ?: r)
                if (vals.rows < r.rows && vals.cols < r.cols && vals.cells.size < r.cells.size) err("#VALUE!")
                val ns = pick.mapNotNull { k -> val rr = k / r.cols; val cc = k % r.cols; if (rr < vals.rows && cc < vals.cols) vals.at(rr, cc) as? Double else null }
                if (name == "SUMIF") ns.sum() else if (ns.isEmpty()) err("#DIV/0!") else ns.average() }
            "COUNTIF" -> { val r = grid(a(0)); selected(p, r, listOf(r to a(1))).size.toDouble() }
            "SUMIFS", "AVERAGEIFS" -> { need(3); if (args.size % 2 == 0) err("#ERR!"); val vals = grid(a(0))
                val ns = selected(p, vals, (1 until args.size step 2).map { args[it] to args[it + 1] }).mapNotNull { vals.cells[it] as? Double }
                if (name == "SUMIFS") ns.sum() else if (ns.isEmpty()) err("#DIV/0!") else ns.average() }
            "COUNTIFS" -> { need(2); if (args.size % 2 == 1) err("#ERR!"); val shape = grid(a(0))
                selected(p, shape, (0 until args.size step 2).map { args[it] to args[it + 1] }).size.toDouble() }
            "VLOOKUP", "HLOOKUP" -> { val v = a(0); if (v is SheetErr) err(v.code); val g = grid(a(1)); val k = intArg(p, a(2))
                val approx = if (args.size > 3) bool(p, args[3]) else true
                val n = if (name == "VLOOKUP") g.rows else g.cols; val width = if (name == "VLOOKUP") g.cols else g.rows
                if (k < 1) err("#VALUE!"); if (k > width) err("#REF!")
                fun key(i: Int) = if (name == "VLOOKUP") g.at(i, 0) else g.at(0, i)
                fun out(i: Int) = cellOut(if (name == "VLOOKUP") g.at(i, k - 1) else g.at(k - 1, i))
                if (!approx) { for (i in 0 until n) if (order(key(i), v) == 0 || (v is String && key(i) is String && wild(v, key(i) as String))) return out(i); err("#N/A") }
                var hit = -1; for (i in 0 until n) { val o = order(key(i), v) ?: continue; if (o <= 0) hit = i else break }
                if (hit < 0) err("#N/A") else out(hit) }
            "MATCH" -> { val v = a(0); if (v is SheetErr) err(v.code); val g = grid(a(1)); if (!g.isLine) err("#N/A")
                val type = if (args.size > 2) intArg(p, args[2]).coerceIn(-1, 1) else 1
                when (type) {
                    0 -> { for (i in g.cells.indices) { val c = g.cells[i]; if (order(c, v) == 0 || (v is String && c is String && wild(v, c))) return (i + 1).toDouble() }; err("#N/A") }
                    1 -> { var hit = -1; for (i in g.cells.indices) { val o = order(g.cells[i], v) ?: continue; if (o <= 0) hit = i else break }; if (hit < 0) err("#N/A") else (hit + 1).toDouble() }
                    else -> { var hit = -1; for (i in g.cells.indices) { val o = order(g.cells[i], v) ?: continue; if (o >= 0) hit = i else break }; if (hit < 0) err("#N/A") else (hit + 1).toDouble() }
                } }
            "INDEX" -> { val g = grid(a(0)); val r: Int; val c: Int
                if (args.size < 3) { val k = intArg(p, a(1)); if (g.rows == 1) { r = 1; c = k } else { r = k; c = 1 } } else { r = intArg(p, a(1)); c = intArg(p, a(2)) }
                if (r < 1 || c < 1) err("#VALUE!"); if (r > g.rows || c > g.cols) err("#REF!"); cellOut(g.at(r - 1, c - 1)) }
            "XLOOKUP" -> { val v = a(0); if (v is SheetErr) err(v.code); val look = grid(a(1)); val ret = grid(a(2))
                if (!look.isLine || !ret.isLine || ret.cells.size != look.cells.size) err("#VALUE!")
                for (i in look.cells.indices) { val c = look.cells[i]; if (order(c, v) == 0 || (v is String && c is String && wild(v, c))) return cellOut(ret.cells[i]) }
                if (args.size > 3) args[3] else err("#N/A") }
            "DATE" -> { var y = intArg(p, a(0)).toLong(); var m = intArg(p, a(1)); val d = intArg(p, a(2))
                if (y in 0..1899) y += 1900; y += Math.floorDiv(m - 1, 12).toLong(); m = Math.floorMod(m - 1, 12) + 1
                val serial = daysFromCivil(y, m, 1) + d - 1 - EPOCH; if (serial < 0) err("#NUM!"); serial.toDouble() }
            "YEAR" -> serialDate(p, a(0))[0].toDouble(); "MONTH" -> serialDate(p, a(0))[1].toDouble(); "DAY" -> serialDate(p, a(0))[2].toDouble()
            "WEEKDAY" -> { val d = kotlin.math.floor(p.num(a(0))).toLong(); (Math.floorMod(d + EPOCH + 4, 7L) + 1).toDouble() }   // 1 = Sunday
            "TODAY" -> (java.time.LocalDate.now().toEpochDay() - EPOCH).toDouble()
            "DATEVALUE" -> (dateValue(p.str(a(0)), java.time.LocalDate.now().year.toLong()) ?: err("#VALUE!")).toDouble()
            "EOMONTH" -> { val (y, m, _) = serialDate(p, a(0)).let { Triple(it[0].toLong(), it[1], it[2]) }; val k = intArg(p, a(1))
                val total = y * 12 + (m - 1) + k; val ny = Math.floorDiv(total, 12L); val nm = Math.floorMod(total, 12L).toInt() + 1
                val serial = daysFromCivil(ny, nm, monthDays(ny, nm)) - EPOCH; if (serial < 0) err("#NUM!"); serial.toDouble() }
            "NOW" -> { val t = java.time.LocalDateTime.now(); (t.toLocalDate().toEpochDay() - EPOCH) + t.toLocalTime().toSecondOfDay() / 86400.0 }
            else -> err("#NAME?")
        }
    }
}


