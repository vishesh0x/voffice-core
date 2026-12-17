package `in`.visheshraghuvanshi.voffice.core

import documents.core.cleanPaper
import documents.core.detectPage
import documents.core.detectPageFrame
import documents.core.enhanceColor

/** Scanner image processing in the Rust core. Found by [Detector] through its class name, so keep the name and package. */
object RustScan : ScanBackend {
    override fun detect(rgba: ByteArray, w: Int, h: Int): FloatArray? = detectPage(rgba, w.toUInt(), h.toUInt())?.toFloatArray()

    override fun detectFrame(y: ByteArray, w: Int, h: Int, rowStride: Int, rotation: Int): FrameResult? =
        detectPageFrame(y, w.toUInt(), h.toUInt(), rowStride.toUInt(), rotation)?.let { FrameResult(it.corners?.toFloatArray(), it.width.toInt(), it.height.toInt()) }

    override fun enhanceColor(rgba: ByteArray, w: Int, h: Int): ByteArray = documents.core.enhanceColor(rgba, w.toUInt(), h.toUInt())

    override fun cleanPaper(rgba: ByteArray, w: Int, h: Int, blackAndWhite: Boolean): ByteArray = documents.core.cleanPaper(rgba, w.toUInt(), h.toUInt(), blackAndWhite)

    override fun whiteboard(rgba: ByteArray, w: Int, h: Int): ByteArray = documents.core.whiteboard(rgba, w.toUInt(), h.toUInt())

    override fun pageKind(rgba: ByteArray, w: Int, h: Int): Int = when (documents.core.pageKind(rgba, w.toUInt(), h.toUInt())) {
        documents.core.PageKind.PHOTO -> 0
        documents.core.PageKind.COLOUR -> 1
        documents.core.PageKind.TEXT -> 2
    }
}
