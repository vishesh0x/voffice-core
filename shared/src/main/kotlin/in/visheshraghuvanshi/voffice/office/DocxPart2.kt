package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import java.io.InputStream
import java.io.OutputStream

object Docx {
    /** Text files larger than this do not open (a phone could run out of memory); 40 MB is about 700,000 lines. */
    const val TEXT_LIMIT = 40_000_000
    /** Lines longer than this are cut into pieces (at a space where there is one), because one huge text field makes the editor stall. */
    const val LINE_CUT = 4_000

    /** A line of a text file as one paragraph, or as pieces of at most [LINE_CUT] characters marked [Para.joined]. */
    fun cutLongLine(line: String): List<Para> {
        if (line.length <= LINE_CUT) return listOf(Para(PStyle.BODY, line))
        val out = ArrayList<Para>(line.length / LINE_CUT + 1)
        var at = 0
        while (at < line.length) {
            var end = minOf(at + LINE_CUT, line.length)
            if (end < line.length) {
                val space = line.lastIndexOf(' ', end - 1)
                if (space >= at + LINE_CUT * 3 / 4) end = space + 1
                else if (Character.isHighSurrogate(line[end - 1])) end--
            }
            out += Para(PStyle.BODY, line.substring(at, end)).also { it.joined = at > 0 }
            at = end
        }
        return out
    }

    /** Words in [runs] (runs of characters between white space), counted without copying the text. */
    fun words(runs: List<Run>): Int {
        var n = 0; var inWord = false
        for (r in runs) for (c in r.text) { val w = !c.isWhitespace(); if (w && !inWord) n++; inWord = w }
        return n
    }
    /**
     * Tracked changes in the document tree: accepting keeps insertions and drops deletions, rejecting does the opposite (deleted
     * text comes back as ordinary text). Moves count as a deletion at the old place and an insertion at the new one.
     */

    /** Reads a .docx/.docm/.dotx file (Rust core codec). */
    fun read(input: InputStream, rejectChanges: Boolean = false, keepChanges: Boolean = false): DocModel =
        RustDoc.readDocx(input.readBytes(), rejectChanges, keepChanges)

    /** Writes a .docx file (Rust core codec). */
    fun write(m: DocModel, out: OutputStream) { out.write(RustDoc.writeDocx(m)) }

    fun readText(input: InputStream, markdown: Boolean): DocModel {
        val bytes = input.readBounded(TEXT_LIMIT) ?: throw java.io.IOException("This file is too large to open")
        val lines = Formats.decodeText(bytes).removePrefix("\uFEFF").split("\n").map { it.trimEnd('\r') }
        if (!markdown) return DocModel(lines.flatMap { cutLongLine(it) })
        val out = ArrayList<Para>()
        // Footnote definitions "[^1]: text" (anywhere) become footnotes; "[^1]" in the text becomes the mark ¹.
        val defs = HashMap<Int, String>()
        val defRe = Regex("^\\[\\^(\\d+)]:\\s?(.*)$")
        // Nested list items are indented: a tab or 2+ spaces per level (4 is usual; 2 is common too).
        fun mdLevel(line: String): Int { val ws = line.takeWhile { it == ' ' || it == '\t' }; val cols = ws.fold(0) { a, c -> a + if (c == '\t') 4 else 1 }; return (if (cols >= 4 || cols == 0) cols / 4 else cols / 2).coerceIn(0, DocLists.MAX) }
        var k = 0
        while (k < lines.size) {
            val l = lines[k]
            if (l.trimStart().startsWith("```") || l.trimStart().startsWith("~~~")) {   // a fenced code block: each line a Code paragraph, as written
                val fence = l.trimStart().take(3); k++
                while (k < lines.size && !lines[k].trimStart().startsWith(fence)) { out += Para(PStyle.CODE, lines[k]); k++ }
                k++; continue
            }
            val def = defRe.matchEntire(l.trim())
            if (def != null) { def.groupValues[1].toIntOrNull()?.let { defs[it] = def.groupValues[2] }; k++; continue }
            val t = l.trimStart()
            // Pipe table: a header row, a --- separator row, then body rows.
            if (t.startsWith("|") && k + 1 < lines.size && Regex("^\\s*\\|?\\s*:?-{3,}.*").matches(lines[k + 1])) {
                fun cells(row: String) = row.trim().removePrefix("|").removeSuffix("|").split(Regex("(?<!\\\\)\\|")).map { it.trim().replace("\\|", "|") }
                val rows = ArrayList<List<String>>(); rows += cells(l); k += 2
                while (k < lines.size && lines[k].trimStart().startsWith("|")) { rows += cells(lines[k]); k++ }
                val cols = rows.maxOf { it.size }
                out += Para().also { it.table = TableData(rows.map { r -> r + List(cols - r.size) { "" } }) }
                continue
            }
            k++
            if (t.isEmpty()) continue   // blank lines only separate blocks
            out += when {
                Regex("^#{6} .*").matches(t) -> Para(PStyle.H6, mdInline(t.substringAfter(' ')))
                Regex("^#{5} .*").matches(t) -> Para(PStyle.H5, mdInline(t.substringAfter(' ')))
                Regex("^#{4} .*").matches(t) -> Para(PStyle.H4, mdInline(t.substringAfter(' ')))
                t.startsWith("### ") -> Para(PStyle.H3, mdInline(t.drop(4)))
                t.startsWith("## ") -> Para(PStyle.H2, mdInline(t.drop(3)))
                t.startsWith("# ") -> Para(PStyle.H1, mdInline(t.drop(2)))
                t.startsWith("- ") || t.startsWith("* ") || t.startsWith("+ ") -> Para(PStyle.BULLET, mdInline(t.drop(2).removePrefix("[ ] ").removePrefix("[x] "))).also { it.level = mdLevel(l) }
                t.startsWith("> ") -> Para(PStyle.QUOTE, mdInline(t.drop(2)))
                Regex("^\\d+[.)] .*").matches(t) -> Para(PStyle.NUMBER, mdInline(t.substringAfter(' '))).also { it.level = mdLevel(l) }
                else -> Para(PStyle.BODY, mdInline(t))
            }
        }
        return DocModel(out).also { m -> if (defs.isNotEmpty()) m.footnotes.addAll((1..defs.keys.max()).map { defs[it] ?: "" }) }
    }

    private val FOOTREF = Regex("^\\[\\^(\\d+)]")

    /** Inline Markdown: **bold** / __bold__, *italic* / _italic_, ~~strike~~, `code` and [links](url) become formatted runs. */
    internal fun mdInline(s: String): List<Run> {
        val out = ArrayList<Run>(); val sb = StringBuilder(); var b = false; var i = false; var st = false; var link: String? = null; var k = 0
        fun flush() { if (sb.isNotEmpty()) { out += Run(sb.toString(), b, i, strike = st, link = link); sb.clear() } }
        while (k < s.length) {
            val c = s[k]
            when {
                c == '\\' && k + 1 < s.length -> { sb.append(s[k + 1]); k += 2 }
                (s.startsWith("**", k) || s.startsWith("__", k)) -> { flush(); b = !b; k += 2 }
                s.startsWith("~~", k) -> { flush(); st = !st; k += 2 }
                c == '*' || (c == '_' && ((k == 0 || !s[k - 1].isLetterOrDigit()) || (k + 1 >= s.length || !s[k + 1].isLetterOrDigit()))) -> { flush(); i = !i; k++ }
                c == '`' -> { val e = s.indexOf('`', k + 1); if (e > k) { sb.append(s, k + 1, e); k = e + 1 } else { sb.append(c); k++ } }
                c == '[' && FOOTREF.find(s.substring(k)) != null -> {
                    val mt = FOOTREF.find(s.substring(k))!!; sb.append(Notes.sup(mt.groupValues[1].toInt())); k += mt.value.length
                }
                c == '[' -> {
                    val close = s.indexOf("](", k); val end = if (close > 0) s.indexOf(')', close) else -1
                    if (close > k && end > close) {
                        flush(); val url = s.substring(close + 2, end).trim()
                        out += mdInline(s.substring(k + 1, close)).map { it.copy(link = url.ifEmpty { null }) }; k = end + 1
                    } else { sb.append(c); k++ }
                }
                else -> { sb.append(c); k++ }
            }
        }
        flush()
        return Runs.norm(out)
    }

    fun toMarkdown(m0: DocModel): String {
        val m = m0.accepted()
        // Blocks are separated by a blank line (otherwise Markdown joins consecutive lines into one paragraph); list items stay together.
        val kept = m.paras.filter { it.image == null }
        val sb = StringBuilder(); var n = 0
        val mdNums = DocLists.numbers(m.paras)
        kept.forEachIndexed { idx, p ->
            val prevCode = idx > 0 && kept[idx - 1].style == PStyle.CODE && kept[idx - 1].table == null
            val isCode = p.style == PStyle.CODE && p.table == null
            if (prevCode && !isCode) sb.append("\n```")
            val tight = idx > 0 && (DocLists.isList(p) && DocLists.isList(kept[idx - 1]) || isCode && prevCode)
            if (idx > 0) sb.append(if (tight) "\n" else "\n\n")
            // Consecutive Code paragraphs are one fenced block, written as they are (no escaping inside a fence).
            if (isCode) { if (!prevCode) sb.append("```\n"); sb.append(p.text); if (idx == kept.lastIndex) sb.append("\n```"); return@forEachIndexed }
            val t = p.table
            if (t != null) {
                fun cell(x: String) = x.replace("\n", " ").replace("|", "\\|")
                val rows = t.cells.map { r -> "| " + r.joinToString(" | ") { cell(it) } + " |" }
                sb.append((listOf(rows.first(), "|" + " --- |".repeat(t.colCount)) + rows.drop(1)).joinToString("\n")); n = 0; return@forEachIndexed
            }
            n = if (p.style == PStyle.NUMBER) mdNums[m.paras.indexOf(p)] else 0
            // Markdown characters in the text are escaped (mdInline reads a backslash-escaped character literally): unescaped, "2*3" came back as "23" with
            // an italic run (EditingFeaturesTest.markdownKeepsLiteralAsterisksAndUnderscores).
            val txt = p.runs.joinToString("") { r -> var x = r.text.replace(Regex("[\\\\*_`\\[~]")) { "\\" + it.value }
                if (x.isBlank()) x else { if (r.i) x = "*$x*"; if (r.b) x = "**$x**"; if (r.strike) x = "~~$x~~"; r.link?.let { x = "[$x]($it)" }; x } }
                .let { x -> Notes.split(x, m.footnotes.size).joinToString("") { (t, n) -> if (n == 0) t else "[^$n]" } }
                // A line that starts like a heading, list, quote or table would come back as one: escape that first character.
                .let { x -> val lead = x.length - x.trimStart().length; val y = x.substring(lead)
                    when {
                        y.isNotEmpty() && y[0] in "#->+|" -> x.substring(0, lead) + "\\" + y
                        Regex("^\\d+[.)](\\s.*)?$").matches(y) -> x.substring(0, lead) + y.replaceFirst(Regex("^(\\d+)([.)])"), "$1\\\\$2")
                        else -> x
                    } }
            sb.append(when (p.style) {
                PStyle.TITLE, PStyle.H1 -> "# $txt"; PStyle.H2 -> "## $txt"; PStyle.H3 -> "### $txt"; PStyle.H4 -> "#### $txt"; PStyle.H5 -> "##### $txt"; PStyle.H6 -> "###### $txt"; PStyle.SUBTITLE -> "*$txt*"
                PStyle.BULLET -> "    ".repeat(p.level) + "- $txt"; PStyle.NUMBER -> "    ".repeat(p.level) + "$n. $txt"; PStyle.QUOTE -> "> $txt"; else -> txt
            })
        }
        m.footnotes.forEachIndexed { i, t -> sb.append(if (i == 0) "\n\n" else "\n").append("[^${i + 1}]: ").append(t) }
        return sb.append("\n").toString()
    }

    fun toPlain(m0: DocModel) = m0.accepted().let { m ->
        val sb = StringBuilder()
        for ((k, p) in m.flatText().withIndex()) { if (k > 0 && !p.joined) sb.append('\n'); Runs.plain(p.runs).let { sb.append(it) } }
        sb.toString() +
        (if (m.footnotes.isEmpty()) "" else "\n\n" + m.footnotes.mapIndexed { i, t -> "${Notes.sup(i + 1)} $t" }.joinToString("\n")) }
}
