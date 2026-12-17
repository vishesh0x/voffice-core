package `in`.visheshraghuvanshi.voffice.core

import documents.core.OcrLineRec
import documents.core.ScanLook
import documents.core.scanDeskewAngle
import documents.core.scanDocx
import documents.core.scanEdit
import documents.core.scanPlainText
import documents.core.scanReceiptXlsx
import documents.core.scanTableFromImage
import documents.core.ScanPageImage
import documents.core.scanTableGrid
import documents.core.scanTableXlsxFromImage
import documents.core.scanTableXlsx
import documents.core.scanTargetPixels

/** The look of a scanned page, as the Rust core makes it (rust/core/src/imaging/edit.rs). Stored by name: do not rename entries. */
enum class ScanTone(internal val native: ScanLook) {
    ORIGINAL(ScanLook.ORIGINAL), AUTO_ENHANCE(ScanLook.AUTO_ENHANCE), MAGIC_COLOR(ScanLook.MAGIC_COLOR), CLEAN_PAPER(ScanLook.CLEAN_PAPER),
    GRAY(ScanLook.GRAY), BLACK_WHITE(ScanLook.BLACK_WHITE), WHITEBOARD(ScanLook.WHITEBOARD), LIGHTEN(ScanLook.LIGHTEN)
}

/** Sheet size of a page in a scan PDF. */
enum class ScanSheet(internal val native: documents.core.ScanSheet) {
    FIT(documents.core.ScanSheet.FIT), A4(documents.core.ScanSheet.A4), LETTER(documents.core.ScanSheet.LETTER),
    LEGAL(documents.core.ScanSheet.LEGAL), A5(documents.core.ScanSheet.A5)
}

/**
 * Every edit of one scanned page. [corners] are TL, TR, BR, BL as x0, y0, x1, y1, ... (0..1) in the picture after [rotation].
 * [brightness] and [contrast] are -1..1, [sharpness] 0..1 (0 = unchanged); [maxSide] caps the longer side of the result (0 = no cap).
 */
data class ScanSpec(
    val rotation: Int = 0,
    val corners: FloatArray = floatArrayOf(0f, 0f, 1f, 0f, 1f, 1f, 0f, 1f),
    val deskew: Boolean = false,
    val removeShadows: Boolean = false,
    val removeGlare: Boolean = false,
    val tone: ScanTone = ScanTone.ORIGINAL,
    val brightness: Float = 0f,
    val contrast: Float = 0f,
    val sharpness: Float = 0f,
    val maxSide: Int = 0,
) {
    override fun equals(other: Any?) = other is ScanSpec && rotation == other.rotation && corners.contentEquals(other.corners) && deskew == other.deskew &&
        removeShadows == other.removeShadows && removeGlare == other.removeGlare && tone == other.tone && brightness == other.brightness &&
        contrast == other.contrast && sharpness == other.sharpness && maxSide == other.maxSide
    override fun hashCode() = listOf(rotation, corners.contentHashCode(), deskew, removeShadows, removeGlare, tone, brightness, contrast, sharpness, maxSide).hashCode()
}

/** RGBA pixels (R, G, B, A; Android's ARGB_8888 memory order). */
class ScanPixels(val rgba: ByteArray, val width: Int, val height: Int)

/** One cell of a detected table grid, in page pixels. */
data class ScanTableCell(val l: Int, val t: Int, val r: Int, val b: Int)

/**
 * The ruling lines of a table detected on a page: sorted x of the vertical rules, y of the horizontal rules, the
 * cells between them in row-major order (empty when the ruling is partial or absent, as on a borderless receipt),
 * how grid-like the result is (0..1), and the tilt of the rules in degrees.
 */
data class ScanTableGrid(val xs: List<Int>, val ys: List<Int>, val cells: List<ScanTableCell>, val confidence: Float, val angleDeg: Float)

/** What a scan can be saved as, besides a PDF. */
enum class ScanExport(val extension: String, val mime: String) {
    PDF("pdf", "application/pdf"), JPEG("jpg", "image/jpeg"), PNG("png", "image/png"),
    TEXT("txt", "text/plain"), WORD("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    TABLE("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    RECEIPT("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");

    /** True when the export needs the text of the pages. */
    val needsText get() = this == TEXT || this == WORD || this == TABLE || this == RECEIPT
}

/** Scanner editing and export in the Rust core. All functions are pure and safe to call on any thread. */
object ScanTools {
    /** Turns, crops in perspective, straightens and filters one page. */
    fun edit(rgba: ByteArray, width: Int, height: Int, spec: ScanSpec): ScanPixels {
        val r = scanEdit(rgba, width.toUInt(), height.toUInt(), documents.core.ScanEdit(spec.rotation, spec.corners.toList(), spec.deskew, spec.removeShadows,
            spec.removeGlare, spec.tone.native, spec.brightness, spec.contrast, spec.sharpness, spec.maxSide.coerceAtLeast(0).toUInt()))
        return ScanPixels(r.rgba, r.width.toInt(), r.height.toInt())
    }

    /** Degrees (clockwise) that level the text on a page; 0 when there is no clear text. */
    fun deskewAngle(rgba: ByteArray, width: Int, height: Int): Float = scanDeskewAngle(rgba, width.toUInt(), height.toUInt())

    /** Width and height in pixels that fill [sheet] at [dpi] for a picture of this [aspect] (width / height). */
    fun targetPixels(sheet: ScanSheet, dpi: Int, aspect: Float): Pair<Int, Int> =
        scanTargetPixels(sheet.native, dpi.coerceAtLeast(0).toUInt(), aspect).let { it[0].toInt() to it[1].toInt() }

    /** The ruling lines of a ruled table on one page picture; empty lists on a borderless page. */
    fun tableGrid(rgba: ByteArray, width: Int, height: Int): ScanTableGrid =
        scanTableGrid(rgba, width.toUInt(), height.toUInt()).let { g ->
            ScanTableGrid(g.xs, g.ys, g.cells.map { ScanTableCell(it.l, it.t, it.r, it.b) }, g.confidence, g.angleDeg)
        }

    /**
     * The [lines] of one page as rows of cell text (empty cells kept), assigned by the ruling lines detected on
     * the page picture; falls back to guessing columns from the line boxes when there is no usable ruling.
     */
    fun tableFromImage(lines: List<OcrLine>, rgba: ByteArray, width: Int, height: Int): List<List<String>> =
        scanTableFromImage(lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) }, rgba, width.toUInt(), height.toUInt())

    private fun rec(pages: List<List<OcrLine>>) = pages.map { p -> p.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) } }

    /** The text of the pages in reading order; paragraphs apart by a blank line. */
    fun plainText(pages: List<List<OcrLine>>): String = scanPlainText(rec(pages))

    /**
     * A table workbook from pages with their pictures: lines are assigned to cells by the ruling lines detected
     * on each picture (see [tableFromImage]); a page without a picture (null) falls back to column guessing.
     */
    fun tableXlsxFromImages(pages: List<Pair<List<OcrLine>, ScanPixels?>>): ByteArray =
        scanTableXlsxFromImage(pages.map { (lines, px) ->
            ScanPageImage(lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) },
                px?.rgba ?: ByteArray(0), (px?.width ?: 0).toUInt(), (px?.height ?: 0).toUInt())
        })

    /** The bytes of a file of [kind] (TEXT, WORD, TABLE or RECEIPT) made from the text of the pages. */
    fun export(kind: ScanExport, pages: List<List<OcrLine>>): ByteArray = when (kind) {
        ScanExport.TEXT -> plainText(pages).toByteArray(Charsets.UTF_8)
        ScanExport.WORD -> scanDocx(rec(pages))
        ScanExport.TABLE -> scanTableXlsx(rec(pages))
        ScanExport.RECEIPT -> scanReceiptXlsx(rec(pages))
        else -> throw IllegalArgumentException("$kind is not made from text")
    }
}
