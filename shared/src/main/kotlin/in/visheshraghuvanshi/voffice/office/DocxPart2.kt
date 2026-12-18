package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream
import java.io.OutputStream

/**
 * Reading and writing documents as .docx (Rust codec) and as plain text / Markdown.
 * The text and Markdown logic lives in the Rust core (`rust/core/src/core_more.rs`);
 * this copies the plain records it returns into the observable [DocModel], and back.
 */
object Docx {
    /** Text files larger than this do not open (a phone could run out of memory); 40 MB is about 700,000 lines. */
    const val TEXT_LIMIT = 40_000_000
    /** Lines longer than this are cut into pieces (at a space where there is one), because one huge text field makes the editor stall. */
    const val LINE_CUT = 4_000

    /** A line of a text file as one paragraph, or as pieces of at most [LINE_CUT] characters marked [Para.joined]. */
    fun cutLongLine(line: String): List<Para> =
        documents.core.cutLongLine(line).map { piece ->
            Para(PStyle.BODY, piece.text).also { it.joined = piece.joined }
        }

    /** Words in [runs] (runs of characters between white space). */
    fun words(runs: List<Run>): Int = documents.core.docWordCount(listOf(Runs.plain(runs)))

    /** Reads a .docx/.docm/.dotx file (Rust core codec). */
    fun read(input: InputStream, rejectChanges: Boolean = false, keepChanges: Boolean = false): DocModel =
        RustDoc.readDocx(input.readBytes(), rejectChanges, keepChanges)

    /** Writes a .docx file (Rust core codec). */
    fun write(m: DocModel, out: OutputStream) { out.write(RustDoc.writeDocx(m)) }

    fun readText(input: InputStream, markdown: Boolean): DocModel {
        val bytes = input.readBounded(TEXT_LIMIT) ?: throw java.io.IOException("This file is too large to open")
        val r = documents.core.readTextDoc(Formats.decodeText(bytes), markdown)
        val paras = r.paras.map { p ->
            Para(PStyle.values()[p.style], p.runs.kotlinRuns()).also { para ->
                para.level = p.level
                para.joined = p.joined
                if (p.table.isNotEmpty()) para.table = TableData(p.table)
            }
        }
        return DocModel(paras).also { m -> m.footnotes.addAll(r.footnotes) }
    }

    /** Inline Markdown: **bold** / __bold__, *italic* / _italic_, ~~strike~~, `code` and [links](url) become formatted runs. */
    internal fun mdInline(s: String): List<Run> = documents.core.mdInline(s).kotlinRuns()

    /** The document as Markdown / plain text, through the Rust core's records. */
    private fun records(m: DocModel): List<documents.core.TextParaRec> = m.paras.map { p ->
        documents.core.TextParaRec(
            p.style.ordinal, p.runs.ffi(), p.level, p.joined, p.image != null,
            p.table?.cells?.map { it.toList() } ?: emptyList(), p.textBox?.text,
        )
    }

    fun toMarkdown(m0: DocModel): String =
        documents.core.docToMarkdown(records(m0), m0.footnotes.toList())

    fun toPlain(m0: DocModel): String =
        documents.core.docToPlain(records(m0), m0.footnotes.toList())
}
