package `in`.visheshraghuvanshi.voffice.office

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException

/**
 * Legacy PowerPoint 97–2003 (.ppt, .pps, .pot) read as real slides: every shape with its place, size, rotation, fill and outline,
 * text with its paragraph and character formatting, pictures (PNG, JPEG, BMP), the master's artwork and background, speaker
 * notes, hidden slides, transitions and click animations. The slides are written as a .pptx package and opened in the full slide
 * editor ([open]); saving writes that .pptx.
 *
 * Follows [MS-PPT] and [MS-ODRAW]. Pictures in WMF / EMF / PICT cannot be drawn and are left out, like charts and OLE objects
 * (their cached pictures are usually metafiles).
 */
object PptRead {
    /** Opens [bytes] as an editable deck, with transitions, hidden slides and animations applied. */
    fun open(bytes: ByteArray): PptxDoc {
        val (deck, _) = read(bytes)
        val out = ByteArrayOutputStream(); Pptx.write(deck, out)
        val doc = PptxDoc(readZip(ByteArrayInputStream(out.toByteArray())))
        deck.slides.forEachIndexed { i, s ->
            if (s.transition != Transitions.NONE) doc.setTransition(i, s.transition)
            val built = s.shapes.withIndex().filter { it.value.build > 0 }.sortedBy { it.value.build }
            if (built.isNotEmpty()) doc.setBuilds(i, built.map { it.index + 2 }, built.map { it.value.effect })
        }
        return doc
    }

    /** The slides and the number of pictures that could not be drawn (metafiles). */
    fun read(bytes: ByteArray): Pair<Deck, Int> {
        val cfb = Cfb(bytes)
        val s = cfb.open("PowerPoint Document") ?: throw IOException("Not a PowerPoint presentation")
        return Reader(s, cfb.open("Pictures")).deck()
    }

    private class Rec(val ver: Int, val inst: Int, val type: Int, val body: Int, val len: Int) { val end get() = body + len; val container get() = ver == 0xF }

    /** Paragraph and character runs of a StyleTextPropAtom, as one entry per character of the text. */
    private class Para(val level: Int, val bullet: Boolean?, val bulletChar: Char?, val align: Int?, val spacing: Float?)
    private class Chr(val bold: Boolean?, val italic: Boolean?, val underline: Boolean?, val font: Int?, val size: Int?, val color: Int?)
    private class TextBlock(val type: Int, val text: String, val style: Pair<List<Pair<Int, Para>>, List<Pair<Int, Chr>>>?)

    private class Reader(val s: ByteArray, val pics: ByteArray?) {
        fun u8(o: Int) = s[o].toInt() and 0xFF
        fun u16(o: Int) = u8(o) or (u8(o + 1) shl 8)
        fun i16(o: Int) = u16(o).toShort().toInt()
        fun i32(o: Int) = u16(o) or (u16(o + 2) shl 16)
        fun rec(o: Int, limit: Int = s.size): Rec? {
            if (o < 0 || o + 8 > limit) return null
            val vi = u16(o); val len = i32(o + 4)
            if (len < 0 || o + 8 + len > limit) return null
            return Rec(vi and 0xF, vi ushr 4, u16(o + 2), o + 8, len)
        }
        fun kids(r: Rec): List<Rec> { val out = ArrayList<Rec>(); var p = r.body; while (true) { val k = rec(p, r.end) ?: break; out += k; p = k.end }; return out }
        fun kid(r: Rec, type: Int) = kids(r).firstOrNull { it.type == type }
        fun find(r: Rec, type: Int, depth: Int = 0): Rec? { for (k in kids(r)) { if (k.type == type) return k; if (k.container && depth < 12) find(k, type, depth + 1)?.let { return it } }; return null }

        val cp1252 = charset("windows-1252")
        val persist = HashMap<Int, Int>()
        var slideW = 5760; var slideH = 4320   // master units (576 per inch): 10 x 7.5 in
        val fonts = ArrayList<String>()
        val blips = ArrayList<Int>()   // BSE foDelay offsets into the Pictures stream, 1-based by position
        var dggOpt: Map<Int, Int> = emptyMap()
        /** Slide list (instance 0), masters (1), notes (2): persist id refs with their slide ids, and the slides' outline text. */
        val slideRefs = ArrayList<Int>()
        val idToPersist = HashMap<Int, Int>()   // slideId (masters, notes) -> persist id
        val outlineText = HashMap<Int, List<TextBlock>>()   // slide persist id -> text blocks of the slide list
        var undrawable = 0

        fun deck(): Pair<Deck, Int> {
            // Persist directories (later ones, from incremental saves, win) and the top-level records.
            var p = 0
            var doc: Rec? = null
            while (true) {
                val r = rec(p) ?: break
                when (r.type) {
                    0x1772 -> { var q = r.body; while (q + 4 <= r.end) { val h = i32(q); val id = h and 0xFFFFF; val n = (h ushr 20) and 0xFFF; q += 4; for (k in 0 until n) { if (q + 4 > r.end) break; persist[id + k] = i32(q); q += 4 } } }
                    0x03E8 -> doc = r
                }
                p = r.end
            }
            val d = doc ?: throw IOException("Not a PowerPoint presentation")
            for (k in kids(d)) when (k.type) {
                0x03E9 -> if (k.len >= 8) { slideW = i32(k.body); slideH = i32(k.body + 4) }
                0x03F2 -> find(k, 0x07D5)?.let { fc -> for (f in kids(fc)) if (f.type == 0x0FB7 && f.len >= 64) fonts += String(s, f.body, 64, Charsets.UTF_16LE).substringBefore('\u0000') }
                0x040B -> find(k, 0xF000)?.let { dgg ->
                    kid(dgg, 0xF001)?.let { bs -> for (b in kids(bs)) if (b.type == 0xF007 && b.len >= 32) blips += i32(b.body + 28) else blips += -1 }
                    kid(dgg, 0xF00B)?.let { dggOpt = opt(it) }
                }
                0x0FF0 -> slideList(k)
            }
            if (slideW <= 0 || slideH <= 0) { slideW = 5760; slideH = 4320 }
            val slides = slideRefs.mapNotNull { ref -> persist[ref]?.let { off -> runCatching { slide(off, ref) }.getOrNull() } }
            return Deck(slides.ifEmpty { listOf(SlideM(emptyList())) }, slideW / 8f, slideH / 8f) to undrawable
        }

        fun slideList(r: Rec) {
            var cur: Int? = null; var head = 4; var text: String? = null
            val blocks = ArrayList<TextBlock>()
            fun flush() { val c = cur ?: return; outlineText[c] = blocks.toList(); blocks.clear() }
            var pendingStyle: Rec? = null
            fun push() { val t = text ?: return; blocks += TextBlock(head, t, pendingStyle?.let { style(it, t.length) }); text = null; pendingStyle = null }
            for (k in kids(r)) when (k.type) {
                0x03F3 -> {
                    push(); if (r.inst == 0) flush()
                    if (k.len >= 16) { val ref = i32(k.body); val id = i32(k.body + 12); if (r.inst == 0) { slideRefs += ref; cur = ref } else idToPersist[id] = ref }
                }
                0x0F9F -> { push(); head = if (k.len >= 4) i32(k.body) else 4 }
                0x0FA0 -> { push(); text = String(s, k.body, k.len and 1.inv(), Charsets.UTF_16LE) }
                0x0FA8 -> { push(); text = String(s, k.body, k.len, cp1252) }
                0x0FA1 -> { pendingStyle = k; push() }
            }
            push(); if (r.inst == 0) flush()
        }

        /** Shape properties (OfficeArtFOPT): property id -> value; complex data is not needed here. */
        fun opt(r: Rec): Map<Int, Int> {
            val m = HashMap<Int, Int>(); val n = r.inst
            for (i in 0 until n) { val o = r.body + i * 6; if (o + 6 > r.end) break; m[u16(o) and 0x3FFF] = i32(o + 2) }
            return m
        }

        /** A colour from a slide's scheme (8 entries) or literal RGB; null for system colours this reader cannot resolve. */
        fun color(v: Int?, scheme: IntArray): Int? {
            v ?: return null
            val flags = (v ushr 24) and 0xFF
            return when {
                flags and 0x08 != 0 -> scheme.getOrNull(v and 0xFF)
                flags and 0x10 != 0 -> null
                else -> (0xFF shl 24) or ((v and 0xFF) shl 16) or (v and 0xFF00) or ((v ushr 16) and 0xFF)
            }
        }
        fun textColor(v: Int, scheme: IntArray): Int? = when (val idx = (v ushr 24) and 0xFF) {
            0xFE -> (0xFF shl 24) or ((v and 0xFF) shl 16) or (v and 0xFF00) or ((v ushr 16) and 0xFF)
            in 0..7 -> scheme[idx]
            else -> null
        }

        fun scheme(r: Rec?): IntArray? {
            r ?: return null
            val a = kids(r).firstOrNull { it.type == 0x07F0 && it.inst == 1 && it.len >= 32 } ?: return null
            return IntArray(8) { i -> val v = i32(a.body + i * 4); (0xFF shl 24) or ((v and 0xFF) shl 16) or (v and 0xFF00) or ((v ushr 16) and 0xFF) }
        }

        fun picture(index: Int): Picture? {
            val off = blips.getOrNull(index - 1) ?: return null
            val ps = pics ?: return null
            if (off < 0 || off + 8 > ps.size) return null
            val vi = (ps[off].toInt() and 0xFF) or ((ps[off + 1].toInt() and 0xFF) shl 8); val inst = vi ushr 4
            val type = (ps[off + 2].toInt() and 0xFF) or ((ps[off + 3].toInt() and 0xFF) shl 8)
            val len = (ps[off + 4].toInt() and 0xFF) or ((ps[off + 5].toInt() and 0xFF) shl 8) or ((ps[off + 6].toInt() and 0xFF) shl 16) or ((ps[off + 7].toInt() and 0xFF) shl 24)
            if (len < 0 || off + 8 + len > ps.size) return null
            val uids = when (inst) { 0x46B, 0x6E3, 0x6E1, 0x7A9 -> 2; else -> 1 }
            val start = off + 8 + 16 * uids + 1
            if (start >= off + 8 + len) return null
            val data = ps.copyOfRange(start, off + 8 + len)
            return when (type) {
                0xF01D, 0xF02A, 0xF01E -> Picture.of(data)
                0xF01F -> Picture.of(bmp(data))
                else -> { undrawable++; null }
            }
        }
        /** A device-independent bitmap as a .bmp file (adds the 14-byte file header). */
        fun bmp(d: ByteArray): ByteArray {
            fun le(o: Int) = (d[o].toInt() and 0xFF) or ((d[o + 1].toInt() and 0xFF) shl 8) or ((d[o + 2].toInt() and 0xFF) shl 16) or ((d[o + 3].toInt() and 0xFF) shl 24)
            if (d.size < 40) return d
            val hs = le(0); val bits = (d[14].toInt() and 0xFF) or ((d[15].toInt() and 0xFF) shl 8); val used = le(32); val comp = le(16)
            val pal = (if (used != 0) used else if (bits <= 8) 1 shl bits else 0) * 4 + if (comp == 3 && hs == 40) 12 else 0
            val total = 14 + d.size; val offBits = 14 + hs + pal
            val h = byteArrayOf('B'.code.toByte(), 'M'.code.toByte(), total.toByte(), (total shr 8).toByte(), (total shr 16).toByte(), (total shr 24).toByte(), 0, 0, 0, 0,
                offBits.toByte(), (offBits shr 8).toByte(), (offBits shr 16).toByte(), (offBits shr 24).toByte())
            return h + d
        }

        fun style(r: Rec, textLen: Int): Pair<List<Pair<Int, Para>>, List<Pair<Int, Chr>>>? = runCatching {
            var o = r.body; val end = r.end
            val paras = ArrayList<Pair<Int, Para>>(); val chars = ArrayList<Pair<Int, Chr>>()
            var got = 0
            while (got < textLen + 1 && o + 10 <= end) {
                val count = i32(o); val level = u16(o + 4); val m = i32(o + 6); o += 10
                var bullet: Boolean? = null; var bch: Char? = null; var align: Int? = null; var spacing: Float? = null
                if (m and 0xF != 0) { val f = u16(o); o += 2; if (m and 0x1 != 0) bullet = f and 0x1 != 0 }
                if (m and 0x80 != 0) { bch = u16(o).toChar(); o += 2 }
                if (m and 0x10 != 0) o += 2
                if (m and 0x40 != 0) o += 2
                if (m and 0x20 != 0) o += 4
                if (m and 0x800 != 0) { align = u16(o); o += 2 }
                if (m and 0x1000 != 0) { val v = i16(o); if (v in 1..1000) spacing = v / 100f; o += 2 }
                if (m and 0x2000 != 0) o += 2
                if (m and 0x4000 != 0) o += 2
                if (m and 0x100 != 0) o += 2
                if (m and 0x400 != 0) o += 2
                if (m and 0x8000 != 0) o += 2
                if (m and 0x100000 != 0) { val n = u16(o); o += 2 + 4 * n }
                if (m and 0x10000 != 0) o += 2
                if (m and 0xE0000 != 0) o += 2
                if (m and 0x200000 != 0) o += 2
                paras += count to Para(level.coerceIn(0, 4), bullet, bch, align, spacing); got += count
                if (count <= 0) break
            }
            got = 0
            while (got < textLen + 1 && o + 8 <= end) {
                val count = i32(o); val m = i32(o + 4); o += 8
                var bold: Boolean? = null; var italic: Boolean? = null; var und: Boolean? = null; var font: Int? = null; var size: Int? = null; var col: Int? = null
                if (m and 0x3FFF != 0) { val f = u16(o); o += 2; if (m and 1 != 0) bold = f and 1 != 0; if (m and 2 != 0) italic = f and 2 != 0; if (m and 4 != 0) und = f and 4 != 0 }
                if (m and 0x10000 != 0) { font = u16(o); o += 2 }
                if (m and 0x200000 != 0) o += 2
                if (m and 0x400000 != 0) o += 2
                if (m and 0x800000 != 0) o += 2
                if (m and 0x20000 != 0) { size = u16(o); o += 2 }
                if (m and 0x40000 != 0) { col = i32(o); o += 4 }
                if (m and 0x80000 != 0) o += 2
                if (m and 0x100000 != 0) o += 4
                if (m and 0x1000000 != 0) o += 2
                if (m and 0x2000000 != 0) o += 2
                if (m and 0x4000000 != 0) o += 4
                chars += count to Chr(bold, italic, und, font, size, col); got += count
                if (count <= 0) break
            }
            paras to chars
        }.getOrNull()

        /** SlideAtom fields of a Slide or MainMaster record. */
        class Atom(val masterId: Int, val notesId: Int, val flags: Int)
        fun atom(r: Rec): Atom? = kid(r, 0x03EF)?.takeIf { it.len >= 22 }?.let { Atom(i32(it.body + 12), i32(it.body + 16), u16(it.body + 20)) }

        fun slide(off: Int, ref: Int): SlideM {
            val r = rec(off) ?: throw IOException("Broken slide")
            val a = atom(r)
            val master = a?.masterId?.let { idToPersist[it] }?.let { persist[it] }?.let { rec(it) }
            val masterAtom = master?.let { atom(it) }
            val master2 = masterAtom?.masterId?.let { idToPersist[it] }?.let { persist[it] }?.let { rec(it) }   // a title master's main master
            val flags = a?.flags ?: 0x7
            val sch = (if (flags and 0x2 == 0) scheme(r) else null) ?: scheme(master) ?: scheme(master2) ?: intArrayOf(
                0xFFFFFFFF.toInt(), 0xFF000000.toInt(), 0xFF808080.toInt(), 0xFF000000.toInt(), 0xFFBBE0E3.toInt(), 0xFF333399.toInt(), 0xFF009999.toInt(), 0xFF99CC00.toInt())
            val shapes = ArrayList<SShape>()
            var bg: Int? = null
            // The master's background and artwork first, unless the slide has its own.
            val masters = listOfNotNull(master2.takeIf { masterAtom != null && (masterAtom.flags and 0x1) != 0 }, master)
            if (flags and 0x4 != 0) for (m in masters.reversed()) { val b = background(m, sch, shapes); if (b != null || shapes.isNotEmpty()) { bg = b; break } }
            else bg = background(r, sch, shapes)
            if (flags and 0x1 != 0) for (m in masters) drawing(m, sch, shapes, artworkOnly = true, outline = emptyList())
            drawing(r, sch, shapes, artworkOnly = false, outline = outlineText[ref] ?: emptyList())
            val notes = a?.notesId?.takeIf { it != 0 }?.let { idToPersist[it] }?.let { persist[it] }?.let { rec(it) }?.let { notesText(it) } ?: ""
            val info = kid(r, 0x03F9)?.takeIf { it.len >= 12 }
            val hidden = info != null && (u16(info.body + 10) and 0x4) != 0
            val transition = when (info?.let { u8(it.body + 9) }) { 5, 6, 23 -> Transitions.FADE; 20 -> Transitions.PUSH; 10, 9, 13 -> Transitions.WIPE; 4, 7 -> Transitions.COVER; 11, 27 -> Transitions.ZOOM; else -> Transitions.NONE }
            return SlideM(shapes, bg, notes, transition, hidden)
        }

        fun notesText(r: Rec): String {
            val out = ArrayList<String>()
            fun walk(x: Rec, depth: Int, head: IntArray) {
                for (k in kids(x)) when (k.type) {
                    0x0F9F -> if (k.len >= 4) head[0] = i32(k.body)
                    0x0FA0 -> if (head[0] == 2) out += String(s, k.body, k.len and 1.inv(), Charsets.UTF_16LE)
                    0x0FA8 -> if (head[0] == 2) out += String(s, k.body, k.len, cp1252)
                    else -> if (k.container && depth < 16) walk(k, depth + 1, head)
                }
            }
            walk(r, 0, intArrayOf(-1))
            return out.joinToString("\n") { it.replace('\r', '\n').replace('\u000b', '\n') }.trim()
        }

        /** The background shape of a drawing: its fill colour (a picture fill becomes a full-slide picture in [shapes]). */
        fun background(r: Rec, sch: IntArray, shapes: MutableList<SShape>): Int? {
            val dg = find(r, 0xF002) ?: return null
            val bgSp = kids(dg).firstOrNull { it.type == 0xF004 && kid(it, 0xF00A)?.let { f -> f.len >= 8 && (i32(f.body + 4) and 0x400) != 0 } == true } ?: return null
            val o = props(bgSp)
            val fillType = o[0x0180] ?: 0
            if (fillType in 2..3) { o[0x0186]?.let { picture(it) }?.let { shapes += SShape(0f, 0f, 1f, 1f, image = it); return null } }
            return color(o[0x0181], sch) ?: sch[0]
        }

        /**
         * A shape's properties over the file's defaults. A placeholder takes no fill or line from the defaults: it follows its master
         * placeholder, which PowerPoint draws unfilled unless the slide's own shape says otherwise (POI's SampleShow.ppt has a blue
         * default fill that covered its titles).
         */
        fun props(sp: Rec, placeholder: Boolean = false): Map<Int, Int> {
            val m = HashMap(dggOpt); if (placeholder) m.keys.removeAll { it in 0x0180..0x01FF }
            for (k in kids(sp)) if (k.type == 0xF00B || k.type == 0xF122) m.putAll(opt(k)); return m
        }

        /** A rectangle in slide master units. */
        class Box(val l: Float, val t: Float, val r: Float, val b: Float)

        fun drawing(r: Rec, sch: IntArray, out: MutableList<SShape>, artworkOnly: Boolean, outline: List<TextBlock>) {
            val dg = find(r, 0xF002) ?: return
            val top = kid(dg, 0xF003) ?: return
            group(top, null, null, sch, out, artworkOnly, outline, 0)
        }

        /** Shapes of a group; [from] is the group's own coordinate box and [to] where it lands on the slide (null at the top level). */
        fun group(g: Rec, from: Box?, to: Box?, sch: IntArray, out: MutableList<SShape>, artworkOnly: Boolean, outline: List<TextBlock>, depth: Int) {
            fun map(b: Box): Box { if (from == null || to == null) return b
                val sx = (to.r - to.l) / (from.r - from.l).let { if (it == 0f) 1f else it }; val sy = (to.b - to.t) / (from.b - from.t).let { if (it == 0f) 1f else it }
                return Box(to.l + (b.l - from.l) * sx, to.t + (b.t - from.t) * sy, to.l + (b.r - from.l) * sx, to.t + (b.b - from.t) * sy) }
            val ks = kids(g)
            for ((i, k) in ks.withIndex()) {
                if (k.type == 0xF003 && depth < 8) {
                    val head = kids(k).firstOrNull { it.type == 0xF004 } ?: continue
                    val spgr = kid(head, 0xF009)?.takeIf { it.len >= 16 }?.let { Box(i32(it.body).toFloat(), i32(it.body + 4).toFloat(), i32(it.body + 8).toFloat(), i32(it.body + 12).toFloat()) }
                    val at = anchor(head)?.let { map(it) }
                    group(k, spgr, at, sch, out, artworkOnly, outline, depth + 1)
                    continue
                }
                if (k.type != 0xF004 || i == 0 && depth == 0) continue   // the first shape of the top group is the patriarch
                if (depth > 0 && i == 0) continue   // a nested group's own record
                shape(k, ::map, sch, out, artworkOnly, outline)
            }
        }

        fun anchor(sp: Rec): Box? {
            kid(sp, 0xF010)?.let { a -> return when { a.len >= 16 -> Box(i32(a.body + 4).toFloat(), i32(a.body).toFloat(), i32(a.body + 8).toFloat(), i32(a.body + 12).toFloat())
                a.len >= 8 -> Box(i16(a.body + 2).toFloat(), i16(a.body).toFloat(), i16(a.body + 4).toFloat(), i16(a.body + 6).toFloat()); else -> null } }
            kid(sp, 0xF00F)?.takeIf { it.len >= 16 }?.let { a -> return Box(i32(a.body).toFloat(), i32(a.body + 4).toFloat(), i32(a.body + 8).toFloat(), i32(a.body + 12).toFloat()) }
            return null
        }

        fun shape(sp: Rec, map: (Box) -> Box, sch: IntArray, out: MutableList<SShape>, artworkOnly: Boolean, outline: List<TextBlock>) {
            val fsp = kid(sp, 0xF00A) ?: return
            val kind = fsp.inst; val fl = if (fsp.len >= 8) i32(fsp.body + 4) else 0
            if (fl and 0x8 != 0 || fl and 0x400 != 0) return   // deleted, background
            val client = kid(sp, 0xF011)
            val phType = client?.let { find(it, 0x0BC3) }?.takeIf { it.len >= 8 }?.let { u8(it.body + 4) }
            if (artworkOnly && phType != null && phType != 0) return   // master placeholders are templates for the slide's own
            val raw = anchor(sp) ?: return
            val b0 = map(raw)
            val o = props(sp, placeholder = phType != null)
            var rot = (o[0x0004] ?: 0) / 65536f
            rot = ((rot % 360f) + 360f) % 360f
            // PowerPoint stores the anchor of a shape turned near 90° with its width and height swapped.
            val b = if (rot in 45f..135f || rot in 225f..315f) { val cx = (b0.l + b0.r) / 2; val cy = (b0.t + b0.b) / 2; val hw = (b0.b - b0.t) / 2; val hh = (b0.r - b0.l) / 2; Box(cx - hw, cy - hh, cx + hw, cy + hh) } else b0
            if (fl and 0x40 != 0 && fl and 0x80 != 0) rot = (rot + 180f) % 360f
            var x = b.l / slideW; var y = b.t / slideH; var w = (b.r - b.l) / slideW; var h = (b.b - b.t) / slideH
            if (w < 0) { x += w; w = -w }; if (h < 0) { y += h; h = -h }

            val blipId = o[0x0104]
            if (kind == 75 || (blipId != null && blipId > 0 && kind != 202)) {
                picture(blipId ?: return)?.let { out += SShape(x, y, w, h, image = it, rotation = rot) }
                return
            }
            val fillBools = o[0x01BF] ?: 0
            val filled = if (fillBools and 0x100000 != 0) fillBools and 0x10 != 0 else kind != 202 && kind != 20 && phType == null
            val lineBools = o[0x01FF] ?: 0
            val lined = if (lineBools and 0x80000 != 0) lineBools and 0x8 != 0 else kind != 202 && phType == null
            val fillType = o[0x0180] ?: 0
            if (filled && fillType in 2..3) o[0x0186]?.let { picture(it) }?.let { out += SShape(x, y, w, h, image = it, rotation = rot) }
            val fill = if (filled && fillType !in 2..3 && kind != 20 && kind != 32) color(o[0x0181] ?: 0xFFFFFF, sch) else null
            val line = if (lined) color(o[0x01C0] ?: 0, sch) else null
            val geom = when (kind) {
                1, 202 -> "rect"; 2 -> "roundRect"; 3 -> "ellipse"; 4 -> "diamond"; 5 -> "triangle"; 7 -> "parallelogram"; 9 -> "hexagon"; 10 -> "octagon"
                11 -> "plus"; 12 -> "star5"; 13 -> "rightArrow"; 15, 56 -> "pentagon"; 55 -> "chevron"; 61, 62 -> "wedgeRectCallout"; 66 -> "leftArrow"
                67 -> "downArrow"; 68 -> "upArrow"; 74 -> "heart"; 20, 32 -> if ((fl and 0x40 != 0) != (fl and 0x80 != 0)) "lineInv" else "line"
                else -> "rect"
            }

            // Text: in the shape's own text box, or a reference into the slide list's outline text.
            val tb = kid(sp, 0xF00D)
            var block: TextBlock? = null
            if (tb != null) {
                var head = 4; var text: String? = null; var st: Rec? = null
                for (k in kids(tb)) when (k.type) {
                    0x0F9F -> if (k.len >= 4) head = i32(k.body)
                    0x0FA0 -> text = String(s, k.body, k.len and 1.inv(), Charsets.UTF_16LE)
                    0x0FA8 -> text = String(s, k.body, k.len, cp1252)
                    0x0FA1 -> st = k
                    0x0F9E -> if (k.len >= 4) block = outline.getOrNull(i32(k.body))
                }
                if (block == null && text != null) block = TextBlock(head, text, st?.let { style(it, text.length) })
            }
            val type = block?.type ?: when (phType) { 0x0D, 0x0F, 0x11 -> 0; 0x0E, 0x10, 0x12 -> 1; else -> 4 }
            val lines = block?.let { lines(it, sch) } ?: emptyList()
            if (lines.isEmpty() && fill == null && line == null) return
            val anchorText = (o[0x0087] ?: if (type == 0 || type == 6) 1 else 0) % 3
            val shp = SShape(x, y, w, h, lines, fill, geom = geom, anchor = anchorText, line = line, rotation = rot)
            client?.let { find(it, 0x0FF1) }?.takeIf { it.len >= 24 }?.let { ai ->
                val order = i16(ai.body + 16)
                if (order > 0) { shp.build = order; shp.effect = when (u8(ai.body + 21)) { 0 -> Effects.APPEAR; 12 -> Effects.FLY_IN; 10, 9, 13 -> Effects.WIPE; 11, 27 -> Effects.ZOOM; else -> Effects.FADE } }
            }
            out += shp
        }

        fun lines(tb: TextBlock, sch: IntArray): List<SLine> {
            val title = tb.type == 0 || tb.type == 6
            val body = tb.type == 1 || tb.type == 5 || tb.type == 7 || tb.type == 8
            val paraAt = ArrayList<Para?>(); val chrAt = ArrayList<Chr?>()
            tb.style?.first?.forEach { (n, p) -> repeat(n.coerceAtMost(tb.text.length + 1 - paraAt.size).coerceAtLeast(0)) { paraAt += p } }
            tb.style?.second?.forEach { (n, c) -> repeat(n.coerceAtMost(tb.text.length + 1 - chrAt.size).coerceAtLeast(0)) { chrAt += c } }
            val out = ArrayList<SLine>()
            var start = 0
            val txt = tb.text
            var i = 0
            while (i <= txt.length) {
                if (i == txt.length || txt[i] == '\r' || txt[i] == '\u000b') {
                    val soft = i < txt.length && txt[i] == '\u000b'
                    val para = paraAt.getOrNull(start); val ch = chrAt.getOrNull(start)
                    val words = txt.substring(start, i).replace('\u0009', ' ').filter { it >= ' ' || it == '\t' }
                    val lvl = para?.level ?: 0
                    val size = ch?.size?.toFloat()?.takeIf { it in 1f..4000f } ?: when { title -> 44f; body -> listOf(32f, 28f, 24f, 20f, 20f)[lvl.coerceIn(0, 4)]; else -> 18f }
                    val bullet = para?.bullet ?: (body && tb.type == 1)
                    val bch = para?.bulletChar?.takeIf { it.code >= 0x20 }?.let { mapBullet(it) } ?: "•"
                    val color = ch?.color?.let { textColor(it, sch) } ?: if (title) sch[3] else sch[1]
                    if (words.isNotBlank()) out += SLine(words, size, ch?.bold ?: false, bullet, color, italic = ch?.italic ?: false,
                        align = when (para?.align) { 0 -> 0; 1 -> 1; 2 -> 2; 3, 4 -> 0; else -> if (tb.type == 5 || tb.type == 6) 1 else -1 },
                        level = lvl, bulletChar = bch, underline = ch?.underline ?: false, font = ch?.font?.let { fonts.getOrNull(it) }?.takeIf { it.isNotBlank() },
                        spacing = (para?.spacing ?: 1f).coerceIn(0.5f, 3f))
                    start = i + 1
                    if (soft) { /* a line break inside the paragraph: the next part continues without its own bullet */ }
                }
                i++
            }
            return out
        }

        fun mapBullet(c: Char): String = when (c) { '§' -> "▪"; 'Ø' -> "➢"; 'ü' -> "✓"; 'q' -> "❑"; 'v' -> "❖"; 'n' -> "■"; 'l' -> "●"; '' -> "▪"; '' -> "➢"; '' -> "✓"; '' -> "●"; '' -> "■"; else -> if (c.code in 0xF000..0xF0FF) "•" else c.toString() }
    }
}
