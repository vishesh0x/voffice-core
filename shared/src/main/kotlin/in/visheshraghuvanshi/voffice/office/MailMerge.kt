package `in`.visheshraghuvanshi.voffice.office

/**
 * Mail merge: a document with «Field» placeholders filled from the rows of a data file (CSV, Excel, ODS). The data's first row
 * names the fields; each later row makes one copy of the document. In .docx the placeholders are saved as MERGEFIELD fields, so
 * Word and LibreOffice see them as merge fields too.
 *
 * The merge logic is in the Rust core (`office_logic.rs` + `office_more.rs`); gathering a sheet's shown values
 * (which may calculate formulas) stays here. [FIELD] stays as the public definition of a placeholder.
 */
object MailMerge {
    val FIELD = Regex("«([^«»\\n]{1,64})»")
    fun mark(name: String): String = documents.core.mergeMark(name)

    /** The field names used in the document (body, tables, header and footer), in order of first use. */
    fun fields(m: DocModel): List<String> = documents.core.mergeDocFieldNames(RustDoc.data(m))

    /** The data of [sheet]: its first row as the field names, and every later non-blank row as a record. */
    fun records(sheet: Sheet): Pair<List<String>, List<Map<String, String>>> {
        val grid = (0 until sheet.rows).map { r -> (0 until sheet.cols).map { c -> sheet.shown(r, c) } }
        val rec = documents.core.mergeRecords(grid)
        return rec.names to rec.rows.map { row -> rec.names.zip(row).toMap() }
    }

    /** [text] with each «Field» replaced by the record's value (names match ignoring case and spaces at the ends); unknown fields stay. */
    fun fill(text: String, rec: Map<String, String>): String =
        documents.core.mergeFill(text, rec.keys.toList(), rec.values.toList())

    /** One copy of [m] filled from [rec]. */
    fun fillDoc(m: DocModel, rec: Map<String, String>): DocModel = merge(m, listOf(rec))

    /** A new document with one filled copy of [m] per record, each starting on a new page. */
    fun merge(m: DocModel, records: List<Map<String, String>>): DocModel = RustDoc.model(documents.core.mergeDoc(
        RustDoc.data(m), records.map { it.keys.toList() }, records.map { it.values.toList() }))
}
