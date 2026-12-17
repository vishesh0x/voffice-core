package `in`.visheshraghuvanshi.voffice.office

/**
 * How a paragraph style looks in a particular document: its font family name, size, colour (ARGB, 0 = automatic, i.e. black on the
 * page), weight and slant, space before and after (points), line spacing (multiple of single), alignment (-1 = the paragraph's own,
 * 0 left, 1 centre, 2 right, 3 justify) and an optional rule under the paragraph (its colour, 0 = none; Word's Title style has one).
 */
data class Look(
    val font: String = "Calibri", val sizePt: Float = 11f, val color: Int = 0, val bold: Boolean = false, val italic: Boolean = false,
    val before: Float = 0f, val after: Float = 8f, val line: Float = 1.08f, val align: Int = -1, val ruleBelow: Int = 0,
    /** Word's "contextual spacing": no space between consecutive paragraphs of this same style (list items). */
    val contextual: Boolean = false,
)

/** Page size and margins in points. Defaults: A4 with 1" margins. */
data class PageSetup(val wPt: Float = 595.3f, val hPt: Float = 841.9f, val left: Float = 72f, val right: Float = 72f, val top: Float = 72f, val bottom: Float = 72f,
                     /** Newspaper columns (1–4) and the gap between them, in points. */
                     val cols: Int = 1, val colGap: Float = 36f,
                     /** Line numbers in the margin (every line, restarting each page in print). */
                     val lineNumbers: Boolean = false) {
    val textWidth get() = (wPt - left - right).coerceAtLeast(72f)

    /**
     * The same page with values a renderer can use: files can hold a 0 or a mile-wide page, margins bigger than the page or a column gap
     * wider than the text. Sizes stay within 1–60 inches, margins leave at least an inch of text, the gap at most a third of it.
     */
    fun sane(): PageSetup {
        fun ok(v: Float, d: Float, lo: Float, hi: Float) = if (v.isNaN() || v.isInfinite()) d else v.coerceIn(lo, hi)
        val w = ok(wPt, 595.3f, 72f, 4320f); val h = ok(hPt, 841.9f, 72f, 4320f)
        var l = ok(left, 72f, 0f, w); var r = ok(right, 72f, 0f, w)
        if (w - l - r < 72f) { val k = ((w - 72f) / (l + r).coerceAtLeast(1f)).coerceIn(0f, 1f); l *= k; r *= k }
        var t = ok(top, 72f, 0f, h); var b = ok(bottom, 72f, 0f, h)
        if (h - t - b < 72f) { val k = ((h - 72f) / (t + b).coerceAtLeast(1f)).coerceIn(0f, 1f); t *= k; b *= k }
        val c = cols.coerceIn(1, 4)
        val gap = ok(colGap, 36f, 0f, (w - l - r) / 3f)
        val s = PageSetup(w, h, l, r, t, b, c, gap, lineNumbers)
        return if (s == this) this else s
    }
}

/**
 * The looks of a document: one per style id of the file ([byId], so "Subtitle" or "Intense Quote" keep their own look) and one per
 * app paragraph style ([byStyle], used for paragraphs without a known style id and for paragraphs whose style was changed in the app).
 */
class DocLooks(val byStyle: Map<PStyle, Look>, val byId: Map<String, Look> = emptyMap(), val page: PageSetup = PageSetup()) {
    val body: Look get() = byStyle[PStyle.BODY] ?: Look()
    fun of(p: Para): Look = p.styleId?.let { byId[it] } ?: byStyle[p.style] ?: body

    companion object {
        /** A modern Word document (Calibri 11, blue Calibri Light headings): used for new, .txt and .md files. */
        val Default = DocLooks(mapOf(
            PStyle.BODY to Look(),
            PStyle.TITLE to Look(font = "Calibri Light", sizePt = 28f, after = 0f, line = 1f),
            PStyle.H1 to Look(font = "Calibri Light", sizePt = 16f, color = 0xFF2F5496.toInt(), before = 12f, after = 0f),
            PStyle.H2 to Look(font = "Calibri Light", sizePt = 13f, color = 0xFF2F5496.toInt(), before = 2f, after = 0f),
            PStyle.H3 to Look(font = "Calibri Light", sizePt = 12f, color = 0xFF1F3763.toInt(), before = 2f, after = 0f),
            PStyle.SUBTITLE to Look(sizePt = 11f, color = 0xFF5A5A5A.toInt(), after = 8f),
            PStyle.H4 to Look(font = "Calibri Light", italic = true, color = 0xFF2F5496.toInt(), before = 2f, after = 0f),
            PStyle.CODE to Look(font = "Consolas", sizePt = 10f, after = 0f, line = 1f),
            PStyle.QUOTE to Look(italic = true, color = 0xFF404040.toInt(), before = 10f, after = 8f),
            PStyle.BULLET to Look(after = 0f), PStyle.NUMBER to Look(after = 0f),
            PStyle.H5 to Look(font = "Calibri Light", sizePt = 11f, italic = true, color = 0xFF2F5496.toInt(), before = 2f, after = 0f),
            PStyle.H6 to Look(font = "Calibri Light", sizePt = 11f, color = 0xFF595959.toInt(), before = 2f, after = 0f),
        ))

        /** Font family names that are drawn with a serif or monospace face (devices rarely have the exact font). */
        private val serif = listOf("times", "cambria", "georgia", "garamond", "book antiqua", "palatino", "serif", "baskerville", "bodoni", "century",
            "constantia", "minion", "caslon", "didot", "liberation serif", "dejavu serif", "noto serif", "source serif", "libre baskerville", "merriweather", "lora", "pt serif", "droid serif", "tinos")
        private val mono = listOf("courier", "consolas", "menlo", "monaco", "mono", "lucida console", "source code", "inconsolata", "fira code", "cousine")
        /** 0 sans-serif, 1 serif, 2 monospace. */
        fun family(name: String?): Int {
            val n = name?.lowercase() ?: return 0
            return when { mono.any { n.contains(it) } -> 2; serif.any { n.contains(it) } -> 1; else -> 0 }
        }
        /** Light weights ("Calibri Light", "Segoe UI Light") are drawn lighter. */
        fun isLight(name: String?) = name?.lowercase()?.let { it.contains("light") || it.contains("thin") } == true
    }
}
