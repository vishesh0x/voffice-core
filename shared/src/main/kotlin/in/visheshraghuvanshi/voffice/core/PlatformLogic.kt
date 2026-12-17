package `in`.visheshraghuvanshi.voffice.core

import java.io.InputStream
import java.io.OutputStream

/** How a file list is ordered on Home / in a folder. Pure logic so every platform sorts the same way. */
enum class FileSort { DATE_DESC, DATE_ASC, NAME_ASC, NAME_DESC, SIZE_DESC, SIZE_ASC, TYPE }

/** Sorts [items] by [order]; name comparison is case-insensitive and numeric-aware ("file2" before "file10").
 *  The ordering logic is in the Rust core (`rust/core/src/platform_logic.rs`). */
fun <T> sortFiles(
    items: List<T>,
    order: FileSort,
    name: (T) -> String,
    size: (T) -> Long,
    time: (T) -> Long,
    type: (T) -> String = { name(it).substringAfterLast('.', "").lowercase() },
): List<T> {
    val idx = documents.core.fileSortOrder(
        items.map(name), items.map(size), items.map(time), items.map(type), order.ordinal,
    )
    return idx.map { items[it] }
}

/** Zero-pads digit runs so plain string comparison orders numbers naturally. */
internal fun naturalKey(s: String): String = documents.core.naturalKey(s)

/** Every whitespace-separated token of [query] must appear in [name] (case-insensitive); blank query matches all. */
fun nameMatches(name: String, query: String): Boolean = documents.core.nameMatches(name, query)

/**
 * Bounded multi-step undo/redo stack for platform-level actions (file operations, settings).
 * Editors keep their own document histories; this is the shared, testable core for everything else.
 * [record] stores the state *before* a change; a new change clears the redo stack.
 */
class UndoStack<T>(private val limit: Int = 100) {
    private val undos = ArrayDeque<T>()
    private val redos = ArrayDeque<T>()
    val canUndo: Boolean get() = undos.isNotEmpty()
    val canRedo: Boolean get() = redos.isNotEmpty()
    val undoDepth: Int get() = undos.size
    val redoDepth: Int get() = redos.size

    fun record(stateBefore: T) {
        undos.addLast(stateBefore)
        while (undos.size > limit) undos.removeFirst()
        redos.clear()
    }

    /** Returns the state to restore, remembering [current] for redo; null when nothing to undo. */
    fun undo(current: T): T? {
        val prev = undos.removeLastOrNull() ?: return null
        redos.addLast(current)
        return prev
    }

    fun redo(current: T): T? {
        val next = redos.removeLastOrNull() ?: return null
        undos.addLast(current)
        return next
    }

    fun clear() { undos.clear(); redos.clear() }
}

/** One file going into / coming out of an archive. */
data class ArchiveEntry(val name: String, val bytes: ByteArray) {
    override fun equals(other: Any?) = other is ArchiveEntry && name == other.name && bytes.contentEquals(other.bytes)
    override fun hashCode() = 31 * name.hashCode() + bytes.contentHashCode()
}

/**
 * Zip/unzip for the file manager, with the safety limits a hostile archive needs:
 * entry count, per-file and total size caps, and no path traversal ("zip slip") — entry names are
 * reduced to a safe relative path and anything escaping is dropped.
 */
object ZipFiles {
    const val MAX_ENTRIES = 512
    const val MAX_ENTRY_BYTES = 64L * 1024 * 1024
    const val MAX_TOTAL_BYTES = 256L * 1024 * 1024

    /** A name safe to write inside a folder: no leading slash/drive, no "..", no backslashes, no control chars. */
    fun safeEntryName(raw: String): String? = documents.core.safeEntryName(raw)

    /** Writes [entries] as a zip. Duplicate names are made unique ("a.txt", "a (1).txt"); unsafe names are skipped. Returns files written. */
    fun zip(entries: List<ArchiveEntry>, out: OutputStream): Int {
        val r = documents.core.zipWrite(entries.map { it.name }, entries.map { it.bytes })
        r.error?.let { throw java.io.IOException(it) }
        out.write(r.bytes)
        return r.written
    }

    /**
     * Reads a zip fully (bounded). Throws [java.io.IOException] when a limit is exceeded, so a zip bomb
     * fails with a message instead of filling the disk. Directory entries are skipped.
     */
    fun unzip(input: InputStream): List<ArchiveEntry> {
        // Bounded read: a hostile archive must not fill memory before the Rust caps even run.
        val buf = java.io.ByteArrayOutputStream(); val chunk = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(chunk); if (n < 0) break
            if (buf.size() + n > 300_000_000) throw java.io.IOException("The archive is too large to extract")
            buf.write(chunk, 0, n)
        }
        val r = documents.core.zipRead(buf.toByteArray())
        r.error?.let { throw java.io.IOException(it) }
        return r.entries.map { ArchiveEntry(it.name, it.bytes) }
    }

    /**
     * [name] made unique against [taken] (case-insensitive, "a.txt" -> "a (1).txt"), and added to [taken].
     * The name is used as given; callers pass an already-safe name.
     */
    fun dedupeName(name: String, taken: MutableSet<String>): String {
        if (taken.add(name.lowercase())) return name
        val dot = name.lastIndexOf('.')
        val base = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        var i = 1
        while (true) {
            val cand = "$base ($i)$ext"
            if (taken.add(cand.lowercase())) return cand
            i++
        }
    }

    /**
     * Writes a zip from lazily-opened streams, copying in chunks so a large selection is never held in memory.
     * Entries that cannot be opened are skipped; duplicate/unsafe names follow [zip]'s rules. Returns files written.
     * (Streaming stays in Kotlin: the Rust writer takes whole entries.)
     */
    fun zipStreaming(entries: List<Pair<String, () -> InputStream>>, out: OutputStream): Int {
        val taken = mutableSetOf<String>()
        var written = 0
        java.util.zip.ZipOutputStream(out).use { zos ->
            val chunk = ByteArray(64 * 1024)
            for ((rawName, open) in entries) {
                val safe = safeEntryName(rawName) ?: continue
                val name = dedupeName(safe, taken)
                val input = try { open() } catch (_: Exception) { continue }
                input.use { ins ->
                    zos.putNextEntry(java.util.zip.ZipEntry(name))
                    while (true) {
                        val n = ins.read(chunk); if (n < 0) break
                        zos.write(chunk, 0, n)
                    }
                    zos.closeEntry()
                }
                written++
            }
        }
        return written
    }

    fun isZip(name: String, head: ByteArray): Boolean = documents.core.isZip(name, head)
}

/** Imported user fonts (.ttf/.otf): validation by magic bytes, never by extension alone. */
object FontFiles {
    /** True for TrueType, OpenType/CFF, TrueType Collection and legacy 'true'/'typ1' sfnt flavours. */
    fun isFont(head: ByteArray): Boolean = documents.core.fontIs(head)

    fun extensionFor(head: ByteArray, name: String): String = documents.core.fontExtension(head, name)

    /**
     * Best-effort family name from the sfnt 'name' table (nameID 1, preferring Windows UTF-16BE then Mac ASCII).
     * Returns null when the table is absent/unparseable; callers fall back to the file name.
     */
    fun familyName(bytes: ByteArray): String? = documents.core.fontFamilyName(bytes)
}
