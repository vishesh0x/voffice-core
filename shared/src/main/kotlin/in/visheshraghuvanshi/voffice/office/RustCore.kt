package `in`.visheshraghuvanshi.voffice.office

import documents.core.CellEntry
import documents.core.CellFormat
import documents.core.ChartInfo
import documents.core.FilterColorColumn
import documents.core.FilterColumn
import documents.core.FilterRec
import documents.core.NameRec
import documents.core.OutlineEntryRec
import documents.core.RowHeightRec
import documents.core.SheetCommentRec
import documents.core.SparklineRec
import documents.core.CoreException
import documents.core.SheetEngine
import documents.core.coreVersion
import java.io.IOException

/**
 * Glue to the Rust spreadsheet core (rust/core/src/{sheet,xlsx,ods,csv}.rs). The XLSX, ODS and CSV codecs run natively: a file is read
 * into native [SheetEngine]s and copied into the Compose-observable [Sheet] model the screens edit; saving copies the model back into
 * engines and lets Rust write the package. Formulas are calculated by the Rust workbook engine too (see [SheetCalc]).
 */
object RustCore {
    /** Version string of the loaded native library (throws if it did not load). */
    fun version(): String = coreVersion()

    // ---------------------------------------------------------------- model <-> engine

    private fun CellFmt.native() = CellFormat(bold, italic, align, num, fill, underline, color, valign, wrap, shrink, rotation, unlocked,
        borderLeft.style, borderLeft.color, borderRight.style, borderRight.color,
        borderTop.style, borderTop.color, borderBottom.style, borderBottom.color, numFmt)
    private fun CellFormat.kotlin() = CellFmt(bold, italic, align, num, fill, underline, color, valign, wrap, shrink, rotation, unlocked,
        BorderFmt(borderLeftStyle, borderLeftColor), BorderFmt(borderRightStyle, borderRightColor),
        BorderFmt(borderTopStyle, borderTopColor), BorderFmt(borderBottomStyle, borderBottomColor), numFmt)
    private fun ChartSpec.native() = ChartInfo(type, r1.toUInt(), c1.toUInt(), r2.toUInt(), c2.toUInt(), header, title)
    private fun ChartInfo.kotlin() = ChartSpec(kind, r1.toInt(), c1.toInt(), r2.toInt(), c2.toInt(), header, title)

    /**
     * A native engine holding [sheet]'s cells, formats, charts, name and every other piece of sheet state
     * (hidden/tab/protected/gridlines, hidden rows/columns, heights, outlines, notes, sparklines, filter, rules),
     * plus the workbook [names] when given. The caller owns it and must [SheetEngine.close] it.
     */
    fun engineFor(sheet: Sheet, names: Map<String, String> = sheet.book?.names ?: emptyMap()): SheetEngine {
        val e = SheetEngine()
        try {
            // load() replaces the whole native sheet (name, formats and charts included), so it must come first.
            e.load(sheet.cells.map { (k, v) -> CellEntry((k shr 20).toUInt(), (k and 0xFFFFF).toUInt(), v) })
            e.setName(sheet.name)
            for ((k, f) in sheet.fmts) e.setFormat((k shr 20).toUInt(), (k and 0xFFFFF).toUInt(), f.native())
            for (c in sheet.charts) e.addChart(c.native())
            for ((c, w) in sheet.colWidths) e.setColWidth(c.toUInt(), w)
            e.setFreeze(sheet.freezeRows.toUInt(), sheet.freezeCols.toUInt())
            e.setCond(sheet.cond.map { c -> documents.core.CondRec(c.r1.toUInt(), c.c1.toUInt(), c.r2.toUInt(), c.c2.toUInt(), c.op.toUByte(), c.v1, c.v2, c.fill.toUInt(), c.color.toUInt(), c.bold, c.kind.toUByte(), c.color2.toUInt(), c.color3.toUInt()) })
            e.setValidations(sheet.validations.map { v -> documents.core.ValidationRec(v.r1.toUInt(), v.c1.toUInt(), v.r2.toUInt(), v.c2.toUInt(), v.kind.toUByte(), v.op.toUByte(), v.v1, v.v2, v.items, v.allowBlank, v.errorTitle, v.error) })
            e.setMerges(sheet.merges.map { m -> listOf(m.r1, m.c1, m.r2, m.c2).map { it.toUInt() } })
            e.setFilter(sheet.filter?.let { f -> FilterRec(f.row.toUInt(), f.c1.toUInt(), f.c2.toUInt(),
                f.cols.map { (c, v) -> FilterColumn(c.toUInt(), v.toList()) },
                f.colorCols.map { cc -> FilterColorColumn(cc.col.toUInt(), cc.color.toUInt(), cc.font) }) })
            e.setHidden(sheet.hidden); e.setTabColor(sheet.tabColor); e.setProtected(sheet.sheetProtected); e.setHideGridlines(!sheet.showGridlines)
            e.setHiddenRows(sheet.hiddenRows.map { it.toUInt() }); e.setHiddenCols(sheet.hiddenCols.map { it.toUInt() })
            e.setRowHeights(sheet.rowHeights.map { (r, h) -> RowHeightRec(r.toUInt(), h) })
            e.setRowOutline(sheet.rowOutline.map { (r, l) -> OutlineEntryRec(r.toUInt(), l.toUByte()) })
            e.setColOutline(sheet.colOutline.map { (c, l) -> OutlineEntryRec(c.toUInt(), l.toUByte()) })
            e.setComments(sheet.comments.map { (k, v) -> SheetCommentRec((k shr 20).toUInt(), (k and 0xFFFFF).toUInt(), v) })
            e.setSparklines(sheet.sparklines.map { sp -> SparklineRec(sp.r.toUInt(), sp.c.toUInt(), sp.kind.toUByte(), sp.r1.toUInt(), sp.c1.toUInt(), sp.r2.toUInt(), sp.c2.toUInt(), sp.color.toUInt(), sp.markers) })
            e.setNames(names.map { (n, f) -> NameRec(n, f) })
        } catch (t: Throwable) { e.close(); throw t }
        return e
    }

    /** Copies a native engine into a new Kotlin [Sheet]. Does not close [e]. */
    fun sheetOf(e: SheetEngine): Sheet = Sheet(e.name().ifBlank { "Sheet1" }).also { fill(e, it) }   // CSV has no sheet names

    /** Replaces everything in [s] but its name with the contents of [e] (after an edit done in Rust). Does not close [e]. */
    fun copyInto(e: SheetEngine, s: Sheet) {
        s.cells.clear(); s.fmts.clear(); s.charts.clear(); s.colWidths.clear(); s.cond.clear(); s.validations.clear(); s.merges.clear()
        s.comments.clear(); s.hiddenRows.clear(); s.hiddenCols.clear()
        s.rowHeights.clear(); s.rowOutline.clear(); s.colOutline.clear(); s.sparklines.clear()
        fill(e, s)
    }

    private fun fill(e: SheetEngine, s: Sheet) {
        for (c in e.entries()) s.cells[cellKey(c.row.toInt(), c.col.toInt())] = c.raw
        s.calc.all()
        for (f in e.formats()) s.setFmt(f.row.toInt(), f.col.toInt(), f.format.kotlin())
        for (c in e.charts()) s.charts += c.kotlin()
        for (w in e.colWidths()) s.colWidths[w.col.toInt()] = w.width
        s.filter = e.filter()?.let { f -> AutoFilter(f.row.toInt(), f.c1.toInt(), f.c2.toInt(),
            f.cols.associate { it.col.toInt() to it.values.toSet() },
            f.colorCols.map { cc -> FilterColorCol(cc.col.toInt(), cc.color.toInt(), cc.font) }) }
        for (c in e.cond()) s.cond += CondRule(c.r1.toInt(), c.c1.toInt(), c.r2.toInt(), c.c2.toInt(), c.op.toInt(), c.v1, c.v2, c.fill.toInt(), c.color.toInt(), c.bold, c.kind.toInt(), c.color2.toInt(), c.color3.toInt())
        for (v in e.validations()) s.validations += Validation(v.r1.toInt(), v.c1.toInt(), v.r2.toInt(), v.c2.toInt(), v.kind.toInt(), if (v.kind.toInt() == Validation.LIST) CondRule.BETWEEN else v.op.toInt(), v.v1, v.v2, v.items, v.allowBlank, v.errorTitle, v.error)
        for (m in e.merges()) if (m.size == 4) s.merges += Merge(m[0].toInt(), m[1].toInt(), m[2].toInt(), m[3].toInt())
        e.freeze().let { f -> s.freezeRows = f.getOrElse(0) { 0u }.toInt(); s.freezeCols = f.getOrElse(1) { 0u }.toInt() }
        s.hidden = e.hidden(); s.tabColor = e.tabColor(); s.sheetProtected = e.isProtected(); s.showGridlines = !e.hideGridlines()
        for (r in e.hiddenRows()) s.hiddenRows += r.toInt()
        for (c in e.hiddenCols()) s.hiddenCols += c.toInt()
        for (h in e.rowHeights()) s.rowHeights[h.row.toInt()] = h.height
        for (o in e.rowOutline()) s.rowOutline[o.index.toInt()] = o.level.toInt()
        for (o in e.colOutline()) s.colOutline[o.index.toInt()] = o.level.toInt()
        for (c in e.comments()) if (c.text.isNotEmpty()) s.comments[cellKey(c.row.toInt(), c.col.toInt())] = c.text
        for (sp in e.sparklines()) s.sparklines += SparklineSpec(sp.r.toInt(), sp.c.toInt(), sp.kind.toInt(), sp.r1.toInt(), sp.c1.toInt(), sp.r2.toInt(), sp.c2.toInt(), sp.color.toInt(), sp.markers)
    }

    private inline fun <T> engines(wb: Workbook, block: (List<SheetEngine>) -> T): T {
        val list = ArrayList<SheetEngine>(wb.sheets.size)
        try { wb.sheets.forEach { list += engineFor(it, wb.names) }; return block(list) } finally { list.forEach { it.close() } }
    }

    private fun workbookOf(list: List<SheetEngine>): Workbook = try {
        // Workbook names ride on every sheet engine (the same list); read them back from the first.
        val names = list.firstOrNull()?.names().orEmpty()
        Workbook(list.map(::sheetOf).toMutableList().ifEmpty { mutableListOf(Sheet("Sheet1")) }).also { wb ->
            for (n in names) wb.names[n.name] = n.formula
        }
    } finally { list.forEach { it.close() } }

    /** Native errors become IOExceptions, which the screens already report as "can't open / can't save". */
    private inline fun <T> native(block: () -> T): T = try { block() } catch (e: CoreException) { throw IOException(e.message ?: "Invalid file", e) }

    // ---------------------------------------------------------------- codecs
    // The FFI functions are called fully qualified: they share names with these members, and an unqualified readXlsx(bytes) would
    // resolve to the member itself and recurse.

    fun readXlsx(bytes: ByteArray): Workbook = native { workbookOf(documents.core.readXlsx(bytes)) }
    fun writeXlsx(wb: Workbook): ByteArray = native { engines(wb) { documents.core.writeXlsx(it) } }

    fun readOds(bytes: ByteArray): Workbook = native { workbookOf(documents.core.readOds(bytes)) }
    fun writeOds(wb: Workbook): ByteArray = native { engines(wb) { documents.core.writeOds(it) } }

    /** CSV text (UTF-8, optional BOM; the delimiter is detected). */
    fun readCsv(bytes: ByteArray): Workbook = native { workbookOf(listOf(documents.core.readCsv(String(bytes, Charsets.UTF_8)))) }
    /** The displayed values of [sheet] as CSV. */
    fun writeCsv(sheet: Sheet): ByteArray = native { engineFor(sheet).use { it.toCsv().toByteArray(Charsets.UTF_8) } }
}
