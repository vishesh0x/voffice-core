package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideAnim
import documents.core.SlideTransition

/**
 * Transition and animation values for the editor: the ids of the Rust core (documents.core, slides/fx.rs), which the
 * slide codecs read and write. This only builds the records and expands on-click builds.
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
}
