package `in`.visheshraghuvanshi.voffice.office

import documents.core.CoreException
import documents.core.DocBookmark
import documents.core.DocCellPara
import documents.core.DocCellSpan
import documents.core.DocCellValue
import documents.core.DocSection
import documents.core.DocTextBox
import documents.core.DocData
import documents.core.DocIdLook
import documents.core.DocPage
import documents.core.DocRichCell
import documents.core.DocStyleLook
import java.io.IOException
import documents.core.DocComment as NComment
import documents.core.DocImage as NImage
import documents.core.DocLook as NLook
import documents.core.DocPara as NPara
import documents.core.DocRun as NRun
import documents.core.DocTable as NTable

/**
 * Glue to the Rust document codecs (rust/core/src/doc). A file is read by Rust into plain records and copied into the
 * Compose-observable [DocModel] the editor changes; saving copies the model back and lets Rust write the file.
 *
 * Pictures come from Rust as the file holds them; [ImageBlock.from] keeps PNG / JPEG and re-encodes the rest on the platform.
 * A picture the platform cannot read is left out, as the Kotlin readers did.
 */
object RustDoc {
    private val styles = PStyle.values()

    private fun NRun.kotlin() = Run(text, b, i, u, size, color, font, strike, hl, va, link, rev, uStyle, spacing, smallCaps)
    private fun Run.native() = NRun(text, b, i, u, size, color, font, strike, hl, va, link, rev, uStyle, spacing, smallCaps)
    private fun NLook.kotlin() = Look(font, sizePt, color, bold, italic, before, after, line, align, ruleBelow, contextual)
    private fun Look.native() = NLook(font, sizePt, color, bold, italic, before, after, line, align, ruleBelow, contextual)
    private fun ImageBlock.native() = NImage(bytes, ext, wPx, hPx, frac, cropL, cropT, cropR, cropB, rotation, wrap)
    private fun style(i: UByte) = styles.getOrElse(i.toInt()) { PStyle.BODY }

    /** A paragraph, or null when it is a picture the platform cannot read. */
    private fun para(s: UByte, id: String?, rs: List<NRun>, align: Int, im: NImage?, table: NTable?, before: Float?, after: Float?, line: Float?,
                     indent: Float, first: Float, pageBreak: Boolean, level: Int, joined: Boolean, dropCap: Boolean = false, sectionBreak: Boolean = false, textBox: DocTextBox? = null): Para? {
        val p = Para(style(s), rs.map { it.kotlin() })
        p.styleId = id; p.align = align; p.before = before; p.after = after; p.line = line; p.indent = indent; p.firstLine = first
        p.pageBreak = pageBreak; p.level = level; p.joined = joined; p.dropCap = dropCap; p.sectionBreak = sectionBreak
        if (textBox != null) p.textBox = TextBoxBlock(textBox.text, textBox.shape, textBox.fill)
        if (im != null) p.image = ImageBlock.from(im.bytes, im.frac)?.also { it.cropL = im.cropL; it.cropT = im.cropT; it.cropR = im.cropR; it.cropB = im.cropB; it.rotation = im.rotation; it.wrap = im.wrap } ?: return null
        if (table != null) p.table = TableData(table.rows, table.borders, table.widths.ifEmpty { null }).also { t ->
            for (sp in table.spans) t.spans[TableData.richKey(sp.row.toInt(), sp.col.toInt())] = sp.rowSpan.toInt() to sp.colSpan.toInt()
            for (v in table.shading) t.shading[TableData.richKey(v.row.toInt(), v.col.toInt())] = v.value
            for (v in table.textDir) t.textDir[TableData.richKey(v.row.toInt(), v.col.toInt())] = v.value
            t.cellPad = table.cellPad; t.borderStyle = table.borderStyle; t.repeatHeader = table.repeatHeader
            for (c in table.rich) t.rich[TableData.richKey(c.row.toInt(), c.col.toInt())] = c.paras.mapNotNull { cp ->
                para(cp.style, cp.styleId, cp.runs, cp.align, cp.image, null, cp.before, cp.after, cp.line, cp.indent, cp.firstLine, cp.pageBreak, cp.level, false)
            }
        }
        return p
    }

    /**
     * [trimEnd]: drop empty paragraphs at the end again once pictures the platform cannot read are left out (the RTF reader
     * does this for its own result).
     */
    fun model(d: DocData, trimEnd: Boolean = false): DocModel {
        val n = d.paras.size
        val got = arrayOfNulls<Para>(n)
        for ((k, p) in d.paras.withIndex()) if (!p.standIn)
            got[k] = para(p.style, p.styleId, p.runs, p.align, p.image, p.table, p.before, p.after, p.line, p.indent, p.firstLine, p.pageBreak, p.level, p.joined, p.dropCap, p.sectionBreak, p.textBox)
        // Which stand-ins stay, which page breaks they take over and what the end trim drops is
        // decided in the Rust core (core_more.rs); making the paragraphs stays here, because a
        // picture the platform cannot read is only known here.
        val plan = documents.core.rustDocPlan(
            d.paras.map { it.standIn },
            d.paras.map { it.image != null },
            got.map { it != null },
            d.paras.map { it.pageBreak },
            d.paras.mapIndexed { k, p -> if (p.standIn) p.runs.all { it.text.isEmpty() } else got[k]?.text?.isEmpty() ?: true },
            d.paras.mapIndexed { k, p -> if (p.standIn) false else got[k]?.isBlock ?: false },
            d.paras.mapIndexed { k, p -> if (p.standIn) false else got[k]?.let { it.image != null || it.table != null } ?: false },
            trimEnd,
        )
        for ((k, p) in d.paras.withIndex()) {
            if (!p.standIn || !plan.keep[k]) continue
            got[k] = para(p.style, p.styleId, p.runs, p.align, null, null, p.before, p.after, p.line, p.indent, p.firstLine, p.pageBreak, p.level, p.joined)
        }
        for (k in 0 until n) if (plan.clearBreak[k]) got[k]?.pageBreak = false
        val paras = ArrayList<Para>(n)
        val at = IntArray(n) { -1 }   // index of each read paragraph in the model (pictures left out shift the rest)
        for (k in 0 until n) { if (!plan.keep[k]) continue; val q = got[k] ?: continue; at[k] = paras.size; paras += q }
        val pg = d.page
        val looks = DocLooks(d.byStyle.associateTo(LinkedHashMap()) { style(it.style) to it.look.kotlin() },
            d.byId.associateTo(LinkedHashMap()) { it.id to it.look.kotlin() }, PageSetup(pg.w, pg.h, pg.left, pg.right, pg.top, pg.bottom, pg.cols, pg.colGap, pg.lineNumbers))
        val m = DocModel(paras, looks)
        m.header = d.header; m.footer = d.footer; m.firstPage = d.firstPage; m.firstHeader = d.firstHeader; m.firstFooter = d.firstFooter
        m.watermark = d.watermark; m.trackedChanges = d.trackedChanges; m.revAuthor = d.revAuthor; m.footnotes.addAll(d.footnotes)
        for (b in d.bookmarks) m.bookmarks += Bookmark(b.name, b.para?.toInt()?.let { at.getOrNull(it) }?.let { m.paras.getOrNull(it) })
        for (sec in d.sections) m.sections += SectionProps(sec.header, sec.footer)
        for (c in d.comments) m.comments += Comment(c.author, c.date, c.text, c.para?.toInt()?.let { at.getOrNull(it) }?.let { m.paras.getOrNull(it) }, c.quote)
        return m
    }

    private fun Para.cell() = DocCellPara(style.ordinal.toUByte(), styleId, runs.map { it.native() }, align, image?.native(), before, after, line, indent, firstLine, pageBreak, level)

    fun data(m: DocModel): DocData {
        val paras = m.paras.map { p ->
            val t = p.table?.let { t ->
                NTable(t.cells.map { it.toList() }, t.borders, t.widths.toList(),
                    t.rich.entries.sortedBy { it.key }.map { (k, ps) -> DocRichCell((k shr 16).toUInt(), (k and 0xFFFF).toUInt(), ps.map { it.cell() }) },
                    t.spans.entries.sortedBy { it.key }.map { (k, v) -> DocCellSpan((k shr 16).toUInt(), (k and 0xFFFF).toUInt(), v.first.toUInt(), v.second.toUInt()) },
                    t.shading.entries.sortedBy { it.key }.map { (k, v) -> DocCellValue((k shr 16).toUInt(), (k and 0xFFFF).toUInt(), v) },
                    t.textDir.entries.sortedBy { it.key }.map { (k, v) -> DocCellValue((k shr 16).toUInt(), (k and 0xFFFF).toUInt(), v) },
                    t.cellPad, t.borderStyle, t.repeatHeader)
            }
            NPara(p.style.ordinal.toUByte(), p.styleId, p.runs.map { it.native() }, p.align, p.image?.native(), t, p.before, p.after, p.line, p.indent, p.firstLine, p.pageBreak, p.level, p.joined, false, p.dropCap, p.sectionBreak, p.textBox?.let { DocTextBox(it.text, it.shape, it.fill) })
        }
        val lk = m.looks; val pg = lk.page
        return DocData(paras, lk.byStyle.map { (s, l) -> DocStyleLook(s.ordinal.toUByte(), l.native()) }, lk.byId.map { (id, l) -> DocIdLook(id, l.native()) },
            DocPage(pg.wPt, pg.hPt, pg.left, pg.right, pg.top, pg.bottom, pg.cols, pg.colGap, pg.lineNumbers), m.header, m.footer, m.firstPage, m.firstHeader, m.firstFooter,
            m.watermark, m.comments.map { c -> NComment(c.author, c.date, c.text, m.paras.indexOfFirst { it === c.para }.takeIf { it >= 0 }?.toUInt(), c.quote) },
            m.trackedChanges, m.revAuthor, m.footnotes.toList(),
            m.bookmarks.map { b -> DocBookmark(b.name, m.paras.indexOfFirst { it === b.para }.takeIf { it >= 0 }?.toUInt()) },
            m.sections.map { DocSection(it.header, it.footer) })
    }

    private inline fun <T> io(f: () -> T): T = try { f() } catch (e: CoreException) { throw IOException(e.message, e) }

    fun readRtf(bytes: ByteArray): DocModel = io { model(documents.core.readRtf(bytes), trimEnd = true) }
    fun readDocx(bytes: ByteArray, rejectChanges: Boolean = false, keepChanges: Boolean = false): DocModel =
        io { model(documents.core.readDocx(bytes, rejectChanges, keepChanges)) }
    fun writeDocx(m: DocModel): ByteArray = documents.core.writeDocx(data(m))
    fun readOdt(bytes: ByteArray, rejectChanges: Boolean = false): DocModel = io { model(documents.core.readOdt(bytes, rejectChanges)) }
    fun writeOdt(m: DocModel): ByteArray = documents.core.writeOdt(data(m))
    fun writeRtf(m: DocModel): ByteArray = documents.core.writeRtf(data(m))

    /** The document as one HTML page (pictures inline), written by the Rust core. */
    fun toHtml(m: DocModel, xhtml: Boolean = false): String = documents.core.docToHtml(data(m.accepted()), xhtml)

    /** Reads an HTML page (headings, paragraphs, lists, tables, data-URL pictures, links, inline formats). */
    fun fromHtml(html: String): DocModel = model(documents.core.docFromHtml(html))

    /** The document as an EPUB 3 book (chapters at each Heading 1). [modifiedUtc] is "YYYY-MM-DDThh:mm:ssZ". */
    fun toEpub(m: DocModel, title: String, language: String = "en", id: String = "urn:uuid:voffice", modifiedUtc: String): ByteArray =
        io { documents.core.docToEpub(data(m.accepted()), title, language, id, modifiedUtc) }

    /** One possible grammar/typing problem; [start]/[end] are UTF-16 offsets in the checked text. */
    data class GrammarIssue(val start: Int, val end: Int, val rule: String, val message: String, val suggestions: List<String>)

    /** Grammar and typing checks for one paragraph's text (Rust core; language-independent checks for unknown languages). */
    fun grammar(text: String, language: String = "en"): List<GrammarIssue> =
        documents.core.grammarCheck(text, language).map { GrammarIssue(it.start.toInt(), it.end.toInt(), it.rule, it.message, it.suggestions) }

    /** Offline thesaurus (Rust core): synonyms for [word] in its case pattern, empty when unknown. */
    fun synonyms(word: String): List<String> = documents.core.synonyms(word)

    /** The result of [compare]: [doc] is the revised document with differences as tracked changes. */
    data class Comparison(val doc: DocModel, val insertions: Int, val deletions: Int, val changedParagraphs: Int)

    /** Compares two documents; accept/reject the marked changes in the result as usual. */
    fun compare(original: DocModel, revised: DocModel, author: String = "Author"): Comparison {
        val r = documents.core.docCompare(data(original.accepted()), data(revised.accepted()), author)
        return Comparison(model(r.doc), r.insertions.toInt(), r.deletions.toInt(), r.changedParagraphs.toInt())
    }

    /** An equation written in LaTeX as plain Unicode text ("x² + y² = r²"), MathML, or Office Math for .docx. */
    fun equationText(latex: String): String = documents.core.equationText(latex)
    fun equationMathml(latex: String): String = documents.core.equationToMathml(latex)
    fun equationOmml(latex: String): String = documents.core.equationToOmml(latex)
    fun equationFromOmml(xml: String): String = documents.core.equationFromOmml(xml)
}
