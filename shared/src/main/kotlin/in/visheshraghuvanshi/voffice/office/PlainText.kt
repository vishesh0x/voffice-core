package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream

/** Everything a person could search for in a file, as plain text (one line per paragraph, cell row or slide line). */
object PlainText {
    fun of(m: DocModel): String = buildString {
        if (m.header.isNotBlank()) appendLine(m.header)
        for (p in m.paras) { p.table?.let { t -> t.cells.forEach { appendLine(it.joinToString("\t")) } } ?: appendLine(p.text) }
        m.footnotes.forEach { appendLine(it) }
        m.comments.forEach { appendLine(it.text) }
        if (m.footer.isNotBlank()) appendLine(m.footer)
    }

    fun of(wb: Workbook): String = buildString {
        for (s in wb.sheets) {
            appendLine(s.name)
            for (r in 0 until s.rows) { val line = (0 until s.cols).map { s.shown(r, it) }.filter { it.isNotEmpty() }; if (line.isNotEmpty()) appendLine(line.joinToString("\t")) }
        }
    }

    fun of(d: Deck): String = buildString {
        for (s in d.slides) {
            for (sh in s.shapes) { sh.lines.forEach { appendLine(it.text) }; sh.table?.forEach { appendLine(it.joinToString("\t")) } }
            if (s.notes.isNotBlank()) appendLine(s.notes)
        }
    }

    fun of(outline: List<BSlide>): String = outline.joinToString("\n") { listOf(it.title, it.body, it.notes).filter { s -> s.isNotBlank() }.joinToString("\n") }

    /** Text of a file of a detected [format] (documents, sheets, decks); null for formats with no text here (PDF, pictures). */
    fun of(input: InputStream, format: String): String? = when (format) {
        "docx", "odt", "rtf", "doc", "md", "txt" -> of(Formats.readDoc(input, format))
        "xlsx", "ods", "csv", "xls" -> of(Formats.readSheet(input, format))
        "pptx" -> input.use { of(PptxDoc(readZip(it)).deck()) }
        "odp" -> input.use { of(OdpDoc(readZip(it)).deck()) }
        "ppt" -> input.use { of(Formats.legacy { Legacy.readPpt(it.readBytes()) }) }
        else -> { input.close(); null }
    }

    /** The line of [text] around the first case-insensitive match of [q], trimmed to about [width] characters; null without one. */
    fun snippet(text: String, q: String, width: Int = 90): String? = documents.core.plainSnippet(text, q, width)
}
