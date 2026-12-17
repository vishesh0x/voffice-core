package `in`.visheshraghuvanshi.voffice.office

/**
 * Mail merge: a document with «Field» placeholders filled from the rows of a data file (CSV, Excel, ODS). The data's first row
 * names the fields; each later row makes one copy of the document. In .docx the placeholders are saved as MERGEFIELD fields, so
 * Word and LibreOffice see them as merge fields too.
 */
object MailMerge {
    val FIELD = Regex("«([^«»\\n]{1,64})»")
    fun mark(name: String) = "«${name.trim()}»"

    /** The field names used in the document (body, tables, header and footer), in order of first use. */
    fun fields(m: DocModel): List<String> {
        val texts = ArrayList<String>()
        texts += m.header; texts += m.footer; if (m.firstPage) { texts += m.firstHeader; texts += m.firstFooter }
        for (p in m.paras) { texts += p.text; p.table?.cells?.forEach { r -> texts.addAll(r) } }
        return documents.core.mergeFieldNames(texts)
    }

    /** The data of [sheet]: its first row as the field names, and every later non-blank row as a record. */
    fun records(sheet: Sheet): Pair<List<String>, List<Map<String, String>>> {
        val grid = (0 until sheet.rows).map { r -> (0 until sheet.cols).map { c -> sheet.shown(r, c) } }
        val rec = documents.core.mergeRecords(grid)
        return rec.names to rec.rows.map { row -> rec.names.zip(row).toMap() }
    }

    /** [text] with each «Field» replaced by the record's value (names match ignoring case and spaces at the ends); unknown fields stay. */
    fun fill(text: String, rec: Map<String, String>): String =
        documents.core.mergeFill(text, rec.keys.toList(), rec.values.toList())

    private fun fillRuns(runs: List<Run>, rec: Map<String, String>): List<Run> {
        val t = Runs.plain(runs); val f = fill(t, rec)
        if (f == t) return runs
        // Field by field from the end, so each value takes the format of its placeholder's first character.
        var out = runs
        for (mr in FIELD.findAll(t).toList().asReversed()) {
            val v = rec.entries.firstOrNull { it.key.trim().equals(mr.groupValues[1].trim(), true) }?.value ?: continue
            val fmt = Runs.formatAt(out, mr.range.first + 1)
            out = Runs.slice(out, 0, mr.range.first) + listOf(fmt.copy(text = v)) + Runs.slice(out, mr.range.last + 1, Int.MAX_VALUE)
        }
        return Runs.norm(out)
    }

    /** One copy of [m] filled from [rec]. */
    fun fillDoc(m: DocModel, rec: Map<String, String>): DocModel = merge(m, listOf(rec))

    /** A new document with one filled copy of [m] per record, each starting on a new page. */
    fun merge(m: DocModel, records: List<Map<String, String>>): DocModel {
        val snap = m.snapshot()
        val paras = ArrayList<Para>()
        for ((i, rec) in records.withIndex()) {
            snap.forEachIndexed { k, s ->
                val n = m.footnotes.size
                val runs = if (n == 0 || i == 0) s.runs else s.runs.map { r -> r.copy(text = Notes.split(r.text, n).joinToString("") { (t, k) -> if (k == 0) t else Notes.sup(k + i * n) }) }
                val p = s.copy(runs = fillRuns(runs, rec), table = s.table?.let { t -> t.copy(rows = t.rows.map { r -> r.map { fill(it, rec) } }, rich = emptyMap()) }).toPara()
                if (k == 0 && i > 0) p.pageBreak = true
                paras += p
            }
        }
        val out = DocModel(paras, m.looks)
        val one = records.singleOrNull()
        out.header = one?.let { fill(m.header, it) } ?: m.header
        out.footer = one?.let { fill(m.footer, it) } ?: m.footer
        out.firstPage = m.firstPage; out.watermark = m.watermark
        out.firstHeader = one?.let { fill(m.firstHeader, it) } ?: m.firstHeader
        out.firstFooter = one?.let { fill(m.firstFooter, it) } ?: m.firstFooter
        // Footnotes are numbered across the whole document: copy i's notes follow copy i-1's.
        for (rec in records) out.footnotes.addAll(m.footnotes.map { fill(it, rec) })
        return out
    }
}
