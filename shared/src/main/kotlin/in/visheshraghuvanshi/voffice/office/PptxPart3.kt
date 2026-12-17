package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import documents.core.SlideFill
import documents.core.SlideShapeStyle
import documents.core.SlideTheme
import documents.core.SlideRect
import documents.core.slideApplyThemeXml
import documents.core.slideBgXml
import documents.core.slideFontScale
import documents.core.slideRescale
import documents.core.slideSldSzXml
import documents.core.slideThemeFromXml
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class PptxDoc(private val entries: LinkedHashMap<String, ByteArray>) : DeckDoc {
    constructor(map: Map<String, ByteArray>) : this(LinkedHashMap(map))

    private val pres = parseXml(entries["ppt/presentation.xml"] ?: throw java.io.IOException("Not a .pptx file"))
    private val presRels = parseXml(entries["ppt/_rels/presentation.xml.rels"] ?: throw java.io.IOException("Broken .pptx (no relationships)"))
    private val sldIdLst = pres.all("p:sldIdLst").firstOrNull() ?: Node("p:sldIdLst", emptyMap()).also { pres.children.add(it) }
    private var wE: Float; private var hE: Float
    private class Src(var key: String, var root: Node, val idNode: Node)
    private val slides = mutableListOf<Src>()
    private val dirty = HashSet<String>()
    private val imgs = HashMap<String, Picture?>()
    private var relsDirty = false
    override var version by mutableIntStateOf(0)
        private set
    val wPt get() = wE / 12700f
    val hPt get() = hE / 12700f

    init {
        val sz = pres.all("p:sldSz").firstOrNull()
        wE = sz?.attr("cx")?.toFloatOrNull() ?: 12192000f; hE = sz?.attr("cy")?.toFloatOrNull() ?: 6858000f
        val rel = presRels.kids("Relationship").associate { it.attr("Id") to it.attr("Target") }
        for (id in sldIdLst.kids("p:sldId")) {
            val t = rel[id.attr("r:id")] ?: continue
            val key = if (t.startsWith("/")) t.drop(1) else "ppt/" + t
            entries[key]?.let { slides += Src(key, parseXml(it), id) }
        }
        if (slides.isEmpty()) throw java.io.IOException("This presentation has no slides.")
    }

    private fun relsOf(key: String): Map<String, String> =
        entries[key.substringBeforeLast('/') + "/_rels/" + key.substringAfterLast('/') + ".rels"]?.let { r -> parseXml(r).kids("Relationship").associate { it.attr("Id")!! to it.attr("Target")!! } } ?: emptyMap()

    // The reader caches parsed parts and relationships; addPicture changes a slide's relationships, so it drops the reader. A cached
    // reader kept the old .rels and an added picture was not drawn until the file was reopened (EditingFeaturesTest.slideEditsSurviveSaving).
    private var readerCache: PptxReader? = null
    private val reader: PptxReader get() = readerCache ?: PptxReader(entries, wE, hE, imgs).also { readerCache = it }
    override fun deck(): Deck = Deck(slides.map { s ->
        // The layout-aware reader is preferred; the simple one is kept as a fallback for packages it cannot follow.
        val m = runCatching { reader.slide(s.key, s.root) }.getOrElse { Pptx.parseSlide(s.root, relsOf(s.key), entries, wE, hE, imgs) }
        m.shapes.forEach { sh -> sh.key?.let { id -> nodeOf(s, id)?.let { n -> sh.link = linkOfNode(s, n) } } }
        val fx = SlideFx.pptxTransition(s.root)
        SlideM(m.shapes, m.bg, notesOf(s.key), fx?.kind?.toInt() ?: transitionOf(s.root), hidden = s.root.attr("show") == "0", fx = fx, anims = SlideFx.pptxAnims(s.root))
    }, wPt, hPt)

    /** The slide's transition (PowerPoint 2010+ writes it inside mc:AlternateContent; any p:transition found is read). */
    private fun transitionOf(root: Node): Int {
        val t = root.all("p:transition").firstOrNull() ?: return Transitions.NONE
        val k = t.children.firstOrNull()?.name ?: return Transitions.FADE
        return when (k.substringAfter(':')) {
            "fade", "dissolve" -> Transitions.FADE; "push", "pull" -> Transitions.PUSH; "wipe", "split", "strips", "blinds", "checker", "randomBar" -> Transitions.WIPE
            "cover" -> Transitions.COVER; "zoom", "newsflash", "circle" -> Transitions.ZOOM; else -> Transitions.FADE
        }
    }

    /** Text of the slide's notes page: the body placeholder, one line per paragraph ("" when the slide has no notes). */
    private fun notesOf(key: String): String = runCatching {
        val rel = entries[key.substringBeforeLast('/') + "/_rels/" + key.substringAfterLast('/') + ".rels"]?.let { parseXml(it) } ?: return ""
        val target = rel.kids("Relationship").firstOrNull { (it.attr("Type") ?: "").endsWith("/notesSlide") }?.attr("Target") ?: return ""
        val path = if (target.startsWith("/")) target.drop(1) else java.io.File(key.substringBeforeLast('/'), target).normalize().path.replace('\\', '/')
        val root = parseXml(entries[path] ?: return "")
        val body = root.all("p:sp").firstOrNull { sp -> sp.all("p:ph").any { it.attr("type") == "body" } } ?: return ""
        body.all("a:p").joinToString("\n") { p -> p.all("a:t").joinToString("") { it.text } }.trim()
    }.getOrDefault("")

    override fun setText(line: SLine, text: String) {
        val p = line.ref ?: return
        val runs = p.kids("a:r")
        if (runs.isEmpty()) return
        runs[0].child("a:t")?.text = text
        for (r in runs.drop(1)) p.children.remove(r)
        slides.firstOrNull { s -> s.root.all("a:p").any { it === p } }?.let { dirty += it.key }
        version++
    }

    override fun move(i: Int, to: Int) {
        if (i !in slides.indices || to !in slides.indices || i == to) return
        slides.add(to, slides.removeAt(i))
        sldIdLst.children.clear(); sldIdLst.children.addAll(slides.map { it.idNode })
        relsDirty = true; version++
    }

    override fun delete(i: Int) {
        if (slides.size <= 1 || i !in slides.indices) return
        val s = slides.removeAt(i)
        val rid = s.idNode.attr("r:id")
        sldIdLst.children.remove(s.idNode)
        presRels.children.removeAll { it.attr("Id") == rid }
        entries.remove(s.key); entries.remove(s.key.substringBeforeLast('/') + "/_rels/" + s.key.substringAfterLast('/') + ".rels")
        entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b); ct.children.removeAll { it.attr("PartName") == "/" + s.key }; entries["[Content_Types].xml"] = head(ct).toByteArray() }
        dirty.remove(s.key); relsDirty = true; version++
    }

    override fun duplicate(i: Int) {
        val src = slides.getOrNull(i) ?: return
        val n = (entries.keys.mapNotNull { Regex("ppt/slides/slide(\\d+)\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val key = "ppt/slides/slide$n.xml"
        val copy = parseXml(head(src.root).toByteArray())
        entries[key] = head(copy).toByteArray()
        val relKey = src.key.substringBeforeLast('/') + "/_rels/" + src.key.substringAfterLast('/') + ".rels"
        entries[relKey]?.let { b -> val r = parseXml(b); r.children.removeAll { (it.attr("Type") ?: "").endsWith("/notesSlide") }
            entries["ppt/slides/_rels/slide$n.xml.rels"] = head(r).toByteArray() }
        entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
            ct.children.add(Node("Override", mapOf("PartName" to "/$key", "ContentType" to "application/vnd.openxmlformats-officedocument.presentationml.slide+xml")))
            entries["[Content_Types].xml"] = head(ct).toByteArray() }
        val rid = "rIdDup$n"
        presRels.children.add(Node("Relationship", mapOf("Id" to rid, "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide", "Target" to "slides/slide$n.xml")))
        val nextId = (sldIdLst.kids("p:sldId").mapNotNull { it.attr("id")?.toLongOrNull() }.maxOrNull() ?: 255L) + 1
        val idNode = Node("p:sldId", mapOf("id" to nextId.toString(), "r:id" to rid))
        sldIdLst.children.add(idNode)
        val s = Src(key, parseXml(entries[key]!!), idNode)
        slides.add(i + 1, s)
        sldIdLst.children.clear(); sldIdLst.children.addAll(slides.map { it.idNode })
        relsDirty = true; version++
    }


    // ---------------------------------------------------------------- pictures and shapes
    override val supportsObjects: Boolean get() = true
    private fun treeOf(s: Src) = s.root.all("p:spTree").firstOrNull()
    private fun idOf(n: Node) = n.all("p:cNvPr").firstOrNull()?.attr("id")?.toIntOrNull()
    private fun isMine(n: Node) = (n.name == "p:sp" || n.name == "p:pic" || n.name == "p:cxnSp" || n.name == "p:grpSp") && n.all("p:cNvPr").firstOrNull()?.attr("name")?.let { it.startsWith("Voffice ") || it.startsWith("VOffice ") || it.startsWith("Documents ") } == true

    private fun xfrmXml(x: Long, y: Long, cx: Long, cy: Long) = "<a:xfrm><a:off x=\"$x\" y=\"$y\"/><a:ext cx=\"$cx\" cy=\"$cy\"/></a:xfrm>"

    private val editableNames = setOf("p:sp", "p:pic", "p:graphicFrame", "p:grpSp", "p:cxnSp")
    private fun editable(n: Node) = n.name in editableNames
    private fun nodeOf(s: Src, id: Int) = treeOf(s)?.children?.firstOrNull { editable(it) && idOf(it) == id }
    /** The element holding a shape's position: p:xfrm of a frame, the group's or the shape's a:xfrm. */
    private fun propsOf(n: Node): Node? = when (n.name) { "p:graphicFrame" -> n; "p:grpSp" -> n.child("p:grpSpPr"); else -> n.child("p:spPr") }
    private fun xfrmOf(n: Node): Node? = if (n.name == "p:graphicFrame") n.child("p:xfrm") else propsOf(n)?.child("a:xfrm")
    private fun rgbOf(n: Node?) = n?.child("a:srgbClr")?.attr("val")?.let { runCatching { (0xFF000000 or it.toLong(16)).toInt() }.getOrNull() }
    override val editsAllObjects get() = true
    override val supportsRotation get() = true

    override fun objects(slide: Int): List<SObject> {
        val s = slides.getOrNull(slide) ?: return emptyList(); val tree = treeOf(s) ?: return emptyList()
        val drawn by lazy { runCatching { reader.slide(s.key, s.root).shapes }.getOrDefault(emptyList()) }
        return tree.children.filter { editable(it) }.mapNotNull { n ->
            val id = idOf(n) ?: return@mapNotNull null
            val xf = xfrmOf(n); val off = xf?.child("a:off"); val ext = xf?.child("a:ext")
            // A placeholder without its own position sits where its layout puts it: use the box it is drawn in.
            val box: FloatArray = ext?.attr("cx")?.toFloatOrNull()?.let { cx -> val cy = ext.attr("cy")?.toFloatOrNull() ?: 0f
                floatArrayOf((off?.attr("x")?.toFloatOrNull() ?: 0f) / wE, (off?.attr("y")?.toFloatOrNull() ?: 0f) / hE, cx / wE, cy / hE) }
                ?: drawn.filter { it.key == id }.takeIf { it.isNotEmpty() }?.let { g -> val x0 = g.minOf { it.x }; val y0 = g.minOf { it.y }
                    floatArrayOf(x0, y0, g.maxOf { it.x + it.w } - x0, g.maxOf { it.y + it.h } - y0) }
                ?: return@mapNotNull null
            val ph = n.child("p:nvSpPr")?.child("p:nvPr")?.child("p:ph")
            val media = if (n.name == "p:pic") reader.mediaOf(s.key, n, posterOf(s, n)) else null
            val kind = when {
                media != null -> if (media.kind == MediaKinds.AUDIO) "audio" else "video"
                n.name == "p:pic" -> "picture"; n.name == "p:grpSp" -> "group"; n.name == "p:cxnSp" -> n.child("p:spPr")?.child("a:prstGeom")?.attr("prst") ?: "line"
                n.name == "p:graphicFrame" -> if (n.all("a:tbl").any()) "table" else "chart"
                ph != null || n.all("p:cNvSpPr").firstOrNull()?.attr("txBox") == "1" -> "text"
                else -> n.child("p:spPr")?.child("a:prstGeom")?.attr("prst") ?: "custom"
            }
            val spPr = n.child("p:spPr")
            val label = n.all("a:t").joinToString("") { it.text }.trim().take(40)
            val ar = if (box[3] > 0f) box[2] * wE / (box[3] * hE) else 1f
            SObject(id, kind, box[0], box[1], box[2], box[3], rgbOf(spPr?.child("a:solidFill")), ar,
                outline = rgbOf(spPr?.child("a:ln")?.child("a:solidFill")), rotation = (xf?.attr("rot")?.toFloatOrNull() ?: 0f) / 60000f,
                fromFile = !isMine(n), label = label, flipH = xf?.attr("flipH") == "1", flipV = xf?.attr("flipV") == "1",
                head = lineEnd(spPr?.child("a:ln")?.child("a:headEnd")), tail = lineEnd(spPr?.child("a:ln")?.child("a:tailEnd")), link = linkOfNode(s, n),
                media = media, altText = reader.altOf(n), crop = if (n.name == "p:pic") reader.cropOf(n) else null,
                connector = reader.connectorOf(n))
        }
    }
    private fun lineEnd(e: Node?): Int = when (e?.attr("type")) { "triangle" -> 1; "stealth" -> 2; "diamond" -> 3; "oval" -> 4; "arrow" -> 5; else -> 0 }

    /** The shape's xfrm, made when it has none (a placeholder placed by its layout) so it can be moved. */
    private fun ensureXfrm(slide: Int, n: Node): Node? {
        xfrmOf(n)?.let { return it }
        val o = objects(slide).firstOrNull { it.id == idOf(n) } ?: return null
        val xf = Node(if (n.name == "p:graphicFrame") "p:xfrm" else "a:xfrm", emptyMap())
        xf.children.add(Node("a:off", mapOf("x" to (o.x * wE).toLong().toString(), "y" to (o.y * hE).toLong().toString())))
        xf.children.add(Node("a:ext", mapOf("cx" to (o.w * wE).toLong().toString(), "cy" to (o.h * hE).toLong().toString())))
        val holder = propsOf(n) ?: (if (n.name == "p:grpSp") Node("p:grpSpPr", emptyMap()) else Node("p:spPr", emptyMap())).also { pr ->
            val at = n.children.indexOfFirst { it.name.startsWith("p:nv") } + 1; n.children.add(at, pr) }
        if (n.name == "p:graphicFrame") { val at = n.children.indexOfFirst { it.name == "p:nvGraphicFramePr" } + 1; n.children.add(at, xf) } else holder.children.add(0, xf)
        return xf
    }

    private fun addNode(slide: Int, xml: String): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val tree = treeOf(s) ?: return false
        tree.children.add(parseXml(xml.toByteArray())); dirty += s.key; version++; return true
    }

    override fun addPicture(slide: Int, img: ImageBlock): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        val n = (entries.keys.mapNotNull { Regex("ppt/media/image(\\d+)\\.\\w+").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val media = "ppt/media/image$n.${img.ext}"
        entries[media] = img.bytes
        entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
            if (ct.children.none { it.name == "Default" && it.attr("Extension") == img.ext })
                ct.children.add(0, Node("Default", mapOf("Extension" to img.ext, "ContentType" to if (img.ext == "png") "image/png" else "image/jpeg")))
            entries["[Content_Types].xml"] = head(ct).toByteArray() }
        val relKey = s.key.substringBeforeLast('/') + "/_rels/" + s.key.substringAfterLast('/') + ".rels"
        val rels = entries[relKey]?.let { parseXml(it) } ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
        val rid = "rIdDocImg$n"
        rels.children.add(Node("Relationship", mapOf("Id" to rid, "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image", "Target" to "../media/image$n.${img.ext}")))
        entries[relKey] = head(rels).toByteArray()
        val aspect = img.wPx.toFloat() / img.hPx
        var cx = wE * 0.4f; var cy = cx / aspect
        if (cy > hE * 0.7f) { cy = hE * 0.7f; cx = cy * aspect }
        val id = nextId(s)
        val xml = "<p:pic><p:nvPicPr><p:cNvPr id=\"$id\" name=\"Voffice picture $id\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>" +
            "<p:blipFill><a:blip r:embed=\"$rid\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>${xfrmXml(((wE - cx) / 2).toLong(), ((hE - cy) / 2).toLong(), cx.toLong(), cy.toLong())}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
        relsDirty = true; readerCache = null
        return addNode(slide, xml)
    }

    private fun nextId(s: Src): Int = (s.root.all("p:cNvPr").mapNotNull { it.attr("id")?.toIntOrNull() }.maxOrNull() ?: 1) + 1

    override fun addShape(slide: Int, kind: String, color: Int): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        val id = nextId(s); val cx = wE * 0.3f; val cy = hE * 0.3f
        val xml = "<p:sp><p:nvSpPr><p:cNvPr id=\"$id\" name=\"Voffice shape $id\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>${xfrmXml(((wE - cx) / 2).toLong(), ((hE - cy) / 2).toLong(), cx.toLong(), cy.toLong())}" +
            "<a:prstGeom prst=\"$kind\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"${"%06X".format(color and 0xFFFFFF)}\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr>" +
            "<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>"
        return addNode(slide, xml)
    }

    // ---------------------------------------------------------------- lines, flips, drawing order, groups
    override fun addLine(slide: Int, kind: String, color: Int, head: Int, tail: Int): Int? {
        val s = slides.getOrNull(slide) ?: return null
        val id = nextId(s); val cx = wE * 0.3f; val cy = hE * 0.2f
        val ln = documents.core.slideLineXml(documents.core.SlideLine(color, 2f, 0u, head.toUByte(), tail.toUByte()))
        val xml = "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"$id\" name=\"Voffice line $id\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>${xfrmXml(((wE - cx) / 2).toLong(), ((hE - cy) / 2).toLong(), cx.toLong(), cy.toLong())}" +
            "<a:prstGeom prst=\"$kind\"><a:avLst/></a:prstGeom>$ln</p:spPr></p:cxnSp>"
        return if (addNode(slide, xml)) id else null
    }

    override fun setLineEnds(slide: Int, id: Int, head: Int, tail: Int) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        val spPr = n.child("p:spPr") ?: return
        val ln = spPr.child("a:ln") ?: Node("a:ln", emptyMap()).also { spPr.children.add(spPr.children.indexOfLast { it.name in fills || it.name == "a:xfrm" || it.name == "a:prstGeom" || it.name == "a:custGeom" } + 1, it) }
        ln.children.removeAll { it.name == "a:headEnd" || it.name == "a:tailEnd" }
        val names = listOf("none", "triangle", "stealth", "diamond", "oval", "arrow")
        val at = ln.children.indexOfFirst { it.name == "a:extLst" }.let { if (it < 0) ln.children.size else it }   // schema order: ends before extLst
        ln.children.addAll(at, listOfNotNull(names.getOrNull(head)?.takeIf { head > 0 }?.let { Node("a:headEnd", mapOf("type" to it)) },
            names.getOrNull(tail)?.takeIf { tail > 0 }?.let { Node("a:tailEnd", mapOf("type" to it)) }))
        touch(s)
    }

    override val supportsFlip get() = true
    override fun flipObject(slide: Int, id: Int, horizontal: Boolean) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        if (n.name == "p:graphicFrame" || n.name == "p:grpSp") return
        val xf = ensureXfrm(slide, n) ?: return
        val f = documents.core.slideFlip((xf.attr("rot")?.toFloatOrNull() ?: 0f) / 60000f, xf.attr("flipH") == "1", xf.attr("flipV") == "1", horizontal)
        fun flag(k: String, on: Boolean) = if (on) mapOf(k to "1") else emptyMap()
        val rot = (f.rotationDeg * 60000).toLong().let { if (it == 0L) emptyMap() else mapOf("rot" to it.toString()) }
        xf.attrs = (xf.attrs - "rot" - "flipH" - "flipV") + rot + flag("flipH", f.flipH) + flag("flipV", f.flipV)
        touch(s)
    }

    override fun orderObjects(slide: Int, ids: List<Int>, how: Int) {
        val s = slides.getOrNull(slide) ?: return; val tree = treeOf(s) ?: return
        val drawn = setOf("p:sp", "p:pic", "p:grpSp", "p:graphicFrame", "p:cxnSp", "mc:AlternateContent")
        val slots = tree.children.indices.filter { tree.children[it].name in drawn }
        val nodes = slots.map { tree.children[it] }
        val sel = nodes.indices.filter { idOf(nodes[it]) in ids }.map { it.toUInt() }
        if (sel.isEmpty()) return
        val order = documents.core.slideReorder(nodes.indices.map { it.toUInt() }, sel, how.toUByte())
        order.forEachIndexed { k, from -> tree.children[slots[k]] = nodes[from.toInt()] }
        touch(s)
    }

    override val supportsGroups get() = true
    /** A shape's frame in EMU as a [documents.core.SlideRect] (null: it has none of its own). */
    private fun rectOf(n: Node): documents.core.SlideRect? {
        val xf = xfrmOf(n) ?: return null; val off = xf.child("a:off") ?: return null; val ext = xf.child("a:ext") ?: return null
        return documents.core.SlideRect(off.attr("x")?.toFloatOrNull() ?: 0f, off.attr("y")?.toFloatOrNull() ?: 0f, ext.attr("cx")?.toFloatOrNull() ?: 0f, ext.attr("cy")?.toFloatOrNull() ?: 0f)
    }
    private fun setRect(xf: Node, r: documents.core.SlideRect) {
        fun l(v: Float) = v.toLong().toString()
        xf.child("a:off")?.let { xf.replace(it, it.with(mapOf("x" to l(r.x), "y" to l(r.y)))) }
        xf.child("a:ext")?.let { xf.replace(it, it.with(mapOf("cx" to l(r.w.coerceAtLeast(0f)), "cy" to l(r.h.coerceAtLeast(0f))))) }
    }
    /** Drops the click animations of shapes that are about to be grouped or ungrouped (PowerPoint repairs a file whose timing
     *  names a shape inside a group). */
    private fun dropBuilds(slide: Int, s: Src, ids: Collection<Int>) {
        val builds = reader.clickBuilds(s.root)
        if (ids.any { it in builds }) builds.filterKeys { it !in ids }.entries.sortedBy { it.value.first }.let { rest -> setBuilds(slide, rest.map { it.key }, rest.map { it.value.second }) }
    }

    override fun groupObjects(slide: Int, ids: List<Int>): Int? {
        val s = slides.getOrNull(slide) ?: return null; val tree = treeOf(s) ?: return null
        val nodes = tree.children.filter { editable(it) && idOf(it) in ids }
        // PowerPoint groups neither placeholders nor tables.
        if (nodes.size < 2 || nodes.any { it.all("p:ph").any() || it.all("a:tbl").any() }) return null
        val rects = nodes.map { rectOf(it) ?: return null }
        val b = documents.core.slideBounds(rects)
        dropBuilds(slide, s, ids)
        val id = nextId(s)
        fun l(v: Float) = v.toLong().toString()
        val off = "x=\"${l(b.x)}\" y=\"${l(b.y)}\""; val ext = "cx=\"${l(b.w)}\" cy=\"${l(b.h)}\""
        val g = parseXml(("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"$id\" name=\"Voffice group $id\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>" +
            "<p:grpSpPr><a:xfrm><a:off $off/><a:ext $ext/><a:chOff $off/><a:chExt $ext/></a:xfrm></p:grpSpPr></p:grpSp>").toByteArray())
        val at = tree.children.indexOfFirst { it === nodes.last() }
        tree.children.add(at + 1, g)
        tree.children.removeAll { n -> nodes.any { it === n } }
        g.children.addAll(nodes)
        touch(s); return id
    }

    override fun ungroupObject(slide: Int, id: Int): List<Int> {
        val s = slides.getOrNull(slide) ?: return emptyList(); val tree = treeOf(s) ?: return emptyList()
        val g = nodeOf(s, id)?.takeIf { it.name == "p:grpSp" } ?: return emptyList()
        val xf = xfrmOf(g); val frame = rectOf(g) ?: return emptyList()
        val ch = xf?.let { x -> val o = x.child("a:chOff"); val e = x.child("a:chExt")
            if (o != null && e != null) documents.core.SlideRect(o.attr("x")?.toFloatOrNull() ?: 0f, o.attr("y")?.toFloatOrNull() ?: 0f, e.attr("cx")?.toFloatOrNull() ?: 0f, e.attr("cy")?.toFloatOrNull() ?: 0f) else null } ?: frame
        val rot = (xf?.attr("rot")?.toFloatOrNull() ?: 0f) / 60000f
        val gh = xf?.attr("flipH") == "1"; val gv = xf?.attr("flipV") == "1"
        val kids = g.children.filter { editable(it) || it.name == "mc:AlternateContent" }
        dropBuilds(slide, s, listOf(id))
        for (k in kids) {
            val kx = xfrmOf(k) ?: continue; var r = rectOf(k) ?: continue
            r = documents.core.slideChildOnSlide(r, ch, frame)
            var kr = (kx.attr("rot")?.toFloatOrNull() ?: 0f) / 60000f; var kh = kx.attr("flipH") == "1"; var kv = kx.attr("flipV") == "1"
            // The group's own flips and turn now belong to each child: mirrored and turned about the group's centre.
            val gcx = frame.x + frame.w / 2; val gcy = frame.y + frame.h / 2
            var cx = r.x + r.w / 2; var cy = r.y + r.h / 2
            if (gh) { cx = 2 * gcx - cx; kh = !kh; kr = 360f - kr }
            if (gv) { cy = 2 * gcy - cy; kv = !kv; kr = 360f - kr }
            if (rot != 0f) {
                val a = Math.toRadians(rot.toDouble()); val dx = cx - gcx; val dy = cy - gcy
                cx = gcx + (dx * Math.cos(a) - dy * Math.sin(a)).toFloat(); cy = gcy + (dx * Math.sin(a) + dy * Math.cos(a)).toFloat()
                kr += rot
            }
            setRect(kx, documents.core.SlideRect(cx - r.w / 2, cy - r.h / 2, r.w, r.h))
            val turn = (((kr % 360f) + 360f) % 360f * 60000).toLong()
            kx.attrs = (kx.attrs - "rot" - "flipH" - "flipV") + (if (turn != 0L) mapOf("rot" to turn.toString()) else emptyMap()) +
                (if (kh) mapOf("flipH" to "1") else emptyMap()) + (if (kv) mapOf("flipV" to "1") else emptyMap())
        }
        val at = tree.children.indexOfFirst { it === g }
        tree.children.removeAt(at); tree.children.addAll(at, kids)
        touch(s); return kids.mapNotNull { idOf(it) }
    }

    // ---------------------------------------------------------------- hidden slides, slide numbers
    override fun setHidden(slide: Int, hidden: Boolean) {
        val s = slides.getOrNull(slide) ?: return
        s.root.attrs = if (hidden) s.root.attrs + ("show" to "0") else s.root.attrs - "show"
        touch(s)
    }
    private fun isNumberBox(n: Node) = n.name == "p:sp" && n.all("p:cNvPr").firstOrNull()?.attr("name")?.startsWith("Voffice slide number") == true
    override val hasSlideNumbers get() = slides.any { s -> treeOf(s)?.children?.any(::isNumberBox) == true }
    override fun setSlideNumbers(on: Boolean) {
        slides.forEachIndexed { i, s ->
            val tree = treeOf(s) ?: return@forEachIndexed
            if (tree.children.removeAll(::isNumberBox)) touch(s)
            if (on) {
                val id = nextId(s)
                val x = (wE * 0.80f).toLong(); val y = (hE * 0.91f).toLong(); val cx = (wE * 0.16f).toLong(); val cy = (hE * 0.07f).toLong()
                val guid = "{" + java.util.UUID.randomUUID().toString().uppercase() + "}"
                addNode(i, "<p:sp><p:nvSpPr><p:cNvPr id=\"$id\" name=\"Voffice slide number $id\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>${xfrmXml(x, y, cx, cy)}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>" +
                    "<p:txBody><a:bodyPr wrap=\"none\" anchor=\"b\"/><a:lstStyle/><a:p><a:pPr algn=\"r\"/><a:fld id=\"$guid\" type=\"slidenum\"><a:rPr lang=\"en-US\" sz=\"1200\"><a:solidFill><a:srgbClr val=\"7F7F7F\"/></a:solidFill></a:rPr><a:t>${i + 1}</a:t></a:fld><a:endParaRPr lang=\"en-US\" sz=\"1200\"/></a:p></p:txBody></p:sp>")
            }
        }
        version++
    }

    // ---------------------------------------------------------------- tables
    override val supportsTables get() = true
    private fun tblOf(s: Src, id: Int) = nodeOf(s, id)?.takeIf { it.name == "p:graphicFrame" }?.all("a:tbl")?.firstOrNull()

    override fun addTable(slide: Int, rows: Int, cols: Int): Int? {
        val s = slides.getOrNull(slide) ?: return null
        val r = rows.coerceIn(1, 30); val c = cols.coerceIn(1, 12); val id = nextId(s)
        val cx = (wE * 0.8f).toLong(); val rh = (hE * 0.08f).toLong().coerceAtLeast(370840L); val cw = cx / c
        val head = "4F7CAC"
        fun ln(tag: String) = "<a:$tag w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:$tag>"
        fun cell(row: Int) = "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" sz=\"1600\"" + (if (row == 0) " b=\"1\"" else "") + ">" +
            (if (row == 0) "<a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill>" else "<a:solidFill><a:srgbClr val=\"1F1F1F\"/></a:solidFill>") + "</a:endParaRPr></a:p></a:txBody>" +
            "<a:tcPr>${ln("lnL")}${ln("lnR")}${ln("lnT")}${ln("lnB")}<a:solidFill><a:srgbClr val=\"${if (row == 0) head else if (row % 2 == 1) "E3EAF3" else "F2F5F9"}\"/></a:solidFill></a:tcPr></a:tc>"
        val xml = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"$id\" name=\"Voffice table $id\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>" +
            "<p:xfrm><a:off x=\"${((wE - cx) / 2).toLong()}\" y=\"${(hE * 0.28f).toLong()}\"/><a:ext cx=\"$cx\" cy=\"${rh * r}\"/></p:xfrm>" +
            "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>" +
            (0 until c).joinToString("") { "<a:gridCol w=\"$cw\"/>" } + "</a:tblGrid>" +
            (0 until r).joinToString("") { row -> "<a:tr h=\"$rh\">" + (0 until c).joinToString("") { cell(row) } + "</a:tr>" } +
            "</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
        return if (addNode(slide, xml)) id else null
    }

    private fun mergedIn(t: Node) = t.all("a:tc").any { tc -> listOf("gridSpan", "rowSpan", "hMerge", "vMerge").any { tc.attr(it) != null } }
    override fun tableHasMergedCells(slide: Int, id: Int): Boolean = slides.getOrNull(slide)?.let { tblOf(it, id) }?.let(::mergedIn) ?: false

    override fun tableCells(slide: Int, id: Int): List<List<String>>? {
        val s = slides.getOrNull(slide) ?: return null; val t = tblOf(s, id) ?: return null
        return t.kids("a:tr").map { tr -> tr.kids("a:tc").map { tc -> tc.child("a:txBody")?.kids("a:p")?.joinToString("\n") { p -> p.all("a:t").joinToString("") { it.text } } ?: "" } }
    }

    /** Writes [text] into a cell, one paragraph per line, keeping the first paragraph's and run's formatting. */
    private fun setCellText(tc: Node, text: String) {
        val body = tc.child("a:txBody") ?: Node("a:txBody", emptyMap()).also { b -> b.children.add(Node("a:bodyPr", emptyMap())); b.children.add(Node("a:lstStyle", emptyMap())); tc.children.add(0, b) }
        val p0 = body.child("a:p")
        val pPr = p0?.child("a:pPr")
        val rPr = p0?.all("a:rPr")?.firstOrNull() ?: p0?.child("a:endParaRPr")?.let { e -> Node("a:rPr", e.attrs).also { it.children.addAll(e.children.map { c -> c.deep() }) } }
        val end = p0?.child("a:endParaRPr")
        body.children.removeAll { it.name == "a:p" }
        for (line in text.split('\n')) {
            val p = Node("a:p", emptyMap())
            pPr?.let { p.children.add(it.deep()) }
            if (line.isNotEmpty()) p.children.add(Node("a:r", emptyMap()).also { r -> rPr?.let { r.children.add(it.deep()) }; r.children.add(Node("a:t", emptyMap()).also { it.text = line }) })
            (end ?: rPr?.let { Node("a:endParaRPr", it.attrs).also { e -> e.children.addAll(it.children.map { c -> c.deep() }) } })?.let { p.children.add(it.deep()) }
            body.children.add(p)
        }
    }

    override fun setTable(slide: Int, id: Int, cells: List<List<String>>): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val t = tblOf(s, id) ?: return false
        if (cells.isEmpty() || cells.all { it.isEmpty() }) return false
        val rows = t.kids("a:tr"); if (rows.isEmpty()) return false
        val merged = mergedIn(t)
        val r = if (merged) rows.size else cells.size
        val c = if (merged) rows.maxOf { it.kids("a:tc").size } else cells.maxOf { it.size }.coerceAtLeast(1)
        val grid = t.child("a:tblGrid") ?: return false
        if (!merged) {
            // columns: drop the extra, copy the last; the table keeps its width
            val cols = grid.kids("a:gridCol"); val total = cols.sumOf { it.attr("w")?.toLongOrNull() ?: 0L }.takeIf { it > 0 } ?: (wE * 0.8f).toLong()
            if (cols.size != c) {
                grid.children.removeAll { it.name == "a:gridCol" }
                repeat(c) { i -> grid.children.add((cols.getOrNull(i) ?: cols.last()).deep().with(mapOf("w" to (total / c).toString()))) }
                // widths are equal again when the count changes (PowerPoint's own Insert column does the same)
            }
            val keep = t.children.filter { it.name != "a:tr" }
            val newRows = (0 until r).map { ri ->
                val src = rows.getOrNull(ri) ?: rows.last().deep()
                val tcs = src.kids("a:tc")
                val out = src.with(emptyMap()); out.children.clear(); out.children.addAll(src.children.filter { it.name != "a:tc" })
                repeat(c) { ci -> out.children.add(tcs.getOrNull(ci) ?: tcs.last().deep()) }
                out
            }
            t.children.clear(); t.children.addAll(keep); t.children.addAll(newRows)
            // the frame's height follows the rows
            nodeOf(s, id)?.child("p:xfrm")?.child("a:ext")?.let { ext ->
                val h = newRows.sumOf { it.attr("h")?.toLongOrNull() ?: 0L }
                if (h > 0) nodeOf(s, id)!!.child("p:xfrm")!!.replace(ext, ext.with(mapOf("cy" to h.toString())))
            }
        }
        t.kids("a:tr").forEachIndexed { ri, tr -> tr.kids("a:tc").forEachIndexed { ci, tc -> setCellText(tc, cells.getOrNull(ri)?.getOrNull(ci) ?: "") } }
        touch(s); return true
    }

    // ---------------------------------------------------------------- hyperlinks and charts
    override val supportsLinks get() = true
    override val supportsCharts get() = true

    /** The slide's relationships: id to (target, type). */
    private fun slideRels(s: Src): Map<String, Pair<String, String?>> =
        entries[relKeyOf(s.key)]?.let { r -> parseXml(r).kids("Relationship").mapNotNull { rel -> rel.attr("Id")?.let { it to ((rel.attr("Target") ?: "") to rel.attr("Type")) } }.toMap() } ?: emptyMap()

    /** The hyperlink of a shape: a:hlinkClick inside its p:cNvPr, resolved through the slide's relationships. A click that
     *  jumps to another slide (action="ppaction://hlinksldjump", a /slide relationship) is not a web link and gives null. */
    private fun linkOfNode(s: Src, n: Node): String? {
        val rid = n.all("p:cNvPr").firstOrNull()?.child("a:hlinkClick")?.attr("r:id") ?: return null
        val (target, type) = slideRels(s)[rid] ?: return null
        return target.takeIf { it.isNotBlank() && (type == null || type.endsWith("/hyperlink")) }
    }
    override fun linkOf(slide: Int, id: Int): String? {
        val s = slides.getOrNull(slide) ?: return null
        return nodeOf(s, id)?.let { linkOfNode(s, it) }
    }

    /** Adds a relationship to slide [s] and returns its id (unique on that slide). */
    private fun addSlideRel(s: Src, type: String, target: String, idPrefix: String, external: Boolean = false): String {
        val relKey = relKeyOf(s.key)
        val rels = entries[relKey]?.let { parseXml(it) } ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
        var rid = idPrefix; var k = 1
        while (rels.children.any { it.attr("Id") == rid }) rid = idPrefix + "_" + k++
        val attrs = linkedMapOf("Id" to rid, "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/$type", "Target" to target)
        if (external) attrs["TargetMode"] = "External"
        rels.children.add(Node("Relationship", attrs))
        entries[relKey] = head(rels).toByteArray(); relsDirty = true; readerCache = null
        return rid
    }

    override fun setLink(slide: Int, id: Int, url: String?) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        val cNvPr = n.all("p:cNvPr").firstOrNull() ?: return
        val oldRid = cNvPr.child("a:hlinkClick")?.attr("r:id")
        cNvPr.children.removeAll { it.name == "a:hlinkClick" }
        if (oldRid != null && slideRels(s)[oldRid]?.second?.endsWith("/hyperlink") == true) {
            // The old relationship goes too, unless another shape still clicks through it.
            val used = HashSet<String>()
            fun walk(x: Node) { for ((k, v) in x.attrs) if (k == "r:id" || k == "r:embed" || k == "r:link") used += v; x.children.forEach(::walk) }
            walk(s.root)
            if (oldRid !in used) entries[relKeyOf(s.key)]?.let { b -> val rels = parseXml(b)
                rels.children.removeAll { it.attr("Id") == oldRid }; entries[relKeyOf(s.key)] = head(rels).toByteArray() }
        }
        val link = url?.trim()?.takeIf { it.isNotEmpty() }
        if (link != null) {
            val rid = addSlideRel(s, "hyperlink", link, "rIdVofLink$id", external = true)
            // Schema order inside p:cNvPr: a:hlinkClick, a:hlinkMouseOver, a:extLst.
            cNvPr.children.add(0, Node("a:hlinkClick", mapOf("r:id" to rid)))
        }
        relsDirty = true; touch(s)
    }

    private fun colName(col: Int): String {   // 1 = A, 27 = AA (the embedded sheet's columns)
        var c = col; val sb = StringBuilder()
        while (c > 0) { sb.append('A' + (c - 1) % 26); c = (c - 1) / 26 }
        return sb.reverse().toString()
    }
    private fun num(v: Double) = if (v.isFinite()) v.toString() else "0"

    /**
     * A chart part (ppt/charts/chartN.xml) with the data cached in it (c:strCache / c:numCache), so PowerPoint, LibreOffice
     * and this app's reader draw it as inserted. When [embedded] the part also points at an embedded workbook holding the
     * same table (Sheet1: categories in column A, one series per following column), which is what "Edit Data" opens;
     * without it (the native writer unavailable) the chart still opens and shows the cached values, it just has no
     * editable data sheet behind it.
     */
    private fun chartXml(kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String, embedded: Boolean): String {
        val palette = listOf("4F7CAC", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47")
        fun fill(i: Int) = "<c:spPr><a:solidFill><a:srgbClr val=\"${palette[i % palette.size]}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"${palette[i % palette.size]}\"/></a:solidFill></a:ln></c:spPr>"
        fun strCache(values: List<String>) = "<c:strCache><c:ptCount val=\"${values.size}\"/>" +
            values.mapIndexed { i, v -> "<c:pt idx=\"$i\"><c:v>${esc(v)}</c:v></c:pt>" }.joinToString("") + "</c:strCache>"
        val last = categories.size + 1
        fun ser(i: Int, name: String, values: List<Double>): String {
            val col = colName(i + 2)
            val vals = List(categories.size) { values.getOrNull(it) ?: 0.0 }
            val sb = StringBuilder("<c:ser><c:idx val=\"$i\"/><c:order val=\"$i\"/>")
            sb.append("<c:tx><c:strRef><c:f>Sheet1!$${col}$1</c:f>").append(strCache(listOf(name))).append("</c:strRef></c:tx>")
            when (kind) {
                2 -> sb.append("<c:spPr><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"${palette[i % palette.size]}\"/></a:solidFill></a:ln></c:spPr>")
                    .append("<c:marker><c:symbol val=\"circle\"/><c:size val=\"7\"/><c:spPr><a:solidFill><a:srgbClr val=\"${palette[i % palette.size]}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"${palette[i % palette.size]}\"/></a:solidFill></a:ln></c:spPr></c:marker>")
                3 -> { sb.append(fill(i))
                    categories.indices.forEach { j -> sb.append("<c:dPt><c:idx val=\"$j\"/><c:invertIfNegative val=\"0\"/>").append(fill(j)).append("</c:dPt>") }
                    sb.append("<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"1\"/><c:showBubbleSize val=\"0\"/><c:showLeaderLines val=\"1\"/></c:dLbls>") }
                else -> sb.append(fill(i))
            }
            sb.append("<c:cat><c:strRef><c:f>Sheet1!\$A\$2:\$A\$$last</c:f>").append(strCache(categories)).append("</c:strRef></c:cat>")
            sb.append("<c:val><c:numRef><c:f>Sheet1!$${col}$2:$${col}$$last</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"${vals.size}\"/>")
            vals.forEachIndexed { j, v -> sb.append("<c:pt idx=\"$j\"><c:v>${num(v)}</c:v></c:pt>") }
            sb.append("</c:numCache></c:numRef></c:val>")
            if (kind == 2) sb.append("<c:smooth val=\"0\"/>")
            return sb.append("</c:ser>").toString()
        }
        val sers = series.mapIndexed { i, (name, values) -> ser(i, name, values) }.joinToString("")
        val catAx = 111111111; val valAx = 222222222
        val plot = when (kind) {
            1 -> "<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>$sers<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"$catAx\"/><c:axId val=\"$valAx\"/></c:barChart>"
            2 -> "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>$sers<c:marker val=\"1\"/><c:smooth val=\"0\"/><c:axId val=\"$catAx\"/><c:axId val=\"$valAx\"/></c:lineChart>"
            3 -> "<c:pieChart><c:varyColors val=\"1\"/>$sers<c:firstSliceAng val=\"0\"/></c:pieChart>"
            else -> "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>$sers<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"$catAx\"/><c:axId val=\"$valAx\"/></c:barChart>"
        }
        val axes = if (kind == 3) "" else
            "<c:catAx><c:axId val=\"$catAx\"/><c:scaling><c:orientation val=\"${if (kind == 1) "maxMin" else "minMax"}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"${if (kind == 1) "l" else "b"}\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"$valAx\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>" +
            "<c:valAx><c:axId val=\"$valAx\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"${if (kind == 1) "b" else "l"}\"/><c:majorGridlines/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"$catAx\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>"
        val titleXml = if (title.isBlank()) "" else "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>" +
            "<a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>${esc(title)}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>"
        val legend = if (series.size > 1 || kind == 3) "<c:legend><c:legendPos val=\"b\"/><c:layout/><c:overlay val=\"0\"/></c:legend>" else ""
        return "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n" +
            "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">" +
            "<c:date1904 val=\"0\"/><c:style val=\"2\"/><c:chart>$titleXml<c:autoTitleDeleted val=\"${if (title.isBlank()) 1 else 0}\"/>" +
            "<c:plotArea><c:layout/>$plot$axes</c:plotArea>$legend<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>" +
            "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1200\"/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>" +
            (if (embedded) "<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData>" else "") + "</c:chartSpace>"
    }

    override fun addChart(slide: Int, kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String): Int? {
        val s = slides.getOrNull(slide) ?: return null
        val cats = categories.map { it.trim() }.take(200)
        val sers = series.take(20).map { (name, values) -> name.trim().ifBlank { "Series" } to values }
        if (cats.isEmpty() || sers.isEmpty() || sers.all { it.second.isEmpty() }) return null
        val k = kind.coerceIn(0, 3)
        // The embedded workbook behind "Edit Data" (Sheet1, as the c:f references name it); cached values alone when it cannot be written.
        val book = embeddedWorkbook(cats, sers)
        val n = (entries.keys.mapNotNull { Regex("ppt/charts/chart(\\d+)\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val part = "ppt/charts/chart$n.xml"
        entries[part] = chartXml(k, cats, sers, title.trim(), book != null).toByteArray()
        ctAdd(part, "application/vnd.openxmlformats-officedocument.drawingml.chart+xml")
        if (book != null) {
            val e = (entries.keys.mapNotNull { Regex("ppt/embeddings/Microsoft_Excel_Sheet(\\d+)\\.xlsx").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
            entries["ppt/embeddings/Microsoft_Excel_Sheet$e.xlsx"] = book
            entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
                if (ct.children.none { it.name == "Default" && it.attr("Extension") == "xlsx" })
                    ct.children.add(0, Node("Default", mapOf("Extension" to "xlsx", "ContentType" to "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")))
                entries["[Content_Types].xml"] = head(ct).toByteArray() }
            entries["ppt/charts/_rels/chart$n.xml.rels"] = head(parseXml(("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
                "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/package\" Target=\"../embeddings/Microsoft_Excel_Sheet$e.xlsx\"/></Relationships>").toByteArray())).toByteArray()
        }
        val rid = addSlideRel(s, "chart", "../charts/chart$n.xml", "rIdVofChart$n")
        val id = nextId(s)
        val cx = (wE * 0.8f).toLong(); val cy = (hE * 0.62f).toLong()
        val xml = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"$id\" name=\"Voffice chart $id\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>" +
            "<p:xfrm><a:off x=\"${((wE - cx) / 2).toLong()}\" y=\"${(hE * 0.22f).toLong()}\"/><a:ext cx=\"$cx\" cy=\"$cy\"/></p:xfrm>" +
            "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"$rid\"/></a:graphicData></a:graphic></p:graphicFrame>"
        return if (addNode(slide, xml)) id else null
    }

    override fun updateObject(slide: Int, id: Int, x: Float, y: Float, w: Float, h: Float, color: Int?) {
        val s = slides.getOrNull(slide) ?: return; val node = nodeOf(s, id) ?: return
        val old = objects(slide).firstOrNull { it.id == id } ?: return
        val xf = ensureXfrm(slide, node) ?: return
        val cx = (w.coerceIn(0.01f, 1f) * wE); val cy = if (node.name == "p:pic") cx / old.aspect else h.coerceIn(0.01f, 1f) * hE
        val px = (x.coerceIn(-0.5f, 1f) * wE).toLong(); val py = (y.coerceIn(-0.5f, 1f) * hE).toLong()
        // A group keeps its children's own coordinate space (chOff / chExt), so they move and scale with it.
        val oldOff = xf.child("a:off"); val oldExt = xf.child("a:ext")
        val ch = if (node.name == "p:grpSp") listOf(xf.child("a:chOff") ?: Node("a:chOff", mapOf("x" to (oldOff?.attr("x") ?: "0"), "y" to (oldOff?.attr("y") ?: "0"))),
            xf.child("a:chExt") ?: Node("a:chExt", mapOf("cx" to (oldExt?.attr("cx") ?: "1"), "cy" to (oldExt?.attr("cy") ?: "1")))) else emptyList()
        xf.children.clear(); xf.children.add(Node("a:off", mapOf("x" to px.toString(), "y" to py.toString()))); xf.children.add(Node("a:ext", mapOf("cx" to cx.toLong().toString(), "cy" to cy.toLong().toString())))
        xf.children.addAll(ch)
        if (color != null) setFillNode(node, color)
        // An attached connector keeps its ends on their shapes; shapes take their connectors with them.
        if (node.name == "p:cxnSp") rerouteConnector(slide, node) else rerouteAttached(slide, id)
        dirty += s.key; version++
    }

    override fun removeObject(slide: Int, id: Int) {
        val s = slides.getOrNull(slide) ?: return; val tree = treeOf(s) ?: return
        tree.children.firstOrNull { editable(it) && idOf(it) == id }?.let { tree.children.remove(it); dirty += s.key; version++ }
        // Connectors that were attached to it keep their geometry with that end free.
        for (n in tree.children.filter { it.name == "p:cxnSp" }) {
            val pr = n.child("p:nvCxnSpPr")?.child("p:cNvCxnSpPr") ?: continue
            if (pr.children.removeAll { (it.name == "a:stCxn" || it.name == "a:endCxn") && it.attr("id")?.toIntOrNull() == id }) dirty += s.key
        }
        // An animation of a shape that is gone makes PowerPoint offer to repair the file: drop it with the shape.
        val anims = SlideFx.pptxAnims(s.root)
        if (anims.any { it.key.toInt() == id }) setAnims(slide, anims.filter { it.key.toInt() != id })
    }

    private val fills = setOf("a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill")
    /** Replaces a shape's fill, in schema order (after the geometry, before the outline). */
    private fun setFillNode(n: Node, color: Int?) {
        if (n.name != "p:sp") return
        val spPr = n.child("p:spPr") ?: Node("p:spPr", emptyMap()).also { n.children.add(n.children.indexOfFirst { it.name.startsWith("p:nv") } + 1, it) }
        spPr.children.removeAll { it.name in fills }
        val at = spPr.children.indexOfLast { it.name == "a:xfrm" || it.name == "a:prstGeom" || it.name == "a:custGeom" } + 1
        spPr.children.add(at, if (color == null) Node("a:noFill", emptyMap()) else Node("a:solidFill", emptyMap()).also { it.children.add(Node("a:srgbClr", mapOf("val" to hex(color)))) })
    }

    override fun setFill(slide: Int, id: Int, color: Int?) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        setFillNode(n, color); touch(s)
    }

    override fun setOutline(slide: Int, id: Int, color: Int?, widthPt: Float) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        if (n.name != "p:sp" && n.name != "p:pic" && n.name != "p:cxnSp") return
        val spPr = n.child("p:spPr") ?: return
        val ends = spPr.child("a:ln")?.children?.filter { it.name == "a:headEnd" || it.name == "a:tailEnd" }.orEmpty()   // a line keeps its arrows
        spPr.children.removeAll { it.name == "a:ln" }
        val ln = Node("a:ln", if (color == null) emptyMap() else mapOf("w" to (widthPt * 12700).toLong().toString()))
        ln.children.add(if (color == null) Node("a:noFill", emptyMap()) else Node("a:solidFill", emptyMap()).also { it.children.add(Node("a:srgbClr", mapOf("val" to hex(color)))) })
        ln.children.addAll(ends)
        val at = spPr.children.indexOfLast { it.name in fills || it.name == "a:xfrm" || it.name == "a:prstGeom" || it.name == "a:custGeom" } + 1
        spPr.children.add(at, ln); touch(s)
    }

    override fun setRotation(slide: Int, id: Int, degrees: Float) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        val xf = ensureXfrm(slide, n) ?: return
        val r = (((degrees % 360f) + 360f) % 360f)
        xf.attrs = if (r == 0f) xf.attrs - "rot" else xf.attrs + ("rot" to (r * 60000).toLong().toString())
        touch(s)
    }

    override fun duplicateObject(slide: Int, id: Int): Int? {
        val s = slides.getOrNull(slide) ?: return null; val tree = treeOf(s) ?: return null; val n = nodeOf(s, id) ?: return null
        ensureXfrm(slide, n)   // the copy is placed by its own position, not where the layout puts the original
        val copy = parseXml(n.toXml().toString().toByteArray())
        val newId = nextId(s)
        // Every id inside (a group has one per child) must be new; the first one is the copy's own.
        var next = newId
        fun renumber(x: Node) { if (x.name == "p:cNvPr") { x.attrs = x.attrs + ("id" to (next++).toString()) + ("name" to ("Voffice copy " + (next - 1))) }; x.children.forEach(::renumber) }
        renumber(copy)
        // A placeholder's copy stays one, so its text keeps the layout's look (PowerPoint does the same when pasting on a slide).
        tree.children.add(tree.children.indexOfFirst { it === n } + 1, copy)
        val o = objects(slide).firstOrNull { it.id == id }
        if (o != null) updateObject(slide, newId, (o.x + 0.03f).coerceAtMost(0.95f), (o.y + 0.03f).coerceAtMost(0.95f), o.w, o.h, null)
        o?.media?.let { addMediaTiming(s, newId, it.kind) }
        touch(s); return newId
    }

    // ---------------------------------------------------------------- slide editing
    private fun hex(c: Int) = "%06X".format(c and 0xFFFFFF)
    private fun srcOf(n: Node) = slides.firstOrNull { s -> s.root.all(n.name).any { it === n } }
    private fun touch(s: Src?) { if (s != null) dirty += s.key; version++ }
    private fun ctAdd(part: String, type: String) = entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
        if (ct.children.none { it.attr("PartName") == "/$part" }) ct.children.add(Node("Override", mapOf("PartName" to "/$part", "ContentType" to type)))
        entries["[Content_Types].xml"] = head(ct).toByteArray() }
    private fun relKeyOf(key: String) = key.substringBeforeLast('/') + "/_rels/" + key.substringAfterLast('/') + ".rels"
    private fun esc(t: String) = t.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")

    /** A text box ("Voffice text N", so it can be moved, resized and reordered). */
    private fun textBoxXml(id: Int, x: Float, y: Float, w: Float, h: Float, lines: List<String>, size: Float, bold: Boolean, center: Boolean, bullet: Boolean): String {
        val ps = lines.ifEmpty { listOf("") }.joinToString("") { t ->
            val ppr = if (center) "<a:pPr algn=\"ctr\"><a:buNone/></a:pPr>" else if (bullet) "<a:pPr marL=\"342900\" indent=\"-342900\"><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/></a:pPr>" else "<a:pPr><a:buNone/></a:pPr>"
            "<a:p>$ppr<a:r><a:rPr lang=\"en-US\" sz=\"${(size * 100).toInt()}\"${if (bold) " b=\"1\"" else ""} dirty=\"0\"/><a:t>${esc(t)}</a:t></a:r></a:p>"
        }
        return "<p:sp><p:nvSpPr><p:cNvPr id=\"$id\" name=\"Voffice text $id\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>${xfrmXml((x * wE).toLong(), (y * hE).toLong(), (w * wE).toLong(), (h * hE).toLong())}" +
            "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\" anchor=\"${if (center) "ctr" else "t"}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>$ps</p:txBody></p:sp>"
    }

    override fun addSlide(after: Int, layout: Int, texts: List<String>): Boolean {
        val src = slides.getOrNull(after.coerceIn(0, slides.lastIndex)) ?: return false
        val n = (entries.keys.mapNotNull { Regex("ppt/slides/slide(\\d+)\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val key = "ppt/slides/slide$n.xml"
        val boxes = SlideLayouts.boxes(layout)
        val shapes = boxes.mapIndexed { i, b -> textBoxXml(i + 2, b.x, b.y, b.w, b.h, SlideLayouts.textFor(layout, b, texts).lines(), b.size, b.bold, b.center, b.bullet) }.joinToString("")
        val xml = "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">" +
            "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>$shapes</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
        entries[key] = (head(parseXml(xml.toByteArray()))).toByteArray()
        // The new slide uses the layout (and so the master, theme and background) of the slide it follows.
        val layoutRel = entries[relKeyOf(src.key)]?.let { parseXml(it) }?.kids("Relationship")?.firstOrNull { (it.attr("Type") ?: "").endsWith("/slideLayout") }
        val rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
            (layoutRel?.let { "<Relationship Id=\"rId1\" Type=\"${it.attr("Type")}\" Target=\"${it.attr("Target")}\"/>" } ?: "") + "</Relationships>"
        entries["ppt/slides/_rels/slide$n.xml.rels"] = head(parseXml(rels.toByteArray())).toByteArray()
        ctAdd(key, "application/vnd.openxmlformats-officedocument.presentationml.slide+xml")
        val rid = "rIdNew$n"
        presRels.children.add(Node("Relationship", mapOf("Id" to rid, "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide", "Target" to "slides/slide$n.xml")))
        val nextSldId = (sldIdLst.kids("p:sldId").mapNotNull { it.attr("id")?.toLongOrNull() }.maxOrNull() ?: 255L) + 1
        val idNode = Node("p:sldId", mapOf("id" to nextSldId.toString(), "r:id" to rid))
        slides.add((after + 1).coerceIn(0, slides.size), Src(key, parseXml(entries[key]!!), idNode))
        sldIdLst.children.clear(); sldIdLst.children.addAll(slides.map { it.idNode })
        relsDirty = true; readerCache = null; version++
        return true
    }

    override fun addTextBox(slide: Int, text: String): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        return addNode(slide, textBoxXml(nextId(s), 0.25f, 0.4f, 0.5f, 0.18f, text.lines(), 24f, false, false, false))
    }

    override fun formatLine(line: SLine, f: LineFmt) {
        val p = line.ref ?: return
        val s = srcOf(p)
        for (r in p.kids("a:r")) {
            val old = r.child("a:rPr") ?: Node("a:rPr", mapOf("lang" to "en-US")).also { r.children.add(0, it) }
            var rpr = old.with(mapOf("b" to f.bold?.let { if (it) "1" else "0" }, "i" to f.italic?.let { if (it) "1" else "0" },
                "u" to f.underline?.let { if (it) "sng" else "none" }, "sz" to f.sizePt?.let { (it * 100).toInt().toString() }).filterValues { it != null })
            if (f.color != null) {
                rpr.children.removeAll { it.name in setOf("a:solidFill", "a:noFill", "a:gradFill", "a:pattFill", "a:grpFill") }
                rpr.children.add(if (rpr.children.firstOrNull()?.name == "a:ln") 1 else 0, parseXml("<a:solidFill xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:srgbClr val=\"${hex(f.color)}\"/></a:solidFill>".toByteArray()).let { Node("a:solidFill", emptyMap()).also { n -> n.children.addAll(it.children) } })
            }
            r.replace(old, rpr)
        }
        if (f.font != null) for (r in p.kids("a:r")) {
            val rpr = r.child("a:rPr") ?: Node("a:rPr", mapOf("lang" to "en-US")).also { r.children.add(0, it) }
            rpr.children.removeAll { it.name == "a:latin" || it.name == "a:cs" }
            // a:latin comes after the fills and effects, before ea / cs / sym / links
            val at = rpr.children.indexOfFirst { it.name in setOf("a:ea", "a:sym", "a:hlinkClick", "a:hlinkMouseOver", "a:rtl", "a:extLst") }.takeIf { it >= 0 } ?: rpr.children.size
            rpr.children.add(at, Node("a:latin", mapOf("typeface" to f.font)))
            rpr.children.add(at + 1, Node("a:cs", mapOf("typeface" to f.font)))
        }
        if (f.align != null || f.level != null || f.list != null || f.spacing != null) {
            val old = p.child("a:pPr")
            var ppr = old ?: Node("a:pPr", emptyMap())
            if (f.align != null) ppr = ppr.with(mapOf("algn" to when (f.align) { 1 -> "ctr"; 2 -> "r"; else -> "l" }))
            val lvl = f.level?.coerceIn(0, 4) ?: ppr.attr("lvl")?.toIntOrNull() ?: line.level
            if (f.level != null) ppr = ppr.with(mapOf("lvl" to lvl.takeIf { it > 0 }?.toString()))
            if (f.list != null) {
                // the hanging indent that keeps wrapped lines clear of the bullet, deeper by level
                ppr = if (f.list == Lists.NONE) ppr.with(mapOf("marL" to (lvl * 457200).toString(), "indent" to "0"))
                      else ppr.with(mapOf("marL" to ((lvl + 1) * 342900).toString(), "indent" to "-342900"))
                ppr.children.removeAll { it.name in setOf("a:buNone", "a:buChar", "a:buAutoNum", "a:buBlip", "a:buFont", "a:buFontTx") }
                val bu = when (f.list) {
                    Lists.BULLET -> listOf(Node("a:buFont", mapOf("typeface" to "Arial")), Node("a:buChar", mapOf("char" to if (lvl % 2 == 0) "•" else "–")))
                    Lists.NUMBER -> listOf(Node("a:buFont", mapOf("typeface" to "+mj-lt")), Node("a:buAutoNum", mapOf("type" to when (lvl % 3) { 1 -> "alphaLcPeriod"; 2 -> "romanLcPeriod"; else -> "arabicPeriod" })))
                    else -> listOf(Node("a:buNone", emptyMap()))
                }
                // after lnSpc / spcBef / spcAft / buClr / buSz, before tabLst / defRPr / extLst
                val at = ppr.children.indexOfFirst { it.name in setOf("a:tabLst", "a:defRPr", "a:extLst") }.takeIf { it >= 0 } ?: ppr.children.size
                ppr.children.addAll(at, bu)
            } else if (f.level != null && line.bullet && ppr.attr("marL") != null) ppr = ppr.with(mapOf("marL" to ((lvl + 1) * 342900).toString()))
            if (f.spacing != null) {
                ppr.children.removeAll { it.name == "a:lnSpc" }
                if (f.spacing != 1f) ppr.children.add(0, Node("a:lnSpc", emptyMap()).also { it.children.add(Node("a:spcPct", mapOf("val" to (f.spacing * 100000).toInt().toString()))) })
            }
            if (old == null) p.children.add(0, ppr) else p.replace(old, ppr)
        }
        touch(s)
    }

    override fun setBackground(slide: Int, color: Int?) {
        val s = slides.getOrNull(slide) ?: return
        val csld = s.root.child("p:cSld") ?: return
        csld.children.removeAll { it.name == "p:bg" }
        if (color != null) csld.children.add(0, Node("p:bg", emptyMap()).also { bg ->
            bg.children.add(Node("p:bgPr", emptyMap()).also { pr ->
                pr.children.add(Node("a:solidFill", emptyMap()).also { it.children.add(Node("a:srgbClr", mapOf("val" to hex(color)))) })
                pr.children.add(Node("a:effectLst", emptyMap()))
            })
        })
        readerCache = null; touch(s)
    }

    override fun setNotes(slide: Int, text: String) {
        val s = slides.getOrNull(slide) ?: return
        val paras = text.trimEnd().lines().joinToString("") { l -> if (l.isEmpty()) "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>" else "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>${esc(l)}</a:t></a:r></a:p>" }
        val relKey = relKeyOf(s.key)
        val rels = entries[relKey]?.let { parseXml(it) } ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
        val target = rels.kids("Relationship").firstOrNull { (it.attr("Type") ?: "").endsWith("/notesSlide") }?.attr("Target")
        val ns = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\""
        if (target != null) {
            val path = if (target.startsWith("/")) target.drop(1) else java.io.File(s.key.substringBeforeLast('/'), target).normalize().path.replace('\\', '/')
            val root = entries[path]?.let { parseXml(it) } ?: return
            val body = root.all("p:sp").firstOrNull { sp -> sp.all("p:ph").any { it.attr("type") == "body" } }
            if (body != null) {
                val tx = body.child("p:txBody") ?: Node("p:txBody", emptyMap()).also { body.children.add(it) }
                tx.children.removeAll { it.name == "a:p" }
                if (tx.child("a:bodyPr") == null) tx.children.add(0, Node("a:bodyPr", emptyMap()))
                tx.children.addAll(parseXml("<x $ns>$paras</x>".toByteArray()).children)
            } else root.all("p:spTree").firstOrNull()?.children?.add(parseXml(("<p:sp $ns><p:nvSpPr><p:cNvPr id=\"90\" name=\"Notes Placeholder\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>$paras</p:txBody></p:sp>").toByteArray()))
            entries[path] = head(root).toByteArray(); version++; relsDirty = true
            return
        }
        if (text.isBlank()) return
        // A new notes page needs the presentation's notes master; one is added when the file has none.
        val master = ensureNotesMaster()
        val n = (entries.keys.mapNotNull { Regex("ppt/notesSlides/notesSlide(\\d+)\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val key = "ppt/notesSlides/notesSlide$n.xml"
        entries[key] = head(parseXml(("<p:notes $ns><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>" +
            "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>" +
            "<p:txBody><a:bodyPr/><a:lstStyle/>$paras</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>").toByteArray())).toByteArray()
        entries["ppt/notesSlides/_rels/notesSlide$n.xml.rels"] = head(parseXml(("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
            "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"../${master.removePrefix("ppt/")}\"/>" +
            "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/${s.key.substringAfterLast('/')}\"/></Relationships>").toByteArray())).toByteArray()
        ctAdd(key, "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml")
        rels.children.add(Node("Relationship", mapOf("Id" to "rIdNotes$n", "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide", "Target" to "../notesSlides/notesSlide$n.xml")))
        entries[relKey] = head(rels).toByteArray()
        relsDirty = true; version++
    }

    /** The notes master's part name, creating a plain one (with its own theme) when the presentation has none. */
    private fun ensureNotesMaster(): String {
        presRels.kids("Relationship").firstOrNull { (it.attr("Type") ?: "").endsWith("/notesMaster") }?.attr("Target")?.let { return if (it.startsWith("/")) it.drop(1) else "ppt/$it" }
        val key = "ppt/notesMasters/notesMaster1.xml"
        val themeN = (entries.keys.mapNotNull { Regex("ppt/theme/theme(\\d+)\\.xml").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val theme = entries.keys.firstOrNull { it.startsWith("ppt/theme/theme") }?.let { entries[it] }
        if (theme != null) { entries["ppt/theme/theme$themeN.xml"] = theme; ctAdd("ppt/theme/theme$themeN.xml", "application/vnd.openxmlformats-officedocument.theme+xml") }
        entries[key] = head(parseXml(("<p:notesMaster xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">" +
            "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>" +
            "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>").toByteArray())).toByteArray()
        entries["ppt/notesMasters/_rels/notesMaster1.xml.rels"] = head(parseXml(("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
            (if (theme != null) "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme$themeN.xml\"/>" else "") + "</Relationships>").toByteArray())).toByteArray()
        ctAdd(key, "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml")
        presRels.children.add(Node("Relationship", mapOf("Id" to "rIdNotesMaster", "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster", "Target" to "notesMasters/notesMaster1.xml")))
        // p:notesMasterIdLst goes right after p:sldMasterIdLst.
        val lst = Node("p:notesMasterIdLst", emptyMap()).also { it.children.add(Node("p:notesMasterId", mapOf("r:id" to "rIdNotesMaster"))) }
        val at = pres.children.indexOfFirst { it.name == "p:sldMasterIdLst" }
        pres.children.add(if (at >= 0) at + 1 else 0, lst)
        return key
    }

    override fun reorderObject(slide: Int, id: Int, forward: Boolean) {
        val s = slides.getOrNull(slide) ?: return; val tree = treeOf(s) ?: return
        val i = tree.children.indexOfFirst { editable(it) && idOf(it) == id }.takeIf { it >= 0 } ?: return
        val drawn = setOf("p:sp", "p:pic", "p:grpSp", "p:graphicFrame", "p:cxnSp", "mc:AlternateContent")
        val j = if (forward) (i + 1 until tree.children.size).firstOrNull { tree.children[it].name in drawn } else (i - 1 downTo 0).firstOrNull { tree.children[it].name in drawn }
        if (j == null) return
        val n = tree.children.removeAt(i); tree.children.add(j, n); touch(s)
    }

    override fun setTransition(slide: Int, kind: Int) {
        val s = slides.getOrNull(slide) ?: return
        val root = s.root
        root.children.removeAll { it.name == "p:transition" || (it.name == "mc:AlternateContent" && it.all("p:transition").any()) }
        if (kind != Transitions.NONE) {
            val inner = when (kind) { Transitions.PUSH -> "<p:push dir=\"l\"/>"; Transitions.WIPE -> "<p:wipe dir=\"r\"/>"; Transitions.COVER -> "<p:cover dir=\"l\"/>"; Transitions.ZOOM -> "<p:zoom/>"; else -> "<p:fade/>" }
            val t = parseXml("<p:transition xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" spd=\"med\">$inner</p:transition>".toByteArray())
            val node = Node("p:transition", mapOf("spd" to "med")).also { it.children.addAll(t.children) }
            // Schema order: cSld, clrMapOvr, transition, timing, extLst.
            val after = root.children.indexOfLast { it.name == "p:cSld" || it.name == "p:clrMapOvr" }
            root.children.add(after + 1, node)
        }
        touch(s)
    }

    override val supportsBuilds: Boolean get() = true

    /** One click per shape, each an entrance with PowerPoint's own preset for its effect (see [setAnims]). */
    override fun setBuilds(slide: Int, keys: List<Int>, effects: List<Int>) = setAnims(slide, SlideFx.builds(keys, effects))

    override fun setAnims(slide: Int, anims: List<documents.core.SlideAnim>) {
        val s = slides.getOrNull(slide) ?: return
        val media = mediaTimingPars(s)
        SlideFx.setPptxAnims(s.root, anims)
        if (media.isNotEmpty()) {
            // The timing tree was replaced: the media click nodes go back beside the new animations.
            if (s.root.child("p:timing") == null) {
                for (par in media) par.all("p:spTgt").firstOrNull()?.attr("spid")?.toIntOrNull()?.let { spid ->
                    addMediaTiming(s, spid, mediaOf(slide, spid)?.kind ?: MediaKinds.VIDEO) }
            } else {
                val lst = s.root.child("p:timing")?.all("p:cTn")?.firstOrNull { it.attr("nodeType") == "tmRoot" }?.child("p:childTnLst")
                lst?.children?.addAll(media)
            }
        }
        touch(s)
    }

    override fun setTransitionFx(slide: Int, t: documents.core.SlideTransition) {
        val s = slides.getOrNull(slide) ?: return
        SlideFx.setPptxTransition(s.root, t); touch(s)
    }

    // ---------------------------------------------------------------- shape look, backgrounds, themes, slide size (XML from Rust: SlideLook)
    override val supportsStyles get() = true
    private fun partOf(base: String, t: String) = if (t.startsWith("/")) t.drop(1) else java.io.File(base.substringBeforeLast('/'), t).normalize().path.replace('\\', '/')
    private fun relTargets(part: String, type: String): List<String> = (if (part == "ppt/presentation.xml") presRels else entries[relKeyOf(part)]?.let { parseXml(it) })
        ?.kids("Relationship")?.filter { (it.attr("Type") ?: "").endsWith("/$type") }?.mapNotNull { r -> r.attr("Target")?.let { partOf(part, it) } } ?: emptyList()
    /** The theme parts of the slide masters (the notes master's theme is left alone). */
    private fun themeKeys() = relTargets("ppt/presentation.xml", "slideMaster").flatMap { relTargets(it, "theme") }.distinct().filter { it in entries }

    override fun theme(): SlideTheme? = themeKeys().firstNotNullOfOrNull { k -> runCatching { slideThemeFromXml(String(entries[k]!!)) }.getOrNull() }

    override fun shapeStyle(slide: Int, id: Int): SlideShapeStyle? =
        slides.getOrNull(slide)?.let { nodeOf(it, id) }?.child("p:spPr")?.let { SlideLook.styleOf(it, theme()?.colors ?: emptyList()) }

    override fun setShapeStyle(slide: Int, id: Int, style: SlideShapeStyle) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id)?.takeIf { it.name == "p:sp" || it.name == "p:cxnSp" || it.name == "p:pic" } ?: return
        val spPr = n.child("p:spPr") ?: return
        n.replace(spPr, SlideLook.applied(spPr, style)); touch(s)
    }

    private fun putBg(s: Src, bg: Node?) {
        val csld = s.root.child("p:cSld") ?: return
        csld.children.removeAll { it.name == "p:bg" }
        if (bg != null) csld.children.add(0, bg)
        readerCache = null; touch(s)
    }

    override fun setBackgroundFill(slide: Int, fill: SlideFill?) {
        val s = slides.getOrNull(slide) ?: return
        if (fill == null || fill.kind.toInt() == SlideLook.SOLID) return setBackground(slide, fill?.color)
        putBg(s, parseXml(slideBgXml(fill).toByteArray()))
    }

    /** Stores a picture in ppt/media and relates it to slide [s]; returns the relationship id. */
    private fun addImageRel(s: Src, img: ImageBlock, prefix: String): String {
        val n = (entries.keys.mapNotNull { Regex("ppt/media/image(\\d+)\\.\\w+").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        entries["ppt/media/image$n.${img.ext}"] = img.bytes
        entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
            if (ct.children.none { it.name == "Default" && it.attr("Extension") == img.ext })
                ct.children.add(0, Node("Default", mapOf("Extension" to img.ext, "ContentType" to if (img.ext == "png") "image/png" else "image/jpeg")))
            entries["[Content_Types].xml"] = head(ct).toByteArray() }
        return addRel(s, "../media/image$n.${img.ext}", "$prefix$n")
    }
    private fun addRel(s: Src, target: String, id: String): String {
        val relKey = relKeyOf(s.key)
        val rels = entries[relKey]?.let { parseXml(it) } ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
        var rid = id; var k = 1
        while (rels.children.any { it.attr("Id") == rid }) rid = id + "_" + k++
        rels.children.add(Node("Relationship", mapOf("Id" to rid, "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image", "Target" to target)))
        entries[relKey] = head(rels).toByteArray(); relsDirty = true; readerCache = null
        return rid
    }

    override fun setBackgroundPicture(slide: Int, img: ImageBlock): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        putBg(s, parseXml(slideBgXml(SlideLook.picture(addImageRel(s, img, "rIdVofBg"))).toByteArray())); return true
    }

    override fun applyBackgroundToAll(from: Int) {
        val src = slides.getOrNull(from) ?: return
        val bg = src.root.child("p:cSld")?.child("p:bg")
        val rid = bg?.all("a:blip")?.firstOrNull()?.attr("r:embed")
        val target = rid?.let { relsOf(src.key)[it] }
        slides.forEachIndexed { i, s -> if (i != from) putBg(s, bg?.deep()?.also { copy ->
            // a picture background needs its own relationship on every slide
            if (target != null) copy.all("a:blip").forEach { b -> b.attrs = b.attrs + ("r:embed" to addRel(s, target, "rIdVofBg")) }
        }) }
    }

    override fun applyTheme(theme: SlideTheme) {
        for (k in themeKeys()) entries[k] = slideApplyThemeXml(String(entries[k]!!), theme).toByteArray()
        readerCache = null; relsDirty = true; version++
    }

    override fun setSlideSize(wPt: Float, hPt: Float, fit: Int) {
        val ow = this.wPt; val oh = this.hPt
        if (wPt <= 0f || hPt <= 0f || (kotlin.math.abs(ow - wPt) < 0.01f && kotlin.math.abs(oh - hPt) < 0.01f)) return
        val nw = wPt * 12700f; val nh = hPt * 12700f
        val font = slideFontScale(ow, oh, wPt, hPt, fit.toUByte())
        fun rescale(root: Node) {
            for (n in root.all("p:spTree").firstOrNull()?.children.orEmpty()) {
                val xf = xfrmOf(n) ?: continue; val off = xf.child("a:off") ?: continue; val ext = xf.child("a:ext") ?: continue
                fun v(e: Node, a: String) = e.attr(a)?.toFloatOrNull() ?: 0f
                val r = slideRescale(SlideRect(v(off, "x") / wE, v(off, "y") / hE, v(ext, "cx") / wE, v(ext, "cy") / hE), ow, oh, wPt, hPt, fit.toUByte())
                xf.replace(off, off.with(mapOf("x" to (r.x * nw).toLong().toString(), "y" to (r.y * nh).toLong().toString())))
                xf.replace(ext, ext.with(mapOf("cx" to (r.w * nw).toLong().toString(), "cy" to (r.h * nh).toLong().toString())))
            }
            if (kotlin.math.abs(font - 1f) > 0.01f) for (tag in listOf("a:rPr", "a:defRPr", "a:endParaRPr")) root.all(tag).forEach { r ->
                r.attr("sz")?.toFloatOrNull()?.let { r.attrs = r.attrs + ("sz" to (it * font).toInt().coerceIn(100, 400000).toString()) } }
        }
        for (s in slides) { rescale(s.root); dirty += s.key }
        for (k in entries.keys.filter { Regex("ppt/slide(Layout|Master)s/[^/]+\\.xml").matches(it) }) {
            val r = runCatching { parseXml(entries[k]!!) }.getOrNull() ?: continue
            rescale(r); entries[k] = head(r).toByteArray()
        }
        pres.all("p:sldSz").firstOrNull()?.let { old -> pres.children.indexOf(old).takeIf { it >= 0 }?.let { pres.children[it] = parseXml(slideSldSzXml(wPt, hPt).toByteArray()) } }
        wE = nw; hE = nh; readerCache = null; relsDirty = true; version++
    }

    // ---------------------------------------------------------------- media, connectors, picture details
    override val supportsMedia get() = true
    override val supportsConnectors get() = true
    override val supportsChartEdit get() = true
    override val supportsLayoutChange get() = true

    private fun posterOf(s: Src, n: Node): Picture? {
        val rid = n.all("a:blip").firstOrNull()?.attr("r:embed") ?: return null
        val target = slideRels(s)[rid]?.first ?: return null
        return entries[partOf(s.key, target)]?.let { Picture.of(it) }
    }
    override fun mediaOf(slide: Int, id: Int): SMedia? {
        val s = slides.getOrNull(slide) ?: return null; val n = nodeOf(s, id) ?: return null
        return reader.mediaOf(s.key, n, posterOf(s, n))
    }

    /** The click-to-play timing node PowerPoint writes for a media shape, added beside any animations the slide has. */
    private fun addMediaTiming(s: Src, id: Int, kind: Int) {
        var next = (s.root.all("p:cTn").mapNotNull { it.attr("id")?.toIntOrNull() }.maxOrNull() ?: 2) + 1
        fun nid() = next++
        val mediaTag = if (kind == MediaKinds.AUDIO) "p:audio" else "p:video"
        val par = parseXml(("<p:par><p:cTn id=\"${nid()}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\">" +
            "<p:tgtEl><p:spTgt spid=\"$id\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>" +
            "<p:par><p:cTn id=\"${nid()}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>" +
            "<p:par><p:cTn id=\"${nid()}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\">" +
            "<p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>" +
            "<p:cTn id=\"${nid()}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>" +
            "<$mediaTag><p:cMediaNode vol=\"80000\"><p:cTn id=\"${nid()}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn>" +
            "<p:tgtEl><p:spTgt spid=\"$id\"/></p:tgtEl></p:cMediaNode></$mediaTag>" +
            "</p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par>" +
            "</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>").toByteArray())
        val timing = s.root.child("p:timing")
        if (timing == null) {
            val t = parseXml(("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>" +
                "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>" +
                "<p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>" +
                "<p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>" +
                "</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>").toByteArray())
            val after = s.root.children.indexOfLast { it.name == "p:cSld" || it.name == "p:clrMapOvr" || it.name == "p:transition" }
            s.root.children.add(after + 1, t)
            t.all("p:cTn").first { it.attr("nodeType") == "tmRoot" }.child("p:childTnLst")?.children?.add(par)
        } else {
            val rootTn = timing.all("p:cTn").firstOrNull { it.attr("nodeType") == "tmRoot" }
            val lst = rootTn?.child("p:childTnLst") ?: timing.child("p:tnLst")?.child("p:par")?.child("p:cTn")?.child("p:childTnLst")
            lst?.children?.add(par)
        }
    }
    /** The media timing nodes of shapes still on the slide, so replacing the animations does not stop media playing. */
    private fun mediaTimingPars(s: Src): List<Node> {
        val timing = s.root.child("p:timing") ?: return emptyList()
        val rootTn = timing.all("p:cTn").firstOrNull { it.attr("nodeType") == "tmRoot" } ?: return emptyList()
        val lst = rootTn.child("p:childTnLst") ?: return emptyList()
        return lst.children.filter { par -> par.name == "p:par" && (par.all("p:video").any() || par.all("p:audio").any()) &&
            par.all("p:spTgt").any { t -> t.attr("spid")?.toIntOrNull()?.let { nodeOf(s, it) } != null } }
    }

    override fun addMedia(slide: Int, bytes: ByteArray, mime: String, kind: Int, poster: ImageBlock?, name: String): Int? {
        val s = slides.getOrNull(slide) ?: return null
        if (bytes.isEmpty()) return null
        val k = kind.coerceIn(0, 1)
        val type = mime.trim().ifEmpty { if (k == MediaKinds.AUDIO) "audio/mpeg" else "video/mp4" }
        val ext = SlideMedia.extOf(type, name)
        val n = (entries.keys.mapNotNull { Regex("ppt/media/media(\\d+)\\..+").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
        val part = "ppt/media/media$n.$ext"
        entries[part] = bytes
        entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
            if (ct.children.none { it.name == "Default" && it.attr("Extension") == ext })
                ct.children.add(0, Node("Default", mapOf("Extension" to ext, "ContentType" to type)))
            entries["[Content_Types].xml"] = head(ct).toByteArray() }
        val posterImg = poster ?: ImageBlock(SlideMedia.placeholderPoster, "png", 1, 1)
        val posterRid = addImageRel(s, posterImg, "rIdVofPoster")
        val fileRid = addSlideRel(s, if (k == MediaKinds.AUDIO) "audio" else "video", "../media/media$n.$ext", "rIdVofMedia$n")
        // PowerPoint also names the part through a p14:media extension with a Microsoft media relationship.
        val relKey = relKeyOf(s.key)
        val rels = entries[relKey]?.let { parseXml(it) } ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
        var mediaRid = "rIdVofMediaExt$n"; var kk = 1
        while (rels.children.any { it.attr("Id") == mediaRid }) mediaRid = "rIdVofMediaExt${n}_" + kk++
        rels.children.add(Node("Relationship", mapOf("Id" to mediaRid,
            "Type" to "http://schemas.microsoft.com/office/2007/relationships/media", "Target" to "../media/media$n.$ext")))
        entries[relKey] = head(rels).toByteArray(); relsDirty = true; readerCache = null
        if (s.root.attr("xmlns:p14") == null) s.root.attrs = s.root.attrs +
            ("xmlns:p14" to "http://schemas.microsoft.com/office/powerpoint/2010/main") +
            ("xmlns:mc" to "http://schemas.openxmlformats.org/markup-compatibility/2006") + ("mc:Ignorable" to "p14")
        val id = nextId(s)
        val aspect = if (poster != null && poster.hPx > 0) poster.wPx.toFloat() / poster.hPx else if (k == MediaKinds.VIDEO) 16f / 9f else 1f
        var cx = wE * if (k == MediaKinds.VIDEO) 0.5f else 0.14f; var cy = cx / aspect
        if (cy > hE * 0.62f) { cy = hE * 0.62f; cx = cy * aspect }
        val fileTag = if (k == MediaKinds.AUDIO) "a:audioFile" else "a:videoFile"
        val label = if (k == MediaKinds.AUDIO) "audio" else "video"
        val xml = "<p:pic><p:nvPicPr><p:cNvPr id=\"$id\" name=\"Voffice $label $id\"${if (name.isNotBlank()) " descr=\"${esc(name)}\"" else ""}/>" +
            "<p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>" +
            "<p:nvPr><$fileTag r:link=\"$fileRid\"/><p:extLst><p:ext uri=\"{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}\">" +
            "<p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"$mediaRid\"/></p:ext></p:extLst></p:nvPr></p:nvPicPr>" +
            "<p:blipFill><a:blip r:embed=\"$posterRid\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>" +
            "<p:spPr>${xfrmXml(((wE - cx) / 2).toLong(), ((hE - cy) / 2).toLong(), cx.toLong(), cy.toLong())}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
        if (!addNode(slide, xml)) return null
        addMediaTiming(s, id, k); touch(s)
        return id
    }

    override fun altTextOf(slide: Int, id: Int): String? {
        val s = slides.getOrNull(slide) ?: return null
        return nodeOf(s, id)?.let { reader.altOf(it) }
    }
    override fun setAltText(slide: Int, id: Int, text: String?) {
        val s = slides.getOrNull(slide) ?: return; val n = nodeOf(s, id) ?: return
        val cNvPr = n.all("p:cNvPr").firstOrNull() ?: return
        val t = text?.trim()?.takeIf { it.isNotEmpty() }
        cNvPr.attrs = if (t == null) cNvPr.attrs - "descr" else cNvPr.attrs + ("descr" to t)
        touch(s)
    }
    override fun cropOf(slide: Int, id: Int): SCrop? {
        val s = slides.getOrNull(slide) ?: return null
        return nodeOf(s, id)?.takeIf { it.name == "p:pic" }?.let { reader.cropOf(it) }
    }
    override fun setCrop(slide: Int, id: Int, crop: SCrop?): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val n = nodeOf(s, id)?.takeIf { it.name == "p:pic" } ?: return false
        val fill = n.child("p:blipFill") ?: return false
        fill.children.removeAll { it.name == "a:srcRect" }
        if (crop != null && !crop.isEmpty) {
            fun v(f: Float) = (f.coerceIn(0f, 0.9f) * 100000).toInt().toString()
            val at = fill.children.indexOfFirst { it.name == "a:stretch" || it.name == "a:tile" }.takeIf { it >= 0 } ?: fill.children.size
            fill.children.add(at, Node("a:srcRect", mapOf("l" to v(crop.left), "t" to v(crop.top), "r" to v(crop.right), "b" to v(crop.bottom))))
        }
        touch(s); return true
    }
    override fun replacePicture(slide: Int, id: Int, img: ImageBlock): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val n = nodeOf(s, id)?.takeIf { it.name == "p:pic" } ?: return false
        val blip = n.child("p:blipFill")?.child("a:blip") ?: return false
        val rid = addImageRel(s, img, "rIdVofRepl")
        blip.attrs = blip.attrs - "r:link" + ("r:embed" to rid)
        touch(s); return true
    }

    /** An object's box as slide fractions (x, y, w, h), as [objects] reports it. */
    private fun boxFractions(slide: Int, id: Int): FloatArray? =
        objects(slide).firstOrNull { it.id == id }?.let { floatArrayOf(it.x, it.y, it.w, it.h) }

    /** Sets a shape's frame from slide fractions, with the flips a connector running left or up needs. */
    private fun setBoxFractions(slide: Int, n: Node, x: Float, y: Float, w: Float, h: Float, flipH: Boolean? = null, flipV: Boolean? = null) {
        val xf = ensureXfrm(slide, n) ?: return
        val off = xf.child("a:off"); val ext = xf.child("a:ext")
        if (off == null) xf.children.add(0, Node("a:off", mapOf("x" to (x * wE).toLong().toString(), "y" to (y * hE).toLong().toString())))
        else xf.replace(off, off.with(mapOf("x" to (x * wE).toLong().toString(), "y" to (y * hE).toLong().toString())))
        if (ext == null) xf.children.add(Node("a:ext", mapOf("cx" to (w * wE).toLong().coerceAtLeast(1).toString(), "cy" to (h * hE).toLong().coerceAtLeast(1).toString())))
        else xf.replace(ext, ext.with(mapOf("cx" to (w * wE).toLong().coerceAtLeast(1).toString(), "cy" to (h * hE).toLong().coerceAtLeast(1).toString())))
        var a = xf.attrs
        if (flipH != null) a = if (flipH) a + ("flipH" to "1") else a - "flipH"
        if (flipV != null) a = if (flipV) a + ("flipV" to "1") else a - "flipV"
        xf.attrs = a
    }

    /** Re-routes connector [n] between the shapes its ends are attached to (the Rust core's elbow route). */
    private fun rerouteConnector(slide: Int, n: Node): Boolean {
        val conn = reader.connectorOf(n) ?: return false
        if (conn.startId == null && conn.endId == null) return false
        val cur = idOf(n)?.let { boxFractions(slide, it) } ?: floatArrayOf(0.35f, 0.4f, 0.3f, 0.2f)
        val from = conn.startId?.let { boxFractions(slide, it) } ?: floatArrayOf(cur[0], cur[1] + cur[3] / 2, 0f, 0f)
        val to = conn.endId?.let { boxFractions(slide, it) } ?: floatArrayOf(cur[0] + cur[2], cur[1] + cur[3] / 2, 0f, 0f)
        val pts = SlideConnectors.route(from, conn.startSide, to, conn.endSide)
        val x0 = pts.minOf { it.first }; val x1 = pts.maxOf { it.first }
        val y0 = pts.minOf { it.second }; val y1 = pts.maxOf { it.second }
        setBoxFractions(slide, n, x0, y0, (x1 - x0).coerceAtLeast(0.001f), (y1 - y0).coerceAtLeast(0.001f),
            flipH = pts.last().first < pts.first().first, flipV = pts.last().second < pts.first().second)
        // The elbow sits where the route turns: bentConnector3's adj1 is that x as a fraction of the width.
        val geom = n.child("p:spPr")?.child("a:prstGeom")
        if (geom != null && geom.attr("prst")?.startsWith("bentConnector") == true && pts.size >= 3 && x1 > x0) {
            val adj = (((pts[1].first - x0) / (x1 - x0)).coerceIn(0f, 1f) * 100000).toInt()
            val av = geom.child("a:avLst") ?: Node("a:avLst", emptyMap()).also { geom.children.add(it) }
            av.children.removeAll { it.name == "a:gd" && it.attr("name") == "adj1" }
            av.children.add(0, Node("a:gd", mapOf("name" to "adj1", "fmla" to "val $adj")))
        }
        return true
    }
    /** Every connector attached to object [id] follows it. */
    private fun rerouteAttached(slide: Int, id: Int) {
        val s = slides.getOrNull(slide) ?: return; val tree = treeOf(s) ?: return
        for (n in tree.children.filter { it.name == "p:cxnSp" }) {
            val c = reader.connectorOf(n) ?: continue
            if (c.startId == id || c.endId == id) rerouteConnector(slide, n)
        }
    }

    override fun connectShapes(slide: Int, startId: Int, endId: Int, startSide: Int, endSide: Int, color: Int, kind: String): Int? {
        val s = slides.getOrNull(slide) ?: return null
        if (startId == endId || nodeOf(s, startId) == null || nodeOf(s, endId) == null) return null
        val id = nextId(s)
        val ln = documents.core.slideLineXml(documents.core.SlideLine(color, 2f, 0u, 0u, 0u))
        val xml = "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"$id\" name=\"Voffice connector $id\"/><p:cNvCxnSpPr>" +
            "<a:stCxn id=\"$startId\" idx=\"${SlideConnectors.siteOf(startSide)}\"/><a:endCxn id=\"$endId\" idx=\"${SlideConnectors.siteOf(endSide)}\"/>" +
            "</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr>${xfrmXml((wE * 0.35f).toLong(), (hE * 0.4f).toLong(), (wE * 0.3f).toLong(), (hE * 0.2f).toLong())}" +
            "<a:prstGeom prst=\"${esc(kind)}\"><a:avLst/></a:prstGeom>$ln</p:spPr></p:cxnSp>"
        if (!addNode(slide, xml)) return null
        nodeOf(s, id)?.let { rerouteConnector(slide, it) }
        touch(s); return id
    }
    override fun connectorOf(slide: Int, id: Int): SConnector? {
        val s = slides.getOrNull(slide) ?: return null
        return nodeOf(s, id)?.let { reader.connectorOf(it) }
    }
    override fun setConnectorEnds(slide: Int, id: Int, startId: Int?, startSide: Int, endId: Int?, endSide: Int): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        val n = nodeOf(s, id)?.takeIf { it.name == "p:cxnSp" } ?: return false
        if (startId != null && nodeOf(s, startId) == null) return false
        if (endId != null && nodeOf(s, endId) == null) return false
        val pr = n.child("p:nvCxnSpPr")?.child("p:cNvCxnSpPr") ?: return false
        pr.children.removeAll { it.name == "a:stCxn" || it.name == "a:endCxn" }
        val at = pr.children.indexOfFirst { it.name == "a:extLst" }.takeIf { it >= 0 } ?: pr.children.size
        val ends = listOfNotNull(
            startId?.let { Node("a:stCxn", mapOf("id" to it.toString(), "idx" to SlideConnectors.siteOf(startSide).toString())) },
            endId?.let { Node("a:endCxn", mapOf("id" to it.toString(), "idx" to SlideConnectors.siteOf(endSide).toString())) })
        pr.children.addAll(at, ends)
        rerouteConnector(slide, n)
        touch(s); return true
    }

    // ---------------------------------------------------------------- chart data editing
    /** The embedded workbook behind a chart's "Edit Data" (Sheet1: categories in column A, one series per column). */
    private fun embeddedWorkbook(categories: List<String>, series: List<Pair<String, List<Double>>>): ByteArray? = runCatching {
        val sheet = Sheet("Sheet1")
        fun cell(r: Int, c: Int, v: String) { sheet.cells[cellKey(r, c)] = if (v.startsWith("=")) "'$v" else v }
        series.forEachIndexed { i, (name, values) -> cell(0, i + 1, name)
            categories.indices.forEach { j -> cell(j + 1, i + 1, num(values.getOrNull(j) ?: 0.0)) } }
        categories.forEachIndexed { j, c -> cell(j + 1, 0, c) }
        RustCore.writeXlsx(Workbook(mutableListOf(sheet)))
    }.getOrNull()?.takeIf { it.size > 4 && it[0] == 'P'.code.toByte() && it[1] == 'K'.code.toByte() }

    private fun chartPartOf(s: Src, n: Node): String? {
        val rid = n.all("c:chart").firstOrNull()?.attr("r:id") ?: return null
        val target = slideRels(s)[rid]?.first ?: return null
        return partOf(s.key, target)
    }
    override fun chartOf(slide: Int, id: Int): SChart? {
        val s = slides.getOrNull(slide) ?: return null; val n = nodeOf(s, id) ?: return null
        val part = chartPartOf(s, n) ?: return null
        return entries[part]?.let { runCatching { reader.chart(parseXml(it)) }.getOrNull() }
    }
    override fun updateChart(slide: Int, id: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val n = nodeOf(s, id) ?: return false
        val part = chartPartOf(s, n) ?: return false
        val root = entries[part]?.let { runCatching { parseXml(it) }.getOrNull() } ?: return false
        val cats = categories.map { it.trim() }.take(200)
        val sers = series.take(20).map { (name, values) -> name.trim().ifBlank { "Series" } to values }
        if (cats.isEmpty() || sers.isEmpty() || sers.all { it.second.isEmpty() }) return false
        val chartEl = root.child("c:chart") ?: return false
        val plot = chartEl.child("c:plotArea") ?: return false
        val chartTypes = plot.children.filter { it.name in setOf("c:barChart", "c:bar3DChart", "c:lineChart", "c:line3DChart", "c:areaChart", "c:pieChart", "c:pie3DChart", "c:doughnutChart", "c:scatterChart", "c:radarChart") }
        if (chartTypes.isEmpty()) return false
        fun strCache(values: List<String>) = "<c:strCache><c:ptCount val=\"${values.size}\"/>" +
            values.mapIndexed { i, v -> "<c:pt idx=\"$i\"><c:v>${esc(v)}</c:v></c:pt>" }.joinToString("") + "</c:strCache>"
        val last = cats.size + 1
        fun setSer(ser: Node, i: Int, name: String, values: List<Double>) {
            val col = colName(i + 2)
            ser.child("c:idx")?.attrs = mapOf("val" to i.toString())
            ser.child("c:order")?.attrs = mapOf("val" to i.toString())
            val tx = parseXml(("<c:tx><c:strRef><c:f>Sheet1!$${col}$1</c:f>" + strCache(listOf(name)) + "</c:strRef></c:tx>").toByteArray())
            val cat = parseXml(("<c:cat><c:strRef><c:f>Sheet1!\$A\$2:\$A\$$last</c:f>" + strCache(cats) + "</c:strRef></c:cat>").toByteArray())
            val vals = List(cats.size) { values.getOrNull(it) ?: 0.0 }
            val valNode = parseXml(("<c:val><c:numRef><c:f>Sheet1!$${col}$2:$${col}$$last</c:f><c:numCache><c:formatCode>General</c:formatCode>" +
                "<c:ptCount val=\"${vals.size}\"/>" + vals.mapIndexed { j, v -> "<c:pt idx=\"$j\"><c:v>${num(v)}</c:v></c:pt>" }.joinToString("") +
                "</c:numCache></c:numRef></c:val>").toByteArray())
            fun put(tag: String, node: Node, before: Set<String>) {
                val old = ser.child(tag)
                if (old != null) ser.replace(old, node)
                else ser.children.add(ser.children.indexOfFirst { it.name in before }.takeIf { it >= 0 } ?: ser.children.size, node)
            }
            put("c:tx", tx, setOf("c:spPr", "c:marker", "c:dPt", "c:dLbls", "c:cat", "c:val", "c:smooth", "c:extLst"))
            put("c:cat", cat, setOf("c:val", "c:smooth", "c:extLst"))
            put("c:val", valNode, setOf("c:smooth", "c:extLst"))
        }
        val existing = chartTypes.flatMap { t -> t.kids("c:ser").map { t to it } }
        val template = existing.firstOrNull()?.second
        sers.forEachIndexed { i, (name, values) ->
            val ser = existing.getOrNull(i)?.second ?: (template?.deep() ?: parseXml("<c:ser><c:idx val=\"$i\"/><c:order val=\"$i\"/></c:ser>".toByteArray())).also { extra ->
                val host = chartTypes.first()
                val at = host.children.indexOfFirst { it.name in setOf("c:dLbls", "c:gapWidth", "c:overlap", "c:axId", "c:extLst") }.takeIf { it >= 0 } ?: host.children.size
                host.children.add(at, extra)
            }
            setSer(ser, i, name, values)
        }
        existing.drop(sers.size).forEach { (host, ser) -> host.children.remove(ser) }
        // Title: set, make or remove, with autoTitleDeleted saying which.
        val t = title.trim()
        chartEl.children.removeAll { it.name == "c:title" }
        if (t.isNotEmpty()) {
            val titleNode = parseXml(("<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>" +
                "<a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>${esc(t)}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx>" +
                "<c:overlay val=\"0\"/></c:title>").toByteArray())
            chartEl.children.add(0, titleNode)
        }
        val auto = chartEl.child("c:autoTitleDeleted")
        if (auto != null) auto.attrs = mapOf("val" to if (t.isEmpty()) "1" else "0")
        else chartEl.children.add(if (t.isEmpty()) 0 else 1, Node("c:autoTitleDeleted", mapOf("val" to if (t.isEmpty()) "1" else "0")))
        // The embedded workbook is rewritten with the same table (or added when the chart had none).
        val book = embeddedWorkbook(cats, sers)
        if (book != null) {
            val chartRelKey = relKeyOf(part)
            val chartRels = entries[chartRelKey]?.let { runCatching { parseXml(it) }.getOrNull() }
                ?: Node("Relationships", mapOf("xmlns" to "http://schemas.openxmlformats.org/package/2006/relationships"))
            val ext = root.child("c:externalData")
            val oldTarget = ext?.attr("r:id")?.let { rid -> chartRels.kids("Relationship").firstOrNull { it.attr("Id") == rid }?.attr("Target") }
            if (oldTarget != null) {
                entries[partOf(part, oldTarget)] = book
            } else {
                val e = (entries.keys.mapNotNull { Regex("ppt/embeddings/Microsoft_Excel_Sheet(\\d+)\\.xlsx").matchEntire(it)?.groupValues?.get(1)?.toInt() }.maxOrNull() ?: 0) + 1
                entries["ppt/embeddings/Microsoft_Excel_Sheet$e.xlsx"] = book
                entries["[Content_Types].xml"]?.let { b -> val ct = parseXml(b)
                    if (ct.children.none { it.name == "Default" && it.attr("Extension") == "xlsx" })
                        ct.children.add(0, Node("Default", mapOf("Extension" to "xlsx", "ContentType" to "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")))
                    entries["[Content_Types].xml"] = head(ct).toByteArray() }
                var rid = "rId1"; var kk = 1
                while (chartRels.children.any { it.attr("Id") == rid }) rid = "rId" + kk++
                chartRels.children.add(Node("Relationship", mapOf("Id" to rid,
                    "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package",
                    "Target" to "../embeddings/Microsoft_Excel_Sheet$e.xlsx")))
                entries[chartRelKey] = head(chartRels).toByteArray()
                if (ext != null) ext.attrs = ext.attrs + ("r:id" to rid)
                else {
                    val node = Node("c:externalData", mapOf("r:id" to rid)).also { it.children.add(Node("c:autoUpdate", mapOf("val" to "0"))) }
                    val at = root.children.indexOfFirst { it.name in setOf("c:printSettings", "c:userShapes", "c:extLst") }.takeIf { it >= 0 } ?: root.children.size
                    root.children.add(at, node)
                }
            }
        }
        entries[part] = head(root).toByteArray()
        readerCache = null; relsDirty = true; touch(s)
        return true
    }

    // ---------------------------------------------------------------- change layout
    override fun changeLayout(slide: Int, layout: Int): Boolean {
        val s = slides.getOrNull(slide) ?: return false
        if (layout !in SlideLayouts.ALL) return false
        if (layout == SlideLayouts.BLANK) { touch(s); return true }
        val tree = treeOf(s) ?: return false
        fun phType(n: Node) = n.child("p:nvSpPr")?.child("p:nvPr")?.child("p:ph")?.attr("type")
        fun isText(n: Node) = n.name == "p:sp" && n.child("p:txBody") != null &&
            (n.child("p:nvSpPr")?.child("p:nvPr")?.child("p:ph") != null || n.all("p:cNvSpPr").firstOrNull()?.attr("txBox") == "1" ||
                n.all("p:cNvPr").firstOrNull()?.attr("name")?.startsWith("Voffice text") == true)
        val texts = tree.children.filter(::isText)
        val title = texts.firstOrNull { phType(it) == "title" || phType(it) == "ctrTitle" } ?: texts.firstOrNull()
        val subtitle = texts.firstOrNull { it !== title && (phType(it) == "subTitle" || phType(it) == "subtitle") }
        val body = texts.filter { it !== title && it !== subtitle }.toMutableList()
        val boxes = SlideLayouts.boxes(layout)
        val placed = ArrayList<Pair<Node, SlideLayouts.Box>>()
        // Title, subtitle and the body columns first; headings and the picture take what is left.
        for (which in listOf(0, 1, 2, 3, 4, 5, 6)) {
            val box = boxes.firstOrNull { it.which == which } ?: continue
            val node: Node? = when (which) {
                0 -> title; 1 -> subtitle ?: body.firstOrNull()?.also { body.remove(it) }
                6 -> tree.children.firstOrNull { it.name == "p:pic" && mediaOf(slide, idOf(it) ?: -1) == null }
                else -> body.firstOrNull()?.also { body.remove(it) }
            }
            if (node != null) placed += node to box
            else {
                val id = nextId(s)
                val xml = textBoxXml(id, box.x, box.y, box.w, box.h,
                    listOf(if (which == 6) "Picture" else ""), box.size, box.bold, box.center, box.bullet)
                if (addNode(slide, xml)) nodeOf(s, id)?.let { placed += it to box }
            }
        }
        for ((node, box) in placed) setBoxFractions(slide, node, box.x, box.y, box.w, box.h)
        // The moved text takes the layout's sizes (its words are untouched).
        val byId = placed.mapNotNull { (node, box) -> idOf(node)?.let { it to box } }.toMap()
        deck().slides.getOrNull(slide)?.shapes?.forEach { sh ->
            val box = sh.key?.let { byId[it] } ?: return@forEach
            if (box.which != 6) sh.lines.forEach { formatLine(it, LineFmt(bold = box.bold, sizePt = box.size)) }
        }
        touch(s); return true
    }

    // ---------------------------------------------------------------- table merge / split / style
    private fun cellSpan(tc: Node): Pair<Int, Int> =
        (tc.attr("gridSpan")?.toIntOrNull() ?: 1) to (tc.attr("rowSpan")?.toIntOrNull() ?: 1)
    override fun mergeTableCells(slide: Int, id: Int, r1: Int, c1: Int, r2: Int, c2: Int): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val t = tblOf(s, id) ?: return false
        val rows = t.kids("a:tr"); val ra = minOf(r1, r2); val rb = maxOf(r1, r2); val ca = minOf(c1, c2); val cb = maxOf(c1, c2)
        if (ra < 0 || ca < 0 || rb >= rows.size || (ra == rb && ca == cb)) return false
        val grid = rows.map { it.kids("a:tc") }
        if (grid.any { cb >= it.size }) return false
        for (r in ra..rb) for (c in ca..cb) {
            val tc = grid[r][c]
            if (tc.attr("hMerge") != null || tc.attr("vMerge") != null) return false
            val (gs, rs) = cellSpan(tc); if ((gs > 1 || rs > 1) && !(r == ra && c == ca)) return false
        }
        val anchor = grid[ra][ca]
        val extra = ArrayList<String>()
        for (r in ra..rb) for (c in ca..cb) {
            if (r == ra && c == ca) continue
            val tc = grid[r][c]
            tc.child("a:txBody")?.kids("a:p")?.joinToString("\n") { p -> p.all("a:t").joinToString("") { it.text } }
                ?.takeIf { it.isNotBlank() }?.let(extra::add)
            setCellText(tc, "")
            tc.attrs = tc.attrs + (if (c > ca) mapOf("hMerge" to "1") else emptyMap()) + (if (r > ra) mapOf("vMerge" to "1") else emptyMap())
        }
        anchor.attrs = anchor.attrs - "hMerge" - "vMerge" +
            (if (cb > ca) mapOf("gridSpan" to (cb - ca + 1).toString()) else emptyMap()) +
            (if (rb > ra) mapOf("rowSpan" to (rb - ra + 1).toString()) else emptyMap())
        if (extra.isNotEmpty()) {
            val own = anchor.child("a:txBody")?.kids("a:p")?.joinToString("\n") { p -> p.all("a:t").joinToString("") { it.text } }.orEmpty()
            setCellText(anchor, (listOf(own) + extra).filter { it.isNotBlank() }.joinToString("\n"))
        }
        touch(s); return true
    }
    override fun splitTableCell(slide: Int, id: Int, row: Int, col: Int): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val t = tblOf(s, id) ?: return false
        val rows = t.kids("a:tr"); val grid = rows.map { it.kids("a:tc") }
        for (r in grid.indices) for (c in grid[r].indices) {
            val (gs, rs) = cellSpan(grid[r][c])
            if ((gs > 1 || rs > 1) && row in r until r + rs && col in c until c + gs) {
                grid[r][c].attrs = grid[r][c].attrs - "gridSpan" - "rowSpan"
                for (rr in r until minOf(r + rs, grid.size)) for (cc in c until minOf(c + gs, grid[rr].size))
                    grid[rr][cc].attrs = grid[rr][cc].attrs - "hMerge" - "vMerge"
                touch(s); return true
            }
        }
        return false
    }
    /** Our table styles: name to (style id, header, band 1, band 2) colours; the definition is written into the package. */
    private val tableStyles = linkedMapOf(
        "blue" to listOf("{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F001}", "4F7CAC", "E3EAF3", "F2F5F9"),
        "orange" to listOf("{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F002}", "ED7D31", "FBE5D6", "FDF2E9"),
        "green" to listOf("{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F003}", "70AD47", "E2EFDA", "F2F7ED"),
        "grey" to listOf("{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F004}", "595959", "D9D9D9", "F2F2F2"))
    override fun tableStyleOf(slide: Int, id: Int): String? {
        val s = slides.getOrNull(slide) ?: return null; val t = tblOf(s, id) ?: return null
        val guid = t.child("a:tblPr")?.child("a:tableStyleId")?.text?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        return tableStyles.entries.firstOrNull { it.value[0].equals(guid, ignoreCase = true) }?.key ?: guid
    }
    override fun setTableStyle(slide: Int, id: Int, style: String): Boolean {
        val s = slides.getOrNull(slide) ?: return false; val t = tblOf(s, id) ?: return false
        val def = tableStyles[style.lowercase()]
        if (def == null && style != "none" && !style.startsWith("{")) return false
        val pr = t.child("a:tblPr") ?: Node("a:tblPr", emptyMap()).also { t.children.add(0, it) }
        pr.children.removeAll { it.name == "a:tableStyleId" }
        if (style == "none") pr.attrs = pr.attrs - "firstRow" - "bandRow"
        else {
            pr.attrs = pr.attrs + ("firstRow" to "1") + ("bandRow" to "1")
            pr.children.add(Node("a:tableStyleId", emptyMap()).also { it.text = def?.get(0) ?: style })
        }
        // The style's fills replace any the cells carry themselves.
        t.all("a:tcPr").forEach { tcPr -> tcPr.children.removeAll { it.name in fills } }
        if (def != null) {
            val (guid, head, band1, band2) = def
            fun part(tag: String, fill: String, bold: Boolean = false) =
                "<a:$tag><a:tcStyle><a:tcBdr>" + listOf("top", "left", "bottom", "right", "insideH", "insideV").joinToString("") {
                    "<a:$it><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></a:$it>" } +
                    "</a:tcBdr><a:fill><a:solidFill><a:srgbClr val=\"$fill\"/></a:solidFill></a:fill></a:tcStyle>" +
                    (if (bold) "<a:tcTxStyle><a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></a:tcTxStyle>" else "") + "</a:$tag>"
            val styleXml = "<a:tblStyle styleId=\"$guid\" styleName=\"Voffice ${style.lowercase()}\">" +
                part("wholeTbl", band2) + part("band1H", band1) + part("band2H", band2) + part("firstRow", head, bold = true) + "</a:tblStyle>"
            val partName = "ppt/tableStyles.xml"
            val lst = entries[partName]?.let { runCatching { parseXml(it) }.getOrNull() }
                ?: Node("a:tblStyleLst", mapOf("xmlns:a" to "http://schemas.openxmlformats.org/drawingml/2006/main", "def" to guid))
            lst.children.removeAll { it.name == "a:tblStyle" && it.attr("styleId").equals(guid, ignoreCase = true) }
            lst.children.add(parseXml(styleXml.toByteArray()))
            entries[partName] = head(lst).toByteArray()
            ctAdd(partName, "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml")
            if (presRels.kids("Relationship").none { (it.attr("Type") ?: "").endsWith("/tableStyles") }) {
                var rid = "rIdVofTableStyles"; var kk = 1
                while (presRels.children.any { it.attr("Id") == rid }) rid = "rIdVofTableStyles" + kk++
                presRels.children.add(Node("Relationship", mapOf("Id" to rid,
                    "Type" to "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles", "Target" to "tableStyles.xml")))
                relsDirty = true
            }
            readerCache = null
        }
        touch(s); return true
    }

    private fun head(n: Node) = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n" + n.toXml().toString()

    override val changed get() = dirty.isNotEmpty() || relsDirty

    override fun write(out: OutputStream) {
        val all = LinkedHashMap(entries)
        for (s in slides) if (s.key in dirty) all[s.key] = head(s.root).toByteArray()
        all["ppt/presentation.xml"] = head(pres).toByteArray()
        all["ppt/_rels/presentation.xml.rels"] = head(presRels).toByteArray()
        ZipOutputStream(out).use { z -> for ((k, v) in all) { z.putNextEntry(ZipEntry(k)); z.write(v); z.closeEntry() } }
    }
}
