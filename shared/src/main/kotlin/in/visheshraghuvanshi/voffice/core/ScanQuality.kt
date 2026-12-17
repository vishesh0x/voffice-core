package `in`.visheshraghuvanshi.voffice.core

import documents.core.scanQualityIndex

/**
 * How much detail a scan keeps. [exportSide] is the longest side (pixels) a page is decoded at when the PDF is written, [jpeg] the JPEG quality
 * of the pages inside it, and [capture] how the camera is asked for its photo.
 */
enum class ScanQuality(val exportSide: Int, val jpeg: Float, val capture: Capture) {
    STANDARD(2200, 0.85f, Capture.ABOUT_12_MP),
    HIGH(3200, 0.92f, Capture.LARGEST),
    MAXIMUM(4096, 0.95f, Capture.FULL_SENSOR);

    enum class Capture { ABOUT_12_MP, LARGEST, FULL_SENSOR }

    companion object {
        fun of(i: Int): ScanQuality = entries[scanQualityIndex(i)]
    }
}
