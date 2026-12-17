package `in`.visheshraghuvanshi.voffice.office

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/**
 * PowerPoint (.pptx and variants) reading and writing, in the Rust core
 * (rust/core/src/slides/pptx.rs); this only copies records across (see [RustDeck]).
 */
object Pptx {
    fun read(input: InputStream): Deck = with(RustDeck) {
        try {
            documents.core.pptxRead(input.readBytes()).kotlin()
        } catch (e: documents.core.CoreException) {
            throw IOException(e.message, e)
        }
    }

    /** Writes a [Deck] as a new .pptx package from scratch. */
    fun write(deck: Deck, out: OutputStream) {
        out.write(with(RustDeck) { documents.core.pptxWriteDeck(deck.native()) })
    }
}

/**
 * An opened .pptx package that is edited **in place** in the Rust core: text, slide order, duplicate and delete are
 * applied to the original XML parts, so images, layouts, masters, notes and themes of the source file are kept.
 */
class PptxDoc(entries: Map<String, ByteArray>) :
    RustDeckDoc(deckHandle { documents.core.DeckHandle.pptx(RustDeck.entries(entries)) })

/** An opened slide package that is edited in place (.pptx or .odp). */
interface DeckDoc {
    val version: Int
    val changed: Boolean
    fun deck(): Deck
    fun setText(line: SLine, text: String)
    fun move(i: Int, to: Int)
    fun delete(i: Int)
    fun duplicate(i: Int)
    fun write(out: OutputStream)

    // Pictures and shapes (only formats that can be edited in place support these)
    val supportsObjects: Boolean get() = false
    fun objects(slide: Int): List<SObject> = emptyList()
    fun addPicture(slide: Int, img: ImageBlock): Boolean = false
    fun addShape(slide: Int, kind: String, color: Int): Boolean = false
    fun updateObject(slide: Int, id: Int, x: Float, y: Float, w: Float, h: Float, color: Int?) {}
    fun removeObject(slide: Int, id: Int) {}

    // Slide editing (formats edited in place)
    /** Adds a slide after [after] with the text boxes of [layout] ([SlideLayouts]) holding [texts] (title, subtitle, body). */
    fun addSlide(after: Int, layout: Int, texts: List<String>): Boolean = false
    /** Adds a text box holding [text] in the middle of the slide. */
    fun addTextBox(slide: Int, text: String): Boolean = false
    /** Formats a whole line (paragraph) of slide text. */
    fun formatLine(line: SLine, f: LineFmt) {}
    /** Sets the slide's own background colour (null: the master's). */
    fun setBackground(slide: Int, color: Int?) {}
    /** Replaces the slide's speaker notes. */
    fun setNotes(slide: Int, text: String) {}
    /** Moves an added object one step up (in front) or down (behind) in the drawing order. */
    fun reorderObject(slide: Int, id: Int, forward: Boolean) {}
    /** Every shape of the slide can be selected and changed, not only those added here. */
    val editsAllObjects: Boolean get() = false
    /** A copy of the object, a little lower and to the right; returns its id. */
    fun duplicateObject(slide: Int, id: Int): Int? = null
    /** Fill of a shape: a colour, or none (null). */
    fun setFill(slide: Int, id: Int, color: Int?) {}
    /** Outline of a shape: a colour and width in points, or none (null). */
    fun setOutline(slide: Int, id: Int, color: Int?, widthPt: Float = 1.5f) {}
    val supportsRotation: Boolean get() = false
    /** Rotation in degrees, clockwise. */
    fun setRotation(slide: Int, id: Int, degrees: Float) {}
    /** Sets the transition into the slide ([Transitions]). */
    fun setTransition(slide: Int, kind: Int) {}
    /** Formats whose shapes can be set to appear on click. */
    val supportsBuilds: Boolean get() = false
    /** Makes the shapes with these [SShape.key]s appear one per click, in this order, each with its entry of [effects] ([Effects];
     *  fade when missing); every other shape is shown from the start. An empty list removes the slide's animations. */
    fun setBuilds(slide: Int, keys: List<Int>, effects: List<Int> = emptyList()) {}
    /** Sets the whole transition into the slide (kind, duration, direction, auto advance); formats without it keep the kind only. */
    fun setTransitionFx(slide: Int, t: documents.core.SlideTransition) = setTransition(slide, t.kind.toInt().takeIf { it in Transitions.ALL } ?: Transitions.FADE)
    /** Replaces the slide's animations ([SlideM.anims]: entrance, emphasis and exit effects in order); formats without them keep the
     *  on-click entrances only. An empty list removes them. */
    fun setAnims(slide: Int, anims: List<documents.core.SlideAnim>) = anims.filter { it.`class`.toInt() == SlideFx.ENTRANCE }.let { e -> setBuilds(slide, e.map { it.key.toInt() }, e.map { it.effect.toInt() }) }
    /** Hides the slide from the slide show, or shows it again. */
    fun setHidden(slide: Int, hidden: Boolean) {}
    /** Whether the slides carry the number boxes [setSlideNumbers] adds. */
    val hasSlideNumbers: Boolean get() = false
    /** Puts a slide number in the bottom right corner of every slide (a field, so office suites keep it right), or takes them off. */
    fun setSlideNumbers(on: Boolean) {}
    /** Formats where tables can be added and their cells edited. */
    val supportsTables: Boolean get() = false
    /** A new [rows] x [cols] table with a header row; returns its object id. */
    fun addTable(slide: Int, rows: Int, cols: Int): Int? = null
    /** The cell texts of table [id] (lines inside a cell joined by "\n"), or null when it is no table. */
    fun tableCells(slide: Int, id: Int): List<List<String>>? = null
    /** Makes table [id] exactly [cells]: texts change in place, keeping each cell's look; added rows and columns copy the last
     *  ones. Tables with merged cells keep their size (only texts change). Returns false when nothing could be done. */
    fun setTable(slide: Int, id: Int, cells: List<List<String>>): Boolean = false
    /** True when table [id] has merged cells: [setTable] then changes only texts, so the editor offers no size buttons. */
    fun tableHasMergedCells(slide: Int, id: Int): Boolean = false

    // Hyperlinks and charts
    /** Formats where a click on an object can open a hyperlink ([setLink]). */
    val supportsLinks: Boolean get() = false
    /** The hyperlink a click on object [id] opens, or null when it has none (internal slide jumps are not reported). */
    fun linkOf(slide: Int, id: Int): String? = null
    /** Makes a click on object [id] open [url] (a web address, mailto:, ...); null or blank removes the link. */
    fun setLink(slide: Int, id: Int, url: String?) {}
    /** Formats where charts can be inserted ([addChart]); charts already in a file are drawn either way. */
    val supportsCharts: Boolean get() = false
    /**
     * Inserts a chart of [kind] ([SChart.kind]: 0 column, 1 bar, 2 line, 3 pie) over [categories], one entry of [series]
     * (name to values, one value per category; short series are padded with 0) per data series, titled [title] when given.
     * Returns its object id, or null when the format cannot take charts or there is nothing to plot.
     */
    fun addChart(slide: Int, kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String = ""): Int? = null

    // Lines, flips, drawing order and groups
    /** Adds a line or connector (a preset of the "lines" menu group, for example "straightConnector1") in [color], with line
     *  ends [head] / [tail] ([SShape.head]); returns its object id. */
    fun addLine(slide: Int, kind: String, color: Int, head: Int = 0, tail: Int = 0): Int? = null
    /** The line ends of a line or connector ([SShape.head]). */
    fun setLineEnds(slide: Int, id: Int, head: Int, tail: Int) {}
    /** Formats whose shapes can be mirrored with [flipObject]. */
    val supportsFlip: Boolean get() = false
    /** Mirrors a shape left to right ([horizontal]) or top to bottom. */
    fun flipObject(slide: Int, id: Int, horizontal: Boolean) {}
    /** Moves objects in the drawing order: [how] 0 one step forward, 1 one step backward, 2 to the front, 3 to the back. */
    fun orderObjects(slide: Int, ids: List<Int>, how: Int) {}
    /** Formats where objects can be grouped. */
    val supportsGroups: Boolean get() = false
    /** Puts the objects [ids] in one group; returns the group's id (null: they cannot be grouped). */
    fun groupObjects(slide: Int, ids: List<Int>): Int? = null
    /** Takes group [id] apart; returns the ids of its objects. */
    fun ungroupObject(slide: Int, id: Int): List<Int> = emptyList()
    // Shape look, backgrounds, themes and slide size (the XML is built and read in Rust: see [SlideLook])
    /** Formats whose shapes take a full look ([setShapeStyle]), gradient and picture backgrounds, themes and other slide sizes. */
    val supportsStyles: Boolean get() = false
    /** The look of shape [id] as the file gives it (null fields: not set on the shape itself). */
    fun shapeStyle(slide: Int, id: Int): documents.core.SlideShapeStyle? = null
    /** Sets the look of shape [id]: fill and outline when not null, the shadow (null removes it) and the flips. */
    fun setShapeStyle(slide: Int, id: Int, style: documents.core.SlideShapeStyle) {}
    /** The slide's own background: a colour or a gradient (null: the master's). */
    fun setBackgroundFill(slide: Int, fill: documents.core.SlideFill?) { setBackground(slide, SlideLook.colorOf(fill)) }
    /** A picture as the slide's own background, stretched over the slide. */
    fun setBackgroundPicture(slide: Int, img: ImageBlock): Boolean = false
    /** Gives every slide the background of slide [from] (colour, gradient or picture). */
    fun applyBackgroundToAll(from: Int) { val bg = deck().slides.getOrNull(from)?.bg; deck().slides.indices.forEach { setBackground(it, bg) } }
    /** The deck's theme (colours and fonts); null when the file names none. */
    fun theme(): documents.core.SlideTheme? = null
    /** Applies a theme: its colours and fonts change everywhere the slides use theme colours and fonts. */
    fun applyTheme(theme: documents.core.SlideTheme) {}
    /** Changes the slide size (points); every object moves and scales by [fit] (0 stretch, 1 ensure fit, 2 maximize). */
    fun setSlideSize(wPt: Float, hPt: Float, fit: Int) {}

    // Embedded media, connectors, picture details, chart data, layout changes and table merges/styles
    /** Formats where audio/video can be embedded ([addMedia]); media already in a file is reported either way. */
    val supportsMedia: Boolean get() = false
    /**
     * Embeds audio/video ([kind] is [MediaKinds.AUDIO] or [MediaKinds.VIDEO]; [mime] like "video/mp4" or "audio/mpeg")
     * in the middle of the slide, drawn with [poster] as its still picture (a plain placeholder when null). Returns its
     * object id, or null when the format cannot take media or [bytes] is empty.
     */
    fun addMedia(slide: Int, bytes: ByteArray, mime: String, kind: Int, poster: ImageBlock? = null, name: String = ""): Int? = null
    /** The embedded audio/video of object [id] (bytes, mime type, poster), or null when it is not a media object. */
    fun mediaOf(slide: Int, id: Int): SMedia? = null
    /** Formats where a connector can be attached between two shapes ([connectShapes]). */
    val supportsConnectors: Boolean get() = false
    /**
     * Adds an elbow connector (preset [kind], for example "bentConnector3" or "straightConnector1") in [color] from the
     * [startSide] side ([Sides]) of object [startId] to the [endSide] side of object [endId]. The ends stay attached:
     * moving either shape re-routes the connector. Returns the connector's object id, or null when it cannot be made.
     */
    fun connectShapes(slide: Int, startId: Int, endId: Int, startSide: Int = Sides.RIGHT, endSide: Int = Sides.LEFT,
                      color: Int = 0xFF404040.toInt(), kind: String = "bentConnector3"): Int? = null
    /** What connector [id] is attached to, or null when it is not a connector. */
    fun connectorOf(slide: Int, id: Int): SConnector? = null
    /** Re-attaches connector [id]'s ends (a null id frees that end) and re-routes it. */
    fun setConnectorEnds(slide: Int, id: Int, startId: Int?, startSide: Int, endId: Int?, endSide: Int): Boolean = false
    /** The alternative text of object [id] (for screen readers), or null when it has none. */
    fun altTextOf(slide: Int, id: Int): String? = null
    /** Sets the alternative text of object [id]; null or blank removes it. */
    fun setAltText(slide: Int, id: Int, text: String?) {}
    /** How picture [id] is cropped, or null when it is shown whole (or is no picture). */
    fun cropOf(slide: Int, id: Int): SCrop? = null
    /** Crops picture [id] by the fractions in [crop] (null or empty shows it whole); false when it is no picture. */
    fun setCrop(slide: Int, id: Int, crop: SCrop?): Boolean = false
    /** Replaces the picture of object [id] with [img], keeping its place, size, crop and alternative text. */
    fun replacePicture(slide: Int, id: Int, img: ImageBlock): Boolean = false
    /** The chart data of object [id], or null when it is no chart. */
    fun chartOf(slide: Int, id: Int): SChart? = null
    /** Formats where a chart's data can be edited ([updateChart]). */
    val supportsChartEdit: Boolean get() = false
    /**
     * Replaces the data of chart [id]: [categories], one entry of [series] (name to values, padded with 0) per data
     * series and the [title] (blank removes it). The chart keeps its kind and look; its embedded data sheet, when the
     * format has one, is rewritten with the same table.
     */
    fun updateChart(slide: Int, id: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String = ""): Boolean = false
    /** Formats where a slide's layout can be changed after it was made ([changeLayout]). */
    val supportsLayoutChange: Boolean get() = false
    /**
     * Moves the slide's title, subtitle and body text boxes into the boxes of [layout] ([SlideLayouts]), keeping every
     * word; boxes the layout needs and the slide lacks are added empty, and other objects stay where they are.
     */
    fun changeLayout(slide: Int, layout: Int): Boolean = false
    /** Merges the table cells in rows [r1]..[r2] and columns [c1]..[c2] of table [id] into one cell. */
    fun mergeTableCells(slide: Int, id: Int, r1: Int, c1: Int, r2: Int, c2: Int): Boolean = false
    /** Splits the merged cell covering row [row], column [col] of table [id] back into single cells. */
    fun splitTableCell(slide: Int, id: Int, row: Int, col: Int): Boolean = false
    /** The style of table [id] ([SlideTableStyles], or the file's own style id), or null when it has none. */
    fun tableStyleOf(slide: Int, id: Int): String? = null
    /** Gives table [id] a style ([SlideTableStyles]; "none" removes it): header row and banded rows in that colour. */
    fun setTableStyle(slide: Int, id: Int, style: String): Boolean = false

    /** How often [find] appears in the slides' editable text (case ignored). */
    fun countMatches(find: String): Int = if (find.isEmpty()) 0 else Regex(Regex.escape(find), RegexOption.IGNORE_CASE).let { r ->
        deck().slides.sumOf { s -> s.shapes.sumOf { sh -> sh.lines.filter { it.ref != null }.sumOf { r.findAll(it.words).count() } } } }
    /** Replaces every [find] (case ignored) in the slides' editable text; returns how many were replaced. */
    fun replaceAll(find: String, replacement: String): Int {
        if (find.isEmpty()) return 0
        val r = Regex(Regex.escape(find), RegexOption.IGNORE_CASE); var n = 0
        deck().slides.forEach { s -> s.shapes.forEach { sh -> sh.lines.filter { it.ref != null }.forEach { l ->
            val c = r.findAll(l.words).count()
            if (c > 0) { n += c; setText(l, r.replace(l.words, Regex.escapeReplacement(replacement))) }
        } } }
        return n
    }
}

