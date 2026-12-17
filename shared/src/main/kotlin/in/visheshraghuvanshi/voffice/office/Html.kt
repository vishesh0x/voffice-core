package `in`.visheshraghuvanshi.voffice.office

import java.util.Base64

/**
 * A document as one self-contained web page: styles as h1–h4 / p / blockquote / pre, nested ul / ol lists, tables, pictures
 * embedded as data URIs, character formatting as inline CSS, links, footnotes at the end, and the page's look (fonts, sizes,
 * colours) from the document's styles.
 */
object Html {
    private fun esc(s: String) = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")
    private fun css(c: Int) = "#%06x".format(c and 0xFFFFFF)

    private fun look(l: Look) = buildString {
        append("font-family:'${l.font.replace("'", "")}',${when (DocLooks.family(l.font)) { 1 -> "serif"; 2 -> "monospace"; else -> "sans-serif" }};")
        append("font-size:${l.sizePt}pt;margin:${l.before}pt 0 ${l.after}pt 0;line-height:${l.line};")
        if (l.color != 0) append("color:${css(l.color)};")
        append(if (l.bold) "font-weight:bold;" else "font-weight:normal;")
        if (l.italic) append("font-style:italic;")
    }

    private fun runs(rs: List<Run>, notes: Int): String = rs.joinToString("") { r ->
        var x = Notes.split(r.text, notes).joinToString("") { (t, n) -> if (n == 0) esc(t).replace("\n", "<br>").replace("\t", "&emsp;") else "<sup><a href=\"#fn$n\" id=\"ref$n\">$n</a></sup>" }
        val st = buildString {
            if (r.size > 0f) append("font-size:${r.size}pt;"); if (r.color != 0) append("color:${css(r.color)};"); if (r.hl != 0) append("background:${css(r.hl)};")
            if (r.spacing != 0f) append("letter-spacing:${r.spacing}pt;"); if (r.smallCaps) append("font-variant:small-caps;")
            if (r.u && r.uStyle != 0) append("text-decoration:underline;text-decoration-style:${listOf("solid", "double", "dotted", "wavy", "dashed")[r.uStyle.coerceIn(0, 4)]};")
            r.font?.let { append("font-family:'${it.replace("'", "")}';") }
        }
        if (st.isNotEmpty()) x = "<span style=\"$st\">$x</span>"
        if (r.b) x = "<b>$x</b>"; if (r.i) x = "<i>$x</i>"; if (r.u) x = "<u>$x</u>"; if (r.strike) x = "<s>$x</s>"
        if (r.va == 1) x = "<sup>$x</sup>" else if (r.va == 2) x = "<sub>$x</sub>"
        r.link?.let { x = "<a href=\"${esc(it)}\">$x</a>" }
        x
    }

    fun write(m0: DocModel, title: String = "Document"): String {
        val m = m0.accepted()
        val lk = m.looks
        val sb = StringBuilder("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>${esc(title)}</title>\n<style>\n")
        sb.append("body{${look(lk.body)}max-width:${lk.page.wPt - lk.page.left - lk.page.right}pt;margin:2em auto;padding:0 16px}\n")
        for ((tag, s) in listOf("h1" to PStyle.H1, "h2" to PStyle.H2, "h3" to PStyle.H3, "h4" to PStyle.H4, "h5" to PStyle.H5, "h6" to PStyle.H6, ".title" to PStyle.TITLE, ".subtitle" to PStyle.SUBTITLE,
                "blockquote" to PStyle.QUOTE, "pre" to PStyle.CODE, "p" to PStyle.BODY, "li" to PStyle.BULLET)) sb.append("$tag{${look(lk.byStyle[s] ?: lk.body)}}\n")
        sb.append("pre{white-space:pre-wrap;margin:0}blockquote{margin-left:2em}table{border-collapse:collapse;width:100%}td{padding:2pt 5pt;vertical-align:top}" +
            "table.b td{border:0.5pt solid #000}img{max-width:100%}.footnotes{font-size:9pt;border-top:1px solid #888;margin-top:2em}\n</style></head><body>\n")
        if (m.header.isNotBlank()) sb.append("<header>${esc(m.header)}</header>\n")
        val notes = m.footnotes.size
        // Open lists: a stack of (tag, level).
        val open = ArrayList<String>()
        fun closeLists(to: Int) { while (open.size > to) sb.append("</li></${open.removeAt(open.lastIndex)}>") }
        var pre = false
        for (p in m.paras) {
            if (pre && p.style != PStyle.CODE) { sb.append("</pre>\n"); pre = false }
            if (DocLists.isList(p) && p.table == null && p.image == null) {
                val tag = if (p.style == PStyle.NUMBER) "ol" else "ul"; val want = p.level.coerceIn(0, DocLists.MAX) + 1
                if (open.size >= want && open[want - 1] != tag) closeLists(want - 1)
                when {
                    open.size < want -> while (open.size < want) { val t = if (open.size == want - 1) tag else "ul"; sb.append("<$t${if (t == "ol") " type=\"${"1ai"[open.size % 3]}\"" else ""}>"); open.add(t) }
                    else -> { closeLists(want); sb.append("</li>") }
                }
                sb.append("<li>${runs(p.runs, notes)}"); continue
            }
            if (open.isNotEmpty()) { closeLists(0); sb.append("\n") }
            val al = when (p.align) { 1 -> "text-align:center;"; 2 -> "text-align:right;"; 3 -> "text-align:justify;"; else -> "" }
            val ind = (if (p.indent > 0f) "margin-left:${p.indent}pt;" else "") + (if (p.firstLine != 0f) "text-indent:${p.firstLine}pt;" else "") + (if (p.pageBreak) "page-break-before:always;" else "")
            val style = (al + ind).let { if (it.isEmpty()) "" else " style=\"$it\"" }
            val im = p.image
            if (im != null) {
                val mime = when (im.ext.lowercase()) { "jpg", "jpeg" -> "image/jpeg"; "gif" -> "image/gif"; "webp" -> "image/webp"; else -> "image/png" }
                sb.append("<p$style><img src=\"data:$mime;base64,${Base64.getEncoder().encodeToString(im.bytes)}\" style=\"width:${Math.round(im.frac * 100)}%\" alt=\"\"></p>\n")
            } else if (p.table != null) {
                val t = p.table!!
                val fr = t.fractions()
                sb.append("<table${if (t.borders) " class=\"b\"" else ""}><colgroup>${fr.joinToString("") { "<col style=\"width:${Math.round(it * 100)}%\">" }}</colgroup>")
                t.cells.forEachIndexed { ri, r -> sb.append("<tr>"); r.forEachIndexed { ci, c ->
                    if (!t.isCovered(ri, ci)) { val sp = t.spanAt(ri, ci)
                        val sh = t.shading[TableData.richKey(ri, ci)]?.let { "background:${css(it)};" } ?: ""
                        sb.append("<td${if (sp.second > 1) " colspan=\"${sp.second}\"" else ""}${if (sp.first > 1) " rowspan=\"${sp.first}\"" else ""}${if (sh.isNotEmpty()) " style=\"$sh\"" else ""}>${esc(c).replace("\n", "<br>")}</td>") }
                }; sb.append("</tr>") }
                sb.append("</table>\n")
            } else if (p.textBox != null) {
                val tb = p.textBox!!
                sb.append("<div style=\"border:1pt solid #888;padding:8pt;${if (tb.fill != 0) "background:${css(tb.fill)};" else ""}${if (tb.shape == 2) "border-radius:50%;" else if (tb.shape == 1) "border-radius:12pt;" else ""}\">${esc(tb.text).replace("\n", "<br>")}</div>\n")
            } else {
            val anchors = m.bookmarks.filter { it.para === p }.joinToString("") { "<a id=\"${esc(it.name)}\"></a>" }
            val body = anchors + runs(p.runs, notes).ifEmpty { "<br>" }
            sb.append(when (p.style) {
                PStyle.TITLE -> "<p class=\"title\"$style>$body</p>"; PStyle.SUBTITLE -> "<p class=\"subtitle\"$style>$body</p>"
                PStyle.H1, PStyle.H2, PStyle.H3, PStyle.H4, PStyle.H5, PStyle.H6 -> "<h${p.style.outline}$style>$body</h${p.style.outline}>"
                PStyle.QUOTE -> "<blockquote$style>$body</blockquote>"
                PStyle.CODE -> { val s = (if (!pre) "<pre>" else "") + esc(p.text); pre = true; s }
                else -> "<p$style>$body</p>"
            }).append("\n")
            }
        }
        if (pre) sb.append("</pre>\n"); if (open.isNotEmpty()) { closeLists(0); sb.append("\n") }
        if (notes > 0) {
            sb.append("<section class=\"footnotes\"><ol>")
            m.footnotes.forEachIndexed { i, t -> sb.append("<li id=\"fn${i + 1}\">${esc(t)} <a href=\"#ref${i + 1}\">↩</a></li>") }
            sb.append("</ol></section>\n")
        }
        if (m.footer.isNotBlank()) sb.append("<footer>${esc(m.footer)}</footer>\n")
        return sb.append("</body></html>\n").toString()
    }
}
