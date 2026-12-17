package `in`.visheshraghuvanshi.voffice.office

import documents.core.SlideTimeline
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File

/** Every transition kind with its duration, direction and auto advance, and mixed animations, saved and read back in both formats. */
class SlideFxTest {
    private val dir = File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus")
    private fun load(f: File): DeckDoc { val b = f.readBytes(); return if (f.name.endsWith(".odp")) OdpDoc(readZip(b.inputStream())) else PptxDoc(readZip(b.inputStream())) }
    private fun reopen(d: DeckDoc, name: String): DeckDoc {
        val b = ByteArrayOutputStream().also { d.write(it) }.toByteArray()
        val f = File("build/slide-fx").apply { mkdirs() }.resolve(name).apply { writeBytes(b) }
        return load(f)
    }

    @Test fun transitionsPptx() = transitions("launch.pptx")
    @Test fun transitionsOdp() = transitions("launch.odp")

    private fun transitions(name: String) {
        // One deck per kind (the launch deck has only a few slides): kind, a set length, a direction where the kind has one.
        for (kind in Transitions.KINDS) {
            val d = load(File(dir, name))
            val hasDir = documents.core.slideTransitionHasDirection(kind.toUInt())
            // Reveal has only left and right in PowerPoint; morph is written as a fade in .odp.
            val direction = if (!hasDir) SlideFx.LEFT else if (kind == Transitions.REVEAL) SlideFx.RIGHT else SlideFx.DOWN
            val t = SlideFx.transition(kind, if (kind == Transitions.NONE || kind == Transitions.CUT) 0 else 1500, direction, 4000)
            d.setTransitionFx(1, t)
            val s = reopen(d, "t$kind-$name").deck().slides[1]
            val back = s.fx
            val expectKind = if (name.endsWith(".odp") && kind == Transitions.MORPH) Transitions.FADE else kind
            assertEquals("$name kind $kind", expectKind, back?.kind?.toInt())
            assertEquals("$name kind $kind", expectKind, s.transition)
            // 0 stands for the kind's own length (1.5 s is Split's).
            if (kind != Transitions.NONE && kind != Transitions.CUT) assertEquals("$name kind $kind length", 1500,
                back!!.durationMs.toInt().takeIf { it > 0 } ?: documents.core.slideTransitionDefaultMs(back.kind).toInt())
            if (hasDir) assertEquals("$name kind $kind direction", direction, back!!.direction.toInt())
            assertEquals("$name kind $kind advance", 4000, back!!.advanceAfterMs?.toInt())
        }
        // Taken off again, and other slides untouched.
        val d = load(File(dir, name))
        d.setTransitionFx(1, SlideFx.transition(Transitions.PUSH, 0, SlideFx.UP))
        val back = reopen(d, "push-$name")
        assertEquals(Transitions.PUSH, back.deck().slides[1].transition)
        assertEquals(0, back.deck().slides[1].fx!!.durationMs.toInt())
        back.setTransitionFx(1, SlideFx.transition(Transitions.NONE))
        val none = reopen(back, "none-$name").deck().slides[1]
        assertEquals(Transitions.NONE, none.transition); assertNull(none.fx)
    }

    @Test fun animationsPptx() = animations("launch.pptx")
    @Test fun animationsOdp() = animations("launch.odp")

    private fun animations(name: String) {
        val d = load(File(dir, name))
        val slide = d.deck().slides.indexOfFirst { s -> s.shapes.mapNotNull { it.key }.distinct().size >= 3 }
        val (a, b, c) = d.deck().slides[slide].shapes.mapNotNull { it.key }.distinct()
        val anims = listOf(
            SlideFx.anim(a, SlideFx.ENTRANCE, 2),                                  // fly in, on click
            SlideFx.anim(b, SlideFx.ENTRANCE, 7, SlideFx.WITH_PREVIOUS),           // wheel, with it
            SlideFx.anim(a, SlideFx.EMPHASIS, 2, SlideFx.ON_CLICK, durationMs = 1000), // spin, shorter than its default
            SlideFx.anim(c, SlideFx.EMPHASIS, 5, SlideFx.AFTER_PREVIOUS, delayMs = 250), // teeter after it
            SlideFx.anim(b, SlideFx.EXIT, 3),                                      // zoom out, on click
        )
        d.setAnims(slide, anims)
        val s = reopen(d, "anims-$name").deck().slides[slide]
        assertEquals(name, anims.map { listOf(it.key, it.`class`.toUInt(), it.effect.toUInt(), it.trigger.toUInt(), it.delayMs, it.durationMs) },
            s.anims.map { listOf(it.key, it.`class`.toUInt(), it.effect.toUInt(), it.trigger.toUInt(), it.delayMs, it.durationMs) })
        // The older reading still sees the entrances, on the first click.
        assertEquals(name, 1, s.shapes.first { it.key == a }.build)
        assertEquals(name, Effects.FLY_IN, s.shapes.first { it.key == a }.effect)

        // Playback: before any click the entrances are hidden, the emphasis shape shows; click 3 takes b away.
        val tl = SlideTimeline(s.anims, s.shapes.mapNotNull { it.key }.distinct().map { it.toUInt() })
        assertEquals(3, tl.clicks().toInt())
        fun shown(click: Int, key: Int) = tl.stateAt(click.toUInt(), UInt.MAX_VALUE).first { it.key.toInt() == key }.visible
        assertFalse(shown(0, a)); assertFalse(shown(0, b)); assertTrue(shown(0, c))
        assertTrue(shown(1, a)); assertTrue(shown(1, b))
        assertTrue(shown(2, b))
        assertFalse(shown(3, b)); assertTrue(shown(3, a))

        // The old entry point still writes one click per shape, and removing them clears the slide.
        val again = reopen(d, "anims2-$name")
        again.setBuilds(slide, listOf(c, a), listOf(Effects.ZOOM, Effects.WIPE))
        val s2 = reopen(again, "builds-$name").deck().slides[slide]
        assertEquals(listOf(c, a), s2.anims.map { it.key.toInt() }); assertEquals(2, s2.clicks)
        assertEquals(Effects.ZOOM, s2.shapes.first { it.key == c }.effect)
        again.setAnims(slide, emptyList())
        assertTrue(reopen(again, "cleared-$name").deck().slides[slide].anims.isEmpty())
    }

    /** A transition set after the animations keeps them, and the other way round. */
    @Test fun bothKeepEachOther() {
        for (name in listOf("launch.pptx", "launch.odp")) {
            val d = load(File(dir, name))
            val k = d.deck().slides[1].shapes.mapNotNull { it.key }.first()
            d.setAnims(1, listOf(SlideFx.anim(k, SlideFx.EMPHASIS, 0)))
            d.setTransitionFx(1, SlideFx.transition(Transitions.SPLIT, 2000, SlideFx.UP))
            d.setAnims(1, listOf(SlideFx.anim(k, SlideFx.EMPHASIS, 1)))
            val s = reopen(d, "both-$name").deck().slides[1]
            assertEquals(name, Transitions.SPLIT, s.transition); assertEquals(name, 2000, s.fx!!.durationMs.toInt())
            assertEquals(name, 1, s.anims.single().effect.toInt())
        }
    }

    @Test fun animsOfOldBuilds() {
        // A slide read without an animation list plays its on-click entrances in click order, one per shape.
        fun sh(key: Int, build: Int, effect: Int) = SShape(0f, 0f, 0.1f, 0.1f).apply { this.key = key; this.build = build; this.effect = effect }
        val s = SlideM(listOf(sh(7, 2, Effects.ZOOM), sh(3, 1, Effects.FLY_IN), sh(3, 1, Effects.FLY_IN), sh(9, 0, Effects.FADE)))
        val a = SlideFx.animsOf(s)
        assertEquals(listOf(3, 7), a.map { it.key.toInt() })
        assertEquals(listOf(Effects.FLY_IN, Effects.ZOOM), a.map { it.effect.toInt() })
        assertTrue(a.all { it.`class`.toInt() == SlideFx.ENTRANCE && it.trigger.toInt() == SlideFx.ON_CLICK })
        // A slide with its own list keeps it as it is.
        val own = listOf(SlideFx.anim(9, SlideFx.EXIT, 0))
        assertEquals(own, SlideFx.animsOf(SlideM(s.shapes, anims = own)))
    }
}
