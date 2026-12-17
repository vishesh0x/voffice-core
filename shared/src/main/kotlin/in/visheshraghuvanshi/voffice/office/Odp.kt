package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import documents.core.SlideFill
import documents.core.SlideRect
import documents.core.SlideShapeStyle
import documents.core.SlideTheme
import documents.core.slideOdfPageProps
import documents.core.slideOdfThemeXml
import documents.core.slideRescale
import documents.core.slideThemeFromOdfXml
import java.io.OutputStream
import java.util.Locale
import kotlin.math.roundToInt

/**
 * An opened .odp edited **in place**: text, slide order, duplicate and delete are applied to content.xml, so images,
 * master pages, styles and transitions of the source file are kept untouched.
 */
class OdpDoc(private val entries: LinkedHashMap<String, ByteArray>) : DeckDoc {
    constructor(map: Map<String, ByteArray>) : this(LinkedHashMap(map))

    private val root = parseXml(entries["content.xml"] ?: throw java.io.IOException("Not an .odp file"), mixed = true)
    private val holder: Node = root.all("office:presentation").firstOrNull() ?: throw java.io.IOException("This presentation has no slides.")
    private val pages = holder.children.filter { it.name == "draw:page" }.toMutableList()
    private var changedFlag = false
    override var version by mutableIntStateOf(0)
        private set
    override val changed get() = changedFlag

    init {
        if (pages.isEmpty()) throw java.io.IOException("This presentation has no slides.")
    }

    override fun deck(): Deck = Odf.odpDeck(entries, root, pages).also { d ->
        // A drawn shape's key is its place on the page, which is where its link lives.
        d.slides.forEachIndexed { i, m -> m.shapes.forEach { sh -> sh.key?.let { k -> pages.getOrNull(i)?.let { page ->
            page.children.getOrNull(k)?.let { n -> sh.link = linkOfNode(n); connectorOfNode(page, n)?.let { sh.connector = it } } } } } }
    }

    override fun setText(line: SLine, text: String) {
        val p = line.ref ?: return
        val span = p.children.firstOrNull { it.name == "text:span" }
        val node = Node("#text", emptyMap()).also { it.text = text }
        if (span != null) { span.children.clear(); span.children.add(node); p.children.clear(); p.children.add(span) }
        else { p.children.clear(); p.children.add(node) }
        p.text = text
        bump()
    }

    /** Re-applies the page order inside the presentation element, keeping any non-page children in place. */
    private fun applyOrder() {
        val slots = holder.children.indices.filter { holder.children[it].name == "draw:page" }
        val copy = holder.children.toMutableList()
        slots.forEachIndexed { k, idx -> copy[idx] = pages[k] }
        holder.children.clear(); holder.children.addAll(copy)
    }

    private fun bump() { changedFlag = true; version++ }

    override fun move(i: Int, to: Int) {
        if (i !in pages.indices || to !in pages.indices || i == to) return
        pages.add(to, pages.removeAt(i)); applyOrder(); bump()
    }

    override fun delete(i: Int) {
        if (pages.size <= 1 || i !in pages.indices) return
        val gone = pages.removeAt(i); holder.children.remove(gone); bump()
    }

    private fun copyOf(n: Node, drop: Set<String>): Node {
        val c = Node(n.name, n.attrs.filterKeys { it !in drop }); c.text = n.text
        for (k in n.children) c.children.add(copyOf(k, drop)); return c
    }

    override fun duplicate(i: Int) {
        val src = pages.getOrNull(i) ?: return
        val names = pages.mapNotNull { it.attr("draw:name") }.toSet()
        var k = 2; val base = src.attr("draw:name") ?: "page"
        while ("$base-$k" in names) k++
        val copy = copyOf(src, setOf("xml:id", "draw:id"))
        val fixed = Node(copy.name, copy.attrs + ("draw:name" to "$base-$k")).also { it.text = copy.text; it.children.addAll(copy.children) }
        pages.add(i + 1, fixed)
        holder.children.add(holder.children.indexOf(src) + 1, fixed)
        applyOrder(); bump()
    }


    // ---------------------------------------------------------------- pictures and shapes
    private var pageWpt: Float; private var pageHpt: Float
    init {
        // The slide size of the master page, as OdpReader draws it. The first page layout in styles.xml is often the A4 portrait notes /
        // handout layout: pictures and shapes were then placed and sized on the wrong page (a picture added at 2:1 read back at about
        // 5:1, EditingFeaturesTest.slideEditsSurviveSaving "picture aspect kept").
        val size = runCatching { OdpReader(entries, root).pageSize(pages) }.getOrElse { 794f to 446f }
        pageWpt = size.first; pageHpt = size.second
    }
    override val supportsObjects: Boolean get() = true
    private fun cm(pt: Float) = String.format(Locale.US, "%.3fcm", pt / 28.3465f)
    private fun isMine(n: Node) = (n.name == "draw:frame" || n.name == "draw:custom-shape" || n.name == "draw:g" || n.name == "draw:connector") && n.attr("draw:name")?.let { it.startsWith("Voffice ") || it.startsWith("VOffice ") || it.startsWith("Documents ") } == true
    private fun idOf(n: Node) = n.attr("draw:name")?.substringAfterLast(' ')?.toIntOrNull()
    private fun nextId() = (pages.flatMap { p -> p.children.filter { isMine(it) }.mapNotNull { idOf(it) } }.maxOrNull() ?: 0) + 1
    private fun styles() = root.all("office:automatic-styles").firstOrNull()
    private fun styleNode(name: String?) = styles()?.children?.firstOrNull { it.name == "style:style" && it.attr("style:name") == name }

    private fun kindOf(n: Node) = when {
        n.name == "draw:connector" -> if (n.attr("draw:type") == "line") "straightConnector1" else "bentConnector3"
        n.name == "draw:frame" && n.child("draw:plugin") != null -> mediaOfNode(n)?.let { if (it.kind == MediaKinds.AUDIO) "audio" else "video" } ?: "video"
        n.name == "draw:frame" -> if (n.child("draw:text-box") != null) "text" else "picture"
        else -> SlideShapes.fromOdf(n.child("draw:enhanced-geometry")?.attr("draw:type"))
    }

    /** Shapes placed by position and size (rotated ones, lines and groups are drawn but not moved here). */
    private fun editable(n: Node) = (n.name in setOf("draw:frame", "draw:custom-shape", "draw:rect", "draw:ellipse") &&
        n.attr("svg:width") != null && n.attr("svg:height") != null && n.attr("draw:transform") == null) ||
        (n.name == "draw:g" && groupBox(n) != null) ||
        (n.name == "draw:connector" && n.attr("svg:x1") != null && n.attr("svg:x2") != null)
    /** Shapes added here keep the number in their name; others are numbered by their place on the page (from 100000). */
    private fun idFor(page: Node, i: Int): Int? { val n = page.children[i]; return if (isMine(n)) idOf(n) else 100000 + i }
    private fun indexOf(page: Node, id: Int): Int = page.children.indices.firstOrNull { editable(page.children[it]) && idFor(page, it) == id } ?: -1
    override val editsAllObjects get() = true

    override fun objects(slide: Int): List<SObject> {
        val page = pages.getOrNull(slide) ?: return emptyList()
        return page.children.indices.filter { editable(page.children[it]) }.mapNotNull { i ->
            val n = page.children[i]
            val id = idFor(page, i) ?: return@mapNotNull null
            if (n.name == "draw:g") return@mapNotNull groupBox(n)?.let { b -> SObject(id, "group", b.x / pageWpt, b.y / pageHpt, b.w / pageWpt, b.h / pageHpt, null,
                if (b.h > 0f) b.w / b.h else 1f, fromFile = !isMine(n), label = n.all("text:p").joinToString(" ") { Odf.plain(it) }.trim().take(40), link = linkOfNode(n)) }
            if (n.name == "draw:connector") {
                val x1 = Odf.pt(n.attr("svg:x1")) ?: 0f; val y1 = Odf.pt(n.attr("svg:y1")) ?: 0f
                val x2 = Odf.pt(n.attr("svg:x2")) ?: 0f; val y2 = Odf.pt(n.attr("svg:y2")) ?: 0f
                val g = graphicProps(n)
                return@mapNotNull SObject(id, kindOf(n), minOf(x1, x2) / pageWpt, minOf(y1, y2) / pageHpt,
                    kotlin.math.abs(x2 - x1) / pageWpt, kotlin.math.abs(y2 - y1) / pageHpt,
                    g?.attr("svg:stroke-color")?.let(::rgb), 1f, fromFile = !isMine(n),
                    flipH = x2 < x1, flipV = y2 < y1, link = linkOfNode(n),
                    altText = altOfNode(n), connector = connectorOfNode(page, n))
            }
            val w = Odf.pt(n.attr("svg:width")) ?: return@mapNotNull null; val h = Odf.pt(n.attr("svg:height")) ?: return@mapNotNull null
            val g = graphicProps(n)
            val kind = when { n.name == "draw:frame" && n.child("table:table") != null -> "table"; n.name == "draw:frame" && n.child("draw:object") != null -> "chart"
                n.name == "draw:frame" && n.attr("presentation:class") != null && n.child("draw:image") == null -> "text"; n.name == "draw:ellipse" -> "ellipse"; else -> kindOf(n) }
            SObject(id, kind, (Odf.pt(n.attr("svg:x")) ?: 0f) / pageWpt, (Odf.pt(n.attr("svg:y")) ?: 0f) / pageHpt, w / pageWpt, h / pageHpt,
                g?.takeIf { it.attr("draw:fill") == "solid" }?.attr("draw:fill-color")?.let(::rgb) ?: Odf.styleFill(root, n.attr("draw:style-name")),
                if (h > 0f) w / h else 1f, outline = g?.takeIf { it.attr("draw:stroke") == "solid" }?.attr("svg:stroke-color")?.let(::rgb),
                fromFile = !isMine(n), label = n.all("text:p").joinToString(" ") { Odf.plain(it) }.trim().take(40),
                flipH = n.child("draw:enhanced-geometry")?.attr("draw:mirror-horizontal") == "true", flipV = n.child("draw:enhanced-geometry")?.attr("draw:mirror-vertical") == "true",
                head = g?.attr("draw:marker-start")?.let { lineEndOf("draw:marker-start", it) } ?: 0, tail = g?.attr("draw:marker-end")?.let { lineEndOf("draw:marker-end", it) } ?: 0,
                link = linkOfNode(n), media = mediaOfNode(n), altText = altOfNode(n),
                crop = if (n.child("draw:image") != null) cropOfNode(n) else null)
        }
    }
    /** The kind of line end a marker name stands for ([SShape.head]), as the shared style reader maps it. */
    private fun lineEndOf(key: String, name: String): Int = runCatching { documents.core.slideStyleFromOdf(listOf(documents.core.SlideKv("draw:stroke", "solid"), documents.core.SlideKv(key, name))).line?.let { if (key == "draw:marker-start") it.head else it.tail }?.toInt() }.getOrNull() ?: 0
    private fun rgb(v: String) = runCatching { (0xFF000000L or v.removePrefix("#").toLong(16)).toInt() }.getOrNull()
    /** The style that carries a shape's fill and outline: a placeholder's presentation style, else its graphic style. */
    private fun styleKey(n: Node) = if (n.attr("presentation:style-name") != null) "presentation:style-name" else "draw:style-name"
    private fun graphicProps(n: Node) = styleNode(n.attr(styleKey(n)))?.child("style:graphic-properties")
    /** A style of the shape's own, so changing it does not change other shapes that shared it. */
    private fun ownGraphicProps(page: Node, i: Int): Node {
        val n = page.children[i]; val key = styleKey(n); val cur = n.attr(key)
        fun uses(x: Node): Int = (if (x.attr(key) == cur) 1 else 0) + x.children.sumOf(::uses)
        val users = if (cur == null) 0 else pages.sumOf(::uses)
        val st = styleNode(cur)
        val own = if (st != null && users <= 1) st else {
            val name = freshStyle("VofGr")
            Node("style:style", (st?.attrs ?: mapOf("style:family" to if (key == "draw:style-name") "graphic" else "presentation")) + ("style:name" to name)).also { copy ->
                st?.children?.forEach { c -> copy.children.add(Node(c.name, c.attrs).also { it.children.addAll(c.children); it.text = c.text }) }
                styles()?.children?.add(copy)
                page.children[i] = withAttrs(n, mapOf(key to name))
            }
        }
        return own.child("style:graphic-properties") ?: Node("style:graphic-properties", emptyMap()).also { own.children.add(0, it) }
    }
    private fun setGraphic(slide: Int, id: Int, attrs: Map<String, String?>) {
        val page = pages.getOrNull(slide) ?: return; val i = indexOf(page, id).takeIf { it >= 0 } ?: return
        // LibreOffice also keeps a fill on the frame's text style, which wins over the shape's: let the shape's own decide.
        if ("draw:fill" in attrs) styleNode(page.children[i].attr("draw:text-style-name"))?.children?.removeAll { it.name == "loext:graphic-properties" }
        val g = ownGraphicProps(page, i)
        // The new values go first, and "fill with the slide background" goes: LibreOffice reads these in order and lets a later
        // one undo draw:fill.
        val rest = g.attrs - attrs.keys - (if ("draw:fill" in attrs) setOf("loext:fill-use-slide-background") else emptySet())
        g.attrs = attrs.filterValues { it != null }.mapValues { it.value!! } + rest; bump()
    }
    private fun hexOf(c: Int) = "#" + "%06x".format(c and 0xFFFFFF)
    override fun setFill(slide: Int, id: Int, color: Int?) = setGraphic(slide, id, if (color == null) mapOf("draw:fill" to "none") else mapOf("draw:fill" to "solid", "draw:fill-color" to hexOf(color)))
    override fun setOutline(slide: Int, id: Int, color: Int?, widthPt: Float) = setGraphic(slide, id,
        if (color == null) mapOf("draw:stroke" to "none") else mapOf("draw:stroke" to "solid", "svg:stroke-color" to hexOf(color), "svg:stroke-width" to cm(widthPt)))

    override fun duplicateObject(slide: Int, id: Int): Int? {
        val page = pages.getOrNull(slide) ?: return null; val i = indexOf(page, id).takeIf { it >= 0 } ?: return null
        val n = page.children[i]
        val xml = with(Odf) { n.toMixedXml().toString() }
        val copy = parse(xml)
        val newId = nextId()
        val o = objects(slide).firstOrNull { it.id == id }
        val attrs = copy.attrs - "xml:id" - "draw:id" - "presentation:class" - "presentation:placeholder" - "presentation:user-transformed" +
            ("draw:name" to "Voffice copy $newId") + (if (o != null && n.name != "draw:g") mapOf("svg:x" to cm((o.x + 0.03f).coerceAtMost(0.95f) * pageWpt), "svg:y" to cm((o.y + 0.03f).coerceAtMost(0.95f) * pageHpt)) else emptyMap())
        page.children.add(i + 1, Node(copy.name, attrs).also { it.text = copy.text; it.children.addAll(copy.children) })
        bump(); return newId
    }

    private fun addToPage(slide: Int, xml: String): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        page.children.add(parseXml(xml.toByteArray())); bump(); return true
    }

    override fun addPicture(slide: Int, img: ImageBlock): Boolean {
        if (pages.getOrNull(slide) == null) return false
        val id = nextId()
        val path = "Pictures/documents-image$id.${img.ext}"
        entries[path] = img.bytes
        entries["META-INF/manifest.xml"]?.let { b ->
            val man = parseXml(b)
            man.children.add(Node("manifest:file-entry", mapOf("manifest:full-path" to path, "manifest:media-type" to if (img.ext == "png") "image/png" else "image/jpeg")))
            entries["META-INF/manifest.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + man.toMixedXml().toString()).toByteArray() }
        }
        val aspect = img.wPx.toFloat() / img.hPx
        var w = pageWpt * 0.4f; var h = w / aspect
        if (h > pageHpt * 0.7f) { h = pageHpt * 0.7f; w = h * aspect }
        return addToPage(slide, "<draw:frame draw:name=\"Voffice picture $id\" draw:layer=\"layout\" svg:width=\"${cm(w)}\" svg:height=\"${cm(h)}\" svg:x=\"${cm((pageWpt - w) / 2)}\" svg:y=\"${cm((pageHpt - h) / 2)}\">" +
            "<draw:image xlink:href=\"$path\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>")
    }

    override fun addShape(slide: Int, kind: String, color: Int): Boolean {
        if (pages.getOrNull(slide) == null) return false
        val id = nextId(); val w = pageWpt * 0.3f; val h = pageHpt * 0.3f
        val st = "<style:style style:name=\"DocShape$id\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"#${"%06x".format(color and 0xFFFFFF)}\" draw:stroke=\"none\"/></style:style>"
        styles()?.children?.add(parseXml(st.toByteArray()))
        return addToPage(slide, "<draw:custom-shape draw:name=\"Voffice shape $id\" draw:style-name=\"DocShape$id\" draw:layer=\"layout\" svg:width=\"${cm(w)}\" svg:height=\"${cm(h)}\" svg:x=\"${cm((pageWpt - w) / 2)}\" svg:y=\"${cm((pageHpt - h) / 2)}\">" +
            "${geometryXml(kind, w, h)}</draw:custom-shape>")
    }

    /** The enhanced geometry of a preset (its outline written out when LibreOffice has no type of its own for it). */
    private fun geometryXml(kind: String, w: Float, h: Float, flipH: Boolean = false, flipV: Boolean = false) =
        runCatching { documents.core.slideShapeOdfGeometry(kind, w, h, flipH, flipV) }.getOrNull()
            ?: "<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"${SlideShapes.odfType(kind)}\"/>"

    // ---------------------------------------------------------------- lines, flips, drawing order, groups
    /** The name of the line end marker [kind] ([SShape.head]), added to styles.xml when it is not there yet (null: none). */
    private fun marker(kind: Int): String? {
        val m = runCatching { documents.core.slideOdfMarker(kind.toUByte()) }.getOrNull() ?: return null
        val st = entries["styles.xml"]?.let { runCatching { parseXml(it, mixed = true) }.getOrNull() } ?: return null
        val office = st.all("office:styles").firstOrNull() ?: return null
        if (office.children.none { it.name == "draw:marker" && it.attr("draw:name") == m.key }) {
            office.children.add(0, parseXml(m.value.toByteArray()))
            entries["styles.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + st.toMixedXml().toString()).toByteArray() }
        }
        return m.key
    }
    private fun endAttrs(head: Int, tail: Int): Map<String, String?> {
        val h = if (head > 0) marker(head) else null; val t = if (tail > 0) marker(tail) else null
        return mapOf("draw:marker-start" to h, "draw:marker-start-width" to h?.let { "0.3cm" }, "draw:marker-end" to t, "draw:marker-end-width" to t?.let { "0.3cm" })
    }

    override fun addLine(slide: Int, kind: String, color: Int, head: Int, tail: Int): Int? {
        if (pages.getOrNull(slide) == null) return null
        val id = nextId(); val w = pageWpt * 0.3f; val h = pageHpt * 0.2f
        val ends = endAttrs(head, tail).filterValues { it != null }.entries.joinToString("") { " ${it.key}=\"${it.value}\"" }
        addStyle("<style:style style:name=\"DocShape$id\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"none\" draw:stroke=\"solid\" svg:stroke-color=\"#${"%06x".format(color and 0xFFFFFF)}\" svg:stroke-width=\"${cm(2f)}\"$ends/></style:style>")
        return if (addToPage(slide, "<draw:custom-shape draw:name=\"Voffice line $id\" draw:style-name=\"DocShape$id\" draw:layer=\"layout\" svg:width=\"${cm(w)}\" svg:height=\"${cm(h)}\" svg:x=\"${cm((pageWpt - w) / 2)}\" svg:y=\"${cm((pageHpt - h) / 2)}\">" +
            "${geometryXml(kind, w, h)}</draw:custom-shape>")) id else null
    }

    override fun setLineEnds(slide: Int, id: Int, head: Int, tail: Int) = setGraphic(slide, id, endAttrs(head, tail))

    override val supportsFlip get() = true
    override fun flipObject(slide: Int, id: Int, horizontal: Boolean) {
        val page = pages.getOrNull(slide) ?: return; val i = indexOf(page, id).takeIf { it >= 0 } ?: return
        val geo = page.children[i].child("draw:enhanced-geometry") ?: return   // custom shapes and lines
        val key = if (horizontal) "draw:mirror-horizontal" else "draw:mirror-vertical"
        page.children[i].replace(geo, geo.with(mapOf(key to if (geo.attr(key) == "true") null else "true")))
        bump()
    }

    override fun orderObjects(slide: Int, ids: List<Int>, how: Int) {
        val page = pages.getOrNull(slide) ?: return
        val slots = page.children.indices.filter { page.children[it].name.startsWith("draw:") }
        val nodes = slots.map { page.children[it] }
        val sel = slots.indices.filter { k -> editable(nodes[k]) && idFor(page, slots[k]) in ids }.map { it.toUInt() }
        if (sel.isEmpty()) return
        val order = documents.core.slideReorder(nodes.indices.map { it.toUInt() }, sel, how.toUByte())
        order.forEachIndexed { k, from -> page.children[slots[k]] = nodes[from.toInt()] }
        bump()
    }

    override val supportsGroups get() = true
    /** A shape's box in points (null: it is not placed by svg:x / y / width / height). */
    private fun boxOf(n: Node): documents.core.SlideRect? {
        val w = Odf.pt(n.attr("svg:width")) ?: return null; val h = Odf.pt(n.attr("svg:height")) ?: return null
        return documents.core.SlideRect(Odf.pt(n.attr("svg:x")) ?: 0f, Odf.pt(n.attr("svg:y")) ?: 0f, w, h)
    }
    /** The box around a group's shapes, in points. */
    private fun groupBox(g: Node): documents.core.SlideRect? {
        val boxes = ArrayList<documents.core.SlideRect>()
        fun walk(n: Node) { for (c in n.children) if (c.name == "draw:g") walk(c) else if (c.name.startsWith("draw:")) boxOf(c)?.let(boxes::add) }
        walk(g)
        return if (boxes.isEmpty()) null else runCatching { documents.core.slideBounds(boxes) }.getOrNull()
    }
    /** Moves and scales every shape of group [g] from its box [old] to [new] (points). */
    private fun refit(g: Node, old: documents.core.SlideRect, new: documents.core.SlideRect) {
        for ((i, c) in g.children.withIndex()) when {
            c.name == "draw:g" -> refit(c, old, new)
            c.name.startsWith("draw:") -> boxOf(c)?.let { r -> val n = documents.core.slideResizeGroup(listOf(r), old, new).first()
                g.children[i] = withAttrs(c, mapOf("svg:x" to cm(n.x), "svg:y" to cm(n.y), "svg:width" to cm(n.w), "svg:height" to cm(n.h))) }
        }
    }

    override fun groupObjects(slide: Int, ids: List<Int>): Int? {
        val page = pages.getOrNull(slide) ?: return null
        val idx = page.children.indices.filter { editable(page.children[it]) && idFor(page, it) in ids }
        val nodes = idx.map { page.children[it] }
        if (nodes.size < 2 || nodes.any { it.attr("presentation:class") != null }) return null   // placeholders stay on their own
        val id = nextId()
        val g = Node("draw:g", mapOf("draw:name" to "Voffice group $id"))
        page.children.add(idx.last() + 1, g)
        page.children.removeAll { n -> nodes.any { it === n } }
        g.children.addAll(nodes)
        bump(); return id
    }

    override fun ungroupObject(slide: Int, id: Int): List<Int> {
        val page = pages.getOrNull(slide) ?: return emptyList()
        val at = indexOf(page, id).takeIf { it >= 0 && page.children[it].name == "draw:g" } ?: return emptyList()
        val kids = page.children[at].children.toList()
        page.children.removeAt(at); page.children.addAll(at, kids)
        bump()
        return kids.indices.mapNotNull { k -> (at + k).takeIf { editable(page.children[it]) }?.let { idFor(page, it) } }
    }

    // ---------------------------------------------------------------- hidden slides, slide numbers
    override fun setHidden(slide: Int, hidden: Boolean) {
        val page = pages.getOrNull(slide) ?: return
        setPageProps(page, mapOf("presentation:visibility" to if (hidden) "hidden" else null)); bump()
    }
    private fun isNumberBox(n: Node) = n.name == "draw:frame" && n.attr("draw:name")?.startsWith("Voffice slide number") == true
    override val hasSlideNumbers get() = pages.any { p -> p.children.any(::isNumberBox) }
    override fun setSlideNumbers(on: Boolean) {
        pages.forEach { p -> p.children.removeAll(::isNumberBox) }
        if (on) {
            val pst = freshStyle("VofP"); addStyle("<style:style style:name=\"$pst\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"end\"/></style:style>")
            val tst = freshStyle("VofT"); addStyle("<style:style style:name=\"$tst\" style:family=\"text\"><style:text-properties fo:font-size=\"12pt\" fo:color=\"#7f7f7f\"/></style:style>")
            val gst = freshStyle("VofGr"); addStyle("<style:style style:name=\"$gst\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:textarea-vertical-align=\"bottom\"/></style:style>")
            pages.forEachIndexed { i, p ->
                val id = nextId()
                p.children.add(parse("<draw:frame xmlns:draw=\"d\" xmlns:svg=\"s\" xmlns:text=\"t\" draw:name=\"Voffice slide number $id\" draw:style-name=\"$gst\" draw:layer=\"layout\" svg:width=\"${cm(pageWpt * 0.16f)}\" svg:height=\"${cm(pageHpt * 0.07f)}\" svg:x=\"${cm(pageWpt * 0.80f)}\" svg:y=\"${cm(pageHpt * 0.91f)}\">" +
                    "<draw:text-box><text:p text:style-name=\"$pst\"><text:span text:style-name=\"$tst\"><text:page-number text:select-page=\"current\">${i + 1}</text:page-number></text:span></text:p></draw:text-box></draw:frame>").let { n ->
                        Node(n.name, n.attrs.filterKeys { !it.startsWith("xmlns:") }).also { c -> c.children.addAll(n.children) } })
            }
        }
        bump()
    }

    // ---------------------------------------------------------------- tables
    override val supportsTables get() = true
    private fun tableOf(slide: Int, id: Int): Pair<Node, Node>? {
        val page = pages.getOrNull(slide) ?: return null; val f = page.children.getOrNull(indexOf(page, id)) ?: return null
        return f.child("table:table")?.let { f to it }
    }
    /** Cell fills sit in loext:graphic-properties in LibreOffice's files; plain ODF readers take style:graphic-properties. */
    private val cellGraphic get() = if (root.attr("xmlns:loext") != null) "loext:graphic-properties" else "style:graphic-properties"

    override fun addTable(slide: Int, rows: Int, cols: Int): Int? {
        if (pages.getOrNull(slide) == null) return null
        val r = rows.coerceIn(1, 30); val c = cols.coerceIn(1, 12); val id = nextId()
        val w = pageWpt * 0.8f; val rh = (pageHpt * 0.08f).coerceAtLeast(28.8f)
        val co = freshStyle("VofCo"); addStyle("<style:style style:name=\"$co\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"${cm(w / c)}\" style:use-optimal-column-width=\"false\"/></style:style>")
        val ro = freshStyle("VofRo"); addStyle("<style:style style:name=\"$ro\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"${cm(rh)}\" style:use-optimal-row-height=\"false\"/></style:style>")
        fun cellStyle(fill: String) = freshStyle("VofCe").also { addStyle("<style:style style:name=\"$it\" style:family=\"table-cell\"><$cellGraphic draw:fill=\"solid\" draw:fill-color=\"#$fill\" draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/><style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>") }
        val head = cellStyle("4f7cac"); val odd = cellStyle("e3eaf3"); val even = cellStyle("f2f5f9")
        val tHead = freshStyle("VofTc").also { addStyle("<style:style style:name=\"$it\" style:family=\"text\"><style:text-properties fo:color=\"#ffffff\" fo:font-weight=\"bold\" fo:font-size=\"16pt\"/></style:style>") }
        val tBody = freshStyle("VofTc").also { addStyle("<style:style style:name=\"$it\" style:family=\"text\"><style:text-properties fo:color=\"#1f1f1f\" fo:font-size=\"16pt\"/></style:style>") }
        val body = (0 until r).joinToString("") { ri ->
            "<table:table-row table:style-name=\"$ro\" table:default-cell-style-name=\"${if (ri == 0) head else if (ri % 2 == 1) odd else even}\">" +
                (0 until c).joinToString("") { "<table:table-cell><text:p><text:span text:style-name=\"${if (ri == 0) tHead else tBody}\"></text:span></text:p></table:table-cell>" } + "</table:table-row>"
        }
        val ok = addToPage(slide, "<draw:frame draw:name=\"Voffice table $id\" draw:layer=\"layout\" svg:width=\"${cm(w)}\" svg:height=\"${cm(rh * r)}\" svg:x=\"${cm((pageWpt - w) / 2)}\" svg:y=\"${cm(pageHpt * 0.28f)}\">" +
            "<table:table>" + (0 until c).joinToString("") { "<table:table-column table:style-name=\"$co\"/>" } + body + "</table:table></draw:frame>")
        return if (ok) id else null
    }

    private fun cellText(c: Node) = c.kids("text:p").joinToString("\n") { Odf.plain(it) }
    override fun tableCells(slide: Int, id: Int): List<List<String>>? =
        tableOf(slide, id)?.second?.let { t -> tableGrid(t).map { row -> row.map { c ->
            if (c.name == "table:covered-table-cell") "" else cellText(c) } } }

    /** One text:p per line, each keeping the first paragraph's style and the first span's. */
    private fun setCellText(c: Node, text: String) {
        val p0 = c.child("text:p"); val span = p0?.all("text:span")?.firstOrNull()
        c.children.removeAll { it.name == "text:p" || it.name == "#text" }
        for (line in text.split('\n')) {
            val p = Node("text:p", p0?.attrs?.let { LinkedHashMap(it) } ?: emptyMap())
            val t = Node("#text", emptyMap()).also { it.text = line }
            if (span != null) p.children.add(Node("text:span", LinkedHashMap(span.attrs)).also { it.children.add(t); it.text = line }) else { p.children.add(t); p.text = line }
            c.children.add(p)
        }
    }

    /** Merged cells, or row groups this editor does not rebuild: the table then keeps its size. */
    private fun mergedIn(t: Node) = t.all("table:covered-table-cell").any() || t.all("table:table-cell").any { it.attr("table:number-columns-spanned") != null || it.attr("table:number-rows-spanned") != null } ||
        t.children.any { it.name == "table:table-header-rows" || it.name == "table:table-rows" }
    override fun tableHasMergedCells(slide: Int, id: Int): Boolean = tableOf(slide, id)?.second?.let(::mergedIn) ?: false

    override fun setTable(slide: Int, id: Int, cells: List<List<String>>): Boolean {
        val (frame, t) = tableOf(slide, id) ?: return false
        if (cells.isEmpty() || cells.all { it.isEmpty() }) return false
        val rows = t.kids("table:table-row"); if (rows.isEmpty()) return false
        val merged = mergedIn(t)
        if (!merged) {
            val r = cells.size; val c = cells.maxOf { it.size }.coerceAtLeast(1)
            // columns, one element each
            val cols = t.kids("table:table-column").flatMap { col -> List(col.attr("table:number-columns-repeated")?.toIntOrNull()?.coerceIn(1, 64) ?: 1) { col.with(mapOf("table:number-columns-repeated" to null)) } }
            if (cols.size != c || t.kids("table:table-column").size != c) {
                val fw = Odf.pt(frame.attr("svg:width")) ?: (pageWpt * 0.8f)
                val co = freshStyle("VofCo"); addStyle("<style:style style:name=\"$co\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"${cm(fw / c)}\" style:use-optimal-column-width=\"false\"/></style:style>")
                val base = cols.lastOrNull() ?: Node("table:table-column", emptyMap())
                val at = t.children.indexOfFirst { it.name == "table:table-column" }.takeIf { it >= 0 } ?: 0
                t.children.removeAll { it.name == "table:table-column" }
                t.children.addAll(at, List(c) { base.with(mapOf("table:style-name" to co)) })
            }
            val newRows = (0 until r).map { ri ->
                val src = rows.getOrNull(ri) ?: rows.last().deep()
                val tcs = src.kids("table:table-cell")
                Node(src.name, LinkedHashMap(src.attrs)).also { out -> repeat(c) { ci -> out.children.add(tcs.getOrNull(ci) ?: tcs.last().deep().also { it.attrs = it.attrs - "table:number-columns-repeated" }) } }
            }
            val at = t.children.indexOfFirst { it.name == "table:table-row" }
            t.children.removeAll { it.name == "table:table-row" }
            t.children.addAll(at.coerceIn(0, t.children.size), newRows)
            // the frame's height follows the rows, where their heights are known
            val hs = newRows.map { rw -> styleNode(rw.attr("table:style-name"))?.child("style:table-row-properties")?.attr("style:row-height")?.let { Odf.pt(it) } }
            if (hs.all { it != null }) {
                val page = pages[slide]; val i = page.children.indexOfFirst { it === frame }
                if (i >= 0) page.children[i] = withAttrs(frame, mapOf("svg:height" to cm(hs.sumOf { it!!.toDouble() }.toFloat())))
            }
        }
        tableGrid(t).forEachIndexed { ri, row -> row.forEachIndexed { ci, c ->
            if (c.name != "table:covered-table-cell") setCellText(c, cells.getOrNull(ri)?.getOrNull(ci) ?: "") } }
        bump(); return true
    }

    private fun withAttrs(n: Node, extra: Map<String, String>): Node = Node(n.name, n.attrs + extra).also { c -> c.text = n.text; c.children.addAll(n.children) }

    // ---------------------------------------------------------------- hyperlinks (charts: see below)
    override val supportsLinks get() = true

    /**
     * The hyperlink of a shape, as Impress's own interaction: a presentation:event-listener inside the shape
     * (script:event-name="dom:click", presentation:action="show", xlink:href the address). A draw:a wrapper around the
     * shape was not used: the shape would stop being a direct child of the page, which is how objects, animations and
     * the reader find it, so a linked shape would vanish from the slide. A draw:a already in a file is still read.
     * Other interactions (next page, sound, ...) are not links and give null.
     */
    private fun linkOfNode(n: Node): String? {
        if (n.name == "draw:a") return n.attr("xlink:href")?.takeIf { it.isNotBlank() }
        return n.kids("presentation:event-listener").firstOrNull { l ->
            (l.attr("script:event-name") == null || l.attr("script:event-name") == "dom:click") &&
                (l.attr("presentation:action") == null || l.attr("presentation:action") == "show") &&
                !l.attr("xlink:href").isNullOrBlank()
        }?.attr("xlink:href")
    }
    override fun linkOf(slide: Int, id: Int): String? {
        val page = pages.getOrNull(slide) ?: return null
        return page.children.getOrNull(indexOf(page, id))?.let { linkOfNode(it) }
    }

    override fun setLink(slide: Int, id: Int, url: String?) {
        val page = pages.getOrNull(slide) ?: return
        val i = indexOf(page, id).takeIf { it >= 0 } ?: return
        val n = page.children[i]
        // Only the link interaction goes; other click actions on the shape stay.
        n.children.removeAll { l -> l.name == "presentation:event-listener" &&
            (l.attr("script:event-name") == null || l.attr("script:event-name") == "dom:click") &&
            (l.attr("presentation:action") == null || l.attr("presentation:action") == "show") && !l.attr("xlink:href").isNullOrBlank() }
        val link = url?.trim()?.takeIf { it.isNotEmpty() }
        if (link != null) {
            for ((ns, uri) in listOf("script" to "urn:oasis:names:tc:opendocument:xmlns:script:1.0",
                    "presentation" to "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0",
                    "xlink" to "http://www.w3.org/1999/xlink"))
                if (root.attr("xmlns:$ns") == null) root.attrs = root.attrs + ("xmlns:$ns" to uri)
            n.children.add(0, Node("presentation:event-listener", linkedMapOf(
                "script:event-name" to "dom:click", "presentation:action" to "show",
                "xlink:href" to link, "xlink:type" to "simple", "xlink:show" to "new")))
        }
        bump()
    }

    // Charts are embedded chart documents (Object N/content.xml over its own internal table): see addChart below.

    override fun updateObject(slide: Int, id: Int, x: Float, y: Float, w: Float, h: Float, color: Int?) {
        val page = pages.getOrNull(slide) ?: return
        val i = indexOf(page, id).takeIf { it >= 0 } ?: return
        val n = page.children[i]; val old = objects(slide).firstOrNull { it.id == id } ?: return
        if (n.name == "draw:g") {
            val box = groupBox(n) ?: return
            refit(n, box, documents.core.SlideRect(x.coerceIn(0f, 1f) * pageWpt, y.coerceIn(0f, 1f) * pageHpt, w.coerceIn(0.03f, 1f) * pageWpt, h.coerceIn(0.03f, 1f) * pageHpt))
            rerouteAttached(slide, page, xmlIdOf(n))
            bump(); return
        }
        if (n.name == "draw:connector") {
            val x1 = Odf.pt(n.attr("svg:x1")) ?: 0f; val x2 = Odf.pt(n.attr("svg:x2")) ?: 0f
            val y1 = Odf.pt(n.attr("svg:y1")) ?: 0f; val y2 = Odf.pt(n.attr("svg:y2")) ?: 0f
            val a = LinkedHashMap(n.attrs)
            a["svg:x1"] = cm((if (x2 < x1) x + w else x) * pageWpt); a["svg:x2"] = cm((if (x2 < x1) x else x + w) * pageWpt)
            a["svg:y1"] = cm((if (y2 < y1) y + h else y) * pageHpt); a["svg:y2"] = cm((if (y2 < y1) y else y + h) * pageHpt)
            n.attrs = a
            rerouteConnector(slide, page, n)   // attached ends snap back onto their shapes
            bump(); return
        }
        val wp = w.coerceIn(0.03f, 1f) * pageWpt; val hp = if (n.name == "draw:frame" && n.child("draw:image") != null) wp / old.aspect else h.coerceIn(0.03f, 1f) * pageHpt
        page.children[i] = withAttrs(n, mapOf("svg:x" to cm(x.coerceIn(0f, 1f) * pageWpt), "svg:y" to cm(y.coerceIn(0f, 1f) * pageHpt), "svg:width" to cm(wp), "svg:height" to cm(hp)))
        if (color != null && n.name == "draw:custom-shape") styleNode(n.attr("draw:style-name"))?.let { sn ->
            val gi = sn.children.indexOfFirst { it.name == "style:graphic-properties" }
            if (gi >= 0) sn.children[gi] = withAttrs(sn.children[gi], mapOf("draw:fill" to "solid", "draw:fill-color" to "#" + "%06x".format(color and 0xFFFFFF)))
        }
        rerouteAttached(slide, page, xmlIdOf(n))
        bump()
    }

    override fun removeObject(slide: Int, id: Int) {
        val page = pages.getOrNull(slide) ?: return
        val n = page.children.getOrNull(indexOf(page, id)) ?: return
        val goneXmlId = xmlIdOf(n)
        page.children.remove(n)
        if (goneXmlId != null) for (c in page.children.filter { it.name == "draw:connector" }) {
            var a = c.attrs
            if (a["draw:start-shape"] == goneXmlId) a = a - "draw:start-shape" - "draw:start-glue-point"
            if (a["draw:end-shape"] == goneXmlId) a = a - "draw:end-shape" - "draw:end-glue-point"
            c.attrs = a
        }
        if (isMine(n)) styleNode(n.attr("draw:style-name"))?.let { styles()?.children?.remove(it) }
        // Its animation goes with it (a click naming a missing shape).
        (n.attr("xml:id") ?: n.attr("draw:id"))?.let { id ->
            fun targets(x: Node): Boolean = x.attr("smil:targetElement") == id || x.children.any(::targets)
            page.all("anim:seq").filter { it.attr("presentation:node-type") == "main-sequence" }.forEach { seq -> seq.children.removeAll { it.name == "anim:par" && targets(it) } }
        }
        bump()
    }

    // ---------------------------------------------------------------- slide editing
    private fun esc(t: String) = t.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")
    /** An unused automatic style name with [prefix]. */
    private fun freshStyle(prefix: String): String {
        val used = styles()?.children?.mapNotNull { it.attr("style:name") }?.toSet() ?: emptySet()
        var k = 1; while ("$prefix$k" in used) k++; return "$prefix$k"
    }
    private fun addStyle(xml: String) { styles()?.children?.add(parseXml(xml.toByteArray())) }
    /** An automatic style for text of [size] pt, bold or not (shared by every box that needs it). */
    private fun textStyle(size: Float, bold: Boolean): String {
        val name = "VofT${size.toInt()}${if (bold) "b" else ""}"
        if (styleNode(name) == null) addStyle("<style:style style:name=\"$name\" style:family=\"text\"><style:text-properties fo:font-size=\"${size.toInt()}pt\"" +
            (if (bold) " fo:font-weight=\"bold\" style:font-weight-asian=\"bold\" style:font-weight-complex=\"bold\"" else "") + "/></style:style>")
        return name
    }
    private fun paraStyle(center: Boolean): String {
        val name = if (center) "VofPc" else "VofPl"
        if (styleNode(name) == null) addStyle("<style:style style:name=\"$name\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"${if (center) "center" else "start"}\"/></style:style>")
        return name
    }
    private fun frameStyle(center: Boolean): String {
        val name = if (center) "VofGc" else "VofGt"
        if (styleNode(name) == null) addStyle("<style:style style:name=\"$name\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:textarea-vertical-align=\"${if (center) "middle" else "top"}\" draw:auto-grow-height=\"false\" fo:min-height=\"0cm\"/></style:style>")
        return name
    }
    private fun listStyle(): String {
        val name = "VofL"
        if (styles()?.children?.none { it.attr("style:name") == name } != false) addStyle("<text:list-style style:name=\"$name\"><text:list-level-style-bullet text:level=\"1\" text:bullet-char=\"•\"><style:list-level-properties text:space-before=\"0cm\" text:min-label-width=\"0.9cm\"/></text:list-level-style-bullet></text:list-style>")
        return name
    }

    private fun textFrameXml(id: Int, x: Float, y: Float, w: Float, h: Float, lines: List<String>, size: Float, bold: Boolean, center: Boolean, bullet: Boolean): String {
        val ts = textStyle(size, bold); val ps = paraStyle(center)
        val paras = lines.ifEmpty { listOf("") }.joinToString("") { "<text:p text:style-name=\"$ps\"><text:span text:style-name=\"$ts\">${esc(it)}</text:span></text:p>" }
        val body = if (bullet) "<text:list text:style-name=\"${listStyle()}\">" + lines.ifEmpty { listOf("") }.joinToString("") { "<text:list-item><text:p text:style-name=\"$ps\"><text:span text:style-name=\"$ts\">${esc(it)}</text:span></text:p></text:list-item>" } + "</text:list>" else paras
        return "<draw:frame draw:name=\"Voffice text $id\" draw:style-name=\"${frameStyle(center)}\" draw:layer=\"layout\" svg:width=\"${cm(w * pageWpt)}\" svg:height=\"${cm(h * pageHpt)}\" svg:x=\"${cm(x * pageWpt)}\" svg:y=\"${cm(y * pageHpt)}\"><draw:text-box>$body</draw:text-box></draw:frame>"
    }
    private fun parse(xml: String) = parseXml(xml.toByteArray(), mixed = true)

    override fun addSlide(after: Int, layout: Int, texts: List<String>): Boolean {
        val src = pages.getOrNull(after.coerceIn(0, pages.lastIndex)) ?: return false
        val names = pages.mapNotNull { it.attr("draw:name") }.toSet()
        var k = pages.size + 1; while ("page$k" in names) k++
        val attrs = linkedMapOf("draw:name" to "page$k")
        src.attr("draw:master-page-name")?.let { attrs["draw:master-page-name"] = it }
        src.attr("draw:style-name")?.let { attrs["draw:style-name"] = it }
        val page = Node("draw:page", attrs)
        var id = nextId()
        for (b in SlideLayouts.boxes(layout)) page.children.add(parse(textFrameXml(id++, b.x, b.y, b.w, b.h, SlideLayouts.textFor(layout, b, texts).lines(), b.size, b.bold, b.center, b.bullet)))
        val at = (after + 1).coerceIn(0, pages.size)
        val anchor = pages.getOrNull(at - 1)
        holder.children.add(if (anchor != null) holder.children.indexOf(anchor) + 1 else 0, page)
        pages.add(at, page); applyOrder(); bump()
        return true
    }

    override fun addTextBox(slide: Int, text: String): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        page.children.add(parse(textFrameXml(nextId(), 0.25f, 0.4f, 0.5f, 0.18f, text.lines(), 24f, false, false, false))); bump(); return true
    }

    override fun formatLine(line: SLine, f: LineFmt) {
        val r = line.ref ?: return
        val p = if (r.name == "text:p" || r.name == "text:h") r else root.all("text:p").firstOrNull { pp -> pp.all("text:span").any { it === r } } ?: return
        if (f.bold != null || f.italic != null || f.underline != null || f.sizePt != null || f.color != null || f.font != null) {
            // The line's text gets one span with a new style: a copy of its current span style with the changes.
            val span: Node = if (r.name == "text:span") r else {
                val inner = r.children.singleOrNull { it.name == "text:span" }
                inner ?: Node("text:span", emptyMap()).also { sp -> sp.children.addAll(r.children); sp.text = r.text; r.children.clear(); r.children.add(sp); r.text = "" }
            }
            val old = styleNode(span.attr("text:style-name"))?.child("style:text-properties")?.attrs ?: emptyMap()
            val a = LinkedHashMap(old)
            f.bold?.let { v -> for (k in listOf("fo:font-weight", "style:font-weight-asian", "style:font-weight-complex")) a[k] = if (v) "bold" else "normal" }
            f.italic?.let { v -> for (k in listOf("fo:font-style", "style:font-style-asian", "style:font-style-complex")) a[k] = if (v) "italic" else "normal" }
            f.underline?.let { v -> a["style:text-underline-style"] = if (v) "solid" else "none"; if (v) { a["style:text-underline-width"] = "auto"; a["style:text-underline-color"] = "font-color" } }
            f.sizePt?.let { v -> a["fo:font-size"] = String.format(Locale.ROOT, "%.1fpt", v) }
            f.color?.let { v -> a["fo:color"] = "#" + "%06x".format(v and 0xFFFFFF) }
            // a named font face (style:font-name) would win over fo:font-family, so it goes
            f.font?.let { v -> for (k in listOf("style:font-name", "style:font-name-asian", "style:font-name-complex")) a.remove(k)
                a["fo:font-family"] = if (' ' in v) "'$v'" else v; a["style:font-family-complex"] = a["fo:font-family"]!! }
            val name = freshStyle("VofT")
            styles()?.children?.add(Node("style:style", mapOf("style:name" to name, "style:family" to "text")).also { it.children.add(Node("style:text-properties", a)) })
            span.attrs = span.attrs + ("text:style-name" to name)
        }
        if (f.align != null || f.spacing != null) {
            val oldP = styleNode(p.attr("text:style-name"))
            val name = freshStyle("VofP")
            val st = Node("style:style", (oldP?.attrs ?: emptyMap()) + mapOf("style:name" to name, "style:family" to "paragraph"))
            oldP?.children?.filter { it.name != "style:paragraph-properties" }?.forEach { st.children.add(it) }
            val pp = oldP?.child("style:paragraph-properties")?.attrs ?: emptyMap()
            var props = pp
            if (f.align != null) props = props + ("fo:text-align" to when (f.align) { 1 -> "center"; 2 -> "end"; else -> "start" })
            if (f.spacing != null) props = props + ("fo:line-height" to "${(f.spacing * 100).roundToInt()}%")
            st.children.add(0, Node("style:paragraph-properties", props))
            styles()?.children?.add(st)
            p.attrs = p.attrs + ("text:style-name" to name)
        }
        if (f.list != null || f.level != null) relist(p, f.list, f.level)
        bump()
    }

    // ---------------------------------------------------------------- lists
    private class Item(val p: Node, var level: Int, var kind: Int, var style: String?)
    private fun listStyleNode(name: String?): Node? = name?.let { n -> (styles()?.children.orEmpty() + root.all("text:list-style").toList()).firstOrNull { it.name == "text:list-style" && it.attr("style:name") == n } }
    private fun kindAt(style: String?, level: Int) = if (listStyleNode(style)?.kids("text:list-level-style-number")?.any { it.attr("text:level") == "${level + 1}" } == true) Lists.NUMBER else Lists.BULLET

    /** A list style of this file's own for [kind], made once: numbers 1. / a. / i. by level, or bullets • / – by level. */
    private fun ownListStyle(kind: Int): String {
        val name = if (kind == Lists.NUMBER) "VofNum" else "VofBul"
        if (listStyleNode(name) == null) styles()?.children?.add(parseXml(("<text:list-style style:name=\"$name\">" + (1..9).joinToString("") { lv ->
            val props = "<style:list-level-properties text:space-before=\"${String.format(Locale.US, "%.2f", (lv - 1) * 0.9)}cm\" text:min-label-width=\"0.9cm\"/><style:text-properties fo:font-size=\"100%\"/>"
            if (kind == Lists.NUMBER) "<text:list-level-style-number text:level=\"$lv\" style:num-format=\"${listOf("1", "a", "i")[(lv - 1) % 3]}\" style:num-suffix=\".\">$props</text:list-level-style-number>"
            else "<text:list-level-style-bullet text:level=\"$lv\" text:bullet-char=\"${if (lv % 2 == 1) "•" else "–"}\">$props</text:list-level-style-bullet>"
        } + "</text:list-style>").toByteArray()))
        return name
    }

    /**
     * Puts paragraph [target] in or out of a list, or at another level, by rewriting its text box's lists from a flat list of
     * paragraphs (each with its level, kind and list style): other paragraphs keep theirs, and the nodes themselves are kept.
     */
    private fun relist(target: Node, kind: Int?, level: Int?) {
        val box = root.all("draw:text-box").firstOrNull { b -> b.all("text:p").any { it === target } || b.all("text:h").any { it === target } }
            ?: pages.flatMap { it.children }.firstOrNull { sh -> sh.name == "draw:custom-shape" && sh.all("text:p").any { it === target } } ?: return
        val outline = pages.flatMap { it.children }.any { f -> f.attr("presentation:class") == "outline" && f.child("draw:text-box") === box }
        val items = ArrayList<Item>()
        fun walk(n: Node, lv: Int, inList: Boolean, style: String?) {
            for (c in n.children) when (c.name) {
                "text:p", "text:h" -> items += Item(c, if (inList) lv else 0, if (inList) kindAt(style, lv) else Lists.NONE, style)
                "text:list" -> { val st = c.attr("text:style-name") ?: style
                    c.children.forEach { li -> if (li.name == "text:list-item") walk(li, if (inList) lv + 1 else 0, true, st) else if (li.name == "text:list-header") walk(li, if (inList) lv + 1 else 0, false, st) } }
            }
        }
        walk(box, 0, false, null)
        val it0 = items.firstOrNull { it.p === target } ?: return
        if (level != null) it0.level = level.coerceIn(0, 4)
        if (kind != null) { it0.kind = kind; it0.style = when { kind == Lists.NONE -> null; kind == Lists.BULLET && outline -> null; else -> ownListStyle(kind) } }
        if (it0.kind == Lists.NONE) it0.level = 0
        // rebuild: plain paragraphs as they are; a run of list paragraphs with one style becomes one list, nested by level
        val at = box.children.indexOfFirst { it.name in setOf("text:p", "text:h", "text:list") }.coerceAtLeast(0)
        box.children.removeAll { it.name in setOf("text:p", "text:h", "text:list") }
        val out = ArrayList<Node>()
        var top: Node? = null; var topStyle: String? = null
        for (item in items) {
            if (item.kind == Lists.NONE) { top = null; out += item.p; continue }
            if (top == null || topStyle != item.style) {
                top = Node("text:list", item.style?.let { mapOf("text:style-name" to it) } ?: emptyMap()); topStyle = item.style; out += top
            }
            var list: Node = top
            repeat(item.level) {
                val li = list.children.lastOrNull { it.name == "text:list-item" } ?: Node("text:list-item", emptyMap()).also { list.children.add(it) }
                list = li.children.lastOrNull { it.name == "text:list" } ?: Node("text:list", emptyMap()).also { li.children.add(it) }
            }
            list.children.add(Node("text:list-item", emptyMap()).also { it.children.add(item.p) })
        }
        box.children.addAll(at.coerceAtMost(box.children.size), out)
    }

    /** The page's own drawing-page style, made private to it first when other pages share it. */
    private fun ownPageStyle(page: Node): Node {
        val cur = page.attr("draw:style-name")
        val shared = cur != null && pages.count { it.attr("draw:style-name") == cur } > 1
        val st = styleNode(cur)
        if (st != null && !shared) return st
        val name = freshStyle("VofDp")
        val copy = Node("style:style", (st?.attrs ?: mapOf("style:family" to "drawing-page")) + ("style:name" to name))
        st?.children?.forEach { c -> copy.children.add(Node(c.name, c.attrs).also { it.children.addAll(c.children) }) }
        if (copy.child("style:drawing-page-properties") == null) copy.children.add(Node("style:drawing-page-properties", emptyMap()))
        styles()?.children?.add(copy)
        page.attrs = page.attrs + ("draw:style-name" to name)
        return copy
    }
    private fun setPageProps(page: Node, changes: Map<String, String?>) {
        val st = ownPageStyle(page)
        val props = st.child("style:drawing-page-properties") ?: Node("style:drawing-page-properties", emptyMap()).also { st.children.add(it) }
        val a = LinkedHashMap(props.attrs); for ((k, v) in changes) if (v == null) a.remove(k) else a[k] = v
        props.attrs = a
    }

    override fun setBackground(slide: Int, color: Int?) {
        val page = pages.getOrNull(slide) ?: return
        setPageProps(page, if (color == null) mapOf("draw:fill" to null, "draw:fill-color" to null, "presentation:background-visible" to null)
            else mapOf("draw:fill" to "solid", "draw:fill-color" to "#" + "%06x".format(color and 0xFFFFFF), "presentation:background-visible" to "true", "draw:background-size" to "full"))
        bump()
    }

    override fun setNotes(slide: Int, text: String) {
        val page = pages.getOrNull(slide) ?: return
        val paras = text.trimEnd().lines().joinToString("") { "<text:p>${esc(it)}</text:p>" }
        val box = parse("<draw:text-box xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">$paras</draw:text-box>")
        val notes = page.child("presentation:notes") ?: Node("presentation:notes", emptyMap()).also { page.children.add(it) }
        val frame = notes.all("draw:frame").firstOrNull { it.attr("presentation:class") == "notes" }
            ?: Node("draw:frame", mapOf("presentation:class" to "notes", "svg:width" to "16.8cm", "svg:height" to "13.4cm", "svg:x" to "2.1cm", "svg:y" to "14.1cm")).also { notes.children.add(it) }
        frame.children.removeAll { it.name == "draw:text-box" }
        frame.children.add(Node("draw:text-box", emptyMap()).also { it.children.addAll(box.children) })
        bump()
    }

    override fun reorderObject(slide: Int, id: Int, forward: Boolean) {
        val page = pages.getOrNull(slide) ?: return
        val i = indexOf(page, id).takeIf { it >= 0 } ?: return
        fun drawn(n: Node) = n.name.startsWith("draw:")
        val j = if (forward) (i + 1 until page.children.size).firstOrNull { drawn(page.children[it]) } else (i - 1 downTo 0).firstOrNull { drawn(page.children[it]) }
        if (j == null) return
        val n = page.children.removeAt(i); page.children.add(j, n); bump()
    }

    override fun setTransition(slide: Int, kind: Int) {
        val page = pages.getOrNull(slide) ?: return
        val (type, sub) = when (kind) {
            Transitions.FADE -> "fade" to "crossfade"; Transitions.PUSH -> "pushWipe" to "fromRight"; Transitions.WIPE -> "barWipe" to "leftToRight"
            Transitions.COVER -> "slideWipe" to "fromRight"; Transitions.ZOOM -> "ellipseWipe" to "circle"; else -> null to null
        }
        // LibreOffice also keeps the transition as a transitionFilter in the page's timing tree: drop it so the style's one is used.
        // Shape animations (the main sequence) use transitionFilters too, so those are kept.
        fun isMain(n: Node) = n.name == "anim:seq" && n.attr("presentation:node-type") == "main-sequence"
        page.children.removeAll { it.name == "anim:par" && it.all("anim:transitionFilter").any() && it.all("anim:seq").none(::isMain) && it.all("anim:animate").none() }
        page.children.filter { it.name == "anim:par" }.forEach { tr -> tr.children.removeAll { c -> !isMain(c) && c.all("anim:transitionFilter").any() } }
        page.children.filter { it.name == "anim:transitionFilter" }.forEach { removeNode(page, it) }
        if (type != null && root.attr("xmlns:smil") == null) root.attrs = root.attrs + ("xmlns:smil" to "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0")
        setPageProps(page, mapOf("smil:type" to type, "smil:subtype" to sub, "smil:direction" to null, "presentation:transition-speed" to if (type != null) "medium" else null,
            "presentation:transition-type" to null, "smil:fadeColor" to null))
        bump()
    }
    override val supportsBuilds: Boolean get() = true

    /** [keys] are places of shapes on the page ([SShape.key]); each gets a click with LibreOffice's preset for its effect. */
    override fun setBuilds(slide: Int, keys: List<Int>, effects: List<Int>) = setAnims(slide, SlideFx.builds(keys, effects))

    /** [SlideM.anims] keys are places of shapes on the page; the main sequence names them by id (given to those without one). */
    override fun setAnims(slide: Int, anims: List<documents.core.SlideAnim>) {
        val page = pages.getOrNull(slide) ?: return
        val live = anims.filter { page.children.getOrNull(it.key.toInt())?.name?.startsWith("draw:") == true }
        // Shapes are named by id in the timing tree: give the ones without an id one (both forms, as LibreOffice writes them).
        val taken = HashSet<String>()
        fun walk(n: Node) { n.attr("xml:id")?.let(taken::add); n.attr("draw:id")?.let(taken::add); n.children.forEach(::walk) }
        walk(root)
        var next = 1
        for (k in live.map { it.key.toInt() }.distinct()) {
            val n = page.children[k]
            if (n.attr("xml:id") == null && n.attr("draw:id") == null) {
                while ("vo-anim$next" in taken) next++
                val id = "vo-anim$next"; taken += id
                page.children[k] = withAttrs(n, mapOf("xml:id" to id, "draw:id" to id))
            }
        }
        // Out with the old main sequence; transitions stay where they are.
        page.children.filter { it.name == "anim:par" }.forEach { tr -> tr.children.removeAll { it.name == "anim:seq" && it.attr("presentation:node-type") == "main-sequence" } }
        page.children.removeAll { it.name == "anim:par" && it.children.isEmpty() }
        val seq = runCatching { SlideFx.odfMainSequence(live, SlideFx.odfIds(page)) }.getOrNull()
        if (seq != null) {
            for ((ns, uri) in listOf("anim" to "urn:oasis:names:tc:opendocument:xmlns:animation:1.0", "smil" to "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0",
                    "svg" to "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"))
                if (root.attr("xmlns:$ns") == null) root.attrs = root.attrs + ("xmlns:$ns" to uri)
            val rootPar = page.children.firstOrNull { it.name == "anim:par" && it.attr("presentation:node-type") == "timing-root" }
                ?: Node("anim:par", mapOf("presentation:node-type" to "timing-root")).also { tr ->
                    val notes = page.children.indexOfFirst { it.name == "presentation:notes" }
                    if (notes >= 0) page.children.add(notes, tr) else page.children.add(tr)
                }
            rootPar.children.add(seq)
        }
        bump()
    }

    /** The transition as page style properties, as LibreOffice writes them; an older copy in the timing tree goes (see [setTransition]). */
    override fun setTransitionFx(slide: Int, t: documents.core.SlideTransition) {
        val page = pages.getOrNull(slide) ?: return
        setTransition(slide, Transitions.NONE)
        if (root.attr("xmlns:smil") == null) root.attrs = root.attrs + ("xmlns:smil" to "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0")
        setPageProps(page, SlideFx.odfTransitionProps(t))
        bump()
    }

    private fun removeNode(under: Node, target: Node): Boolean {
        if (under.children.removeAll { it === target }) return true
        return under.children.any { removeNode(it, target) }
    }

    // ---------------------------------------------------------------- shape look, backgrounds, themes, slide size (XML from Rust: SlideLook)
    override val supportsStyles get() = true
    private var stylesRoot: Node? = null
    /** Changes styles.xml (office:styles holds gradients, dashes, markers and fill images; the master pages and page layouts live there). */
    private fun editStyles(f: (Node) -> Unit) {
        val r = stylesRoot ?: entries["styles.xml"]?.let { parseXml(it, mixed = true) }?.also { stylesRoot = it } ?: return
        f(r); SlideLook.declareOdfNamespaces(r)
        entries["styles.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + r.toMixedXml().toString()).toByteArray() }
        bump()
    }
    private fun gradientName(f: SlideFill?) = "Voffice_Gradient_" + Integer.toHexString(listOf(f?.kind, f?.angleDeg, f?.stops).hashCode())

    override fun shapeStyle(slide: Int, id: Int): SlideShapeStyle? {
        val page = pages.getOrNull(slide) ?: return null; val i = indexOf(page, id).takeIf { it >= 0 } ?: return null
        return runCatching { OdpReader(entries, root).lookOf(page.children[i]) }.getOrNull()
    }

    override fun setShapeStyle(slide: Int, id: Int, style: SlideShapeStyle) {
        val (changes, defs) = SlideLook.odf(style, gradientName(style.fill))
        if (defs.isNotEmpty()) editStyles { SlideLook.addDefs(it, defs) }
        SlideLook.declareOdfNamespaces(root)
        setGraphic(slide, id, changes)
    }

    private val bgKeys = listOf("draw:fill", "draw:fill-color", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat", "draw:opacity",
        "presentation:background-visible", "draw:background-size")
    override fun setBackgroundFill(slide: Int, fill: SlideFill?) {
        val page = pages.getOrNull(slide) ?: return
        if (fill == null || fill.kind.toInt() != SlideLook.LINEAR && fill.kind.toInt() != SlideLook.RADIAL) return setBackground(slide, SlideLook.colorOf(fill))
        val name = gradientName(fill)
        val (changes, defs) = SlideLook.odf(SlideShapeStyle(fill, null, null, false, false), name)
        editStyles { SlideLook.addDefs(it, defs) }
        setPageProps(page, bgKeys.associateWith { null } + changes.filterKeys { it in bgKeys } + mapOf("presentation:background-visible" to "true", "draw:background-size" to "full"))
        bump()
    }

    override fun setBackgroundPicture(slide: Int, img: ImageBlock): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        val n = (entries.keys.mapNotNull { Regex("Pictures/voffice-bg(\\d+)\\.\\w+").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val path = "Pictures/voffice-bg$n.${img.ext}"; val name = "Voffice_Background_$n"
        entries[path] = img.bytes
        entries["META-INF/manifest.xml"]?.let { b -> val man = parseXml(b)
            man.children.add(Node("manifest:file-entry", mapOf("manifest:full-path" to path, "manifest:media-type" to if (img.ext == "png") "image/png" else "image/jpeg")))
            entries["META-INF/manifest.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + man.toMixedXml().toString()).toByteArray() } }
        editStyles { SlideLook.addDefs(it, listOf(name to "<draw:fill-image draw:name=\"$name\" xlink:href=\"$path\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>")) }
        setPageProps(page, bgKeys.associateWith { null } + mapOf("draw:fill" to "bitmap", "draw:fill-image-name" to name, "style:repeat" to "stretch",
            "presentation:background-visible" to "true", "draw:background-size" to "full"))
        bump(); return true
    }

    override fun applyBackgroundToAll(from: Int) {
        val src = pages.getOrNull(from) ?: return
        val props = styleNode(src.attr("draw:style-name"))?.child("style:drawing-page-properties")?.attrs.orEmpty()
        val bg = bgKeys.associateWith { props[it] }
        pages.forEachIndexed { i, p -> if (i != from) setPageProps(p, bg) }
        bump()
    }

    override fun theme(): SlideTheme? = entries["styles.xml"]?.let { runCatching { slideThemeFromOdfXml(String(it)) }.getOrNull() }

    /** The theme goes into each master page (LibreOffice 7.6+ reads it); its colours and fonts also go into the master backgrounds and
     *  the presentation text styles, so every version shows the change. */
    override fun applyTheme(theme: SlideTheme) {
        val dk = "#" + "%06x".format(theme.colors[0] and 0xFFFFFF); val lt = "#" + "%06x".format(theme.colors[1] and 0xFFFFFF)
        editStyles { st ->
            val el = parseXml(slideOdfThemeXml(theme).toByteArray(), mixed = true)
            val auto = st.all("style:style").toList()
            st.all("style:master-page").toList().forEach { m ->
                m.children.removeAll { it.name == "loext:theme" }; m.children.add(0, el.deep())
                auto.firstOrNull { it.attr("style:name") == m.attr("draw:style-name") && it.attr("style:family") == "drawing-page" }?.let { dp ->
                    val pr = dp.child("style:drawing-page-properties") ?: Node("style:drawing-page-properties", emptyMap()).also { dp.children.add(it) }
                    pr.attrs = pr.attrs - bgKeys.toSet() + mapOf("draw:fill" to "solid", "draw:fill-color" to lt)
                }
            }
            auto.filter { it.attr("style:family") == "presentation" }.forEach { ps ->
                val tp = ps.child("style:text-properties") ?: Node("style:text-properties", emptyMap()).also { ps.children.add(it) }
                val font = if ((ps.attr("style:name") ?: "").contains("title", ignoreCase = true)) theme.majorFont else theme.minorFont
                tp.attrs = tp.attrs - "style:font-name" + mapOf("fo:color" to dk) + (if (font.isNotBlank()) mapOf("fo:font-family" to font) else emptyMap())
            }
        }
    }

    override fun setSlideSize(wPt: Float, hPt: Float, fit: Int) {
        val ow = pageWpt; val oh = pageHpt
        if (wPt <= 0f || hPt <= 0f || (kotlin.math.abs(ow - wPt) < 0.01f && kotlin.math.abs(oh - hPt) < 0.01f)) return
        val pageProps = slideOdfPageProps(wPt, hPt).associate { it.key to it.value }
        fun rescale(parent: Node) { for (n in parent.children) {
            if (n.name == "presentation:notes") continue
            val x = Odf.pt(n.attr("svg:x")); val y = Odf.pt(n.attr("svg:y")); val w = Odf.pt(n.attr("svg:width")); val h = Odf.pt(n.attr("svg:height"))
            if (x != null && y != null && w != null && h != null) {
                val r = slideRescale(SlideRect(x / ow, y / oh, w / ow, h / oh), ow, oh, wPt, hPt, fit.toUByte())
                n.attrs = n.attrs + mapOf("svg:x" to cm(r.x * wPt), "svg:y" to cm(r.y * hPt), "svg:width" to cm(r.w * wPt), "svg:height" to cm(r.h * hPt))
            } else if (n.name == "draw:g") rescale(n)
            else if (n.name == "draw:line") listOf("1", "2").forEach { k ->
                val px = Odf.pt(n.attr("svg:x$k")) ?: return@forEach; val py = Odf.pt(n.attr("svg:y$k")) ?: return@forEach
                val r = slideRescale(SlideRect(px / ow, py / oh, 0f, 0f), ow, oh, wPt, hPt, fit.toUByte())
                n.attrs = n.attrs + mapOf("svg:x$k" to cm(r.x * wPt), "svg:y$k" to cm(r.y * hPt))
            }
        } }
        editStyles { st ->
            val masters = st.all("style:master-page").toList()
            val used = masters.mapNotNull { it.attr("style:page-layout-name") }.toSet()
            st.all("style:page-layout").filter { it.attr("style:name") in used }.forEach { pl ->
                val pr = pl.child("style:page-layout-properties") ?: Node("style:page-layout-properties", emptyMap()).also { pl.children.add(it) }
                pr.attrs = pr.attrs + pageProps
            }
            masters.forEach(::rescale)
        }
        pages.forEach(::rescale)
        pageWpt = wPt; pageHpt = hPt; bump()
    }

    // ---------------------------------------------------------------- media, connectors, picture details
    override val supportsMedia get() = true
    override val supportsConnectors get() = true
    override val supportsCharts get() = true
    override val supportsChartEdit get() = true
    override val supportsLayoutChange get() = true

    private fun nodeAt(slide: Int, id: Int): Pair<Int, Node>? {
        val page = pages.getOrNull(slide) ?: return null
        val i = indexOf(page, id).takeIf { it >= 0 } ?: return null
        return i to page.children[i]
    }
    private fun altOfNode(n: Node): String? =
        (n.child("svg:desc") ?: n.child("svg:title"))?.let { Odf.plain(it) }?.trim()?.takeIf { it.isNotEmpty() }
    private fun mediaOfNode(n: Node): SMedia? {
        val plugin = n.child("draw:plugin") ?: return null
        val href = plugin.attr("xlink:href")?.removePrefix("./") ?: return null
        val bytes = entries[href] ?: return null
        val ext = href.substringAfterLast('.', "")
        val mime = plugin.attr("draw:mime-type")?.takeIf { it.isNotBlank() } ?: SlideMedia.mimeOf(ext, MediaKinds.VIDEO)
        val poster = n.child("draw:image")?.attr("xlink:href")?.removePrefix("./")?.let { entries[it] }?.let { Picture.of(it) }
        return SMedia(SlideMedia.kindOf(mime, ext), mime, bytes, poster, href.substringAfterLast('/'))
    }
    private fun cropOfNode(n: Node): SCrop? {
        val clip = graphicProps(n)?.attr("fo:clip") ?: return null
        val parts = clip.removePrefix("rect(").removeSuffix(")").split(Regex("[,\\s]+")).filter { it.isNotEmpty() }
        if (parts.size != 4) return null
        val fw = Odf.pt(n.attr("svg:width")) ?: return null; val fh = Odf.pt(n.attr("svg:height")) ?: return null
        fun frac(v: String, frame: Float, other: String): Float {
            if (v.endsWith("%")) return (v.removeSuffix("%").toFloatOrNull() ?: 0f) / 100f
            val len = Odf.pt(v) ?: 0f; val otherLen = if (other.endsWith("%")) 0f else Odf.pt(other) ?: 0f
            val whole = frame + len + otherLen
            return if (whole > 0f) len / whole else 0f
        }
        return SCrop(frac(parts[3], fw, parts[1]), frac(parts[0], fh, parts[2]),
            frac(parts[1], fw, parts[3]), frac(parts[2], fh, parts[0])).takeIf { !it.isEmpty }
    }
    /** The id a connector names a shape by (xml:id, else draw:id), or null when it has none yet. */
    private fun xmlIdOf(n: Node): String? = n.attr("xml:id") ?: n.attr("draw:id")
    private fun resolveShapeId(page: Node, xmlId: String?): Int? {
        if (xmlId == null) return null
        val i = page.children.indexOfFirst { xmlIdOf(it) == xmlId }
        return if (i >= 0) idFor(page, i) else null
    }
    private fun connectorOfNode(page: Node, n: Node): SConnector? {
        if (n.name != "draw:connector") return null
        fun side(key: String, fallback: Int) = n.attr(key)?.toIntOrNull()?.let { SlideConnectors.sideOf(it) } ?: fallback
        return SConnector(resolveShapeId(page, n.attr("draw:start-shape")), side("draw:start-glue-point", Sides.RIGHT),
            resolveShapeId(page, n.attr("draw:end-shape")), side("draw:end-glue-point", Sides.LEFT))
    }
    /** Gives shape [n] an xml:id a connector can name it by, when it has none. */
    private fun ensureXmlId(page: Node, index: Int, objectId: Int): String {
        xmlIdOf(page.children[index])?.let { return it }
        val taken = HashSet<String>()
        fun walk(x: Node) { xmlIdOf(x)?.let(taken::add); x.children.forEach(::walk) }
        walk(root)
        var id = "vo-shape-$objectId"; var k = 1
        while (id in taken) id = "vo-shape-$objectId-" + k++
        page.children[index] = withAttrs(page.children[index], mapOf("xml:id" to id, "draw:id" to id))
        return id
    }
    private fun addManifest(path: String, mime: String) {
        entries["META-INF/manifest.xml"]?.let { b ->
            val man = parseXml(b)
            man.children.removeAll { it.attr("manifest:full-path") == path }
            man.children.add(Node("manifest:file-entry", mapOf("manifest:full-path" to path, "manifest:media-type" to mime)))
            entries["META-INF/manifest.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + man.toMixedXml().toString()).toByteArray() }
        }
    }

    override fun addMedia(slide: Int, bytes: ByteArray, mime: String, kind: Int, poster: ImageBlock?, name: String): Int? {
        val page = pages.getOrNull(slide) ?: return null
        if (bytes.isEmpty()) return null
        val k = kind.coerceIn(0, 1)
        val type = mime.trim().ifEmpty { if (k == MediaKinds.AUDIO) "audio/mpeg" else "video/mp4" }
        val ext = SlideMedia.extOf(type, name)
        val id = nextId()
        val n = (entries.keys.mapNotNull { Regex("Media/media(\\d+)\\..+").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val path = "Media/media$n.$ext"
        entries[path] = bytes; addManifest(path, type)
        val posterImg = poster ?: ImageBlock(SlideMedia.placeholderPoster, "png", 1, 1)
        val posterPath = "Pictures/voffice-poster$id.${posterImg.ext}"
        entries[posterPath] = posterImg.bytes
        addManifest(posterPath, if (posterImg.ext == "png") "image/png" else "image/jpeg")
        val aspect = if (poster != null && poster.hPx > 0) poster.wPx.toFloat() / poster.hPx else if (k == MediaKinds.VIDEO) 16f / 9f else 1f
        var w = pageWpt * if (k == MediaKinds.VIDEO) 0.5f else 0.14f; var h = w / aspect
        if (h > pageHpt * 0.62f) { h = pageHpt * 0.62f; w = h * aspect }
        val label = if (k == MediaKinds.AUDIO) "audio" else "video"
        val frame = Node("draw:frame", linkedMapOf("draw:name" to "Voffice $label $id", "draw:layer" to "layout",
            "svg:width" to cm(w), "svg:height" to cm(h), "svg:x" to cm((pageWpt - w) / 2), "svg:y" to cm((pageHpt - h) / 2)))
        frame.children.add(Node("draw:plugin", linkedMapOf("xlink:href" to path, "xlink:type" to "simple",
            "xlink:show" to "embed", "xlink:actuate" to "onLoad", "draw:mime-type" to type)))
        frame.children.add(Node("draw:image", linkedMapOf("xlink:href" to posterPath, "xlink:type" to "simple",
            "xlink:show" to "embed", "xlink:actuate" to "onLoad")))
        if (name.isNotBlank()) frame.children.add(Node("svg:desc", emptyMap()).also { d ->
            d.children.add(Node("#text", emptyMap()).also { it.text = name }); d.text = name })
        page.children.add(frame); bump()
        return id
    }
    override fun mediaOf(slide: Int, id: Int): SMedia? = nodeAt(slide, id)?.second?.let { mediaOfNode(it) }

    override fun altTextOf(slide: Int, id: Int): String? = nodeAt(slide, id)?.second?.let { altOfNode(it) }
    override fun setAltText(slide: Int, id: Int, text: String?) {
        val (_, n) = nodeAt(slide, id) ?: return
        n.children.removeAll { it.name == "svg:desc" || it.name == "svg:title" }
        val t = text?.trim()?.takeIf { it.isNotEmpty() }
        if (t != null) {
            if (root.attr("xmlns:svg") == null)
                root.attrs = root.attrs + ("xmlns:svg" to "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0")
            n.children.add(Node("svg:desc", emptyMap()).also { d ->
                d.children.add(Node("#text", emptyMap()).also { it.text = t }); d.text = t })
        }
        bump()
    }
    override fun cropOf(slide: Int, id: Int): SCrop? =
        nodeAt(slide, id)?.second?.takeIf { it.child("draw:image") != null }?.let { cropOfNode(it) }
    override fun setCrop(slide: Int, id: Int, crop: SCrop?): Boolean {
        val (_, n) = nodeAt(slide, id) ?: return false
        if (n.child("draw:image") == null) return false
        val fw = Odf.pt(n.attr("svg:width")) ?: return false; val fh = Odf.pt(n.attr("svg:height")) ?: return false
        if (crop == null || crop.isEmpty) { setGraphic(slide, id, mapOf("fo:clip" to null)); return true }
        val l = crop.left.coerceIn(0f, 0.9f); val r = crop.right.coerceIn(0f, 0.9f)
        val t = crop.top.coerceIn(0f, 0.9f); val b = crop.bottom.coerceIn(0f, 0.9f)
        val origW = fw / (1f - l - r).coerceAtLeast(0.05f); val origH = fh / (1f - t - b).coerceAtLeast(0.05f)
        // fo:clip rect(top right bottom left), as lengths of the whole picture cut away.
        setGraphic(slide, id, mapOf("fo:clip" to "rect(${cm(t * origH)} ${cm(r * origW)} ${cm(b * origH)} ${cm(l * origW)})"))
        return true
    }
    override fun replacePicture(slide: Int, id: Int, img: ImageBlock): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        val (_, n) = nodeAt(slide, id) ?: return false
        if (n.name != "draw:frame" || n.child("draw:image") == null) return false
        val path = "Pictures/voffice-repl${nextId()}.${img.ext}"
        entries[path] = img.bytes
        addManifest(path, if (img.ext == "png") "image/png" else "image/jpeg")
        val image = n.child("draw:image")
        if (image != null) n.replace(image, withAttrs(image, mapOf("xlink:href" to path)))
        else n.children.add(Node("draw:image", linkedMapOf("xlink:href" to path, "xlink:type" to "simple",
            "xlink:show" to "embed", "xlink:actuate" to "onLoad")))
        bump(); return true
    }

    /** An object's box as slide fractions (x, y, w, h), as [objects] reports it. */
    private fun boxFractions(slide: Int, id: Int): FloatArray? =
        objects(slide).firstOrNull { it.id == id }?.let { floatArrayOf(it.x, it.y, it.w, it.h) }
    /** Re-routes connector [n] between the shapes its ends are attached to (the Rust core's elbow route). */
    private fun rerouteConnector(slide: Int, page: Node, n: Node): Boolean {
        val conn = connectorOfNode(page, n) ?: return false
        if (conn.startId == null && conn.endId == null) return false
        val cur = boxFractions(slide, idFor(page, page.children.indexOfFirst { it === n }) ?: -1)
            ?: floatArrayOf(0.35f, 0.4f, 0.3f, 0.2f)
        val from = conn.startId?.let { boxFractions(slide, it) } ?: floatArrayOf(cur[0], cur[1] + cur[3] / 2, 0f, 0f)
        val to = conn.endId?.let { boxFractions(slide, it) } ?: floatArrayOf(cur[0] + cur[2], cur[1] + cur[3] / 2, 0f, 0f)
        val pts = SlideConnectors.route(from, conn.startSide, to, conn.endSide)
        val a = LinkedHashMap(n.attrs)
        a["svg:x1"] = cm(pts.first().first * pageWpt); a["svg:y1"] = cm(pts.first().second * pageHpt)
        a["svg:x2"] = cm(pts.last().first * pageWpt); a["svg:y2"] = cm(pts.last().second * pageHpt)
        n.attrs = a
        return true
    }
    private fun rerouteAttached(slide: Int, page: Node, xmlId: String?) {
        if (xmlId == null) return
        for (n in page.children.filter { it.name == "draw:connector" })
            if (n.attr("draw:start-shape") == xmlId || n.attr("draw:end-shape") == xmlId) rerouteConnector(slide, page, n)
    }
    override fun connectShapes(slide: Int, startId: Int, endId: Int, startSide: Int, endSide: Int, color: Int, kind: String): Int? {
        val page = pages.getOrNull(slide) ?: return null
        if (startId == endId) return null
        val (si, _) = nodeAt(slide, startId) ?: return null
        val (ei, _) = nodeAt(slide, endId) ?: return null
        val startXml = ensureXmlId(page, si, startId); val endXml = ensureXmlId(page, ei, endId)
        val id = nextId()
        val st = freshStyle("VofCn")
        addStyle("<style:style style:name=\"$st\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"none\" " +
            "draw:stroke=\"solid\" svg:stroke-color=\"#${"%06x".format(color and 0xFFFFFF)}\" svg:stroke-width=\"${cm(2f)}\"/></style:style>")
        val conn = Node("draw:connector", linkedMapOf("draw:name" to "Voffice connector $id", "draw:style-name" to st,
            "draw:layer" to "layout", "draw:type" to if (kind.startsWith("straight")) "line" else "standard",
            "draw:start-shape" to startXml, "draw:start-glue-point" to SlideConnectors.siteOf(startSide).toString(),
            "draw:end-shape" to endXml, "draw:end-glue-point" to SlideConnectors.siteOf(endSide).toString(),
            "svg:x1" to cm(pageWpt * 0.35f), "svg:y1" to cm(pageHpt * 0.4f),
            "svg:x2" to cm(pageWpt * 0.65f), "svg:y2" to cm(pageHpt * 0.6f)))
        page.children.add(conn)
        rerouteConnector(slide, page, conn)
        bump(); return id
    }
    override fun connectorOf(slide: Int, id: Int): SConnector? {
        val page = pages.getOrNull(slide) ?: return null
        return nodeAt(slide, id)?.second?.let { connectorOfNode(page, it) }
    }
    override fun setConnectorEnds(slide: Int, id: Int, startId: Int?, startSide: Int, endId: Int?, endSide: Int): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        val (_, n) = nodeAt(slide, id) ?: return false
        if (n.name != "draw:connector") return false
        val a = LinkedHashMap(n.attrs)
        if (startId == null) { a.remove("draw:start-shape"); a.remove("draw:start-glue-point") }
        else {
            val (si, _) = nodeAt(slide, startId) ?: return false
            a["draw:start-shape"] = ensureXmlId(page, si, startId)
            a["draw:start-glue-point"] = SlideConnectors.siteOf(startSide).toString()
        }
        if (endId == null) { a.remove("draw:end-shape"); a.remove("draw:end-glue-point") }
        else {
            val (ei, _) = nodeAt(slide, endId) ?: return false
            a["draw:end-shape"] = ensureXmlId(page, ei, endId)
            a["draw:end-glue-point"] = SlideConnectors.siteOf(endSide).toString()
        }
        n.attrs = a
        rerouteConnector(slide, page, n)
        bump(); return true
    }

    // ---------------------------------------------------------------- charts (embedded chart documents)
    private fun chartDirOf(n: Node): String? =
        n.child("draw:object")?.attr("xlink:href")?.removePrefix("./")?.takeIf { entries["$it/content.xml"] != null }
    override fun chartOf(slide: Int, id: Int): SChart? {
        val (_, n) = nodeAt(slide, id) ?: return null
        val dir = chartDirOf(n) ?: return null
        return runCatching { OdpReader(entries, root).chart(dir) }.getOrNull()
    }
    private fun chartTableXml(categories: List<String>, series: List<Pair<String, List<Double>>>): String {
        fun num(v: Double) = if (v.isFinite()) v.toString() else "0"
        val head = "<table:table-row><table:table-cell/>" + series.joinToString("") { "<table:table-cell office:value-type=\"string\"><text:p>${esc(it.first)}</text:p></table:table-cell>" } + "</table:table-row>"
        val rows = categories.mapIndexed { j, c -> "<table:table-row><table:table-cell office:value-type=\"string\"><text:p>${esc(c)}</text:p></table:table-cell>" +
            series.joinToString("") { (_, values) -> val v = values.getOrNull(j) ?: 0.0
                "<table:table-cell office:value-type=\"float\" office:value=\"${num(v)}\"><text:p>${num(v)}</text:p></table:table-cell>" } + "</table:table-row>" }
        return "<table:table table:name=\"local-table\">" + "<table:table-column/>".repeat(series.size + 1) + head + rows.joinToString("") + "</table:table>"
    }
    private fun chartSeriesXml(kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>): String {
        val palette = listOf("4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47")
        val last = categories.size + 1
        fun col(i: Int): String { var c = i; val sb = StringBuilder()
            while (c > 0) { sb.append('A' + (c - 1) % 26); c = (c - 1) / 26 }; return sb.reverse().toString() }
        return series.mapIndexed { i, _ ->
            val c = col(i + 2)
            "<chart:series chart:style-name=\"chSer$i\" chart:values-cell-range-address=\"local-table.\$$c\$2:local-table.\$$c\$$last\" " +
                "chart:label-cell-address=\"local-table.\$$c\$1\"><chart:data-point chart:repeated=\"${categories.size}\"/></chart:series>"
        }.joinToString("")
    }
    /** A whole embedded chart document (Object N/content.xml) over its own internal table. */
    private fun chartContentXml(kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String): String {
        val palette = listOf("4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47")
        val cls = when (kind) { 2 -> "chart:line"; 3 -> "chart:circle"; else -> "chart:bar" }
        val serStyles = series.indices.joinToString("") { i ->
            "<style:style style:name=\"chSer$i\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" " +
                "draw:fill-color=\"#${palette[i % palette.size]}\" draw:stroke=\"solid\" svg:stroke-color=\"#${palette[i % palette.size]}\"/></style:style>" }
        val titleXml = if (title.isBlank()) "" else
            "<chart:title chart:style-name=\"chTitle\"><text:p>${esc(title)}</text:p></chart:title>"
        val legend = if (series.size > 1 || kind == 3) "<chart:legend chart:legend-position=\"bottom\"/>" else ""
        val axes = if (kind == 3) "" else
            "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"><chart:categories chart:cell-range-address=\"local-table.\$A\$2:local-table.\$A\$${categories.size + 1}\"/></chart:axis>" +
            "<chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"><chart:grid chart:style-name=\"chGrid\"/></chart:axis>"
        return "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" +
            "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" " +
            "xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" " +
            "xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" " +
            "xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" " +
            "xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" office:version=\"1.3\">" +
            "<office:automatic-styles>" +
            "<style:style style:name=\"chTitle\" style:family=\"chart\"><style:text-properties fo:font-size=\"18pt\" fo:font-weight=\"bold\"/></style:style>" +
            "<style:style style:name=\"chPlot\" style:family=\"chart\"><style:chart-properties chart:vertical=\"${kind == 1}\" " +
            "chart:data-source-has-labels=\"both\"/></style:style>" +
            "<style:style style:name=\"chGrid\" style:family=\"chart\"><style:graphic-properties draw:stroke=\"solid\" svg:stroke-color=\"#d9d9d9\"/></style:style>" +
            serStyles + "</office:automatic-styles><office:body><office:chart>" +
            "<chart:chart chart:class=\"$cls\" svg:width=\"16cm\" svg:height=\"9cm\">$titleXml$legend" +
            "<chart:plot-area chart:style-name=\"chPlot\" chart:data-source-has-labels=\"both\">" +
            chartSeriesXml(kind, categories, series) + axes + "</chart:plot-area>" +
            chartTableXml(categories, series) +
            "</chart:chart></office:chart></office:body></office:document-content>"
    }
    override fun addChart(slide: Int, kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String): Int? {
        val page = pages.getOrNull(slide) ?: return null
        val cats = categories.map { it.trim() }.take(200)
        val sers = series.take(20).map { (name, values) -> name.trim().ifBlank { "Series" } to values }
        if (cats.isEmpty() || sers.isEmpty() || sers.all { it.second.isEmpty() }) return null
        val k = kind.coerceIn(0, 3)
        val obj = (entries.keys.mapNotNull { Regex("Object (\\d+)/content\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val dir = "Object $obj"
        entries["$dir/content.xml"] = chartContentXml(k, cats, sers, title.trim()).toByteArray()
        entries["$dir/styles.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" +
            "<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\">" +
            "<office:styles/></office:document-styles>").toByteArray()
        entries["$dir/meta.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" +
            "<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\">" +
            "<office:meta/></office:document-meta>").toByteArray()
        addManifest("$dir/", "application/vnd.oasis.opendocument.chart")
        addManifest("$dir/content.xml", "text/xml"); addManifest("$dir/styles.xml", "text/xml"); addManifest("$dir/meta.xml", "text/xml")
        val id = nextId(); val w = pageWpt * 0.8f; val h = pageHpt * 0.62f
        val frame = Node("draw:frame", linkedMapOf("draw:name" to "Voffice chart $id", "draw:layer" to "layout",
            "svg:width" to cm(w), "svg:height" to cm(h), "svg:x" to cm((pageWpt - w) / 2), "svg:y" to cm(pageHpt * 0.22f)))
        frame.children.add(Node("draw:object", linkedMapOf("xlink:href" to "./$dir", "xlink:type" to "simple",
            "xlink:show" to "embed", "xlink:actuate" to "onLoad")))
        page.children.add(frame); bump()
        return id
    }
    override fun updateChart(slide: Int, id: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String): Boolean {
        val (_, n) = nodeAt(slide, id) ?: return false
        val dir = chartDirOf(n) ?: return false
        val cats = categories.map { it.trim() }.take(200)
        val sers = series.take(20).map { (name, values) -> name.trim().ifBlank { "Series" } to values }
        if (cats.isEmpty() || sers.isEmpty() || sers.all { it.second.isEmpty() }) return false
        val doc = entries["$dir/content.xml"]?.let { runCatching { parseXml(it, mixed = true) }.getOrNull() } ?: return false
        val chart = doc.all("chart:chart").firstOrNull() ?: return false
        val kind = chartOf(slide, id)?.kind ?: 0
        // The internal table is replaced whole; the chart's own styles and axes stay.
        val oldTable = chart.child("table:table")
        val newTable = parse(chartTableXml(cats, sers))
        if (oldTable != null) chart.replace(oldTable, newTable) else chart.children.add(newTable)
        // Series elements follow the new count, with ranges over the new table.
        val plot = chart.child("chart:plot-area")
        if (plot != null) {
            val fresh = parse("<chart:plot-area>${chartSeriesXml(kind, cats, sers)}</chart:plot-area>").kids("chart:series")
            val at = plot.children.indexOfFirst { it.name == "chart:series" }.takeIf { it >= 0 } ?: 0
            plot.children.removeAll { it.name == "chart:series" }
            plot.children.addAll(at.coerceIn(0, plot.children.size), fresh)
            // The categories axis points at the new category range.
            plot.all("chart:categories").forEach { c ->
                c.attrs = c.attrs + ("chart:cell-range-address" to "local-table.\$A\$2:local-table.\$A\$${cats.size + 1}") }
            val styles = doc.all("office:automatic-styles").firstOrNull()
            if (styles != null) {
                val palette = listOf("4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47")
                sers.indices.forEach { i -> if (styles.children.none { it.attr("style:name") == "chSer$i" })
                    styles.children.add(parseXml(("<style:style style:name=\"chSer$i\" style:family=\"chart\"><style:graphic-properties " +
                        "draw:fill=\"solid\" draw:fill-color=\"#${palette[i % palette.size]}\" draw:stroke=\"solid\" " +
                        "svg:stroke-color=\"#${palette[i % palette.size]}\"/></style:style>").toByteArray())) }
            }
        }
        chart.children.removeAll { it.name == "chart:title" }
        val t = title.trim()
        if (t.isNotEmpty()) chart.children.add(0, parse("<chart:title><text:p>${esc(t)}</text:p></chart:title>"))
        entries["$dir/content.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + doc.toMixedXml().toString()).toByteArray() }
        bump(); return true
    }

    // ---------------------------------------------------------------- change layout
    override fun changeLayout(slide: Int, layout: Int): Boolean {
        val page = pages.getOrNull(slide) ?: return false
        if (layout !in SlideLayouts.ALL) return false
        if (layout == SlideLayouts.BLANK) { bump(); return true }
        fun cls(n: Node) = n.attr("presentation:class")
        fun isText(n: Node) = (n.name == "draw:frame" && n.child("draw:text-box") != null) ||
            (n.name == "draw:custom-shape" && n.all("text:p").any())
        val texts = page.children.filter(::isText)
        val title = texts.firstOrNull { cls(it) == "title" } ?: texts.firstOrNull()
        val subtitle = texts.firstOrNull { it !== title && cls(it) == "subtitle" }
        val body = texts.filter { it !== title && it !== subtitle }.toMutableList()
        val boxes = SlideLayouts.boxes(layout)
        val placed = ArrayList<Pair<Node, SlideLayouts.Box>>()
        for (which in listOf(0, 1, 2, 3, 4, 5, 6)) {
            val box = boxes.firstOrNull { it.which == which } ?: continue
            val node: Node? = when (which) {
                0 -> title; 1 -> subtitle ?: body.firstOrNull()?.also { body.remove(it) }
                6 -> page.children.firstOrNull { it.name == "draw:frame" && it.child("draw:image") != null && it.child("draw:plugin") == null }
                else -> body.firstOrNull()?.also { body.remove(it) }
            }
            if (node != null) placed += node to box
            else {
                val frame = parse(textFrameXml(nextId(), box.x, box.y, box.w, box.h,
                    listOf(if (which == 6) "Picture" else ""), box.size, box.bold, box.center, box.bullet))
                page.children.add(frame); placed += frame to box
            }
        }
        for ((node, box) in placed) {
            val i = page.children.indexOfFirst { it === node }
            if (i >= 0) page.children[i] = withAttrs(node, mapOf("svg:x" to cm(box.x * pageWpt), "svg:y" to cm(box.y * pageHpt),
                "svg:width" to cm(box.w * pageWpt), "svg:height" to cm(box.h * pageHpt)))
        }
        // The moved text takes the layout's sizes (its words are untouched); shapes keep their place on the page.
        val byIndex = placed.mapNotNull { (node, box) ->
            page.children.indexOfFirst { it === node || it.attr("draw:name") == node.attr("draw:name") }
                .takeIf { it >= 0 }?.let { it to box } }.toMap()
        deck().slides.getOrNull(slide)?.shapes?.forEach { sh ->
            val box = sh.key?.let { byIndex[it] } ?: return@forEach
            if (box.which != 6) sh.lines.forEach { formatLine(it, LineFmt(bold = box.bold, sizePt = box.size)) }
        }
        bump(); return true
    }

    // ---------------------------------------------------------------- table merge / split / style
    private fun tableGrid(t: Node): List<List<Node>> = t.kids("table:table-row").map { r ->
        r.children.filter { it.name == "table:table-cell" || it.name == "table:covered-table-cell" } }
    override fun mergeTableCells(slide: Int, id: Int, r1: Int, c1: Int, r2: Int, c2: Int): Boolean {
        val (_, t) = tableOf(slide, id) ?: return false
        if (t.children.any { it.name == "table:table-header-rows" || it.name == "table:table-rows" }) return false
        val grid = tableGrid(t)
        val ra = minOf(r1, r2); val rb = maxOf(r1, r2); val ca = minOf(c1, c2); val cb = maxOf(c1, c2)
        if (ra < 0 || ca < 0 || rb >= grid.size || (ra == rb && ca == cb) || grid.any { cb >= it.size }) return false
        for (r in ra..rb) for (c in ca..cb) {
            val cell = grid[r][c]
            if (cell.name == "table:covered-table-cell") return false
            val spanned = (cell.attr("table:number-columns-spanned")?.toIntOrNull() ?: 1) > 1 ||
                (cell.attr("table:number-rows-spanned")?.toIntOrNull() ?: 1) > 1
            if (spanned && !(r == ra && c == ca)) return false
        }
        val anchor = grid[ra][ca]
        val extra = ArrayList<String>()
        for (r in ra..rb) for (c in ca..cb) {
            if (r == ra && c == ca) continue
            val cell = grid[r][c]
            cellText(cell).takeIf { it.isNotBlank() }?.let(extra::add)
            setCellText(cell, "")
            val row = t.kids("table:table-row")[r]
            val at = row.children.indexOfFirst { it === cell }
            if (at >= 0) row.children[at] = Node("table:covered-table-cell", cell.attrs).also { cov ->
                cov.text = cell.text; cov.children.addAll(cell.children) }
        }
        var a = anchor.attrs
        a = if (cb > ca) a + ("table:number-columns-spanned" to (cb - ca + 1).toString()) else a - "table:number-columns-spanned"
        a = if (rb > ra) a + ("table:number-rows-spanned" to (rb - ra + 1).toString()) else a - "table:number-rows-spanned"
        anchor.attrs = a
        if (extra.isNotEmpty()) setCellText(anchor,
            (listOf(cellText(anchor)) + extra).filter { it.isNotBlank() }.joinToString("\n"))
        bump(); return true
    }
    override fun splitTableCell(slide: Int, id: Int, row: Int, col: Int): Boolean {
        val (_, t) = tableOf(slide, id) ?: return false
        val grid = tableGrid(t)
        for (r in grid.indices) for (c in grid[r].indices) {
            val cell = grid[r][c]
            val gs = cell.attr("table:number-columns-spanned")?.toIntOrNull() ?: 1
            val rs = cell.attr("table:number-rows-spanned")?.toIntOrNull() ?: 1
            if ((gs > 1 || rs > 1) && row in r until r + rs && col in c until c + gs) {
                cell.attrs = cell.attrs - "table:number-columns-spanned" - "table:number-rows-spanned"
                for (rr in r until minOf(r + rs, grid.size)) for (cc in c until minOf(c + gs, grid[rr].size)) {
                    val cov = grid[rr][cc]
                    if (cov.name == "table:covered-table-cell") {
                        val parent = t.kids("table:table-row")[rr]
                        val at = parent.children.indexOfFirst { it === cov }
                        if (at >= 0) parent.children[at] = Node("table:table-cell", cov.attrs).also { cell2 ->
                            cell2.text = cov.text; cell2.children.addAll(cov.children) }
                    }
                }
                bump(); return true
            }
        }
        return false
    }
    private val tableStyleColors = linkedMapOf(
        "blue" to listOf("4f7cac", "e3eaf3", "f2f5f9"), "orange" to listOf("ed7d31", "fbe5d6", "fdf2e9"),
        "green" to listOf("70ad47", "e2efda", "f2f7ed"), "grey" to listOf("595959", "d9d9d9", "f2f2f2"))
    override fun tableStyleOf(slide: Int, id: Int): String? {
        val (_, t) = tableOf(slide, id) ?: return null
        val name = t.attr("table:style-name") ?: return null
        return name.removePrefix("VofTableStyle-").takeIf { it in SlideTableStyles.ALL } ?: name
    }
    override fun setTableStyle(slide: Int, id: Int, style: String): Boolean {
        val (_, t) = tableOf(slide, id) ?: return false
        val colors = tableStyleColors[style.lowercase()] ?: if (style == "none") listOf("ffffff", "ffffff", "ffffff") else return false
        fun cellStyle(fill: String) = freshStyle("VofCe").also { name ->
            addStyle("<style:style style:name=\"$name\" style:family=\"table-cell\"><$cellGraphic draw:fill=\"solid\" " +
                "draw:fill-color=\"#$fill\" draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/>" +
                "<style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>") }
        val head = cellStyle(colors[0]); val band1 = cellStyle(colors[1]); val band2 = cellStyle(colors[2])
        tableGrid(t).forEachIndexed { r, row ->
            val st = if (r == 0) head else if (r % 2 == 1) band1 else band2
            row.forEach { cell -> cell.attrs = cell.attrs + ("table:style-name" to st) }
            t.kids("table:table-row").getOrNull(r)?.let { rowNode ->
                rowNode.attrs = rowNode.attrs + ("table:default-cell-style-name" to st) }
        }
        if (style == "none") t.attrs = t.attrs - "table:style-name"
        else {
            val marker = "VofTableStyle-${style.lowercase()}"
            if (styles()?.children?.none { it.attr("style:name") == marker } != false)
                addStyle("<style:style style:name=\"$marker\" style:family=\"table\"/>")
            t.attrs = t.attrs + ("table:style-name" to marker)
        }
        bump(); return true
    }

    override fun write(out: OutputStream) {
        val all = LinkedHashMap(entries)
        all["content.xml"] = with(Odf) { ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + root.toMixedXml().toString()).toByteArray() }
        Odf.writeOdfPackage(all, out)
    }
}

/**
 * Writes a [Deck] as a new .odp package from scratch (the counterpart of [Pptx.write]): text boxes and shapes with
 * their fills and outlines, pictures, tables, charts, embedded media, connectors, speaker notes, slide backgrounds
 * and hidden slides. The package is a plain OpenDocument presentation Impress opens, and [OdpDoc] reopens it for
 * editing like any other .odp.
 */
object Odp {
    private fun esc(t: String) = t.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")
    private fun cm(pt: Float) = String.format(Locale.US, "%.3fcm", pt / 28.3465f)
    private fun hex(c: Int) = "#" + "%06x".format(c and 0xFFFFFF)
    private const val NS = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" " +
        "xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" " +
        "xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" " +
        "xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" " +
        "xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\" " +
        "xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" office:version=\"1.3\""

    fun write(deck: Deck, out: OutputStream) {
        val wPt = deck.wPt.coerceAtLeast(72f); val hPt = deck.hPt.coerceAtLeast(72f)
        val files = LinkedHashMap<String, ByteArray>()
        val manifest = ArrayList<Pair<String, String>>()
        manifest += "/" to "application/vnd.oasis.opendocument.presentation"
        val styles = ArrayList<String>()
        val styleCache = HashMap<String, String>()
        var styleSeq = 0
        fun style(key: String, xml: (String) -> String): String = styleCache.getOrPut(key) {
            val name = "VofW${++styleSeq}"; styles += xml(name); name
        }
        fun textStyle(l: SLine): String = style("t|${l.sizePt}|${l.bold}|${l.italic}|${l.color}|${l.font}|${l.underline}") { name ->
            "<style:style style:name=\"$name\" style:family=\"text\"><style:text-properties fo:font-size=\"${l.sizePt}pt\"" +
                (if (l.bold) " fo:font-weight=\"bold\"" else "") + (if (l.italic) " fo:font-style=\"italic\"" else "") +
                (l.color?.let { " fo:color=\"${hex(it)}\"" } ?: "") +
                (l.font?.let { " fo:font-family=\"${esc(it)}\"" } ?: "") +
                (if (l.underline) " style:text-underline-style=\"solid\"" else "") + "/></style:style>"
        }
        fun paraStyle(align: Int): String = style("p|$align") { name ->
            "<style:style style:name=\"$name\" style:family=\"paragraph\"><style:paragraph-properties " +
                "fo:text-align=\"${when (align) { 1 -> "center"; 2 -> "end"; else -> "start" }}\"/></style:style>"
        }
        fun graphicStyle(sh: SShape): String {
            val crop = sh.crop?.takeIf { !it.isEmpty }
            val clip = crop?.let { c ->
                val fw = sh.w * wPt; val fh = sh.h * hPt
                val ow = fw / (1f - c.left - c.right).coerceAtLeast(0.05f); val oh = fh / (1f - c.top - c.bottom).coerceAtLeast(0.05f)
                " fo:clip=\"rect(${cm(c.top * oh)} ${cm(c.right * ow)} ${cm(c.bottom * oh)} ${cm(c.left * ow)})\""
            } ?: ""
            return style("g|${sh.fill}|${sh.line}|${sh.lineW}|${sh.anchor}|$clip") { name ->
                "<style:style style:name=\"$name\" style:family=\"graphic\"><style:graphic-properties " +
                    (if (sh.fill != null) "draw:fill=\"solid\" draw:fill-color=\"${hex(sh.fill)}\" " else "draw:fill=\"none\" ") +
                    (if (sh.line != null) "draw:stroke=\"solid\" svg:stroke-color=\"${hex(sh.line)}\" svg:stroke-width=\"${cm(if (sh.lineW > 0f) sh.lineW else 1f)}\" " else "draw:stroke=\"none\" ") +
                    "draw:textarea-vertical-align=\"${when (sh.anchor) { 1 -> "middle"; 2 -> "bottom"; else -> "top" }}\"$clip/></style:style>"
            }
        }
        fun paras(sh: SShape): String = sh.lines.ifEmpty { listOf(SLine("", 18f)) }.joinToString("") { l ->
            val align = if (l.align >= 0) l.align else if (sh.center) 1 else 0
            "<text:p text:style-name=\"${paraStyle(align)}\"><text:span text:style-name=\"${textStyle(l)}\">${esc(l.words)}</text:span></text:p>"
        }
        fun alt(sh: SShape): String = sh.altText?.takeIf { it.isNotBlank() }?.let { "<svg:desc>${esc(it)}</svg:desc>" } ?: ""
        var picSeq = 0; var mediaSeq = 0; var chartSeq = 0
        fun pictureFile(pic: Picture): String {
            val ext = when (Picture.typeOf(pic.bytes)) { "jpeg" -> "jpg"; "gif" -> "gif"; "bmp" -> "bmp"; "webp" -> "webp"; else -> "png" }
            val path = "Pictures/voffice${++picSeq}.$ext"
            files[path] = pic.bytes
            manifest += path to "image/" + if (ext == "jpg") "jpeg" else ext
            return path
        }
        fun chartObject(chart: SChart): String {
            val dir = "Object ${++chartSeq}"
            val cats = chart.categories; val sers = chart.series
            fun num(v: Double) = if (v.isFinite()) v.toString() else "0"
            fun col(i: Int): String { var c = i; val sb = StringBuilder()
                while (c > 0) { sb.append('A' + (c - 1) % 26); c = (c - 1) / 26 }; return sb.reverse().toString() }
            val palette = listOf("4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47")
            val serStyles = sers.indices.joinToString("") { i ->
                "<style:style style:name=\"chSer$i\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" " +
                    "draw:fill-color=\"#${palette[i % palette.size]}\" draw:stroke=\"solid\" svg:stroke-color=\"#${palette[i % palette.size]}\"/></style:style>" }
            val serXml = sers.mapIndexed { i, _ -> val c = col(i + 2)
                "<chart:series chart:style-name=\"chSer$i\" chart:values-cell-range-address=\"local-table.\$$c\$2:local-table.\$$c\$${cats.size + 1}\" " +
                    "chart:label-cell-address=\"local-table.\$$c\$1\"><chart:data-point chart:repeated=\"${cats.size}\"/></chart:series>" }.joinToString("")
            val table = "<table:table table:name=\"local-table\">" + "<table:table-column/>".repeat(sers.size + 1) +
                "<table:table-row><table:table-cell/>" + sers.joinToString("") { "<table:table-cell office:value-type=\"string\"><text:p>${esc(it.first)}</text:p></table:table-cell>" } + "</table:table-row>" +
                cats.mapIndexed { j, c -> "<table:table-row><table:table-cell office:value-type=\"string\"><text:p>${esc(c)}</text:p></table:table-cell>" +
                    sers.joinToString("") { (_, values) -> val v = values.getOrNull(j) ?: 0.0
                        "<table:table-cell office:value-type=\"float\" office:value=\"${num(v)}\"><text:p>${num(v)}</text:p></table:table-cell>" } + "</table:table-row>" }.joinToString("") +
                "</table:table>"
            val cls = when (chart.kind) { 2 -> "chart:line"; 3 -> "chart:circle"; else -> "chart:bar" }
            files["$dir/content.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content $NS>" +
                "<office:automatic-styles><style:style style:name=\"chPlot\" style:family=\"chart\">" +
                "<style:chart-properties chart:vertical=\"${chart.kind == 1}\" chart:data-source-has-labels=\"both\"/></style:style>" +
                serStyles + "</office:automatic-styles><office:body><office:chart>" +
                "<chart:chart chart:class=\"$cls\" svg:width=\"16cm\" svg:height=\"9cm\">" +
                (if (chart.title.isBlank()) "" else "<chart:title><text:p>${esc(chart.title)}</text:p></chart:title>") +
                (if (sers.size > 1 || chart.kind == 3) "<chart:legend chart:legend-position=\"bottom\"/>" else "") +
                "<chart:plot-area chart:style-name=\"chPlot\" chart:data-source-has-labels=\"both\">" + serXml +
                (if (chart.kind == 3) "" else "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\">" +
                    "<chart:categories chart:cell-range-address=\"local-table.\$A\$2:local-table.\$A\$${cats.size + 1}\"/></chart:axis>" +
                    "<chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"/>") +
                "</chart:plot-area>" + table + "</chart:chart></office:chart></office:body></office:document-content>").toByteArray()
            files["$dir/styles.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles $NS><office:styles/></office:document-styles>").toByteArray()
            files["$dir/meta.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta $NS><office:meta/></office:document-meta>").toByteArray()
            manifest += "$dir/" to "application/vnd.oasis.opendocument.chart"
            manifest += "$dir/content.xml" to "text/xml"; manifest += "$dir/styles.xml" to "text/xml"; manifest += "$dir/meta.xml" to "text/xml"
            return dir
        }
        val pages = StringBuilder()
        deck.slides.forEachIndexed { si, slide ->
            val pageStyle = style("page|${slide.bg}|${slide.hidden}") { name ->
                "<style:style style:name=\"$name\" style:family=\"drawing-page\"><style:drawing-page-properties " +
                    (slide.bg?.let { "draw:fill=\"solid\" draw:fill-color=\"${hex(it)}\" presentation:background-visible=\"true\" draw:background-size=\"full\" " } ?: "") +
                    (if (slide.hidden) "presentation:visibility=\"hidden\" " else "") + "/></style:style>"
            }
            pages.append("<draw:page draw:name=\"page${si + 1}\" draw:style-name=\"$pageStyle\" draw:master-page-name=\"Default\">")
            val keyToIndex = HashMap<Int, Int>()
            slide.shapes.forEachIndexed { i, sh -> sh.key?.let { keyToIndex[it] = i } }
            slide.shapes.forEachIndexed { i, sh ->
                val x = cm(sh.x * wPt); val y = cm(sh.y * hPt); val w = cm(sh.w * wPt); val h = cm(sh.h * hPt)
                val idAttrs = "xml:id=\"shape${i + 1}\" draw:id=\"shape${i + 1}\" draw:name=\"Shape ${i + 1}\" draw:layer=\"layout\""
                val box = "svg:width=\"$w\" svg:height=\"$h\" svg:x=\"$x\" svg:y=\"$y\""
                when {
                    sh.media != null -> {
                        val media = sh.media!!
                        val ext = SlideMedia.extOf(media.mime, media.name)
                        val path = "Media/media${++mediaSeq}.$ext"
                        files[path] = media.bytes; manifest += path to media.mime
                        val poster = media.poster ?: sh.image
                        pages.append("<draw:frame $idAttrs $box><draw:plugin xlink:href=\"$path\" xlink:type=\"simple\" xlink:show=\"embed\" " +
                            "xlink:actuate=\"onLoad\" draw:mime-type=\"${esc(media.mime)}\"/>")
                        poster?.let { pages.append("<draw:image xlink:href=\"${pictureFile(it)}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>") }
                        pages.append(alt(sh)).append("</draw:frame>")
                    }
                    sh.chart != null -> {
                        val dir = chartObject(sh.chart)
                        pages.append("<draw:frame $idAttrs $box><draw:object xlink:href=\"./$dir\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>")
                            .append(alt(sh)).append("</draw:frame>")
                    }
                    sh.table != null -> {
                        val rows = sh.table; val cols = rows.maxOfOrNull { it.size } ?: 0
                        val colStyle = style("col|${sh.w}|$cols") { name ->
                            "<style:style style:name=\"$name\" style:family=\"table-column\"><style:table-column-properties " +
                                "style:column-width=\"${cm(sh.w * wPt / cols.coerceAtLeast(1))}\" style:use-optimal-column-width=\"false\"/></style:style>" }
                        val rowStyle = style("row|${sh.h}|${rows.size}") { name ->
                            "<style:style style:name=\"$name\" style:family=\"table-row\"><style:table-row-properties " +
                                "style:row-height=\"${cm(sh.h * hPt / rows.size.coerceAtLeast(1))}\" style:use-optimal-row-height=\"false\"/></style:style>" }
                        fun cellStyle(fill: Int?): String = style("cell|$fill") { name ->
                            "<style:style style:name=\"$name\" style:family=\"table-cell\"><style:graphic-properties draw:fill=\"solid\" " +
                                "draw:fill-color=\"${hex(fill ?: 0xFFFFFFFF.toInt())}\" draw:textarea-vertical-align=\"middle\" " +
                                "fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/>" +
                                "<style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>" }
                        pages.append("<draw:frame $idAttrs $box><table:table>")
                        repeat(cols) { pages.append("<table:table-column table:style-name=\"$colStyle\"/>") }
                        rows.forEachIndexed { r, row ->
                            pages.append("<table:table-row table:style-name=\"$rowStyle\">")
                            row.forEachIndexed { c, text ->
                                val fill = sh.tableFill?.getOrNull(r)?.getOrNull(c)
                                    ?: if (r == 0) 0xFF4F7CAC.toInt() else if (r % 2 == 1) 0xFFE3EAF3.toInt() else 0xFFF2F5F9.toInt()
                                val line = SLine(text, 16f, bold = r == 0, color = if (r == 0 && sh.tableFill == null) -1 else 0xFF1F1F1F.toInt())
                                pages.append("<table:table-cell table:style-name=\"${cellStyle(fill)}\">")
                                text.split('\n').forEach { part ->
                                    pages.append("<text:p><text:span text:style-name=\"${textStyle(line)}\">${esc(part)}</text:span></text:p>") }
                                pages.append("</table:table-cell>")
                            }
                            pages.append("</table:table-row>")
                        }
                        pages.append("</table:table>").append(alt(sh)).append("</draw:frame>")
                    }
                    sh.connector != null || SlideShapes.isLine(sh.geom) -> {
                        val conn = sh.connector
                        fun anchorOf(id: Int?, side: Int): Pair<Float, Float>? =
                            id?.let { keyToIndex[it] }?.let { idx -> val t = slide.shapes[idx]
                                SlideConnectors.anchor(floatArrayOf(t.x, t.y, t.w, t.h), side) }
                        val a = anchorOf(conn?.startId, conn?.startSide ?: Sides.RIGHT) ?: (sh.x to (sh.y + sh.h / 2))
                        val b = anchorOf(conn?.endId, conn?.endSide ?: Sides.LEFT) ?: ((sh.x + sh.w) to (sh.y + sh.h / 2))
                        val startRef = conn?.let { c -> c.startId?.let { keyToIndex[it] }?.let { idx ->
                            " draw:start-shape=\"shape${idx + 1}\" draw:start-glue-point=\"${SlideConnectors.siteOf(c.startSide)}\"" } } ?: ""
                        val endRef = conn?.let { c -> c.endId?.let { keyToIndex[it] }?.let { idx ->
                            " draw:end-shape=\"shape${idx + 1}\" draw:end-glue-point=\"${SlideConnectors.siteOf(c.endSide)}\"" } } ?: ""
                        val tag = if (conn != null) "draw:connector" else "draw:line"
                        val type = if (conn != null) " draw:type=\"${if (sh.geom.startsWith("straight")) "line" else "standard"}\"" else ""
                        pages.append("<$tag $idAttrs draw:style-name=\"${graphicStyle(sh)}\"$type$startRef$endRef " +
                            "svg:x1=\"${cm(a.first * wPt)}\" svg:y1=\"${cm(a.second * hPt)}\" svg:x2=\"${cm(b.first * wPt)}\" svg:y2=\"${cm(b.second * hPt)}\">")
                            .append(alt(sh)).append("</$tag>")
                    }
                    sh.image != null -> {
                        pages.append("<draw:frame $idAttrs draw:style-name=\"${graphicStyle(sh)}\" $box>" +
                            "<draw:image xlink:href=\"${pictureFile(sh.image)}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>")
                            .append(alt(sh)).append("</draw:frame>")
                    }
                    sh.geom == "rect" && sh.fill == null && sh.line == null && sh.lines.isNotEmpty() -> {
                        pages.append("<draw:frame $idAttrs draw:style-name=\"${graphicStyle(sh)}\" $box><draw:text-box>")
                            .append(paras(sh)).append("</draw:text-box>").append(alt(sh)).append("</draw:frame>")
                    }
                    else -> {
                        pages.append("<draw:custom-shape $idAttrs draw:style-name=\"${graphicStyle(sh)}\" $box>")
                            .append(paras(sh))
                            .append("<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"${SlideShapes.odfType(sh.geom)}\"")
                            .append(if (sh.flipH) " draw:mirror-horizontal=\"true\"" else "")
                            .append(if (sh.flipV) " draw:mirror-vertical=\"true\"" else "")
                            .append("/>").append(alt(sh)).append("</draw:custom-shape>")
                    }
                }
            }
            if (slide.notes.isNotBlank()) {
                pages.append("<presentation:notes><draw:frame presentation:class=\"notes\" svg:width=\"16.8cm\" svg:height=\"13.4cm\" svg:x=\"2.1cm\" svg:y=\"14.1cm\"><draw:text-box>")
                slide.notes.lines().forEach { pages.append("<text:p>${esc(it)}</text:p>") }
                pages.append("</draw:text-box></draw:frame></presentation:notes>")
            }
            pages.append("</draw:page>")
        }
        val content = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content $NS>" +
            "<office:automatic-styles>" + styles.joinToString("") + "</office:automatic-styles>" +
            "<office:body><office:presentation>" + pages + "</office:presentation></office:body></office:document-content>"
        val stylesXml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles $NS>" +
            "<office:automatic-styles><style:page-layout style:name=\"PM1\"><style:page-layout-properties " +
            "fo:page-width=\"${cm(wPt)}\" fo:page-height=\"${cm(hPt)}\" style:print-orientation=\"landscape\" " +
            "fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\" fo:margin-left=\"0cm\" fo:margin-right=\"0cm\"/></style:page-layout></office:automatic-styles>" +
            "<office:styles/><office:master-styles><style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\"/></office:master-styles>" +
            "</office:document-styles>"
        files["content.xml"] = content.toByteArray()
        files["styles.xml"] = stylesXml.toByteArray()
        files["meta.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta $NS><office:meta/></office:document-meta>").toByteArray()
        manifest += "content.xml" to "text/xml"; manifest += "styles.xml" to "text/xml"; manifest += "meta.xml" to "text/xml"
        files["META-INF/manifest.xml"] = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" +
            "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">" +
            manifest.joinToString("") { (path, mime) ->
                "<manifest:file-entry manifest:full-path=\"${esc(path)}\" manifest:media-type=\"${esc(mime)}\"/>" } +
            "</manifest:manifest>").toByteArray()
        val all = LinkedHashMap<String, ByteArray>()
        all["mimetype"] = "application/vnd.oasis.opendocument.presentation".toByteArray()
        all.putAll(files)
        Odf.writeOdfPackage(all, out)
    }
}
