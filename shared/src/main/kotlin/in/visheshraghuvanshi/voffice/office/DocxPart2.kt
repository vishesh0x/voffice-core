package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

object Docx {
    /** Text files larger than this do not open (a phone could run out of memory); 40 MB is about 700,000 lines. */
    const val TEXT_LIMIT = 40_000_000
    /** Lines longer than this are cut into pieces (at a space where there is one), because one huge text field makes the editor stall. */
    const val LINE_CUT = 4_000

    /** A line of a text file as one paragraph, or as pieces of at most [LINE_CUT] characters marked [Para.joined]. */
    fun cutLongLine(line: String): List<Para> {
        if (line.length <= LINE_CUT) return listOf(Para(PStyle.BODY, line))
        val out = ArrayList<Para>(line.length / LINE_CUT + 1)
        var at = 0
        while (at < line.length) {
            var end = minOf(at + LINE_CUT, line.length)
            if (end < line.length) {
                val space = line.lastIndexOf(' ', end - 1)
                if (space >= at + LINE_CUT * 3 / 4) end = space + 1
                else if (Character.isHighSurrogate(line[end - 1])) end--
            }
            out += Para(PStyle.BODY, line.substring(at, end)).also { it.joined = at > 0 }
            at = end
        }
        return out
    }

    /** Words in [runs] (runs of characters between white space), counted without copying the text. */
    fun words(runs: List<Run>): Int {
        var n = 0; var inWord = false
        for (r in runs) for (c in r.text) { val w = !c.isWhitespace(); if (w && !inWord) n++; inWord = w }
        return n
    }
    /**
     * Tracked changes in the document tree: accepting keeps insertions and drops deletions, rejecting does the opposite (deleted
     * text comes back as ordinary text). Moves count as a deletion at the old place and an insertion at the new one.
     */
    private fun resolveChanges(n: Node, accept: Boolean) {
        val out = ArrayList<Node>()
        for (c in n.children) when (c.name) {
            "w:ins", "w:moveTo" -> if (accept) { resolveChanges(c, accept); out.addAll(c.children) }
            "w:del", "w:moveFrom" -> if (!accept) { resolveChanges(c, accept); out.addAll(c.children) }
            "w:delText" -> out += if (accept) c else Node("w:t", c.attrs).also { it.text = c.text }
            else -> { resolveChanges(c, accept); out += c }
        }
        n.children.clear(); n.children.addAll(out)
    }

    /** The runs of a paragraph in order, each with the hyperlink it sits in (a URL from the relationships, or "#bookmark"). */
    private fun linkedRuns(n: Node, link: String?, rels: Map<String, String>, rev: Int = 0): List<Triple<Node, String?, Int>> {
        val out = ArrayList<Triple<Node, String?, Int>>()
        for (c in n.children) when (c.name) {
            "w:r" -> out += Triple(c, link, rev)
            "w:hyperlink" -> out += linkedRuns(c, c.attr("r:id")?.let { rels[it] } ?: c.attr("w:anchor")?.let { "#$it" } ?: link, rels, rev)
            "w:ins", "w:moveTo" -> out += linkedRuns(c, link, rels, 1)
            "w:del", "w:moveFrom" -> out += linkedRuns(c, link, rels, 2)
            "w:pPr", "w:rPr" -> {}
            else -> out += linkedRuns(c, link, rels, rev)
        }
        return out
    }

    /** Word's named highlight colours, and a cell-style shading behind the text. */
    private val HIGHLIGHTS = mapOf("yellow" to 0xFFFFFF00, "green" to 0xFF00FF00, "cyan" to 0xFF00FFFF, "magenta" to 0xFFFF00FF, "blue" to 0xFF0000FF,
        "red" to 0xFFFF0000, "darkBlue" to 0xFF000080, "darkCyan" to 0xFF008080, "darkGreen" to 0xFF008000, "darkMagenta" to 0xFF800080,
        "darkRed" to 0xFF800000, "darkYellow" to 0xFF808000, "darkGray" to 0xFF808080, "lightGray" to 0xFFC0C0C0, "black" to 0xFF000000, "white" to 0xFFFFFFFF)
        .mapValues { it.value.toInt() }
    private fun highlightOf(rpr: Node?): Int {
        rpr?.child("w:highlight")?.attr("w:val")?.let { v -> HIGHLIGHTS[v]?.let { return it } }
        val fill = rpr?.child("w:shd")?.attr("w:fill") ?: return 0
        return if (fill.length == 6 && fill != "auto") runCatching { (0xFF000000L or fill.toLong(16)).toInt() }.getOrDefault(0) else 0
    }

    /** Reads a .docx; tracked changes are accepted, or rejected with [rejectChanges] (the document as it was before them). */
    fun read(input: InputStream, rejectChanges: Boolean = false, keepChanges: Boolean = false): DocModel {
        val z = readZip(input)
        val xml = z["word/document.xml"] ?: throw java.io.IOException("Not a .docx file")
        val body = parseXml(xml).child("w:body") ?: return DocModel()
        val rels = HashMap<String, String>()
        z["word/_rels/document.xml.rels"]?.let { r -> for (n in parseXml(r).all("Relationship")) { val id = n.attr("Id"); val t = n.attr("Target"); if (id != null && t != null) rels[id] = t } }
        val out = mutableListOf<Para>()
        val looks = DocxLooks(z)
        // Notes: footnotes and endnotes become footnotes numbered in the order they are referenced.
        fun noteTexts(part: String, tag: String): Map<String, String> = z[part]?.let { b -> parseXml(b).all(tag).filter { it.attr("w:type") == null }
            .associate { n -> (n.attr("w:id") ?: "") to n.all("w:p").joinToString("\n") { p -> p.all("w:t").joinToString("") { it.text } }.trim() } } ?: emptyMap()
        val footSrc = noteTexts("word/footnotes.xml", "w:footnote"); val endSrc = noteTexts("word/endnotes.xml", "w:endnote")
        val notes = ArrayList<String>()
        // Comments: their text from comments.xml; the paragraph and the words they cover from the markers in the body.
        class Src(val author: String, val date: String, val text: String)
        val commentSrc = z["word/comments.xml"]?.let { b -> parseXml(b).all("w:comment").associate { c ->
            (c.attr("w:id") ?: "") to Src(c.attr("w:author") ?: "", c.attr("w:date") ?: "", c.all("w:p").joinToString("\n") { p -> p.all("w:t").joinToString("") { it.text } }.trim()) } } ?: emptyMap()
        val anchorOf = HashMap<String, Node>(); val quoteOf = HashMap<String, StringBuilder>()
        if (commentSrc.isNotEmpty()) {
            val open = LinkedHashSet<String>()
            fun scan(n: Node, p: Node?) {
                for (c in n.children) when (c.name) {
                    "w:commentRangeStart" -> c.attr("w:id")?.let { id -> open += id; quoteOf.putIfAbsent(id, StringBuilder()); if (p != null) anchorOf.putIfAbsent(id, p) }
                    "w:commentRangeEnd" -> c.attr("w:id")?.let { open -= it }
                    "w:commentReference" -> c.attr("w:id")?.let { id -> if (p != null) anchorOf.putIfAbsent(id, p) }
                    "w:t" -> for (id in open) quoteOf[id]?.append(c.text)
                    "w:p" -> scan(c, c)
                    else -> scan(c, p)
                }
            }
            scan(body, null)
        }
        val paraOf = HashMap<Node, Para>()
        val tracked = body.all("w:ins").count() + body.all("w:del").count() + body.all("w:moveFrom").count() + body.all("w:moveTo").count()
        // Kept changes stay marked in the text (for the editor to accept or reject one by one); in tables they are accepted.
        var author: String? = null
        if (tracked > 0 && keepChanges && !rejectChanges) { author = (body.all("w:ins").firstOrNull() ?: body.all("w:del").firstOrNull())?.attr("w:author"); body.all("w:tbl").forEach { resolveChanges(it, true) } }
        else if (tracked > 0) resolveChanges(body, accept = !rejectChanges)
        // Lists: a paragraph is in a list through its own w:numPr or through its style's (python-docx and Word's "List Bullet" style).
        // numbering.xml says whether that list level is a bullet or a number.
        val numbering = z["word/numbering.xml"]?.let { runCatching { parseXml(it) }.getOrNull() }
        val abstractFmt = HashMap<String, Map<String, String>>()   // abstractNumId -> (ilvl -> numFmt)
        numbering?.kids("w:abstractNum")?.forEach { a -> a.attr("w:abstractNumId")?.let { id -> abstractFmt[id] = a.kids("w:lvl").associate { (it.attr("w:ilvl") ?: "0") to (it.child("w:numFmt")?.attr("w:val") ?: "bullet") } } }
        val numToAbstract = numbering?.kids("w:num")?.associate { (it.attr("w:numId") ?: "") to (it.child("w:abstractNumId")?.attr("w:val") ?: "") } ?: emptyMap()
        val styleNum = HashMap<String, Pair<String, String?>>()    // styleId (lowercase) -> (numId, ilvl if the style sets one)
        z["word/styles.xml"]?.let { runCatching { parseXml(it) }.getOrNull() }?.kids("w:style")?.forEach { st ->
            val np = st.child("w:pPr")?.child("w:numPr")
            val id = st.attr("w:styleId")?.lowercase()
            if (np != null && id != null) styleNum[id] = (np.child("w:numId")?.attr("w:val") ?: "") to np.child("w:ilvl")?.attr("w:val")
        }
        fun listKind(numId: String?, ilvl: String?): PStyle? {
            if (numId == null || numId == "0") return null
            val fmt = abstractFmt[numToAbstract[numId]]?.get(ilvl ?: "0") ?: "bullet"
            return if (fmt == "bullet" || fmt == "none") PStyle.BULLET else PStyle.NUMBER
        }
        fun on(n: Node?): Boolean { if (n == null) return false; val v = n.attr("w:val"); return v == null || (v != "0" && v != "false" && v != "none") }
        fun imageOf(p: Node): ImageBlock? {
            val blip = p.all("a:blip").firstOrNull { it.attr("r:embed") != null } ?: return null
            val target = rels[blip.attr("r:embed")!!] ?: return null
            val bytes = z[if (target.startsWith("/")) target.drop(1) else "word/$target"] ?: return null
            val cx = p.all("wp:extent").firstOrNull()?.attr("cx")?.toLongOrNull()
            val im = ImageBlock.from(bytes, if (cx != null) (cx / TEXT_WIDTH_EMU).coerceIn(0.1f, 1f) else 0.6f) ?: return null
            p.all("a:srcRect").firstOrNull()?.let { sr ->
                fun f(a: String) = ((sr.attr(a)?.toFloatOrNull() ?: 0f) / 100000f).coerceIn(0f, 0.9f)
                im.cropL = f("l"); im.cropT = f("t"); im.cropR = f("r"); im.cropB = f("b")
            }
            p.all("a:xfrm").firstOrNull()?.attr("rot")?.toLongOrNull()?.let { im.rotation = ((it / 60000L).toInt() % 360 + 360) % 360 }
            val anchor = p.all("wp:anchor").firstOrNull()
            if (anchor != null) im.wrap = when {
                anchor.attr("behindDoc") == "1" -> 3
                anchor.child("wp:wrapNone") != null -> 4
                anchor.child("wp:wrapSquare")?.attr("wrapText") == "right" -> 1
                anchor.child("wp:wrapSquare")?.attr("wrapText") == "left" -> 2
                else -> 1
            }
            return im
        }
        var breakNext = false
        val bookmarkSrc = ArrayList<Pair<String, Node>>()
        val sectionSrc = ArrayList<Node>()   // sectPr of each section that ends inside the body, in order
        fun para(p: Node) {
            val ppr = p.child("w:pPr")
            val styleRaw = ppr?.child("w:pStyle")?.attr("w:val")
            val sty = (styleRaw ?: "").lowercase()
            val numPr = ppr?.child("w:numPr")
            val list = if (numPr != null) listKind(numPr.child("w:numId")?.attr("w:val"), numPr.child("w:ilvl")?.attr("w:val"))
                else styleNum[sty]?.let { (id, lvl) -> listKind(id, lvl) }
                    ?: when { sty.contains("listbullet") || sty.contains("list bullet") -> PStyle.BULLET; sty.contains("listnumber") || sty.contains("list number") -> PStyle.NUMBER; else -> null }
            var style = when {
                sty == "title" || sty.startsWith("title_") -> PStyle.TITLE
                sty.startsWith("heading1") || sty == "h1" -> PStyle.H1
                sty == "subtitle" || sty.startsWith("subtitle_") -> PStyle.SUBTITLE
                sty.startsWith("heading2") || sty == "h2" -> PStyle.H2
                sty.startsWith("heading3") || sty == "h3" -> PStyle.H3
                sty.startsWith("heading4") || sty == "h4" -> PStyle.H4
                sty.startsWith("heading5") || sty == "h5" -> PStyle.H5
                sty.startsWith("heading6") || sty == "h6" -> PStyle.H6
                sty.startsWith("heading") -> PStyle.H6
                sty.startsWith("htmlpreformatted") || sty == "code" || sty.startsWith("sourcecode") -> PStyle.CODE
                sty.contains("quote") -> PStyle.QUOTE
                sty.startsWith("listparagraph_") && list == null -> PStyle.BODY
                list != null -> list
                else -> PStyle.BODY
            }
            val runs = mutableListOf<Run>()
            var breakAfter = false
            for ((r, link, rev) in linkedRuns(p, null, rels)) {
                // Direct run formatting, on top of the run's character style (Strong, Emphasis, Hyperlink...).
                val rpr = r.child("w:rPr")
                val ch = looks.charLook(rpr?.child("w:rStyle")?.attr("w:val"), rpr)
                val sb = StringBuilder()
                for (c in r.children) when (c.name) {
                    "w:t", "w:delText" -> sb.append(c.text); "w:tab" -> sb.append('\t')
                    "w:br" -> if (c.attr("w:type") == "page") { if (sb.isEmpty() && runs.isEmpty()) breakNext = true else breakAfter = true } else sb.append('\n')
                    "w:cr" -> sb.append('\n')
                    "w:footnoteReference", "w:endnoteReference" -> {
                        val src = if (c.name == "w:footnoteReference") footSrc else endSrc
                        notes += src[c.attr("w:id")] ?: ""; sb.append(Notes.sup(notes.size))
                    }
                }
                if (sb.isNotEmpty()) runs += Run(sb.toString(), ch.bold == true, ch.italic == true, on(rpr?.child("w:u")),
                    size = ch.size ?: 0f, color = ch.color ?: 0, font = ch.font, strike = on(rpr?.child("w:strike")) || on(rpr?.child("w:dstrike")),
                    hl = highlightOf(rpr), va = when (rpr?.child("w:vertAlign")?.attr("w:val")) { "superscript" -> 1; "subscript" -> 2; else -> 0 }, link = link, rev = rev,
                    uStyle = when (rpr?.child("w:u")?.attr("w:val")) { "double" -> 1; "dotted", "dottedHeavy" -> 2; "wave", "wavyHeavy", "wavyDouble" -> 3; "dash", "dashedHeavy", "dashLong" -> 4; else -> 0 },
                    spacing = (rpr?.child("w:spacing")?.attr("w:val")?.toFloatOrNull() ?: 0f) / 20f,
                    smallCaps = on(rpr?.child("w:smallCaps")))
            }
            val img = imageOf(p)
            if (runs.isNotEmpty() || img == null) {
                if (runs.isEmpty() && img == null && breakNext && p.all("w:br").any { it.attr("w:type") == "page" }) return   // a paragraph that is only a page break
                val para = Para(style, Runs.norm(runs))
                if (style == PStyle.BULLET || style == PStyle.NUMBER) {
                    // No ilvl anywhere (python-docx's List Bullet 2/3 styles carry only a numId): the level is the style name's digit.
                    val suffix = Regex("(?:listbullet|listnumber|list)([2-9])$").find(sty)?.groupValues?.get(1)?.toIntOrNull()?.minus(1)
                    para.level = ((numPr?.child("w:ilvl")?.attr("w:val") ?: styleNum[sty]?.second)?.toIntOrNull() ?: suffix ?: 0).coerceIn(0, DocLists.MAX)
                }
                para.styleId = styleRaw ?: looks.defaultId
                val look = looks.look(para.styleId)
                para.align = ppr?.child("w:jc")?.attr("w:val")?.let { looks.jc(it) } ?: look.align.takeIf { it >= 0 } ?: 0
                ppr?.child("w:spacing")?.let { sp -> sp.attr("w:before")?.toFloatOrNull()?.let { para.before = it / 20f }; sp.attr("w:after")?.toFloatOrNull()?.let { para.after = it / 20f }
                    if (sp.attr("w:lineRule").let { it == null || it == "auto" }) sp.attr("w:line")?.toFloatOrNull()?.let { para.line = (it / 240f).coerceIn(0.8f, 3f) } }
                ppr?.child("w:ind")?.let { ind -> (ind.attr("w:left") ?: ind.attr("w:start"))?.toFloatOrNull()?.let { para.indent = it / 20f }
                    ind.attr("w:firstLine")?.toFloatOrNull()?.let { para.firstLine = it / 20f }; ind.attr("w:hanging")?.toFloatOrNull()?.let { para.firstLine = -it / 20f } }
                if (breakNext || ppr?.child("w:pageBreakBefore")?.let { on(it) } == true) { para.pageBreak = true; breakNext = false }
                if (ppr?.child("w:framePr")?.attr("w:dropCap")?.let { it != "none" } == true) para.dropCap = true
                ppr?.child("w:sectPr")?.let { para.sectionBreak = true; sectionSrc += it }
                out += para
                paraOf[p] = para
            }
            for (bm in p.all("w:bookmarkStart")) bm.attr("w:name")?.takeIf { !it.startsWith("_") }?.let { bookmarkSrc += it to p }
            // A text box / shape: its text (paragraphs joined) and shape kind.
            p.all("w:txbxContent").firstOrNull()?.let { tx ->
                val text = tx.all("w:p").joinToString("\n") { q -> q.all("w:t").joinToString("") { it.text } }.trim()
                val geom = p.all("a:prstGeom").firstOrNull()?.attr("prst") ?: ""
                val shape = when { geom.contains("ellipse") || geom.contains("oval") -> 2; geom.contains("round") -> 1; geom == "line" -> 3; else -> 0 }
                val fill = p.all("a:solidFill").firstOrNull()?.child("a:srgbClr")?.attr("val")?.takeIf { it.length == 6 }
                    ?.let { runCatching { (0xFF000000L or it.toLong(16)).toInt() }.getOrDefault(0) } ?: 0
                if (text.isNotEmpty() || shape == 3) out += Para().also { it.textBox = TextBoxBlock(text, shape, fill); paraOf.putIfAbsent(p, it) }
            }
            if (img != null) out += Para().also { it.image = img; if (breakNext) { it.pageBreak = true; breakNext = false }; paraOf.putIfAbsent(p, it) }
            if (breakAfter) breakNext = true
        }
        fun table(t: Node) {
            // Each cell's paragraphs are read like body paragraphs (keeping their look), then taken back out of the body.
            val rich = HashMap<Int, List<Para>>()
            val keepBreak = breakNext
            val rows = t.kids("w:tr").mapIndexed { r, tr -> tr.kids("w:tc").mapIndexed { c, tc ->
                val n0 = out.size
                // Paragraphs anywhere in the cell: directly, in content controls (w:sdt) or in a nested table.
                fun inCell(n: Node) { for (k in n.children) when (k.name) { "w:p" -> para(k); "w:tcPr", "w:tblPr", "w:trPr", "w:sdtPr" -> {}; else -> inCell(k) } }
                inCell(tc)
                val ps = out.subList(n0, out.size).toList(); repeat(out.size - n0) { out.removeAt(out.size - 1) }
                if (ps.any { it.image == null && it.text.isNotEmpty() }) rich[TableData.richKey(r, c)] = ps
                TableData.richText(ps)
            }.toList() }.toList()
            breakNext = keepBreak
            val cols = rows.maxOfOrNull { it.size } ?: 0
            if (rows.isEmpty() || cols == 0) return
            // Lines: the table's own borders (or a "Grid" table style), unless every cell turns all four of its sides off.
            fun visible(side: Node?) = side != null && side.attr("w:val") !in setOf("nil", "none") && side.attr("w:sz") != "0"
            fun anyLine(b: Node?) = b != null && b.children.any { visible(it) }
            val tblPr = t.child("w:tblPr")
            val tableLines = tblPr?.child("w:tblBorders")?.let { anyLine(it) } ?: (tblPr?.child("w:tblStyle")?.attr("w:val")?.contains("Grid", ignoreCase = true) == true)
            val tcs = t.kids("w:tr").flatMap { it.kids("w:tc") }.toList()
            val cellsOff = tcs.isNotEmpty() && tcs.all { tc -> tc.child("w:tcPr")?.child("w:tcBorders")?.let { b -> listOf("w:top", "w:left", "w:bottom", "w:right").none { visible(b.child(it)) } } == true }
            val widths = t.child("w:tblGrid")?.kids("w:gridCol")?.mapNotNull { it.attr("w:w")?.toFloatOrNull() }?.toList()
            // Merges and cell properties: gridSpan / vMerge, shading, padding, border style, header row, text direction.
            val spans = HashMap<Int, Pair<Int, Int>>(); val shading = HashMap<Int, Int>(); val textDir = HashMap<Int, Int>()
            var repeatHeader = false; var cellPad: Float? = null
            val trs = t.kids("w:tr").toList()
            trs.forEachIndexed { r, tr ->
                if (tr.child("w:trPr")?.child("w:tblHeader")?.let { on(it) } == true) repeatHeader = true
                var c = 0
                for (tc in tr.kids("w:tc")) {
                    val tcPr = tc.child("w:tcPr")
                    val gs = tcPr?.child("w:gridSpan")?.attr("w:val")?.toIntOrNull() ?: 1
                    val vm = tcPr?.child("w:vMerge")
                    if (vm != null && vm.attr("w:val") != "restart") {
                        // Covered by the merge above: grow its row span.
                        var sr = r - 1
                        while (sr >= 0 && spans[TableData.richKey(sr, c)] == null) sr--
                        if (sr >= 0) { val s = spans[TableData.richKey(sr, c)]!!; spans[TableData.richKey(sr, c)] = (r - sr + 1) to s.second }
                    } else if (gs > 1 || vm != null) spans[TableData.richKey(r, c)] = 1 to gs
                    tcPr?.child("w:shd")?.attr("w:fill")?.takeIf { it.length == 6 && it != "auto" }
                        ?.let { f -> runCatching { shading[TableData.richKey(r, c)] = (0xFF000000L or f.toLong(16)).toInt() } }
                    tcPr?.child("w:textDirection")?.attr("w:val")?.let { d -> textDir[TableData.richKey(r, c)] = when (d) { "btLr" -> 1; "tbRl" -> 2; else -> 0 } }
                    tcPr?.child("w:tcMar")?.child("w:left")?.attr("w:w")?.toFloatOrNull()?.let { cellPad = it / 20f }
                    c += gs
                }
            }
            tblPr?.child("w:tblCellMar")?.child("w:left")?.attr("w:w")?.toFloatOrNull()?.let { cellPad = it / 20f }
            val borderVal = tblPr?.child("w:tblBorders")?.child("w:top")?.attr("w:val")
            val tp = Para().also { it.table = TableData(rows.map { r -> r + List(cols - r.size) { "" } }, tableLines && !cellsOff, widths).also { td ->
                td.rich.putAll(rich); td.spans.putAll(spans.filterValues { it.first > 1 || it.second > 1 }); td.shading.putAll(shading)
                td.textDir.putAll(textDir.filterValues { it != 0 }); td.repeatHeader = repeatHeader; cellPad?.let { td.cellPad = it }
                td.borderStyle = when (borderVal) { "double" -> 1; "dashed", "dashSmallGap" -> 2; "dotted" -> 3; "single" -> if ((tblPr?.child("w:tblBorders")?.child("w:top")?.attr("w:sz")?.toIntOrNull() ?: 4) >= 12) 4 else 0; else -> 0 }
            } }
            out += tp
            // Comments anchored inside the table belong to the table block.
            val inCells = rich.values.flatten().toHashSet()
            for (k in paraOf.keys.toList()) if (paraOf[k] in inCells) paraOf[k] = tp
        }
        fun walk(n: Node) {
            when (n.name) {
                "w:p" -> para(n); "w:tbl" -> table(n)
                "w:sectPr", "w:pPr", "w:tblPr" -> {}
                else -> n.children.forEach { walk(it) }
            }
        }
        body.children.forEach { walk(it) }
        return DocModel(out, looks.looks(looks::idFor)).also { m ->
            m.footnotes.addAll(notes)
            m.trackedChanges = tracked
            author?.let { m.revAuthor = it }
            for ((id, c) in commentSrc) {
                val para = anchorOf[id]?.let { paraOf[it] } ?: out.lastOrNull()
                m.comments += Comment(c.author, c.date, c.text, para, quoteOf[id]?.toString()?.trim().orEmpty())
            }
            for ((name, node) in bookmarkSrc) paraOf[node]?.let { m.bookmarks += Bookmark(name, it) }
            // Header and footer of the (last) section: the default ones, else the first given.
            val sect = body.all("w:sectPr").lastOrNull()
            fun part(tag: String): String {
                val refs = sect?.kids(tag) ?: return ""
                val ref = refs.firstOrNull { it.attr("w:type") == "default" } ?: refs.firstOrNull { it.attr("w:type") != "first" } ?: return ""
                val target = rels[ref.attr("r:id")] ?: return ""
                val bytes = z[if (target.startsWith("/")) target.drop(1) else "word/" + target] ?: return ""
                return parseXml(bytes).all("w:p").map { fieldText(it) }.toList().joinToString("\n").trim()
            }
            fun partOf(tag: String, type: String): String? {
                val ref = body.all("w:sectPr").firstNotNullOfOrNull { s -> s.kids(tag).firstOrNull { it.attr("w:type") == type } } ?: return null
                val target = rels[ref.attr("r:id")] ?: return null
                val bytes = z[if (target.startsWith("/")) target.drop(1) else "word/" + target] ?: return null
                return parseXml(bytes).all("w:p").map { fieldText(it) }.toList().joinToString("\n").trim()
            }
            m.header = part("w:headerReference"); m.footer = part("w:footerReference")
            // Earlier sections: each ending sectPr carries its own header/footer; the model's header/footer are section 0's
            // when there are section breaks, and sections[i] is section i+1's (the last from the body sectPr).
            if (sectionSrc.isNotEmpty()) {
                fun partIn(s: Node, tag: String): String {
                    val ref = s.kids(tag).firstOrNull { it.attr("w:type") == "default" } ?: s.kids(tag).firstOrNull() ?: return ""
                    val target = rels[ref.attr("r:id")] ?: return ""
                    val bytes = z[if (target.startsWith("/")) target.drop(1) else "word/" + target] ?: return ""
                    return parseXml(bytes).all("w:p").map { fieldText(it) }.toList().joinToString("\n").trim()
                }
                val heads = sectionSrc.map { partIn(it, "w:headerReference") to partIn(it, "w:footerReference") }
                m.header = heads.first().first; m.footer = heads.first().second
                for (h in heads.drop(1)) m.sections += SectionProps(h.first, h.second)
                m.sections += SectionProps(part("w:headerReference"), part("w:footerReference"))
            }
            if (sect?.child("w:lnNumType") != null) m.looks = DocLooks(m.looks.byStyle, m.looks.byId, m.looks.page.copy(lineNumbers = true))
            m.firstPage = body.all("w:sectPr").any { s -> s.child("w:titlePg")?.let { it.attr("w:val").let { v -> v == null || v == "1" || v == "true" || v == "on" } } == true }
            if (m.firstPage) { m.firstHeader = partOf("w:headerReference", "first").orEmpty(); m.firstFooter = partOf("w:footerReference", "first").orEmpty() }
            // A watermark is a WordArt shape in a header: its text is the textpath's string.
            m.watermark = sect?.kids("w:headerReference")?.firstNotNullOfOrNull { ref ->
                rels[ref.attr("r:id")]?.let { t -> z[if (t.startsWith("/")) t.drop(1) else "word/" + t] }?.let { b -> runCatching { parseXml(b) }.getOrNull() }
                    ?.all("v:textpath")?.firstNotNullOfOrNull { it.attr("string")?.takeIf { s -> s.isNotBlank() } }
            }.orEmpty()
        }
    }

    /** A header / footer paragraph as text, with PAGE / NUMPAGES fields (simple or complex) as {PAGE} / {PAGES}. */
    private fun fieldText(p: Node): String {
        val sb = StringBuilder(); var inField = 0; var shown = true
        fun token(instr: String) = when (instr.trim().substringBefore(' ').uppercase()) { "PAGE" -> Notes.PAGE; "NUMPAGES", "SECTIONPAGES" -> Notes.PAGES; else -> null }
        fun walk(n: Node) {
            for (c in n.children) when (c.name) {
                "w:fldSimple" -> { val t = token(c.attr("w:instr") ?: ""); if (t != null) sb.append(t) else walk(c) }
                "w:fldChar" -> when (c.attr("w:fldCharType")) { "begin" -> { inField++; shown = false }; "end" -> { inField = (inField - 1).coerceAtLeast(0); shown = inField == 0 }; else -> {} }
                "w:instrText" -> token(c.text)?.let { sb.append(it) }
                "w:t" -> if (shown) sb.append(c.text)
                "w:tab" -> if (shown) sb.append('\t')
                else -> walk(c)
            }
        }
        walk(p); return sb.toString()
    }

    private const val TEXT_WIDTH_EMU = 5731510f // A4 with 1" margins

    private val stdIds = mapOf(PStyle.BODY to "Normal", PStyle.TITLE to "Title", PStyle.H1 to "Heading1", PStyle.H2 to "Heading2", PStyle.H3 to "Heading3",
        PStyle.SUBTITLE to "Subtitle", PStyle.H4 to "Heading4", PStyle.H5 to "Heading5", PStyle.H6 to "Heading6", PStyle.CODE to "HTMLPreformatted", PStyle.QUOTE to "Quote", PStyle.BULLET to "ListParagraph", PStyle.NUMBER to "ListParagraph")
    private val stdNames = mapOf("Normal" to "Normal", "Title" to "Title", "Heading1" to "heading 1", "Heading2" to "heading 2", "Heading3" to "heading 3",
        "Subtitle" to "Subtitle", "Heading4" to "heading 4", "Heading5" to "heading 5", "Heading6" to "heading 6", "HTMLPreformatted" to "HTML Preformatted", "Quote" to "Quote", "ListParagraph" to "List Paragraph", "Caption" to "Caption")
    /** A custom style's id in the file (the model keeps it under [DocModel.CUSTOM_PREFIX]). */
    private fun customId(id: String) = "VofficeCustom_" + id.removePrefix(DocModel.CUSTOM_PREFIX).replace(Regex("[^A-Za-z0-9_]"), "_")

    /** The style a paragraph is saved with: the file's own style while it still has that look, else the standard one for its app style. */
    private fun styleIdFor(m: DocModel, p: Para): String {
        val own = p.styleId
        if (own != null && own.startsWith(DocModel.CUSTOM_PREFIX)) return customId(own)
        if (own == DocModel.CAPTION_ID) return "Caption"
        val std = stdIds[p.style] ?: "Normal"
        if (own == null || !m.looks.byId.containsKey(own) || own in stdIds.values) return std
        // Body text keeps the file's own style; headings, titles, quotes and lists get the standard id as a prefix ("Heading1_P2"),
        // so the exact look is kept and Word / this app still read the paragraph as that kind.
        return if (p.style == PStyle.BODY) own else "${std}_$own"
    }

    private fun hex(c: Int) = "%06X".format(c and 0xFFFFFF)

    /** One paragraph style with every property of its look written out (so it looks the same whatever Word's defaults are). */
    private fun styleXml(id: String, name: String, l: Look, default: Boolean = false): String {
        val sb = StringBuilder("<w:style w:type=\"paragraph\"${if (default) " w:default=\"1\"" else ""} w:styleId=\"${esc(id)}\"><w:name w:val=\"${esc(name)}\"/>")
        if (!default) sb.append("<w:basedOn w:val=\"Normal\"/>")
        sb.append("<w:qFormat/><w:pPr><w:spacing w:before=\"${Math.round(l.before * 20)}\" w:after=\"${Math.round(l.after * 20)}\" w:line=\"${Math.round(l.line * 240)}\" w:lineRule=\"auto\"/>")
        if (l.contextual) sb.append("<w:contextualSpacing/>")
        if (l.ruleBelow != 0) sb.append("<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"${hex(l.ruleBelow)}\"/></w:pBdr>")
        when (l.align) { 1 -> sb.append("<w:jc w:val=\"center\"/>"); 2 -> sb.append("<w:jc w:val=\"right\"/>"); 3 -> sb.append("<w:jc w:val=\"both\"/>") }
        sb.append("</w:pPr><w:rPr><w:rFonts w:ascii=\"${esc(l.font)}\" w:hAnsi=\"${esc(l.font)}\" w:cs=\"${esc(l.font)}\"/>")
        sb.append(if (l.bold) "<w:b/>" else "<w:b w:val=\"0\"/>").append(if (l.italic) "<w:i/>" else "<w:i w:val=\"0\"/>")
        sb.append("<w:color w:val=\"${if (l.color != 0) hex(l.color) else "auto"}\"/><w:sz w:val=\"${Math.round(l.sizePt * 2)}\"/><w:szCs w:val=\"${Math.round(l.sizePt * 2)}\"/></w:rPr></w:style>")
        return sb.toString()
    }

    private fun stylesXml(m: DocModel): String {
        val lk = m.looks
        val body = lk.body
        val sb = StringBuilder("""<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">""")
        sb.append("<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"${esc(body.font)}\" w:hAnsi=\"${esc(body.font)}\" w:cs=\"${esc(body.font)}\"/><w:sz w:val=\"${Math.round(body.sizePt * 2)}\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr/></w:pPrDefault></w:docDefaults>")
        val written = HashSet<String>()
        for ((st, id) in stdIds) if (written.add(id)) sb.append(styleXml(id, stdNames[id]!!, lk.byStyle[st] ?: body, default = id == "Normal"))
        // Custom styles and the caption style, with their looks.
        for ((id, l) in lk.byId) if (id.startsWith(DocModel.CUSTOM_PREFIX) && written.add(customId(id)))
            sb.append(styleXml(customId(id), id.removePrefix(DocModel.CUSTOM_PREFIX), l))
        if (m.paras.any { it.styleId == DocModel.CAPTION_ID } && written.add("Caption"))
            sb.append(styleXml("Caption", "Caption", lk.byId[DocModel.CAPTION_ID] ?: body.copy(sizePt = 10f, italic = true, align = 1)))
        // The file's own styles that paragraphs still use (Subtitle, Intense Quote...), with their looks.
        for (p in m.paras) {
            val own = p.styleId ?: continue; val l = lk.byId[own] ?: continue
            val id = styleIdFor(m, p)
            if (id !in stdIds.values && written.add(id)) sb.append(styleXml(id, if (id == own) own else (stdNames[stdIds[p.style]] ?: own) + " ($own)", l))
        }
        return sb.append("</w:styles>").toString()
    }

    /** A run with its direct formatting; line breaks and tabs become w:br / w:tab. */
    /** A formatted paragraph inside a table cell: its style, alignment, spacing and runs (links and notes are written as text). */
    private fun cellParaXml(m: DocModel, p: Para): String {
        val sb = StringBuilder("<w:p><w:pPr><w:pStyle w:val=\"${esc(styleIdFor(m, p))}\"/>")
        if (p.before != null || p.after != null || p.line != null)
            sb.append("<w:spacing${p.before?.let { " w:before=\"${Math.round(it * 20)}\"" } ?: ""}${p.after?.let { " w:after=\"${Math.round(it * 20)}\"" } ?: ""}${p.line?.let { " w:line=\"${(it * 240).toInt()}\" w:lineRule=\"auto\"" } ?: ""}/>")
        if (p.indent != 0f) sb.append("<w:ind w:left=\"${(p.indent * 20).toInt()}\"/>")
        sb.append(when (p.align) { 1 -> "<w:jc w:val=\"center\"/>"; 2 -> "<w:jc w:val=\"right\"/>"; 3 -> "<w:jc w:val=\"both\"/>"; else -> "" })
        sb.append("</w:pPr>")
        for (r in p.runs) if (r.text.isNotEmpty()) sb.append(markedRunsXml(r.copy(link = null), m.footnotes.size))
        return sb.append("</w:p>").toString()
    }

    /** A run whose footnote marks (¹, ²...) of notes 1..[notes] become footnote references, as in body paragraphs. */
    private fun markedRunsXml(r: Run, notes: Int): String = Notes.split(r.text, notes).joinToString("") { (t, n) ->
        if (n != 0) "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"$n\"/></w:r>"
        else if (t.isEmpty()) "" else runXml(r.copy(text = t))
    }

    /** A run whose «Field» placeholders are written as MERGEFIELD fields (showing «Field», as Word does). */
    private fun fieldRunsXml(r: Run): String {
        if (!r.text.contains('«')) return runXml(r)
        val sb = StringBuilder(); var at = 0
        for (mr in MailMerge.FIELD.findAll(r.text)) {
            if (mr.range.first > at) sb.append(runXml(r.copy(text = r.text.substring(at, mr.range.first))))
            val name = mr.groupValues[1].trim()
            val q = if (name.contains(' ')) "&quot;${esc(name).replace("\"", "&quot;")}&quot;" else esc(name).replace("\"", "&quot;")
            sb.append("<w:fldSimple w:instr=\" MERGEFIELD $q \\* MERGEFORMAT \">${runXml(r.copy(text = mr.value))}</w:fldSimple>")
            at = mr.range.last + 1
        }
        if (at < r.text.length) sb.append(runXml(r.copy(text = r.text.substring(at))))
        return sb.toString()
    }

    private fun runXml(r: Run): String {
        val pr = StringBuilder()
        r.font?.let { pr.append("<w:rFonts w:ascii=\"${esc(it)}\" w:hAnsi=\"${esc(it)}\" w:cs=\"${esc(it)}\"/>") }
        if (r.b) pr.append("<w:b/>"); if (r.i) pr.append("<w:i/>"); if (r.strike) pr.append("<w:strike/>")
        if (r.color != 0) pr.append("<w:color w:val=\"${hex(r.color)}\"/>")
        if (r.size > 0f) pr.append("<w:sz w:val=\"${(r.size * 2).toInt()}\"/><w:szCs w:val=\"${(r.size * 2).toInt()}\"/>")
        if (r.u) pr.append("<w:u w:val=\"${listOf("single", "double", "dotted", "wave", "dash")[r.uStyle.coerceIn(0, 4)]}\"/>")
        if (r.spacing != 0f) pr.append("<w:spacing w:val=\"${Math.round(r.spacing * 20)}\"/>")
        if (r.smallCaps) pr.append("<w:smallCaps/>")
        if (r.hl != 0) pr.append("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"${hex(r.hl)}\"/>")
        if (r.va != 0) pr.append("<w:vertAlign w:val=\"${if (r.va == 1) "superscript" else "subscript"}\"/>")
        val body = StringBuilder()
        val parts = r.text.split('\n')
        parts.forEachIndexed { k, line ->
            line.split('\t').forEachIndexed { t, seg -> if (t > 0) body.append("<w:tab/>"); if (seg.isNotEmpty()) body.append("<w:t xml:space=\"preserve\">${esc(seg)}</w:t>") }
            if (k < parts.lastIndex) body.append("<w:br/>")
        }
        return "<w:r><w:rPr>$pr</w:rPr>$body</w:r>"
    }

    private fun imageXml(im: ImageBlock, n: Int): String {
        val cx = (im.frac * TEXT_WIDTH_EMU).toLong()
        val cy = (cx / im.aspect.coerceAtLeast(0.05f)).toLong()
        val crop = if (im.cropped) "<a:srcRect l=\"${Math.round(im.cropL * 100000)}\" t=\"${Math.round(im.cropT * 100000)}\" r=\"${Math.round(im.cropR * 100000)}\" b=\"${Math.round(im.cropB * 100000)}\"/>" else ""
        val rot = if (im.rotation != 0) " rot=\"${im.rotation * 60000L}\"" else ""
        val pic = "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">" +
            "<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"$n\" name=\"image$n.${im.ext}\"/><pic:cNvPicPr/></pic:nvPicPr>" +
            "<pic:blipFill><a:blip r:embed=\"rIdImg$n\"/>$crop<a:stretch><a:fillRect/></a:stretch></pic:blipFill>" +
            "<pic:spPr><a:xfrm$rot><a:off x=\"0\" y=\"0\"/><a:ext cx=\"$cx\" cy=\"$cy\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>" +
            "</a:graphicData></a:graphic>"
        if (im.wrap == 0) return "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"$cx\" cy=\"$cy\"/><wp:docPr id=\"$n\" name=\"Picture $n\"/>$pic</wp:inline></w:drawing></w:r></w:p>"
        val wrap = when (im.wrap) { 3, 4 -> "<wp:wrapNone/>"; 2 -> "<wp:wrapSquare wrapText=\"left\"/>"; else -> "<wp:wrapSquare wrapText=\"right\"/>" }
        val align = if (im.wrap == 2) "right" else "left"
        return "<w:p><w:r><w:drawing><wp:anchor simplePos=\"0\" relativeHeight=\"251659264\" behindDoc=\"${if (im.wrap == 3) 1 else 0}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">" +
            "<wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"margin\"><wp:align>$align</wp:align></wp:positionH>" +
            "<wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"$cx\" cy=\"$cy\"/>" +
            "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>$wrap<wp:docPr id=\"$n\" name=\"Picture $n\"/><wp:cNvGraphicFramePr/>$pic</wp:anchor></w:drawing></w:r></w:p>"
    }

    /** A text box / shape block as a DrawingML shape with a text body. */
    private fun textBoxXml(tb: TextBoxBlock, n: Int): String {
        val geom = listOf("rect", "roundRect", "ellipse", "line")[tb.shape.coerceIn(0, 3)]
        val cx = (0.7f * TEXT_WIDTH_EMU).toLong(); val cy = cx / 3
        val fill = if (tb.fill != 0) "<a:solidFill><a:srgbClr val=\"${hex(tb.fill)}\"/></a:solidFill>" else "<a:noFill/>"
        return "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"$cx\" cy=\"$cy\"/><wp:docPr id=\"$n\" name=\"TextBox $n\"/>" +
            "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">" +
            "<wps:wsp xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:cNvSpPr><a:spLocks noChangeAspect=\"1\"/></wps:cNvSpPr>" +
            "<wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"$cx\" cy=\"$cy\"/></a:xfrm><a:prstGeom prst=\"$geom\"><a:avLst/></a:prstGeom>$fill" +
            "<a:ln><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill></a:ln></wps:spPr>" +
            "<wps:txbx><w:txbxContent>" + tb.text.split("\n").joinToString("") { "<w:p><w:r><w:t xml:space=\"preserve\">${esc(it)}</w:t></w:r></w:p>" } + "</w:txbxContent></wps:txbx>" +
            "<wps:bodyPr rot=\"0\" vert=\"horz\"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    }

    private fun tableXml(t: TableData, textWidthPt: Float = 451.3f, notes: Int = 0, cellPara: (Para) -> String = { "" }): String {
        val total = Math.round(textWidthPt * 20)
        val cols = t.colCount.coerceAtLeast(1); val ws = t.fractions().map { Math.round(it * total) }
        val styleVal = listOf("single", "double", "dashed", "dotted", "single")[t.borderStyle.coerceIn(0, 4)]
        val sz = if (t.borderStyle == 4) 18 else 4
        val line = if (t.borders) "w:val=\"$styleVal\" w:sz=\"$sz\" w:space=\"0\" w:color=\"000000\"" else "w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\""
        val pad = Math.round(t.cellPad * 20); val padV = Math.round(t.cellPad * 10)
        val sb = StringBuilder("<w:tbl><w:tblPr><w:tblW w:w=\"$total\" w:type=\"dxa\"/><w:tblBorders>")
        for (side in listOf("top", "left", "bottom", "right", "insideH", "insideV")) sb.append("<w:$side $line/>")
        sb.append("</w:tblBorders><w:tblCellMar><w:top w:w=\"$padV\" w:type=\"dxa\"/><w:left w:w=\"$pad\" w:type=\"dxa\"/><w:bottom w:w=\"$padV\" w:type=\"dxa\"/><w:right w:w=\"$pad\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>")
        for (c in 0 until cols) sb.append("<w:gridCol w:w=\"${ws.getOrElse(c) { total / cols }}\"/>")
        sb.append("</w:tblGrid>")
        for ((r, row) in t.cells.withIndex()) {
            sb.append("<w:tr>")
            if (r == 0 && t.repeatHeader) sb.append("<w:trPr><w:tblHeader/></w:trPr>")
            var c = 0
            while (c < cols) {
                val covered = t.coveredBy(r, c)
                val span = t.spanAt(r, c)
                val wsum = (c until minOf(c + span.second, cols)).sumOf { ws.getOrElse(it) { total / cols } }
                sb.append("<w:tc><w:tcPr><w:tcW w:w=\"$wsum\" w:type=\"dxa\"/>")
                if (span.second > 1) sb.append("<w:gridSpan w:val=\"${span.second}\"/>")
                if (covered != null) sb.append("<w:vMerge/>") else if (span.first > 1) sb.append("<w:vMerge w:val=\"restart\"/>")
                t.shading[TableData.richKey(r, c)]?.let { sb.append("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"${hex(it)}\"/>") }
                when (t.textDir[TableData.richKey(r, c)]) { 1 -> sb.append("<w:textDirection w:val=\"btLr\"/>"); 2 -> sb.append("<w:textDirection w:val=\"tbRl\"/>") }
                sb.append("</w:tcPr>")
                if (covered == null) {
                    val text = row.getOrElse(c) { "" }
                    val rp = t.richAt(r, c)
                    if (rp != null) rp.filter { it.image == null && it.table == null }.forEach { sb.append(cellPara(it)) }
                    else for (ln in text.split("\n")) sb.append("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>${markedRunsXml(Run(ln), notes)}</w:p>")
                } else sb.append("<w:p/>")
                sb.append("</w:tc>")
                c += if (covered == null) span.second else 1
            }
            sb.append("</w:tr>")
        }
        return sb.append("</w:tbl>").toString()
    }

    /** A header / footer as WordprocessingML paragraphs: centred lines, {PAGE} / {PAGES} as fields. */
    private fun hfXml(tag: String, text: String, watermark: String = ""): String {
        val tok = Regex("\\{PAGES?}")
        val ps = text.split("\n").joinToString("") { line ->
            val parts = tok.split(line); val toks = tok.findAll(line).map { it.value }.toList()
            "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>" + parts.indices.joinToString("") { k ->
                (if (parts[k].isNotEmpty()) "<w:r><w:t xml:space=\"preserve\">${esc(parts[k])}</w:t></w:r>" else "") +
                    (toks.getOrNull(k)?.let { "<w:fldSimple w:instr=\" ${if (it == Notes.PAGE) "PAGE" else "NUMPAGES"} \"><w:r><w:t>1</w:t></w:r></w:fldSimple>" } ?: "")
            } + "</w:p>"
        }
        val mark = if (watermark.isBlank()) "" else watermarkXml(watermark)
        return "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:$tag xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" " +
            "xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\">$mark$ps</w:$tag>"
    }

    /** Word's text watermark: a WordArt shape behind the text, silver and half transparent, at 315° across the page. */
    private fun watermarkXml(text: String): String {
        val f = listOf("sum #0 0 10800", "prod #0 2 1", "sum 21600 0 @1", "sum 0 0 @2", "sum 21600 0 @3", "if @0 @3 0", "if @0 21600 @1", "if @0 0 @2",
            "if @0 @4 21600", "mid @5 @6", "mid @8 @5", "mid @7 @8", "mid @6 @7", "sum @6 0 @5").joinToString("") { "<v:f eqn=\"$it\"/>" }
        val w = (text.length * 52).coerceIn(150, 468)
        return "<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr><w:r><w:pict>" +
            "<v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" path=\"m@7,l@8,m@5,21600l@6,21600e\"><v:formulas>$f</v:formulas>" +
            "<v:path textpathok=\"t\" o:connecttype=\"custom\" o:connectlocs=\"@9,0;@10,10800;@11,21600;@12,10800\" o:connectangles=\"270,180,90,0\"/><v:textpath on=\"t\" fitshape=\"t\"/>" +
            "<o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>" +
            "<v:shape id=\"PowerPlusWaterMarkObject\" o:spid=\"_x0000_s2049\" type=\"#_x0000_t136\" style=\"position:absolute;margin-left:0;margin-top:0;width:${w}pt;height:${w / 4}pt;rotation:315;z-index:-251657216;" +
            "mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\" fillcolor=\"silver\" stroked=\"f\">" +
            "<v:fill opacity=\".5\"/><v:textpath style=\"font-family:&quot;Calibri&quot;;font-size:1pt\" string=\"${esc(text)}\"/></v:shape></w:pict></w:r></w:p>"
    }

    fun write(m: DocModel, out: OutputStream) {
        val images = m.paras.mapNotNull { it.image }
        // External links get a relationship each (rIdLink1...); "#name" links point at a bookmark inside the document.
        val links = m.paras.flatMap { p -> p.runs.mapNotNull { it.link } }.filter { !it.startsWith("#") }.distinct()
        val secHeads = listOf(m.header to m.footer) + m.sections.map { it.header to it.footer }
        val nSec = maxOf(secHeads.size, m.paras.count { it.sectionBreak } + 1)
        val multiSec = nSec > 1
        val hasHeader = secHeads.any { it.first.isNotBlank() } || m.watermark.isNotBlank(); val hasFooter = secHeads.any { it.second.isNotBlank() }; val notes = m.footnotes.toList()
        val secTypes = if (!multiSec) "" else (0 until nSec).joinToString("") { i ->
            (if (secHeads.getOrNull(i)?.first?.isNotBlank() == true || m.watermark.isNotBlank()) "<Override PartName=\"/word/headerS$i.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>" else "") +
            (if (secHeads.getOrNull(i)?.second?.isNotBlank() == true) "<Override PartName=\"/word/footerS$i.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>" else "")
        }
        val secRels = if (!multiSec) "" else (0 until nSec).joinToString("") { i ->
            (if (secHeads.getOrNull(i)?.first?.isNotBlank() == true || m.watermark.isNotBlank()) "<Relationship Id=\"rIdHdrS$i\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"headerS$i.xml\"/>" else "") +
            (if (secHeads.getOrNull(i)?.second?.isNotBlank() == true) "<Relationship Id=\"rIdFtrS$i\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footerS$i.xml\"/>" else "")
        }
        fun secRefs(i: Int): String {
            if (!multiSec) return (if (hasHeader) "<w:headerReference w:type=\"default\" r:id=\"rIdHdr\"/>" else "") + (if (hasFooter) "<w:footerReference w:type=\"default\" r:id=\"rIdFtr\"/>" else "")
            val h = secHeads.getOrNull(i)?.first.orEmpty(); val f = secHeads.getOrNull(i)?.second.orEmpty()
            return (if (h.isNotBlank() || m.watermark.isNotBlank()) "<w:headerReference w:type=\"default\" r:id=\"rIdHdrS$i\"/>" else "") +
                (if (f.isNotBlank()) "<w:footerReference w:type=\"default\" r:id=\"rIdFtrS$i\"/>" else "")
        }
        val lnNum = if (m.looks.page.lineNumbers) "<w:lnNumType w:countBy=\"1\" w:restart=\"newPage\"/>" else ""
        // With "different first page" the first page gets its own parts, written even when blank so it really is blank.
        val first = m.firstPage
        val comments = m.comments.filter { c -> m.paras.any { it === c.para } }
        var revId = 0
        val revDate = java.time.Instant.now().truncatedTo(java.time.temporal.ChronoUnit.SECONDS).toString()
        ZipOutputStream(out).use { z ->
            fun put(n: String, s: String) { z.putNextEntry(ZipEntry(n)); z.write(s.toByteArray()); z.closeEntry() }
            put("[Content_Types].xml", """<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>${if (hasHeader) "<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>" else ""}${if (hasFooter) "<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>" else ""}${if (first) "<Override PartName=\"/word/header2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/><Override PartName=\"/word/footer2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>" else ""}${if (notes.isNotEmpty()) "<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>" else ""}${if (comments.isNotEmpty()) "<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>" else ""}$secTypes</Types>""")
            put("_rels/.rels", """<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>""")
            put("word/_rels/document.xml.rels", """<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>${images.mapIndexed { k, im -> "<Relationship Id=\"rIdImg${k + 1}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image${k + 1}.${im.ext}\"/>" }.joinToString("")}${if (hasHeader) "<Relationship Id=\"rIdHdr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>" else ""}${if (hasFooter) "<Relationship Id=\"rIdFtr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>" else ""}${if (first) "<Relationship Id=\"rIdHdr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header2.xml\"/><Relationship Id=\"rIdFtr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer2.xml\"/>" else ""}${if (notes.isNotEmpty()) "<Relationship Id=\"rIdNotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>" else ""}${if (comments.isNotEmpty()) "<Relationship Id=\"rIdComments\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>" else ""}${links.mapIndexed { k, l -> "<Relationship Id=\"rIdLink${k + 1}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"${esc(l)}\" TargetMode=\"External\"/>" }.joinToString("")}$secRels</Relationships>""")
            if (comments.isNotEmpty()) put("word/comments.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">" +
                comments.mapIndexed { k, c -> "<w:comment w:id=\"$k\" w:author=\"${esc(c.author)}\"${if (c.date.isNotBlank()) " w:date=\"${esc(c.date)}\"" else ""} w:initials=\"${esc(c.author.split(' ').filter { it.isNotEmpty() }.joinToString("") { it.take(1) }.take(3))}\">" +
                    c.text.split("\n").joinToString("") { "<w:p><w:r><w:t xml:space=\"preserve\">${esc(it)}</w:t></w:r></w:p>" } + "</w:comment>" }.joinToString("") + "</w:comments>")
            if (!multiSec && hasHeader) put("word/header1.xml", hfXml("hdr", m.header, m.watermark))
            if (!multiSec && hasFooter) put("word/footer1.xml", hfXml("ftr", m.footer))
            if (multiSec) for (i in 0 until nSec) {
                val h = secHeads.getOrNull(i)?.first.orEmpty(); val f = secHeads.getOrNull(i)?.second.orEmpty()
                if (h.isNotBlank() || m.watermark.isNotBlank()) put("word/headerS$i.xml", hfXml("hdr", h, m.watermark))
                if (f.isNotBlank()) put("word/footerS$i.xml", hfXml("ftr", f))
            }
            if (first) { put("word/header2.xml", hfXml("hdr", m.firstHeader, m.watermark)); put("word/footer2.xml", hfXml("ftr", m.firstFooter)) }
            if (notes.isNotEmpty()) put("word/footnotes.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:footnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">" +
                "<w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>" +
                notes.mapIndexed { k, t -> "<w:footnote w:id=\"${k + 1}\"><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> ${esc(t)}</w:t></w:r></w:p></w:footnote>" }.joinToString("") + "</w:footnotes>")
            put("word/styles.xml", stylesXml(m))
            put("word/numbering.xml", """<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">${(0..DocLists.MAX).joinToString("", "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>", "</w:abstractNum>") { l -> "<w:lvl w:ilvl=\"$l\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"${DocLists.bullet(l)}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"${720 + 360 * l}\" w:hanging=\"360\"/></w:pPr></w:lvl>" }}${(0..DocLists.MAX).joinToString("", "<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>", "</w:abstractNum>") { l -> "<w:lvl w:ilvl=\"$l\"><w:start w:val=\"1\"/><w:numFmt w:val=\"${listOf("decimal", "lowerLetter", "lowerRoman")[l % 3]}\"/><w:lvlText w:val=\"%${l + 1}.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"${720 + 360 * l}\" w:hanging=\"360\"/></w:pPr></w:lvl>" }}<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>""")
            val sb = StringBuilder("""<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>""")
            images.forEachIndexed { k, im -> z.putNextEntry(ZipEntry("word/media/image${k + 1}.${im.ext}")); z.write(im.bytes); z.closeEntry() }
            var secIdx = 0
            for (p in m.paras) {
                val im = p.image; val tb = p.table
                if (im != null) { sb.append(imageXml(im, images.indexOf(im) + 1)); continue }
                if (p.textBox != null) { sb.append(textBoxXml(p.textBox!!, 500 + m.paras.indexOf(p))); continue }
                if (tb != null) { sb.append(tableXml(tb, m.looks.page.textWidth, notes.size) { cp -> cellParaXml(m, cp) }); continue }
                sb.append("<w:p><w:pPr>")
                sb.append("<w:pStyle w:val=\"${esc(styleIdFor(m, p))}\"/>")
                when (p.style) {
                    PStyle.BULLET -> sb.append("<w:numPr><w:ilvl w:val=\"${p.level.coerceIn(0, DocLists.MAX)}\"/><w:numId w:val=\"1\"/></w:numPr>")
                    PStyle.NUMBER -> sb.append("<w:numPr><w:ilvl w:val=\"${p.level.coerceIn(0, DocLists.MAX)}\"/><w:numId w:val=\"2\"/></w:numPr>")
                    else -> {}
                }
                if (p.pageBreak) sb.append("<w:pageBreakBefore/>")
                if (p.before != null || p.after != null || p.line != null)
                    sb.append("<w:spacing${p.before?.let { " w:before=\"${Math.round(it * 20)}\"" } ?: ""}${p.after?.let { " w:after=\"${Math.round(it * 20)}\"" } ?: ""}${p.line?.let { " w:line=\"${(it * 240).toInt()}\" w:lineRule=\"auto\"" } ?: ""}/>")
                if (p.indent != 0f || p.firstLine != 0f)
                    sb.append("<w:ind w:left=\"${(p.indent * 20).toInt()}\"${if (p.firstLine > 0) " w:firstLine=\"${(p.firstLine * 20).toInt()}\"" else if (p.firstLine < 0) " w:hanging=\"${(-p.firstLine * 20).toInt()}\"" else ""}/>")
                sb.append(when (p.align) { 1 -> "<w:jc w:val=\"center\"/>"; 2 -> "<w:jc w:val=\"right\"/>"; 3 -> "<w:jc w:val=\"both\"/>"; else -> "" })
                if (p.dropCap) sb.append("<w:framePr w:dropCap=\"drop\" w:lines=\"3\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\"/>")
                if (p.sectionBreak && multiSec) sb.append("<w:sectPr>${secRefs(secIdx)}$lnNum</w:sectPr>")
                sb.append("</w:pPr>")
                val myBookmarks = m.bookmarks.withIndex().filter { it.value.para === p }
                for ((bi, b) in myBookmarks) sb.append("<w:bookmarkStart w:id=\"${700 + bi}\" w:name=\"${esc(b.name)}\"/>")
                // A comment covers its whole paragraph (the file's own range is not kept when the text is edited here).
                val mine = comments.withIndex().filter { it.value.para === p }.map { it.index }
                for (k in mine) sb.append("<w:commentRangeStart w:id=\"$k\"/>")
                var openLink: String? = null
                fun linkTo(l: String?) {
                    if (l == openLink) return
                    if (openLink != null) sb.append("</w:hyperlink>")
                    if (l != null) sb.append(if (l.startsWith("#")) "<w:hyperlink w:anchor=\"${esc(l.drop(1))}\">" else "<w:hyperlink r:id=\"rIdLink${links.indexOf(l) + 1}\" w:history=\"1\">")
                    openLink = l
                }
                for (r in p.runs) if (r.text.isNotEmpty()) for ((t, n) in Notes.split(r.text, notes.size)) {
                    linkTo(if (n == 0) r.link else null)
                    if (n == 0 && r.rev != 0 && t.isNotEmpty()) {
                        // A tracked change: Word's w:ins / w:del around the run, deleted text as w:delText.
                        revId++
                        val attrs = "w:id=\"${1000 + revId}\" w:author=\"${esc(m.revAuthor)}\" w:date=\"$revDate\""
                        if (r.rev == 1) sb.append("<w:ins $attrs>${runXml(r.copy(text = t))}</w:ins>")
                        else sb.append("<w:del $attrs>${runXml(r.copy(text = t)).replace("<w:t ", "<w:delText ").replace("</w:t>", "</w:delText>")}</w:del>")
                    }
                    else if (n == 0) { if (t.isNotEmpty()) sb.append(fieldRunsXml(r.copy(text = t))) }
                    else sb.append("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"$n\"/></w:r>")
                }
                linkTo(null)
                for (k in mine) sb.append("<w:commentRangeEnd w:id=\"$k\"/><w:r><w:commentReference w:id=\"$k\"/></w:r>")
                for ((bi, _) in myBookmarks) sb.append("<w:bookmarkEnd w:id=\"${700 + bi}\"/>")
                sb.append("</w:p>")
                if (p.sectionBreak) secIdx++
            }
            if (m.paras.lastOrNull()?.table != null) sb.append("<w:p/>")
            val pg = m.looks.page
            fun tw(v: Float) = Math.round(v * 20)
            sb.append("<w:sectPr>${secRefs(nSec - 1)}${if (!multiSec && first) "<w:headerReference w:type=\"first\" r:id=\"rIdHdr1\"/><w:footerReference w:type=\"first\" r:id=\"rIdFtr1\"/>" else ""}<w:pgSz w:w=\"${tw(pg.wPt)}\" w:h=\"${tw(pg.hPt)}\"${if (pg.wPt > pg.hPt) " w:orient=\"landscape\"" else ""}/><w:pgMar w:top=\"${tw(pg.top)}\" w:right=\"${tw(pg.right)}\" w:bottom=\"${tw(pg.bottom)}\" w:left=\"${tw(pg.left)}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>${if (pg.cols > 1) "<w:cols w:num=\"${pg.cols}\" w:space=\"${tw(pg.colGap)}\"/>" else ""}$lnNum${if (!multiSec && first) "<w:titlePg/>" else ""}</w:sectPr></w:body></w:document>")
            put("word/document.xml", sb.toString())
        }
    }

    fun readText(input: InputStream, markdown: Boolean): DocModel {
        val bytes = input.readBounded(TEXT_LIMIT) ?: throw java.io.IOException("This file is too large to open")
        val lines = Formats.decodeText(bytes).removePrefix("\uFEFF").split("\n").map { it.trimEnd('\r') }
        if (!markdown) return DocModel(lines.flatMap { cutLongLine(it) })
        val out = ArrayList<Para>()
        // Footnote definitions "[^1]: text" (anywhere) become footnotes; "[^1]" in the text becomes the mark ¹.
        val defs = HashMap<Int, String>()
        val defRe = Regex("^\\[\\^(\\d+)]:\\s?(.*)$")
        // Nested list items are indented: a tab or 2+ spaces per level (4 is usual; 2 is common too).
        fun mdLevel(line: String): Int { val ws = line.takeWhile { it == ' ' || it == '\t' }; val cols = ws.fold(0) { a, c -> a + if (c == '\t') 4 else 1 }; return (if (cols >= 4 || cols == 0) cols / 4 else cols / 2).coerceIn(0, DocLists.MAX) }
        var k = 0
        while (k < lines.size) {
            val l = lines[k]
            if (l.trimStart().startsWith("```") || l.trimStart().startsWith("~~~")) {   // a fenced code block: each line a Code paragraph, as written
                val fence = l.trimStart().take(3); k++
                while (k < lines.size && !lines[k].trimStart().startsWith(fence)) { out += Para(PStyle.CODE, lines[k]); k++ }
                k++; continue
            }
            val def = defRe.matchEntire(l.trim())
            if (def != null) { def.groupValues[1].toIntOrNull()?.let { defs[it] = def.groupValues[2] }; k++; continue }
            val t = l.trimStart()
            // Pipe table: a header row, a --- separator row, then body rows.
            if (t.startsWith("|") && k + 1 < lines.size && Regex("^\\s*\\|?\\s*:?-{3,}.*").matches(lines[k + 1])) {
                fun cells(row: String) = row.trim().removePrefix("|").removeSuffix("|").split(Regex("(?<!\\\\)\\|")).map { it.trim().replace("\\|", "|") }
                val rows = ArrayList<List<String>>(); rows += cells(l); k += 2
                while (k < lines.size && lines[k].trimStart().startsWith("|")) { rows += cells(lines[k]); k++ }
                val cols = rows.maxOf { it.size }
                out += Para().also { it.table = TableData(rows.map { r -> r + List(cols - r.size) { "" } }) }
                continue
            }
            k++
            if (t.isEmpty()) continue   // blank lines only separate blocks
            out += when {
                Regex("^#{6} .*").matches(t) -> Para(PStyle.H6, mdInline(t.substringAfter(' ')))
                Regex("^#{5} .*").matches(t) -> Para(PStyle.H5, mdInline(t.substringAfter(' ')))
                Regex("^#{4} .*").matches(t) -> Para(PStyle.H4, mdInline(t.substringAfter(' ')))
                t.startsWith("### ") -> Para(PStyle.H3, mdInline(t.drop(4)))
                t.startsWith("## ") -> Para(PStyle.H2, mdInline(t.drop(3)))
                t.startsWith("# ") -> Para(PStyle.H1, mdInline(t.drop(2)))
                t.startsWith("- ") || t.startsWith("* ") || t.startsWith("+ ") -> Para(PStyle.BULLET, mdInline(t.drop(2).removePrefix("[ ] ").removePrefix("[x] "))).also { it.level = mdLevel(l) }
                t.startsWith("> ") -> Para(PStyle.QUOTE, mdInline(t.drop(2)))
                Regex("^\\d+[.)] .*").matches(t) -> Para(PStyle.NUMBER, mdInline(t.substringAfter(' '))).also { it.level = mdLevel(l) }
                else -> Para(PStyle.BODY, mdInline(t))
            }
        }
        return DocModel(out).also { m -> if (defs.isNotEmpty()) m.footnotes.addAll((1..defs.keys.max()).map { defs[it] ?: "" }) }
    }

    private val FOOTREF = Regex("^\\[\\^(\\d+)]")

    /** Inline Markdown: **bold** / __bold__, *italic* / _italic_, ~~strike~~, `code` and [links](url) become formatted runs. */
    internal fun mdInline(s: String): List<Run> {
        val out = ArrayList<Run>(); val sb = StringBuilder(); var b = false; var i = false; var st = false; var link: String? = null; var k = 0
        fun flush() { if (sb.isNotEmpty()) { out += Run(sb.toString(), b, i, strike = st, link = link); sb.clear() } }
        while (k < s.length) {
            val c = s[k]
            when {
                c == '\\' && k + 1 < s.length -> { sb.append(s[k + 1]); k += 2 }
                (s.startsWith("**", k) || s.startsWith("__", k)) -> { flush(); b = !b; k += 2 }
                s.startsWith("~~", k) -> { flush(); st = !st; k += 2 }
                c == '*' || (c == '_' && ((k == 0 || !s[k - 1].isLetterOrDigit()) || (k + 1 >= s.length || !s[k + 1].isLetterOrDigit()))) -> { flush(); i = !i; k++ }
                c == '`' -> { val e = s.indexOf('`', k + 1); if (e > k) { sb.append(s, k + 1, e); k = e + 1 } else { sb.append(c); k++ } }
                c == '[' && FOOTREF.find(s.substring(k)) != null -> {
                    val mt = FOOTREF.find(s.substring(k))!!; sb.append(Notes.sup(mt.groupValues[1].toInt())); k += mt.value.length
                }
                c == '[' -> {
                    val close = s.indexOf("](", k); val end = if (close > 0) s.indexOf(')', close) else -1
                    if (close > k && end > close) {
                        flush(); val url = s.substring(close + 2, end).trim()
                        out += mdInline(s.substring(k + 1, close)).map { it.copy(link = url.ifEmpty { null }) }; k = end + 1
                    } else { sb.append(c); k++ }
                }
                else -> { sb.append(c); k++ }
            }
        }
        flush()
        return Runs.norm(out)
    }

    fun toMarkdown(m0: DocModel): String {
        val m = m0.accepted()
        // Blocks are separated by a blank line (otherwise Markdown joins consecutive lines into one paragraph); list items stay together.
        val kept = m.paras.filter { it.image == null }
        val sb = StringBuilder(); var n = 0
        val mdNums = DocLists.numbers(m.paras)
        kept.forEachIndexed { idx, p ->
            val prevCode = idx > 0 && kept[idx - 1].style == PStyle.CODE && kept[idx - 1].table == null
            val isCode = p.style == PStyle.CODE && p.table == null
            if (prevCode && !isCode) sb.append("\n```")
            val tight = idx > 0 && (DocLists.isList(p) && DocLists.isList(kept[idx - 1]) || isCode && prevCode)
            if (idx > 0) sb.append(if (tight) "\n" else "\n\n")
            // Consecutive Code paragraphs are one fenced block, written as they are (no escaping inside a fence).
            if (isCode) { if (!prevCode) sb.append("```\n"); sb.append(p.text); if (idx == kept.lastIndex) sb.append("\n```"); return@forEachIndexed }
            val t = p.table
            if (t != null) {
                fun cell(x: String) = x.replace("\n", " ").replace("|", "\\|")
                val rows = t.cells.map { r -> "| " + r.joinToString(" | ") { cell(it) } + " |" }
                sb.append((listOf(rows.first(), "|" + " --- |".repeat(t.colCount)) + rows.drop(1)).joinToString("\n")); n = 0; return@forEachIndexed
            }
            n = if (p.style == PStyle.NUMBER) mdNums[m.paras.indexOf(p)] else 0
            // Markdown characters in the text are escaped (mdInline reads a backslash-escaped character literally): unescaped, "2*3" came back as "23" with
            // an italic run (EditingFeaturesTest.markdownKeepsLiteralAsterisksAndUnderscores).
            val txt = p.runs.joinToString("") { r -> var x = r.text.replace(Regex("[\\\\*_`\\[~]")) { "\\" + it.value }
                if (x.isBlank()) x else { if (r.i) x = "*$x*"; if (r.b) x = "**$x**"; if (r.strike) x = "~~$x~~"; r.link?.let { x = "[$x]($it)" }; x } }
                .let { x -> Notes.split(x, m.footnotes.size).joinToString("") { (t, n) -> if (n == 0) t else "[^$n]" } }
                // A line that starts like a heading, list, quote or table would come back as one: escape that first character.
                .let { x -> val lead = x.length - x.trimStart().length; val y = x.substring(lead)
                    when {
                        y.isNotEmpty() && y[0] in "#->+|" -> x.substring(0, lead) + "\\" + y
                        Regex("^\\d+[.)](\\s.*)?$").matches(y) -> x.substring(0, lead) + y.replaceFirst(Regex("^(\\d+)([.)])"), "$1\\\\$2")
                        else -> x
                    } }
            sb.append(when (p.style) {
                PStyle.TITLE, PStyle.H1 -> "# $txt"; PStyle.H2 -> "## $txt"; PStyle.H3 -> "### $txt"; PStyle.H4 -> "#### $txt"; PStyle.H5 -> "##### $txt"; PStyle.H6 -> "###### $txt"; PStyle.SUBTITLE -> "*$txt*"
                PStyle.BULLET -> "    ".repeat(p.level) + "- $txt"; PStyle.NUMBER -> "    ".repeat(p.level) + "$n. $txt"; PStyle.QUOTE -> "> $txt"; else -> txt
            })
        }
        m.footnotes.forEachIndexed { i, t -> sb.append(if (i == 0) "\n\n" else "\n").append("[^${i + 1}]: ").append(t) }
        return sb.append("\n").toString()
    }

    fun toPlain(m0: DocModel) = m0.accepted().let { m ->
        val sb = StringBuilder()
        for ((k, p) in m.flatText().withIndex()) { if (k > 0 && !p.joined) sb.append('\n'); Runs.plain(p.runs).let { sb.append(it) } }
        sb.toString() +
        (if (m.footnotes.isEmpty()) "" else "\n\n" + m.footnotes.mapIndexed { i, t -> "${Notes.sup(i + 1)} $t" }.joinToString("\n")) }
}
