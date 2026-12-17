package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import documents.core.SlideFill
import documents.core.SlideShapeStyle
import documents.core.SlideTheme
import documents.core.SlideRect
import documents.core.slideApplyThemeXml
import documents.core.slideBgXml
import documents.core.slideFontScale
import documents.core.slideRescale
import documents.core.slideSldSzXml
import documents.core.slideThemeFromXml
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * One paragraph of slide text. [align]: -1 follow the shape (centred when [SShape.center]), 0 left, 1 centre, 2 right.
 * [level] is the outline level (indent); [bulletChar] is drawn when [bullet] ("1." style numbers are given as text).
 */
class SLine(val text: String, val sizePt: Float, val bold: Boolean = false, val bullet: Boolean = false, val color: Int? = null, val ref: Node? = null,
            val italic: Boolean = false, val align: Int = -1, val level: Int = 0, val bulletChar: String = "•", val underline: Boolean = false,
            /** A list number drawn before the text ("1. "): part of [text] for drawing, not of the words that editing changes. */
            val prefix: String = "",
            /** The font family named in the file (null: the theme's), and the line spacing as a multiple of single. */
            val font: String? = null, val spacing: Float = 1f) {
    /** The words themselves, without a list number. */
    val words: String get() = text.removePrefix(prefix)
    val numbered: Boolean get() = prefix.isNotEmpty()
}
/** A chart drawn from the values cached in the file. [kind]: 0 column, 1 bar (horizontal), 2 line, 3 pie. */
class SChart(val kind: Int, val categories: List<String>, val series: List<Pair<String, List<Double>>>, val title: String = "")
/** Kinds of embedded media on a slide ([SMedia.kind]). */
object MediaKinds { const val AUDIO = 0; const val VIDEO = 1 }
/**
 * Audio or video embedded in a slide: the media [bytes] themselves (mp4, mp3, ...), their [mime] type, and the [poster]
 * picture drawn in its place on the slide (a video's still frame, an audio clip's icon; null when the file has none).
 */
class SMedia(val kind: Int, val mime: String, val bytes: ByteArray, val poster: Picture? = null, val name: String = "") {
    val isVideo: Boolean get() = kind == MediaKinds.VIDEO
}
/** How much of a picture is cropped away on each side, as fractions of the whole picture (0 = nothing cropped). */
data class SCrop(val left: Float = 0f, val top: Float = 0f, val right: Float = 0f, val bottom: Float = 0f) {
    val isEmpty: Boolean get() = left <= 0f && top <= 0f && right <= 0f && bottom <= 0f
}
/**
 * What a connector is attached to: the object ids ([SObject.id]) of the shapes at its start and end (null: that end is
 * free), and the side of each it attaches to ([Sides]: 0 top, 1 right, 2 bottom, 3 left, the Rust core's sides).
 */
class SConnector(val startId: Int? = null, val startSide: Int = Sides.RIGHT, val endId: Int? = null, val endSide: Int = Sides.LEFT)
/** The side of a shape a connector attaches to. */
object Sides { const val TOP = 0; const val RIGHT = 1; const val BOTTOM = 2; const val LEFT = 3 }
/** Table styles offered for a slide table ([DeckDoc.setTableStyle]); "none" takes the style off. */
object SlideTableStyles { val ALL = listOf("blue", "orange", "green", "grey", "none") }
/**
 * A shape on a slide, in fractions of the slide. [anchor]: -1 top (middle when [center]), 0 top, 1 middle, 2 bottom.
 * [line] is an outline colour, [table] a grid of cell texts, [chart] a chart.
 */
class SShape(val x: Float, val y: Float, val w: Float, val h: Float, val lines: List<SLine> = emptyList(),
             val fill: Int? = null, val image: Picture? = null, val center: Boolean = false, val geom: String = "rect",
             val anchor: Int = -1, val line: Int? = null, val table: List<List<String>>? = null, val chart: SChart? = null, val rotation: Float = 0f,
             /** Each table cell's own fill, when the file gives one. */
             val tableFill: List<List<Int?>>? = null,
             /** The full look (gradient, transparency, outline width, dash, arrow ends, shadow) when the file gives more than [fill] and [line]. */
             val look: documents.core.SlideShapeStyle? = null) {
    /** Which shape of the slide this is, for [DeckDoc.setBuilds] (null: master / layout artwork, which cannot be animated). */
    var key: Int? = null
    /** The click on which it appears when presenting; 0 = shown from the start. */
    var build: Int = 0
    /** How it comes in on its click ([Effects]). */
    var effect: Int = Effects.FADE
    /** Mirrored left to right / top to bottom (DrawingML flipH / flipV, ODF draw:mirror-*), drawn before [rotation]. */
    var flipH: Boolean = false
    var flipV: Boolean = false
    /** The preset's adjust values in file order (DrawingML a:avLst, 1/100000 units); empty: the defaults. */
    var adj: List<Float> = emptyList()
    /** Line ends of a line or connector: 0 none, 1 triangle, 2 stealth, 3 diamond, 4 oval, 5 arrow. */
    var head: Int = 0
    var tail: Int = 0
    /** Outline width in points (0: the default hairline). */
    var lineW: Float = 0f
    /** The shape's name in the file (p:cNvPr name, draw:name), which Morph matches between slides. */
    var name: String? = null
    /** The hyperlink a click on the shape opens ([DeckDoc.linkOf]), or null. */
    var link: String? = null
    /** Embedded audio/video this shape plays ([DeckDoc.mediaOf]); [image] is then its poster picture. */
    var media: SMedia? = null
    /** Alternative text for screen readers ([DeckDoc.altTextOf]), or null when the file gives none. */
    var altText: String? = null
    /** How the picture is cropped ([DeckDoc.cropOf]); null when it is shown whole. */
    var crop: SCrop? = null
    /** For a connector, the shapes its ends are attached to ([DeckDoc.connectorOf]); null for other shapes. */
    var connector: SConnector? = null
}

/** Entrance effects for shapes that appear on click, written as PowerPoint's and Impress's own presets so both play them. */
object Effects {
    const val FADE = 0; const val APPEAR = 1; const val FLY_IN = 2; const val ZOOM = 3; const val WIPE = 4
    val ALL = listOf(APPEAR, FADE, FLY_IN, ZOOM, WIPE)
    /** PowerPoint presetID -> effect (Fly In 2, Appear 1, Fade 10, Wipe 22, Zoom 53 / 23 / 21). */
    fun fromPptx(id: Int?): Int = when (id) { 1 -> APPEAR; 2, 42, 47 -> FLY_IN; 21, 23, 53 -> ZOOM; 22 -> WIPE; else -> FADE }
    fun fromOdf(id: String?): Int = when (id?.removePrefix("ooo-entrance-")) {
        "appear" -> APPEAR; "fly-in", "fly-in-slow", "ascend", "rise-up" -> FLY_IN; "zoom", "grow-and-turn", "fade-in-and-zoom" -> ZOOM
        "wipe", "venetian-blinds" -> WIPE; else -> FADE }
}
/** A picture or shape added in this app (named "Voffice …" in the file; "Documents …" from earlier versions is recognised too) that can be moved, resized and recoloured. Sizes are fractions of the slide. */
class SObject(val id: Int, val kind: String, val x: Float, val y: Float, val w: Float, val h: Float, val color: Int?, val aspect: Float,
              /** Outline colour (null: none or the theme's), rotation in degrees clockwise, and whether it came from the file (not added here). */
              val outline: Int? = null, val rotation: Float = 0f, val fromFile: Boolean = false, val label: String = "",
              /** Mirrored left to right / top to bottom, and a line's ends ([SShape.head]). */
              val flipH: Boolean = false, val flipV: Boolean = false, val head: Int = 0, val tail: Int = 0,
              /** The hyperlink a click on the object opens ([DeckDoc.linkOf]), or null. */
              val link: String? = null,
              /** Embedded audio/video ([DeckDoc.mediaOf]), alternative text, picture crop and connector attachment, when the object has them. */
              val media: SMedia? = null, val altText: String? = null, val crop: SCrop? = null, val connector: SConnector? = null)
/** A slide as drawn, with its speaker notes (plain text, one paragraph per line) and the [transition] into it ([Transitions]). */
class SlideM(val shapes: List<SShape>, val bg: Int? = null, val notes: String = "", val transition: Int = 0,
             /** Left out of the slide show (still edited and exported). */
             val hidden: Boolean = false,
             /** Only the shapes, no background (an overlay that animates in over the slide). */
             val layer: Boolean = false,
             /** The whole transition (kind, duration, direction, auto advance) when the file's could be read; [transition] is its kind. */
             val fx: documents.core.SlideTransition? = null,
             /** Every animation of the slide (entrance, emphasis, exit), in sequence order; keys are [SShape.key]s. */
             val anims: List<documents.core.SlideAnim> = emptyList()) {
    /** Number of clicks that reveal shapes ([SShape.build]) before the next slide. */
    val clicks: Int get() = shapes.maxOfOrNull { it.build } ?: 0
    private val steps = HashMap<Int, SlideM>()
    /** The slide as shown after [step] clicks: shapes that appear later are left out (the same object each time, so it can be cached). */
    fun atStep(step: Int): SlideM = if (step >= clicks) this else synchronized(steps) {
        steps.getOrPut(step) { SlideM(shapes.filter { it.build <= step }, bg, notes, transition, hidden) }
    }
    private val layers = HashMap<Int, SlideM>()
    /** Just the shapes that come in on click [step], without the background (cached like [atStep]). */
    fun layerAt(step: Int): SlideM = synchronized(layers) { layers.getOrPut(step) { SlideM(shapes.filter { it.build == step }, bg, notes, transition, hidden, layer = true) } }
    /** The effect click [step] plays (the first of its shapes'). */
    fun effectAt(step: Int): Int = shapes.firstOrNull { it.build == step }?.effect ?: Effects.FADE
}

/** Slide transitions: 0 none, 1 fade, 2 push, 3 wipe, 4 cover, 5 zoom ([ALL], the first set), then 6 morph, 7 split, 8 reveal,
 *  9 cut, 10 dissolve, 11 random ([KINDS] has them all; the ids are the Rust core's). */
object Transitions { const val NONE = 0; const val FADE = 1; const val PUSH = 2; const val WIPE = 3; const val COVER = 4; const val ZOOM = 5; val ALL = 0..5
    const val MORPH = 6; const val SPLIT = 7; const val REVEAL = 8; const val CUT = 9; const val DISSOLVE = 10; const val RANDOM = 11; val KINDS = 0..11 }

/** A change to a line of slide text: each non-null field is set (align: 0 left, 1 centre, 2 right). */
data class LineFmt(val bold: Boolean? = null, val italic: Boolean? = null, val underline: Boolean? = null, val sizePt: Float? = null,
                   val color: Int? = null, val align: Int? = null,
                   /** Font family; list: [Lists]; indent level 0..4; line spacing as a multiple (1, 1.15, 1.5, 2). */
                   val font: String? = null, val list: Int? = null, val level: Int? = null, val spacing: Float? = null)
/** Kinds of list a line can be in. */
object Lists { const val NONE = 0; const val BULLET = 1; const val NUMBER = 2 }
/** Fonts offered for slide text: present on Android (or mapped to one there) and in office suites. */
val SlideFonts = listOf("Arial", "Calibri", "Georgia", "Times New Roman", "Verdana", "Courier New")

/**
 * Slide layouts for a new slide. The geometry lives in the Rust core (`slides/layout.rs`, reached through UniFFI) so
 * every platform places the same boxes; the table below is only the fallback for when the native library cannot load.
 * Ids 0..4 are the original five; 5..8 are two content, comparison, content with caption and picture with caption.
 * A box's [Box.which] is the index of its text in the list given for a new slide: 0 title, 1 subtitle, 2 body,
 * 3 second body, 4 first heading, 5 second heading, 6 picture.
 */
object SlideLayouts {
    const val TITLE = 0; const val CONTENT = 1; const val SECTION = 2; const val TITLE_ONLY = 3; const val BLANK = 4
    const val TWO_CONTENT = 5; const val COMPARISON = 6; const val CONTENT_CAPTION = 7; const val PICTURE_CAPTION = 8
    /** Every layout, in menu order. */
    val ALL: List<Int> by lazy {
        runCatching { documents.core.slideLayoutIds().map { it.toInt() } }.getOrNull()?.takeIf { it.isNotEmpty() }
            ?: listOf(TITLE, CONTENT, TWO_CONTENT, COMPARISON, SECTION, TITLE_ONLY, CONTENT_CAPTION, PICTURE_CAPTION, BLANK)
    }
    internal fun boxes(layout: Int): List<Box> =
        runCatching { documents.core.slideLayoutBoxes(layout.toUInt()).map { Box(it.x, it.y, it.w, it.h, it.sizePt, it.bold, it.center, it.bullet, it.role.toInt()) } }
            .getOrNull()?.takeIf { it.isNotEmpty() || layout == BLANK } ?: fallback(layout)
    private fun fallback(layout: Int): List<Box> = when (layout) {
        TITLE -> listOf(Box(0.08f, 0.30f, 0.84f, 0.2f, 44f, true, true, false, 0), Box(0.15f, 0.54f, 0.7f, 0.12f, 24f, false, true, false, 1))
        CONTENT -> listOf(Box(0.06f, 0.06f, 0.88f, 0.16f, 36f, true, false, false, 0), Box(0.06f, 0.26f, 0.88f, 0.64f, 24f, false, false, true, 2))
        SECTION -> listOf(Box(0.08f, 0.38f, 0.84f, 0.18f, 40f, true, false, false, 0), Box(0.08f, 0.57f, 0.84f, 0.1f, 20f, false, false, false, 1))
        TITLE_ONLY -> listOf(Box(0.06f, 0.06f, 0.88f, 0.16f, 36f, true, false, false, 0))
        TWO_CONTENT -> listOf(Box(0.06f, 0.06f, 0.88f, 0.16f, 36f, true, false, false, 0),
            Box(0.06f, 0.26f, 0.43f, 0.64f, 22f, false, false, true, 2), Box(0.51f, 0.26f, 0.43f, 0.64f, 22f, false, false, true, 3))
        COMPARISON -> listOf(Box(0.06f, 0.06f, 0.88f, 0.14f, 36f, true, false, false, 0),
            Box(0.06f, 0.22f, 0.43f, 0.09f, 24f, true, false, false, 4), Box(0.51f, 0.22f, 0.43f, 0.09f, 24f, true, false, false, 5),
            Box(0.06f, 0.32f, 0.43f, 0.58f, 20f, false, false, true, 2), Box(0.51f, 0.32f, 0.43f, 0.58f, 20f, false, false, true, 3))
        CONTENT_CAPTION -> listOf(Box(0.06f, 0.08f, 0.32f, 0.2f, 28f, true, false, false, 0),
            Box(0.42f, 0.08f, 0.52f, 0.82f, 22f, false, false, true, 2), Box(0.06f, 0.3f, 0.32f, 0.6f, 16f, false, false, false, 1))
        PICTURE_CAPTION -> listOf(Box(0.2f, 0.06f, 0.6f, 0.6f, 18f, false, true, false, 6),
            Box(0.2f, 0.69f, 0.6f, 0.1f, 28f, true, false, false, 0), Box(0.2f, 0.8f, 0.6f, 0.12f, 16f, false, false, false, 1))
        else -> emptyList()
    }
    /**
     * The text for [box] from [texts]. Callers that only have title/subtitle/body (the old three) still fill the new
     * layouts sensibly: the body lines are split between the two content boxes, headings fall back to the subtitle
     * text and the picture box to a placeholder word the user replaces by inserting a picture over it.
     */
    internal fun textFor(layout: Int, box: Box, texts: List<String>): String {
        texts.getOrNull(box.which)?.let { return it }
        val body = texts.getOrNull(2).orEmpty().lines().filter { it.isNotBlank() }
        return when (box.which) {
            3 -> body.drop((body.size + 1) / 2).joinToString("\n")
            2 -> if (layout == TWO_CONTENT || layout == COMPARISON) body.take((body.size + 1) / 2).joinToString("\n") else texts.getOrNull(2).orEmpty()
            4, 5 -> texts.getOrNull(1).orEmpty()
            6 -> "Picture"
            else -> ""
        }
    }
    internal class Box(val x: Float, val y: Float, val w: Float, val h: Float, val size: Float, val bold: Boolean, val center: Boolean, val bullet: Boolean, val which: Int)
}
class Deck(val slides: List<SlideM>, val wPt: Float = 960f, val hPt: Float = 540f)

/** The preset shapes that can be added to a slide: DrawingML preset names, with their ODF draw:type. */
object SlideShapes {
    private val odf = linkedMapOf("rect" to "rectangle", "roundRect" to "round-rectangle", "ellipse" to "ellipse", "triangle" to "isosceles-triangle",
        "diamond" to "diamond", "pentagon" to "pentagon", "hexagon" to "hexagon", "octagon" to "octagon", "parallelogram" to "parallelogram",
        "rightArrow" to "right-arrow", "leftArrow" to "left-arrow", "upArrow" to "up-arrow", "downArrow" to "down-arrow", "chevron" to "chevron",
        "star5" to "star5", "heart" to "heart", "plus" to "cross", "wedgeRectCallout" to "rectangular-callout")
    /** Every kind, in menu order. */
    val ALL: List<String> = odf.keys.toList()
    /** The ODF draw:type of a preset (every preset of the shared geometry engine; the table above when it cannot be loaded). */
    fun odfType(kind: String) = runCatching { documents.core.slideShapeOdfType(kind) }.getOrNull() ?: odf[kind] ?: "rectangle"
    /** The kind for an ODF draw:type (LibreOffice also writes "ooxml-" names for shapes from PowerPoint). */
    fun fromOdf(type: String?): String {
        if (type == null) return "rect"
        runCatching { documents.core.slideShapeFromOdf(type) }.getOrNull()?.let { return it }
        val t = type.removePrefix("ooxml-"); return if (t in odf) t else odf.entries.firstOrNull { it.value == t }?.key ?: "rect" }
    /** The preset groups of the Shape menu ("lines", "basic", "arrows", "flowchart", "stars", "callouts"), or the kinds above. */
    val menu: List<Pair<String, List<String>>> by lazy {
        runCatching { documents.core.slideShapeMenu().map { it.name to it.shapes } }.getOrNull()?.takeIf { it.isNotEmpty() } ?: listOf("basic" to ALL) }
    /** Lines and connectors: added as lines, with no inside. */
    fun isLine(kind: String) = kind == "line" || kind == "lineInv" || kind.contains("Connector")
}

/** Editable outline slide used by the deck builder. */
class BSlide(title: String = "", body: String = "", notes: String = "") {
    var title by mutableStateOf(title)
    var body by mutableStateOf(body)
    /** Speaker notes, shown in the presenter view and saved as the slide's notes page. */
    var notes by mutableStateOf(notes)
}

class BTheme(val name: String, val bg: Int, val title: Int, val body: Int, val accent: Int)
val BThemes = listOf(
    BTheme("Cream", 0xFFFFF3E7.toInt(), 0xFF181816.toInt(), 0xFF3A372F.toInt(), 0xFFFDE99B.toInt()),
    BTheme("Midnight", 0xFF161512.toInt(), 0xFFF5EFE6.toInt(), 0xFFCFC8BA.toInt(), 0xFFB8CAF5.toInt()),
    BTheme("Mint", 0xFFEAF6EC.toInt(), 0xFF0B2A15.toInt(), 0xFF234632.toInt(), 0xFF9BD8A9.toInt()),
    BTheme("Highlighter", 0xFFF9F9F7.toInt(), 0xFF000000.toInt(), 0xFF333333.toInt(), 0xFFEDFE5E.toInt()),
)

fun outlineToDeck(slides: List<BSlide>, t: BTheme): Deck = Deck(slides.mapIndexed { i, s ->
    val body = s.body.lines().filter { it.isNotBlank() }
    val shapes = mutableListOf<SShape>()
    if (i == 0 && body.isEmpty()) {
        shapes += SShape(0.08f, 0.33f, 0.84f, 0.26f, listOf(SLine(s.title.ifBlank { "Title" }, 54f, true, color = t.title)), center = true)
        shapes += SShape(0.42f, 0.62f, 0.16f, 0.014f, fill = t.accent)
    } else {
        shapes += SShape(0.06f, 0.07f, 0.88f, 0.2f, listOf(SLine(s.title.ifBlank { "Untitled" }, 38f, true, color = t.title)))
        shapes += SShape(0.06f, 0.285f, 0.12f, 0.014f, fill = t.accent)
        shapes += SShape(0.06f, 0.33f, 0.88f, 0.6f, body.map { SLine(it.trim(), 24f, bullet = true, color = t.body) })
    }
    SlideM(shapes, t.bg, s.notes)
})


/** Shared helpers for embedded media and connectors, used by both slide formats. */
internal object SlideMedia {
    /** File extension for a media mime type (the part name in the package), from the type or the file [name]. */
    fun extOf(mime: String, name: String = ""): String {
        val fromName = name.substringAfterLast('.', "").lowercase().takeIf { it.length in 2..5 && it.all { c -> c.isLetterOrDigit() } }
        return when (mime.lowercase().substringBefore(';').trim()) {
            "video/mp4" -> "mp4"; "video/quicktime" -> "mov"; "video/x-msvideo" -> "avi"; "video/x-ms-wmv" -> "wmv"
            "video/webm" -> "webm"; "video/mpeg" -> "mpg"; "video/3gpp" -> "3gp"; "video/x-matroska" -> "mkv"
            "audio/mpeg" -> "mp3"; "audio/mp4", "audio/x-m4a" -> "m4a"; "audio/wav", "audio/x-wav" -> "wav"
            "audio/ogg" -> "ogg"; "audio/aac" -> "aac"; "audio/flac" -> "flac"; "audio/x-ms-wma" -> "wma"
            else -> fromName ?: mime.substringAfter('/', "bin").lowercase().filter { it.isLetterOrDigit() }.take(5).ifEmpty { "bin" }
        }
    }
    /** Mime type for a media file extension, when the package does not name one. */
    fun mimeOf(ext: String, kind: Int): String = when (ext.lowercase()) {
        "mp4", "m4v" -> "video/mp4"; "mov" -> "video/quicktime"; "avi" -> "video/x-msvideo"; "wmv" -> "video/x-ms-wmv"
        "webm" -> "video/webm"; "mpg", "mpeg" -> "video/mpeg"; "3gp" -> "video/3gpp"; "mkv" -> "video/x-matroska"
        "mp3" -> "audio/mpeg"; "m4a" -> "audio/mp4"; "wav" -> "audio/wav"; "ogg", "oga" -> "audio/ogg"
        "aac" -> "audio/aac"; "flac" -> "audio/flac"; "wma" -> "audio/x-ms-wma"
        else -> if (kind == MediaKinds.AUDIO) "audio/mpeg" else "video/mp4"
    }
    /** The kind a mime type or file extension stands for. */
    fun kindOf(mime: String, ext: String = ""): Int =
        if (mime.startsWith("audio/") || ext.lowercase() in setOf("mp3", "m4a", "wav", "ogg", "oga", "aac", "flac", "wma")) MediaKinds.AUDIO else MediaKinds.VIDEO
    /** A 1x1 dark PNG drawn for media inserted without a poster picture. */
    val placeholderPoster: ByteArray = java.util.Base64.getDecoder().decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
}

/**
 * Connector geometry shared by both formats. Sides are [Sides] (0 top, 1 right, 2 bottom, 3 left, as the Rust core);
 * a DrawingML connection site index for a rectangle-like shape is 0 top, 1 left, 2 bottom, 3 right, and ODF glue
 * points are written with the same numbering here.
 */
internal object SlideConnectors {
    fun siteOf(side: Int): Int = when (side) { Sides.TOP -> 0; Sides.LEFT -> 1; Sides.BOTTOM -> 2; else -> 3 }
    fun sideOf(site: Int): Int = when (site) { 0 -> Sides.TOP; 1 -> Sides.LEFT; 2 -> Sides.BOTTOM; else -> Sides.RIGHT }
    /** The point on [side] of a box given as slide fractions (x, y, w, h), half way along it. */
    fun anchor(box: FloatArray, side: Int): Pair<Float, Float> = when (side) {
        Sides.TOP -> (box[0] + box[2] / 2) to box[1]
        Sides.BOTTOM -> (box[0] + box[2] / 2) to (box[1] + box[3])
        Sides.LEFT -> box[0] to (box[1] + box[3] / 2)
        else -> (box[0] + box[2]) to (box[1] + box[3] / 2)
    }
    /**
     * The elbow route between two boxes (slide fractions) from the Rust core, as points in slide fractions; a straight
     * line between the anchors when the native library cannot be reached.
     */
    fun route(from: FloatArray, fromSide: Int, to: FloatArray, toSide: Int): List<Pair<Float, Float>> {
        val pts = runCatching {
            documents.core.slideConnectorRoute(
                documents.core.SlideRect(from[0], from[1], from[2], from[3]), fromSide.coerceIn(0, 3).toUByte(), 0.5f,
                documents.core.SlideRect(to[0], to[1], to[2], to[3]), toSide.coerceIn(0, 3).toUByte(), 0.5f, 0.03f)
                .map { it.x to it.y }
        }.getOrNull()
        return if (!pts.isNullOrEmpty()) pts else listOf(anchor(from, fromSide), anchor(to, toSide))
    }
}
