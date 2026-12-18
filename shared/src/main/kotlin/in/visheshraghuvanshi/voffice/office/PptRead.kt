package `in`.visheshraghuvanshi.voffice.office

import documents.core.CoreException
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException

/**
 * Legacy PowerPoint 97–2003 (.ppt, .pps, .pot) read as real slides: every shape with its place, size, rotation, fill and outline,
 * text with its paragraph and character formatting, pictures (PNG, JPEG, BMP), the master's artwork and background, speaker
 * notes, hidden slides, transitions and click animations. The slides are written as a .pptx package and opened in the full slide
 * editor ([open]); saving writes that .pptx.
 *
 * The reader lives in the Rust core (`rust/core/src/legacy.rs`, following [MS-PPT] and [MS-ODRAW]); this copies its
 * plain records into the deck model. Pictures in WMF / EMF / PICT cannot be drawn and are left out, like charts and
 * OLE objects (their cached pictures are usually metafiles).
 */
object PptRead {
    /** Opens [bytes] as an editable deck, with transitions, hidden slides and animations applied. */
    fun open(bytes: ByteArray): PptxDoc {
        val (deck, _) = read(bytes)
        val out = ByteArrayOutputStream(); Pptx.write(deck, out)
        val doc = PptxDoc(readZip(ByteArrayInputStream(out.toByteArray())))
        deck.slides.forEachIndexed { i, s ->
            if (s.transition != Transitions.NONE) doc.setTransition(i, s.transition)
            val built = s.shapes.withIndex().filter { it.value.build > 0 }.sortedBy { it.value.build }
            if (built.isNotEmpty()) doc.setBuilds(i, built.map { it.index + 2 }, built.map { it.value.effect })
        }
        return doc
    }

    /** The slides and the number of pictures that could not be drawn (metafiles). */
    fun read(bytes: ByteArray): Pair<Deck, Int> {
        val d = try {
            documents.core.readLegacyPpt(bytes)
        } catch (e: CoreException) {
            throw IOException(e.message, e)
        }
        val deck = Deck(
            d.slides.map { s ->
                SlideM(
                    s.shapes.map { sh ->
                        SShape(
                            sh.x, sh.y, sh.w, sh.h,
                            lines = sh.lines.map { l ->
                                SLine(
                                    l.text, l.sizePt, l.bold, l.bullet, l.color,
                                    italic = l.italic, align = l.align, level = l.level,
                                    bulletChar = l.bulletChar, underline = l.underline,
                                    font = l.font, spacing = l.spacing,
                                )
                            },
                            fill = sh.fill,
                            image = sh.image?.let { Picture(it.bytes, it.width, it.height) },
                            geom = sh.geom, anchor = sh.anchor, line = sh.line, rotation = sh.rotation,
                        ).also { it.build = sh.build; it.effect = sh.effect }
                    },
                    s.bg, s.notes, s.transition, s.hidden,
                )
            },
            d.wPt, d.hPt,
        )
        return deck to d.undrawable
    }
}
