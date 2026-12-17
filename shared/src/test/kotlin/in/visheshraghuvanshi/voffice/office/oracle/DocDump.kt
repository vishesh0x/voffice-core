package `in`.visheshraghuvanshi.voffice.office.oracle

import `in`.visheshraghuvanshi.voffice.office.*

/** Every field of a document as text, so two readers' results can be compared line by line. */
object DocDump {
    private fun run(r: Run) = "run[${r.text}|b=${r.b} i=${r.i} u=${r.u} size=${r.size} color=${r.color} font=${r.font} strike=${r.strike} hl=${r.hl} va=${r.va} link=${r.link} rev=${r.rev}]"
    private fun look(l: Look) = "look[${l.font} ${l.sizePt} ${l.color} b=${l.bold} i=${l.italic} ${l.before}/${l.after}/${l.line} align=${l.align} rule=${l.ruleBelow} ctx=${l.contextual}]"

    fun para(p: Para, sb: StringBuilder, indent: String = "") {
        sb.append(indent).append("para ${p.style} id=${p.styleId} align=${p.align} before=${p.before} after=${p.after} line=${p.line} indent=${p.indent} first=${p.firstLine} break=${p.pageBreak} level=${p.level} joined=${p.joined}\n")
        for (r in p.runs) sb.append(indent).append("  ").append(run(r)).append('\n')
        p.image?.let { sb.append(indent).append("  image ${it.ext} ${it.wPx}x${it.hPx} frac=${it.frac} bytes=${it.bytes.size}:${it.bytes.contentHashCode()}\n") }
        p.table?.let { t ->
            sb.append(indent).append("  table borders=${t.borders} widths=${t.widths.toList()}\n")
            for (row in t.cells) sb.append(indent).append("    row ${row.toList()}\n")
            for (k in t.rich.keys.sorted()) { sb.append(indent).append("    rich ${k shr 16},${k and 0xFFFF}\n"); t.rich[k]!!.forEach { para(it, sb, "$indent      ") } }
        }
    }

    fun of(m: DocModel): String {
        val sb = StringBuilder()
        m.paras.forEach { para(it, sb) }
        val lk = m.looks
        for ((s, l) in lk.byStyle.entries.sortedBy { it.key }) sb.append("style $s ${look(l)}\n")
        for ((id, l) in lk.byId.entries.sortedBy { it.key }) sb.append("id $id ${look(l)}\n")
        sb.append("page ${lk.page}\n")
        sb.append("header=${m.header}|footer=${m.footer}|first=${m.firstPage}|${m.firstHeader}|${m.firstFooter}|wm=${m.watermark}\n")
        for (c in m.comments) sb.append("comment ${c.author}|${c.date}|${c.text}|para=${m.paras.indexOfFirst { it === c.para }}|${c.quote}\n")
        sb.append("tracked=${m.trackedChanges} author=${m.revAuthor}\n")
        m.footnotes.forEachIndexed { i, f -> sb.append("note ${i + 1} $f\n") }
        return fixSurrogates(sb.toString())
    }

    /** Rust strings hold no lone UTF-16 surrogate; the Rust readers put U+FFFD in its place, so the old Kotlin result is compared the same way. */
    private fun fixSurrogates(s: String): String {
        val sb = StringBuilder(s.length)
        var k = 0
        while (k < s.length) {
            val c = s[k]
            if (c.isHighSurrogate() && k + 1 < s.length && s[k + 1].isLowSurrogate()) { sb.append(c).append(s[k + 1]); k += 2; continue }
            sb.append(if (c.isSurrogate()) '\uFFFD' else c); k++
        }
        return sb.toString()
    }
}
