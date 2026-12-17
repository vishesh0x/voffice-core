package `in`.visheshraghuvanshi.voffice.core

/** Corners found in a live camera frame (0..1 in the rotated frame, 8 values TL, TR, BR, BL) plus that frame's size. */
class FrameResult(val corners: FloatArray?, val width: Int, val height: Int)

/**
 * Image processing for the scanner on raw pixels, implemented by the Rust core (src/rust/.../RustScan.kt) and used through [Detector].
 * RGBA buffers are w * h * 4 bytes in Android's ARGB_8888 memory order (R, G, B, A).
 */
interface ScanBackend {
    /** Page corners (8 values, 0..1) in an RGBA photo, or null when no page is found. */
    fun detect(rgba: ByteArray, w: Int, h: Int): FloatArray?
    fun detectFrame(y: ByteArray, w: Int, h: Int, rowStride: Int, rotation: Int): FrameResult?
    fun enhanceColor(rgba: ByteArray, w: Int, h: Int): ByteArray
    fun cleanPaper(rgba: ByteArray, w: Int, h: Int, blackAndWhite: Boolean): ByteArray
    /** Whiteboard: the board white and even, marker strokes dark and in strong colour. */
    fun whiteboard(rgba: ByteArray, w: Int, h: Int): ByteArray
    /** What the photo shows: 0 = not a page (a photo), 1 = a page with colour, 2 = dark text on plain paper. */
    fun pageKind(rgba: ByteArray, w: Int, h: Int): Int
}
