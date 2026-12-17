package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream
import java.io.OutputStream

/** One place that knows every supported file extension. Legacy binaries (.doc/.xls/.ppt) are read-only; saving writes a modern copy. */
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
        fun starts(vararg b: Int) = head.size >= b.size && b.indices.all { head[it] == b[it].toByte() }
        val zip = starts(0x50, 0x4B, 0x03, 0x04)
        val ole = starts(0xD0, 0xCF, 0x11, 0xE0)
        val known = zip || ole || starts(0x25, 0x50, 0x44, 0x46) || starts(0x7B, 0x5C, 0x72, 0x74, 0x66)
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

    /** ODF names itself in its first entry ("mimetype"); OOXML in [Content_Types].xml. Only the first entries are read. */
    private fun zipKind(open: () -> InputStream?): String? = runCatching {
        open()?.use { input ->
            java.util.zip.ZipInputStream(input).use { z ->
                var e = z.nextEntry; var seen = 0
                while (e != null && seen++ < 40) {
                    when {
                        e.name == "mimetype" -> {
                            val m = String(z.readBounded(200) ?: ByteArray(0))
                            return@use when { m.contains("opendocument.text") -> "odt"; m.contains("opendocument.presentation") -> "odp"; m.contains("opendocument.spreadsheet") -> "ods"; else -> null }
                        }
                        e.name == "[Content_Types].xml" -> {
                            val m = String(z.readBounded(2_000_000) ?: ByteArray(0))
                            return@use when { m.contains("wordprocessingml") || m.contains("ms-word.") -> "docx"; m.contains("presentationml") || m.contains("ms-powerpoint.") -> "pptx"
                                m.contains("spreadsheetml") || m.contains("ms-excel.") -> "xlsx"; else -> null }
                        }
                        e.name.startsWith("word/") -> return@use "docx"
                        e.name.startsWith("ppt/") -> return@use "pptx"
                        e.name.startsWith("xl/") -> return@use "xlsx"
                    }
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
        when { cfb.open("WordDocument") != null -> "doc"; cfb.open("PowerPoint Document") != null -> "ppt"; cfb.open("Workbook") != null || cfb.open("Book") != null -> "xls"; else -> null }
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
        when (format) {
            "docx" -> Docx.read(i, rejectChanges, keepChanges)
            "odt" -> Odf.readOdt(i, rejectChanges)
            "rtf" -> RustDoc.readRtf(i.readBytes())
            "doc" -> legacy { Legacy.readDoc(i.readBytes()) }
            "html" -> RustDoc.fromHtml(decodeText(i.readBoundedOrThrow()))
            "md" -> Docx.readText(i, true)
            else -> Docx.readText(i, false)
        }
    }

    fun writeDoc(doc: DocModel, name: String, os: OutputStream) {
        // Only .docx keeps tracked changes; other formats get the text with them accepted.
        val m = if (ext(name) in setOf("docx", "")) doc else doc.accepted()
        when (ext(name)) {
            "md" -> os.write(Docx.toMarkdown(m).toByteArray())
            "txt" -> os.write(Docx.toPlain(m).toByteArray())
            "odt" -> Odf.writeOdt(m, os)
            "rtf" -> os.write(RustDoc.writeRtf(m))
            "html", "htm", "xhtml" -> os.write(Html.write(m, name.substringBeforeLast('.')).toByteArray())
            "epub" -> os.write(RustDoc.toEpub(m, name.substringBeforeLast('.').ifBlank { "Document" },
                modifiedUtc = java.time.Instant.now().toString().substringBefore('.') + "Z"))
            else -> Docx.write(m, os)
        }
    }

    /** Reads a sheet of a detected [format]: xlsx / ods / csv are decoded by the Rust core; the legacy .xls reader is still Kotlin. */
    fun readSheet(input: InputStream, format: String): Workbook = input.use { i ->
        when (format) {
            "csv" -> RustCore.readCsv(decodeText(i.readBoundedOrThrow()).toByteArray(Charsets.UTF_8))
            "ods" -> i.readBoundedOrThrow().let { b -> RustCore.readOds(if (FlatOdf.kind(b) != null) FlatOdf.toZip(b) else b) }
            "xls" -> legacy { Legacy.readXls(i.readBoundedOrThrow()) }
            else -> RustCore.readXlsx(i.readBoundedOrThrow())
        }
    }

    fun writeSheet(wb: Workbook, name: String, os: OutputStream) {
        os.write(when (ext(name)) { "csv" -> RustCore.writeCsv(wb.sheets[0]); "ods" -> RustCore.writeOds(wb); else -> RustCore.writeXlsx(wb) })
    }
}
