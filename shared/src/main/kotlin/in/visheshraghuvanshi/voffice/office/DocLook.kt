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

/**
 * Reads the looks of a .docx: theme fonts (major / minor), document defaults, the style tree (basedOn chains) and the page from the
 * section properties. Run and paragraph properties are applied in Word's order: defaults, then each style from the root of its chain.
 */
internal class DocxLooks(private val z: Map<String, ByteArray>) {
    private fun xml(name: String) = z[name]?.let { runCatching { parseXml(it) }.getOrNull() }
    private val styles = xml("word/styles.xml")
    private val theme = xml("word/theme/theme1.xml")
    private val major = theme?.all("a:majorFont")?.firstOrNull()?.child("a:latin")?.attr("typeface")?.takeIf { it.isNotBlank() } ?: "Calibri Light"
    private val minor = theme?.all("a:minorFont")?.firstOrNull()?.child("a:latin")?.attr("typeface")?.takeIf { it.isNotBlank() } ?: "Calibri"
    private val byId = styles?.kids("w:style")?.filter { it.attr("w:type") == "paragraph" }?.associateBy { it.attr("w:styleId") ?: "" } ?: emptyMap()
    val defaultId: String? = byId.values.firstOrNull { it.attr("w:default") == "1" || it.attr("w:default") == "true" }?.attr("w:styleId") ?: byId.keys.firstOrNull { it == "Normal" }

    private fun on(n: Node?): Boolean? = n?.let { val v = it.attr("w:val"); v == null || (v != "0" && v != "false" && v != "none") }

    /** A run font from w:rFonts: the Latin face, or the theme's major / minor font. */
    fun font(rFonts: Node?): String? {
        rFonts ?: return null
        rFonts.attr("w:ascii")?.let { return it }
        rFonts.attr("w:hAnsi")?.let { return it }
        val t = rFonts.attr("w:asciiTheme") ?: rFonts.attr("w:hAnsiTheme") ?: return null
        return if (t.startsWith("major")) major else minor
    }

    fun color(n: Node?): Int? = n?.attr("w:val")?.takeIf { it != "auto" && it.length == 6 }?.let { runCatching { (0xFF000000 or it.toLong(16)).toInt() }.getOrNull() }

    /** Applies a w:rPr to a look. */
    fun applyRun(l: Look, r: Node?): Look {
        r ?: return l
        var x = l
        font(r.child("w:rFonts"))?.let { x = x.copy(font = it) }
        r.child("w:sz")?.attr("w:val")?.toFloatOrNull()?.let { x = x.copy(sizePt = it / 2f) }
        r.child("w:color")?.let { c -> x = x.copy(color = color(c) ?: 0) }
        on(r.child("w:b"))?.let { x = x.copy(bold = it) }
        on(r.child("w:i"))?.let { x = x.copy(italic = it) }
        return x
    }

    /** Applies a w:pPr to a look (spacing in twentieths of a point; line in 240ths of a line when the rule is auto). */
    fun applyPara(l: Look, p: Node?): Look {
        p ?: return l
        var x = l
        p.child("w:spacing")?.let { sp ->
            sp.attr("w:before")?.toFloatOrNull()?.let { x = x.copy(before = it / 20f) }
            sp.attr("w:after")?.toFloatOrNull()?.let { x = x.copy(after = it / 20f) }
            val line = sp.attr("w:line")?.toFloatOrNull()
            if (line != null) x = when (sp.attr("w:lineRule")) {
                "exact", "atLeast" -> x.copy(line = ((line / 20f) / (x.sizePt * 1.17f)).coerceIn(0.8f, 3f))
                else -> x.copy(line = (line / 240f).coerceIn(0.8f, 3f))
            }
        }
        p.child("w:jc")?.attr("w:val")?.let { x = x.copy(align = jc(it)) }
        p.child("w:pBdr")?.child("w:bottom")?.let { b -> if (b.attr("w:val") != "nil" && b.attr("w:val") != "none") x = x.copy(ruleBelow = b.attr("w:color")?.takeIf { it.length == 6 }?.let { runCatching { (0xFF000000 or it.toLong(16)).toInt() }.getOrNull() } ?: 0xFF000000.toInt()) }
        if (p.child("w:contextualSpacing") != null) x = x.copy(contextual = on(p.child("w:contextualSpacing")) == true)
        return x
    }

    fun jc(v: String) = when (v) { "center" -> 1; "right", "end" -> 2; "both", "distribute" -> 3; else -> 0 }

    private val base: Look = run {
        val d = styles?.child("w:docDefaults")
        // Word's built-in defaults when the file has none: 10 pt Times-like text, no spacing.
        var l = Look(font = minor, sizePt = 10f, after = 0f, line = 1f)
        l = applyRun(l, d?.child("w:rPrDefault")?.child("w:rPr"))
        applyPara(l, d?.child("w:pPrDefault")?.child("w:pPr"))
    }

    private val cache = HashMap<String, Look>()
    /** The look of a paragraph style, following basedOn to the root. */
    fun look(id: String?): Look {
        val key = id ?: defaultId ?: return base
        cache[key]?.let { return it }
        val chain = ArrayList<Node>(); var cur = byId[key]; var guard = 0
        while (cur != null && guard++ < 20) { chain.add(0, cur); cur = cur.child("w:basedOn")?.attr("w:val")?.let { byId[it] } }
        if (chain.isEmpty() && key != defaultId) return look(defaultId)
        var l = base
        for (st in chain) { l = applyPara(l, st.child("w:pPr")); l = applyRun(l, st.child("w:rPr")) }
        return l.also { cache[key] = it }
    }

    val page: PageSetup = run {
        val sect = xml("word/document.xml")?.all("w:sectPr")?.lastOrNull()
        fun tw(n: Node?, a: String) = n?.attr(a)?.toFloatOrNull()?.div(20f)
        val sz = sect?.child("w:pgSz"); val mar = sect?.child("w:pgMar")
        val d = PageSetup()
        val cols = sect?.child("w:cols")
        PageSetup(tw(sz, "w:w") ?: d.wPt, tw(sz, "w:h") ?: d.hPt, tw(mar, "w:left") ?: d.left, tw(mar, "w:right") ?: d.right, tw(mar, "w:top") ?: d.top, tw(mar, "w:bottom") ?: d.bottom,
            cols?.attr("w:num")?.toIntOrNull()?.coerceIn(1, 4) ?: 1, tw(cols, "w:space") ?: d.colGap).sane()
    }

    private val charById = styles?.kids("w:style")?.filter { it.attr("w:type") == "character" }?.associateBy { it.attr("w:styleId") ?: "" } ?: emptyMap()

    /** Effective run formatting from a character style chain and direct w:rPr (null = not set, the paragraph style decides). */
    class RunFmt(val bold: Boolean?, val italic: Boolean?, val size: Float?, val color: Int?, val font: String?)
    fun charLook(styleId: String?, direct: Node?): RunFmt {
        val chain = ArrayList<Node>(); var cur = styleId?.let { charById[it] }; var guard = 0
        while (cur != null && guard++ < 10) { chain.add(0, cur); cur = cur.child("w:basedOn")?.attr("w:val")?.let { charById[it] } }
        var b: Boolean? = null; var i: Boolean? = null; var sz: Float? = null; var col: Int? = null; var f: String? = null
        for (r in chain.mapNotNull { it.child("w:rPr") } + listOfNotNull(direct)) {
            on(r.child("w:b"))?.let { b = it }; on(r.child("w:i"))?.let { i = it }
            r.child("w:sz")?.attr("w:val")?.toFloatOrNull()?.let { sz = it / 2f }
            r.child("w:color")?.let { c -> color(c)?.let { col = it } }
            font(r.child("w:rFonts"))?.let { f = it }
        }
        return RunFmt(b, i, sz, col, f)
    }

    /** Looks for every paragraph style of the file plus the app styles mapped to the file's standard ones. */
    fun looks(idOf: (PStyle) -> String?): DocLooks {
        val ids = byId.keys.associateWith { look(it) }
        val std = PStyle.entries.associateWith { s -> idOf(s)?.let { id -> ids[id] } ?: DocLooks.Default.byStyle[s]!!.let { d -> if (s == PStyle.BODY) look(null) else d } }
        return DocLooks(std, ids, page)
    }

    /** The file's style id for an app style: by the conventional ids and names Word and LibreOffice use. */
    fun idFor(s: PStyle): String? {
        fun find(vararg names: String) = byId.entries.firstOrNull { (id, n) -> names.any { it.equals(id, true) || it.equals(n.child("w:name")?.attr("w:val"), true) } }?.key
        return when (s) {
            PStyle.BODY -> defaultId; PStyle.TITLE -> find("Title"); PStyle.H1 -> find("Heading1", "heading 1"); PStyle.H2 -> find("Heading2", "heading 2")
            PStyle.H3 -> find("Heading3", "heading 3"); PStyle.QUOTE -> find("Quote"); PStyle.SUBTITLE -> find("Subtitle"); PStyle.H4 -> find("Heading4", "heading 4")
            PStyle.H5 -> find("Heading5", "heading 5"); PStyle.H6 -> find("Heading6", "heading 6")
            PStyle.CODE -> find("HTMLPreformatted", "HTML Preformatted", "SourceCode", "Source Code", "Code"); PStyle.BULLET -> find("ListBullet", "List Bullet", "ListParagraph", "List Paragraph")
            PStyle.NUMBER -> find("ListNumber", "List Number", "ListParagraph", "List Paragraph")
        }
    }
}

/**
 * Reads the looks of an OpenDocument text: the default paragraph style, named and automatic paragraph styles along their parent
 * chain (font through the font-face declarations, size in points or percent of the parent, colour, weight, slant, margins,
 * line height, alignment, a bottom border) and the page layout of the Standard master page.
 */
internal class OdtLooks(z: Map<String, ByteArray>, content: Node) {
    private val styles = z["styles.xml"]?.let { runCatching { parseXml(it) }.getOrNull() }
    private val roots = listOfNotNull(styles, content)
    private val faces = HashMap<String, String>().also { m -> for (r in roots) for (f in r.all("style:font-face")) { val n = f.attr("style:name") ?: continue; m[n] = (f.attr("svg:font-family") ?: n).trim('\'', '"').ifBlank { n } } }
    private val byName = HashMap<String, Node>().also { m -> for (r in roots) for (s in r.all("style:style")) if (s.attr("style:family") == "paragraph") s.attr("style:name")?.let { m[it] = s } }

    private fun color(v: String?): Int? = v?.takeIf { it.startsWith("#") && it.length == 7 }?.let { runCatching { (0xFF000000 or it.drop(1).toLong(16)).toInt() }.getOrNull() }

    private fun apply(l0: Look, st: Node?): Look {
        st ?: return l0
        var l = l0
        st.child("style:text-properties")?.let { t ->
            (t.attr("style:font-name")?.let { faces[it] ?: it } ?: t.attr("fo:font-family")?.trim('\'', '"'))?.let { l = l.copy(font = it) }
            t.attr("fo:font-size")?.let { v -> (if (v.endsWith("%")) v.dropLast(1).toFloatOrNull()?.let { l.sizePt * it / 100f } else Odf.pt(v))?.let { l = l.copy(sizePt = it) } }
            t.attr("fo:color")?.let { c -> color(c)?.let { l = l.copy(color = it) } }
            t.attr("fo:font-weight")?.let { l = l.copy(bold = it == "bold" || (it.toIntOrNull() ?: 0) >= 600) }
            t.attr("fo:font-style")?.let { l = l.copy(italic = it == "italic" || it == "oblique") }
        }
        st.child("style:paragraph-properties")?.let { p ->
            Odf.pt(p.attr("fo:margin-top"))?.let { l = l.copy(before = it) }
            Odf.pt(p.attr("fo:margin-bottom"))?.let { l = l.copy(after = it) }
            p.attr("fo:line-height")?.let { v -> if (v.endsWith("%")) v.dropLast(1).toFloatOrNull()?.let { l = l.copy(line = (it / 100f).coerceIn(0.8f, 3f)) } }
            p.attr("fo:text-align")?.let { l = l.copy(align = when (it) { "center" -> 1; "end", "right" -> 2; "justify" -> 3; else -> 0 }) }
            p.attr("fo:border-bottom")?.let { b -> l = l.copy(ruleBelow = if (b == "none") 0 else color(b.split(' ').lastOrNull()) ?: 0xFF000000.toInt()) }
            p.attr("style:contextual-spacing")?.let { l = l.copy(contextual = it == "true") }
        }
        return l
    }

    private val base: Look = apply(Look(font = "Liberation Serif", sizePt = 12f, after = 0f, line = 1f),
        roots.firstNotNullOfOrNull { r -> r.all("style:default-style").firstOrNull { it.attr("style:family") == "paragraph" } })

    private val cache = HashMap<String, Look>()
    fun look(name: String?): Look {
        val key = name ?: return look("Standard").takeIf { byName.containsKey("Standard") } ?: base
        cache[key]?.let { return it }
        val chain = ArrayList<Node>(); var cur = byName[key]; var guard = 0
        while (cur != null && guard++ < 20) { chain.add(0, cur); cur = byName[cur.attr("style:parent-style-name") ?: ""] }
        var l = base; for (st in chain) l = apply(l, st)
        return l.also { cache[key] = it }
    }

    /** The left indent and first-line indent (points) of a paragraph style, from it or the nearest parent that sets them. */
    fun indents(name: String?): Pair<Float, Float> {
        var left: Float? = null; var first: Float? = null
        var cur = name?.let { byName[it] }; var guard = 0
        while (cur != null && guard++ < 20 && (left == null || first == null)) {
            cur.child("style:paragraph-properties")?.let { pp ->
                if (left == null) left = Odf.pt(pp.attr("fo:margin-left")); if (first == null) first = Odf.pt(pp.attr("fo:text-indent"))
            }
            cur = byName[cur.attr("style:parent-style-name") ?: ""]
        }
        return (left ?: 0f).coerceIn(0f, 400f) to (first ?: 0f).coerceIn(-200f, 400f)
    }

    /** True when the style (or a parent) starts a new page. */
    fun breaksBefore(name: String?): Boolean {
        var cur = name?.let { byName[it] }; var guard = 0
        while (cur != null && guard++ < 20) {
            cur.child("style:paragraph-properties")?.attr("fo:break-before")?.let { return it == "page" }
            cur = byName[cur.attr("style:parent-style-name") ?: ""]
        }
        return false
    }

    val page: PageSetup = run {
        val masters = roots.flatMap { it.all("style:master-page").toList() }
        val layoutName = (masters.firstOrNull { it.attr("style:name") == "Standard" } ?: masters.firstOrNull())?.attr("style:page-layout-name")
        val props = roots.flatMap { it.all("style:page-layout").toList() }.firstOrNull { it.attr("style:name") == layoutName }?.child("style:page-layout-properties")
        val d = PageSetup()
        PageSetup(Odf.pt(props?.attr("fo:page-width")) ?: d.wPt, Odf.pt(props?.attr("fo:page-height")) ?: d.hPt, Odf.pt(props?.attr("fo:margin-left")) ?: d.left,
            Odf.pt(props?.attr("fo:margin-right")) ?: d.right, Odf.pt(props?.attr("fo:margin-top")) ?: d.top, Odf.pt(props?.attr("fo:margin-bottom")) ?: d.bottom,
            props?.child("style:columns")?.attr("fo:column-count")?.toIntOrNull()?.coerceIn(1, 4) ?: 1, Odf.pt(props?.child("style:columns")?.attr("fo:column-gap")) ?: d.colGap).sane()
    }

    fun looks(): DocLooks {
        fun named(vararg n: String) = n.firstOrNull { byName.containsKey(it) }?.let { look(it) }
        val std = mapOf(
            PStyle.BODY to (named("Standard", "Text_20_body") ?: base),
            PStyle.TITLE to (named("Title") ?: DocLooks.Default.byStyle[PStyle.TITLE]!!), PStyle.H1 to (named("Heading_20_1") ?: DocLooks.Default.byStyle[PStyle.H1]!!),
            PStyle.H2 to (named("Heading_20_2") ?: DocLooks.Default.byStyle[PStyle.H2]!!), PStyle.H3 to (named("Heading_20_3") ?: DocLooks.Default.byStyle[PStyle.H3]!!),
            PStyle.QUOTE to (named("Quotations", "Quote") ?: DocLooks.Default.byStyle[PStyle.QUOTE]!!),
            PStyle.SUBTITLE to (named("Subtitle") ?: DocLooks.Default.byStyle[PStyle.SUBTITLE]!!), PStyle.H4 to (named("Heading_20_4") ?: DocLooks.Default.byStyle[PStyle.H4]!!),
            PStyle.H5 to (named("Heading_20_5") ?: DocLooks.Default.byStyle[PStyle.H5]!!), PStyle.H6 to (named("Heading_20_6") ?: DocLooks.Default.byStyle[PStyle.H6]!!),
            PStyle.CODE to (named("Preformatted_20_Text", "Source_20_Text") ?: DocLooks.Default.byStyle[PStyle.CODE]!!),
            PStyle.BULLET to (named("List_20_Bullet", "List_20_Paragraph", "List") ?: named("Standard") ?: base),
            PStyle.NUMBER to (named("List_20_Number", "Numbering_20_1", "List_20_Paragraph", "List") ?: named("Standard") ?: base),
        )
        return DocLooks(std, byName.keys.associateWith { look(it) }, page)
    }
}
