package `in`.visheshraghuvanshi.voffice.office

/**
 * How a paragraph style looks in a particular document: its font family name, size, colour (ARGB, 0 = automatic, i.e. black on the
 * page), weight and slant, space before and after (points), line spacing (multiple of single), alignment (-1 = the paragraph's own,
 * 0 left, 1 centre, 2 right, 3 justify) and an optional rule under the paragraph (its colour, 0 = none; Word's Title style has one).
 *
 * These are model types (the observable document holds them); the resolution logic — which generic face a font name
 * is drawn with, light weights, sane page geometry — is in the Rust core (`office_more.rs`). [DocLooks.Default] is
 * content data and stays here, so creating a document never needs the native library; the Rust codecs carry the
 * same table as `Looks::default_looks`.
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
    // A derived accessor of the model, read in render loops; the same formula is PageSetup::text_width in Rust.
    val textWidth get() = (wPt - left - right).coerceAtLeast(72f)

    /**
     * The same page with values a renderer can use: files can hold a 0 or a mile-wide page, margins bigger than the page or a column gap
     * wider than the text. Sizes stay within 1–60 inches, margins leave at least an inch of text, the gap at most a third of it.
     */
    fun sane(): PageSetup {
        val s = documents.core.pageSetupSane(documents.core.DocPage(wPt, hPt, left, right, top, bottom, cols, colGap, lineNumbers))
        val out = PageSetup(s.w, s.h, s.left, s.right, s.top, s.bottom, s.cols, s.colGap, s.lineNumbers)
        return if (out == this) this else out
    }
}

/**
 * The looks of a document: one per style id of the file ([byId], so "Subtitle" or "Intense Quote" keep their own look) and one per
 * app paragraph style ([byStyle], used for paragraphs without a known style id and for paragraphs whose style was changed in the app).
 */
class DocLooks(val byStyle: Map<PStyle, Look>, val byId: Map<String, Look> = emptyMap(), val page: PageSetup = PageSetup()) {
    val body: Look get() = byStyle[PStyle.BODY] ?: Look()
    // Map lookups over the observable model (the Rust Looks::of is the same rule over the plain model).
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

        /** 0 sans-serif, 1 serif, 2 monospace: the generic face a font family name is drawn with. */
        fun family(name: String?): Int = documents.core.docFontFamily(name)
        /** Light weights ("Calibri Light", "Segoe UI Light") are drawn lighter. */
        fun isLight(name: String?): Boolean = documents.core.docFontIsLight(name)
    }
}
