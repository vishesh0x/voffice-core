package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideFill
import documents.core.SlideKv
import documents.core.SlideShapeStyle
import documents.core.SlideTheme
import documents.core.slideApplySppr
import documents.core.slideGradientFromOdf
import documents.core.slideOdfDash
import documents.core.slideOdfGraphic
import documents.core.slideOdfMarker
import documents.core.slideStyleFromOdf
import documents.core.slideStyleFromSpprThemed

/**
 * Glue between the slide codecs and the Rust shape-look code (rust/core/src/slides/style.rs): a shape's fill, outline and shadow
 * read from and written to DrawingML `p:spPr` and ODF graphic properties, slide backgrounds, theme colour slots and slide sizes.
 * The XML is built and read in Rust; here it is only passed across as strings and put into the tiny DOM.
 */
object SlideLook {
    /** DrawingML names of a theme's 12 colour slots, in the order [SlideTheme.colors] keeps them. */
    val SLOTS = listOf("dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink")

    // ---------------------------------------------------------------- fill kinds and line ends ([SlideFill.kind], [documents.core.SlideLine])
    const val NONE = 0; const val SOLID = 1; const val LINEAR = 2; const val RADIAL = 3; const val PICTURE = 4

    fun solid(c: Int) = SlideFill(SOLID.toUByte(), c, 0f, emptyList(), "", false)
    fun linear(a: Int, b: Int, angleDeg: Float) = SlideFill(LINEAR.toUByte(), a, angleDeg, listOf(documents.core.SlideStop(0f, a), documents.core.SlideStop(1f, b)), "", false)
    fun radial(centre: Int, edge: Int) = SlideFill(RADIAL.toUByte(), centre, 0f, listOf(documents.core.SlideStop(0f, centre), documents.core.SlideStop(1f, edge)), "", false)
    fun picture(relId: String, tile: Boolean = false) = SlideFill(PICTURE.toUByte(), 0, 0f, emptyList(), relId, tile)
    val noFill get() = SlideFill(NONE.toUByte(), 0, 0f, emptyList(), "", false)

    /** The colour that stands for a fill where only one can be shown (text contrast, the editor's swatch): solid, first stop. */
    fun colorOf(f: SlideFill?): Int? = when (f?.kind?.toInt()) { SOLID -> f.color; LINEAR, RADIAL -> f.stops.firstOrNull()?.color ?: f.color; else -> null }

    /** True when a look has more than the plain colours the older readers keep (a gradient, transparency, a styled outline, a shadow). */
    fun isRich(s: SlideShapeStyle?): Boolean {
        if (s == null) return false
        val f = s.fill; val l = s.line
        return s.shadow != null || (f != null && (f.kind.toInt() == LINEAR || f.kind.toInt() == RADIAL || (f.kind.toInt() == SOLID && (f.color ushr 24) != 0xFF))) ||
            (l?.color != null && (l.dash.toInt() != 0 || l.head.toInt() != 0 || l.tail.toInt() != 0 || (l.color!! ushr 24) != 0xFF || l.widthPt > 0f))
    }

    // ---------------------------------------------------------------- DrawingML

    /** The look held by a `p:spPr`, with scheme colours from [slots] (a theme's 12 colours; empty: the Office theme). */
    fun styleOf(spPr: Node, slots: List<Int>): SlideShapeStyle? =
        runCatching { slideStyleFromSpprThemed(spPr.toXml().toString(), slots) }.getOrNull()

    /** [spPr] with [style] applied (fill, outline, shadow and flips in schema order), as a new node. */
    fun applied(spPr: Node, style: SlideShapeStyle): Node = parseXml(slideApplySppr(spPr.toXml().toString(), style).toByteArray())

    /** A fill element (`a:gradFill`, `a:solidFill`...) of [holder] (`p:bgPr`, `p:spPr`) read with the theme [slots]. */
    fun fillOf(holder: Node, slots: List<Int>): SlideFill? {
        val sp = Node("p:spPr", emptyMap()).also { n -> holder.children.filter { it.name in FILLS }.forEach { n.children.add(it) } }
        return styleOf(sp, slots)?.fill
    }
    private val FILLS = setOf("a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill")

    /** A theme's colour slots from a scheme map (name -> colour); empty when a slot is missing. */
    fun slotsOf(scheme: Map<String, Int>): List<Int> = SLOTS.map { scheme[it] ?: return emptyList() }

    // ---------------------------------------------------------------- ODF

    /** Graphic properties of a style chain (the nearest style's value wins) as Rust key-value pairs. */
    fun kv(props: Map<String, String>) = props.map { SlideKv(it.key, it.value) }

    /** The look held by ODF graphic properties; a gradient fill is read from its `draw:gradient` element ([gradient]). */
    fun styleOfOdf(props: Map<String, String>, gradient: (String) -> Node?): SlideShapeStyle? = runCatching {
        val s = slideStyleFromOdf(kv(props))
        if (props["draw:fill"] == "gradient") props["draw:fill-gradient-name"]?.let(gradient)?.let { g ->
            slideGradientFromOdf(g.toXml().toString())?.let { s.copy(fill = it) } } ?: s else s
    }.getOrNull()

    /** Every attribute the ODF writer may set, so stale ones (an old gradient name, a dash) can be cleared before writing. */
    val ODF_KEYS = listOf("draw:fill", "draw:fill-color", "draw:opacity", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat",
        "draw:stroke", "draw:stroke-dash", "svg:stroke-color", "svg:stroke-width", "svg:stroke-opacity",
        "draw:marker-start", "draw:marker-start-width", "draw:marker-end", "draw:marker-end-width",
        "draw:shadow", "draw:shadow-offset-x", "draw:shadow-offset-y", "draw:shadow-color", "draw:shadow-opacity", "loext:shadow-blur", "style:mirror")
    private val FILL_KEYS = ODF_KEYS.take(6)
    private val LINE_KEYS = ODF_KEYS.subList(6, 15)

    /**
     * The ODF form of [style]: the graphic-property changes (null removes an attribute) and the elements office:styles must hold
     * for them (`draw:gradient`, `draw:stroke-dash`, `draw:marker`), each as (draw:name, xml).
     */
    fun odf(style: SlideShapeStyle, gradientName: String): Pair<Map<String, String?>, List<Pair<String, String>>> {
        val g = slideOdfGraphic(style, gradientName)
        val set = g.props.associate { it.key to it.value }
        val clear = (if (style.fill != null) FILL_KEYS else emptyList()) + (if (style.line != null) LINE_KEYS else emptyList()) + ODF_KEYS.drop(15)
        val changes = LinkedHashMap<String, String?>(); clear.forEach { changes[it] = null }; changes.putAll(set)
        val defs = ArrayList<Pair<String, String>>()
        g.gradientXml?.let { defs += gradientName to it }
        style.line?.takeIf { it.color != null }?.let { l ->
            slideOdfDash(l.dash)?.let { defs += it.key to it.value }
            slideOdfMarker(l.head)?.let { defs += it.key to it.value }
            slideOdfMarker(l.tail)?.let { defs += it.key to it.value }
        }
        return changes to defs
    }

    /** Puts each definition into office:styles of [stylesRoot] unless one of that name is there (returns true when one was added). */
    fun addDefs(stylesRoot: Node, defs: List<Pair<String, String>>): Boolean {
        val office = stylesRoot.child("office:styles") ?: Node("office:styles", emptyMap()).also { stylesRoot.children.add(0, it) }
        var added = false
        for ((name, xml) in defs) {
            val el = parseXml(xml.toByteArray(), mixed = true)
            office.children.removeAll { it.name == el.name && it.attr("draw:name") == name && name.startsWith("Voffice") }
            if (office.children.none { it.name == el.name && it.attr("draw:name") == name }) { office.children.add(el); added = true }
        }
        return added
    }

    /** Declares the namespaces the look attributes use (LibreOffice's loext for shadow blur and gradient steps) on an ODF root. */
    fun declareOdfNamespaces(root: Node) {
        val need = mapOf("xmlns:loext" to "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0",
            "xmlns:draw" to "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0", "xmlns:svg" to "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0",
            "xmlns:xlink" to "http://www.w3.org/1999/xlink")
        val missing = need.filterKeys { it !in root.attrs }
        if (missing.isNotEmpty()) root.attrs = root.attrs + missing
    }

    /** The theme for a deck without one of its own: the Office theme. */
    fun defaultTheme(): SlideTheme? = runCatching { documents.core.slideBuiltinThemes().firstOrNull() }.getOrNull()
}
