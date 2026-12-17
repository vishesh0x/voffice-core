package `in`.visheshraghuvanshi.voffice.office


/**
 * Reads .odp pages the way LibreOffice Impress lays them out. Formatting in ODF lives in a chain of styles: a span's automatic style,
 * then its paragraph style, then the frame's presentation or graphic style and that style's parents (often in styles.xml); every
 * property is looked up along that chain. The page size comes from the page layout of the master pages the slides actually use
 * (styles.xml also holds the A4 portrait layout of the notes and handouts, which is not the slide size).
 * Text paragraphs keep their text:p node in [SLine.ref], so [OdpDoc] can edit them in place.
 */
internal class OdpReader(private val z: Map<String, ByteArray>, private val content: Node) {
    private val styles: Node? = z["styles.xml"]?.let { runCatching { parseXml(it) }.getOrNull() }
    private val byName = HashMap<String, Node>()
    private val pageLayouts = HashMap<String, Node>()
    private val masters = HashMap<String, Node>()
    private val gradients = HashMap<String, Node>()
    private val listStyles = HashMap<String, Node>()
    private val fillImages = HashMap<String, Node>()

    init {
        for (root in listOfNotNull(styles, content)) {   // content.xml last: its automatic styles win on a name clash
            root.all("style:style").forEach { s -> s.attr("style:name")?.let { byName[(s.attr("style:family") ?: "") + ":" + it] = s; byName[":$it"] = s } }
            root.all("style:page-layout").forEach { l -> l.attr("style:name")?.let { pageLayouts[it] = l } }
            root.all("style:master-page").forEach { m -> m.attr("style:name")?.let { masters[it] = m } }
            root.all("draw:gradient").forEach { gr -> gr.attr("draw:name")?.let { gradients[it] = gr } }
            root.all("text:list-style").forEach { l -> l.attr("style:name")?.let { listStyles[it] = l } }
            root.all("draw:fill-image").forEach { f -> f.attr("draw:name")?.let { fillImages[it] = f } }
        }
    }

    private fun style(name: String?, family: String? = null): Node? = name?.let { byName["${family ?: ""}:$it"] ?: byName[":$it"] }

    /** A property of [propsEl] (e.g. style:text-properties) on the style [name] or its parents. */
    private fun prop(name: String?, family: String?, propsEl: String, attr: String): String? {
        var s = style(name, family); var guard = 0
        while (s != null && guard++ < 20) {
            s.child(propsEl)?.attr(attr)?.let { return it }
            s = style(s.attr("style:parent-style-name"), s.attr("style:family"))
        }
        return null
    }

    fun pageSize(pages: List<Node>): Pair<Float, Float> {
        val master = pages.firstNotNullOfOrNull { masters[it.attr("draw:master-page-name")] } ?: masters.values.firstOrNull()
        val props = pageLayouts[master?.attr("style:page-layout-name")]?.child("style:page-layout-properties")
            ?: pageLayouts.values.firstOrNull { it.child("style:page-layout-properties")?.attr("style:print-orientation") == "landscape" }?.child("style:page-layout-properties")
        return (Odf.pt(props?.attr("fo:page-width")) ?: 794f) to (Odf.pt(props?.attr("fo:page-height")) ?: 446f)
    }

    private fun color(v: String?): Int? = v?.takeIf { it.startsWith("#") }?.let { runCatching { (0xFF000000L or it.drop(1).toLong(16)).toInt() }.getOrNull() }

    private val imgs = HashMap<String, Picture?>()
    private fun picture(href: String): Picture? = imgs.getOrPut(href) { z[href.removePrefix("./")]?.let { Picture.of(it) } }

    fun deck(pages: List<Node>): Deck {
        val (w, h) = pageSize(pages)
        val slides = pages.map { page ->
            val out = ArrayList<SShape>()
            fun fill(styleName: String?) = color(prop(styleName, "drawing-page", "style:drawing-page-properties", "draw:fill-color")
                ?.takeIf { prop(styleName, "drawing-page", "style:drawing-page-properties", "draw:fill") == "solid" })
            val master = masters[page.attr("draw:master-page-name")]
            val bg = fill(page.attr("draw:style-name")) ?: fill(master?.attr("draw:style-name"))
            // The master page's own artwork (bands, logos, lines) sits under every slide that uses it. Its placeholders (title,
            // outline, page number, date) are only templates for the slide's frames, so they are left out. Master text is drawn
            // but not editable here (it lives in styles.xml, which in-place editing does not rewrite).
            // A gradient or picture background is drawn as a shape over the whole page (the page's own, else the master's).
            (bgShape(page.attr("draw:style-name")) ?: master?.attr("draw:style-name")?.takeIf { pageFill(page.attr("draw:style-name"), "draw:fill") == null }?.let(::bgShape))?.let { out += it }
            if (master != null) {
                val art = ArrayList<SShape>()
                for (n in master.children) if (n.attr("presentation:class") == null) when (n.name) {
                    "draw:frame", "draw:custom-shape", "draw:rect", "draw:ellipse", "draw:line", "draw:connector" -> element(n, w, h, 0f, 0f, art)
                    "draw:g" -> children(n, w, h, 0f, 0f, art)
                }
                art.mapTo(out) { sh -> if (sh.lines.none { it.ref != null }) sh else SShape(sh.x, sh.y, sh.w, sh.h,
                    sh.lines.map { l -> SLine(l.text, l.sizePt, l.bold, l.bullet, l.color, null, l.italic, l.align, l.level, l.bulletChar, l.underline, l.prefix, l.font, l.spacing) },
                    sh.fill, sh.image, sh.center, sh.geom, sh.anchor, sh.line, sh.table, sh.chart, sh.rotation, sh.tableFill, sh.look)
                    .also { c -> c.media = sh.media; c.altText = sh.altText; c.crop = sh.crop; c.connector = sh.connector
                        c.flipH = sh.flipH; c.flipV = sh.flipV; c.head = sh.head; c.tail = sh.tail; c.lineW = sh.lineW } }
            }
            // The slide's own shapes: each keeps its place on the page (for setBuilds) and the click it appears on.
            val builds = Odf.clickBuilds(page)
            for ((k, n) in page.children.withIndex()) {
                val from = out.size
                when (n.name) {
                    "draw:frame", "draw:custom-shape", "draw:rect", "draw:ellipse", "draw:line", "draw:connector" -> element(n, w, h, 0f, 0f, out)
                    "draw:g" -> children(n, w, h, 0f, 0f, out)
                    else -> continue
                }
                val b = (n.attr("xml:id") ?: n.attr("draw:id"))?.let { builds[it] }
                for (j in from until out.size) { out[j].key = k; out[j].build = b?.first ?: 0; out[j].effect = b?.second ?: Effects.FADE; out[j].name = n.attr("draw:name") }
            }
            // Speaker notes: the text frames of presentation:notes (the slide picture on the notes page is not text).
            val notes = page.child("presentation:notes")?.all("draw:frame")?.filter { it.attr("presentation:class") in setOf(null, "notes") && it.child("draw:image") == null }?.flatMap { it.all("text:p") }?.joinToString("\n") { Odf.plain(it) }?.trim().orEmpty()
            val tType = prop(page.attr("draw:style-name"), "drawing-page", "style:drawing-page-properties", "smil:type")
                ?: page.all("anim:transitionFilter").firstOrNull()?.attr("smil:type")
            val transition = when (tType) { null -> Transitions.NONE; "fade" -> Transitions.FADE; "pushWipe" -> Transitions.PUSH; "slideWipe" -> Transitions.COVER
                "ellipseWipe", "irisWipe", "zoom" -> Transitions.ZOOM; "barWipe", "fourBoxWipe", "clockWipe", "waterfallWipe", "snakeWipe", "spiralWipe", "barnDoorWipe", "blindsWipe", "checkerBoardWipe", "randomBarWipe" -> Transitions.WIPE; else -> Transitions.FADE }
            val fx = SlideFx.odfTransition { prop(page.attr("draw:style-name"), "drawing-page", "style:drawing-page-properties", it) }
            SlideM(out, bg, notes, fx?.kind?.toInt() ?: transition, hidden = prop(page.attr("draw:style-name"), "drawing-page", "style:drawing-page-properties", "presentation:visibility") == "hidden",
                fx = fx, anims = SlideFx.odfAnims(page))
        }
        return Deck(slides.ifEmpty { listOf(SlideM(emptyList())) }, w, h)
    }

    /** Alternative text of a shape: its svg:desc (Impress's alt text), else its svg:title. */
    internal fun altOf(n: Node): String? =
        (n.child("svg:desc") ?: n.child("svg:title"))?.let { Odf.plain(it) }?.trim()?.takeIf { it.isNotEmpty() }

    /**
     * How a picture frame is cropped: fo:clip rect(top right bottom left) in its graphic style, as lengths (the part
     * of the whole picture cut away on each side) or percentages. The frame shows what is left, so a length clip is
     * turned back into fractions of the whole picture.
     */
    internal fun cropOf(n: Node, frameWpt: Float, frameHpt: Float): SCrop? {
        val (gName, gFamily) = n.attr("presentation:style-name")?.let { it to "presentation" } ?: (n.attr("draw:style-name") to "graphic")
        val clip = prop(gName, gFamily, "style:graphic-properties", "fo:clip") ?: return null
        val parts = clip.removePrefix("rect(").removeSuffix(")").split(Regex("[,\\s]+")).filter { it.isNotEmpty() }
        if (parts.size != 4) return null
        fun frac(v: String, frame: Float, other: String): Float {
            if (v.endsWith("%")) return (v.removeSuffix("%").toFloatOrNull() ?: 0f) / 100f
            val len = Odf.pt(v) ?: 0f; val otherLen = if (other.endsWith("%")) 0f else Odf.pt(other) ?: 0f
            val whole = frame + len + otherLen
            return if (whole > 0f) len / whole else 0f
        }
        val crop = SCrop(frac(parts[3], frameWpt, parts[1]), frac(parts[0], frameHpt, parts[2]),
            frac(parts[1], frameWpt, parts[3]), frac(parts[2], frameHpt, parts[0]))
        return crop.takeIf { !it.isEmpty }
    }

    /**
     * Embedded audio/video of a frame: its draw:plugin (the media file and its mime type), with the frame's
     * draw:image as the poster picture when it has one.
     */
    internal fun mediaOf(n: Node, poster: Picture?): SMedia? {
        val plugin = n.child("draw:plugin") ?: return null
        val href = plugin.attr("xlink:href")?.removePrefix("./") ?: return null
        val bytes = z[href] ?: return null
        val ext = href.substringAfterLast('.', "")
        val mime = plugin.attr("draw:mime-type")?.takeIf { it.isNotBlank() } ?: SlideMedia.mimeOf(ext, MediaKinds.VIDEO)
        return SMedia(SlideMedia.kindOf(mime, ext), mime, bytes, poster, href.substringAfterLast('/'))
    }

    /** What a connector is attached to; the shape ids are resolved by [OdpDoc], which knows the page's objects. */
    internal fun connectorOf(n: Node): SConnector? {
        if (n.name != "draw:connector") return null
        fun side(key: String, fallback: Int) = n.attr(key)?.toIntOrNull()?.let { SlideConnectors.sideOf(it) } ?: fallback
        return SConnector(null, side("draw:start-glue-point", Sides.RIGHT), null, side("draw:end-glue-point", Sides.LEFT))
    }

    private fun children(parent: Node, w: Float, h: Float, dx: Float, dy: Float, out: MutableList<SShape>) {
        for (n in parent.children) when (n.name) {
            "draw:frame", "draw:custom-shape", "draw:rect", "draw:ellipse", "draw:line", "draw:connector" -> element(n, w, h, dx, dy, out)
            "draw:g" -> children(n, w, h, dx, dy, out)
        }
    }

    private fun element(n: Node, w: Float, h: Float, dx: Float, dy: Float, out: MutableList<SShape>) {
        var x = ((Odf.pt(n.attr("svg:x")) ?: 0f) + dx) / w; var y = ((Odf.pt(n.attr("svg:y")) ?: 0f) + dy) / h
        var fw = (Odf.pt(n.attr("svg:width")) ?: 0f) / w; var fh = (Odf.pt(n.attr("svg:height")) ?: 0f) / h
        val cls = n.attr("presentation:class")
        // Graphic properties come from the presentation style (placeholders) or the graphic style.
        val (gName, gFamily) = n.attr("presentation:style-name")?.let { it to "presentation" } ?: (n.attr("draw:style-name") to "graphic")
        fun g(attr: String) = prop(gName, gFamily, "style:graphic-properties", attr)
        // A line or connector runs from (x1, y1) to (x2, y2): its box, mirrored when it runs left or up.
        var lineFlip: Pair<Boolean, Boolean>? = null
        if (n.name == "draw:line" || n.name == "draw:connector") {
            val x1 = Odf.pt(n.attr("svg:x1")) ?: 0f; val y1 = Odf.pt(n.attr("svg:y1")) ?: 0f; val x2 = Odf.pt(n.attr("svg:x2")) ?: 0f; val y2 = Odf.pt(n.attr("svg:y2")) ?: 0f
            x = (minOf(x1, x2) + dx) / w; y = (minOf(y1, y2) + dy) / h; fw = kotlin.math.abs(x2 - x1) / w; fh = kotlin.math.abs(y2 - y1) / h
            lineFlip = (x2 < x1) to (y2 < y1)
        }
        val fill = when (g("draw:fill")) {
            "solid" -> color(g("draw:fill-color"))
            "gradient" -> gradients[g("draw:fill-gradient-name")]?.let { color(it.attr("draw:start-color")) } ?: color(g("draw:fill-color"))
            null -> if (n.name != "draw:frame") color(g("draw:fill-color")) else null
            else -> null
        }
        val stroke = if (g("draw:stroke") != null && g("draw:stroke") != "none") color(g("svg:stroke-color"))
            else if (lineFlip != null && g("draw:stroke") == null) color(g("svg:stroke-color")) ?: 0xFF000000.toInt() else null   // a line is drawn unless it says none
        val anchor = when (g("draw:textarea-vertical-align")) { "middle" -> 1; "bottom" -> 2; else -> 0 }

        if (n.name == "draw:frame") {
            n.child("draw:plugin")?.let { plugin ->
                val poster = n.child("draw:image")?.attr("xlink:href")?.let { picture(it) }
                mediaOf(n, poster)?.let { media -> out += SShape(x, y, fw, fh, image = poster).also { sh ->
                    sh.media = media; sh.altText = altOf(n) }; return }
            }
            n.child("draw:object")?.attr("xlink:href")?.let { href -> chart(href.removePrefix("./"))?.let { out += SShape(x, y, fw, fh, chart = it).also { sh -> sh.altText = altOf(n) }; return } }
            n.child("table:table")?.let { t ->
                val trs = t.all("table:table-row").toList()
                val rows = trs.map { r -> r.children.filter { it.name == "table:table-cell" || it.name == "table:covered-table-cell" }
                    .map { c -> if (c.name == "table:covered-table-cell") "" else c.all("text:p").joinToString("\n") { Odf.plain(it) } } }
                // a cell's fill: its own style, else the row's default cell style (LibreOffice keeps it as loext:graphic-properties)
                fun cellFill(st: String?) = (prop(st, "table-cell", "loext:graphic-properties", "draw:fill") ?: prop(st, "table-cell", "style:graphic-properties", "draw:fill"))
                    ?.takeIf { it == "solid" }?.let { color(prop(st, "table-cell", "loext:graphic-properties", "draw:fill-color") ?: prop(st, "table-cell", "style:graphic-properties", "draw:fill-color")) }
                val fills = trs.map { r -> r.children.filter { it.name == "table:table-cell" || it.name == "table:covered-table-cell" }
                    .map { c -> cellFill(c.attr("table:style-name") ?: r.attr("table:default-cell-style-name")) } }
                val edge = trs.firstOrNull()?.let { r -> (r.kids("table:table-cell").firstOrNull()?.attr("table:style-name") ?: r.attr("table:default-cell-style-name")) }
                    ?.let { st -> prop(st, "table-cell", "style:paragraph-properties", "fo:border")?.substringAfterLast(' ')?.let(::color) }
                if (rows.isNotEmpty()) out += SShape(x, y, fw, fh, table = rows, line = edge ?: 0xFF333333.toInt(), tableFill = fills.takeIf { f -> f.any { r -> r.any { it != null } } })
                    .also { it.altText = altOf(n) }
                return
            }
            n.child("draw:image")?.attr("xlink:href")?.let { href -> picture(href)?.let { out += SShape(x, y, fw, fh, image = it).also { sh ->
                sh.altText = altOf(n); sh.crop = cropOf(n, fw * w, fh * h) }; return } }
        }
        val geom = when (n.name) {
            "draw:ellipse" -> "ellipse"
            "draw:line" -> "line"
            "draw:connector" -> when (n.attr("draw:type")) { "curve" -> "curvedConnector3"; "line", "lines" -> "straightConnector1"; else -> "bentConnector3" }
            "draw:custom-shape" -> SlideShapes.fromOdf(n.child("draw:enhanced-geometry")?.attr("draw:type"))
            else -> "rect"
        }
        val textRoot = n.child("draw:text-box") ?: n
        val lines = ArrayList<SLine>()
        val counters = IntArray(10)
        paragraphs(textRoot, 0, false, null) { p, level, inList, listStyle ->
            // a numbered level counts its paragraphs; deeper levels start again
            val num = if (inList) listStyles[listStyle]?.kids("text:list-level-style-number")?.firstOrNull { it.attr("text:level") == "${level + 1}" } else null
            val prefix = if (num != null) { counters[level]++; counters.fill(0, level + 1); Odf.listNumber(num, counters[level]) + " " } else { counters.fill(0, level); "" }
            for (seg in segments(p)) {
            val text = seg.text.trimEnd()
            if (text.isBlank()) continue
            val span = seg.span
            val pStyle = p.attr("text:style-name")
            fun t(attr: String) = prop(span, "text", "style:text-properties", attr) ?: prop(pStyle, "paragraph", "style:text-properties", attr)
                ?: prop(n.attr("draw:text-style-name"), "paragraph", "style:text-properties", attr) ?: prop(gName, gFamily, "style:text-properties", attr)
            val size = Odf.pt(t("fo:font-size")) ?: when (cls) { "title" -> 44f; "subtitle" -> 32f; "outline" -> 28f; else -> 18f }
            val align = (prop(pStyle, "paragraph", "style:paragraph-properties", "fo:text-align") ?: prop(gName, gFamily, "style:paragraph-properties", "fo:text-align"))
            val lh = (prop(pStyle, "paragraph", "style:paragraph-properties", "fo:line-height") ?: prop(gName, gFamily, "style:paragraph-properties", "fo:line-height"))
                ?.takeIf { it.endsWith("%") }?.removeSuffix("%")?.toFloatOrNull()?.div(100f) ?: 1f
            lines += SLine(prefix + text, size, t("fo:font-weight").let { it == "bold" || (it?.toIntOrNull() ?: 0) >= 600 }, inList && cls != "title" && prefix.isEmpty(), color(t("fo:color")), ref = seg.ref,
                italic = t("fo:font-style") == "italic", align = when (align) { "center" -> 1; "end", "right" -> 2; "start", "left", "justify" -> 0; else -> -1 },
                level = level, bulletChar = if (level == 0) "•" else "–", underline = t("style:text-underline-style").let { it != null && it != "none" },
                prefix = prefix, font = (t("fo:font-family") ?: t("style:font-name"))?.trim('\'', '"'), spacing = lh.coerceIn(0.5f, 3f))
        } }
        if (lines.isEmpty() && fill == null && stroke == null) return
        val open = lineFlip != null
        out += SShape(x, y, fw, fh, lines, if (open) null else fill, geom = geom, anchor = anchor, line = stroke, look = lookOf(gName, gFamily, if (open) null else fill, stroke)).also { sh ->
            val eg = n.child("draw:enhanced-geometry")
            sh.flipH = lineFlip?.first ?: (eg?.attr("draw:mirror-horizontal") == "true"); sh.flipV = lineFlip?.second ?: (eg?.attr("draw:mirror-vertical") == "true")
            sh.lineW = Odf.pt(g("svg:stroke-width")) ?: 0f
            sh.altText = altOf(n); sh.connector = connectorOf(n)
            val ends = listOf("draw:marker-start", "draw:marker-end").mapNotNull { k -> g(k)?.let { documents.core.SlideKv(k, it) } }
            if (ends.isNotEmpty()) runCatching { documents.core.slideStyleFromOdf(listOf(documents.core.SlideKv("draw:stroke", "solid")) + ends).line }.getOrNull()?.let { sh.head = it.head.toInt(); sh.tail = it.tail.toInt() }
        }
    }

    // ---------------------------------------------------------------- shape look and backgrounds (read in Rust: SlideLook)

    /** Every graphic property of style [name] and its parents (the nearest wins). */
    private fun graphicChain(name: String?, family: String?): Map<String, String> {
        val out = HashMap<String, String>(); var s = style(name, family); var guard = 0
        while (s != null && guard++ < 20) {
            s.child("style:graphic-properties")?.attrs?.forEach { (k, v) -> out.putIfAbsent(k, v) }
            s = style(s.attr("style:parent-style-name"), s.attr("style:family"))
        }
        return out
    }
    private val lookKeys = setOf("draw:opacity", "svg:stroke-width", "draw:stroke-dash", "draw:marker-start", "draw:marker-end", "svg:stroke-opacity")

    /** The full look of a shape when its styles give more than plain colours. A fill or outline the older reading leaves out
     *  ([fill], [stroke] null) stays out, so a frame keeps the look LibreOffice gives it. */
    private fun lookOf(name: String?, family: String?, fill: Int?, stroke: Int?): documents.core.SlideShapeStyle? {
        val g = graphicChain(name, family)
        if (g["draw:fill"] != "gradient" && g["draw:shadow"] != "visible" && g.keys.none { it in lookKeys }) return null
        val s = SlideLook.styleOfOdf(g) { gradients[it] } ?: return null
        return s.copy(fill = s.fill.takeIf { fill != null }, line = if (stroke == null) null else s.line)
    }
    /** The look of shape [n] (for the editor). */
    internal fun lookOf(n: Node): documents.core.SlideShapeStyle? {
        val (gName, gFamily) = n.attr("presentation:style-name")?.let { it to "presentation" } ?: (n.attr("draw:style-name") to "graphic")
        val g = graphicChain(gName, gFamily).takeIf { it.isNotEmpty() } ?: return null
        return SlideLook.styleOfOdf(g) { gradients[it] }
    }

    private fun pageFill(styleName: String?, attr: String) = prop(styleName, "drawing-page", "style:drawing-page-properties", attr)
    private fun bgShape(styleName: String?): SShape? = when (pageFill(styleName, "draw:fill")) {
        "gradient" -> gradients[pageFill(styleName, "draw:fill-gradient-name")]?.let { g -> runCatching { documents.core.slideGradientFromOdf(g.toXml().toString()) }.getOrNull() }
            ?.let { f -> SShape(0f, 0f, 1f, 1f, fill = SlideLook.colorOf(f), look = documents.core.SlideShapeStyle(f, null, null, false, false)) }
        "bitmap" -> fillImages[pageFill(styleName, "draw:fill-image-name")]?.attr("xlink:href")?.let { picture(it) }?.let { SShape(0f, 0f, 1f, 1f, image = it) }
        else -> null
    }

    /** One line of a paragraph: its text, the style of its first span, and the node that editing it rewrites (null: not editable). */
    private class Seg(val text: String, val span: String?, val ref: Node?)

    /**
     * A paragraph as lines. Without a line break it is one line (styled by its first span, edited as a whole). A text:line-break
     * starts a new line with its own span style (a title with a smaller italic subtitle after the break); such a line is
     * editable when it is exactly one span, so editing it leaves the break and the other lines alone.
     */
    private fun segments(p: Node): List<Seg> {
        if (p.all("text:line-break").none()) return listOf(Seg(Odf.plain(p), p.all("text:span").firstOrNull()?.attr("text:style-name"), p))
        class Piece(val text: String, val span: Node?)
        val groups = ArrayList<MutableList<Piece>>().apply { add(ArrayList()) }
        fun walk(n: Node, span: Node?) {
            for (c in n.children) when (c.name) {
                "text:line-break" -> groups.add(ArrayList())
                "text:span" -> walk(c, c)
                "#text", "text:s", "text:tab" -> groups.last() += Piece(Odf.plain(Node("text:p", emptyMap()).also { it.children.add(c) }), span)
                "text:note", "office:annotation" -> {}
                else -> walk(c, span)
            }
        }
        walk(p, null)
        return groups.map { g ->
            val spans = g.map { it.span }.distinct()
            val only = spans.singleOrNull()
            // editable only when this line is the whole of one span (no break inside it)
            val ref = only?.takeIf { sp -> sp.all("text:line-break").none() && sp.all("text:page-number").none() && sp.all("text:date").none() && groups.count { gg -> gg.any { it.span === sp } } == 1 }
            Seg(g.joinToString("") { it.text }, g.firstOrNull { it.text.isNotBlank() }?.span?.attr("text:style-name"), ref)
        }
    }

    /** Paragraphs in document order with their list nesting level and list style (the outermost list's, unless a nested one names its own). */
    private fun paragraphs(n: Node, level: Int, inList: Boolean, listStyle: String?, f: (Node, Int, Boolean, String?) -> Unit) {
        for (c in n.children) when (c.name) {
            "text:p", "text:h" -> f(c, level, inList, listStyle)
            "text:list" -> { val st = c.attr("text:style-name") ?: listStyle
                c.children.forEach { item -> when (item.name) {
                    "text:list-item" -> paragraphs(item, if (inList) level + 1 else 0, true, st, f)
                    "text:list-header" -> paragraphs(item, if (inList) level + 1 else 0, false, st, f)   // a list's unnumbered heading line
                } } }
            "text:list-item", "text:section" -> paragraphs(c, level, inList, listStyle, f)
        }
    }

    /** An embedded chart object: its kind from chart:class, values from the chart's own data table (first row = series names). */
    internal fun chart(dir: String): SChart? {
        val root = z["$dir/content.xml"]?.let { runCatching { parseXml(it, mixed = true) }.getOrNull() } ?: return null
        val c = root.all("chart:chart").firstOrNull() ?: return null
        // The chart document's own styles say whether a bar chart runs sideways.
        fun chartStyle(name: String?) = name?.let { n -> root.all("style:style").firstOrNull { it.attr("style:name") == n } }
        val kind = when (c.attr("chart:class")) { "chart:line", "chart:area" -> 2; "chart:circle", "chart:ring" -> 3
            else -> if (root.all("chart:plot-area").firstOrNull()?.let { pa ->
                (chartStyle(pa.attr("chart:style-name")) ?: style(pa.attr("chart:style-name"), "chart"))
                    ?.child("style:chart-properties")?.attr("chart:vertical") } == "true") 1 else 0 }
        val rows = root.all("table:table-row").map { r -> r.kids("table:table-cell").map { cell -> cell.all("text:p").joinToString("") { Odf.plain(it) } to cell.attr("office:value") } }.toList()
        if (rows.size < 2) return null
        val names = rows[0].drop(1).map { it.first }
        val cats = rows.drop(1).map { it.first().first }
        val series = names.mapIndexed { i, name -> name to rows.drop(1).map { it.getOrNull(i + 1)?.let { v -> v.second?.toDoubleOrNull() ?: v.first.toDoubleOrNull() } ?: 0.0 } }
        val title = root.all("chart:title").firstOrNull()?.all("text:p")?.joinToString(" ") { Odf.plain(it) } ?: ""
        return SChart(kind, cats, series, title)
    }
}
