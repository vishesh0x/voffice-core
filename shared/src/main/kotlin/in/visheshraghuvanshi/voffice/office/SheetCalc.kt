package `in`.visheshraghuvanshi.voffice.office

import documents.core.BookEngine
import documents.core.CellEntry
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The link between the editable [Sheet]s and the Rust workbook engine (rust/core/src/book.rs) that calculates them. Each workbook
 * (or a sheet that belongs to none) has one native [BookEngine]. Typed cells are sent to it as they change; edits that replace many
 * cells (undo, structural edits, renames) send the whole sheet again. The engine is built lazily, on the first formula value asked
 * for, so a sheet without formulas never copies its cells into native memory.
 */
internal object SheetCalc {
    /** Serialises every call into the native engines and the bookkeeping below. */
    val lock = Any()

    /** Above this many single-cell changes the whole sheet is sent instead (one bulk call is cheaper). */
    private const val MAX_PENDING = 20_000

    /** What a sheet changed since the engine last saw it. Written from the UI thread, read under [lock]. */
    class Changes {
        private val pending = LinkedHashMap<Long, String>()
        private var full = true
        /** The engine that last received this sheet. */
        internal var syncedTo: Native? = null
        @Synchronized fun edited(k: Long, v: String) { if (full) return; pending[k] = v; if (pending.size > MAX_PENDING) all() }
        @Synchronized fun all() { full = true; pending.clear() }
        @Synchronized internal fun clean(to: Native) { full = false; pending.clear(); syncedTo = to }
        /** The changes to send: null when the whole sheet must go (or went to another engine); clears them. */
        @Synchronized internal fun take(to: Native): List<CellEntry>? {
            if (full || syncedTo !== to) return null
            val out = pending.map { (k, v) -> CellEntry((k shr 20).toUInt(), (k and 0xFFFFF).toUInt(), v) }
            pending.clear()
            return out
        }
    }

    internal class Native(standalone: Boolean) {
        val engine = BookEngine(standalone)
        var order: List<Sheet> = emptyList()
        var names: List<String> = emptyList()
        /** The workbook names last sent to the engine (null = none sent yet). */
        var sentNames: Map<String, String>? = null
    }

    private val books = java.util.WeakHashMap<Workbook, Native>()
    private val alone = java.util.WeakHashMap<Sheet, Native>()

    /** Sends every pending change of [s]'s workbook to its engine; returns the engine and [s]'s index there. Call under [lock]. */
    private fun sync(s: Sheet): Pair<Native, Int> {
        val wb = s.book?.takeIf { b -> b.sheets.any { it === s } }
        val list: List<Sheet> = wb?.sheets?.toList() ?: listOf(s)
        val n = if (wb != null) books.getOrPut(wb) { Native(false) } else alone.getOrPut(s) { Native(true) }
        val names = list.map { it.name }
        if (n.order.size != list.size || n.order.indices.any { n.order[it] !== list[it] }) {
            n.engine.reset(names); n.order = list; n.names = names
            list.forEach { it.calc.all() }
        } else if (names != n.names) { n.engine.rename(names); n.names = names }
        // Workbook names (named ranges, constants, LAMBDAs) for formula evaluation; resent whenever they change.
        val wbNames: Map<String, String> = wb?.names?.toMap() ?: emptyMap()
        if (wbNames != n.sentNames) {
            n.engine.setNames(wbNames.keys.toList(), wbNames.values.toList())
            n.sentNames = wbNames
        }
        list.forEachIndexed { i, sh ->
            val changes = sh.calc.take(n)
            when {
                changes == null -> { putCells(n.engine, i, sh); sh.calc.clean(n) }
                changes.isNotEmpty() -> n.engine.setCells(i.toUInt(), changes)
            }
        }
        return n to list.indexOfFirst { it === s }
    }

    /** Sends the cells of [sh] (formats are not needed to calculate). */
    private fun putCells(e: BookEngine, i: Int, sh: Sheet) {
        documents.core.SheetEngine().use { one ->
            one.load(sh.cells.map { (k, v) -> CellEntry((k shr 20).toUInt(), (k and 0xFFFFF).toUInt(), v) })
            one.setName(sh.name)
            e.putSheet(i.toUInt(), one)
        }
    }

    /** The values of every formula cell of [s], by cell key. */
    fun values(s: Sheet): Map<Long, Any> = synchronized(lock) {
        val (n, i) = sync(s)
        decode(n.engine.formulaValues(i.toUInt()))
    }

    /**
     * Runs a structural [op] (insert or delete a row or column, sort) on [s] in the engine and copies the result back: cells, formats,
     * merges, charts, filters, rules and widths all move there by the same rules.
     */
    fun edit(s: Sheet, op: (BookEngine, UInt) -> Unit) {
        synchronized(lock) {
            val (n, i) = sync(s)
            RustCore.engineFor(s).use { n.engine.putSheet(i.toUInt(), it) }
            op(n.engine, i.toUInt())
            n.engine.sheet(i.toUInt()).use { RustCore.copyInto(it, s) }
            s.calc.clean(n)
        }
        s.changedAll()
    }

    /** Reads [buf] from BookEngine.formula_values: per cell its row and column (u32) and a tagged value, little-endian. */
    private fun decode(buf: ByteArray): Map<Long, Any> {
        val b = ByteBuffer.wrap(buf).order(ByteOrder.LITTLE_ENDIAN)
        val out = HashMap<Long, Any>()
        fun text(): String { val len = b.int; val t = String(buf, b.position(), len, Charsets.UTF_8); b.position(b.position() + len); return t }
        while (b.hasRemaining()) {
            val r = b.int.toLong(); val c = b.int.toLong()
            out[(r shl 20) or c] = when (val tag = b.get().toInt()) {
                0 -> b.double
                1 -> text()
                2 -> b.get().toInt() != 0
                3 -> SheetErr(text())
                else -> error("bad value tag $tag")
            }
        }
        return out
    }
}
