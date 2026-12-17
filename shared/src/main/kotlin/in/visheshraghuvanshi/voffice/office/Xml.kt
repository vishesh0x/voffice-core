package `in`.visheshraghuvanshi.voffice.office

import org.xmlpull.v1.XmlPullParserFactory
import org.xmlpull.v1.XmlPullParser
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.util.zip.ZipInputStream

/** Tiny DOM over XmlPullParser, enough for OOXML (prefixes are kept: "w:p", "a:t"...). */
class Node(val name: String, var attrs: Map<String, String>) {
    val children = mutableListOf<Node>()
    var text = ""
    fun attr(n: String) = attrs[n]
    fun child(n: String) = children.firstOrNull { it.name == n }
    fun kids(n: String) = children.filter { it.name == n }
    /** A copy of this element with [changes] applied to its attributes (a null value removes one); children are shared. */
    fun with(changes: Map<String, String?>): Node {
        val a = LinkedHashMap(attrs); for ((k, v) in changes) if (v == null) a.remove(k) else a[k] = v
        return Node(name, a).also { it.text = text; it.children.addAll(children) }
    }
    /** Replaces [old] (by identity) with [new] among the children. */
    fun replace(old: Node, new: Node) { val i = children.indexOfFirst { it === old }; if (i >= 0) children[i] = new }
    /** A full copy: this element and everything inside it. */
    fun deep(): Node = Node(name, LinkedHashMap(attrs)).also { c -> c.text = text; children.forEach { c.children.add(it.deep()) } }
    fun all(n: String): Sequence<Node> = sequence {
        for (c in children) { if (c.name == n) yield(c); yieldAll(c.all(n)) }
    }
}

/** [mixed] = true also keeps text nodes as ordered "#text" children (needed for ODF paragraphs with inline spans). */
fun parseXml(bytes: ByteArray, mixed: Boolean = false): Node {
    // The platform's pull parser (built into Android; kxml2 on a desktop JVM), set up the same way everywhere.
    val p = XmlPullParserFactory.newInstance().newPullParser()
    // android.util.Xml turns namespace processing ON, which reports "sldId" instead of "p:sldId" and "id" instead of "r:id": every
    // OOXML / ODF lookup below uses the prefixed names, so .docx/.odt opened empty and .pptx/.odp failed with "no slides".
    // DOCTYPE processing is turned off too, so entity declarations in a hostile file are never expanded.
    p.setFeature(XmlPullParser.FEATURE_PROCESS_NAMESPACES, false)
    try { p.setFeature(XmlPullParser.FEATURE_PROCESS_DOCDECL, false) } catch (ignored: Exception) {}   // kxml2 never expands a DOCTYPE and rejects the call
    p.setInput(ByteArrayInputStream(bytes), null)
    val stack = ArrayDeque<Node>()
    var root: Node? = null
    var ev = p.eventType
    while (ev != XmlPullParser.END_DOCUMENT) {
        when (ev) {
            XmlPullParser.START_TAG -> {
                val a = HashMap<String, String>()
                for (i in 0 until p.attributeCount) a[p.getAttributeName(i)] = p.getAttributeValue(i)
                val n = Node(p.name, a)
                stack.lastOrNull()?.children?.add(n)
                if (root == null) root = n
                stack.addLast(n)
            }
            XmlPullParser.TEXT -> stack.lastOrNull()?.let { it.text += p.text; if (mixed) it.children.add(Node("#text", emptyMap()).also { t -> t.text = p.text }) }
            XmlPullParser.END_TAG -> stack.removeLastOrNull()
        }
        ev = p.next()
    }
    return root ?: Node("empty", emptyMap())
}

/**
 * Reads every file of a zip package into memory. Entries are read with a bounded buffer, so a "zip bomb" (a tiny entry that inflates
 * to gigabytes) fails with an [java.io.IOException] instead of exhausting memory. Nothing is silently dropped: an entry over the limit
 * makes the whole read fail, because the in-place editors write every entry back and a missing one would corrupt the saved file.
 */
fun readZip(input0: InputStream, maxEntry: Int = 64_000_000, maxTotal: Long = 256_000_000L, maxEntries: Int = 20_000): Map<String, ByteArray> {
    // A flat OpenDocument file (.fodt / .fodp / .fods) is one XML file: it is read as if it were the package.
    val input = if (input0.markSupported()) input0 else java.io.BufferedInputStream(input0)
    input.mark(8)
    val head = input.readNBytes(4); input.reset()
    if (head.size >= 2 && head[0] == '<'.code.toByte() || head.size >= 4 && head[0] == 0xEF.toByte() && head[3] == '<'.code.toByte()) {
        val all = input.readBounded(maxTotal.coerceAtMost(Int.MAX_VALUE.toLong() - 8).toInt()) ?: throw java.io.IOException("The file is too large to open")
        if (FlatOdf.kind(all) != null) return FlatOdf.toPackage(all)
        throw java.io.IOException("Not a document package")
    }
    val m = LinkedHashMap<String, ByteArray>()
    var total = 0L
    ZipInputStream(input).use { z ->
        var e = z.nextEntry
        while (e != null) {
            if (!e.isDirectory) {
                if (m.size >= maxEntries) throw java.io.IOException("Too many files inside the package")
                val bytes = z.readBounded(maxEntry) ?: throw java.io.IOException("“${e.name}” inside the package is too large to open")
                total += bytes.size
                if (total > maxTotal) throw java.io.IOException("The package is too large to open")
                m[e.name] = bytes
            }
            e = z.nextEntry
        }
    }
    return m
}

/**
 * Reads up to [n] bytes (fewer only at the end of the stream). InputStream.readNBytes would do this but exists on Android only from
 * API 33, and the app supports API 29.
 */
fun InputStream.readUpTo(n: Int): ByteArray {
    val buf = ByteArray(n); var got = 0
    while (got < n) { val k = read(buf, got, n - got); if (k < 0) break; got += k }
    return if (got == n) buf else buf.copyOf(got)
}

/** Reads the rest of this stream, or returns null as soon as it exceeds [limit] bytes. */
fun InputStream.readBounded(limit: Int): ByteArray? {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(64 * 1024)
    while (true) {
        val n = read(buf)
        if (n < 0) break
        if (out.size() + n > limit) return null
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

fun esc(s: String): String = documents.core.xmlEscape(s)


/**
 * Flat OpenDocument: the whole document (styles, content, pictures as base64) in one XML file, as LibreOffice saves .fodt / .fodp / .fods.
 * [toPackage] gives the entries a zipped package would have, so every ODF reader takes it unchanged.
 */
object FlatOdf {
    private val Binary = Regex("""<draw:image\b([^>]*?)(/?)>\s*<office:binary-data>([^<]*)</office:binary-data>""")

    /** "odt", "odp" or "ods" when [bytes] is a flat OpenDocument file, otherwise null. Only the start is looked at. */
    fun kind(bytes: ByteArray): String? = documents.core.flatOdfKind(bytes)

    fun toPackage(bytes: ByteArray): Map<String, ByteArray> {
        val kind = kind(bytes) ?: throw java.io.IOException("Not an OpenDocument file")
        val out = LinkedHashMap<String, ByteArray>()
        out["mimetype"] = mimeOf(kind).toByteArray()
        var n = 0
        // Embedded pictures become package files the readers find through xlink:href, as in a zipped document.
        val xml = Binary.replace(String(bytes, Charsets.UTF_8)) { m ->
            val data = runCatching { java.util.Base64.getMimeDecoder().decode(m.groupValues[3]) }.getOrNull() ?: return@replace "<draw:image${m.groupValues[1]}>"
            val ext = when {
                data.size > 3 && data[0] == 0x89.toByte() && data[1] == 'P'.code.toByte() -> "png"
                data.size > 2 && data[0] == 0xFF.toByte() && data[1] == 0xD8.toByte() -> "jpg"
                data.size > 3 && data[0] == 'G'.code.toByte() && data[1] == 'I'.code.toByte() -> "gif"
                else -> "bin"
            }
            val path = "Pictures/flat${++n}.$ext"
            out[path] = data
            val attrs = m.groupValues[1].replace(Regex("""\sxlink:href\s*=\s*("[^"]*"|'[^']*')"""), "")
            "<draw:image$attrs xlink:href=\"$path\">"
        }
        // Embedded objects (charts) are whole documents inside a draw:object; in a package each is its own folder ("Object 1/").
        val body = StringBuilder(); var pos = 0; var objects = 0
        while (true) {
            val o = xml.indexOf("<draw:object", pos).takeIf { it >= 0 && !xml.startsWith("<draw:object-ole", it) } ?: break
            val tagEnd = xml.indexOf('>', o); if (tagEnd < 0) break
            val close = xml.indexOf("</draw:object>", tagEnd)
            val inner = xml.indexOf("<office:document", tagEnd)
            if (xml[tagEnd - 1] == '/' || close < 0 || inner < 0 || inner > close) { body.append(xml, pos, tagEnd + 1); pos = tagEnd + 1; continue }
            val docEnd = matchingEnd(xml, inner)
            if (docEnd < 0) break
            val name = "Object ${++objects}"
            split(xml.substring(inner, docEnd), "$name/", out)
            val attrs = xml.substring(o + "<draw:object".length, tagEnd).replace(Regex("""\sxlink:href\s*=\s*("[^"]*"|'[^']*')"""), "")
            body.append(xml, pos, o).append("<draw:object").append(attrs).append(" xlink:href=\"./").append(name).append("\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\">")
            pos = xml.indexOf("</draw:object>", docEnd).let { if (it < 0) docEnd else it }
        }
        body.append(xml, pos, xml.length)
        split(body.toString(), "", out)
        val head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        out["META-INF/manifest.xml"] = (head + "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">" +
            "<manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"${mimeOf(kind)}\"/>" +
            out.keys.filter { it.startsWith("Object ") && it.endsWith("/content.xml") }.joinToString("") { "<manifest:file-entry manifest:full-path=\"${it.removeSuffix("content.xml")}\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\"/>" } +
            out.keys.filter { it != "mimetype" }.joinToString("") { "<manifest:file-entry manifest:full-path=\"$it\" manifest:media-type=\"${if (it.endsWith(".xml")) "text/xml" else "image/" + it.substringAfterLast('.').replace("jpg", "jpeg")}\"/>" } +
            "</manifest:manifest>").toByteArray()
        return out
    }

    /** Index just past the </office:document> that closes the one opening at [start], counting nested documents. */
    private fun matchingEnd(xml: String, start: Int): Int {
        var depth = 0; var i = start
        while (i < xml.length) {
            val open = xml.indexOf("<office:document", i).let { if (it < 0) Int.MAX_VALUE else it }
            val shut = xml.indexOf("</office:document>", i).let { if (it < 0) return -1 else it }
            if (open < shut) {
                val c = xml.getOrNull(open + "<office:document".length)
                if (c == ' ' || c == '>' || c == '\n' || c == '\t' || c == '\r') depth++
                i = open + 1
            } else { depth--; i = shut + "</office:document>".length; if (depth == 0) return i }
        }
        return -1
    }

    /** Writes [xml] (one office:document) as content.xml, styles.xml, meta.xml and settings.xml under [prefix]. */
    private fun split(xml: String, prefix: String, out: MutableMap<String, ByteArray>) {
        val start = Regex("<office:document\\b([^>]*)>").find(xml) ?: throw java.io.IOException("Not an OpenDocument file")
        val attrs = start.groupValues[1].replace(Regex("""\soffice:mimetype\s*=\s*("[^"]*"|'[^']*')"""), "")
        fun part(tag: String): String {
            val a = xml.indexOf("<office:$tag"); if (a < 0) return ""
            val gt = xml.indexOf('>', a); if (gt < 0) return ""
            if (xml[gt - 1] == '/') return xml.substring(a, gt + 1)
            val end = xml.indexOf("</office:$tag>", a); if (end < a) return ""
            return xml.substring(a, end + "</office:$tag>".length)
        }
        val head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        val fonts = part("font-face-decls"); val auto = part("automatic-styles")
        out[prefix + "content.xml"] = (head + "<office:document-content$attrs>" + part("scripts") + fonts + auto + part("body") + "</office:document-content>").toByteArray()
        out[prefix + "styles.xml"] = (head + "<office:document-styles$attrs>" + fonts + part("styles") + auto + part("master-styles") + "</office:document-styles>").toByteArray()
        part("meta").takeIf { it.isNotEmpty() }?.let { out[prefix + "meta.xml"] = (head + "<office:document-meta$attrs>" + it + "</office:document-meta>").toByteArray() }
        part("settings").takeIf { it.isNotEmpty() }?.let { out[prefix + "settings.xml"] = (head + "<office:document-settings$attrs>" + it + "</office:document-settings>").toByteArray() }
    }

    /** The flat document as a zipped package (for readers that take package bytes). */
    fun toZip(bytes: ByteArray): ByteArray {
        val bos = java.io.ByteArrayOutputStream()
        java.util.zip.ZipOutputStream(bos).use { z ->
            for ((name, data) in toPackage(bytes)) { z.putNextEntry(java.util.zip.ZipEntry(name)); z.write(data); z.closeEntry() }
        }
        return bos.toByteArray()
    }

    fun mimeOf(kind: String) = "application/vnd.oasis.opendocument." + when (kind) { "odt" -> "text"; "odp" -> "presentation"; else -> "spreadsheet" }
}
