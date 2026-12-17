package `in`.visheshraghuvanshi.voffice.office

import java.io.OutputStream

/**
 * An opened .odp package that is edited **in place** in the Rust core
 * (rust/core/src/slides/odp.rs); this only copies records across (see [RustDeck]).
 */
class OdpDoc(entries: Map<String, ByteArray>) :
    RustDeckDoc(deckHandle { documents.core.DeckHandle.odp(RustDeck.entries(entries)) })

/**
 * Writes a [Deck] as a new .odp package from scratch (the counterpart of [Pptx.write]), in the Rust core.
 * The package is a plain OpenDocument presentation Impress opens, and [OdpDoc] reopens it for editing.
 */
object Odp {
    fun write(deck: Deck, out: OutputStream) {
        out.write(with(RustDeck) { documents.core.odpWriteDeck(deck.native()) })
    }
}
