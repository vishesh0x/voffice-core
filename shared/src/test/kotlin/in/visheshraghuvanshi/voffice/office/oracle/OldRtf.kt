package `in`.visheshraghuvanshi.voffice.office.oracle

import `in`.visheshraghuvanshi.voffice.office.*

/** The old Kotlin RTF codec, kept as the reference for the Rust port. Rich Text Format reader/writer: paragraphs, character formatting (font, size, colour, highlight, strike, super/subscript, links), alignment, unicode escapes. */
object OldRtf {
    private val skipDest = setOf("fonttbl", "colortbl", "stylesheet", "info", "pict", "header", "footer", "headerl", "headerr", "footerl", "footerr", "footnote",
        "generator", "listtable", "listoverridetable", "rsidtbl", "revtbl", "themedata", "colorschememapping", "datastore", "xmlnstbl", "latentstyles", "fldinst", "object")

    private data class St(var b: Boolean = false, var i: Boolean = false, var u: Boolean = false, var skip: Boolean = false, var uc: Int = 1, var fs: Int = 0,
                          var listText: Boolean = false, var f: Int = -1, var cf: Int = 0, var strike: Boolean = false, var pict: Boolean = false,
                          var hl: Int = 0, var va: Int = 0, var link: String? = null, var inst: Boolean = false)

    /** Font names by number from {\fonttbl ...}: control words and nested groups (panose, alt names) removed. */
    private fun fontTable(src: String): Map<Int, String> {
        val start = src.indexOf("{\\fonttbl"); if (start < 0) return emptyMap()
        var depth = 0; var end = start
        while (end < src.length) { if (src[end] == '{') depth++ else if (src[end] == '}') { depth--; if (depth == 0) break }; end++ }
        val out = HashMap<Int, String>()
        Regex("\\{\\\\f(\\d+)([^;]*);").findAll(src.substring(start + 9, end)).forEach { m ->
            val name = m.groupValues[2].replace(Regex("\\{[^}]*\\}"), "").replace(Regex("\\\\[a-z*]+-?\\d*\\s?"), "").trim()
            if (name.isNotEmpty()) out[m.groupValues[1].toInt()] = name
        }
        return out
    }

    /** Colours from {\colortbl;\red..\green..\blue..;...}: index 0 is "automatic" (0). */
    private fun colorTable(src: String): List<Int> {
        val start = src.indexOf("{\\colortbl"); if (start < 0) return listOf(0)
        val end = src.indexOf('}', start); if (end < 0) return listOf(0)
        return src.substring(start + 10, end).split(';').dropLast(1).map { e ->
            fun c(n: String) = Regex("\\\\$n(\\d+)").find(e)?.groupValues?.get(1)?.toInt() ?: -1
            if (c("red") < 0) 0 else (0xFF shl 24) or (c("red") shl 16) or (c("green") shl 8) or c("blue")
        }
    }

    fun read(src: String): DocModel {
        if (!src.trimStart().startsWith("{\\rtf")) throw java.io.IOException("Not an RTF file")
        val paras = ArrayList<Para>(); var runs = ArrayList<Run>(); val sb = StringBuilder()
        val fonts = fontTable(src); val colors = colorTable(src)
        val deff = Regex("\\\\deff(\\d+)").find(src.take(400))?.groupValues?.get(1)?.toInt() ?: 0
        // Page and paragraph layout (twips -> points).
        fun tw(word: String) = Regex("\\\\$word(-?\\d+)").find(src)?.groupValues?.get(1)?.toFloat()?.div(20f)
        val page = PageSetup().let { d -> PageSetup(tw("paperw") ?: d.wPt, tw("paperh") ?: d.hPt, tw("margl") ?: d.left, tw("margr") ?: d.right, tw("margt") ?: d.top, tw("margb") ?: d.bottom) }
        var sb0: Float? = null; var sa0: Float? = null; var sl0: Float? = null; var li0 = 0f; var fi0 = 0f; var pageNext = false
        val stack = ArrayList<St>(); var cur = St(); var align = 0; var maxFs = 0
        // Pictures: {\pict\pngblip|\jpegblip \picwgoalN <hex>} become picture blocks after their paragraph (EMF/WMF cannot be drawn).
        val pictHex = StringBuilder(); var pictKind = ""; var pictW = 0f; var pictScale = 100f; var pictDepth = -1; val pendingPics = ArrayList<ImageBlock>()
        // A list label (\listtext / \pntext: "•", "1.") is not text: it only says the paragraph is a bulleted or numbered item.
        var listLabel = StringBuilder(); var listKind: PStyle? = null
        // Tables: paragraphs marked \intbl collect into cells (\cell) and rows (\row); the grid becomes one table block.
        var inTbl = false; val cell = StringBuilder(); var rowCells = ArrayList<String>(); val tableRows = ArrayList<List<String>>()
        // Each row's \cellx right edges (column widths) and whether any cell border is a visible line (\clbrdrX then a \brdr style).
        val rowEdges = ArrayList<Int>(); var tableEdges: List<Int>? = null; var cellBorder = false; var tableLines = false
        fun flush() {
            if (sb.isNotEmpty()) {
                // Runs.norm is Rust now and Rust strings hold no lone surrogate (the Rust reader puts
                // U+FFFD there, as DocDump compares); do the same here so the oracle can still run.
                val text = buildString(sb.length) {
                    var k = 0
                    while (k < sb.length) {
                        val c = sb[k]
                        if (c.isHighSurrogate() && k + 1 < sb.length && sb[k + 1].isLowSurrogate()) { append(c); append(sb[k + 1]); k += 2; continue }
                        append(if (c.isSurrogate()) '\uFFFD' else c); k++
                    }
                }
                runs += Run(text, cur.b, cur.i, cur.u, size = if (cur.fs > 0) cur.fs / 2f else 0f, color = colors.getOrElse(cur.cf) { 0 },
                    font = fonts[if (cur.f >= 0) cur.f else deff], strike = cur.strike, hl = colors.getOrElse(cur.hl) { 0 }, va = cur.va, link = cur.link)
                sb.clear()
            }
        }
        fun emitTable() {
            if (tableRows.isEmpty()) return
            val cols = tableRows.maxOf { it.size }
            val widths = tableEdges?.takeIf { it.size == cols }?.let { e -> e.mapIndexed { i, x -> (x - if (i == 0) 0 else e[i - 1]).toFloat() } }?.takeIf { w -> w.all { it > 0f } }
            paras += Para().also { it.table = TableData(tableRows.map { r -> r + List(cols - r.size) { "" } }, tableLines, widths) }
            tableRows.clear(); tableEdges = null; tableLines = false
        }
        fun takeCellText() { flush(); if (cell.isNotEmpty()) cell.append('\n'); cell.append(Runs.plain(runs).trim()); runs = ArrayList(); maxFs = 0 }
        fun endPara() {
            if (inTbl) { takeCellText(); return }
            emitTable()
            flush()
            val n = Runs.norm(runs)
            val style = listKind ?: when { maxFs >= 44 -> PStyle.TITLE; maxFs >= 36 -> PStyle.H1; maxFs >= 30 -> PStyle.H2; else -> PStyle.BODY }
            if (n.isNotEmpty() || pendingPics.isEmpty())
                paras += Para(style, n).also { it.align = align; it.before = sb0; it.after = sa0; it.line = sl0; it.indent = li0; it.firstLine = fi0; if (pageNext) { it.pageBreak = true; pageNext = false } }
            for (im in pendingPics) paras += Para().also { it.image = im; it.align = align }
            pendingPics.clear()
            runs = ArrayList(); maxFs = 0; listKind = null
        }
        // Fields: {\field{\*\fldinst HYPERLINK "url"}{\fldrslt text}} — the instruction is kept aside, the result is the linked text.
        val inst = StringBuilder()
        fun put(s: String) {
            if (cur.inst) { inst.append(s); return }
            if (cur.listText) { listLabel.append(s); return }
            if (!cur.skip) { sb.append(s); if (s.isNotBlank()) maxFs = maxOf(maxFs, cur.fs) }
        }
        var k = 0; val n = src.length
        while (k < n) {
            val ch = src[k]
            when (ch) {
                '{' -> { stack += cur.copy(); k++ }
                '}' -> {
                    if (cur.pict && (stack.isEmpty() || !stack.last().pict)) {   // end of a picture group
                        if (pictKind == "png" || pictKind == "jpeg") {
                            val hex = pictHex; val bytes = ByteArray(hex.length / 2) { k -> ((Character.digit(hex[2 * k], 16) shl 4) or Character.digit(hex[2 * k + 1], 16)).toByte() }
                            runCatching { ImageBlock.from(bytes, if (pictW > 0f) (pictW * pictScale / 100f / page.textWidth).coerceIn(0.1f, 1f) else 0.6f) }.getOrNull()?.let { pendingPics += it }
                        }
                        pictHex.clear(); pictKind = ""; pictW = 0f; pictScale = 100f; pictDepth = -1
                    }
                    if (cur.listText && (stack.isEmpty() || !stack.last().listText)) {   // end of the label group
                        listKind = if (listLabel.any { it.isDigit() || it.isLetter() }) PStyle.NUMBER else PStyle.BULLET
                        listLabel = StringBuilder()
                    } else flush()
                    if (stack.isNotEmpty()) cur = stack.removeAt(stack.lastIndex); k++
                }
                '\r', '\n' -> k++
                '\\' -> {
                    k++; if (k >= n) break
                    val c = src[k]
                    when {
                        c == '\\' || c == '{' || c == '}' -> { put(c.toString()); k++ }
                        c == '\'' -> { val h = src.substring(k + 1, minOf(k + 3, n)).toIntOrNull(16); if (h != null) put(String(byteArrayOf(h.toByte()), charset("windows-1252"))); k += 3 }
                        c == '~' -> { put(" "); k++ }
                        c == '*' -> { cur.skip = true; k++ }
                        c == '-' || c == '_' || c == '|' || c == ':' -> k++
                        c.isLetter() -> {
                            var e = k; while (e < n && src[e].isLetter()) e++
                            val word = src.substring(k, e)
                            var neg = false; if (e < n && src[e] == '-') { neg = true; e++ }
                            val ds = e; while (e < n && src[e].isDigit()) e++
                            val num = if (e > ds) src.substring(ds, e).toInt() * (if (neg) -1 else 1) else null
                            if (e < n && src[e] == ' ') e++
                            k = e
                            when (word) {
                                "par", "sect" -> if (!cur.skip && !cur.listText) endPara()
                                "pard" -> { align = 0; sb0 = null; sa0 = null; sl0 = null; li0 = 0f; fi0 = 0f; if (!cur.listText) inTbl = false }
                                "sb" -> if (!cur.listText) sb0 = (num ?: 0) / 20f
                                "sa" -> if (!cur.listText) sa0 = (num ?: 0) / 20f
                                "sl" -> if (!cur.listText) sl0 = num?.takeIf { it > 0 }?.let { (it / 240f).coerceIn(0.8f, 3f) }
                                "li" -> if (!cur.listText) li0 = (num ?: 0) / 20f
                                "fi" -> if (!cur.listText) fi0 = (num ?: 0) / 20f
                                "page" -> if (!cur.skip) pageNext = true
                                "pagebb" -> if (!cur.listText) pageNext = true
                                "pict" -> { cur.pict = true; cur.skip = true; pictHex.clear(); pictKind = ""; pictW = 0f; pictScale = 100f; pictDepth = stack.size }
                                "picscalex" -> if (cur.pict) pictScale = (num ?: 100).toFloat()
                                "pngblip" -> if (cur.pict) pictKind = "png"
                                "jpegblip" -> if (cur.pict) pictKind = "jpeg"
                                "emfblip", "wmetafile" -> if (cur.pict) pictKind = "meta"
                                "picwgoal" -> if (cur.pict) pictW = (num ?: 0) / 20f
                                "f" -> { flush(); cur.f = num ?: deff }
                                "cf" -> { flush(); cur.cf = num ?: 0 }
                                "strike" -> { flush(); cur.strike = num != 0 }
                                "highlight", "cb", "chcbpat" -> { flush(); cur.hl = num ?: 0 }
                                "super" -> { flush(); cur.va = 1 }; "sub" -> { flush(); cur.va = 2 }; "nosupersub" -> { flush(); cur.va = 0 }
                                "up" -> { flush(); cur.va = if ((num ?: 6) > 0) 1 else 0 }; "dn" -> { flush(); cur.va = if ((num ?: 6) > 0) 2 else 0 }
                                "fldinst" -> { cur.inst = true; cur.skip = true; inst.clear() }
                                "fldrslt" -> { flush(); cur.link = Regex("HYPERLINK\\s+(?:\\\\l\\s+)?\"([^\"]+)\"").find(inst)?.groupValues?.get(1)?.let { u -> if (inst.contains("\\l ")) "#$u" else u } }
                                "listtext", "pntext" -> { cur.listText = true; listLabel = StringBuilder() }
                                "intbl" -> inTbl = true
                                "trowd" -> { rowEdges.clear(); cellBorder = false }
                                "cellx" -> { rowEdges += num ?: 0; if (tableEdges == null || tableEdges!!.size < rowEdges.size) tableEdges = rowEdges.toList() }
                                "clbrdrt", "clbrdrl", "clbrdrb", "clbrdrr" -> cellBorder = true
                                "brdrs", "brdrth", "brdrdb", "brdrdot", "brdrdash", "brdrsh", "brdrtriple", "brdrhair" -> if (cellBorder) { tableLines = true; cellBorder = false }
                                "brdrnone", "brdrnil" -> cellBorder = false
                                "cell" -> if (!cur.skip) { takeCellText(); rowCells += cell.toString(); cell.clear() }
                                "row" -> if (!cur.skip) { if (rowCells.isNotEmpty()) tableRows += rowCells; rowCells = ArrayList(); inTbl = false }
                                "line" -> put(" "); "tab" -> put("\t")
                                "b" -> { flush(); cur.b = num != 0 }; "i" -> { flush(); cur.i = num != 0 }
                                "ul" -> { flush(); cur.u = num != 0 }; "ulnone" -> { flush(); cur.u = false }
                                "plain" -> { flush(); cur.b = false; cur.i = false; cur.u = false; cur.f = deff; cur.fs = 24; cur.cf = 0; cur.strike = false; cur.hl = 0; cur.va = 0 }
                                "qc" -> align = 1; "qr" -> align = 2; "qj" -> align = 3; "ql" -> align = 0
                                "fs" -> cur.fs = num ?: 0; "uc" -> cur.uc = num ?: 1
                                "emdash" -> put("—"); "endash" -> put("–"); "bullet" -> put("•"); "lquote" -> put("‘"); "rquote" -> put("’"); "ldblquote" -> put("“"); "rdblquote" -> put("”")
                                "u" -> {
                                    val code = (num ?: 63).let { if (it < 0) it + 65536 else it }
                                    put(code.toChar().toString())
                                    repeat(cur.uc) { if (k < n) { if (src.startsWith("\\'", k)) k += 4 else k++ } }
                                }
                                else -> if (word in skipDest) cur.skip = true
                            }
                        }
                        else -> k++
                    }
                }
                // Hex data belongs to the picture group itself, not to its {\*\picprop ...} sub-groups (whose names contain a-f letters).
                else -> { if (cur.pict) { if (stack.size == pictDepth && Character.digit(ch, 16) >= 0) pictHex.append(ch) } else put(ch.toString()); k++ }
            }
        }
        inTbl = false
        if (runs.isNotEmpty() || sb.isNotEmpty()) endPara()
        emitTable()
        while (paras.size > 1 && paras.last().text.isEmpty() && !paras.last().isBlock) paras.removeAt(paras.lastIndex)   // a table or picture at the end stays
        // RTF keeps formatting on the text itself; the looks only give the page and the plain body text (font of \deff, 12 pt).
        val body = Look(font = fonts[deff] ?: "Times New Roman", sizePt = 12f, after = 0f, line = 1f)
        val heading = body.copy(bold = true, before = 6f, after = 3f)
        return DocModel(paras, DocLooks(mapOf(PStyle.BODY to body, PStyle.TITLE to heading.copy(sizePt = 22f, bold = false), PStyle.H1 to heading.copy(sizePt = 18f),
            PStyle.H2 to heading.copy(sizePt = 15f), PStyle.H3 to heading.copy(sizePt = 13f), PStyle.QUOTE to body.copy(italic = true),
            PStyle.H4 to heading.copy(sizePt = 12f, italic = true), PStyle.H5 to heading.copy(sizePt = 11f, italic = true), PStyle.H6 to heading.copy(sizePt = 11f, color = 0xFF595959.toInt()), PStyle.SUBTITLE to body.copy(color = 0xFF5A5A5A.toInt()), PStyle.CODE to body.copy(font = "Courier New", sizePt = 10f), PStyle.BULLET to body, PStyle.NUMBER to body), page = page))
    }

    private const val HEX = "0123456789abcdef"

    fun write(m0: DocModel): String {
        val m = m0.accepted()
        // Font and colour tables from the runs (font 0 = Calibri, colour 0 = automatic).
        val fontList = listOf("Calibri") + m.paras.flatMap { p -> p.runs.mapNotNull { it.font } }.distinct().filter { it != "Calibri" }
        val colorList = listOf(0) + m.paras.flatMap { p -> p.runs.flatMap { listOf(it.color, it.hl) } }.filter { it != 0 }.distinct()
        val sb = StringBuilder("{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl")
        fontList.forEachIndexed { k, f -> sb.append("{\\f$k\\fnil ").append(f.replace(Regex("[{};\\\\]"), "")).append(";}") }
        sb.append("}{\\colortbl;")
        colorList.drop(1).forEach { c -> sb.append("\\red${(c shr 16) and 255}\\green${(c shr 8) and 255}\\blue${c and 255};") }
        sb.append("}\\viewkind4\\uc1\n")
        fun esc(t: String): String { val o = StringBuilder(); for (ch in t) when { ch == '\\' -> o.append("\\\\"); ch == '{' -> o.append("\\{"); ch == '}' -> o.append("\\}"); ch == '\t' -> o.append("\\tab "); ch.code > 126 -> o.append("\\u").append(ch.code.toShort().toInt()).append('?'); else -> o.append(ch) }; return o.toString() }
        var num = 0; val rtfNums = DocLists.numbers(m.paras)
        val textWidth = m.looks.page.textWidth
        for (p in m.paras) {
            val im = p.image
            val tb = p.table
            if (im != null) {
                // A picture in its own paragraph: PNG / JPEG bytes as hex, shown at the same share of the text width.
                val wTw = Math.round(textWidth * im.frac * 20); val hTw = if (im.wPx > 0) Math.round(wTw.toFloat() * im.hPx / im.wPx) else wTw
                sb.append("\\pard").append(when (p.align) { 1 -> "\\qc"; 2 -> "\\qr"; else -> "\\ql" }).append("\\sa120 {\\pict")
                    .append(if (im.ext == "png") "\\pngblip" else "\\jpegblip").append("\\picw").append(im.wPx).append("\\pich").append(im.hPx)
                    .append("\\picwgoal").append(wTw).append("\\pichgoal").append(hTw).append('\n')
                im.bytes.forEachIndexed { k, b -> sb.append(HEX[(b.toInt() shr 4) and 15]).append(HEX[b.toInt() and 15]); if (k % 64 == 63) sb.append('\n') }
                sb.append("}\\par\n")
                num = 0; continue
            }
            if (tb != null) {
                // A table: one \trowd row definition per row, its columns' widths across the text width, single borders if it has lines.
                val cols = tb.cells.maxOfOrNull { it.size } ?: 0
                if (cols == 0) continue
                val fr = tb.fractions(); val edges = fr.runningReduce { a, b -> a + b }.map { Math.round(textWidth * 20 * it) }
                val lines = if (tb.borders) "\\clbrdrt\\brdrs\\clbrdrl\\brdrs\\clbrdrb\\brdrs\\clbrdrr\\brdrs" else ""
                for (row in tb.cells) {
                    sb.append("\\trowd\\trgaph108")
                    for (c in 0 until cols) sb.append(lines).append("\\cellx").append(edges.getOrElse(c) { Math.round(textWidth * 20) })
                    sb.append('\n')
                    for (c in 0 until cols) sb.append("\\pard\\intbl\\fs22 ").append(esc(row.getOrElse(c) { "" })).append("\\cell\n")
                    sb.append("\\row\n")
                }
                sb.append("\\pard\n")
                num = 0; continue
            }
            num = if (p.style == PStyle.NUMBER) num + 1 else 0
            val fs = when (p.style) { PStyle.TITLE -> 52; PStyle.H1 -> 40; PStyle.H2 -> 32; PStyle.H3 -> 28; PStyle.H4 -> 24; PStyle.CODE -> 20; else -> 22 }
            val boldAll = p.style in setOf(PStyle.TITLE, PStyle.H1, PStyle.H2, PStyle.H3, PStyle.H4)
            sb.append("\\pard").append(when (p.align) { 1 -> "\\qc"; 2 -> "\\qr"; 3 -> "\\qj"; else -> "\\ql" }).append("\\sa120\\fs").append(fs).append(' ')
            // The list label goes in a \pntext group (plus a \pn description for Word / LibreOffice): written as plain text, "• " and "1."
            // came back as part of the paragraph's text when the file was reopened (EditingFeaturesTest.documentsSaveAndReopenInEveryFormat).
            val li = 720 + 360 * p.level.coerceIn(0, DocLists.MAX)
            if (p.style == PStyle.BULLET) { val ch = DocLists.bullet(p.level)[0].code; sb.append("{\\pntext \\u$ch?\\tab}{\\*\\pn\\pnlvlblt\\pnindent360{\\pntxtb \\u$ch?}}\\fi-360\\li$li ") }
            else if (p.style == PStyle.NUMBER) sb.append("{\\pntext ${DocLists.number(p.level, rtfNums[m.paras.indexOf(p)])}\\tab}{\\*\\pn\\pnlvlbody\\pndec\\pnstart1\\pnindent360{\\pntxta .}}\\fi-360\\li$li ")
            if (boldAll) sb.append("\\b ")
            if (p.style == PStyle.QUOTE) sb.append("\\i ")
            for (r in p.runs) {
                // Each run is its own group, so its formatting ends with it.
                val g = StringBuilder("{")
                if (r.b && !boldAll) g.append("\\b"); if (r.i) g.append("\\i"); if (r.u) g.append("\\ul"); if (r.strike) g.append("\\strike")
                r.font?.let { g.append("\\f").append(fontList.indexOf(it)) }
                if (r.size > 0f) g.append("\\fs").append(Math.round(r.size * 2))
                if (r.color != 0) g.append("\\cf").append(colorList.indexOf(r.color))
                if (r.hl != 0) g.append("\\highlight").append(colorList.indexOf(r.hl))
                if (r.va == 1) g.append("\\super") else if (r.va == 2) g.append("\\sub")
                if (g.length > 1) g.append(' ')   // ends the last control word ("{" alone needs no space: one would be text)
                g.append(esc(r.text)).append('}')
                val link = r.link
                if (link == null) sb.append(g)
                else sb.append("{\\field{\\*\\fldinst HYPERLINK ").append(if (link.startsWith("#")) "\\\\l \"" + esc(link.drop(1)) else "\"" + esc(link)).append("\"}{\\fldrslt ").append(g).append("}}")
            }
            sb.append("\\b0\\i0\\par\n")
        }
        return sb.append("}").toString()
    }
}
