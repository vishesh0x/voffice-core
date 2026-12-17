package `in`.visheshraghuvanshi.voffice.office

import java.io.IOException

/** Minimal OLE2 / Compound File reader (enough to pull streams out of .doc / .xls / .ppt). */
class Cfb(private val b: ByteArray) {
    private fun u16(o: Int) = if (o < 0 || o + 2 > b.size) throw IOException("Broken legacy Office file") else (b[o].toInt() and 0xFF) or ((b[o + 1].toInt() and 0xFF) shl 8)
    private fun i32(o: Int) = u16(o) or (u16(o + 2) shl 16)
    private val ssz: Int
    private val msz: Int
    private val cutoff: Int
    private val fat = ArrayList<Int>()
    private var miniFat = IntArray(0)
    private var mini = ByteArray(0)
    private class Ent(val name: String, val type: Int, val start: Int, val size: Int)
    private val ents = ArrayList<Ent>()

    init {
        if (b.size < 512 || b[0] != 0xD0.toByte() || b[1] != 0xCF.toByte()) throw IOException("Not a legacy Office file")
        // The format allows 512- or 4096-byte sectors and 64-byte mini sectors only; anything else is corrupt (or hostile).
        val sShift = u16(0x1E); val mShift = u16(0x20)
        if (sShift != 9 && sShift != 12 || mShift != 6) throw IOException("Unsupported legacy Office file")
        ssz = 1 shl sShift; msz = 1 shl mShift
        val sectors = b.size / ssz   // upper bound for the length of any valid chain
        val dirStart = i32(0x30); cutoff = i32(0x38); val miniStart = i32(0x3C); val nDifat = i32(0x48)
        val fatSecs = ArrayList<Int>()
        for (i in 0 until 109) { val s = i32(0x4C + i * 4); if (s >= 0) fatSecs += s }
        var d = i32(0x44); var guard = 0
        while (d >= 0 && guard++ < minOf(nDifat, sectors) + 1) {
            val off = (d + 1L) * ssz
            if (off + ssz > b.size) break
            for (i in 0 until ssz / 4 - 1) { val s = i32(off.toInt() + i * 4); if (s >= 0) fatSecs += s }
            d = i32(off.toInt() + ssz - 4)
        }
        for (s in fatSecs) { val off = (s + 1L) * ssz; if (off + ssz > b.size) continue; for (i in 0 until ssz / 4) fat += i32(off.toInt() + i * 4) }
        val dir = chain(dirStart)
        for (o in 0 until dir.size / 128) {
            val e = o * 128; val nl = ((dir[e + 0x40].toInt() and 0xFF) or ((dir[e + 0x41].toInt() and 0xFF) shl 8)).coerceIn(0, 64)
            val name = String(dir, e, (nl - 2).coerceAtLeast(0), Charsets.UTF_16LE)
            fun di(x: Int) = (dir[e + x].toInt() and 0xFF) or ((dir[e + x + 1].toInt() and 0xFF) shl 8) or ((dir[e + x + 2].toInt() and 0xFF) shl 16) or ((dir[e + x + 3].toInt() and 0xFF) shl 24)
            ents += Ent(name, dir[e + 0x42].toInt(), di(0x74), di(0x78))
        }
        ents.firstOrNull { it.type == 5 }?.let { mini = chain(it.start) }
        val mf = chain(miniStart)
        miniFat = IntArray(mf.size / 4) { k -> (mf[k * 4].toInt() and 0xFF) or ((mf[k * 4 + 1].toInt() and 0xFF) shl 8) or ((mf[k * 4 + 2].toInt() and 0xFF) shl 16) or ((mf[k * 4 + 3].toInt() and 0xFF) shl 24) }
    }

    /** Follows a sector chain. Each sector is visited at most once, so a looping chain in a corrupt file cannot grow without bound. */
    private fun chain(start: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream(); var s = start
        val seen = java.util.BitSet()
        while (s >= 0 && s < fat.size && !seen[s]) {
            seen.set(s)
            val off = (s + 1L) * ssz
            if (off >= b.size) break
            out.write(b, off.toInt(), minOf(ssz.toLong(), b.size - off).toInt()); s = fat[s]
        }
        return out.toByteArray()
    }

    fun open(name: String): ByteArray? {
        val e = ents.firstOrNull { it.type == 2 && it.name.equals(name, true) } ?: return null
        if (e.size < 0) return null
        if (e.size < cutoff) {
            val out = java.io.ByteArrayOutputStream(); var s = e.start
            val seen = java.util.BitSet()
            while (s >= 0 && s < miniFat.size && !seen[s]) {
                seen.set(s)
                val off = s.toLong() * msz; if (off >= mini.size) break
                out.write(mini, off.toInt(), minOf(msz.toLong(), mini.size - off).toInt()); s = miniFat[s]
            }
            return out.toByteArray().copyOf(e.size.coerceAtMost(out.size()))
        }
        return chain(e.start).let { it.copyOf(minOf(e.size, it.size)) }
    }
}

/** Read-only extraction from legacy binary formats: text, values, formulas (.xls) and bold/italic/underline (.doc). */
object Legacy {
    /** Upper bound on the text taken from one .doc file (about 20 MB of UTF-16), far above any real document. */
    private const val MAX_DOC_CHARS = 10_000_000
    private fun u16(b: ByteArray, o: Int) = (b[o].toInt() and 0xFF) or ((b[o + 1].toInt() and 0xFF) shl 8)
    private fun i32(b: ByteArray, o: Int) = u16(b, o) or (u16(b, o + 2) shl 16)
    private val cp1252 = charset("windows-1252")

    // ---------------------------------------------------------------- .doc
    fun readDoc(bytes: ByteArray): DocModel {
        val cfb = Cfb(bytes)
        val wd = cfb.open("WordDocument") ?: throw IOException("Not a Word document")
        if (u16(wd, 0) != 0xA5EC) throw IOException("Unsupported Word version")
        val tbl = cfb.open(if (u16(wd, 0x0A) and 0x0200 != 0) "1Table" else "0Table") ?: throw IOException("Broken Word document")
        val fcClx = i32(wd, 0x1A2); var pos = fcClx
        if (fcClx <= 0 || fcClx >= tbl.size) throw IOException("Unsupported Word document")
        while (pos < tbl.size && tbl[pos].toInt() == 1) pos += 3 + u16(tbl, pos + 1)
        if (pos >= tbl.size || tbl[pos].toInt() != 2) throw IOException("Unsupported Word document")
        val lcb = i32(tbl, pos + 1); val plc = pos + 5
        if (lcb < 16 || plc.toLong() + lcb > tbl.size) throw IOException("Broken Word document")
        val n = (lcb - 4) / 12
        // ccpText from the file, capped: pieces may point at the same bytes, so without a cap a crafted file could expand without bound.
        val limit = i32(wd, 0x4C).let { if (it <= 0) MAX_DOC_CHARS else minOf(it, MAX_DOC_CHARS) }
        val sb = StringBuilder(); val pieces = ArrayList<IntArray>() // cpStart, cpEnd, byteStart, bytesPerChar
        for (i in 0 until n) {
            val cs = i32(tbl, plc + 4 * i); val ce = i32(tbl, plc + 4 * (i + 1))
            val fcRaw = i32(tbl, plc + 4 * (n + 1) + 8 * i + 2)
            val compressed = fcRaw and 0x40000000 != 0; val fc = fcRaw and 0x3FFFFFFF
            val len = (ce - cs).coerceAtLeast(0)
            if (compressed) { val o = fc / 2; if (o + len <= wd.size) { pieces += intArrayOf(sb.length, sb.length + len, o, 1); sb.append(String(wd, o, len, cp1252)) } }
            else if (fc + len * 2 <= wd.size) { pieces += intArrayOf(sb.length, sb.length + len, fc, 2); sb.append(String(wd, fc, len * 2, Charsets.UTF_16LE)) }
            if (sb.length >= limit) break
        }
        val text = sb.toString().let { if (it.length > limit) it.substring(0, limit) else it }
        val flags = try { docCharFlags(wd, tbl, pieces, text.length) } catch (_: Exception) { ByteArray(text.length) }
        val out = StringBuilder(); val outFlags = ArrayList<Byte>(); var inField = false
        fun put(c: Char, f: Byte) { out.append(c); outFlags.add(f) }
        for ((i, ch) in text.withIndex()) {
            val f = flags[i]
            when {
                ch == '\u0013' -> inField = true
                ch == '\u0014' -> inField = false
                ch == '\u0015' -> {}
                inField -> {}
                ch == '\u0007' -> put('\t', f)
                ch == '\u000b' -> put(' ', f)
                ch == '\r' -> put('\n', f)
                ch == '\u000c' || ch.code < 32 && ch != '\t' && ch != '\n' -> {}
                else -> put(ch, f)
            }
        }
        // Split into paragraphs, grouping characters with identical bold/italic/underline into runs.
        val paras = ArrayList<Para>(); var start = 0; val all = out.toString()
        while (start <= all.length) {
            var end = all.indexOf('\n', start); if (end < 0) end = all.length
            val runs = ArrayList<Run>(); var k = start
            while (k < end) { val f = outFlags[k].toInt(); var m = k + 1; while (m < end && outFlags[m].toInt() == f) m++
                runs += Run(all.substring(k, m), f and 1 != 0, f and 2 != 0, f and 4 != 0); k = m }
            paras += Para(PStyle.BODY, runs)
            start = end + 1
        }
        return DocModel(paras)
    }

    /** Character formatting from the CHPX bin tables: bold (sprmCFBold), italic, underline per character position. */
    private fun docCharFlags(wd: ByteArray, tbl: ByteArray, pieces: List<IntArray>, total: Int): ByteArray {
        val flags = ByteArray(total)
        val fc = i32(wd, 0xFA); val lcb = i32(wd, 0xFE)
        if (fc <= 0 || lcb < 12 || fc + lcb > tbl.size) return flags
        val n = (lcb - 4) / 8
        for (k in 0 until n) {
            val page = (i32(tbl, fc + 4 * (n + 1) + 4 * k) and 0x3FFFFF) * 512
            if (page < 0 || page + 512 > wd.size) continue
            val crun = wd[page + 511].toInt() and 0xFF
            for (j in 0 until crun) {
                val fs = i32(wd, page + 4 * j); val fe = i32(wd, page + 4 * (j + 1))
                val off = (wd[page + 4 * (crun + 1) + j].toInt() and 0xFF) * 2
                if (off == 0 || page + off >= page + 511) continue
                val cb = wd[page + off].toInt() and 0xFF
                var f = 0; var q = page + off + 1; val end = minOf(q + cb, page + 511)
                while (q + 2 <= end) {
                    val op = u16(wd, q); q += 2
                    val size = when (op shr 13) { 0, 1 -> 1; 2, 4, 5 -> 2; 3 -> 4; 7 -> 3; else -> { if (q >= end) break; (wd[q].toInt() and 0xFF) + 1 } }
                    if (q + size > end) break
                    val v = wd[q].toInt() and 0xFF
                    when (op) {
                        0x0835 -> f = if (v == 1) f or 1 else if (v == 0) f and 1.inv() else f
                        0x0836 -> f = if (v == 1) f or 2 else if (v == 0) f and 2.inv() else f
                        0x2A3E -> f = if (v != 0) f or 4 else f and 4.inv()
                    }
                    q += size
                }
                if (f == 0) continue
                for (pc in pieces) {
                    val ps = pc[2]; val pe = ps + (pc[1] - pc[0]) * pc[3]
                    val a = maxOf(fs, ps); val b = minOf(fe, pe)
                    if (a >= b) continue
                    val from = pc[0] + (a - ps) / pc[3]; val to = pc[0] + (b - ps) / pc[3]
                    for (x in from until minOf(to, total)) flags[x] = (flags[x].toInt() or f).toByte()
                }
            }
        }
        return flags
    }

    // ---------------------------------------------------------------- .xls (BIFF8)
    private class Sst(val chunks: List<ByteArray>) {
        var ci = 0; var p = 0
        fun ensure() { if (p >= chunks[ci].size && ci + 1 < chunks.size) { ci++; p = 0 } }
        fun u8(): Int { ensure(); return chunks[ci][p++].toInt() and 0xFF }
        fun u16(): Int = u8() or (u8() shl 8)
        fun u32(): Int = u16() or (u16() shl 16)
        fun skip(n0: Int) { var n = n0; while (n > 0) { if (p >= chunks[ci].size) { if (ci + 1 >= chunks.size) return; ci++; p = 0 }; val k = minOf(n, chunks[ci].size - p); p += k; n -= k } }
        fun string(): String {
            val cch = u16(); val flags = u8(); val rich = if (flags and 8 != 0) u16() else 0; val ext = if (flags and 4 != 0) u32() else 0
            var hi = flags and 1 != 0; var left = cch; val sb = StringBuilder()
            while (left > 0) {
                if (p >= chunks[ci].size) { if (ci + 1 >= chunks.size) break; ci++; p = 0; hi = (chunks[ci][p++].toInt() and 1) != 0 }
                val per = if (hi) 2 else 1; val take = minOf(left, (chunks[ci].size - p) / per).coerceAtLeast(0)
                if (take == 0) { p = chunks[ci].size; continue }
                sb.append(if (hi) String(chunks[ci], p, take * 2, Charsets.UTF_16LE) else String(chunks[ci], p, take, Charsets.ISO_8859_1))
                p += take * per; left -= take
            }
            skip(rich * 4 + ext)
            return sb.toString()
        }
    }

    private fun rk(v: Int): Double {
        var d = if (v and 2 != 0) (v shr 2).toDouble() else java.lang.Double.longBitsToDouble((v.toLong() and 0xFFFFFFFCL) shl 32)
        if (v and 1 != 0) d /= 100.0
        return d
    }

    // BIFF8 formula tokens (ptg) -> formula text the Sheet engine understands. Returns null for anything unsupported
    // (shared formulas, 3-D refs, names, array formulas, unknown functions): the caller then keeps the cached value.
    private val xlsFuncs = mapOf(0 to "COUNT", 1 to "IF", 4 to "SUM", 5 to "AVERAGE", 6 to "MIN", 7 to "MAX", 20 to "SQRT", 24 to "ABS", 27 to "ROUND",
        32 to "LEN", 36 to "AND", 37 to "OR", 38 to "NOT", 39 to "MOD", 112 to "LOWER", 113 to "UPPER", 169 to "COUNTA", 336 to "CONCATENATE", 337 to "POWER")
    private val xlsFixedArgs = mapOf(20 to 1, 24 to 1, 27 to 2, 32 to 1, 38 to 1, 39 to 2, 112 to 1, 113 to 1, 337 to 2)

    internal fun decodeXlsFormula(b: ByteArray, start: Int, cce: Int): String? {
        class E(val s: String, val prec: Int)
        val st = ArrayList<E>(); var p = start; val end = start + cce
        fun ref(o: Int): String { val row = u16(b, o); val col = u16(b, o + 2); return (if (col and 0x4000 != 0) "" else "$") + colName(col and 0x3FFF) + (if (col and 0x8000 != 0) "" else "$") + (row + 1) }
        try {
            while (p < end) {
                val t = b[p++].toInt() and 0xFF
                when (t) {
                    0x1E -> { st += E(u16(b, p).toString(), 9); p += 2 }
                    0x1F -> { st += E(fmt(java.lang.Double.longBitsToDouble((i32(b, p).toLong() and 0xFFFFFFFFL) or (i32(b, p + 4).toLong() shl 32))), 9); p += 8 }
                    0x1D -> { st += E(if (b[p].toInt() != 0) "TRUE" else "FALSE", 9); p += 1 }
                    0x17 -> { val n = b[p].toInt() and 0xFF; val hi = b[p + 1].toInt() and 1 != 0
                        val txt = if (hi) String(b, p + 2, n * 2, Charsets.UTF_16LE) else String(b, p + 2, n, Charsets.ISO_8859_1)
                        if (txt.contains('"')) return null
                        st += E("\"$txt\"", 9); p += 2 + if (hi) n * 2 else n }
                    0x16 -> st += E("", 9)
                    0x24, 0x44, 0x64 -> { st += E(ref(p), 9); p += 4 }
                    0x25, 0x45, 0x65 -> { val r1 = u16(b, p); val r2 = u16(b, p + 2); val c1 = u16(b, p + 4); val c2 = u16(b, p + 6)
                        fun one(r: Int, c: Int) = (if (c and 0x4000 != 0) "" else "$") + colName(c and 0x3FFF) + (if (c and 0x8000 != 0) "" else "$") + (r + 1)
                        st += E(one(r1, c1) + ":" + one(r2, c2), 9); p += 8 }
                    0x15 -> { val e = st.removeAt(st.lastIndex); st += E("(" + e.s + ")", 9) }
                    0x12 -> { val e = st.removeAt(st.lastIndex); st += E("+" + e.s, 6) }
                    0x13 -> { val e = st.removeAt(st.lastIndex); st += E("-" + e.s, 6) }
                    0x14 -> { val e = st.removeAt(st.lastIndex); st += E("(" + e.s + "/100)", 9) }
                    in 0x03..0x0E -> {
                        val (op, prec) = when (t) { 0x03 -> "+" to 3; 0x04 -> "-" to 3; 0x05 -> "*" to 4; 0x06 -> "/" to 4; 0x07 -> "^" to 5; 0x08 -> "&" to 2
                            0x09 -> "<" to 1; 0x0A -> "<=" to 1; 0x0B -> "=" to 1; 0x0C -> ">=" to 1; 0x0D -> ">" to 1; else -> "<>" to 1 }
                        val r = st.removeAt(st.lastIndex); val l = st.removeAt(st.lastIndex)
                        st += E((if (l.prec < prec) "(" + l.s + ")" else l.s) + op + (if (r.prec <= prec) "(" + r.s + ")" else r.s), prec)
                    }
                    0x19 -> { val k = b[p].toInt() and 0xFF
                        when {
                            k and 0x10 != 0 -> { val e = st.removeAt(st.lastIndex); st += E("SUM(" + e.s + ")", 9); p += 3 }
                            k and 0x04 != 0 -> p += 3 + (u16(b, p + 1) + 1) * 2
                            else -> p += 3
                        } }
                    0x21, 0x22 -> {
                        val fixed = t == 0x21
                        val id: Int; val argc: Int
                        if (fixed) { id = u16(b, p); p += 2; argc = xlsFixedArgs[id] ?: if (id == 19) 0 else return null }
                        else { argc = b[p].toInt() and 0x7F; id = u16(b, p + 1) and 0x7FFF; p += 3 }
                        val name = xlsFuncs[id] ?: return null
                        if (st.size < argc) return null
                        val args = ArrayList<E>(); repeat(argc) { args.add(0, st.removeAt(st.lastIndex)) }
                        st += E(name + "(" + args.joinToString(",") { it.s } + ")", 9)
                    }
                    else -> return null
                }
            }
        } catch (_: Exception) { return null }
        return if (st.size == 1 && p == end) st[0].s else null
    }

    /** BIFF error codes; an error cell keeps its code as text, as the .xlsx reader does. */
    private val xlsErrors = mapOf(0x00 to "#NULL!", 0x07 to "#DIV/0!", 0x0F to "#VALUE!", 0x17 to "#REF!", 0x1D to "#NAME?", 0x24 to "#NUM!", 0x2A to "#N/A")

    /** A format id (and its custom code) as a [CellFmt.num] code: the same rules as the .xlsx reader (rust/core/src/xlsx.rs num_code). */
    internal fun xlsNumCode(id: Int, code: String?): Int {
        when (id) { 2 -> return 1; 9, 10 -> return 2; 3 -> return 3; 4 -> return 4; in 14..17, 22 -> return 5 }
        if (code == null) return 0
        val plain = StringBuilder(); var quoted = false; var bracket = false; var esc = false
        for (ch in code) {
            if (esc) { esc = false; continue }
            when {
                ch == '\\' -> esc = true
                ch == '"' -> quoted = !quoted
                ch == '[' && !quoted -> bracket = true
                ch == ']' && !quoted -> bracket = false
                !quoted && !bracket -> plain.append(ch.lowercaseChar())
            }
        }
        if ('y' in plain || 'd' in plain) return 5
        val c = code.trim()
        return when { '%' in c -> 2; c.replace("\"", "") == "0.00" -> 1; c == "#,##0" -> 3; c == "#,##0.00" -> 4; else -> 0 }
    }

    fun readXls(bytes: ByteArray): Workbook {
        val wbs = Cfb(bytes).let { it.open("Workbook") ?: it.open("Book") } ?: throw IOException("Not an Excel workbook")
        val names = ArrayList<String>(); val sst = ArrayList<String>(); val sheets = ArrayList<Sheet>()
        val stack = ArrayList<Int>(); var cur: Sheet? = null; var pending: Sheet? = null; var pr = 0; var pc = 0
        // Number formats: FORMAT records give custom codes by id, XF records (in order) give each cell style's format id.
        val formats = HashMap<Int, String>(); val xfFormat = ArrayList<Int>()
        var pos = 0
        while (pos + 4 <= wbs.size) {
            val op = u16(wbs, pos); val len = u16(wbs, pos + 2); val d = pos + 4
            if (d + len > wbs.size) break
            fun str8(o: Int): String { val cch = u16(wbs, o); val fl = wbs[o + 2].toInt(); return if (fl and 1 != 0) String(wbs, o + 3, cch * 2, Charsets.UTF_16LE) else String(wbs, o + 3, cch, Charsets.ISO_8859_1) }
            fun num(r: Int, c: Int, v: Double) { cur?.set(r, c, if (v == v.toLong().toDouble() && Math.abs(v) < 1e15) v.toLong().toString() else v.toString()) }
            fun style(r: Int, c: Int, xf: Int) {
                val id = xfFormat.getOrNull(xf) ?: return
                val n = xlsNumCode(id, formats[id]); if (n != 0) cur?.setFmt(r, c, CellFmt(num = n))
            }
            fun error(r: Int, c: Int, code: Int) { xlsErrors[code]?.let { cur?.set(r, c, it) } }
            when (op) {
                0x0809 -> { val t = u16(wbs, d + 2); stack += t; if (t == 0x0010) { cur = Sheet(names.getOrNull(sheets.size) ?: "Sheet${sheets.size + 1}").also { sheets += it } } }
                0x000A -> { if (stack.isNotEmpty()) stack.removeAt(stack.lastIndex); if (stack.lastOrNull() != 0x0010) cur = if (stack.isEmpty()) null else cur.takeIf { stack.lastOrNull() == 0x0010 } }
                0x0085 -> { val cch = wbs[d + 6].toInt() and 0xFF; val fl = wbs[d + 7].toInt(); names += if (fl and 1 != 0) String(wbs, d + 8, cch * 2, Charsets.UTF_16LE) else String(wbs, d + 8, cch, Charsets.ISO_8859_1) }
                0x00FC -> {
                    val chunks = ArrayList<ByteArray>(); chunks += wbs.copyOfRange(d + 8, d + len)
                    var q = d + len
                    while (q + 4 <= wbs.size && u16(wbs, q) == 0x003C) { val l2 = u16(wbs, q + 2); chunks += wbs.copyOfRange(q + 4, q + 4 + l2); q += 4 + l2 }
                    val total = i32(wbs, d + 4); val r = Sst(chunks)
                    try { repeat(total) { sst += r.string() } } catch (_: Exception) {}
                    pos = q; continue
                }
                0x041E -> if (len >= 5) formats[u16(wbs, d)] = str8(d + 2)
                0x00E0 -> if (len >= 4) xfFormat += u16(wbs, d + 2)
                0x00FD -> if (cur != null && stack.lastOrNull() == 0x0010) cur.set(u16(wbs, d), u16(wbs, d + 2), sst.getOrNull(i32(wbs, d + 6)) ?: "")
                0x0203 -> if (cur != null && stack.lastOrNull() == 0x0010) { val r = u16(wbs, d); val c = u16(wbs, d + 2)
                    num(r, c, java.lang.Double.longBitsToDouble((i32(wbs, d + 6).toLong() and 0xFFFFFFFFL) or (i32(wbs, d + 10).toLong() shl 32))); style(r, c, u16(wbs, d + 4)) }
                0x027E -> if (cur != null && stack.lastOrNull() == 0x0010) { val r = u16(wbs, d); val c = u16(wbs, d + 2); num(r, c, rk(i32(wbs, d + 6))); style(r, c, u16(wbs, d + 4)) }
                0x00BD -> if (cur != null && stack.lastOrNull() == 0x0010) {
                    val r = u16(wbs, d); var c = u16(wbs, d + 2); var o = d + 4
                    while (o + 6 <= d + len - 2) { num(r, c, rk(i32(wbs, o + 2))); style(r, c, u16(wbs, o)); c++; o += 6 }
                }
                0x0204 -> if (cur != null && stack.lastOrNull() == 0x0010) cur.set(u16(wbs, d), u16(wbs, d + 2), str8(d + 6))
                0x0205 -> if (cur != null && stack.lastOrNull() == 0x0010) {
                    val r = u16(wbs, d); val c = u16(wbs, d + 2)
                    if (wbs[d + 7].toInt() == 0) cur.set(r, c, if (wbs[d + 6].toInt() != 0) "TRUE" else "FALSE") else error(r, c, wbs[d + 6].toInt() and 0xFF)
                }
                0x0006 -> if (cur != null && stack.lastOrNull() == 0x0010) {
                    val r = u16(wbs, d); val c = u16(wbs, d + 2)
                    val cce = if (len >= 22) u16(wbs, d + 20) else 0
                    val ftxt = if (cce > 0 && d + 22 + cce <= d + len) decodeXlsFormula(wbs, d + 22, cce) else null
                    style(r, c, u16(wbs, d + 4))
                    if (ftxt != null) { cur.set(r, c, "=$ftxt"); pending = null }
                    else if ((wbs[d + 12].toInt() and 0xFF) == 0xFF && (wbs[d + 13].toInt() and 0xFF) == 0xFF) {
                        when (wbs[d + 6].toInt()) { 0 -> { pending = cur; pr = r; pc = c }; 1 -> cur.set(r, c, if (wbs[d + 8].toInt() != 0) "TRUE" else "FALSE"); 2 -> error(r, c, wbs[d + 8].toInt() and 0xFF) }
                    } else num(r, c, java.lang.Double.longBitsToDouble((i32(wbs, d + 6).toLong() and 0xFFFFFFFFL) or (i32(wbs, d + 10).toLong() shl 32)))
                }
                0x0207 -> { pending?.set(pr, pc, str8(d)); pending = null }
            }
            pos = d + len
        }
        return Workbook(sheets.ifEmpty { mutableListOf(Sheet("Sheet1")) })
    }

    // ---------------------------------------------------------------- .ppt
    /** Text atoms (with their TextHeaderAtom type) of every slide's drawing, slides in presentation order. */
    private fun pptDrawingText(s: ByteArray): List<List<Pair<Int, String>>> {
        val offsets = HashMap<Int, Int>()   // persist id -> stream offset; later directories (incremental saves) win
        val slideRefs = ArrayList<Int>()
        fun scan(start: Int, end: Int, depth: Int) {
            var pos = start
            while (pos + 8 <= end) {
                val vi = u16(s, pos); val type = u16(s, pos + 2); val len = i32(s, pos + 4); val body = pos + 8
                if (len < 0 || body + len > end) return
                when {
                    type == 0x1772 -> {   // PersistDirectoryAtom
                        var q = body
                        while (q + 4 <= body + len) {
                            val h = i32(s, q); val id = h and 0xFFFFF; val n = (h ushr 20) and 0xFFF; q += 4
                            for (k in 0 until n) { if (q + 4 > body + len) break; offsets[id + k] = i32(s, q); q += 4 }
                        }
                    }
                    type == 0x0FF0 && (vi shr 4) == 0 -> {   // SlideListWithText for slides: one SlidePersistAtom per slide, in order
                        var q = body
                        while (q + 8 <= body + len) { val t = u16(s, q + 2); val l = i32(s, q + 4); if (l < 0) break; if (t == 0x03F3 && l >= 4) slideRefs += i32(s, q + 8); q += 8 + l }
                    }
                    (vi and 0xF) == 0xF && depth < 4 && type != 0x03EE -> scan(body, body + len, depth + 1)
                }
                pos = body + len
            }
        }
        scan(0, s.size, 0)
        fun text(type: Int, o: Int, len: Int) = if (type == 0x0FA0) String(s, o, len and 1.inv(), Charsets.UTF_16LE) else String(s, o, len, cp1252)
        return slideRefs.mapNotNull { ref -> offsets[ref] }.map { off ->
            val out = ArrayList<Pair<Int, String>>()
            if (off + 8 > s.size || u16(s, off + 2) != 0x03EE) return@map out
            var head = 4
            fun texts(start: Int, end: Int, depth: Int) {
                var pos = start
                while (pos + 8 <= end) {
                    val vi = u16(s, pos); val type = u16(s, pos + 2); val len = i32(s, pos + 4); val body = pos + 8
                    if (len < 0 || body + len > end) return
                    when (type) {
                        0x0F9F -> if (len >= 4) head = i32(s, body)
                        0x0FA0, 0x0FA8 -> out += head to text(type, body, len)
                        else -> if ((vi and 0xF) == 0xF && depth < 16) texts(body, body + len, depth + 1)
                    }
                    pos = body + len
                }
            }
            texts(off + 8, minOf(s.size, off + 8 + i32(s, off + 4)), 0)
            out
        }
    }

    fun readPpt(bytes: ByteArray): List<BSlide> {
        val s = Cfb(bytes).open("PowerPoint Document") ?: throw IOException("Not a PowerPoint presentation")
        val slides = ArrayList<MutableList<Pair<Int, String>>>()
        fun text(type: Int, o: Int, len: Int) = if (type == 0x0FA0) String(s, o, len and 1.inv(), Charsets.UTF_16LE) else String(s, o, len, cp1252)
        fun walk(start: Int, end: Int, depth: Int) {
            var pos = start
            while (pos + 8 <= end) {
                val vi = u16(s, pos); val type = u16(s, pos + 2); val len = i32(s, pos + 4); val body = pos + 8
                if (len < 0 || body + len > end) return
                if (type == 0x0FF0 && (vi shr 4) == 0) {
                    var q = body; var head = 1
                    while (q + 8 <= body + len) {
                        val t = u16(s, q + 2); val l = i32(s, q + 4)
                        if (l < 0 || q + 8 + l > body + len) break
                        when (t) {
                            0x03F3 -> slides.add(ArrayList())
                            0x0F9F -> head = i32(s, q + 8)
                            0x0FA0, 0x0FA8 -> slides.lastOrNull()?.add(head to text(t, q + 8, l))
                        }
                        q += 8 + l
                    }
                } else if ((vi and 0xF) == 0xF && depth < 12) walk(body, body + len, depth + 1)
                pos = body + len
            }
        }
        walk(0, s.size, 0)
        // Many writers (LibreOffice, and PowerPoint for anything that is not a plain placeholder) keep slide text in the slide's own
        // drawing instead of the SlideListWithText summary. Follow the persist directory to each slide record, in presentation order,
        // and take the text atoms of its drawing when the summary had none for that slide.
        val fromDrawings = runCatching { pptDrawingText(s) }.getOrNull()
        if (fromDrawings != null && fromDrawings.isNotEmpty()) {
            for (i in fromDrawings.indices) {
                if (i >= slides.size) slides.add(ArrayList())
                if (slides[i].none { it.second.isNotBlank() }) slides[i].addAll(fromDrawings[i])
            }
        }
        return slides.map { items ->
            val title = items.firstOrNull { it.first == 0 || it.first == 6 }?.second?.replace('\r', ' ')?.trim() ?: ""
            val body = items.filter { it.first != 0 && it.first != 6 && it.first != 2 }.flatMap { it.second.split('\r', '\u000b') }.map { it.trim() }.filter { it.isNotEmpty() }
            BSlide(title, body.joinToString("\n"))
        }.filter { it.title.isNotBlank() || it.body.isNotBlank() }.ifEmpty { listOf(BSlide("Empty presentation", "")) }
    }
}
