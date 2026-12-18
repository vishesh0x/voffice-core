package `in`.visheshraghuvanshi.voffice.office

import documents.core.CoreException
import java.io.IOException

/** Minimal OLE2 / Compound File reader (enough to pull streams out of .doc / .xls / .ppt), in the Rust core. */
class Cfb(bytes: ByteArray) {
    private val inner = try {
        documents.core.LegacyCfb(bytes)
    } catch (e: CoreException) {
        throw IOException(e.message, e)
    }

    fun open(name: String): ByteArray? = inner.open(name)
}

/**
 * Read-only extraction from legacy binary formats: text, values, formulas (.xls) and bold/italic/underline (.doc).
 * The readers live in the Rust core (`rust/core/src/legacy.rs`); this keeps the Kotlin API and model types.
 */
object Legacy {
    fun readDoc(bytes: ByteArray): DocModel = try {
        RustDoc.model(documents.core.readLegacyDoc(bytes))
    } catch (e: CoreException) {
        throw IOException(e.message, e)
    }

    internal fun decodeXlsFormula(b: ByteArray, start: Int, cce: Int): String? =
        documents.core.decodeXlsFormula(b, start, cce)

    internal fun xlsNumCode(id: Int, code: String?): Int = documents.core.xlsNumCode(id, code)

    fun readXls(bytes: ByteArray): Workbook {
        val engines = try {
            documents.core.readLegacyXls(bytes)
        } catch (e: CoreException) {
            throw IOException(e.message, e)
        }
        try {
            return Workbook(engines.map { RustCore.sheetOf(it) }.toMutableList())
        } finally {
            engines.forEach { it.close() }
        }
    }

    fun readPpt(bytes: ByteArray): List<BSlide> = try {
        documents.core.readLegacyPptOutline(bytes).map { BSlide(it.title, it.body) }
    } catch (e: CoreException) {
        throw IOException(e.message, e)
    }
}
