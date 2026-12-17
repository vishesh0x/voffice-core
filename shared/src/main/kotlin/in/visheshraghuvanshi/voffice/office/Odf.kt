package `in`.visheshraghuvanshi.voffice.office

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/** OpenDocument text (.odt) and presentation (.odp) entry points; both codecs live in the Rust core. */
object Odf {
    /** Reads an .odt/.fodt (Rust core codec); tracked changes accepted, or rejected with [rejectChanges]. */
    fun readOdt(input: InputStream, rejectChanges: Boolean = false): DocModel = RustDoc.readOdt(input.readBytes(), rejectChanges)

    /** Writes an .odt file (Rust core codec). */
    fun writeOdt(m: DocModel, out: OutputStream) { out.write(RustDoc.writeOdt(m)) }

    /** Reads an .odp/.fodp deck (Rust core codec, rust/core/src/slides/odp.rs). */
    fun readOdp(input: InputStream): Deck = with(RustDeck) {
        try {
            documents.core.odpRead(input.readBytes()).kotlin()
        } catch (e: documents.core.CoreException) {
            throw IOException(e.message, e)
        }
    }
}

/** Collapses a rendered deck into editable outline slides (largest text = title). */
fun deckToOutline(deck: Deck): List<BSlide> = deck.slides.map { s ->
    val texts = s.shapes.filter { it.lines.isNotEmpty() }
    val head = texts.maxByOrNull { it.lines.first().sizePt }
    BSlide(head?.lines?.joinToString(" ") { it.text } ?: "", texts.filter { it !== head }.flatMap { it.lines }.joinToString("\n") { it.text }, s.notes)
}
