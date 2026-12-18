package `in`.visheshraghuvanshi.voffice.office

import org.xmlpull.v1.XmlPullParserFactory
import org.xmlpull.v1.XmlPullParser
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.util.zip.ZipInputStream

/**
 * Tiny DOM over XmlPullParser, enough for OOXML (prefixes are kept: "w:p", "a:t"...).
 *
 * What stays in this file is the platform seam: the pull parser itself, the DOM model its remaining readers
 * (legacy .ppt, slide glue) walk, and bounded stream/zip-container reading. The flat-OpenDocument conversion
 * and every classification decision are in the Rust core.
 */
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
    if (documents.core.packageHeadIsFlat(head)) {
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
 * [toPackage] gives the entries a zipped package would have, so every ODF reader takes it unchanged. The conversion
 * is in the Rust core (`office_more.rs`); zipping the result back up stays here with the other stream work.
 */
object FlatOdf {
    /** "odt", "odp" or "ods" when [bytes] is a flat OpenDocument file, otherwise null. Only the start is looked at. */
    fun kind(bytes: ByteArray): String? = documents.core.flatOdfKind(bytes)

    /** The package entries a zipped document would have, in package order (converted by the Rust core). */
    fun toPackage(bytes: ByteArray): Map<String, ByteArray> = try {
        val out = LinkedHashMap<String, ByteArray>()
        for (e in documents.core.flatOdfPackage(bytes)) out[e.name] = e.bytes
        out
    } catch (e: documents.core.CoreException) {
        throw java.io.IOException(e.message, e)
    }

    /** The flat document as a zipped package (for readers that take package bytes). */
    fun toZip(bytes: ByteArray): ByteArray {
        val bos = java.io.ByteArrayOutputStream()
        java.util.zip.ZipOutputStream(bos).use { z ->
            for ((name, data) in toPackage(bytes)) { z.putNextEntry(java.util.zip.ZipEntry(name)); z.write(data); z.closeEntry() }
        }
        return bos.toByteArray()
    }

    fun mimeOf(kind: String): String = documents.core.flatOdfMime(kind)
}
