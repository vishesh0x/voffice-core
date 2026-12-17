package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream
import java.io.OutputStream
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** OpenDocument text (.odt), spreadsheet (.ods) and presentation (.odp) support. */
object Odf {
    /** The label of item [n] of a numbered list level (style:num-format 1 / a / A / i / I, with its prefix and suffix). */
    fun listNumber(level: Node, n: Int): String {
        fun roman(v: Int): String { val vals = intArrayOf(1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1); val syms = arrayOf("m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i")
            var x = v; val sb = StringBuilder(); for (k in vals.indices) while (x >= vals[k]) { sb.append(syms[k]); x -= vals[k] }; return sb.toString() }
        fun alpha(v: Int): String { var x = v; val sb = StringBuilder(); while (x > 0) { x--; sb.insert(0, 'a' + x % 26); x /= 26 }; return sb.toString() }
        val core = when (level.attr("style:num-format")) { "a" -> alpha(n); "A" -> alpha(n).uppercase(); "i" -> roman(n); "I" -> roman(n).uppercase(); "" -> ""; else -> n.toString() }
        return (level.attr("style:num-prefix") ?: "") + core + (level.attr("style:num-suffix") ?: "")
    }

    /** Element id -> the click (1, 2...) on which an entrance effect of the page's main sequence shows it. */
    internal fun clickBuilds(page: Node): Map<String, Pair<Int, Int>> {
        val main = page.all("anim:seq").firstOrNull { it.attr("presentation:node-type") == "main-sequence" } ?: return emptyMap()
        val out = HashMap<String, Pair<Int, Int>>()
        main.kids("anim:par").forEachIndexed { i, click ->
            for (eff in click.all("anim:par").filter { it.attr("presentation:preset-class") == "entrance" })
                for (t in descendants(eff)) t.attr("smil:targetElement")?.let { out.putIfAbsent(it, (i + 1) to Effects.fromOdf(eff.attr("presentation:preset-id"))) }
        }
        return out
    }
    private fun descendants(n: Node): Sequence<Node> = sequence { for (c in n.children) { yield(c); yieldAll(descendants(c)) } }

    private const val NS = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" " +
        "xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" " +
        "xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" " +
        "xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:version=\"1.2\""
    private const val HDR = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>"

    private fun content(z: Map<String, ByteArray>) = parseXml(z["content.xml"] ?: throw java.io.IOException("Not an OpenDocument file"), mixed = true)

    /** Plain text of a paragraph-like node (keeps spaces/tabs). */
    /**
     * Rejects tracked changes in the body: text between the change-start and change-end of an insertion goes, and the text of a
     * deletion comes back where its text:change mark is.
     */
    private fun rejectRegions(root: Node, regions: List<Node>) {
        val kind = HashMap<String, String>(); val deleted = HashMap<String, String>()
        for (r in regions) {
            val id = r.attr("text:id") ?: r.attr("xml:id") ?: continue
            val ins = r.child("text:insertion"); val del = r.child("text:deletion")
            when { ins != null -> kind[id] = "ins"; del != null -> { kind[id] = "del"; deleted[id] = del.kids("text:p").joinToString(" ") { ptext(it) } } }
        }
        var skipping: String? = null
        fun walk(n: Node) {
            val out = ArrayList<Node>()
            for (c in n.children) {
                val id = c.attr("text:change-id")
                when {
                    c.name == "text:change-start" && id != null && kind[id] == "ins" -> skipping = id
                    c.name == "text:change-end" && id != null && id == skipping -> skipping = null
                    c.name == "text:change" && id != null && kind[id] == "del" -> if (skipping == null) out += Node("#text", emptyMap()).also { it.text = deleted[id].orEmpty() }
                    c.name == "text:tracked-changes" -> {}
                    skipping != null && c.name == "#text" -> {}
                    else -> { walk(c); out += c }
                }
            }
            n.children.clear(); n.children.addAll(out)
        }
        root.all("office:text").firstOrNull()?.let { walk(it) }
    }

    /** Text between an annotation named [name] and its office:annotation-end in paragraph [p] (the commented words). */
    private fun quoteOf(p: Node, name: String): String {
        val sb = StringBuilder(); var on = false
        fun walk(n: Node) {
            for (c in n.children) when {
                c.name == "office:annotation" && c.attr("office:name") == name -> on = true
                c.name == "office:annotation-end" && c.attr("office:name") == name -> on = false
                c.name == "office:annotation" || c.name == "text:note" -> {}
                c.name == "#text" -> if (on) sb.append(c.text)
                else -> walk(c)
            }
        }
        walk(p); return sb.toString().trim()
    }

    /** Text of a header / footer paragraph with its page fields as {PAGE} / {PAGES}. */
    private fun fieldText(n: Node): String = buildString {
        for (c in n.children) when (c.name) {
            "#text" -> append(c.text)
            "text:page-number" -> append(Notes.PAGE)
            "text:page-count" -> append(Notes.PAGES)
            "text:tab" -> append('\t')
            "text:s" -> append(" ".repeat(c.attr("text:c")?.toIntOrNull() ?: 1))
            "svg:desc", "svg:title" -> {}   // a picture's alt text, not text on the page
            else -> append(fieldText(c))
        }
    }

    private fun ptext(n: Node): String {
        val sb = StringBuilder()
        for (c in n.children) when (c.name) {
            "#text" -> sb.append(c.text); "text:s" -> sb.append(" ".repeat(c.attr("text:c")?.toIntOrNull() ?: 1))
            "text:tab" -> sb.append('\t'); "text:line-break" -> sb.append(' '); "text:note", "office:annotation", "svg:desc", "svg:title" -> {}
            else -> sb.append(ptext(c))
        }
        return sb.toString()
    }

    // ------------------------------------------------------------------ ODT
    private data class F(val b: Boolean = false, val i: Boolean = false, val u: Boolean = false, val size: Float = 0f, val color: Int = 0, val font: String? = null, val s: Boolean = false,
                         val hl: Int = 0, val va: Int = 0, val link: String? = null, val uStyle: Int = 0, val spacing: Float = 0f, val smallCaps: Boolean = false) {
        fun run(t: String) = Run(t, b, i, u, size = size, color = color, font = font, strike = s, hl = hl, va = va, link = link,
            uStyle = uStyle, spacing = spacing, smallCaps = smallCaps)
        /** A nested span: its own settings win, the outer ones fill the rest. */
        fun with(o: F) = F(b || o.b, i || o.i, u || o.u, if (o.size > 0f) o.size else size, if (o.color != 0) o.color else color, o.font ?: font, s || o.s,
            if (o.hl != 0) o.hl else hl, if (o.va != 0) o.va else va, o.link ?: link,
            if (o.u) o.uStyle else uStyle, if (o.spacing != 0f) o.spacing else spacing, smallCaps || o.smallCaps)
    }
    private fun hexColor(v: String?): Int = v?.takeIf { it.startsWith("#") && it.length == 7 }?.let { (0xFF000000L or it.drop(1).toLong(16)).toInt() } ?: 0
    /** style:text-position: "super 58%", "sub 58%", or a raise in percent ("33% 58%", "-33% 58%"). */
    private fun position(v: String?): Int {
        val first = v?.trim()?.substringBefore(' ') ?: return 0
        return when { first == "super" -> 1; first == "sub" -> 2; else -> first.removeSuffix("%").toFloatOrNull()?.let { if (it > 0f) 1 else if (it < 0f) 2 else 0 } ?: 0 }
    }

    /** Reads an .odt; tracked changes are accepted, or rejected with [rejectChanges] (the document as it was before them). */
    fun readOdt(input: InputStream, rejectChanges: Boolean = false): DocModel {
        val z = readZip(input); val root = content(z)
        val regions = root.all("text:changed-region").toList()
        if (rejectChanges && regions.isNotEmpty()) rejectRegions(root, regions)
        val fmt = HashMap<String, F>(); val alignOf = HashMap<String, Int>()
        val colWidth = HashMap<String, Float>(); val cellLines = HashMap<String, Boolean>()
        // Property nodes by style name, for graphic (picture / text box), table-cell and paragraph settings.
        val graphicProps = HashMap<String, Node>(); val cellProps = HashMap<String, Node>(); val paraPropsOf = HashMap<String, Node>()
        val styleDisplay = HashMap<String, String>(); val styleMaster = HashMap<String, String>()
        for (st in root.all("style:style") + (z["styles.xml"]?.let { runCatching { parseXml(it) }.getOrNull() }?.all("style:style") ?: emptySequence())) {
            val name = st.attr("style:name") ?: continue
            st.attr("style:display-name")?.let { styleDisplay[name] = it }
            st.attr("style:master-page-name")?.let { styleMaster[name] = it }
            st.child("style:text-properties")?.let { tp ->
                val w = tp.attr("fo:font-weight")
                val under = tp.attr("style:text-underline-style") ?: "none"
                fmt[name] = F(w == "bold" || (w?.toIntOrNull() ?: 0) >= 600, tp.attr("fo:font-style") == "italic", under != "none",
                    size = tp.attr("fo:font-size")?.takeIf { !it.endsWith("%") }?.let { pt(it) } ?: 0f,
                    color = tp.attr("fo:color")?.takeIf { it.startsWith("#") && it.length == 7 }?.let { (0xFF000000L or it.drop(1).toLong(16)).toInt() } ?: 0,
                    font = tp.attr("style:font-name"), s = (tp.attr("style:text-line-through-style") ?: "none") != "none",
                    hl = hexColor(tp.attr("fo:background-color")), va = position(tp.attr("style:text-position")),
                    uStyle = when {
                        tp.attr("style:text-underline-type") == "double" -> 1
                        under == "dotted" -> 2; under == "wave" -> 3
                        under == "dashed" || under == "long-dash" || under == "dot-dash" || under == "dot-dot-dash" -> 4
                        else -> 0
                    },
                    spacing = tp.attr("fo:letter-spacing")?.takeIf { it != "normal" }?.let { pt(it) } ?: 0f,
                    smallCaps = tp.attr("fo:font-variant") == "small-caps" || tp.attr("style:font-variant") == "small-caps")
            }
            st.child("style:table-column-properties")?.let { cp -> (cp.attr("style:rel-column-width")?.removeSuffix("*")?.toFloatOrNull() ?: cp.attr("style:column-width")?.let { pt(it) })?.let { colWidth[name] = it } }
            st.child("style:table-cell-properties")?.let { cp ->
                cellProps[name] = cp
                // A cell draws a line if fo:border or any of its sides is a visible border.
                cellLines[name] = listOf("fo:border", "fo:border-top", "fo:border-bottom", "fo:border-left", "fo:border-right").any { k -> cp.attr(k)?.let { it != "none" && !it.startsWith("0pt") && !it.startsWith("0in") && !it.startsWith("0cm") } == true }
            }
            st.child("style:graphic-properties")?.let { graphicProps[name] = it }
            st.child("style:paragraph-properties")?.let { pp ->
                paraPropsOf[name] = pp
                pp.attr("fo:text-align")?.let { a -> alignOf[name] = when (a) { "center" -> 1; "end", "right" -> 2; "justify" -> 3; else -> 0 } }
            }
        }
        val notes = ArrayList<String>()
        class Pending(val author: String, val date: String, val text: String, val name: String?)
        var pending = ArrayList<Pending>()   // comments met in the paragraph being read
        val comments = ArrayList<Comment>()
        var pendingBookmarks = ArrayList<String>()   // bookmarks met in the paragraph being read
        val orphanBookmarks = ArrayList<String>()    // bookmarks between blocks: they belong to the next block
        val bookmarksOut = ArrayList<Bookmark>()
        fun attachBookmarks(names: List<String>, para: Para?) {
            if (para == null) return
            for (n in names) if (n.isNotBlank() && bookmarksOut.none { it.name.equals(n, ignoreCase = true) }) bookmarksOut += Bookmark(n, para)
        }
        fun inline(n: Node, f: F, out: MutableList<Run>) {
            for (c in n.children) when (c.name) {
                "office:annotation" -> pending += Pending(c.child("dc:creator")?.let { ptext(it) }.orEmpty(), c.child("dc:date")?.let { ptext(it) }.orEmpty(),
                    c.kids("text:p").joinToString("\n") { ptext(it) }.trim(), c.attr("office:name"))
                "text:note" -> {   // footnote or endnote: its mark in the text, its body in the notes
                    notes += c.child("text:note-body")?.all("text:p")?.joinToString("\n") { ptext(it) }?.trim().orEmpty()
                    out += f.run(Notes.sup(notes.size))
                }
                "#text" -> if (c.text.isNotEmpty()) out += f.run(c.text)
                "text:span" -> { val sf = fmt[c.attr("text:style-name")]; inline(c, if (sf == null) f else f.with(sf), out) }
                "text:a" -> inline(c, f.copy(link = c.attr("xlink:href")), out)
                "text:s" -> out += f.run(" ".repeat(c.attr("text:c")?.toIntOrNull() ?: 1))
                "text:tab" -> out += f.run("\t")
                "text:line-break" -> out += f.run("\n")
                "text:bookmark", "text:bookmark-start" -> c.attr("text:name")?.let { if (it !in pendingBookmarks) pendingBookmarks += it }
                else -> {}
            }
        }
        // Automatic styles (P1, T2...) inherit from named ones ("Title", "Heading_20_1", "Quotations"): follow the parents.
        val styleRoots = listOfNotNull(root, z["styles.xml"]?.let { runCatching { parseXml(it) }.getOrNull() })
        val parentOf = HashMap<String, String>()
        for (r in styleRoots) for (st in r.all("style:style")) { val n = st.attr("style:name") ?: continue; st.attr("style:parent-style-name")?.let { parentOf.putIfAbsent(n, it) } }
        fun lineage(sn: String): List<String> { val out = ArrayList<String>(); var cur: String? = sn; while (cur != null && out.size < 12) { out += cur; cur = parentOf[cur] }; return out }
        val numberedLists = HashSet<String>()
        for (r in styleRoots) for (ls in r.all("text:list-style")) if (ls.children.firstOrNull()?.name == "text:list-level-style-number") ls.attr("style:name")?.let { numberedLists += it }

        val paras = ArrayList<Para>()
        val looks = OdtLooks(z, root)
        val paraMaster = java.util.IdentityHashMap<Para, String>()   // master page named by a paragraph's style, if any
        val sectionEnds = ArrayList<Int>()   // paras.size at the end of each top-level text:section
        /** A graphic / table-cell property of a style or its nearest parent that sets it. */
        fun propAttr(props: Map<String, Node>, styleName: String?, attr: String): String? =
            styleName?.let { sn -> lineage(sn).firstNotNullOfOrNull { props[it]?.attr(attr) } }
        fun graphicAttr(styleName: String?, attr: String) = propAttr(graphicProps, styleName, attr)
        fun cellAttr(styleName: String?, attr: String) = propAttr(cellProps, styleName, attr)
        /** The custom style id a paragraph style chain names (our writer's "VofficeCustom_…" marker), or null. */
        fun customIdOf(sn: String): String? = lineage(sn).firstOrNull { it.startsWith("VofficeCustom_") }
            ?.let { DocModel.CUSTOM_PREFIX + (styleDisplay[it] ?: it.removePrefix("VofficeCustom_").replace("_20_", " ")) }
        fun imageFrom(fr: Node): ImageBlock? {
            val bytes = z[fr.child("draw:image")?.attr("xlink:href")?.removePrefix("./") ?: return null] ?: return null
            val frameW = pt(fr.attr("svg:width")); val frameH = pt(fr.attr("svg:height"))
            val frac = frameW?.let { (it / 481.9f).coerceIn(0.1f, 1f) } ?: 0.6f   // 17 cm text width
            val img = runCatching { ImageBlock.from(bytes, frac) }.getOrNull() ?: return null
            val gs = fr.attr("draw:style-name")
            // Crop: fo:clip="rect(top right bottom left)", in percent of the picture or as lengths cropped off each side.
            val clip = graphicAttr(gs, "fo:clip") ?: fr.attr("fo:clip")
            clip?.let { v ->
                val parts = v.substringAfter('(').substringBefore(')').trim().split(Regex("[\\s,]+")).filter { it.isNotEmpty() }
                if (parts.size == 4) {
                    fun amount(s: String, frame: Float?, other: String): Float {
                        if (s.endsWith("%")) return (s.dropLast(1).toFloatOrNull() ?: 0f) / 100f
                        val len = pt(s) ?: return 0f
                        // The frame holds what is left after cropping, so the whole side is frame + both crops.
                        val whole = (frame ?: 0f) + len + (pt(other) ?: 0f)
                        return if (whole > 0f) len / whole else 0f
                    }
                    img.cropT = amount(parts[0], frameH, parts[2]).coerceIn(0f, 0.9f); img.cropB = amount(parts[2], frameH, parts[0]).coerceIn(0f, 0.9f)
                    img.cropR = amount(parts[1], frameW, parts[3]).coerceIn(0f, 0.9f); img.cropL = amount(parts[3], frameW, parts[1]).coerceIn(0f, 0.9f)
                }
            }
            // Rotation: draw:transform="rotate(angle)"; ODF angles are radians, a larger value is read as degrees.
            Regex("rotate\\(\\s*(-?[0-9.]+)").find(fr.attr("draw:transform") ?: "")?.groupValues?.get(1)?.toFloatOrNull()?.let { a ->
                img.rotation = ((Math.round(if (kotlin.math.abs(a) <= 6.3f) Math.toDegrees(a.toDouble()).toFloat() else a) % 360) + 360) % 360
            }
            // Wrap: style:wrap names the side the text runs on, so "left" is a picture floated right.
            img.wrap = when (graphicAttr(gs, "style:wrap")) {
                "run-through" -> if (graphicAttr(gs, "style:run-through") == "background") 3 else 4
                "left" -> 2; "right" -> 1
                "parallel", "dynamic", "biggest" -> if (graphicAttr(gs, "style:horizontal-pos") == "right") 2 else 1
                else -> if (fr.attr("text:anchor-type") == "paragraph" || fr.attr("text:anchor-type") == "page")
                    when (graphicAttr(gs, "style:horizontal-pos")) { "left" -> 1; "right" -> 2; else -> 0 } else 0
            }
            if (fr.attr("text:anchor-type") == "as-char" && img.wrap in 1..2) img.wrap = 0   // inline pictures do not float
            return img
        }
        fun imageIn(p: Node): ImageBlock? = p.all("draw:frame").firstOrNull { it.child("draw:image") != null }?.let { imageFrom(it) }
        /** Text boxes / shapes in a paragraph (a frame holding a picture is a picture, not a text box). */
        fun textBoxesIn(p: Node): List<TextBoxBlock> {
            val out = ArrayList<TextBoxBlock>()
            for (sh in descendants(p)) {
                if (sh.name !in setOf("draw:frame", "draw:rect", "draw:ellipse", "draw:line", "draw:custom-shape")) continue
                if (sh.child("draw:image") != null) continue
                val tb = sh.child("draw:text-box")
                if (sh.name == "draw:frame" && tb == null) continue
                val gs = sh.attr("draw:style-name")
                val geom = sh.child("draw:enhanced-geometry")?.attr("draw:type")
                val shape = when {
                    sh.name == "draw:line" || geom == "line" -> 3
                    sh.name == "draw:ellipse" || geom == "ellipse" -> 2
                    (pt(graphicAttr(gs, "draw:corner-radius")) ?: 0f) > 0f || geom == "round-rectangle" -> 1
                    else -> 0
                }
                val text = (tb ?: sh).let { host -> descendants(host).filter { it.name == "text:p" || it.name == "text:h" }
                    .joinToString("\n") { ptext(it) } }.trim('\n')
                val fill = if (graphicAttr(gs, "draw:fill") == "none") 0 else hexColor(graphicAttr(gs, "draw:fill-color") ?: sh.attr("draw:fill-color"))
                if (text.isNotBlank() || shape == 3 || fill != 0) out += TextBoxBlock(text, shape, fill)
            }
            return out
        }
        var listDepth = 0
        fun block(n: Node, list: String?, top: Boolean = false) {
            for (c in n.children) when (c.name) {
                "text:h", "text:p" -> {
                    val sn = c.attr("text:style-name") ?: ""
                    val names = lineage(sn).map { it.replace("_20_", " ").lowercase() }
                    val style = when {
                        c.name == "text:h" -> PStyle.heading((c.attr("text:outline-level")?.toIntOrNull() ?: 1).coerceIn(1, 6))
                        names.any { it == "title" } -> PStyle.TITLE
                        names.any { it == "subtitle" } -> PStyle.SUBTITLE
                        names.any { it == "preformatted text" || it == "source text" } -> PStyle.CODE
                        names.any { it == "heading 1" } -> PStyle.H1
                        names.any { it == "heading 2" } -> PStyle.H2
                        names.any { it == "heading 3" } -> PStyle.H3
                        names.any { it == "heading 4" } -> PStyle.H4
                        names.any { it == "heading 5" } -> PStyle.H5
                        names.any { it == "heading 6" } -> PStyle.H6
                        names.any { it.startsWith("heading ") } -> PStyle.H4
                        names.any { it.contains("quot") } -> PStyle.QUOTE
                        list != null -> if (list in numberedLists) PStyle.NUMBER else PStyle.BULLET
                        else -> PStyle.BODY
                    }
                    pending = ArrayList(); pendingBookmarks = ArrayList()
                    val runs = ArrayList<Run>(); inline(c, F(), runs)   // the paragraph's own weight and slant are part of its look
                    val here = pending; val marksHere = pendingBookmarks
                    val img = imageIn(c); val boxes = textBoxesIn(c)
                    val created = ArrayList<Para>()
                    if (runs.any { it.text.isNotBlank() } || (img == null && boxes.isEmpty()))
                        created += Para(style, Runs.norm(runs)).also { p ->
                            // A custom style or a caption keeps its own id, so its look and kind survive; other styles keep the file's name.
                            p.styleId = customIdOf(sn) ?: if (lineage(sn).any { it == DocModel.CAPTION_ID }) DocModel.CAPTION_ID else sn.ifEmpty { null }
                            p.align = lineage(sn).firstNotNullOfOrNull { alignOf[it] } ?: looks.look(sn.ifEmpty { null }).align.takeIf { it >= 0 } ?: 0
                            if (looks.breaksBefore(sn) && paras.isNotEmpty()) p.pageBreak = true
                            if (lineage(sn).any { paraPropsOf[it]?.child("style:drop-cap") != null }) p.dropCap = true
                            if (list == null) looks.indents(sn).let { (l, f) -> p.indent = l; p.firstLine = f }
                            else if (style == PStyle.BULLET || style == PStyle.NUMBER) p.level = listDepth.coerceIn(0, DocLists.MAX)
                        }
                    if (img != null) created += Para().also { it.image = img }
                    for (tb in boxes) created += Para().also { it.textBox = tb }
                    val master = lineage(sn).firstNotNullOfOrNull { styleMaster[it] }
                    for (p in created) { paras += p; if (master != null) paraMaster[p] = master }
                    attachBookmarks(orphanBookmarks + marksHere, created.firstOrNull()); orphanBookmarks.clear()
                    for (pc in here) comments += Comment(pc.author, pc.date, pc.text, paras.lastOrNull(), if (pc.name != null) quoteOf(c, pc.name) else "")
                }
                "text:bookmark", "text:bookmark-start" -> c.attr("text:name")?.let { if (it !in orphanBookmarks) orphanBookmarks += it }
                "draw:frame", "draw:rect", "draw:ellipse", "draw:line", "draw:custom-shape" -> {
                    // A shape standing between paragraphs (anchored to the page or a paragraph).
                    val host = Node("text:p", emptyMap()).also { it.children += c }
                    val created = ArrayList<Para>()
                    imageIn(host)?.let { im -> created += Para().also { it.image = im } }
                    for (tb in textBoxesIn(host)) created += Para().also { it.textBox = tb }
                    paras.addAll(created)
                    attachBookmarks(orphanBookmarks, created.firstOrNull()); orphanBookmarks.clear()
                }
                "text:list" -> { val nested = list != null; if (nested) listDepth++; block(c, c.attr("text:style-name") ?: list ?: ""); if (nested) listDepth-- }
                "text:list-item", "text:list-header" -> block(c, list)
                "table:table" -> {
                    val savedOrphans = orphanBookmarks.toList(); orphanBookmarks.clear()   // a bookmark before the table is the table's, not a cell's
                    // Each cell's paragraphs are read like body paragraphs (keeping their look), then taken back out of the body.
                    val rich = HashMap<Int, List<Para>>()
                    val spans = HashMap<Int, Pair<Int, Int>>(); val shading = HashMap<Int, Int>(); val textDir = HashMap<Int, Int>()
                    var cellPad: Float? = null; var borderStyle: Int? = null; var lines = false
                    // Rows of this table only (a nested table's rows are its cells' business), header rows first as written.
                    val rowNodes = c.children.flatMap { ch -> when (ch.name) {
                        "table:table-row" -> listOf(ch)
                        "table:table-header-rows", "table:table-rows" -> ch.kids("table:table-row")
                        else -> emptyList()
                    } }.ifEmpty { c.all("table:table-row").toList() }
                    val rows = rowNodes.mapIndexed { ri, r ->
                        val out = ArrayList<String>()
                        for (cell in r.children.filter { it.name == "table:table-cell" || it.name == "table:covered-table-cell" }) {
                            val ci = out.size
                            val rep = cell.attr("table:number-columns-repeated")?.toIntOrNull()?.coerceIn(1, 64) ?: 1
                            val csn = cell.attr("table:style-name")
                            if (csn != null && lineage(csn).any { cellLines[it] == true }) lines = true
                            if (cell.name == "table:covered-table-cell") { repeat(rep) { out += "" }; continue }
                            val rs = cell.attr("table:number-rows-spanned")?.toIntOrNull()?.coerceAtLeast(1) ?: 1
                            val csp = cell.attr("table:number-columns-spanned")?.toIntOrNull()?.coerceAtLeast(1) ?: 1
                            if (rs > 1 || csp > 1) spans[TableData.richKey(ri, ci)] = rs to csp
                            hexColor(cellAttr(csn, "fo:background-color")).takeIf { it != 0 }?.let { shading[TableData.richKey(ri, ci)] = it }
                            when (cellAttr(csn, "style:text-direction")) {
                                "bt-lr", "lr-bt" -> textDir[TableData.richKey(ri, ci)] = 1
                                "tb-rl", "tb-lr" -> textDir[TableData.richKey(ri, ci)] = 2
                            }
                            if (cellPad == null) cellPad = pt(cellAttr(csn, "fo:padding-left") ?: cellAttr(csn, "fo:padding"))
                            if (borderStyle == null) {
                                val border = listOf("fo:border", "fo:border-top", "fo:border-bottom", "fo:border-left", "fo:border-right")
                                    .firstNotNullOfOrNull { k -> cellAttr(csn, k)?.takeIf { it != "none" } }
                                if (border != null) borderStyle = when {
                                    border.contains("double") -> 1; border.contains("dashed") -> 2; border.contains("dotted") -> 3
                                    (pt(border.substringBefore(' ')) ?: 0f) >= 1.5f -> 4; else -> 0
                                }
                            }
                            val n0 = paras.size; val c0 = comments.size; val b0 = bookmarksOut.size
                            block(cell, null)
                            val ps = paras.subList(n0, paras.size).filter { it.textBox == null }; repeat(paras.size - n0) { paras.removeAt(paras.size - 1) }
                            repeat(comments.size - c0) { comments.removeAt(comments.size - 1) }
                            while (bookmarksOut.size > b0) bookmarksOut.removeAt(bookmarksOut.size - 1)   // cell bookmarks have no body paragraph
                            orphanBookmarks.clear()
                            if (ps.any { it.image == null && it.text.isNotEmpty() }) rich[TableData.richKey(ri, ci)] = ps
                            val text = if (ps.isEmpty()) cell.all("text:p").joinToString("\n") { ptext(it) } else TableData.richText(ps)
                            out += text; repeat(rep - 1) { out += "" }
                        }
                        out
                    }
                    val cols = rows.maxOfOrNull { it.size } ?: 0
                    val widths = c.kids("table:table-column").flatMap { col -> val w = col.attr("table:style-name")?.let { colWidth[it] }
                        List(col.attr("table:number-columns-repeated")?.toIntOrNull()?.coerceIn(1, 64) ?: 1) { w } }.toList()
                    if (rows.isNotEmpty() && cols > 0) {
                        val td = TableData(rows.map { r -> r + List(cols - r.size) { "" } }, lines,
                            widths.takeIf { w -> w.size == cols && w.all { it != null } }?.map { it!! })
                        td.rich.putAll(rich); td.spans.putAll(spans); td.shading.putAll(shading); td.textDir.putAll(textDir)
                        cellPad?.let { td.cellPad = it.coerceIn(0f, 72f) }
                        td.borderStyle = borderStyle ?: 0
                        td.repeatHeader = c.child("table:table-header-rows") != null
                        val tp = Para().also { it.table = td }; paras += tp
                        c.attr("table:style-name")?.let { styleMaster[it] }?.let { paraMaster[tp] = it }
                        attachBookmarks(savedOrphans, tp)
                    }
                }
                "text:section" -> { block(c, list); if (top) sectionEnds += paras.size }
                "text:index-body", "text:table-of-content" -> block(c, list)
            }
        }
        root.all("office:text").firstOrNull()?.let { block(it, null, top = true) }
        attachBookmarks(orphanBookmarks, paras.lastOrNull()); orphanBookmarks.clear()
        // Master pages by name (the first is the document's; "VofficeSection…" ones carry later sections' header/footer).
        val masters = z["styles.xml"]?.let { runCatching { parseXml(it, mixed = true) }.getOrNull() }?.all("style:master-page")?.toList() ?: emptyList()
        fun hfOf(mp: Node?, tag: String): String = mp?.child(tag)?.all("text:p")?.joinToString("\n") { fieldText(it) }?.trim().orEmpty()
        // A top-level text:section that does not run to the end of the document ends a section after its last paragraph.
        val breaks = sectionEnds.filter { it in 1 until paras.size }.distinct()
        for (b in breaks) paras[b - 1].sectionBreak = true
        val sectionProps = breaks.map { b ->
            val mp = paras.getOrNull(b)?.let { paraMaster[it] }?.takeIf { it.startsWith("VofficeSection") }
                ?.let { name -> masters.firstOrNull { it.attr("style:name") == name } }
            SectionProps(hfOf(mp, "style:header"), hfOf(mp, "style:footer"))
        }
        // Custom styles come back under their model id; line numbering comes from its configuration element.
        val baseLooks = looks.looks()
        val byId = baseLooks.byId.mapKeys { (k, _) ->
            if (k.startsWith("VofficeCustom_")) DocModel.CUSTOM_PREFIX + (styleDisplay[k] ?: k.removePrefix("VofficeCustom_").replace("_20_", " ")) else k
        }
        val lineNumbers = styleRoots.any { r -> r.all("text:linenumbering-configuration").any() }
        val finalLooks = DocLooks(baseLooks.byStyle, byId, if (lineNumbers) baseLooks.page.copy(lineNumbers = true) else baseLooks.page)
        return DocModel(paras, finalLooks).also { m ->
            m.footnotes.addAll(notes)
            m.comments.addAll(comments)
            m.bookmarks.addAll(bookmarksOut)
            m.sections.addAll(sectionProps); m.syncSections()
            m.trackedChanges = regions.size
            // Header and footer of the first master page, with page-number / page-count fields as {PAGE} / {PAGES}.
            val master = masters.firstOrNull()
            m.header = hfOf(master, "style:header"); m.footer = hfOf(master, "style:footer")
            // ODF 1.3 first-page header / footer (Writer's "Same content on first page" turned off).
            val fh = master?.child("style:header-first"); val ff = master?.child("style:footer-first")
            if (fh != null || ff != null) { m.firstPage = true; m.firstHeader = hfOf(master, "style:header-first"); m.firstFooter = hfOf(master, "style:footer-first") }
        }
    }

    /**
     * Writes an .odt that looks like the document: named styles with the document's looks and its page in styles.xml, one automatic
     * paragraph style per distinct look / alignment / spacing / page break, text styles for run formatting, tables and pictures.
     */
    fun writeOdt(m0: DocModel, out: OutputStream) {
        val m = m0.accepted()   // only .docx keeps tracked changes
        val lk = m.looks
        fun c(v: Int) = "#%06x".format(v and 0xFFFFFF)
        fun n(v: Float) = "%.2fpt".format(java.util.Locale.ROOT, v)
        val fonts = LinkedHashSet<String>()
        fun textProps(font: String?, size: Float, color: Int, b: Boolean?, i: Boolean?, u: Boolean = false, strike: Boolean = false, hl: Int = 0, va: Int = 0,
                      uStyle: Int = 0, spacing: Float = 0f, smallCaps: Boolean = false): String {
            val sb = StringBuilder("<style:text-properties")
            font?.let { fonts += it; sb.append(" style:font-name=\"${esc(it)}\"") }
            if (size > 0f) sb.append(" fo:font-size=\"${n(size)}\"")
            if (color != 0) sb.append(" fo:color=\"${c(color)}\"")
            b?.let { sb.append(" fo:font-weight=\"${if (it) "bold" else "normal"}\"") }
            i?.let { sb.append(" fo:font-style=\"${if (it) "italic" else "normal"}\"") }
            if (u) sb.append(" style:text-underline-style=\"${when (uStyle) { 2 -> "dotted"; 3 -> "wave"; 4 -> "dashed"; else -> "solid" }}\"" +
                " style:text-underline-type=\"${if (uStyle == 1) "double" else "single"}\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"")
            if (strike) sb.append(" style:text-line-through-style=\"solid\"")
            if (hl != 0) sb.append(" fo:background-color=\"${c(hl)}\"")
            if (va != 0) sb.append(" style:text-position=\"${if (va == 1) "super" else "sub"} 58%\"")
            if (spacing != 0f) sb.append(" fo:letter-spacing=\"${n(spacing)}\"")
            if (smallCaps) sb.append(" fo:font-variant=\"small-caps\"")
            return sb.append("/>").toString()
        }
        fun paraProps(l: Look, align: Int, before: Float, after: Float, line: Float, indent: Float = 0f, first: Float = 0f, breakBefore: Boolean = false, dropCap: Boolean = false): String {
            val sb = StringBuilder("<style:paragraph-properties fo:margin-top=\"${n(before)}\" fo:margin-bottom=\"${n(after)}\" fo:line-height=\"${Math.round(line * 100)}%\"")
            sb.append(" fo:text-align=\"${arrayOf("start", "center", "end", "justify")[align.coerceIn(0, 3)]}\" style:contextual-spacing=\"${l.contextual}\"")
            if (indent != 0f) sb.append(" fo:margin-left=\"${n(indent)}\""); if (first != 0f) sb.append(" fo:text-indent=\"${n(first)}\"")
            if (l.ruleBelow != 0) sb.append(" fo:border-bottom=\"0.75pt solid ${c(l.ruleBelow)}\" fo:padding-bottom=\"4pt\"")
            if (breakBefore) sb.append(" fo:break-before=\"page\"")
            if (dropCap) sb.append("><style:drop-cap style:length=\"1\" style:lines=\"3\" style:distance=\"0.08in\"/></style:paragraph-properties>")
            else sb.append("/>")
            return sb.toString()
        }
        val std = linkedMapOf(PStyle.BODY to "Standard", PStyle.TITLE to "Title", PStyle.H1 to "Heading_20_1", PStyle.H2 to "Heading_20_2", PStyle.H3 to "Heading_20_3",
            PStyle.SUBTITLE to "Subtitle", PStyle.H4 to "Heading_20_4", PStyle.H5 to "Heading_20_5", PStyle.H6 to "Heading_20_6",
            PStyle.CODE to "Preformatted_20_Text", PStyle.QUOTE to "Quotations", PStyle.BULLET to "List_20_Paragraph", PStyle.NUMBER to "List_20_Paragraph")
        val display = mapOf("Standard" to "Standard", "Title" to "Title", "Heading_20_1" to "Heading 1", "Heading_20_2" to "Heading 2", "Heading_20_3" to "Heading 3",
            "Subtitle" to "Subtitle", "Heading_20_4" to "Heading 4", "Heading_20_5" to "Heading 5", "Heading_20_6" to "Heading 6",
            "Preformatted_20_Text" to "Preformatted Text", "Quotations" to "Quotations", "List_20_Paragraph" to "List Paragraph")
        // Custom styles are named styles too: the display name is the user's name, the style name carries a marker so
        // reading the file back knows it is one of ours (a plain named style from another app stays a plain style).
        val customName = LinkedHashMap<String, String>()   // model style id -> ODF style name
        for (id in (lk.byId.keys + m.paras.mapNotNull { it.styleId }).filter { it.startsWith(DocModel.CUSTOM_PREFIX) }.distinct()) {
            val clean = id.removePrefix(DocModel.CUSTOM_PREFIX).replace(" ", "_20_").replace(Regex("[^A-Za-z0-9_]"), "_").ifEmpty { "Style" }
            var name = "VofficeCustom_$clean"; var k = 2
            while (name in customName.values) name = "VofficeCustom_${clean}_${k++}"
            customName[id] = name
        }
        val named = StringBuilder()
        fun namedStyle(name: String, disp: String, l: Look) {
            named.append("<style:style style:name=\"$name\" style:display-name=\"${esc(disp)}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\">")
            named.append(paraProps(l, l.align.coerceAtLeast(0), l.before, l.after, l.line)).append(textProps(l.font, l.sizePt, l.color, l.bold, l.italic)).append("</style:style>")
        }
        for ((st, name) in std.entries.distinctBy { it.value }) {
            val l = lk.byStyle[st] ?: lk.body
            if (name == "Standard") {
                named.append("<style:style style:name=\"Standard\" style:display-name=\"Standard\" style:family=\"paragraph\">")
                named.append(paraProps(l, l.align.coerceAtLeast(0), l.before, l.after, l.line)).append(textProps(l.font, l.sizePt, l.color, l.bold, l.italic)).append("</style:style>")
            } else namedStyle(name, display[name] ?: name, l)
        }
        if (DocModel.CAPTION_ID in lk.byId || m.paras.any { it.styleId == DocModel.CAPTION_ID })
            namedStyle(DocModel.CAPTION_ID, "Caption", lk.byId[DocModel.CAPTION_ID] ?: lk.body.copy(sizePt = 10f, italic = true, align = 1))
        for ((id, name) in customName)
            namedStyle(name, id.removePrefix(DocModel.CUSTOM_PREFIX),
                lk.byId[id] ?: m.paras.firstOrNull { it.styleId == id }?.let { lk.of(it) } ?: lk.body)
        // Sections after the first get their header/footer from their own master page (the ODF way); the section
        // index of each paragraph is worked out once, here.
        // Only a section's first paragraph names its master page: naming one on a paragraph starts a new page there.
        val sectionStart = java.util.IdentityHashMap<Para, Int>()
        var sect = 0; var prevBreak = false
        for (p in m.paras) { if (sect > 0 && prevBreak) sectionStart[p] = sect; prevBreak = p.sectionBreak; if (p.sectionBreak) sect++ }
        val sectionCount = sect + 1
        // Automatic styles: one per distinct paragraph appearance, run format, graphic and table-cell appearance.
        val pStyles = LinkedHashMap<String, String>(); val tStyles = LinkedHashMap<String, String>()
        val gStyles = LinkedHashMap<String, String>(); val cStyles = LinkedHashMap<String, String>()
        fun gName(props: String) = gStyles.getOrPut(props) { "G${gStyles.size + 1}" }
        fun pName(p: Para): String {
            val l = lk.of(p)
            val props = paraProps(l, p.align, p.before ?: l.before, p.after ?: l.after, p.line ?: l.line, p.indent, p.firstLine, p.pageBreak, p.dropCap) +
                textProps(l.font, l.sizePt, l.color, l.bold, l.italic)
            val parent = p.styleId?.let { customName[it] } ?: if (p.styleId == DocModel.CAPTION_ID) DocModel.CAPTION_ID else std[p.style]
            val master = sectionStart[p]?.let { "VofficeSection${it + 1}" } ?: ""
            val key = "$parent|$master|$props"
            return pStyles.getOrPut(key) { "P${pStyles.size + 1}" }
        }
        fun tName(r: Run): String? {
            if (!(r.b || r.i || r.u || r.strike || r.size > 0f || r.color != 0 || r.font != null || r.hl != 0 || r.va != 0 || r.spacing != 0f || r.smallCaps)) return null
            val props = textProps(r.font, r.size, r.color, if (r.b) true else null, if (r.i) true else null, r.u, r.strike, r.hl, r.va,
                uStyle = r.uStyle, spacing = r.spacing, smallCaps = r.smallCaps)
            return tStyles.getOrPut(props) { "T${tStyles.size + 1}" }
        }
        fun bookmarksXml(p: Para): String = m.bookmarks.filter { it.para === p }
            .joinToString("") { "<text:bookmark text:name=\"${esc(it.name)}\"/>" }
        fun runsXml(p: Para): String = buildString {
            for (r in p.runs) for ((piece, note) in Notes.split(r.text, m.footnotes.size)) {
                if (note > 0) {   // a footnote mark: the note itself, with its text
                    append("<text:note text:id=\"ftn$note\" text:note-class=\"footnote\"><text:note-citation>$note</text:note-citation><text:note-body>" +
                        m.footnotes[note - 1].split("\n").joinToString("") { "<text:p text:style-name=\"Footnote\">${esc(it)}</text:p>" } + "</text:note-body></text:note>")
                    continue
                }
                if (piece.isEmpty()) continue
                val t = esc(piece).replace("\t", "<text:tab/>").replace("\n", "<text:line-break/>").replace(Regex(" {2,}")) { mt -> " <text:s text:c=\"${mt.value.length - 1}\"/>" }
                val tn = tName(r)
                val inner = if (tn != null) "<text:span text:style-name=\"$tn\">$t</text:span>" else t
                append(r.link?.let { "<text:a xlink:type=\"simple\" xlink:href=\"${esc(it)}\">$inner</text:a>" } ?: inner)
            }
        }
        fun hfXml(tag: String, text: String, force: Boolean = false) = if (text.isBlank() && !force) "" else "<style:$tag>" + text.split("\n").joinToString("") { line ->
            "<text:p text:style-name=\"HeaderFooter\">" + esc(line).replace(Notes.PAGE, "<text:page-number text:select-page=\"current\">1</text:page-number>").replace(Notes.PAGES, "<text:page-count>1</text:page-count>") + "</text:p>"
        } + "</style:$tag>"
        // The first-page part has to follow its plain one, so a blank header is still written when only the first page has one.
        fun hfPart(tag: String, text: String, first: String) =
            if (!m.firstPage) hfXml(tag, text) else if (text.isBlank() && first.isBlank()) "" else hfXml(tag, text, true) + hfXml("$tag-first", first, true)
        val body = StringBuilder()
        val pictures = ArrayList<Pair<String, ByteArray>>()
        val tables = ArrayList<TableData>(); val tableMasters = ArrayList<String>()
        // Lists nest: a deeper item's list goes inside the item before it, as Writer writes it.
        var open: PStyle? = null
        var depth = -1
        val itemOpen = BooleanArray(DocLists.MAX + 1)
        fun closeTo(target: Int) { while (depth > target) { if (itemOpen[depth]) { body.append("</text:list-item>"); itemOpen[depth] = false }; body.append("</text:list>"); depth-- } }
        fun closeList() { closeTo(-1); open = null }
        // With section breaks, each section's paragraphs are wrapped in a text:section of their own.
        var sectNo = 1
        if (sectionCount > 1) body.append("<text:section text:name=\"Section1\" text:style-name=\"Sect1\">")
        for ((pi, p) in m.paras.withIndex()) {
            if (p.style != PStyle.BULLET && p.style != PStyle.NUMBER || p.isBlock) closeList()
            val t = p.table; val im = p.image; val tb = p.textBox
            when {
                t != null -> {
                    val tn = "Table${tables.size + 1}"; tables += t
                    tableMasters += sectionStart[p]?.let { "VofficeSection${it + 1}" } ?: ""
                    body.append(bookmarksXml(p))   // between blocks: it belongs to the table that follows
                    body.append("<table:table table:name=\"$tn\" table:style-name=\"$tn\">")
                    for (k in 0 until t.colCount) body.append("<table:table-column table:style-name=\"$tn.$k\"/>")
                    fun cellName(ri: Int, k: Int): String {
                        val border = if (!t.borders) "none" else when (t.borderStyle) {
                            1 -> "1pt double #000000"; 2 -> "0.5pt dashed #000000"; 3 -> "0.5pt dotted #000000"
                            4 -> "2pt solid #000000"; else -> "0.5pt solid #000000"
                        }
                        val sb = StringBuilder("<style:table-cell-properties fo:padding-left=\"${n(t.cellPad)}\" fo:padding-right=\"${n(t.cellPad)}\"")
                        sb.append(" fo:padding-top=\"${n(t.cellPad / 2f)}\" fo:padding-bottom=\"${n(t.cellPad / 2f)}\" fo:border=\"$border\"")
                        t.shading[TableData.richKey(ri, k)]?.let { sb.append(" fo:background-color=\"${c(it)}\"") }
                        when (t.textDir[TableData.richKey(ri, k)]) {
                            1 -> sb.append(" style:text-direction=\"bt-lr\""); 2 -> sb.append(" style:text-direction=\"tb-rl\"")
                        }
                        return cStyles.getOrPut(sb.append("/>").toString()) { "C${cStyles.size + 1}" }
                    }
                    for ((ri, row) in t.cells.withIndex()) {
                        if (ri == 0 && t.repeatHeader) body.append("<table:table-header-rows>")
                        body.append("<table:table-row>")
                        for (k in 0 until t.colCount) {
                            if (t.isCovered(ri, k)) {
                                body.append("<table:covered-table-cell table:style-name=\"${cellName(ri, k)}\"><text:p text:style-name=\"CellP\"/></table:covered-table-cell>")
                                continue
                            }
                            val (rs, cs) = t.spanAt(ri, k)
                            body.append("<table:table-cell table:style-name=\"${cellName(ri, k)}\" office:value-type=\"string\"")
                            if (rs > 1) body.append(" table:number-rows-spanned=\"$rs\"")
                            if (cs > 1) body.append(" table:number-columns-spanned=\"$cs\"")
                            body.append(">")
                            // A cell keeps its own paragraphs' look while its text is unchanged; an edited cell is plain text.
                            val rp = t.richAt(ri, k)?.filter { it.image == null && it.table == null && it.textBox == null }
                            if (rp != null) rp.forEach { cp -> body.append("<text:p text:style-name=\"${pName(cp)}\">${runsXml(cp)}</text:p>") }
                            else body.append("<text:p text:style-name=\"CellP\">${runsXml(Para(PStyle.BODY, row.getOrElse(k) { "" }))}</text:p>")
                            body.append("</table:table-cell>")
                        }
                        body.append("</table:table-row>")
                        if (ri == 0 && t.repeatHeader) body.append("</table:table-header-rows>")
                    }
                    body.append("</table:table>")
                }
                im != null -> {
                    val path = "Pictures/image${pictures.size + 1}.${im.ext}"; pictures += path to im.bytes
                    val w = lk.page.textWidth * im.frac; val h = w / im.aspect.coerceAtLeast(0.01f)
                    fun pct(v: Float) = "%.2f%%".format(java.util.Locale.ROOT, v * 100f)
                    val gp = StringBuilder("<style:graphic-properties")
                    if (im.cropped) gp.append(" fo:clip=\"rect(${pct(im.cropT)} ${pct(im.cropR)} ${pct(im.cropB)} ${pct(im.cropL)})\"")
                    // style:wrap names the side the text runs on: a picture floated left wraps text on its right.
                    when (im.wrap) {
                        1 -> gp.append(" style:wrap=\"right\" style:horizontal-pos=\"left\"")
                        2 -> gp.append(" style:wrap=\"left\" style:horizontal-pos=\"right\"")
                        3 -> gp.append(" style:wrap=\"run-through\" style:run-through=\"background\" style:horizontal-pos=\"center\"")
                        4 -> gp.append(" style:wrap=\"run-through\" style:run-through=\"foreground\" style:horizontal-pos=\"center\"")
                    }
                    if (im.wrap != 0) gp.append(" style:horizontal-rel=\"paragraph\" style:vertical-pos=\"top\" style:vertical-rel=\"paragraph\"")
                    val gs = if (im.cropped || im.wrap != 0) " draw:style-name=\"${gName(gp.append("/>").toString())}\"" else ""
                    val anchor = if (im.wrap == 0) "as-char" else "paragraph"
                    val pos = if (im.wrap == 0) "" else " svg:x=\"${n(if (im.wrap == 2) (lk.page.textWidth - w).coerceAtLeast(0f) else 0f)}\" svg:y=\"0pt\""
                    val rot = if (im.rotation != 0) " draw:transform=\"rotate(${"%.6f".format(java.util.Locale.ROOT, Math.toRadians(im.rotation.toDouble()))})\"" else ""
                    body.append("<text:p text:style-name=\"${pName(p)}\">${bookmarksXml(p)}<draw:frame draw:name=\"Picture ${pictures.size}\"$gs text:anchor-type=\"$anchor\"$pos svg:width=\"${n(w)}\" svg:height=\"${n(h)}\"$rot><draw:image xlink:href=\"$path\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame></text:p>")
                }
                tb != null -> {
                    val w = lk.page.textWidth * 0.6f
                    val lines = tb.text.split("\n")
                    val h = (lines.size * 18f + 12f).coerceAtLeast(if (tb.shape == 2) 72f else 36f)
                    val gp = StringBuilder("<style:graphic-properties")
                    if (tb.fill != 0) gp.append(" draw:fill=\"solid\" draw:fill-color=\"${c(tb.fill)}\"") else gp.append(" draw:fill=\"none\"")
                    gp.append(" draw:stroke=\"solid\" svg:stroke-color=\"#000000\"")
                    if (tb.shape == 1) gp.append(" draw:corner-radius=\"0.2in\"")
                    val gs = gName(gp.append("/>").toString())
                    val parasXml = lines.joinToString("") { "<text:p text:style-name=\"Standard\">${esc(it)}</text:p>" }
                    val inner = "<draw:text-box>$parasXml</draw:text-box>"
                    // A rectangle (rounded or not) is a frame with a text box; an oval and a line keep their own shape element
                    // (a shape holds its paragraphs directly, a frame holds them in a text box).
                    val shape = when (tb.shape) {
                        2 -> "<draw:ellipse draw:style-name=\"$gs\" text:anchor-type=\"as-char\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"${n(w)}\" svg:height=\"${n(h)}\">$parasXml</draw:ellipse>"
                        3 -> "<draw:line draw:style-name=\"$gs\" text:anchor-type=\"as-char\" svg:x1=\"0pt\" svg:y1=\"0pt\" svg:x2=\"${n(w)}\" svg:y2=\"0pt\"/>"
                        else -> "<draw:frame draw:style-name=\"$gs\" text:anchor-type=\"as-char\" svg:width=\"${n(w)}\" svg:height=\"${n(h)}\">$inner</draw:frame>"
                    }
                    body.append("<text:p text:style-name=\"${pName(p)}\">${bookmarksXml(p)}$shape</text:p>")
                }
                else -> {
                    if (p.style == PStyle.BULLET || p.style == PStyle.NUMBER) {
                        if (open != p.style) { closeList(); body.append("<text:list text:style-name=\"${if (p.style == PStyle.BULLET) "LB" else "LN"}\">"); open = p.style; depth = 0; itemOpen[0] = false }
                        val l = p.level.coerceIn(0, DocLists.MAX)
                        if (depth > l) closeTo(l)
                        while (depth < l) { if (!itemOpen[depth]) { body.append("<text:list-item>"); itemOpen[depth] = true }; body.append("<text:list>"); depth++; itemOpen[depth] = false }
                        if (itemOpen[depth]) { body.append("</text:list-item>"); itemOpen[depth] = false }
                    }
                    val level = p.style.outline
                    val tag = if (level > 0) "text:h" else "text:p"
                    val anns = m.comments.filter { it.para === p }.joinToString("") { c -> "<office:annotation><dc:creator>${esc(c.author)}</dc:creator>${if (c.date.isNotBlank()) "<dc:date>${esc(c.date)}</dc:date>" else ""}" +
                        c.text.split("\n").joinToString("") { "<text:p>${esc(it)}</text:p>" } + "</office:annotation>" }
                    val x = "<$tag text:style-name=\"${pName(p)}\"${if (level > 0) " text:outline-level=\"$level\"" else ""}>${bookmarksXml(p)}$anns${runsXml(p)}</$tag>"
                    if (open != null) { body.append("<text:list-item>$x"); itemOpen[depth] = true } else body.append(x)
                }
            }
            if (p.sectionBreak && sectionCount > 1) {
                closeList()
                body.append("</text:section>")
                if (pi < m.paras.size - 1) { sectNo++; body.append("<text:section text:name=\"Section$sectNo\" text:style-name=\"Sect$sectNo\">") }
            }
        }
        closeList()
        if (sectionCount > 1 && m.paras.lastOrNull()?.sectionBreak != true) body.append("</text:section>")
        val auto = StringBuilder()
        for ((key, name) in pStyles) {
            val parts = key.split("|", limit = 3)
            auto.append("<style:style style:name=\"$name\" style:family=\"paragraph\" style:parent-style-name=\"${parts[0]}\"" +
                (if (parts[1].isNotEmpty()) " style:master-page-name=\"${parts[1]}\"" else "") + ">${parts[2]}</style:style>")
        }
        for ((props, name) in tStyles) auto.append("<style:style style:name=\"$name\" style:family=\"text\">$props</style:style>")
        for ((props, name) in gStyles) auto.append("<style:style style:name=\"$name\" style:family=\"graphic\">$props</style:style>")
        for ((props, name) in cStyles) auto.append("<style:style style:name=\"$name\" style:family=\"table-cell\">$props</style:style>")
        if (sectionCount > 1) for (k in 1..sectionCount)
            auto.append("<style:style style:name=\"Sect$k\" style:family=\"section\"><style:section-properties text:dont-balance-text-columns=\"false\"/></style:style>")
        auto.append("<style:style style:name=\"CellP\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:line-height=\"100%\"/></style:style>")
        // Each table spans the text width; its columns keep the widths they had in the file.
        tables.forEachIndexed { i, t ->
            val tn = "Table${i + 1}"
            auto.append("<style:style style:name=\"$tn\" style:family=\"table\"" +
                (if (tableMasters[i].isNotEmpty()) " style:master-page-name=\"${tableMasters[i]}\"" else "") +
                "><style:table-properties style:width=\"${n(lk.page.textWidth)}\" table:align=\"margins\"/></style:style>")
            t.fractions().forEachIndexed { k, f -> auto.append("<style:style style:name=\"$tn.$k\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"${n(lk.page.textWidth * f)}\" style:rel-column-width=\"${Math.round(f * 65535)}*\"/></style:style>") }
        }
        fun levelProps(l: Int) = "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:text-indent=\"-0.25in\" fo:margin-left=\"${0.5 + 0.25 * l}in\"/></style:list-level-properties>"
        auto.append("<text:list-style style:name=\"LB\">" + (0..DocLists.MAX).joinToString("") { l -> "<text:list-level-style-bullet text:level=\"${l + 1}\" text:bullet-char=\"${DocLists.bullet(l)}\">${levelProps(l)}</text:list-level-style-bullet>" } + "</text:list-style>")
        auto.append("<text:list-style style:name=\"LN\">" + (0..DocLists.MAX).joinToString("") { l -> "<text:list-level-style-number text:level=\"${l + 1}\" style:num-suffix=\".\" style:num-format=\"${listOf("1", "a", "i")[l % 3]}\">${levelProps(l)}</text:list-level-style-number>" } + "</text:list-style>")
        fonts += lk.body.font
        val faces = fonts.joinToString("") { "<style:font-face style:name=\"${esc(it)}\" svg:font-family=\"${esc(it)}\"/>" }
        val pg = lk.page
        val lineNums = if (pg.lineNumbers)
            "<text:linenumbering-configuration text:increment=\"1\" style:num-format=\"1\" text:number-position=\"left\" text:offset=\"0.2in\"><text:linenumbering-separator/></text:linenumbering-configuration>" else ""
        val anyHeader = m.header.isNotBlank() || (m.firstPage && m.firstHeader.isNotBlank()) ||
            (1 until sectionCount).any { m.headerOfSection(it).isNotBlank() }
        val anyFooter = m.footer.isNotBlank() || (m.firstPage && m.firstFooter.isNotBlank()) ||
            (1 until sectionCount).any { m.footerOfSection(it).isNotBlank() }
        val sectionMasters = (1 until sectionCount).joinToString("") { s ->
            "<style:master-page style:name=\"VofficeSection${s + 1}\" style:page-layout-name=\"pm1\">" +
                hfXml("header", m.headerOfSection(s)) + hfXml("footer", m.footerOfSection(s)) + "</style:master-page>"
        }
        val stylesXml = "$HDR<office:document-styles $NS><office:font-face-decls>$faces</office:font-face-decls><office:styles>" +
            "<style:default-style style:family=\"paragraph\">${textProps(lk.body.font, lk.body.sizePt, 0, null, null)}</style:default-style>$named" +
            "<style:style style:name=\"HeaderFooter\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:text-align=\"center\"/><style:text-properties fo:font-size=\"9pt\"/></style:style>" +
            "<style:style style:name=\"Footnote\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:text-properties fo:font-size=\"9pt\"/></style:style>$lineNums</office:styles>" +
            "<office:automatic-styles><style:page-layout style:name=\"pm1\"><style:page-layout-properties fo:page-width=\"${n(pg.wPt)}\" fo:page-height=\"${n(pg.hPt)}\" fo:margin-top=\"${n(pg.top)}\" fo:margin-bottom=\"${n(pg.bottom)}\" fo:margin-left=\"${n(pg.left)}\" fo:margin-right=\"${n(pg.right)}\">" +
                (if (pg.cols > 1) "<style:columns fo:column-count=\"${pg.cols}\" fo:column-gap=\"${n(pg.colGap)}\"/>" else "") + "</style:page-layout-properties>" +
                "${if (anyHeader) "<style:header-style><style:header-footer-properties fo:min-height=\"0pt\" fo:margin-bottom=\"6pt\"/></style:header-style>" else ""}" +
                "${if (anyFooter) "<style:footer-style><style:header-footer-properties fo:min-height=\"0pt\" fo:margin-top=\"6pt\"/></style:footer-style>" else ""}</style:page-layout></office:automatic-styles>" +
            "<office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"pm1\">${hfPart("header", m.header, m.firstHeader)}${hfPart("footer", m.footer, m.firstFooter)}</style:master-page>$sectionMasters</office:master-styles></office:document-styles>"
        val xml = "$HDR<office:document-content $NS><office:font-face-decls>$faces</office:font-face-decls><office:automatic-styles>$auto</office:automatic-styles><office:body><office:text>$body</office:text></office:body></office:document-content>"
        zipOdf(out, "application/vnd.oasis.opendocument.text", xml, stylesXml, pictures)
    }
    internal fun Node.toMixedXml(sb: StringBuilder = StringBuilder()): StringBuilder {
        if (name == "#text") { sb.append(text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")); return sb }
        sb.append('<').append(name)
        for ((k, v) in attrs) sb.append(' ').append(k).append("=\"").append(esc(v)).append('"')
        if (children.isEmpty()) sb.append("/>") else { sb.append('>'); for (c in children) c.toMixedXml(sb); sb.append("</").append(name).append('>') }
        return sb
    }

    /** Writes a package keeping entry order; "mimetype" must be first and STORED. */
    internal fun writeOdfPackage(entries: Map<String, ByteArray>, out: OutputStream) {
        ZipOutputStream(out).use { z ->
            entries["mimetype"]?.let { mb ->
                val e = ZipEntry("mimetype").apply { method = ZipEntry.STORED; size = mb.size.toLong(); compressedSize = mb.size.toLong(); crc = CRC32().also { it.update(mb) }.value }
                z.putNextEntry(e); z.write(mb); z.closeEntry()
            }
            for ((k, v) in entries) if (k != "mimetype") { z.putNextEntry(ZipEntry(k)); z.write(v); z.closeEntry() }
        }
    }

    private fun zipOdf(out: OutputStream, mime: String, contentXml: String, stylesXml: String? = null, pictures: List<Pair<String, ByteArray>> = emptyList()) {
        ZipOutputStream(out).use { z ->
            val mb = mime.toByteArray()
            val e = ZipEntry("mimetype").apply { method = ZipEntry.STORED; size = mb.size.toLong(); compressedSize = mb.size.toLong(); crc = CRC32().also { it.update(mb) }.value }
            z.putNextEntry(e); z.write(mb); z.closeEntry()
            val entries = StringBuilder("<manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"$mime\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>")
            if (stylesXml != null) entries.append("<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>")
            for ((path, _) in pictures) entries.append("<manifest:file-entry manifest:full-path=\"$path\" manifest:media-type=\"image/${path.substringAfterLast('.')}\"/>")
            z.putNextEntry(ZipEntry("META-INF/manifest.xml"))
            z.write("$HDR<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">$entries</manifest:manifest>".toByteArray()); z.closeEntry()
            z.putNextEntry(ZipEntry("content.xml")); z.write(contentXml.toByteArray()); z.closeEntry()
            if (stylesXml != null) { z.putNextEntry(ZipEntry("styles.xml")); z.write(stylesXml.toByteArray()); z.closeEntry() }
            for ((path, bytes) in pictures) { z.putNextEntry(ZipEntry(path)); z.write(bytes); z.closeEntry() }
        }
    }

    internal fun pt(s: String?): Float? {
        if (s == null) return null
        val m = Regex("^(-?[0-9.]+)\\s*(cm|mm|in|pt|px)?$").matchEntire(s.trim()) ?: return null
        val v = m.groupValues[1].toFloatOrNull() ?: return null
        return when (m.groupValues[2]) { "cm" -> v * 28.3465f; "mm" -> v * 2.83465f; "in" -> v * 72f; "px" -> v * 0.75f; else -> v }
    }

    fun readOdp(input: InputStream): Deck {
        val z = readZip(input); val root = content(z)
        return odpDeck(z, root, root.all("draw:page").toList())
    }

    /** Renders ODP pages; text lines keep a reference to their text:p node so [OdpDoc] can edit them in place. */
    /** Solid fill colour (ARGB) of a graphic style, or null. */
    internal fun styleFill(root: Node, name: String?): Int? {
        if (name == null) return null
        val c = root.all("style:style").firstOrNull { it.attr("style:name") == name }?.child("style:graphic-properties")?.attr("draw:fill-color") ?: return null
        return runCatching { (0xFF000000L or c.removePrefix("#").toLong(16)).toInt() }.getOrNull()
    }

    /** Plain text of a text:p / text:h, with ODF spaces, tabs and line breaks. */
    internal fun plain(n: Node): String = ptext(n)

    internal fun odpDeck(z: Map<String, ByteArray>, root: Node, pages: List<Node>): Deck =
        runCatching { OdpReader(z, root).deck(pages) }.getOrElse { simpleOdpDeck(z, root, pages) }

    private fun simpleOdpDeck(z: Map<String, ByteArray>, root: Node, pages: List<Node>): Deck {
        val pl = z["styles.xml"]?.let { parseXml(it) }?.all("style:page-layout-properties")?.firstOrNull()
        val w = pt(pl?.attr("fo:page-width")) ?: 794f; val h = pt(pl?.attr("fo:page-height")) ?: 446f
        val slides = ArrayList<SlideM>()
        for (page in pages) {
            val shapes = ArrayList<SShape>()
            for (fr in page.all("draw:frame")) {
                val x = (pt(fr.attr("svg:x")) ?: 0f) / w; val y = (pt(fr.attr("svg:y")) ?: 0f) / h
                val fw = (pt(fr.attr("svg:width")) ?: w) / w; val fh = (pt(fr.attr("svg:height")) ?: h) / h
                val cls = fr.attr("presentation:class") ?: ""
                fr.child("draw:text-box")?.let { tb ->
                    val size = when (cls) { "title" -> 34f; "subtitle" -> 24f; "outline" -> 20f; else -> 18f }
                    val lines = tb.all("text:p").filter { ptext(it).isNotBlank() }.map { SLine(ptext(it).trim(), size, cls == "title", cls == "outline", ref = it) }.toList()
                    if (lines.isNotEmpty()) shapes += SShape(x, y, fw, fh, lines, center = cls == "title" && slides.isEmpty())
                }
                fr.child("draw:image")?.attr("xlink:href")?.let { href ->
                    z[href]?.let { bytes ->
                        Picture.of(bytes)?.let { shapes += SShape(x, y, fw, fh, image = it) }
                    }
                }
            }
            for (cs in page.all("draw:custom-shape")) {
                val x = (pt(cs.attr("svg:x")) ?: 0f) / w; val y = (pt(cs.attr("svg:y")) ?: 0f) / h
                val fw = (pt(cs.attr("svg:width")) ?: w) / w; val fh = (pt(cs.attr("svg:height")) ?: h) / h
                val geom = when (cs.child("draw:enhanced-geometry")?.attr("draw:type")) { "ellipse" -> "ellipse"; "round-rectangle" -> "roundRect"; "isosceles-triangle" -> "triangle"; "right-arrow" -> "rightArrow"; "star5" -> "star5"; else -> "rect" }
                shapes += SShape(x, y, fw, fh, emptyList(), styleFill(root, cs.attr("draw:style-name")), geom = geom)
            }
            slides += SlideM(shapes)
        }
        return Deck(slides.ifEmpty { listOf(SlideM(emptyList())) }, w, h)
    }
}

/** Collapses a rendered deck into editable outline slides (largest text = title). */
fun deckToOutline(deck: Deck): List<BSlide> = deck.slides.map { s ->
    val texts = s.shapes.filter { it.lines.isNotEmpty() }
    val head = texts.maxByOrNull { it.lines.first().sizePt }
    BSlide(head?.lines?.joinToString(" ") { it.text } ?: "", texts.filter { it !== head }.flatMap { it.lines }.joinToString("\n") { it.text }, s.notes)
}
