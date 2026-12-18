package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream
import java.io.OutputStream

/**
 * One place that knows every supported file extension. Legacy binaries (.doc/.xls/.ppt) are read-only; saving writes a modern copy.
 *
 * Every decision — detection rules, which reader/writer a format or name takes, what a zip/OLE package names
 * itself — is in the Rust core (`office_logic.rs` + `office_more.rs`). What stays here is the stream work:
 * opening the file again for each probe and handing bytes to the readers.
 */
object Formats {
    val legacy = setOf("doc", "xls", "ppt")
    fun ext(name: String): String = documents.core.formatExt(name)

    /**
     * The real format of a file ("docx", "pptx", "xlsx", "odt", "odp", "ods", "doc", "ppt", "xls", "rtf", "pdf", "csv", "md", "txt"),
     * decided from its content, with the name only as a hint. Files arrive with missing or wrong extensions (mail and chat attachments,
     * "application/octet-stream" from file managers, a .doc that is really RTF), so the bytes decide whenever they can.
     */
    fun detect(name: String, open: () -> InputStream?): String {
        val hint = documents.core.formatVariant(ext(name)) ?: ext(name)
        val head = runCatching { open()?.use { it.readUpTo(8) } }.getOrNull() ?: return hint
        val probes = documents.core.formatProbes(head)
        val zip = probes and 1 != 0
        val ole = probes and 2 != 0
        val known = probes and 4 != 0
        // Gather the probes the Rust decision needs; the rules themselves are in the Rust core.
        return documents.core.detectFormat(
            name, head,
            html = if (known) false else isHtml(open),
            zipKind = if (zip) zipKind(open) else null,
            oleKind = if (ole) oleKind(open) else null,
            flatKind = if (known) null else flatKind(open),
            binary = if (known) false else looksBinary(open),
        )
    }

    /** True when the first bytes are an HTML document (BOM and leading whitespace allowed). */
    private fun isHtml(open: () -> InputStream?): Boolean = runCatching {
        val b = open()?.use { it.readUpTo(1024) } ?: return false
        documents.core.isHtmlHead(b)
    }.getOrDefault(false)

    /** NUL bytes or many control characters in the first 4 KB (UTF-16 text with a byte-order mark is text). Empty is not binary. */
    private fun looksBinary(open: () -> InputStream?): Boolean = runCatching {
        val b = open()?.use { it.readUpTo(4096) } ?: return false
        documents.core.looksBinary(b)
    }.getOrDefault(false)

    /**
     * ODF names itself in its first entry ("mimetype"); OOXML in [Content_Types].xml. Only the first entries are read.
     * Entries are gathered one at a time and the Rust decision is asked after each, so the scan stops exactly
     * where it used to (a naming entry ends it, known or not).
     */
    private fun zipKind(open: () -> InputStream?): String? = runCatching {
        open()?.use { input ->
            java.util.zip.ZipInputStream(input).use { z ->
                val names = ArrayList<String>()
                val contents = ArrayList<String>()
                var e = z.nextEntry; var seen = 0
                while (e != null && seen++ < 40) {
                    names += e.name
                    contents += when (e.name) {
                        "mimetype" -> String(z.readBounded(200) ?: ByteArray(0))
                        "[Content_Types].xml" -> String(z.readBounded(2_000_000) ?: ByteArray(0))
                        else -> ""
                    }
                    val kind = documents.core.zipPackageKind(names, contents)
                    if (kind != null || e.name == "mimetype" || e.name == "[Content_Types].xml") return@use kind
                    e = z.nextEntry
                }
                null
            }
        }
    }.getOrNull()

    /** A flat OpenDocument file is XML that names its type in office:mimetype near the start. */
    private fun flatKind(open: () -> InputStream?): String? = runCatching { open()?.use { it.readUpTo(65_536) }?.let { FlatOdf.kind(it) } }.getOrNull()

    private fun oleKind(open: () -> InputStream?): String? = runCatching {
        val bytes = open()?.use { it.readBounded(200_000_000) } ?: return null
        val cfb = Cfb(bytes)
        // Probed in the old short-circuit order; the decision table itself is Rust.
        val names = ArrayList<String>()
        if (cfb.open("WordDocument") != null) names += "WordDocument"
        else if (cfb.open("PowerPoint Document") != null) names += "PowerPoint Document"
        else {
            if (cfb.open("Workbook") != null) names += "Workbook"
            else if (cfb.open("Book") != null) names += "Book"
        }
        documents.core.olePackageKind(names)
    }.getOrNull()

    /**
     * True when saving cannot write back to the same file: legacy binaries, macro / template / show variants, and files whose content
     * is not what their name says. Those open as an editable copy and Save writes a new modern file.
     */
    fun opensAsCopy(name: String, format: String): Boolean = documents.core.formatOpensAsCopy(name, format)

    /** Hand-written binary readers report corrupt input as index errors; turn those into one readable message. */
    inline fun <T> legacy(read: () -> T): T = try { read() } catch (e: java.io.IOException) { throw e } catch (e: RuntimeException) {
        throw java.io.IOException("This file is damaged or uses a version that isn’t supported", e)
    }

    /**
     * Text from another program as a string: UTF-8 (with or without BOM), UTF-16 when it starts with a byte-order mark (Excel's
     * "Unicode text"), and otherwise Windows-1252 when the bytes are not valid UTF-8 (Excel's CSV on Windows, old Notepad files).
     */
    fun decodeText(b: ByteArray): String = documents.core.decodeText(b)

    /** Whole-file reads are capped (the packages themselves are capped again when unzipped). */
    private fun java.io.InputStream.readBoundedOrThrow(limit: Int = 200_000_000): ByteArray =
        readBounded(limit) ?: throw java.io.IOException("This file is too large to open")

    /** Reads a document of a detected [format] (see [detect]). */
    fun readDoc(input: InputStream, format: String, rejectChanges: Boolean = false, keepChanges: Boolean = false): DocModel = input.use { i ->
        when (documents.core.readDocKind(format)) {
            0 -> Docx.read(i, rejectChanges, keepChanges)
            1 -> Odf.readOdt(i, rejectChanges)
            2 -> RustDoc.readRtf(i.readBytes())
            3 -> legacy { Legacy.readDoc(i.readBytes()) }
            4 -> RustDoc.fromHtml(decodeText(i.readBoundedOrThrow()))
            5 -> Docx.readText(i, true)
            else -> Docx.readText(i, false)
        }
    }

    fun writeDoc(doc: DocModel, name: String, os: OutputStream) {
        val plan = documents.core.writeDocPlan(name)
        // Only .docx keeps tracked changes; other formats get the text with them accepted.
        val m = if (plan.accept) doc.accepted() else doc
        when (plan.action) {
            0 -> os.write(Docx.toMarkdown(m).toByteArray())
            1 -> os.write(Docx.toPlain(m).toByteArray())
            2 -> Odf.writeOdt(m, os)
            3 -> os.write(RustDoc.writeRtf(m))
            4 -> os.write(Html.write(m, plan.title).toByteArray())
            5 -> os.write(RustDoc.toEpub(m, plan.epubTitle,
                modifiedUtc = java.time.Instant.now().toString().substringBefore('.') + "Z"))
            else -> Docx.write(m, os)
        }
    }

    /** Reads a sheet of a detected [format]: xlsx / ods / csv are decoded by the Rust core; the legacy .xls reader is still Kotlin. */
    fun readSheet(input: InputStream, format: String): Workbook = input.use { i ->
        when (documents.core.readSheetKind(format)) {
            0 -> RustCore.readCsv(decodeText(i.readBoundedOrThrow()).toByteArray(Charsets.UTF_8))
            1 -> i.readBoundedOrThrow().let { b -> RustCore.readOds(if (FlatOdf.kind(b) != null) FlatOdf.toZip(b) else b) }
            2 -> legacy { Legacy.readXls(i.readBoundedOrThrow()) }
            else -> RustCore.readXlsx(i.readBoundedOrThrow())
        }
    }

    fun writeSheet(wb: Workbook, name: String, os: OutputStream) {
        os.write(when (documents.core.writeSheetKind(name)) { 0 -> RustCore.writeCsv(wb.sheets[0]); 1 -> RustCore.writeOds(wb); else -> RustCore.writeXlsx(wb) })
    }
}
