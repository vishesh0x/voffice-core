package `in`.visheshraghuvanshi.voffice.office


/**
 * Reads one .pptx slide the way PowerPoint lays it out: a slide only stores what differs from its slide layout, and the layout only
 * what differs from the slide master. Positions, font sizes, alignment, bullets, vertical anchoring, colours (through the theme)
 * and backgrounds are looked up along slide -> layout -> master -> master text styles, and the artwork of the master and layout
 * (bands, logos, shapes) is drawn under the slide's own shapes. Tables are drawn as grids and charts from their cached values.
 */
internal class PptxReader(private val z: Map<String, ByteArray>, private val wE: Float, private val hE: Float, private val imgs: MutableMap<String, Picture?>) {
    private val xmlCache = HashMap<String, Node?>()
    private fun xml(key: String?): Node? = key?.let { k -> xmlCache.getOrPut(k) { z[k]?.let { runCatching { parseXml(it) }.getOrNull() } } }

    private class Rel(val id: String, val type: String, val target: String)
    private val relCache = HashMap<String, List<Rel>>()
    private fun rels(part: String): List<Rel> = relCache.getOrPut(part) {
        val relsKey = part.substringBeforeLast('/', "") + "/_rels/" + part.substringAfterLast('/') + ".rels"
        xml(relsKey)?.kids("Relationship")?.mapNotNull { r ->
            val id = r.attr("Id") ?: return@mapNotNull null; val t = r.attr("Target") ?: return@mapNotNull null
            if (r.attr("TargetMode") == "External") null else Rel(id, r.attr("Type") ?: "", resolve(part, t))
        } ?: emptyList()
    }
    private fun relTarget(part: String, id: String?) = id?.let { i -> rels(part).firstOrNull { it.id == i }?.target }
    private fun relOfType(part: String, type: String) = rels(part).firstOrNull { it.type.endsWith("/$type") }?.target

    /** Resolves a relationship target against the folder of [base] ("../media/a.png" from ppt/slides/slide1.xml -> ppt/media/a.png). */
    private fun resolve(base: String, target: String): String {
        if (target.startsWith("/")) return target.drop(1)
        val parts = base.substringBeforeLast('/', "").split('/').filter { it.isNotEmpty() }.toMutableList()
        for (seg in target.split('/')) when (seg) { ".." -> if (parts.isNotEmpty()) parts.removeAt(parts.lastIndex); ".", "" -> {}; else -> parts += seg }
        return parts.joinToString("/")
    }

    // ---------------------------------------------------------------- colours

    private class Theme(val scheme: Map<String, Int>, val map: Map<String, String>)

    private fun themeFor(masterKey: String?): Theme {
        val master = xml(masterKey)
        val theme = masterKey?.let { xml(relOfType(it, "theme")) }
        val scheme = HashMap<String, Int>()
        theme?.all("a:clrScheme")?.firstOrNull()?.children?.forEach { c ->
            val name = c.name.substringAfter(':')
            val v = c.child("a:srgbClr")?.attr("val") ?: c.child("a:sysClr")?.let { it.attr("lastClr") ?: if (it.attr("val") == "window") "FFFFFF" else "000000" }
            v?.let { hex(it) }?.let { scheme[name] = it }
        }
        if (scheme.isEmpty()) scheme.putAll(mapOf("dk1" to 0xFF000000.toInt(), "lt1" to -1, "dk2" to 0xFF44546A.toInt(), "lt2" to 0xFFE7E6E6.toInt(), "accent1" to 0xFF4472C4.toInt(),
            "accent2" to 0xFFED7D31.toInt(), "accent3" to 0xFFA5A5A5.toInt(), "accent4" to 0xFFFFC000.toInt(), "accent5" to 0xFF5B9BD5.toInt(), "accent6" to 0xFF70AD47.toInt()))
        val map = master?.all("p:clrMap")?.firstOrNull()?.attrs ?: mapOf("bg1" to "lt1", "tx1" to "dk1", "bg2" to "lt2", "tx2" to "dk2")
        return Theme(scheme, map)
    }

    private fun hex(v: String): Int? = runCatching { (0xFF000000 or v.toLong(16)).toInt() }.getOrNull()

    private val presetColors = mapOf("black" to 0xFF000000.toInt(), "white" to -1, "red" to 0xFFFF0000.toInt(), "green" to 0xFF008000.toInt(), "blue" to 0xFF0000FF.toInt(),
        "yellow" to 0xFFFFFF00.toInt(), "gray" to 0xFF808080.toInt(), "grey" to 0xFF808080.toInt(), "orange" to 0xFFFFA500.toInt())

    /** A colour element (srgbClr, schemeClr, sysClr, prstClr) with its lumMod / lumOff / tint / shade modifiers applied. */
    private fun colorEl(e: Node, th: Theme, ph: Int? = null): Int? {
        var c = when (e.name) {
            "a:srgbClr" -> e.attr("val")?.let(::hex)
            "a:sysClr" -> (e.attr("lastClr") ?: if (e.attr("val") == "window") "FFFFFF" else "000000").let(::hex)
            "a:prstClr" -> presetColors[e.attr("val")]
            "a:schemeClr" -> e.attr("val")?.let { v -> if (v == "phClr") ph else th.scheme[th.map[v] ?: v] ?: th.scheme[v] }
            else -> null
        } ?: return null
        for (m in e.children) {
            val v = m.attr("val")?.toFloatOrNull()?.div(100000f) ?: continue
            c = when (m.name) {
                "a:lumMod" -> hsl(c) { h, s, l -> Triple(h, s, l * v) }
                "a:lumOff" -> hsl(c) { h, s, l -> Triple(h, s, (l + v).coerceAtMost(1f)) }
                "a:tint" -> mix(c, -1, 1 - v)
                "a:shade" -> mix(c, 0xFF000000.toInt(), 1 - v)
                else -> c
            }
        }
        return c
    }

    private fun mix(a: Int, b: Int, t: Float): Int {
        fun ch(x: Int, sh: Int) = (x shr sh) and 255
        fun m(sh: Int) = (ch(a, sh) + (ch(b, sh) - ch(a, sh)) * t).toInt().coerceIn(0, 255)
        return (0xFF shl 24) or (m(16) shl 16) or (m(8) shl 8) or m(0)
    }

    private inline fun hsl(c: Int, f: (Float, Float, Float) -> Triple<Float, Float, Float>): Int {
        val hsl = FloatArray(3); Hsl.fromColor(c, hsl)
        val (h, s, l) = f(hsl[0], hsl[1], hsl[2])
        return Hsl.toColor(floatArrayOf(h, s, l.coerceIn(0f, 1f)))
    }

    /** The colour of a fill container (spPr, a:ln, rPr, bgPr...): solid, first gradient stop, or null for none / not set. */
    private fun fillOf(n: Node?, th: Theme): Int? {
        n ?: return null
        n.child("a:solidFill")?.children?.firstOrNull()?.let { return colorEl(it, th) }
        n.child("a:gradFill")?.all("a:gs")?.firstOrNull()?.children?.firstOrNull()?.let { return colorEl(it, th) }
        return null
    }
    private fun hasFillSpec(n: Node?) = n != null && (n.child("a:solidFill") != null || n.child("a:gradFill") != null || n.child("a:noFill") != null || n.child("a:blipFill") != null || n.child("a:pattFill") != null)

    // ---------------------------------------------------------------- placeholders

    private class Ph(val type: String, val idx: String?)
    private fun phOf(sp: Node): Ph? = sp.child("p:nvSpPr")?.child("p:nvPr")?.child("p:ph")?.let { Ph(it.attr("type") ?: "body", it.attr("idx")) }
        ?: sp.child("p:nvPicPr")?.child("p:nvPr")?.child("p:ph")?.let { Ph(it.attr("type") ?: "body", it.attr("idx")) }
    private fun norm(t: String) = when (t) { "ctrTitle" -> "title"; "subTitle", "obj", "body" -> "body"; else -> t }

    private fun findPh(tree: Node?, ph: Ph, byIdx: Boolean): Node? {
        val sps = tree?.all("p:sp")?.toList() ?: return null
        if (byIdx && ph.idx != null) sps.firstOrNull { phOf(it)?.idx == ph.idx }?.let { return it }
        return sps.firstOrNull { phOf(it)?.type == ph.type } ?: sps.firstOrNull { s -> phOf(s)?.let { norm(it.type) == norm(ph.type) } == true }
    }

    // ---------------------------------------------------------------- slide

    private class Xf(val ox: Float, val oy: Float, val sx: Float, val sy: Float) {   // maps child EMU -> slide EMU (groups)
        fun x(v: Float) = ox + v * sx; fun y(v: Float) = oy + v * sy
    }
    private val identity = Xf(0f, 0f, 1f, 1f)

    private class Ctx(val part: String, val th: Theme, val chain: List<Node>, val txStyle: Node?, val isTitle: Boolean, val isPh: Boolean, val styleNode: Node?)

    fun slide(slideKey: String, root: Node): SlideM {
        val layoutKey = relOfType(slideKey, "slideLayout")
        val masterKey = layoutKey?.let { relOfType(it, "slideMaster") }
        val layout = xml(layoutKey); val master = xml(masterKey)
        val th = themeFor(masterKey)
        val shapes = ArrayList<SShape>()

        // Background: slide, else layout, else master.
        var bg: Int? = null
        for ((n, part) in listOf(root to slideKey, layout to layoutKey, master to masterKey)) {
            val b = n?.child("p:cSld")?.child("p:bg") ?: continue
            b.child("p:bgPr")?.let { pr ->
                pr.child("a:blipFill")?.child("a:blip")?.attr("r:embed")?.let { rid -> picture(part!!, rid)?.let { shapes += SShape(0f, 0f, 1f, 1f, image = it) } }
                bg = fillOf(pr, th)
                // A gradient is drawn as a shape over the whole slide (bg keeps its first colour, for text contrast).
                if (pr.child("a:gradFill") != null) SlideLook.fillOf(pr, SlideLook.slotsOf(th.scheme))?.let { f ->
                    shapes += SShape(0f, 0f, 1f, 1f, fill = bg, look = documents.core.SlideShapeStyle(f, null, null, false, false)) }
            }
            b.child("p:bgRef")?.children?.firstOrNull()?.let { bg = colorEl(it, th) }
            if (bg != null || shapes.isNotEmpty()) break
        }

        val masterTx = master?.child("p:txStyles")
        fun txStyleFor(ph: Ph?) = when { ph == null -> masterTx?.child("p:otherStyle"); norm(ph.type) == "title" -> masterTx?.child("p:titleStyle")
            norm(ph.type) == "body" -> masterTx?.child("p:bodyStyle"); else -> masterTx?.child("p:otherStyle") }

        // Artwork of master and layout (not their placeholders, which are only templates for the slide's own).
        val showMaster = root.child("p:cSld") != null && root.attr("showMasterSp") != "0" && layout?.attr("showMasterSp") != "0"
        if (showMaster) master?.child("p:cSld")?.child("p:spTree")?.let { tree(it, masterKey!!, th, identity, shapes, artwork = true) { null } }
        layout?.child("p:cSld")?.child("p:spTree")?.let { tree(it, layoutKey!!, th, identity, shapes, artwork = true) { null } }

        val builds = clickBuilds(root)
        root.child("p:cSld")?.child("p:spTree")?.let { t ->
            tree(t, slideKey, th, identity, shapes, artwork = false, tag = { n, from ->
                val id = n.all("p:cNvPr").firstOrNull()?.attr("id")?.toIntOrNull()
                val b = id?.let { builds[it] }
                val name = n.all("p:cNvPr").firstOrNull()?.attr("name")
                for (k in from until shapes.size) { shapes[k].key = id; shapes[k].build = b?.first ?: 0; shapes[k].effect = b?.second ?: Effects.FADE; shapes[k].name = name }
            }) { sp ->
                val ph = phOf(sp)
                val lay = ph?.let { findPh(layout?.child("p:cSld")?.child("p:spTree"), it, byIdx = true) }
                val mas = ph?.let { findPh(master?.child("p:cSld")?.child("p:spTree"), it, byIdx = false) }
                Ctx(slideKey, th, listOfNotNull(sp, lay, mas), txStyleFor(ph), ph != null && norm(ph.type) == "title", ph != null, sp.child("p:style"))
            }
        }
        return SlideM(shapes, bg)
    }

    /** Alternative text of a shape: p:cNvPr descr (PowerPoint's alt text), else its title. */
    internal fun altOf(n: Node): String? = n.all("p:cNvPr").firstOrNull()?.let { it.attr("descr") ?: it.attr("title") }?.takeIf { it.isNotBlank() }

    /** How a picture is cropped: a:srcRect in 100000ths of the whole picture. */
    internal fun cropOf(n: Node): SCrop? = n.child("p:blipFill")?.child("a:srcRect")?.let { r ->
        fun v(k: String) = (r.attr(k)?.toFloatOrNull() ?: 0f) / 100000f
        SCrop(v("l"), v("t"), v("r"), v("b")).takeIf { !it.isEmpty }
    }

    /**
     * Embedded audio/video of a picture shape: a:videoFile / a:audioFile in its p:nvPr (PowerPoint also names the same
     * part in a p14:media extension), resolved through the slide's relationships. [poster] is the picture drawn for it.
     */
    internal fun mediaOf(part: String, n: Node, poster: Picture?): SMedia? {
        val nvPr = n.all("p:nvPr").firstOrNull() ?: return null
        var kind: Int? = null; var rid: String? = null
        nvPr.child("a:videoFile")?.let { kind = MediaKinds.VIDEO; rid = it.attr("r:link") }
        nvPr.child("a:audioFile")?.let { kind = MediaKinds.AUDIO; rid = it.attr("r:link") }
        if (rid == null) {
            val ext = nvPr.all("p:ext").firstOrNull { e -> e.children.any { it.name.endsWith(":media") } }
            val m = ext?.children?.firstOrNull { it.name.endsWith(":media") }
            rid = m?.attr("r:embed")
        }
        val rel = rid?.let { id -> rels(part).firstOrNull { it.id == id } } ?: return null
        val bytes = z[rel.target] ?: return null
        val ext = rel.target.substringAfterLast('.', "")
        val k = kind ?: if (rel.type.contains("audio")) MediaKinds.AUDIO else SlideMedia.kindOf("", ext)
        return SMedia(k, SlideMedia.mimeOf(ext, k), bytes, poster, rel.target.substringAfterLast('/'))
    }

    /** What a connector shape is attached to (a:stCxn / a:endCxn in p:cNvCxnSpPr), or null for other shapes. */
    internal fun connectorOf(n: Node): SConnector? {
        if (n.name != "p:cxnSp") return null
        val pr = n.child("p:nvCxnSpPr")?.child("p:cNvCxnSpPr") ?: return SConnector()
        fun end(tag: String): Pair<Int?, Int> = pr.child(tag)?.let {
            it.attr("id")?.toIntOrNull() to SlideConnectors.sideOf(it.attr("idx")?.toIntOrNull() ?: 3)
        } ?: (null to Sides.RIGHT)
        val (sid, sSide) = end("a:stCxn"); val (eid, eSide) = end("a:endCxn")
        return SConnector(sid, if (sid == null) Sides.RIGHT else sSide, eid, if (eid == null) Sides.LEFT else eSide)
    }

    private fun picture(part: String, rid: String?): Picture? {
        val target = relTarget(part, rid) ?: return null
        return imgs.getOrPut(target) { z[target]?.let { Picture.of(it) } }   // EMF / WMF / SVG: no size, not drawn
    }

    /** Box of a shape: its own xfrm, else the first one up the placeholder chain. Returns slide fractions (x, y, w, h, rotation). */
    private fun box(chain: List<Node>, xf: Xf, frame: Boolean = false): FloatArray? {
        for ((i, n) in chain.withIndex()) {
            val x = if (frame) n.child("p:xfrm") else (n.child("p:spPr") ?: n.child("p:grpSpPr"))?.child("a:xfrm")
            val off = x?.child("a:off") ?: continue; val ext = x.child("a:ext") ?: continue
            val ox = off.attr("x")?.toFloatOrNull() ?: continue; val oy = off.attr("y")?.toFloatOrNull() ?: continue
            val cx = ext.attr("cx")?.toFloatOrNull() ?: continue; val cy = ext.attr("cy")?.toFloatOrNull() ?: continue
            val t = if (i == 0) xf else identity   // layout / master boxes are already in slide space
            return floatArrayOf(t.x(ox) / wE, t.y(oy) / hE, cx * t.sx / wE, cy * t.sy / hE, (x.attr("rot")?.toFloatOrNull() ?: 0f) / 60000f)
        }
        return null
    }

    /** Shape id -> the click (1, 2...) on which an entrance effect shows it, from the slide's main animation sequence. Effects that
     *  start with or after the previous one belong to the same click. */
    internal fun clickBuilds(root: Node): Map<Int, Pair<Int, Int>> {
        val main = root.child("p:timing")?.all("p:cTn")?.firstOrNull { it.attr("nodeType") == "mainSeq" } ?: return emptyMap()
        val out = HashMap<Int, Pair<Int, Int>>()
        main.child("p:childTnLst")?.kids("p:par")?.forEachIndexed { i, click ->
            for (eff in click.all("p:cTn").filter { it.attr("presetClass") == "entr" })
                for (t in eff.all("p:spTgt")) t.attr("spid")?.toIntOrNull()?.let { out.putIfAbsent(it, (i + 1) to Effects.fromPptx(eff.attr("presetID")?.toIntOrNull())) }
        }
        return out
    }

    private fun tree(t: Node, part: String, th: Theme, xf: Xf, out: MutableList<SShape>, artwork: Boolean, tag: ((Node, Int) -> Unit)? = null, ctxOf: (Node) -> Ctx?) {
        for (n in t.children) { val from = out.size; when (n.name) {
            "p:sp", "p:cxnSp" -> {
                if (artwork && phOf(n) != null) continue
                val ctx = ctxOf(n) ?: Ctx(part, th, listOf(n), null, false, false, n.child("p:style"))
                shape(n, ctx, xf, out)
            }
            "p:pic" -> {
                if (artwork && phOf(n) != null) continue
                val b = box(listOf(n), xf) ?: continue
                val poster = picture(part, n.all("a:blip").firstOrNull()?.attr("r:embed"))
                val media = mediaOf(part, n, poster)
                if (poster != null || media != null) out += SShape(b[0], b[1], b[2], b[3], image = poster, rotation = b[4]).also { sh ->
                    n.child("p:spPr")?.child("a:xfrm")?.let { x -> sh.flipH = x.attr("flipH") == "1"; sh.flipV = x.attr("flipV") == "1" }
                    sh.media = media; sh.altText = altOf(n); sh.crop = cropOf(n)
                }
            }
            "p:grpSp" -> {
                val g = n.child("p:grpSpPr")?.child("a:xfrm")
                val off = g?.child("a:off"); val ext = g?.child("a:ext"); val cOff = g?.child("a:chOff"); val cExt = g?.child("a:chExt")
                fun f(e: Node?, a: String) = e?.attr(a)?.toFloatOrNull()
                val sx = (f(ext, "cx") ?: 1f) / (f(cExt, "cx")?.takeIf { it != 0f } ?: f(ext, "cx") ?: 1f)
                val sy = (f(ext, "cy") ?: 1f) / (f(cExt, "cy")?.takeIf { it != 0f } ?: f(ext, "cy") ?: 1f)
                val inner = Xf(xf.x((f(off, "x") ?: 0f) - (f(cOff, "x") ?: 0f) * sx), xf.y((f(off, "y") ?: 0f) - (f(cOff, "y") ?: 0f) * sy), xf.sx * sx, xf.sy * sy)
                tree(n, part, th, inner, out, artwork, null, ctxOf)
            }
            "p:graphicFrame" -> frame(n, part, th, xf, out)
            "mc:AlternateContent" -> n.child("mc:Fallback")?.let { tree(it, part, th, xf, out, artwork, null, ctxOf) }
        }; tag?.invoke(n, from) }
    }

    private fun shape(sp: Node, c: Ctx, xf: Xf, out: MutableList<SShape>) {
        val b = box(c.chain, xf) ?: if (c.isPh) (if (c.isTitle) floatArrayOf(0.06f, 0.06f, 0.88f, 0.18f, 0f) else floatArrayOf(0.06f, 0.27f, 0.88f, 0.64f, 0f)) else return
        val spPr = sp.child("p:spPr")
        val style = c.styleNode
        val fill = when {
            hasFillSpec(spPr) -> fillOf(spPr, c.th)
            style != null -> style.child("a:fillRef")?.takeIf { it.attr("idx") != "0" }?.children?.firstOrNull()?.let { colorEl(it, c.th) }
            else -> null
        }
        val ln = spPr?.child("a:ln")
        val line = when {
            ln?.child("a:noFill") != null -> null
            ln != null && hasFillSpec(ln) -> fillOf(ln, c.th)
            style != null -> style.child("a:lnRef")?.takeIf { it.attr("idx") != "0" }?.children?.firstOrNull()?.let { colorEl(it, c.th) }
            else -> null
        }
        val fontRefColor = style?.child("a:fontRef")?.children?.firstOrNull()?.let { colorEl(it, c.th) }
        val prst = spPr?.child("a:prstGeom")?.attr("prst") ?: "rect"
        // Every preset is drawn from its outline; a flip mirrors it (a flipped line rises instead of falling).
        val geom = prst
        val xfo = spPr?.child("a:xfrm")

        val bodies = c.chain.mapNotNull { it.child("p:txBody") }
        val anchor = bodies.firstNotNullOfOrNull { it.child("a:bodyPr")?.attr("anchor") }
            ?: c.txStyle?.child("a:lvl1pPr")?.let { null }
            ?: if (c.isTitle) "ctr" else if (!c.isPh && geom != "rect") "ctr" else "t"
        val fontScale = bodies.firstNotNullOfOrNull { it.child("a:bodyPr")?.child("a:normAutofit")?.attr("fontScale")?.toFloatOrNull() }?.div(100000f) ?: 1f
        val lines = ArrayList<SLine>()
        val counters = IntArray(10)
        for (p in sp.child("p:txBody")?.kids("a:p") ?: emptyList()) {
            val runs = p.children.filter { it.name == "a:r" || it.name == "a:fld" }
            val text = buildString { for (r in p.children) when (r.name) { "a:r", "a:fld" -> append(r.child("a:t")?.text ?: ""); "a:br" -> append('\n') } }
            val pPr = p.child("a:pPr")
            val lvl = (pPr?.attr("lvl")?.toIntOrNull() ?: 0).coerceIn(0, 8)
            if (text.isBlank()) { counters.fill(0, lvl + 1); continue }
            val lp = "a:lvl${lvl + 1}pPr"
            val pChain = listOfNotNull(pPr) + bodies.mapNotNull { it.child("a:lstStyle")?.child(lp) } + listOfNotNull(c.txStyle?.child(lp))
            val rPr = runs.firstOrNull()?.child("a:rPr")
            val defs = pChain.mapNotNull { it.child("a:defRPr") }
            fun rAttr(a: String) = rPr?.attr(a) ?: defs.firstNotNullOfOrNull { it.attr(a) }
            val size = (rAttr("sz")?.toFloatOrNull()?.div(100f) ?: if (c.isTitle) 44f else 18f) * fontScale
            // Precedence: the run, the shape's own list styles, the shape style's font colour, then the master text styles.
            val shapeDefs = (listOfNotNull(pPr) + bodies.mapNotNull { it.child("a:lstStyle")?.child(lp) }).mapNotNull { it.child("a:defRPr") }
            val color = rPr?.let { fillOf(it, c.th) } ?: shapeDefs.firstNotNullOfOrNull { fillOf(it, c.th) } ?: fontRefColor
                ?: c.txStyle?.child(lp)?.child("a:defRPr")?.let { fillOf(it, c.th) } ?: c.th.scheme[c.th.map["tx1"] ?: "dk1"].takeIf { c.isPh }
            val algn = pChain.firstNotNullOfOrNull { it.attr("algn") }
            // Bullets: the nearest level that says anything decides (buNone switches them off).
            val bu = pChain.firstOrNull { it.child("a:buNone") != null || it.child("a:buChar") != null || it.child("a:buAutoNum") != null }
            var bullet = false; var ch = "•"; var prefix = ""
            when {
                bu?.child("a:buChar") != null -> { bullet = true; ch = bu.child("a:buChar")!!.attr("char")?.let { mapBullet(it) } ?: "•" }
                bu?.child("a:buAutoNum") != null -> { counters[lvl]++; counters.fill(0, lvl + 1); prefix = autoNum(bu.child("a:buAutoNum")!!.attr("type") ?: "arabicPeriod", counters[lvl]) + " " }
            }
            if (bu?.child("a:buAutoNum") == null) counters.fill(0, lvl)
            val font = (rPr?.child("a:latin") ?: defs.firstNotNullOfOrNull { it.child("a:latin") })?.attr("typeface")?.takeIf { !it.startsWith("+") }
            val spacing = pChain.firstNotNullOfOrNull { it.child("a:lnSpc")?.child("a:spcPct")?.attr("val")?.toFloatOrNull() }?.div(100000f) ?: 1f
            lines += SLine(prefix + text, size, rAttr("b") == "1", bullet, color, ref = p.takeIf { it.child("a:fld") == null },   // a field (slide number, date) is kept, not typed over
                italic = rAttr("i") == "1",
                align = when (algn) { "ctr" -> 1; "r" -> 2; "l", "just", "dist" -> 0; else -> -1 }, level = lvl, bulletChar = ch,
                underline = rAttr("u").let { it != null && it != "none" }, prefix = prefix, font = font, spacing = spacing.coerceIn(0.5f, 3f))
        }
        if (lines.isEmpty() && fill == null && line == null) return
        out += SShape(b[0], b[1], b[2], b[3], lines, fill, center = false, geom = geom,
            anchor = when (anchor) { "ctr" -> 1; "b" -> 2; else -> 0 }, line = line, rotation = b[4], look = lookOf(spPr, c.th, line)).also { sh ->
            sh.flipH = xfo?.attr("flipH") == "1"; sh.flipV = xfo?.attr("flipV") == "1"
            sh.adj = spPr?.child("a:prstGeom")?.child("a:avLst")?.kids("a:gd")?.mapNotNull { it.attr("fmla")?.removePrefix("val ")?.trim()?.toFloatOrNull() } ?: emptyList()
            sh.head = lineEnd(ln?.child("a:headEnd")); sh.tail = lineEnd(ln?.child("a:tailEnd"))
            sh.lineW = (ln?.attr("w")?.toFloatOrNull() ?: 0f) / 12700f
            sh.altText = altOf(sp); sh.connector = connectorOf(sp)
        }
    }

    /** The full look of a shape (gradient, transparency, outline width / dash / ends, shadow), read in Rust; null when the shape's
     *  own spPr says nothing beyond plain colours. An outline whose colour comes from the shape style keeps [line]. */
    private fun lookOf(spPr: Node?, th: Theme, line: Int?): documents.core.SlideShapeStyle? {
        spPr ?: return null
        val ln = spPr.child("a:ln")
        if (spPr.child("a:gradFill") == null && spPr.all("a:alpha").none() && ln == null && spPr.child("a:effectLst")?.child("a:outerShdw") == null) return null
        val s = SlideLook.styleOf(spPr, SlideLook.slotsOf(th.scheme)) ?: return null
        val l = s.line
        return if (l != null && ln != null && !hasFillSpec(ln)) s.copy(line = l.copy(color = line)) else s
    }

    /** A DrawingML line end (a:headEnd / a:tailEnd type) as [SShape.head] / [SShape.tail]. */
    private fun lineEnd(e: Node?): Int = when (e?.attr("type")) { "triangle" -> 1; "stealth" -> 2; "diamond" -> 3; "oval" -> 4; "arrow" -> 5; else -> 0 }

    /** Wingdings and Symbol bullet characters mapped to ordinary Unicode ones. */
    private fun mapBullet(c: String): String = when (c) { "§" -> "▪"; "Ø" -> "➢"; "ü" -> "✓"; "q" -> "❑"; "v" -> "❖"; "n" -> "■"; "l" -> "●"; "" -> "•"; else -> c }

    private fun autoNum(type: String, n: Int): String {
        fun alpha(k: Int): String { var x = k; val sb = StringBuilder(); while (x > 0) { sb.insert(0, 'a' + (x - 1) % 26); x = (x - 1) / 26 }; return sb.toString() }
        fun roman(k: Int): String { var x = k; val v = intArrayOf(1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1); val s = arrayOf("m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i")
            val sb = StringBuilder(); for (i in v.indices) while (x >= v[i]) { sb.append(s[i]); x -= v[i] }; return sb.toString() }
        val core = when { type.startsWith("alphaLc") -> alpha(n); type.startsWith("alphaUc") -> alpha(n).uppercase(); type.startsWith("romanLc") -> roman(n)
            type.startsWith("romanUc") -> roman(n).uppercase(); else -> n.toString() }
        return when { type.endsWith("ParenBoth") -> "($core)"; type.endsWith("ParenR") -> "$core)"; type.endsWith("Plain") -> core; else -> "$core." }
    }

    private fun frame(n: Node, part: String, th: Theme, xf: Xf, out: MutableList<SShape>) {
        val b = box(listOf(n), xf, frame = true) ?: return
        val data = n.all("a:graphicData").firstOrNull() ?: return
        data.child("a:tbl")?.let { tbl ->
            val rows = tbl.kids("a:tr").map { tr -> tr.kids("a:tc").map { tc -> tc.all("a:t").joinToString("") { it.text } } }
            val style = tableStyle(tbl, th)
            val nRows = rows.size; val nCols = rows.maxOf { it.size }
            val fills = tbl.kids("a:tr").mapIndexed { r, tr -> tr.kids("a:tc").mapIndexed { c, tc ->
                val pr = tc.child("a:tcPr"); if (hasFillSpec(pr)) fillOf(pr, th) else style?.fill(r, c, nRows, nCols) } }
            val edge = tbl.all("a:tcPr").firstOrNull()?.child("a:lnL")?.let { fillOf(it, th) } ?: style?.line
            if (rows.isNotEmpty()) out += SShape(b[0], b[1], b[2], b[3], table = rows, line = edge ?: th.scheme["dk1"] ?: 0xFF000000.toInt(),
                tableFill = fills.takeIf { f -> f.any { r -> r.any { it != null } } }).also { it.altText = altOf(n) }
            return
        }
        val chartRid = data.all("c:chart").firstOrNull()?.attr("r:id")
        val chartXml = xml(relTarget(part, chartRid)) ?: return
        chart(chartXml)?.let { out += SShape(b[0], b[1], b[2], b[3], chart = it).also { sh -> sh.altText = altOf(n) } }
    }

    /** A table style from ppt/tableStyles.xml, turned on by the table's firstRow / bandRow / ... flags. */
    private class TblStyle(val parts: Map<String, Int>, val flags: Set<String>, val line: Int?) {
        fun fill(r: Int, c: Int, nRows: Int, nCols: Int): Int? {
            fun on(f: String) = f in flags
            var out = parts["wholeTbl"]
            if (on("bandCol")) { val k = c - (if (on("firstCol")) 1 else 0); if (k >= 0) parts[if (k % 2 == 0) "band1V" else "band2V"]?.let { out = it } }
            if (on("bandRow")) { val k = r - (if (on("firstRow")) 1 else 0); if (k >= 0) parts[if (k % 2 == 0) "band1H" else "band2H"]?.let { out = it } }
            if (on("lastCol") && c == nCols - 1) parts["lastCol"]?.let { out = it }
            if (on("firstCol") && c == 0) parts["firstCol"]?.let { out = it }
            if (on("lastRow") && r == nRows - 1) parts["lastRow"]?.let { out = it }
            if (on("firstRow") && r == 0) parts["firstRow"]?.let { out = it }
            return out
        }
    }

    private fun tableStyle(tbl: Node, th: Theme): TblStyle? {
        val pr = tbl.child("a:tblPr") ?: return null
        val lst = xml("ppt/tableStyles.xml")
        val id = pr.child("a:tableStyleId")?.text?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val st = lst?.kids("a:tblStyle")?.firstOrNull { it.attr("styleId") == id } ?: return null
        val parts = HashMap<String, Int>()
        for (p in st.children) p.child("a:tcStyle")?.child("a:fill")?.let { f -> fillOf(f, th)?.let { parts[p.name.removePrefix("a:")] = it } }
        val flags = listOf("firstRow", "lastRow", "firstCol", "lastCol", "bandRow", "bandCol").filter { pr.attr(it) == "1" || pr.attr(it) == "true" }.toSet()
        val bdr = st.child("a:wholeTbl")?.child("a:tcStyle")?.child("a:tcBdr")
        val line = (bdr?.child("a:insideH") ?: bdr?.child("a:top"))?.child("a:ln")?.let { fillOf(it, th) }
        return TblStyle(parts, flags, line)
    }

    internal fun chart(root: Node): SChart? {
        val plot = root.all("c:plotArea").firstOrNull() ?: return null
        val (kind, node) = plot.children.firstNotNullOfOrNull { ch ->
            when (ch.name) {
                "c:barChart", "c:bar3DChart" -> (if (ch.child("c:barDir")?.attr("val") == "bar") 1 else 0) to ch
                "c:lineChart", "c:line3DChart", "c:areaChart" -> 2 to ch
                "c:pieChart", "c:pie3DChart", "c:doughnutChart" -> 3 to ch
                else -> null
            }
        } ?: return null
        fun pts(n: Node?) = n?.all("c:pt")?.sortedBy { it.attr("idx")?.toIntOrNull() ?: 0 }?.map { it.child("c:v")?.text ?: "" }?.toList() ?: emptyList()
        val sers = node.kids("c:ser")
        if (sers.isEmpty()) return null
        val cats = pts(sers[0].child("c:cat"))
        val series = sers.map { s -> (pts(s.child("c:tx")).firstOrNull() ?: "") to pts(s.child("c:val")).map { it.toDoubleOrNull() ?: 0.0 } }
        val title = root.all("c:title").firstOrNull()?.all("a:t")?.joinToString("") { it.text } ?: ""
        return SChart(kind, cats, series, title)
    }
}

/** RGB <-> HSL, the same conversion as AndroidX ColorUtils (h 0..360, s and l 0..1; alpha is kept opaque). */
internal object Hsl {
    fun fromColor(c: Int, out: FloatArray) {
        val r = ((c shr 16) and 0xFF) / 255f; val g = ((c shr 8) and 0xFF) / 255f; val b = (c and 0xFF) / 255f
        val max = maxOf(r, g, b); val min = minOf(r, g, b); val d = max - min
        val l = (max + min) / 2f
        var h: Float; val s: Float
        if (max == min) { h = 0f; s = 0f } else {
            h = when (max) { r -> ((g - b) / d) % 6f; g -> (b - r) / d + 2f; else -> (r - g) / d + 4f }
            s = d / (1f - Math.abs(2f * l - 1f))
        }
        h = (h * 60f) % 360f; if (h < 0) h += 360f
        out[0] = h.coerceIn(0f, 360f); out[1] = s.coerceIn(0f, 1f); out[2] = l.coerceIn(0f, 1f)
    }
    fun toColor(hsl: FloatArray): Int {
        val h = hsl[0]; val s = hsl[1]; val l = hsl[2]
        val c = (1f - Math.abs(2 * l - 1f)) * s; val m = l - 0.5f * c; val x = c * (1f - Math.abs((h / 60f % 2f) - 1f))
        val (r, g, b) = when ((h.toInt() / 60)) {
            0 -> Triple(c + m, x + m, m); 1 -> Triple(x + m, c + m, m); 2 -> Triple(m, c + m, x + m)
            3 -> Triple(m, x + m, c + m); 4 -> Triple(x + m, m, c + m); else -> Triple(c + m, m, x + m)
        }
        fun ch(v: Float) = Math.round(v * 255f).coerceIn(0, 255)
        return (0xFF shl 24) or (ch(r) shl 16) or (ch(g) shl 8) or ch(b)
    }
}
