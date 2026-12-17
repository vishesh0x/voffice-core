package `in`.visheshraghuvanshi.voffice.office

/** Turns text taken from a PDF into editable documents, and compares two PDFs' text. */
object PdfConvert {
    private val Bullet = Regex("^\\s*([•▪◦·\\-–*]|\\d{1,3}[.)]|[a-zA-Z][.)])\\s+")

    /**
     * One paragraph per run of lines: a line joins the one before when that line is long (it wrapped) and the new line does not start a
     * list item. Hyphens at the end of a wrapped line are taken out when the word goes on in lower case. Each page after the first
     * starts on a new page.
     */
    fun toDoc(pages: List<String>): DocModel {
        val paras = mutableListOf<Para>()
        pages.forEachIndexed { pi, page ->
            val lines = page.lines().map { it.trimEnd() }
            val longest = lines.maxOfOrNull { it.trim().length } ?: 0
            val texts = mutableListOf<String>()
            var cur: StringBuilder? = null
            var prevLong = false
            for (raw in lines) {
                val line = raw.trim()
                if (line.isEmpty()) { cur?.let { texts += it.toString() }; cur = null; prevLong = false; continue }
                val c = cur
                if (c != null && prevLong && !Bullet.containsMatchIn(line)) {
                    if (c.endsWith("-") && line.first().isLowerCase()) c.setLength(c.length - 1) else c.append(' ')
                    c.append(line)
                } else {
                    c?.let { texts += it.toString() }
                    cur = StringBuilder(line)
                }
                prevLong = longest >= 30 && line.length >= longest * 0.7
            }
            cur?.let { texts += it.toString() }
            if (texts.isEmpty()) texts += ""
            texts.forEachIndexed { i, t ->
                val style = when {
                    Bullet.containsMatchIn(t) && t.trimStart().firstOrNull()?.let { !it.isLetterOrDigit() } == true -> PStyle.BULLET
                    // Headings survive the trip: numbered ("2.1 Methods"), shouted ("RESULTS"), or a short
                    // unpunctuated first line of a page with more text under it.
                    headingLevel(t, firstOnPage = i == 0, moreBelow = texts.size > 1) == 1 -> PStyle.H1
                    headingLevel(t, firstOnPage = i == 0, moreBelow = texts.size > 1) == 2 -> PStyle.H2
                    else -> PStyle.BODY
                }
                val text = if (style == PStyle.BULLET) t.replaceFirst(Bullet, "") else t
                paras += Para(style, text).also { if (i == 0 && pi > 0) it.pageBreak = true }
            }
        }
        return DocModel(paras.ifEmpty { mutableListOf(Para()) })
    }

    /** One sheet per page with text; each line is a row and wide gaps split it into cells. Numbers stay numbers. */
    fun toWorkbook(pages: List<List<List<String>>>): Workbook {
        val sheets = mutableListOf<Sheet>()
        pages.forEachIndexed { pi, rows ->
            if (rows.isEmpty()) return@forEachIndexed
            val s = Sheet("Page ${pi + 1}")
            rows.forEachIndexed { r, cells -> cells.forEachIndexed { c, v -> if (v.isNotBlank()) s.cells[cellKey(r, c)] = cleanCell(v) } }
            sheets += s
        }
        return Workbook(sheets.ifEmpty { mutableListOf(Sheet("Sheet1")) })
    }

    /** 1 or 2 when [t] reads as a heading, 0 when it is body text. */
    internal fun headingLevel(t: String, firstOnPage: Boolean, moreBelow: Boolean): Int {
        val s = t.trim()
        if (s.length !in 3..90 || s.endsWith('.') || s.endsWith(',')) return 0
        val numbered = Regex("^(\\d+(\\.\\d+)*)\\.?\\s+\\p{Lu}").find(s)
        if (numbered != null) return if (numbered.groupValues[1].count { it == '.' } == 0) 1 else 2
        val letters = s.filter { it.isLetter() }
        if (letters.length >= 4 && letters.all { it.isUpperCase() }) return 1
        if (firstOnPage && moreBelow && s.length <= 60 && s.count { it == ' ' } <= 8 && s.first().isUpperCase()) return 2
        return 0
    }

    /**
     * One slide per page: the first line is the title, the rest are bullets (long pages continue on another slide
     * with the same title). Speaker notes say which PDF page each slide came from.
     */
    fun toDeck(pages: List<String>): Deck {
        val slides = mutableListOf<BSlide>()
        pages.forEachIndexed { pi, page ->
            val lines = page.lines().map { it.trim() }.filter { it.isNotEmpty() }
            if (lines.isEmpty()) {
                slides += BSlide("Page ${pi + 1}", "", "From PDF page ${pi + 1}")
                return@forEachIndexed
            }
            val title = lines.first().take(120)
            val body = lines.drop(1).map { it.replaceFirst(Bullet, "") }
            if (body.isEmpty()) {
                slides += BSlide(title, "", "From PDF page ${pi + 1}")
            } else {
                body.chunked(12).forEachIndexed { chunk, part ->
                    slides += BSlide(if (chunk == 0) title else "$title (continued)", part.joinToString("\n"), "From PDF page ${pi + 1}")
                }
            }
        }
        if (slides.isEmpty()) slides += BSlide("Untitled", "")
        return outlineToDeck(slides, BThemes[0])
    }

    /** "1,234.50" becomes 1234.50 so it counts as a number; anything that would read as a formula is kept as text. */
    internal fun cleanCell(v: String): String {
        val t = v.trim()
        val n = t.replace(",", "")
        if (Regex("^-?\\d+(\\.\\d+)?$").matches(n) && (',' !in t || Regex("^-?\\d{1,3}(,\\d{3})+(\\.\\d+)?$").matches(t))) return n
        return if (t.startsWith("=") || t.startsWith("+") && t.length > 1 && !t[1].isDigit()) "'$t" else t
    }

    enum class Change { SAME, ADDED, REMOVED }
    data class DiffLine(val change: Change, val text: String, val pageA: Int, val pageB: Int)

    /**
     * Compares the two documents line by line (whitespace is normalised, empty lines ignored), with Myers' algorithm.
     * Pages are 1-based; a removed line has the page it was on in [a], an added one the page in [b].
     */
    fun compare(a: List<String>, b: List<String>): List<DiffLine> {
        fun flat(pages: List<String>) = pages.flatMapIndexed { p, t -> t.lines().map { it.trim().replace(Regex("\\s+"), " ") }.filter { it.isNotEmpty() }.map { it to p + 1 } }
        val x = flat(a); val y = flat(b)
        val ops = myers(x.map { it.first }, y.map { it.first })
        val out = ArrayList<DiffLine>(ops.size)
        var i = 0; var j = 0
        for (op in ops) when (op) {
            Change.SAME -> { out += DiffLine(op, x[i].first, x[i].second, y[j].second); i++; j++ }
            Change.REMOVED -> { out += DiffLine(op, x[i].first, x[i].second, y.getOrNull(j)?.second ?: y.lastOrNull()?.second ?: 0); i++ }
            Change.ADDED -> { out += DiffLine(op, y[j].first, x.getOrNull(i)?.second ?: x.lastOrNull()?.second ?: 0, y[j].second); j++ }
        }
        return out
    }

    /** The edit script from [a] to [b]. Past [maxD] differences the rest is reported as removed then added (still correct, less tidy). */
    internal fun myers(a: List<String>, b: List<String>, maxD: Int = 4000): List<Change> {
        // Common start and end first: the usual case (a few edits in a long document) then costs almost nothing.
        var pre = 0
        while (pre < a.size && pre < b.size && a[pre] == b[pre]) pre++
        var suf = 0
        while (suf < a.size - pre && suf < b.size - pre && a[a.size - 1 - suf] == b[b.size - 1 - suf]) suf++
        val ca = a.subList(pre, a.size - suf); val cb = b.subList(pre, b.size - suf)
        val n = ca.size; val m = cb.size
        val mid = ArrayList<Change>()
        val max = minOf(n + m, maxD)
        val off = max + 1
        val v = IntArray(2 * max + 3)
        val trace = ArrayList<IntArray>()
        var found = n == 0 && m == 0
        if (!found) loop@ for (d in 0..max) {
            trace += v.copyOf()
            var k = -d
            while (k <= d) {
                var xx = if (k == -d || (k != d && v[off + k - 1] < v[off + k + 1])) v[off + k + 1] else v[off + k - 1] + 1
                var yy = xx - k
                while (xx < n && yy < m && ca[xx] == cb[yy]) { xx++; yy++ }
                v[off + k] = xx
                if (xx >= n && yy >= m) { found = true; break@loop }
                k += 2
            }
        }
        if (!found) {
            repeat(n) { mid += Change.REMOVED }; repeat(m) { mid += Change.ADDED }
        } else if (n + m > 0) {
            var xx = n; var yy = m
            for (d in trace.indices.reversed()) {
                val vv = trace[d]; val k = xx - yy
                val prevK = if (k == -d || (k != d && vv[off + k - 1] < vv[off + k + 1])) k + 1 else k - 1
                val px = vv[off + prevK]; val py = px - prevK
                while (xx > px && yy > py) { mid += Change.SAME; xx--; yy-- }
                if (d > 0) { if (xx == px) { mid += Change.ADDED; yy-- } else { mid += Change.REMOVED; xx-- } }
            }
            mid.reverse()
        }
        return List(pre) { Change.SAME } + mid + List(suf) { Change.SAME }
    }

    /** A readable report: counts, then each change with its page, unchanged lines left out. */
    fun report(diff: List<DiffLine>, nameA: String, nameB: String): String {
        val added = diff.count { it.change == Change.ADDED }; val removed = diff.count { it.change == Change.REMOVED }
        val sb = StringBuilder()
        sb.append("Compared \"").append(nameA).append("\" with \"").append(nameB).append("\"\n")
        if (added == 0 && removed == 0) return sb.append("The text is the same.\n").toString()
        sb.append(removed).append(" line(s) removed, ").append(added).append(" line(s) added\n\n")
        for (d in diff) when (d.change) {
            Change.REMOVED -> sb.append("− [p").append(d.pageA).append("] ").append(d.text).append('\n')
            Change.ADDED -> sb.append("+ [p").append(d.pageB).append("] ").append(d.text).append('\n')
            Change.SAME -> {}
        }
        return sb.toString()
    }
}
