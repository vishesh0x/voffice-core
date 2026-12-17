package `in`.visheshraghuvanshi.voffice.office

/**
 * An encoded picture of a slide (PNG, JPEG, GIF, BMP or WebP) and its size in pixels, read from the file header. It is decoded only
 * when drawn, by the platform's renderer, at the size it is drawn. Kept encoded, the model needs no platform image type and holds
 * a few hundred KB per picture instead of a decoded bitmap.
 */
class Picture(val bytes: ByteArray, val width: Int, val height: Int) {
    companion object {
        /** Null for pictures without a readable header (EMF, WMF, SVG, TIFF...), which are not drawn. */
        fun of(bytes: ByteArray): Picture? = sizeOf(bytes)?.let { (w, h) -> Picture(bytes, w, h) }

        fun typeOf(b: ByteArray): String? = documents.core.pictureType(b)

        /** Width and height in pixels from the header, or null when the format is not one of the above or the header is damaged. */
        fun sizeOf(b: ByteArray): Pair<Int, Int>? = documents.core.pictureSize(b)?.let { it.width to it.height }
    }
}

/** A picture re-encoded by the platform. */
class Encoded(val bytes: ByteArray, val ext: String, val w: Int, val h: Int)

/** What the shared code needs from the platform's image codec. */
interface PictureCodec {
    /** Decodes any picture the platform reads and stores it as PNG (with transparency) or JPEG, at most [maxSide] pixels. */
    fun shrink(raw: ByteArray, maxSide: Int): Encoded?
}

object Pictures {
    /** Set at start-up by the platform (Android: BitmapFactory). Without it only PNG / JPEG pictures are accepted, as they are. */
    @Volatile var codec: PictureCodec? = null
}
