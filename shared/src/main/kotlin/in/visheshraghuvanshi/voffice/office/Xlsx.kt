package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue

fun colName(c: Int): String { var n = c + 1; val sb = StringBuilder(); while (n > 0) { val r = (n - 1) % 26; sb.insert(0, 'A' + r); n = (n - 1) / 26 }; return sb.toString() }
fun colIndex(s: String): Int { var n = 0; for (ch in s) n = n * 26 + (ch - 'A' + 1); return n - 1 }
fun cellKey(r: Int, c: Int): Long = (r.toLong() shl 20) or c.toLong()
fun refName(r: Int, c: Int) = colName(c) + (r + 1)
private val RefRe = Regex("^\\$?([A-Z]{1,3})\\$?(\\d{1,7})$")
fun parseRef(s: String): Pair<Int, Int>? = RefRe.matchEntire(s.uppercase())?.let { (it.groupValues[2].toInt() - 1) to colIndex(it.groupValues[1]) }

/** Parses "A1", "A1:C9" or "$A$1:$C$9" (any corner order) into [r1, c1, r2, c2], or null. */
fun parseRangeRef(s: String): List<Int>? {
    val p = s.trim().split(':')
    if (p.size !in 1..2) return null
    val a = parseRef(p[0].trim()) ?: return null
    val b = if (p.size == 2) parseRef(p[1].trim()) ?: return null else a
    if (a.first < 0 || b.first < 0) return null
    return listOf(minOf(a.first, b.first), minOf(a.second, b.second), maxOf(a.first, b.first), maxOf(a.second, b.second))
}

/** Where a Name Box entry points: a range on [sheet] (null = the current sheet). */
data class GoToTarget(val sheet: String?, val r1: Int, val c1: Int, val r2: Int, val c2: Int)

/**
 * Resolves a Name Box entry: a cell ("B12"), a range ("B12:D20"), either qualified with a sheet ("Data!B12",
 * "'My data'!$B$12:$D$20"), or a named range from [names] (name to a reference as above, as the Rust core stores them).
 * A name that is also a cell reference (e.g. "ABC1") is read as the reference, as in Excel. Null when nothing matches.
 */
fun resolveGoTo(input: String, names: Map<String, String> = emptyMap()): GoToTarget? {
    val t = input.trim().removePrefix("=")
    if (t.isEmpty()) return null
    parseRangeRef(t)?.let { return GoToTarget(null, it[0], it[1], it[2], it[3]) }
    // Sheet-qualified: the sheet part is bare or single-quoted ('' is a quote inside it), then '!'.
    val bang = t.indexOf('!')
    if (bang > 0) {
        val rawSheet = t.substring(0, bang).trim()
        val sheet = if (rawSheet.length >= 2 && rawSheet.first() == '\'' && rawSheet.last() == '\'')
            rawSheet.substring(1, rawSheet.length - 1).replace("''", "'") else rawSheet
        parseRangeRef(t.substring(bang + 1))?.let { return GoToTarget(sheet, it[0], it[1], it[2], it[3]) }
        return null
    }
    val named = names.entries.firstOrNull { it.key.equals(t, ignoreCase = true) }?.value ?: return null
    val inner = resolveGoTo(named, emptyMap()) ?: return null
    return inner
}

class SheetErr(val code: String) { override fun toString() = code }

/** One cell border side: [style] 0 none, 1 thin, 2 medium, 3 thick, 4 double, 5 dashed, 6 dotted, 7 hair; [color] ARGB (0 = automatic). */
data class BorderFmt(val style: Int = 0, val color: Int = 0)

/**
 * Cell appearance (same as sheet.rs CellFmt): number format [num] 0 General, 1 "0.00", 2 percent, 3 "#,##0", 4 "#,##0.00",
 * 5 date, 6 rupee, 7 dollar, 8 time, 9 date+time, 10 fraction, 11 scientific, 12 text, 13 "0.00%", 14 accounting dollars,
 * 15 red negatives, 16 custom (the format text is [numFmt]); [align] 0 auto, 1 left, 2 centre, 3 right; [valign] 0 auto,
 * 1 top, 2 centre, 3 bottom; [fill]/[color] ARGB (0 = none/automatic); [rotation] degrees -90..90, or 255 for vertical
 * text; [unlocked] cells stay editable on a protected sheet (Excel locks by default).
 */
data class CellFmt(val bold: Boolean = false, val italic: Boolean = false, val align: Int = 0, val num: Int = 0, val fill: Int = 0,
                   val underline: Boolean = false, /** text colour, ARGB; 0 = automatic */ val color: Int = 0,
                   val valign: Int = 0, val wrap: Boolean = false, val shrink: Boolean = false, val rotation: Int = 0,
                   val unlocked: Boolean = false,
                   val borderLeft: BorderFmt = BorderFmt(), val borderRight: BorderFmt = BorderFmt(),
                   val borderTop: BorderFmt = BorderFmt(), val borderBottom: BorderFmt = BorderFmt(),
                   /** Custom number-format text, used when [num] is 16. */ val numFmt: String = "") {
    val plain get() = this == CellFmt()
}

/** A chart over a cell range. [type]: 0 column, 1 line, 2 pie. With several columns the first one holds the category labels. */
/** An AutoFilter over columns [c1]..[c2] with its header on [row]; [cols] maps a filtered column to its allowed shown texts ("" = empty). */
/** One filter-by-colour column: rows show when the cell's fill (or font colour, when [font]) is [color] (ARGB). */
data class FilterColorCol(val col: Int, val color: Int, val font: Boolean = false)

data class AutoFilter(val row: Int, val c1: Int, val c2: Int, val cols: Map<Int, Set<String>> = emptyMap(),
                      val colorCols: List<FilterColorCol> = emptyList())

/** A sparkline drawn in cell ([r], [c]) over r1..r2 x c1..c2. [kind]: 0 line, 1 column, 2 win/loss; [color] ARGB (0 = theme blue). */
data class SparklineSpec(val r: Int, val c: Int, val kind: Int = 0, val r1: Int, val c1: Int, val r2: Int, val c2: Int,
                         val color: Int = 0, val markers: Boolean = false)

data class ChartSpec(val type: Int, val r1: Int, val c1: Int, val r2: Int, val c2: Int, val header: Boolean, val title: String = "") {
    val range get() = "${refName(r1, c1)}:${refName(r2, c2)}"
}

class ChartData(val categories: List<String>, val series: List<Pair<String, List<Double>>>)

class SheetSnap(val cells: Map<Long, String>, val fmts: Map<Long, CellFmt>, val merges: List<Merge> = emptyList(), val cond: List<CondRule> = emptyList(), val validations: List<Validation> = emptyList(),
                val comments: Map<Long, String> = emptyMap(), val hiddenRows: List<Int> = emptyList(), val hiddenCols: List<Int> = emptyList(),
                val rowHeights: Map<Int, Float> = emptyMap(), val rowOutline: Map<Int, Int> = emptyMap(), val colOutline: Map<Int, Int> = emptyMap(),
                val sparklines: List<SparklineSpec> = emptyList(), val filter: AutoFilter? = null) {
    /** Kept entries (cells and formats): each costs about 70 bytes in a step. */
    val size: Int get() = cells.size + fmts.size + comments.size + rowHeights.size + rowOutline.size + colOutline.size + sparklines.size

    companion object {
        /** Undo keeps at most 40 steps and at most this many entries in all (about 100 MB), so a large sheet keeps fewer steps. */
        const val UNDO_ENTRIES = 1_500_000
        /** Drops the oldest steps of [stack] beyond those limits, but always keeps the newest step. */
        fun <T> trim(stack: MutableList<Pair<T, SheetSnap>>) {
            var total = stack.sumOf { it.second.size.toLong() }
            while (stack.size > 1 && (stack.size > 40 || total > UNDO_ENTRIES)) total -= stack.removeAt(0).second.size
        }
    }
}

/**
 * A number with a built-in format [code] (see [CellFmt.num]). Codes 0..5 are done here (they run for every shown cell);
 * 6..15 go through the Rust core (numfmt.rs), which owns those formats. Code 16 needs the format text: see [Sheet.shown].
 */
fun fmtNum(v: Double, code: Int): String = when (code) {
    1 -> "%.2f".format(java.util.Locale.US, v)
    2 -> "%.0f%%".format(java.util.Locale.US, v * 100)
    3 -> "%,.0f".format(java.util.Locale.US, v)
    4 -> "%,.2f".format(java.util.Locale.US, v)
    5 -> dateText(v) ?: fmt(v)
    in 6..15 -> documents.core.fmtNumCode(v, code)
    else -> fmt(v)
}

/** A day number (day 0 = 1899-12-30, as in Excel and LibreOffice) as "YYYY-MM-DD"; null outside year 1900..9999. Same as numfmt.rs. */
fun dateText(v: Double): String? {
    if (v.isNaN() || v < 0 || v > 2_958_465) return null
    val d = java.time.LocalDate.of(1899, 12, 30).plusDays(kotlin.math.floor(v).toLong())
    return "%04d-%02d-%02d".format(java.util.Locale.US, d.year, d.monthValue, d.dayOfMonth)
}

/**
 * A conditional format: cells in r1..r2 × c1..c2 whose value meets the condition are drawn with [fill] / [color] (ARGB, 0 = unchanged)
 * and [bold]. Same rule as sheet.rs CondRule; the first matching rule of a sheet wins.
 */
data class CondRule(val r1: Int, val c1: Int, val r2: Int, val c2: Int, val op: Int, val v1: String = "", val v2: String = "",
                    val fill: Int = 0, val color: Int = 0, val bold: Boolean = false,
                    /** Rule kind (see [KIND_CELL]..[KIND_RANK]); [color2]/[color3] are the colour scale's mid/high colours. */
                    val kind: Int = 0, val color2: Int = 0, val color3: Int = 0) {
    fun covers(r: Int, c: Int) = r in r1..r2 && c in c1..c2
    companion object {
        /** Kinds: cell-value (op below); data bar (fill = bar colour, v1/v2 = min/max or blank); colour scale (fill = low,
         *  color2 = mid, color3 = high, v1 = mid percentile or blank for 2-colour); icon set (op = set id 0 arrows,
         *  1 circles, 2 flags; v1 = comma thresholds or blank); top/bottom (op 0 top, 1 bottom, 2 above average,
         *  3 below average; v1 = count, v2 = "%" for percent); formula (v1 = "=…" relative to the top-left cell,
         *  kept for the file and not evaluated for display). Same as sheet.rs CondRule. */
        const val KIND_CELL = 0; const val KIND_DATA_BAR = 1; const val KIND_COLOR_SCALE = 2; const val KIND_ICON_SET = 3; const val KIND_RANK = 4; const val KIND_FORMULA = 5
        const val GT = 0; const val LT = 1; const val GE = 2; const val LE = 3; const val EQ = 4; const val NE = 5
        const val BETWEEN = 6; const val NOT_BETWEEN = 7; const val CONTAINS = 8; const val BLANK = 9; const val NOT_BLANK = 10
        /** Whether a cell with [value] (shown as [shown]) meets [op]. Empty cells only meet the blank rules; comparisons of text are
         *  case-insensitive, and an operand that is a formula (=…) is kept for the file but never matches here. */
        fun meets(op: Int, v1: String, v2: String, value: Any, shown: String): Boolean {
            if (op == BLANK) return shown.isBlank()
            if (op == NOT_BLANK) return shown.isNotBlank()
            if (shown.isEmpty()) return false
            if (op == CONTAINS) return v1.isNotEmpty() && shown.contains(v1, ignoreCase = true)
            if (v1.startsWith("=") || (op >= BETWEEN && v2.startsWith("="))) return false
            val n = value as? Double; val a = v1.trim().toDoubleOrNull(); val b = v2.trim().toDoubleOrNull()
            return when (op) {
                EQ -> if (n != null && a != null) n == a else shown.equals(v1, ignoreCase = true)
                NE -> if (n != null && a != null) n != a else !shown.equals(v1, ignoreCase = true)
                else -> {
                    if (n == null || a == null) return false
                    when (op) {
                        GT -> n > a; LT -> n < a; GE -> n >= a; LE -> n <= a
                        BETWEEN -> b != null && n >= minOf(a, b) && n <= maxOf(a, b)
                        NOT_BETWEEN -> b != null && (n < minOf(a, b) || n > maxOf(a, b))
                        else -> false
                    }
                }
            }
        }
    }
}

/**
 * Data validation on r1..r2 × c1..c2 (same as sheet.rs Validation). A list offers [items], or the cells of the range in [v1]
 * ("=$F$1:$F$3"); the other kinds compare the entry (a whole number, any number, or the text's length) with [op] against v1 / v2.
 */
data class Validation(val r1: Int, val c1: Int, val r2: Int, val c2: Int, val kind: Int, val op: Int = CondRule.BETWEEN, val v1: String = "",
                      val v2: String = "", val items: List<String> = emptyList(), val allowBlank: Boolean = true,
                      val errorTitle: String = "", val error: String = "") {
    fun covers(r: Int, c: Int) = r in r1..r2 && c in c1..c2
    companion object {
        const val LIST = 0; const val WHOLE = 1; const val DECIMAL = 2; const val TEXT_LENGTH = 3
        /** Whether [n] meets [op] against [a] (and [b]); bounds given as formulas cannot be checked here and pass. */
        fun compare(op: Int, n: Double, a: String, b: String): Boolean {
            val x = a.trim().toDoubleOrNull() ?: return true
            val y = b.trim().toDoubleOrNull()
            return when (op) {
                CondRule.GT -> n > x; CondRule.LT -> n < x; CondRule.GE -> n >= x; CondRule.LE -> n <= x
                CondRule.EQ -> n == x; CondRule.NE -> n != x
                CondRule.BETWEEN -> y == null || n in minOf(x, y)..maxOf(x, y)
                CondRule.NOT_BETWEEN -> y == null || n !in minOf(x, y)..maxOf(x, y)
                else -> true
            }
        }
    }
}

/** A merged range r1..r2 × c1..c2 (inclusive). */
data class Merge(val r1: Int, val c1: Int, val r2: Int, val c2: Int) {
    fun overlaps(o: Merge) = r1 <= o.r2 && o.r1 <= r2 && c1 <= o.c2 && o.c1 <= c2
}

/**
 * Raw cell text (formulas start with '=') and the cell looks, as Compose state the screens observe. Formulas are calculated by the
 * Rust engine (rust/core/src/book.rs, see [SheetCalc]): each change is sent there, and the values of a sheet's formulas come back in
 * one call after a change.
 */
class Sheet(var name: String) {
    val cells = mutableStateMapOf<Long, String>()
    val fmts = mutableStateMapOf<Long, CellFmt>()
    val charts = mutableStateListOf<ChartSpec>()
    /** Column widths that are not the default, in characters (Excel's unit); the grid and the files use them. */
    val colWidths = mutableStateMapOf<Int, Float>()
    /** Rows at the top and columns at the left that stay in view while scrolling. */
    var freezeRows by androidx.compose.runtime.mutableIntStateOf(0)
    var freezeCols by androidx.compose.runtime.mutableIntStateOf(0)
    // The view / tab state below is held here so the grid observes it; the Rust codecs carry it too (see RustCore).
    /** Hidden sheets are left out of the tab bar (a workbook always keeps at least one visible sheet). */
    var hidden by androidx.compose.runtime.mutableStateOf(false)
    /** Tab colour as ARGB; 0 = none. */
    var tabColor by androidx.compose.runtime.mutableIntStateOf(0)
    /** Protected sheets refuse edits in the UI (no password: anyone can unprotect, as with an unpassworded Excel sheet). */
    var sheetProtected by androidx.compose.runtime.mutableStateOf(false)
    /** Whether the grid lines are drawn. */
    var showGridlines by androidx.compose.runtime.mutableStateOf(true)
    /** Rows / columns hidden by hand (not by a filter); kept sorted, without repeats. */
    val hiddenRows = androidx.compose.runtime.mutableStateListOf<Int>()
    val hiddenCols = androidx.compose.runtime.mutableStateListOf<Int>()
    /** Cell notes by cell key; an empty note is not stored. */
    val comments = mutableStateMapOf<Long, String>()
    /** Row heights that differ from the default, in points. */
    val rowHeights = mutableStateMapOf<Int, Float>()
    /** Group/outline level per row / column (1..7; absent = not grouped). */
    val rowOutline = mutableStateMapOf<Int, Int>()
    val colOutline = mutableStateMapOf<Int, Int>()
    /** Sparklines drawn in cells. */
    val sparklines = mutableStateListOf<SparklineSpec>()
    /** The sparkline drawn in (r, c), if any. */
    fun sparklineAt(r: Int, c: Int): SparklineSpec? = sparklines.firstOrNull { it.r == r && it.c == c }
    /** Whether (r, c) refuses edits on a protected sheet (locked unless its format is [CellFmt.unlocked]). */
    fun isLocked(r: Int, c: Int): Boolean = !fmtOf(r, c).unlocked
    fun commentAt(r: Int, c: Int): String = comments[cellKey(r, c)] ?: ""
    fun setComment(r: Int, c: Int, text: String) { if (text.isBlank()) comments.remove(cellKey(r, c)) else comments[cellKey(r, c)] = text }
    fun colVisible(c: Int): Boolean = c !in hiddenCols
    /** Hides or shows rows [r1]..[r2] / columns [c1]..[c2]. */
    fun setRowsHidden(r1: Int, r2: Int, hide: Boolean) = setHidden(hiddenRows, r1, r2, hide)
    fun setColsHidden(c1: Int, c2: Int, hide: Boolean) = setHidden(hiddenCols, c1, c2, hide)
    private fun setHidden(list: MutableList<Int>, a: Int, b: Int, hide: Boolean) {
        val range = minOf(a, b)..maxOf(a, b)
        if (hide) { for (i in range) if (i !in list) list += i; list.sort() } else list.removeAll { it in range }
    }
    /** AutoFilter: rows below its header row show only when they match every filtered column (same rule as sheet.rs). */
    var filter by androidx.compose.runtime.mutableStateOf<AutoFilter?>(null)
    /** Conditional formats; the first rule that covers a cell and whose condition it meets decides its look. */
    val cond = mutableStateListOf<CondRule>()
    /** The conditional format that applies to (r, c), if any. */
    fun condFor(r: Int, c: Int): CondRule? {
        if (cond.isEmpty()) return null
        // Only cell-value rules change a cell's look here; data bars / colour scales / icon sets / ranks are drawn
        // from the range's values (see the documents.core cond helpers), not as a fill.
        val hits = cond.filter { it.kind == CondRule.KIND_CELL && it.covers(r, c) }
        if (hits.isEmpty()) return null
        val v = value(r, c); val shown = shown(r, c)
        return hits.firstOrNull { CondRule.meets(it.op, it.v1, it.v2, v, shown) }
    }
    /** Data validations: lists to pick from and limits on what can be typed. */
    val validations = mutableStateListOf<Validation>()
    fun validationFor(r: Int, c: Int): Validation? = validations.firstOrNull { it.covers(r, c) }
    /** The choices of a list validation: its items, or the shown values of its range on this sheet (empty cells and repeats left out). */
    fun choices(v: Validation): List<String> {
        if (v.items.isNotEmpty()) return v.items
        val ref = v.v1.removePrefix("=").replace("$", "")
        if ('!' in ref) return emptyList()   // a list on another sheet: the sheet does not see the workbook
        val parts = ref.split(':'); val a = parts[0]; val b = parts.getOrElse(1) { parts[0] }
        val p = parseRef(a) ?: return emptyList(); val q = parseRef(b) ?: return emptyList()
        val out = LinkedHashSet<String>()
        for (r in minOf(p.first, q.first)..minOf(maxOf(p.first, q.first), minOf(p.first, q.first) + 999))
            for (c in minOf(p.second, q.second)..maxOf(p.second, q.second)) shown(r, c).takeIf { it.isNotBlank() }?.let { out += it }
        return out.toList()
    }
    /** The validation that refuses [text] in (r, c), or null when it is allowed. Clearing a cell and formulas are always allowed. */
    fun refusal(r: Int, c: Int, text: String): Validation? {
        val v = validationFor(r, c) ?: return null
        val t = text.trim()
        if (t.isEmpty() || t.startsWith("=")) return null
        val ok = when (v.kind) {
            Validation.LIST -> choices(v).let { ch -> ch.isEmpty() || ch.any { it.equals(t, ignoreCase = true) } }
            Validation.WHOLE -> t.toDoubleOrNull()?.let { n -> n == Math.floor(n) && Validation.compare(v.op, n, v.v1, v.v2) } ?: false
            Validation.DECIMAL -> t.toDoubleOrNull()?.let { n -> Validation.compare(v.op, n, v.v1, v.v2) } ?: false
            else -> Validation.compare(v.op, t.length.toDouble(), v.v1, v.v2)
        }
        return if (ok) null else v
    }
    /** Merged ranges: the top-left cell holds the value and is drawn over the whole range (same as sheet.rs). */
    val merges = mutableStateListOf<Merge>()
    /** The merged range whose top-left cell is (r, c), if any. */
    fun mergeAt(r: Int, c: Int): Merge? = merges.firstOrNull { it.r1 == r && it.c1 == c }
    /** The merged range that covers (r, c), anchor included. */
    fun mergeCovering(r: Int, c: Int): Merge? = merges.firstOrNull { r in it.r1..it.r2 && c in it.c1..it.c2 }
    /** Merges r1..r2 × c1..c2, replacing ranges it overlaps; the values of the other cells stay (hidden), as Excel keeps the top-left. */
    fun merge(r1: Int, c1: Int, r2: Int, c2: Int) {
        val m = Merge(minOf(r1, r2), minOf(c1, c2), maxOf(r1, r2), maxOf(c1, c2))
        merges.removeAll { it.overlaps(m) }
        if (m.r1 != m.r2 || m.c1 != m.c2) merges += m
    }
    fun unmerge(r: Int, c: Int) { mergeCovering(r, c)?.let { merges.remove(it) } }
    fun rowVisible(r: Int): Boolean {
        if (r in hiddenRows) return false
        val f = filter ?: return true
        return r <= f.row || r >= rows || (f.cols.all { (c, allowed) -> shown(r, c) in allowed }
            && f.colorCols.all { cc -> val fmt = fmtOf(r, cc.col); (if (cc.font) fmt.color else fmt.fill) == cc.color })   // rows below the data stay shown
    }
    fun fmtOf(r: Int, c: Int) = fmts[cellKey(r, c)] ?: CellFmt()
    /** How (r, c) is drawn: its own format with a matching conditional format's fill, text colour and bold on top. */
    fun lookOf(r: Int, c: Int): CellFmt {
        val f = fmtOf(r, c); val k = condFor(r, c) ?: return f
        return f.copy(fill = if (k.fill != 0) k.fill else f.fill, color = if (k.color != 0) k.color else f.color, bold = f.bold || k.bold)
    }
    fun setFmt(r: Int, c: Int, f: CellFmt) { if (f.plain) fmts.remove(cellKey(r, c)) else fmts[cellKey(r, c)] = f }
    /** Text as shown in the grid (applies the number format to numbers). */
    fun shown(r: Int, c: Int): String {
        val v = value(r, c); if (v !is Double) return fmt(v)
        val f = fmtOf(r, c)
        return if (f.num == 16 && f.numFmt.isNotEmpty()) documents.core.fmtCustom(v, f.numFmt) else fmtNum(v, f.num)
    }
    fun chartData(spec: ChartSpec): ChartData {
        val first = spec.r1 + if (spec.header) 1 else 0
        val multi = spec.c2 > spec.c1
        val serCols = if (multi) (spec.c1 + 1..spec.c2).toList() else listOf(spec.c1)
        val cats = (first..spec.r2).map { r -> if (multi) shown(r, spec.c1) else "${r - first + 1}" }
        val series = serCols.mapIndexed { k, c ->
            (if (spec.header) shown(spec.r1, c).ifBlank { "Series ${k + 1}" } else "Series ${k + 1}") to (first..spec.r2).map { r -> (value(r, c) as? Double) ?: 0.0 }
        }
        return ChartData(cats, series)
    }
    fun raw(r: Int, c: Int) = cells[cellKey(r, c)] ?: ""
    fun set(r: Int, c: Int, v: String) {
        val k = cellKey(r, c)
        if (v.isEmpty()) cells.remove(k) else cells[k] = v
        calc.edited(k, v)
        changed()
    }
    val rows get() = (cells.keys.maxOfOrNull { (it shr 20).toInt() } ?: -1) + 1
    val cols get() = (cells.keys.maxOfOrNull { (it and 0xFFFFF).toInt() } ?: -1) + 1

    // Formula values come from the Rust engine: the first value asked for after a change sends the changes there and gets the values
    // of all this sheet's formulas back in one call ([SheetCalc.values]); a change anywhere in the workbook drops them (formulas on
    // other sheets may read this one). The same memo rules (cycles, long chains) apply in Rust.
    @Volatile private var memo: Map<Long, Any>? = null
    @Volatile private var generation = 0
    /** What the Rust engine has not seen yet (see [SheetCalc]). */
    internal val calc = SheetCalc.Changes()
    /** The workbook this sheet belongs to, for references to other sheets ("Sales!B2"); set by [Workbook]. */
    var book: Workbook? = null
    private fun forget() { generation++; memo = null; formulas = -1 }
    // Formulas on other sheets may read this one: a change clears the whole workbook's cache.
    private fun changed() { book?.sheets?.forEach { it.forget() } ?: forget() }
    /** Drops cached values (after a sheet is added, renamed or removed, references by name may resolve differently). */
    fun changedAll() = changed()
    /** The cells were replaced as a whole (undo, a structural edit, a copy): the Rust engine reloads the sheet. */
    internal fun reloaded() { calc.all(); changed() }

    /** Evaluated value: Double, String, Boolean or SheetErr. */
    fun value(r: Int, c: Int): Any {
        val t = raw(r, c)   // always read the cell: this read is what makes Compose recompose after an edit
        val k = cellKey(r, c)
        if (!t.startsWith("=")) {
            // An empty cell may show part of an array a formula spilled (=SEQUENCE(5), =FILTER(...)).
            if (t.isEmpty() && hasFormulas()) values()[k]?.let { return it }
            return literal(t)
        }
        return values()[k] ?: SheetErr("#ERR!")
    }

    /// The values of this sheet's formulas and of the cells their arrays spilled into, by cell key.
    private fun values(): Map<Long, Any> {
        memo?.let { return it }
        synchronized(SheetCalc.lock) {
            memo?.let { return it }
            val g = generation
            val m = SheetCalc.values(this)
            if (generation == g) memo = m
            return m
        }
    }

    /** Whether any cell holds a formula; worked out once per change. */
    @Volatile private var formulas: Int = -1
    private fun hasFormulas(): Boolean {
        var f = formulas
        if (f < 0) { f = if (cells.values.any { it.startsWith("=") }) 1 else 0; formulas = f }
        return f == 1
    }

    /** A typed value: a number, TRUE / FALSE, or text. Same rule as value.rs parse_number and the literal branch of Sheet::eval_in. */
    private fun literal(t: String): Any = parseNumber(t) ?: when (t.lowercase()) { "true" -> true; "false" -> false; else -> t }

    fun display(r: Int, c: Int): String = fmt(value(r, c))

    // Structural edits keep formulas pointing at the same cells, as spreadsheets do: references at or after the change move, a range
    // grows or shrinks when the change falls inside it, a reference to a deleted cell becomes #REF!. Charts move the same way.
    fun insertRow(at: Int) = shift(rowAt = at, delta = 1)
    fun deleteRow(at: Int) = shift(rowAt = at, delta = -1)
    fun insertCol(at: Int) = shift(colAt = at, delta = 1)
    fun deleteCol(at: Int) = shift(colAt = at, delta = -1)
    private fun shift(rowAt: Int = -1, colAt: Int = -1, delta: Int) {
        SheetCalc.edit(this) { e, i ->
            when {
                rowAt >= 0 && delta > 0 -> e.insertRow(i, rowAt.toUInt())
                rowAt >= 0 -> e.deleteRow(i, rowAt.toUInt())
                delta > 0 -> e.insertCol(i, colAt.toUInt())
                else -> e.deleteCol(i, colAt.toUInt())
            }
        }
        // Everything else (hidden rows/columns, heights, outlines, notes, sparklines, filter, rules) moves in the
        // Rust sheet and comes back through the copy above, by the same rules as sheet.rs Sheet::shift.
    }
    /**
     * Sorts data rows by a column (header row 0 stays when [header]). Rows are compared by their evaluated values (numbers before
     * text, text case-insensitively, blanks last) and move whole: values, formats, and formulas, whose relative references move with
     * their row (=B2*C2 on row 2 becomes =B5*C5 on row 5); $-anchored references stay. Done by the Rust engine (Book::sort_by).
     */
    fun sortBy(col: Int, asc: Boolean, header: Boolean) = SheetCalc.edit(this) { e, i -> e.sortBy(i, col.toUInt(), asc, header) }
    fun snapshot() = SheetSnap(cells.toMap(), fmts.toMap(), merges.toList(), cond.toList(), validations.toList(), comments.toMap(), hiddenRows.toList(), hiddenCols.toList(),
        rowHeights.toMap(), rowOutline.toMap(), colOutline.toMap(), sparklines.toList(), filter)
    fun restore(s: SheetSnap) {
        cells.clear(); cells.putAll(s.cells); fmts.clear(); fmts.putAll(s.fmts); merges.clear(); merges.addAll(s.merges)
        cond.clear(); cond.addAll(s.cond); validations.clear(); validations.addAll(s.validations)
        comments.clear(); comments.putAll(s.comments)
        hiddenRows.clear(); hiddenRows.addAll(s.hiddenRows); hiddenCols.clear(); hiddenCols.addAll(s.hiddenCols)
        rowHeights.clear(); rowHeights.putAll(s.rowHeights)
        rowOutline.clear(); rowOutline.putAll(s.rowOutline); colOutline.clear(); colOutline.putAll(s.colOutline)
        sparklines.clear(); sparklines.addAll(s.sparklines); filter = s.filter
        reloaded()
    }

}

/** Sheets of one file. Sheets that do not belong to a workbook yet join this one (a temporary one-sheet copy for export does not take them). */
class Workbook(val sheets: MutableList<Sheet>) {
    /** Workbook names (name to formula text such as "Data!$A$1:$A$9" or "=0.18"): filled from the file by RustCore,
     *  used by the Name Box and sent to the Rust engine for formula evaluation (see SheetCalc). */
    val names = mutableStateMapOf<String, String>()
    init { sheets.forEach { if (it.book == null) it.book = this } }
    /** Moves sheet [i] by [delta] places in the tab order; false when it would leave the ends. */
    fun moveSheet(i: Int, delta: Int): Boolean {
        val j = i + delta
        if (i !in sheets.indices || j !in sheets.indices) return false
        val s = sheets.removeAt(i); sheets.add(j, s)
        sheets.forEach { it.changedAll() }   // sheet order feeds the Rust engine's index mapping
        return true
    }
    /** The sheet called [name] (without case), or null. */
    fun sheet(name: String): Sheet? = sheets.firstOrNull { it.name.equals(name, ignoreCase = true) }
    fun addSheet(s: Sheet): Sheet { s.book = this; sheets.add(s); return s }
    /** Removes sheet [i] (a workbook keeps at least one sheet). */
    fun removeSheet(i: Int): Boolean { if (sheets.size <= 1 || i !in sheets.indices) return false; sheets.removeAt(i).book = null; sheets.forEach { it.changedAll() }; return true }
    /** A copy of sheet [i] (cells, formats, widths, merges, freeze, filter, charts) inserted after it, named "Name (2)". */
    fun duplicateSheet(i: Int): Sheet? {
        val src = sheets.getOrNull(i) ?: return null
        var k = 2; while (sheet("${src.name} ($k)") != null) k++
        val c = Sheet("${src.name} ($k)").also { it.book = this }
        c.cells.putAll(src.cells); c.fmts.putAll(src.fmts); c.colWidths.putAll(src.colWidths); c.merges.addAll(src.merges); c.charts.addAll(src.charts); c.cond.addAll(src.cond); c.validations.addAll(src.validations)
        c.freezeRows = src.freezeRows; c.freezeCols = src.freezeCols; c.filter = src.filter
        // The copy is shown even when the original is hidden; the rest of the view state carries over.
        c.tabColor = src.tabColor; c.sheetProtected = src.sheetProtected; c.showGridlines = src.showGridlines
        c.hiddenRows.addAll(src.hiddenRows); c.hiddenCols.addAll(src.hiddenCols); c.comments.putAll(src.comments)
        c.rowHeights.putAll(src.rowHeights); c.rowOutline.putAll(src.rowOutline); c.colOutline.putAll(src.colOutline)
        c.sparklines.addAll(src.sparklines)
        sheets.add(i + 1, c); return c
    }
    /**
     * Renames [s] and rewrites every formula in the workbook that refers to it ("=Data!B2", "='Old name'!A1:B3"), as other
     * spreadsheets do, so renaming never turns references into errors. Text inside quoted strings is left alone.
     */
    fun renameSheet(s: Sheet, name: String) {
        val old = s.name; val new = name.trim()
        if (old == new) return
        s.name = new
        for (sh in sheets) {
            val formulas = sh.cells.entries.filter { it.value.startsWith("=") }
            if (formulas.isEmpty()) continue
            val renamed = documents.core.formulasRenameSheet(formulas.map { it.value }, old, new)
            var any = false
            formulas.forEachIndexed { j, e -> if (renamed[j] != e.value) { sh.cells[e.key] = renamed[j]; any = true } }
            if (any) sh.calc.all()
        }
        sheets.forEach { it.changedAll() }
    }
    /** A sheet name is usable when it is not empty, has no []:*?/\ and no other sheet has it. */
    fun nameOk(name: String, except: Sheet? = null) = name.isNotBlank() && name.length <= 31 && name.none { it in "[]:*?/\\" } && sheets.none { it !== except && it.name.equals(name.trim(), ignoreCase = true) }
}

/** How a sheet name is written in a formula: bare when it is a plain word, otherwise in single quotes with ' doubled. */
fun sheetRefName(name: String): String = documents.core.sheetRefName(name)

/** [f] with references to sheet [old] (any case, quoted or bare, followed by "!") pointing at [new] instead. */
fun renameSheetRefs(f: String, old: String, new: String): String = documents.core.formulasRenameSheet(listOf(f), old, new)[0]

/**
 * A number as typed in a cell: the rule of the Rust core's parse_number (value.rs), which formulas use for the same text. Kept here
 * because it runs for every shown cell, and a call into the native library per cell would cost more than the check.
 */
fun parseNumber(s: String): Double? {
    val t = s.trim()
    when (t) { "" -> return null; "NaN" -> return Double.NaN; "Infinity", "+Infinity" -> return Double.POSITIVE_INFINITY; "-Infinity" -> return Double.NEGATIVE_INFINITY }
    if (!t.all { it in '0'..'9' || it == '+' || it == '-' || it == '.' || it == 'e' || it == 'E' }) return null
    return t.toDoubleOrNull()
}

/** Cells of [s] whose text (the formula for formula cells) contains [q], ignoring case, row by row. */
fun findCells(s: Sheet, q: String, limit: Int = Int.MAX_VALUE): List<Pair<Int, Int>> {
    if (q.isEmpty()) return emptyList()
    return s.cells.entries.asSequence().filter { it.value.contains(q, ignoreCase = true) || s.shown((it.key shr 20).toInt(), (it.key and 0xFFFFF).toInt()).contains(q, ignoreCase = true) }
        .map { (it.key shr 20).toInt() to (it.key and 0xFFFFF).toInt() }.toList().sortedWith(compareBy({ it.first }, { it.second })).let { if (it.size > limit) it.subList(0, limit) else it }
}

/** Replaces [q] (ignoring case, literally) with [with] in every cell's text; returns how many cells changed. */
fun replaceCells(s: Sheet, q: String, with: String): Int {
    if (q.isEmpty()) return 0
    val rx = Regex(Regex.escape(q), RegexOption.IGNORE_CASE)
    var n = 0
    for ((k, v) in s.cells.entries.toList()) { val nv = rx.replace(v, Regex.escapeReplacement(with)); if (nv != v) { s.set((k shr 20).toInt(), (k and 0xFFFFF).toInt(), nv); n++ } }
    return n
}

/** Rewrites [targets] rows of [s] (columns [c1]..[c2]) from [sources] rows, in order: values, formats and notes move
 *  whole, and a moved formula's relative references move with its row, as in the Rust sort. */
private fun rewriteRows(s: Sheet, targets: List<Int>, sources: List<Int>, c1: Int, c2: Int) {
    data class Row(val r: Int, val raw: List<String>, val fmt: List<CellFmt?>, val note: List<String?>)
    val rows = sources.map { r -> Row(r, (c1..c2).map { s.raw(r, it) }, (c1..c2).map { s.fmts[cellKey(r, it)] }, (c1..c2).map { s.comments[cellKey(r, it)] }) }
    targets.forEachIndexed { i, t ->
        val row = rows[i]; val d = t - row.r
        val formulas = row.raw.filter { it.startsWith("=") }
        val moved = if (d != 0 && formulas.isNotEmpty()) FormulaRefs.offsetAll(formulas, d, 0).iterator() else null
        for (j in 0..(c2 - c1)) {
            val k = cellKey(t, c1 + j); val v = row.raw[j]
            val nv = if (v.startsWith("=") && moved != null) moved.next() else v
            if (nv.isEmpty()) s.cells.remove(k) else s.cells[k] = nv
            val f = row.fmt[j]; if (f == null) s.fmts.remove(k) else s.fmts[k] = f
            val n = row.note[j]; if (n == null) s.comments.remove(k) else s.comments[k] = n
        }
    }
    s.reloaded()
}

/**
 * Removes duplicate rows in r1..r2 × c1..c2 (compared by shown values; the first row stays and is not compared when
 * [header]), shifting the rows below up inside the range and clearing the tail. Returns how many rows went, or -1 when
 * a merged range overlaps (rows cannot move through it).
 */
fun removeDuplicates(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int, header: Boolean): Int {
    if (r2 <= r1) return 0
    if (s.merges.any { it.overlaps(Merge(r1, c1, r2, c2)) }) return -1
    val start = r1 + if (header) 1 else 0
    val seen = HashSet<List<String>>(); val keep = ArrayList<Int>()
    for (r in start..r2) if (seen.add((c1..c2).map { s.shown(r, it) })) keep += r
    val removed = (r2 - start + 1) - keep.size
    if (removed == 0) return 0
    rewriteRows(s, (start..r2).toList(), keep + List(removed) { -1 }, c1, c2)
    return removed
}

/**
 * Sorts the data rows by several columns at once ([keys]: column to ascending), the first row staying when [header].
 * Same comparison as the single-column Rust sort (numbers before text, text case-insensitively, blanks last in both
 * directions) and rows move whole. False when there is nothing to sort or a merged range overlaps the data.
 */
fun sortRowsBy(s: Sheet, keys: List<Pair<Int, Boolean>>, header: Boolean): Boolean {
    val start = if (header) 1 else 0; val end = s.rows - 1
    if (keys.isEmpty() || end - start < 1) return false
    if (s.merges.any { it.r2 >= start && it.r1 <= end }) return false
    val values = (start..end).associateWith { r -> keys.map { (c, _) -> s.value(r, c) } }
    fun blank(v: Any) = v is String && v.isEmpty()
    val order = (start..end).sortedWith { a, b ->
        var out = 0
        for ((i, key) in keys.withIndex()) {
            val x = values.getValue(a)[i]; val y = values.getValue(b)[i]
            if (blank(x) != blank(y)) { out = if (blank(x)) 1 else -1; break }
            val o = when {
                x is Double && y is Double -> x.compareTo(y)
                x is Double -> -1; y is Double -> 1
                else -> fmt(x).lowercase().compareTo(fmt(y).lowercase())
            }
            if (o != 0) { out = if (key.second) o else -o; break }
        }
        out
    }
    if (order == (start..end).toList()) return true
    val lastCol = maxOf(s.cols, (s.fmts.keys.maxOfOrNull { (it and 0xFFFFF).toInt() } ?: -1) + 1,
        (s.comments.keys.maxOfOrNull { (it and 0xFFFFF).toInt() } ?: -1) + 1) - 1
    rewriteRows(s, (start..end).toList(), order, 0, maxOf(lastCol, keys.maxOf { it.first }))
    return true
}

/** Splits [text] on [delim], honouring double-quoted parts (a doubled quote inside one is a quote). */
fun splitDelimited(text: String, delim: Char): List<String> {
    val out = ArrayList<String>(); val cell = StringBuilder(); var quoted = false; var i = 0
    while (i < text.length) {
        val ch = text[i]
        when {
            quoted && ch == '"' && i + 1 < text.length && text[i + 1] == '"' -> { cell.append('"'); i++ }
            quoted && ch == '"' -> quoted = false
            !quoted && ch == '"' && cell.isBlank() -> { cell.clear(); quoted = true }   // a quote after spaces still quotes
            !quoted && ch == delim -> { out += cell.toString(); cell.clear() }
            else -> cell.append(ch)
        }
        i++
    }
    out += cell.toString()
    return out
}

/**
 * Text to columns: splits each cell of column [c] in rows [r1]..[r2] on [delim] into the columns to its right
 * (overwriting them; formula cells and merged rows are left alone). Returns the widest split, in columns.
 */
fun textToColumns(s: Sheet, r1: Int, c: Int, r2: Int, delim: Char): Int {
    var widest = 1
    for (r in r1..r2) {
        val raw = s.raw(r, c)
        if (raw.isEmpty() || raw.startsWith("=") || s.mergeCovering(r, c) != null) continue
        val parts = splitDelimited(raw, delim).map { it.trim() }
        if (parts.size < 2) continue
        widest = maxOf(widest, parts.size)
        parts.forEachIndexed { j, p -> s.set(r, c + j, p) }
    }
    return widest
}

private val FillSeries = listOf(
    listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"),
    listOf("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"),
    listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"),
    listOf("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"),
)
private val TrailingNum = Regex("^(.*?)(\\d+)$")

/** The series [seeds] start, extended to [n] entries: a numeric step from two numbers, a trailing number counting up,
 *  a month / weekday cycle, else the first seed repeated. Formulas are the caller's to offset, so they repeat as-is here. */
fun fillSeries(seeds: List<String>, n: Int): List<String> {
    if (seeds.isEmpty() || n <= 0) return emptyList()
    val first = seeds[0]
    val nums = seeds.map { parseNumber(it) }
    if (nums.size >= 2 && nums[0] != null && nums[1] != null) {
        val step = nums[1]!! - nums[0]!!
        return (0 until n).map { fmt(nums[0]!! + step * it) }
    }
    FillSeries.firstOrNull { list -> list.any { it.equals(first.trim(), ignoreCase = true) } }?.let { list ->
        val at = list.indexOfFirst { it.equals(first.trim(), ignoreCase = true) }
        val titled = first.trim().firstOrNull()?.isUpperCase() == true
        return (0 until n).map { val v = list[(at + it) % list.size]; if (titled) v else v.lowercase() }
    }
    TrailingNum.matchEntire(first.trim())?.let { m ->
        val (prefix, digits) = m.destructured
        val start = digits.toLongOrNull() ?: return@let
        val second = seeds.getOrNull(1)?.let { TrailingNum.matchEntire(it.trim()) }
        val step = if (second != null && second.groupValues[1] == prefix) (second.groupValues[2].toLongOrNull() ?: (start + 1)) - start else 1L
        return (0 until n).map { prefix + (start + step * it).toString().padStart(digits.length, '0') }
    }
    return List(n) { first }
}

/** Fills r1..r2 × c1..c2 downwards from its first row(s) (see [fillSeries]); a formula seed is copied with its
 *  references moved, as fill-down does. Returns how many cells were written. */
fun fillDown(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int): Int = fill(s, r1, c1, r2, c2, down = true)
/** Fills r1..r2 × c1..c2 rightwards from its first column(s); see [fillDown]. */
fun fillRight(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int): Int = fill(s, r1, c1, r2, c2, down = false)

private fun fill(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int, down: Boolean): Int {
    val len = if (down) r2 - r1 + 1 else c2 - c1 + 1
    if (len < 2) return 0
    var written = 0
    val lines = if (down) c1..c2 else r1..r2
    for (line in lines) {
        fun rawAt(i: Int) = if (down) s.raw(r1 + i, line) else s.raw(line, c1 + i)
        // Two seeds when the second cell is filled and of the same kind, else one.
        val seeds = if (rawAt(1).isNotEmpty() && !rawAt(0).startsWith("=") && !rawAt(1).startsWith("=")) listOf(rawAt(0), rawAt(1)) else listOf(rawAt(0))
        if (seeds[0].isEmpty()) continue
        val values = fillSeries(seeds, len)
        for (i in seeds.size until len) {
            val r = if (down) r1 + i else line; val c = if (down) line else c1 + i
            val v = if (seeds[0].startsWith("=")) FormulaRefs.offset(seeds[0], if (down) i else 0, if (down) 0 else i) else values[i]
            s.set(r, c, v); written++
        }
    }
    return written
}

fun fmt(v: Any): String = when (v) {
    is Double -> if (v == v.toLong().toDouble() && kotlin.math.abs(v) < 1e15) v.toLong().toString() else "%.10g".format(v).trimEnd('0').trimEnd('.').let { if (it.contains('e')) v.toString() else it }
    is Boolean -> if (v) "TRUE" else "FALSE"
    else -> v.toString()
}

/** Formula reference moves, done by the Rust core (rust/core/src/refs.rs). */
object FormulaRefs {
    /** Moves the relative row parts of every reference by [d] rows (a formula moved with its row); $-anchored rows stay. */
    fun offsetRows(formula: String, d: Int): String = offset(formula, d, 0)

    /**
     * Moves the relative parts of every reference by [dr] rows and [dc] columns, as when a formula is copied and pasted elsewhere
     * (each end of a range on its own); $-anchored parts stay, and a reference moved before row 1 or column A becomes #REF!.
     */
    fun offset(formula: String, dr: Int, dc: Int): String = documents.core.formulasOffset(listOf(formula), dr.toLong(), dc.toLong())[0]

    /** [formulas] (any texts) with their references moved by [dr] rows and [dc] columns, in one call. */
    fun offsetAll(formulas: List<String>, dr: Int, dc: Int): List<String> = documents.core.formulasOffset(formulas, dr.toLong(), dc.toLong())
}

/**
 * Copy and paste of cell blocks. Other apps get and give tab-separated text (what Excel, LibreOffice and Google Sheets put on the
 * clipboard); a block copied here also keeps its formulas, which move with the paste like in other spreadsheets.
 */
object SheetClip {
    /** A copied block: raw cell contents (formulas included), where it came from, and the text given to other apps. */
    class Block(val raw: List<List<String>>, val r0: Int, val c0: Int, val text: String, val fmts: List<List<CellFmt>> = emptyList())

    fun copy(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int): Block {
        val raw = (r1..r2).map { r -> (c1..c2).map { c -> s.raw(r, c) } }
        val text = (r1..r2).joinToString("\n") { r -> (c1..c2).joinToString("\t") { c -> tsvCell(s.shown(r, c)) } }
        val fmts = (r1..r2).map { r -> (c1..c2).map { c -> s.fmtOf(r, c) } }
        return Block(raw, r1, c1, text, fmts)
    }

    private fun tsvCell(v: String) = if (v.any { it == '\t' || it == '\n' || it == '"' }) "\"" + v.replace("\"", "\"\"") + "\"" else v

    /** Tab-separated text as rows of cells; quoted cells may hold tabs, line breaks and doubled quotes. A final line break is ignored. */
    fun parse(text: String): List<List<String>> {
        val rows = ArrayList<List<String>>(); var row = ArrayList<String>(); val cell = StringBuilder(); var i = 0; var quoted = false
        val t = text.replace("\r\n", "\n").removeSuffix("\n")
        if (t.isEmpty()) return emptyList()
        while (i < t.length) {
            val ch = t[i]
            when {
                quoted && ch == '"' && i + 1 < t.length && t[i + 1] == '"' -> { cell.append('"'); i++ }
                quoted && ch == '"' -> quoted = false
                !quoted && ch == '"' && cell.isBlank() -> { cell.clear(); quoted = true }   // a quote after spaces still quotes
                !quoted && ch == '\t' -> { row.add(cell.toString()); cell.clear() }
                !quoted && ch == '\n' -> { row.add(cell.toString()); cell.clear(); rows.add(row); row = ArrayList() }
                else -> cell.append(ch)
            }
            i++
        }
        row.add(cell.toString()); rows.add(row)
        return rows
    }

    /**
     * Pastes at ([r], [c]). When [text] is what [own] put on the clipboard, the raw cells are pasted and their formulas moved by the
     * distance from where they were copied; otherwise the text is pasted as values. Returns the pasted size (rows, columns).
     */
    fun paste(s: Sheet, r: Int, c: Int, text: String, own: Block?): Pair<Int, Int> {
        val cells: List<List<String>> = if (own != null && own.text == text) {
            val moved = FormulaRefs.offsetAll(own.raw.flatten().filter { it.startsWith("=") }, r - own.r0, c - own.c0).iterator()
            own.raw.map { row -> row.map { v -> if (v.startsWith("=")) moved.next() else v } }
        } else parse(text)
        cells.forEachIndexed { i, row -> row.forEachIndexed { j, v -> s.set(r + i, c + j, v) } }
        return cells.size to (cells.maxOfOrNull { it.size } ?: 0)
    }

    /** Paste special, values only: a block copied here pastes what its cells showed, not their formulas. */
    fun pasteValues(s: Sheet, r: Int, c: Int, text: String, own: Block?): Pair<Int, Int> {
        val cells = parse(if (own != null && own.text == text) own.text else text)
        cells.forEachIndexed { i, row -> row.forEachIndexed { j, v -> s.set(r + i, c + j, v) } }
        return cells.size to (cells.maxOfOrNull { it.size } ?: 0)
    }

    /** Paste special, transposed: rows become columns. A formula copied here moves by the distance from its own cell
     *  to the cell it lands in, as a transposed paste does. Returns the pasted size (rows, columns). */
    fun pasteTransposed(s: Sheet, r: Int, c: Int, text: String, own: Block?): Pair<Int, Int> {
        if (own != null && own.text == text) {
            val h = own.raw.size; val w = own.raw.maxOfOrNull { it.size } ?: 0
            for (i in 0 until h) for (j in 0 until w) {
                val v = own.raw[i].getOrElse(j) { "" }
                val nv = if (v.startsWith("=")) FormulaRefs.offset(v, (r + j) - (own.r0 + i), (c + i) - (own.c0 + j)) else v
                s.set(r + j, c + i, nv)
            }
            return w to h
        }
        val cells = parse(text); val w = cells.maxOfOrNull { it.size } ?: 0
        for (i in cells.indices) for (j in 0 until w) s.set(r + j, c + i, cells[i].getOrElse(j) { "" })
        return w to cells.size
    }

    /** Paste special, formats only: the copied block's looks land on the cells at ([r], [c]); values stay. False when
     *  the clipboard does not hold a block copied here. */
    fun pasteFormats(s: Sheet, r: Int, c: Int, text: String, own: Block?): Boolean {
        if (own == null || own.text != text || own.fmts.isEmpty()) return false
        own.fmts.forEachIndexed { i, row -> row.forEachIndexed { j, f -> s.setFmt(r + i, c + j, f) } }
        return true
    }

    fun clear(s: Sheet, r1: Int, c1: Int, r2: Int, c2: Int) { for (r in r1..r2) for (c in c1..c2) s.set(r, c, "") }
}
