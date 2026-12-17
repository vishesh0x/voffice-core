package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideFill
import documents.core.SlideShapeStyle
import documents.core.SlideTheme


/**
 * Shape-look values for the editor: fill kinds and constructors over the Rust core's records
 * (rust/core/src/slides/style.rs), which the slide codecs read and write.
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

    /** The theme for a deck without one of its own: the Office theme. */
    fun defaultTheme(): SlideTheme? = runCatching { documents.core.slideBuiltinThemes().firstOrNull() }.getOrNull()
}
