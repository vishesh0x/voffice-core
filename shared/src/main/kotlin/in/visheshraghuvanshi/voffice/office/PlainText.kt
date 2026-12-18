package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream

/**
 * Everything a person could search for in a file, as plain text (one line per paragraph, cell row or slide line).
 * The assembly is in the Rust core (`office_more.rs`); gathering shown cell values and dispatching to the
 * format readers stays here.
 */
object PlainText {
    fun of(m: DocModel): String = documents.core.plainTextDoc(RustDoc.data(m))

    fun of(wb: Workbook): String = documents.core.plainTextSheets(
        wb.sheets.map { it.name },
        wb.sheets.map { s -> (0 until s.rows).map { r -> (0 until s.cols).map { c -> s.shown(r, c) } } },
    )

    fun of(d: Deck): String = documents.core.plainTextDeck(d.slides.map { s ->
        documents.core.PlainSlideRec(
            s.shapes.map { sh -> documents.core.PlainShapeRec(sh.lines.map { it.text }, sh.table) },
            s.notes,
        )
    })

    fun of(outline: List<BSlide>): String = documents.core.plainTextOutline(
        outline.map { documents.core.OutlineSlideRec(it.title, it.body, it.notes) })

    /** Text of a file of a detected [format] (documents, sheets, decks); null for formats with no text here (PDF, pictures). */
    fun of(input: InputStream, format: String): String? = when (documents.core.plainTextKind(format)) {
        0 -> of(Formats.readDoc(input, format))
        1 -> of(Formats.readSheet(input, format))
        2 -> input.use { of(PptxDoc(readZip(it)).deck()) }
        3 -> input.use { of(OdpDoc(readZip(it)).deck()) }
        4 -> input.use { of(Formats.legacy { Legacy.readPpt(it.readBytes()) }) }
        else -> { input.close(); null }
    }

    /** The line of [text] around the first case-insensitive match of [q], trimmed to about [width] characters; null without one. */
    fun snippet(text: String, q: String, width: Int = 90): String? = documents.core.plainSnippet(text, q, width)
}
