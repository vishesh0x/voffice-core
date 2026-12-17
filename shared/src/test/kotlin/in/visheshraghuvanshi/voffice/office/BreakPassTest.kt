package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/**
 * Hostile but legitimate content a user can type or open: control characters, XML specials, emoji, right-to-left text, huge
 * values, odd names, empty files. Every format must write it, read it back and keep the text.
 */
class BreakPassTest {
    private val nasty = listOf(
        "Tags <b>&amp; \"quotes\" 'single' & ampersand",
        "Emoji 👩‍💻 🇮🇳 and astral 𝔘𝔫𝔦𝔠𝔬𝔡𝔢",
        "العربية والעברית mixed with English",
        "हिंदी पाठ और संयुक्ताक्षर क्षत्रिय",
        "Tab\there and trailing spaces   ",
        "Backslash \\ braces { } and \\par rtf words",
        "Dollar \$1 and percent %s %d",
    )

    private fun roundDoc(m: DocModel, ext: String): DocModel {
        val out = ByteArrayOutputStream(); Formats.writeDoc(m, "x.$ext", out)
        return Formats.readDoc(ByteArrayInputStream(out.toByteArray()), ext)
    }

    @Test fun docTextSurvivesEveryFormat() {
        val bad = mutableListOf<String>()
        for (ext in listOf("docx", "odt", "rtf", "md", "txt")) for (t in nasty) {
            val back = runCatching { roundDoc(DocModel(listOf(Para(PStyle.BODY, t))), ext) }
            val got = back.getOrNull()?.paras?.joinToString("\n") { it.text }?.trim()
            if (got != t.trim()) bad += "$ext: '$t' -> ${back.exceptionOrNull() ?: "'$got'"}"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun controlCharactersDoNotCorruptXml() {
        // Pasted text can hold control characters, which XML 1.0 forbids: the file must still open.
        val t = "a\u0001b\u0008c\u000Bd\u000Ce\u001Ff￾g"
        val bad = mutableListOf<String>()
        for (ext in listOf("docx", "odt", "rtf")) {
            val r = runCatching { roundDoc(DocModel(listOf(Para(PStyle.BODY, t))), ext) }
            val got = r.getOrNull()?.paras?.joinToString { it.text }
            if (got == null || !got.startsWith("a") || !got.contains("g")) bad += "$ext -> ${r.exceptionOrNull() ?: got}"
        }
        val s = Sheet("S"); s.set(0, 0, t)
        for (ext in listOf("xlsx", "ods")) {
            val r = runCatching { val o = ByteArrayOutputStream(); Formats.writeSheet(Workbook(mutableListOf(s)), "x.$ext", o); Formats.readSheet(ByteArrayInputStream(o.toByteArray()), ext) }
            val got = r.getOrNull()?.sheets?.get(0)?.raw(0, 0)
            if (got == null || !got.startsWith("a") || !got.contains("g")) bad += "$ext -> ${r.exceptionOrNull() ?: got}"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun emptyDocumentsRoundTrip() {
        for (ext in listOf("docx", "odt", "rtf", "md", "txt")) {
            val back = roundDoc(DocModel(), ext)
            assertTrue(ext, back.paras.isNotEmpty())
        }
        for (ext in listOf("docx", "odt", "rtf", "md", "txt")) {
            val back = Formats.readDoc(ByteArrayInputStream(ByteArray(0)), ext.takeIf { it in setOf("md", "txt") } ?: "txt")
            assertTrue(back.paras.isNotEmpty())
        }
    }

    @Test fun sheetTextSurvivesEveryFormat() {
        val bad = mutableListOf<String>()
        for (ext in listOf("xlsx", "ods", "csv")) {
            val s = Sheet("S"); nasty.forEachIndexed { i, t -> s.set(i, 0, t) }
            s.set(0, 1, "line one\nline two"); s.set(1, 1, "a,b;c\"d"); s.set(2, 1, "'leading apostrophe"); s.set(3, 1, "   ")
            val r = runCatching { val o = ByteArrayOutputStream(); Formats.writeSheet(Workbook(mutableListOf(s)), "x.$ext", o); Formats.readSheet(ByteArrayInputStream(o.toByteArray()), ext) }
            val b = r.getOrNull()?.sheets?.get(0)
            if (b == null) { bad += "$ext: ${r.exceptionOrNull()}"; continue }
            nasty.forEachIndexed { i, t -> if (b.raw(i, 0) != t) bad += "$ext row $i: '${b.raw(i, 0)}'" }
            for (i in 0..3) if (b.raw(i, 1) != s.raw(i, 1)) bad += "$ext B${i + 1}: '${s.raw(i, 1)}' -> '${b.raw(i, 1)}'"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun oddSheetNamesRoundTrip() {
        val bad = mutableListOf<String>()
        for (ext in listOf("xlsx", "ods")) {
            val a = Sheet("It's & <ok>"); a.set(0, 0, "5")
            val b = Sheet("Second sheet"); b.set(0, 0, "='It''s & <ok>'!A1*2")
            val r = runCatching { val o = ByteArrayOutputStream(); Formats.writeSheet(Workbook(mutableListOf(a, b)), "x.$ext", o); Formats.readSheet(ByteArrayInputStream(o.toByteArray()), ext) }
            val wb = r.getOrNull()
            if (wb == null) { bad += "$ext: ${r.exceptionOrNull()}"; continue }
            if (wb.sheets.map { it.name } != listOf("It's & <ok>", "Second sheet")) bad += "$ext names ${wb.sheets.map { it.name }}"
            if (wb.sheets[1].display(0, 0) != "10") bad += "$ext value '${wb.sheets[1].display(0, 0)}' raw '${wb.sheets[1].raw(0, 0)}'"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test(timeout = 20_000) fun hostileFormulasGiveErrorsNotCrashes() {
        val s = Sheet("S"); Workbook(mutableListOf(s))
        val cases = listOf("=1/0", "=A1", "=", "=SUM(", "=\"abc", "=1+", "=((((1))))", "=" + "(".repeat(5000) + "1" + ")".repeat(5000),
            "=10^400", "=-10^400", "=SQRT(-1)", "=LN(0)", "=SUM(A1:XFD1048576)", "=Nope!A1", "=ZZZZZ99999999", "=1E+999", "=\"a\"*2",
            "=IF(", "=SUM(1,,2)", "=--1", "=+-+1", "=1%%", "=A1:A3", "=AVERAGE()", "=CONCAT(" + "\"x\",".repeat(3000) + "\"y\")", "=B1", "=C1+1")
        val bad = mutableListOf<String>()
        s.set(0, 2, "=B1"); s.set(0, 1, "=C1+1")   // a cycle through two cells
        cases.forEachIndexed { i, f ->
            s.set(i + 2, 0, f)
            val v = runCatching { s.display(i + 2, 0) }
            if (v.isFailure) bad += "$f -> ${v.exceptionOrNull()}"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
        assertTrue(s.display(2, 0).startsWith("#"))                       // 1/0
        assertTrue(s.display(0, 1).startsWith("#"))                       // cycle
    }

    @Test fun rowAndColumnEditsKeepReferencesHonest() {
        val s = Sheet("S"); Workbook(mutableListOf(s))
        s.set(0, 0, "1"); s.set(1, 0, "2"); s.set(2, 0, "3"); s.set(3, 0, "=SUM(A1:A3)"); s.set(4, 0, "=A2*10")
        s.deleteRow(1)
        assertEquals("4", s.display(2, 0))
        assertTrue("deleted reference: '${s.raw(3, 0)}' = ${s.display(3, 0)}", s.display(3, 0).startsWith("#"))
        s.insertRow(0)
        assertEquals("4", s.display(3, 0))
        s.deleteCol(0); s.insertCol(0)
        assertTrue(s.raw(3, 0).isEmpty())
    }

    @Test fun sortWithMixedValuesIsStable() {
        val s = Sheet("S"); Workbook(mutableListOf(s))
        listOf("Name", "10", "b", "", "2", "TRUE", "A", "=1/0", "-3").forEachIndexed { i, v -> s.set(i, 0, v) }
        s.sortBy(0, true, header = true)
        assertEquals("Name", s.raw(0, 0))
        val vals = (1..8).map { s.raw(it, 0) }
        assertEquals(8, vals.size)
        assertTrue(vals.toString(), vals.containsAll(listOf("10", "b", "2", "TRUE", "A", "=1/0", "-3")))
    }

    @Test fun findAndReplaceTakeLiteralText() {
        val m = DocModel(listOf(Para(PStyle.BODY, "Cost (USD) is \$5.00 [approx] a.b*c"), Para(PStyle.BODY, "no match")))
        assertEquals(1, m.countMatches("(USD)")); assertEquals(1, m.countMatches("[approx]")); assertEquals(1, m.countMatches("a.b*c"))
        assertEquals(1, m.replaceAll("\$5.00", "\$1\\0"))
        assertEquals("Cost (USD) is \$1\\0 [approx] a.b*c", m.paras[0].text)
        assertEquals(0, m.replaceAll("", "x"))
        val s = Sheet("S"); s.set(0, 0, "a.b (x) [y] \$z")
        assertEquals(1, replaceCells(s, "(x)", "\$1"))
        assertEquals("a.b \$1 [y] \$z", s.raw(0, 0))
    }

    @Test fun decksWithHostileTextRoundTrip() {
        val bad = mutableListOf<String>()
        val slides = nasty.map { BSlide(it, "body $it", "notes $it") }
        val o = ByteArrayOutputStream(); Pptx.write(outlineToDeck(slides, BThemes[0]), o)
        val bytes = o.toByteArray()
        val d = Pptx.read(ByteArrayInputStream(bytes))
        if (d.slides.size != slides.size) bad += "slide count ${d.slides.size}"
        d.slides.forEachIndexed { i, sl ->
            val text = sl.shapes.flatMap { it.lines }.joinToString("\n") { it.text }
            if (!text.contains(nasty[i].trim())) bad += "slide $i: '$text'"
            if (sl.notes.trim() != "notes ${nasty[i]}".trim()) bad += "notes $i: '${sl.notes}'"
        }
        // Edited in place: typed text, notes and a new slide with hostile text.
        val doc = PptxDoc(readZip(ByteArrayInputStream(bytes)))
        val evil = "x\u0001 <tag> & 👩‍💻 \$1"
        doc.setText(doc.deck().slides[0].shapes.flatMap { it.lines }.first(), evil)
        doc.setNotes(0, evil); doc.addSlide(0, SlideLayouts.TITLE, listOf(evil, evil, evil)); doc.addTextBox(1, evil)
        val o2 = ByteArrayOutputStream(); doc.write(o2)
        val back = runCatching { Pptx.read(ByteArrayInputStream(o2.toByteArray())) }
        val d2 = back.getOrNull()
        if (d2 == null) bad += "edited: ${back.exceptionOrNull()}"
        else {
            val all = d2.slides.joinToString("|") { s -> s.shapes.flatMap { it.lines }.joinToString("\n") { it.text } + "#" + s.notes }
            if (!all.contains("<tag> & 👩‍💻 \$1")) bad += "edited text lost: $all"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun garbageFilesFailCleanly() {
        val junk = listOf(ByteArray(0), "not a zip".toByteArray(), ByteArray(4096) { (it * 31).toByte() },
            byteArrayOf(0x50, 0x4B, 0x03, 0x04) + ByteArray(100))
        val bad = mutableListOf<String>()
        for (b in junk) {
            for (f in listOf("docx", "odt", "rtf", "doc")) runCatching { Formats.readDoc(ByteArrayInputStream(b), f) }.exceptionOrNull()?.let { if (it !is java.io.IOException && it !is IllegalArgumentException && it !is IllegalStateException) bad += "doc $f ${b.size}: $it" }
            for (f in listOf("xlsx", "ods", "csv", "xls")) runCatching { Formats.readSheet(ByteArrayInputStream(b), f) }.exceptionOrNull()?.let { if (it is Error) bad += "sheet $f ${b.size}: $it" }
            runCatching { Pptx.read(ByteArrayInputStream(b)) }.exceptionOrNull()?.let { if (it is Error) bad += "pptx ${b.size}: $it" }
            runCatching { Odf.readOdp(ByteArrayInputStream(b)) }.exceptionOrNull()?.let { if (it is Error) bad += "odp ${b.size}: $it" }
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun renamingASheetKeepsFormulasPointingAtIt() {
        val a = Sheet("Data"); a.set(0, 0, "5"); a.set(1, 0, "7")
        val b = Sheet("Report")
        b.set(0, 0, "=Data!A1*2"); b.set(1, 0, "=SUM(data!A1:A2)"); b.set(2, 0, "=\"Data!A1\"&Data!A2"); b.set(3, 0, "=Database!A1")
        val wb = Workbook(mutableListOf(a, b))
        assertEquals("10", b.display(0, 0))
        wb.renameSheet(a, "Sales 2026")
        assertEquals("='Sales 2026'!A1*2", b.raw(0, 0)); assertEquals("10", b.display(0, 0))
        assertEquals("12", b.display(1, 0))
        assertEquals("=\"Data!A1\"&'Sales 2026'!A2", b.raw(2, 0)); assertEquals("Data!A17", b.display(2, 0))
        assertEquals("=Database!A1", b.raw(3, 0))                          // a different sheet with a longer name
        wb.renameSheet(a, "It's")
        assertEquals("='It''s'!A1*2", b.raw(0, 0)); assertEquals("10", b.display(0, 0))
        wb.renameSheet(a, "Plain")
        assertEquals("=Plain!A1*2", b.raw(0, 0)); assertEquals("10", b.display(0, 0))
        wb.renameSheet(a, "B2")                                            // looks like a cell, so it is quoted
        assertEquals("='B2'!A1*2", b.raw(0, 0)); assertEquals("10", b.display(0, 0))
        wb.duplicateSheet(0); assertEquals("B2 (2)", wb.sheets[1].name)
        assertTrue(wb.removeSheet(0))
        assertTrue("deleted sheet: ${b.display(0, 0)}", b.display(0, 0).startsWith("#"))
    }

    @Test fun markdownKeepsLiteralPunctuation() {
        val lines = listOf("# not a heading", "- not a bullet", "1. not a list", "Price * 2 = 4 * 1", "*stars* and _under_ and `tick`",
            "[not](a link)", "> not a quote", "a\\b back\\slash", "snake_case_name and 2*3*4", "---")
        val back = roundDoc(DocModel(lines.map { Para(PStyle.BODY, it) }), "md")
        val got = back.paras.map { it.text }.filter { it.isNotEmpty() }
        val bad = lines.zip(got + List(lines.size) { "<missing>" }).filter { (a, b) -> a != b } +
            back.paras.filter { it.style != PStyle.BODY }.map { it.text to it.style.toString() }
        assertTrue(bad.joinToString("\n") + "\nall: $got", bad.isEmpty())
        assertTrue(back.paras.flatMap { it.runs }.none { it.b || it.i })
    }

    @Test fun csvFromOtherTools() {
        fun read(b: ByteArray) = Formats.readSheet(ByteArrayInputStream(b), "csv").sheets[0]
        val bad = mutableListOf<String>()
        fun expect(name: String, b: ByteArray, cells: List<List<String>>) {
            val r = runCatching { read(b) }; val sh = r.getOrNull()
            if (sh == null) { bad += "$name: ${r.exceptionOrNull()}"; return }
            cells.forEachIndexed { y, row -> row.forEachIndexed { x, v -> if (sh.raw(y, x) != v) bad += "$name ${refName(y, x)}: '${sh.raw(y, x)}' want '$v'" } }
        }
        expect("semicolon", "Name;Amount\r\nPens;1,50\r\nInk;2\r\n".toByteArray(), listOf(listOf("Name", "Amount"), listOf("Pens", "1,50"), listOf("Ink", "2")))
        expect("tab", "Name\tAmount\nPens\t12\n".toByteArray(), listOf(listOf("Name", "Amount"), listOf("Pens", "12")))
        expect("bom", byteArrayOf(0xEF.toByte(), 0xBB.toByte(), 0xBF.toByte()) + "Name,Qty\nA,1\n".toByteArray(), listOf(listOf("Name", "Qty"), listOf("A", "1")))
        expect("quoted newline", "a,\"line1\nline2\",c\n".toByteArray(), listOf(listOf("a", "line1\nline2", "c")))
        expect("cp1252", "Caf\u00e9,\u00a35\n".toByteArray(Charsets.ISO_8859_1), listOf(listOf("Café", "£5")))
        expect("utf16", "Name,Qty\nA,1\n".toByteArray(Charsets.UTF_16), listOf(listOf("Name", "Qty"), listOf("A", "1")))
        expect("ragged", "a,b,c\n1\n2,3\n".toByteArray(), listOf(listOf("a", "b", "c"), listOf("1", "", ""), listOf("2", "3")))
        expect("formula injection kept as text", "=1+1,@SUM(A1)\n".toByteArray(), listOf(listOf("=1+1", "@SUM(A1)")))
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun deckEditsAtTheEdges() {
        val o = ByteArrayOutputStream(); Pptx.write(outlineToDeck(listOf(BSlide("Only slide", "body")), BThemes[0]), o)
        val doc = PptxDoc(readZip(ByteArrayInputStream(o.toByteArray())))
        val bad = mutableListOf<String>()
        fun step(name: String, f: () -> Unit) { runCatching(f).exceptionOrNull()?.let { bad += "$name: $it" } }
        step("delete only slide") { doc.delete(0) }
        step("move out of range") { doc.move(0, 5); doc.move(-1, 0) }
        step("duplicate out of range") { doc.duplicate(3) }
        step("notes out of range") { doc.setNotes(9, "x") }
        step("background out of range") { doc.setBackground(9, 0xFF000000.toInt()) }
        step("text box out of range") { doc.addTextBox(9, "x") }
        step("transition out of range") { doc.setTransition(9, Transitions.FADE) }
        step("add after end") { doc.addSlide(50, SlideLayouts.TITLE, listOf("t", "s", "b")) }
        val count = doc.deck().slides.size
        if (count < 1) bad += "deck has no slides left"
        val o2 = ByteArrayOutputStream(); step("write") { doc.write(o2) }
        val back = runCatching { Pptx.read(ByteArrayInputStream(o2.toByteArray())) }
        if (back.getOrNull()?.slides?.size != count) bad += "reread: ${back.exceptionOrNull() ?: back.getOrNull()?.slides?.size} vs $count"
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test fun odpEditsAtTheEdges() {
        val f = java.io.File(System.getProperty("corpus.dir") ?: "src/test/resources/corpus", "launch.odp")
        val doc = OdpDoc(readZip(f.inputStream()))
        val bad = mutableListOf<String>()
        fun step(name: String, fn: () -> Unit) { runCatching(fn).exceptionOrNull()?.let { bad += "$name: $it" } }
        repeat(doc.deck().slides.size + 2) { step("delete $it") { doc.delete(0) } }
        step("move out of range") { doc.move(0, 5); doc.move(-1, 0) }
        step("duplicate out of range") { doc.duplicate(3) }
        step("notes") { doc.setNotes(0, "x\u0001 <b> & 👩‍💻"); doc.setNotes(9, "x") }
        step("text box") { doc.addTextBox(0, "x\u0001 <b> & 👩‍💻"); doc.addTextBox(9, "x") }
        step("transition") { doc.setTransition(9, Transitions.FADE) }
        step("add after end") { doc.addSlide(50, SlideLayouts.TITLE, listOf("t <&>", "s", "b")) }
        val count = doc.deck().slides.size
        if (count < 1) bad += "deck has no slides left"
        val o2 = ByteArrayOutputStream(); step("write") { doc.write(o2) }
        val back = runCatching { Odf.readOdp(ByteArrayInputStream(o2.toByteArray())) }
        if (back.getOrNull()?.slides?.size != count) bad += "reread: ${back.exceptionOrNull() ?: back.getOrNull()?.slides?.size} vs $count"
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test(timeout = 30_000) fun sheetLimitsRoundTrip() {
        val bad = mutableListOf<String>()
        for (ext in listOf("xlsx", "ods")) {
            val sh = Sheet("S")
            sh.set(1_048_575, 16_383, "last"); sh.set(0, 0, "1E+308"); sh.set(0, 1, "-0.000000001"); sh.set(0, 2, "12345678901234567890")
            sh.set(0, 3, "x".repeat(32_767)); sh.set(0, 4, "=XFD1048576"); sh.set(0, 5, "007"); sh.set(0, 6, "1/2/2026"); sh.set(0, 7, "TRUE")
            val r = runCatching { val o = ByteArrayOutputStream(); Formats.writeSheet(Workbook(mutableListOf(sh)), "x.$ext", o); Formats.readSheet(ByteArrayInputStream(o.toByteArray()), ext) }
            val b = r.getOrNull()?.sheets?.get(0)
            if (b == null) { bad += "$ext: ${r.exceptionOrNull()}"; continue }
            if (b.raw(1_048_575, 16_383) != "last") bad += "$ext last cell: '${b.raw(1_048_575, 16_383)}'"
            if (b.raw(0, 3).length != 32_767) bad += "$ext long text ${b.raw(0, 3).length}"
            if (b.display(0, 4) != "last") bad += "$ext ref to last cell: '${b.display(0, 4)}'"
            if (b.display(0, 5) != sh.display(0, 5)) bad += "$ext typed 007 shows '${b.display(0, 5)}', was '${sh.display(0, 5)}'"
            for (c in listOf(0, 1)) if (b.raw(0, c).toDoubleOrNull() != sh.raw(0, c).toDouble()) bad += "$ext ${refName(0, c)} '${b.raw(0, c)}'"
            if (b.display(0, 7) != sh.display(0, 7)) bad += "$ext bool '${b.display(0, 7)}'"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }
}
