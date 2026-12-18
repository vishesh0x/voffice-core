package `in`.visheshraghuvanshi.voffice.office

/**
 * Turns text taken from a PDF into editable documents, and compares two PDFs' text.
 * The conversion and comparison logic is in the Rust core (`office_more.rs`); this object copies the results
 * into the editable models.
 */
object PdfConvert {
    /**
     * One paragraph per run of lines: a line joins the one before when that line is long (it wrapped) and the new line does not start a
     * list item. Hyphens at the end of a wrapped line are taken out when the word goes on in lower case. Each page after the first
     * starts on a new page.
     */
    fun toDoc(pages: List<String>): DocModel = RustDoc.model(documents.core.pdfToDoc(pages))

    /** One sheet per page with text; each line is a row and wide gaps split it into cells. Numbers stay numbers. */
    fun toWorkbook(pages: List<List<List<String>>>): Workbook = Workbook(documents.core.pdfToWorkbook(pages).map { rec ->
        Sheet(rec.name).also { s -> for (c in rec.cells) s.cells[cellKey(c.row, c.col)] = c.value }
    }.toMutableList())

    /** 1 or 2 when [t] reads as a heading, 0 when it is body text. */
    internal fun headingLevel(t: String, firstOnPage: Boolean, moreBelow: Boolean): Int =
        documents.core.pdfHeadingLevel(t, firstOnPage, moreBelow)

    /**
     * One slide per page: the first line is the title, the rest are bullets (long pages continue on another slide
     * with the same title). Speaker notes say which PDF page each slide came from.
     */
    fun toDeck(pages: List<String>): Deck =
        outlineToDeck(documents.core.pdfToDeckOutline(pages).map { BSlide(it.title, it.body, it.notes) }, BThemes[0])

    /** "1,234.50" becomes 1234.50 so it counts as a number; anything that would read as a formula is kept as text. */
    internal fun cleanCell(v: String): String = documents.core.pdfCleanCell(v)

    enum class Change { SAME, ADDED, REMOVED }
    data class DiffLine(val change: Change, val text: String, val pageA: Int, val pageB: Int)

    /**
     * Compares the two documents line by line (whitespace is normalised, empty lines ignored), with Myers' algorithm.
     * Pages are 1-based; a removed line has the page it was on in [a], an added one the page in [b].
     */
    fun compare(a: List<String>, b: List<String>): List<DiffLine> =
        documents.core.pdfCompare(a, b).map { DiffLine(Change.values()[it.change], it.text, it.pageA, it.pageB) }

    /** The edit script from [a] to [b]. Past [maxD] differences the rest is reported as removed then added (still correct, less tidy). */
    internal fun myers(a: List<String>, b: List<String>, maxD: Int = 4000): List<Change> =
        documents.core.pdfMyers(a, b, maxD).map { Change.values()[it] }

    /** A readable report: counts, then each change with its page, unchanged lines left out. */
    fun report(diff: List<DiffLine>, nameA: String, nameB: String): String = documents.core.pdfReport(
        diff.map { documents.core.DiffLineRec(it.change.ordinal, it.text, it.pageA, it.pageB) }, nameA, nameB)
}
