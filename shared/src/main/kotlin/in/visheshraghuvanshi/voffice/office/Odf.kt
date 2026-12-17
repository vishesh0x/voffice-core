package `in`.visheshraghuvanshi.voffice.office

import java.io.InputStream
import java.io.OutputStream
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** OpenDocument text (.odt), spreadsheet (.ods) and presentation (.odp) support. */
object Odf {
    /** The label of item [n] of a numbered list level (style:num-format 1 / a / A / i / I, with its prefix and suffix). */
    fun listNumber(level: Node, n: Int): String {
        fun roman(v: Int): String { val vals = intArrayOf(1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1); val syms = arrayOf("m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i")
            var x = v; val sb = StringBuilder(); for (k in vals.indices) while (x >= vals[k]) { sb.append(syms[k]); x -= vals[k] }; return sb.toString() }
        fun alpha(v: Int): String { var x = v; val sb = StringBuilder(); while (x > 0) { x--; sb.insert(0, 'a' + x % 26); x /= 26 }; return sb.toString() }
        val core = when (level.attr("style:num-format")) { "a" -> alpha(n); "A" -> alpha(n).uppercase(); "i" -> roman(n); "I" -> roman(n).uppercase(); "" -> ""; else -> n.toString() }
        return (level.attr("style:num-prefix") ?: "") + core + (level.attr("style:num-suffix") ?: "")
    }

    /** Element id -> the click (1, 2...) on which an entrance effect of the page's main sequence shows it. */
    internal fun clickBuilds(page: Node): Map<String, Pair<Int, Int>> {
        val main = page.all("anim:seq").firstOrNull { it.attr("presentation:node-type") == "main-sequence" } ?: return emptyMap()
        val out = HashMap<String, Pair<Int, Int>>()
        main.kids("anim:par").forEachIndexed { i, click ->
            for (eff in click.all("anim:par").filter { it.attr("presentation:preset-class") == "entrance" })
                for (t in descendants(eff)) t.attr("smil:targetElement")?.let { out.putIfAbsent(it, (i + 1) to Effects.fromOdf(eff.attr("presentation:preset-id"))) }
        }
        return out
    }
    private fun descendants(n: Node): Sequence<Node> = sequence { for (c in n.children) { yield(c); yieldAll(descendants(c)) } }


    private fun content(z: Map<String, ByteArray>) = parseXml(z["content.xml"] ?: throw java.io.IOException("Not an OpenDocument file"), mixed = true)

    /** Plain text of a paragraph-like node (keeps spaces/tabs). */
    /**
     * Rejects tracked changes in the body: text between the change-start and change-end of an insertion goes, and the text of a
     * deletion comes back where its text:change mark is.
     */
    private fun ptext(n: Node): String {
        val sb = StringBuilder()
        for (c in n.children) when (c.name) {
            "#text" -> sb.append(c.text); "text:s" -> sb.append(" ".repeat(c.attr("text:c")?.toIntOrNull() ?: 1))
            "text:tab" -> sb.append('\t'); "text:line-break" -> sb.append(' '); "text:note", "office:annotation", "svg:desc", "svg:title" -> {}
            else -> sb.append(ptext(c))
        }
        return sb.toString()
    }

    // ------------------------------------------------------------------ ODT

    /** Reads an .odt/.fodt (Rust core codec); tracked changes accepted, or rejected with [rejectChanges]. */
    fun readOdt(input: InputStream, rejectChanges: Boolean = false): DocModel = RustDoc.readOdt(input.readBytes(), rejectChanges)

    /** Writes an .odt file (Rust core codec). */
    fun writeOdt(m: DocModel, out: OutputStream) { out.write(RustDoc.writeOdt(m)) }

    internal fun Node.toMixedXml(sb: StringBuilder = StringBuilder()): StringBuilder {
        if (name == "#text") { sb.append(text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")); return sb }
        sb.append('<').append(name)
        for ((k, v) in attrs) sb.append(' ').append(k).append("=\"").append(esc(v)).append('"')
        if (children.isEmpty()) sb.append("/>") else { sb.append('>'); for (c in children) c.toMixedXml(sb); sb.append("</").append(name).append('>') }
        return sb
    }

    /** Writes a package keeping entry order; "mimetype" must be first and STORED. */
    internal fun writeOdfPackage(entries: Map<String, ByteArray>, out: OutputStream) {
        ZipOutputStream(out).use { z ->
            entries["mimetype"]?.let { mb ->
                val e = ZipEntry("mimetype").apply { method = ZipEntry.STORED; size = mb.size.toLong(); compressedSize = mb.size.toLong(); crc = CRC32().also { it.update(mb) }.value }
                z.putNextEntry(e); z.write(mb); z.closeEntry()
            }
            for ((k, v) in entries) if (k != "mimetype") { z.putNextEntry(ZipEntry(k)); z.write(v); z.closeEntry() }
        }
    }

    internal fun pt(s: String?): Float? {
        if (s == null) return null
        val m = Regex("^(-?[0-9.]+)\\s*(cm|mm|in|pt|px)?$").matchEntire(s.trim()) ?: return null
        val v = m.groupValues[1].toFloatOrNull() ?: return null
        return when (m.groupValues[2]) { "cm" -> v * 28.3465f; "mm" -> v * 2.83465f; "in" -> v * 72f; "px" -> v * 0.75f; else -> v }
    }

    fun readOdp(input: InputStream): Deck {
        val z = readZip(input); val root = content(z)
        return odpDeck(z, root, root.all("draw:page").toList())
    }

    /** Renders ODP pages; text lines keep a reference to their text:p node so [OdpDoc] can edit them in place. */
    /** Solid fill colour (ARGB) of a graphic style, or null. */
    internal fun styleFill(root: Node, name: String?): Int? {
        if (name == null) return null
        val c = root.all("style:style").firstOrNull { it.attr("style:name") == name }?.child("style:graphic-properties")?.attr("draw:fill-color") ?: return null
        return runCatching { (0xFF000000L or c.removePrefix("#").toLong(16)).toInt() }.getOrNull()
    }

    /** Plain text of a text:p / text:h, with ODF spaces, tabs and line breaks. */
    internal fun plain(n: Node): String = ptext(n)

    internal fun odpDeck(z: Map<String, ByteArray>, root: Node, pages: List<Node>): Deck =
        runCatching { OdpReader(z, root).deck(pages) }.getOrElse { simpleOdpDeck(z, root, pages) }

    private fun simpleOdpDeck(z: Map<String, ByteArray>, root: Node, pages: List<Node>): Deck {
        val pl = z["styles.xml"]?.let { parseXml(it) }?.all("style:page-layout-properties")?.firstOrNull()
        val w = pt(pl?.attr("fo:page-width")) ?: 794f; val h = pt(pl?.attr("fo:page-height")) ?: 446f
        val slides = ArrayList<SlideM>()
        for (page in pages) {
            val shapes = ArrayList<SShape>()
            for (fr in page.all("draw:frame")) {
                val x = (pt(fr.attr("svg:x")) ?: 0f) / w; val y = (pt(fr.attr("svg:y")) ?: 0f) / h
                val fw = (pt(fr.attr("svg:width")) ?: w) / w; val fh = (pt(fr.attr("svg:height")) ?: h) / h
                val cls = fr.attr("presentation:class") ?: ""
                fr.child("draw:text-box")?.let { tb ->
                    val size = when (cls) { "title" -> 34f; "subtitle" -> 24f; "outline" -> 20f; else -> 18f }
                    val lines = tb.all("text:p").filter { ptext(it).isNotBlank() }.map { SLine(ptext(it).trim(), size, cls == "title", cls == "outline", ref = it) }.toList()
                    if (lines.isNotEmpty()) shapes += SShape(x, y, fw, fh, lines, center = cls == "title" && slides.isEmpty())
                }
                fr.child("draw:image")?.attr("xlink:href")?.let { href ->
                    z[href]?.let { bytes ->
                        Picture.of(bytes)?.let { shapes += SShape(x, y, fw, fh, image = it) }
                    }
                }
            }
            for (cs in page.all("draw:custom-shape")) {
                val x = (pt(cs.attr("svg:x")) ?: 0f) / w; val y = (pt(cs.attr("svg:y")) ?: 0f) / h
                val fw = (pt(cs.attr("svg:width")) ?: w) / w; val fh = (pt(cs.attr("svg:height")) ?: h) / h
                val geom = when (cs.child("draw:enhanced-geometry")?.attr("draw:type")) { "ellipse" -> "ellipse"; "round-rectangle" -> "roundRect"; "isosceles-triangle" -> "triangle"; "right-arrow" -> "rightArrow"; "star5" -> "star5"; else -> "rect" }
                shapes += SShape(x, y, fw, fh, emptyList(), styleFill(root, cs.attr("draw:style-name")), geom = geom)
            }
            slides += SlideM(shapes)
        }
        return Deck(slides.ifEmpty { listOf(SlideM(emptyList())) }, w, h)
    }
}

/** Collapses a rendered deck into editable outline slides (largest text = title). */
fun deckToOutline(deck: Deck): List<BSlide> = deck.slides.map { s ->
    val texts = s.shapes.filter { it.lines.isNotEmpty() }
    val head = texts.maxByOrNull { it.lines.first().sizePt }
    BSlide(head?.lines?.joinToString(" ") { it.text } ?: "", texts.filter { it !== head }.flatMap { it.lines }.joinToString("\n") { it.text }, s.notes)
}
