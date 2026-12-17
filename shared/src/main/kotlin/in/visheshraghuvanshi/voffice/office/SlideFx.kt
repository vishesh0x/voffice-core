package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideAnim
import documents.core.SlideKeyId
import documents.core.SlideKv
import documents.core.SlideTransition
import documents.core.slideTimingFromOdf
import documents.core.slideTimingFromPptx
import documents.core.slideTimingOdfXml
import documents.core.slideTimingPptxXml
import documents.core.slideTransitionFromOdf
import documents.core.slideTransitionFromPptx
import documents.core.slideTransitionOdfAttrNames
import documents.core.slideTransitionOdfAttrs
import documents.core.slideTransitionPptxXml

/**
 * Glue between the slide codecs and the transition and animation logic of the Rust core (documents.core, slides/fx.rs): the
 * readers hand it only the elements that matter (p:transition, p:timing, the page's anim:par), the writers splice in what it builds.
 * Every call is guarded: a file the core cannot read keeps the older, simpler reading.
 */
object SlideFx {
    /** Effect classes of [SlideAnim.class]. */
    const val ENTRANCE = 0; const val EMPHASIS = 1; const val EXIT = 2
    /** Triggers of [SlideAnim.trigger]. */
    const val ON_CLICK = 0; const val WITH_PREVIOUS = 1; const val AFTER_PREVIOUS = 2
    /** Directions of [SlideTransition.direction]: the way the moving slide (or edge) travels. */
    const val LEFT = 0; const val RIGHT = 1; const val UP = 2; const val DOWN = 3

    fun transition(kind: Int, durationMs: Int = 0, direction: Int = LEFT, advanceAfterMs: Int? = null) =
        SlideTransition(kind.toUInt(), durationMs.coerceAtLeast(0).toUInt(), direction.toUByte(), advanceAfterMs?.coerceAtLeast(0)?.toUInt())

    fun anim(key: Int, cls: Int, effect: Int, trigger: Int = ON_CLICK, delayMs: Int = 0, durationMs: Int = 0, path: String? = null) =
        SlideAnim(key.toUInt(), cls.toUByte(), effect.toUShort(), trigger.toUByte(), delayMs.coerceAtLeast(0).toUInt(), durationMs.coerceAtLeast(0).toUInt(), path)

    /** Entrance-only on-click animations, one click per shape: what [DeckDoc.setBuilds] means. */
    fun builds(keys: List<Int>, effects: List<Int>): List<SlideAnim> = keys.distinct().mapIndexed { i, k -> anim(k, ENTRANCE, effects.getOrElse(i) { Effects.FADE }) }

    /** The slide's animations: [SlideM.anims], or for a slide read another way its on-click entrances ([SShape.build]). */
    fun animsOf(s: SlideM): List<SlideAnim> = s.anims.ifEmpty {
        val b = s.shapes.filter { it.key != null && it.build > 0 }.distinctBy { it.key }.sortedBy { it.build }
        builds(b.map { it.key!! }, b.map { it.effect })
    }

    // ------------------------------------------------------------------------------------------------------------------ .pptx

    private fun isTransition(n: Node) = n.name == "p:transition" || (n.name == "mc:AlternateContent" && n.all("p:transition").any())
    private fun isTiming(n: Node) = n.name == "p:timing" || (n.name == "mc:AlternateContent" && n.all("p:timing").any())

    /** The slide's transition, from its p:transition (alone or in mc:AlternateContent); null when it has none. */
    internal fun pptxTransition(sld: Node): SlideTransition? = runCatching {
        val parts = sld.children.filter(::isTransition).ifEmpty { return null }
        slideTransitionFromPptx("<p:sld>" + parts.joinToString("") { it.toXml().toString() } + "</p:sld>")
    }.getOrNull()

    /** The slide's animations, in sequence order. */
    internal fun pptxAnims(sld: Node): List<SlideAnim> = runCatching {
        val parts = sld.children.filter(::isTiming).ifEmpty { return emptyList() }
        slideTimingFromPptx("<p:sld>" + parts.joinToString("") { it.toXml().toString() } + "</p:sld>")
    }.getOrDefault(emptyList())

    /** Replaces the transition of a slide part (schema order: cSld, clrMapOvr, transition, timing, extLst). */
    internal fun setPptxTransition(sld: Node, t: SlideTransition) {
        sld.children.removeAll(::isTransition)
        val xml = slideTransitionPptxXml(t).ifEmpty { return }
        val node = parseXml(xml.toByteArray())
        val after = sld.children.indexOfLast { it.name == "p:cSld" || it.name == "p:clrMapOvr" }
        sld.children.add(after + 1, node)
    }

    /** Replaces the timing of a slide part. A p:bldP is kept only for shapes with a text body, as PowerPoint writes them. */
    internal fun setPptxAnims(sld: Node, anims: List<SlideAnim>) {
        sld.children.removeAll(::isTiming)
        val tree = sld.child("p:cSld")?.child("p:spTree")
        fun shape(k: UInt) = tree?.children?.firstOrNull { it.all("p:cNvPr").firstOrNull()?.attr("id")?.toUIntOrNull() == k }
        val live = anims.filter { shape(it.key) != null }
        val xml = slideTimingPptxXml(live).ifEmpty { return }
        val node = parseXml(xml.toByteArray())
        node.child("p:bldLst")?.let { lst ->
            lst.children.removeAll { b -> b.attr("spid")?.toUIntOrNull()?.let(::shape)?.let { it.name != "p:sp" || it.child("p:txBody") == null } ?: true }
            if (lst.children.isEmpty()) node.children.remove(lst)
        }
        val after = sld.children.indexOfLast { it.name == "p:cSld" || it.name == "p:clrMapOvr" || isTransition(it) }
        sld.children.add(after + 1, node)
    }

    // ------------------------------------------------------------------------------------------------------------------ .odp

    private val odfNames: List<String> by lazy { runCatching { slideTransitionOdfAttrNames() }.getOrDefault(emptyList()) }

    /** The transition from a drawing-page style's properties ([prop] looks one up along the style chain). */
    internal fun odfTransition(prop: (String) -> String?): SlideTransition? = runCatching {
        slideTransitionFromOdf(odfNames.mapNotNull { k -> prop(k)?.let { SlideKv(k, it) } })
    }.getOrNull()

    /** The drawing-page properties to set for [t]: every transition property, null where it goes. */
    internal fun odfTransitionProps(t: SlideTransition): Map<String, String?> {
        val m = LinkedHashMap<String, String?>(); odfNames.forEach { m[it] = null }
        slideTransitionOdfAttrs(t).forEach { m[it.key] = it.value }
        return m
    }

    /** The shape ids of a page as the timing tree names them, keyed by place on the page ([SShape.key] of an .odp). */
    internal fun odfIds(page: Node): List<SlideKeyId> = page.children.withIndex().mapNotNull { (k, n) ->
        (n.attr("xml:id") ?: n.attr("draw:id"))?.let { SlideKeyId(k.toUInt(), it) } }

    /** The page's animations, in sequence order (from its main sequence). */
    internal fun odfAnims(page: Node): List<SlideAnim> = runCatching {
        val parts = page.children.filter { it.name == "anim:par" || it.name == "anim:seq" }.ifEmpty { return emptyList() }
        slideTimingFromOdf("<draw:page>" + parts.joinToString("") { it.toXml().toString() } + "</draw:page>", odfIds(page))
    }.getOrDefault(emptyList())

    /** The main sequence (anim:seq) for [anims]; [ids] name the shapes. Null when there is nothing to play. */
    internal fun odfMainSequence(anims: List<SlideAnim>, ids: List<SlideKeyId>): Node? {
        val xml = slideTimingOdfXml(anims, ids).ifEmpty { return null }
        return parseXml(xml.toByteArray()).child("anim:seq")
    }
}
