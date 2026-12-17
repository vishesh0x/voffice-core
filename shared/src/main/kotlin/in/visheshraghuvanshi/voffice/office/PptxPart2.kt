package `in`.visheshraghuvanshi.voffice.office

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import documents.core.SlideFill
import documents.core.SlideShapeStyle
import documents.core.SlideTheme
import documents.core.SlideRect
import documents.core.slideApplyThemeXml
import documents.core.slideBgXml
import documents.core.slideFontScale
import documents.core.slideRescale
import documents.core.slideSldSzXml
import documents.core.slideThemeFromXml
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

object Pptx {
    private const val NS = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\""
    private const val HDR = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>"
    private const val EMU = 12700f

    fun read(input: InputStream): Deck = PptxDoc(readZip(input)).deck()

    internal fun parseSlide(root: Node, rels: Map<String, String>, z: Map<String, ByteArray>, wE: Float, hE: Float, imgs: MutableMap<String, Picture?>): SlideM {
        fun color(n: Node?): Int? = n?.child("a:solidFill")?.child("a:srgbClr")?.attr("val")?.let { runCatching { (0xFF000000 or it.toLong(16)).toInt() }.getOrNull() }
        val bg = root.all("p:bg").firstOrNull()?.all("a:srgbClr")?.firstOrNull()?.attr("val")?.let { runCatching { (0xFF000000 or it.toLong(16)).toInt() }.getOrNull() }
        val shapes = mutableListOf<SShape>()
        val tree = root.all("p:spTree").firstOrNull()
        tree?.let { t ->
            for (n in t.all("p:sp") + t.all("p:pic")) {
                val spPr = n.child("p:spPr")
                val xf = spPr?.child("a:xfrm")
                val off = xf?.child("a:off"); val ext = xf?.child("a:ext")
                val ph = n.all("p:ph").firstOrNull()?.attr("type")
                var x = (off?.attr("x")?.toFloatOrNull() ?: Float.NaN) / wE
                var y = (off?.attr("y")?.toFloatOrNull() ?: Float.NaN) / hE
                var w = (ext?.attr("cx")?.toFloatOrNull() ?: Float.NaN) / wE
                var h = (ext?.attr("cy")?.toFloatOrNull() ?: Float.NaN) / hE
                val isTitle = ph == "title" || ph == "ctrTitle"
                if (x.isNaN() || w.isNaN()) {
                    if (isTitle) { x = 0.06f; y = 0.06f; w = 0.88f; h = 0.2f } else { x = 0.06f; y = 0.28f; w = 0.88f; h = 0.64f }
                }
                if (n.name == "p:pic") {
                    val rid = n.all("a:blip").firstOrNull()?.attr("r:embed")
                    val target = rels[rid]?.let { if (it.startsWith("/")) it.drop(1) else "ppt/" + it.removePrefix("../") }
                    if (target != null) {
                        val bm = imgs.getOrPut(target) { z[target]?.let { Picture.of(it) } }
                        if (bm != null) shapes += SShape(x, y, w, h, image = bm)
                    }
                    continue
                }
                val lines = mutableListOf<SLine>()
                for (p in n.child("p:txBody")?.kids("a:p") ?: emptyList()) {
                    val rs = p.kids("a:r")
                    val txt = rs.joinToString("") { r -> r.child("a:t")?.text ?: "" }
                    if (txt.isBlank()) continue
                    val rpr = rs.firstOrNull()?.child("a:rPr")
                    val size = rpr?.attr("sz")?.toFloatOrNull()?.div(100f) ?: if (isTitle) 36f else if (ph == "body") 20f else 18f
                    lines += SLine(txt, size, rpr?.attr("b") == "1" || isTitle, p.child("a:pPr")?.child("a:buChar") != null || (ph == "body" && xf == null), color(rpr), ref = p)
                }
                val fill = color(spPr)
                if (lines.isNotEmpty() || fill != null) shapes += SShape(x, y, w, h, lines, fill, center = isTitle && ph == "ctrTitle", geom = spPr?.child("a:prstGeom")?.attr("prst") ?: "rect")
            }
        }
        return SlideM(shapes, bg)
    }

    // ---------------------------------------------------------------- drawing (shared by screen + PDF)
    private fun hex(c: Int) = "%06X".format(c and 0xFFFFFF)
    private fun rels(vararg r: Triple<String, String, String>) = HDR + "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
        r.joinToString("") { "<Relationship Id=\"${it.first}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/${it.second}\" Target=\"${it.third}\"/>" } + "</Relationships>"

    /** One shape of [Pptx.write] as DrawingML: a picture (its bytes stored through [media], which returns the relationship id) or a
     *  preset shape with fill, outline, rotation and fully formatted paragraphs. [id] is its cNvPr id, which is also its [SShape.key]. */
    private fun shapeXml(sh: SShape, id: Int, cx: Long, cy: Long, idOfKey: (Int?) -> Int?,
                         media: (Picture) -> String, mediaFile: (SMedia) -> String): String {
        val sb = StringBuilder()
        val inv = sh.geom == "lineInv"
        val rot = if (sh.rotation != 0f) " rot=\"${(sh.rotation * 60000).toLong()}\"" else ""
        val xfrm = "<a:xfrm$rot${if (sh.flipH) " flipH=\"1\"" else ""}${if (inv != sh.flipV) " flipV=\"1\"" else ""}><a:off x=\"${(sh.x * cx).toLong()}\" y=\"${(sh.y * cy).toLong()}\"/><a:ext cx=\"${(sh.w * cx).toLong().coerceAtLeast(0)}\" cy=\"${(sh.h * cy).toLong().coerceAtLeast(0)}\"/></a:xfrm>"
        val img = sh.image
        val descr = sh.altText?.takeIf { it.isNotBlank() }?.let { " descr=\"${esc(it)}\"" } ?: ""
        if (img != null || sh.media != null) {
            val poster = img ?: Picture(SlideMedia.placeholderPoster, 1, 1)
            val rid = media(poster)
            val m = sh.media
            val nvPr = if (m == null) "<p:nvPr/>" else {
                val fileRid = mediaFile(m)
                val tag = if (m.kind == MediaKinds.AUDIO) "a:audioFile" else "a:videoFile"
                "<p:nvPr><$tag r:link=\"$fileRid\"/></p:nvPr>"
            }
            val crop = sh.crop?.takeIf { !it.isEmpty }?.let { c ->
                fun v(f: Float) = (f.coerceIn(0f, 0.9f) * 100000).toInt()
                "<a:srcRect l=\"${v(c.left)}\" t=\"${v(c.top)}\" r=\"${v(c.right)}\" b=\"${v(c.bottom)}\"/>"
            } ?: ""
            sb.append("<p:pic><p:nvPicPr><p:cNvPr id=\"$id\" name=\"${if (m == null) "Picture" else if (m.kind == MediaKinds.AUDIO) "Audio" else "Video"} ${id - 1}\"$descr/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>$nvPr</p:nvPicPr>")
            sb.append("<p:blipFill><a:blip r:embed=\"$rid\"/>$crop<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>$xfrm<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>")
            return sb.toString()
        }
        if (sh.connector != null) {
            val conn = sh.connector!!
            val st = idOfKey(conn.startId)?.let { "<a:stCxn id=\"$it\" idx=\"${SlideConnectors.siteOf(conn.startSide)}\"/>" } ?: ""
            val en = idOfKey(conn.endId)?.let { "<a:endCxn id=\"$it\" idx=\"${SlideConnectors.siteOf(conn.endSide)}\"/>" } ?: ""
            val ends = listOf("none", "triangle", "stealth", "diamond", "oval", "arrow")
            val head = ends.getOrNull(sh.head)?.takeIf { sh.head > 0 }?.let { "<a:headEnd type=\"$it\"/>" } ?: ""
            val tail = ends.getOrNull(sh.tail)?.takeIf { sh.tail > 0 }?.let { "<a:tailEnd type=\"$it\"/>" } ?: ""
            val ln = if (sh.line != null) "<a:ln w=\"${(if (sh.lineW > 0f) sh.lineW else 1.5f) * 12700}\"><a:solidFill><a:srgbClr val=\"${hex(sh.line)}\"/></a:solidFill>$head$tail</a:ln>"
                else "<a:ln>$head$tail</a:ln>"
            sb.append("<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"$id\" name=\"Connector ${id - 1}\"$descr/><p:cNvCxnSpPr>$st$en</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr>")
            sb.append("<p:spPr>$xfrm<a:prstGeom prst=\"${esc(sh.geom)}\"><a:avLst/></a:prstGeom>$ln</p:spPr></p:cxnSp>")
            return sb.toString()
        }
        val prst = when (sh.geom) { "line", "lineInv" -> "line"; else -> sh.geom }
        sb.append("<p:sp><p:nvSpPr><p:cNvPr id=\"$id\" name=\"Shape ${id - 1}\"$descr/><p:cNvSpPr${if (sh.lines.isNotEmpty() && sh.fill == null && sh.line == null) " txBox=\"1\"" else ""}/><p:nvPr/></p:nvSpPr><p:spPr>$xfrm<a:prstGeom prst=\"$prst\"><a:avLst/></a:prstGeom>")
        sb.append(if (sh.fill != null) "<a:solidFill><a:srgbClr val=\"${hex(sh.fill)}\"/></a:solidFill>" else "<a:noFill/>")
        sb.append(if (sh.line != null) "<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"${hex(sh.line)}\"/></a:solidFill></a:ln>" else "<a:ln><a:noFill/></a:ln>")
        val anchor = when (if (sh.anchor >= 0) sh.anchor else if (sh.center) 1 else 0) { 1 -> "ctr"; 2 -> "b"; else -> "t" }
        sb.append("</p:spPr><p:txBody><a:bodyPr wrap=\"square\" anchor=\"$anchor\"><a:normAutofit/></a:bodyPr><a:lstStyle/>")
        if (sh.lines.isEmpty()) sb.append("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>")
        for (l in sh.lines) {
            val algn = when (if (l.align >= 0) l.align else if (sh.center) 1 else -1) { 0 -> " algn=\"l\""; 1 -> " algn=\"ctr\""; 2 -> " algn=\"r\""; else -> "" }
            val lvl = if (l.level > 0) " lvl=\"${l.level}\"" else ""
            val marL = if (l.bullet || l.numbered) " marL=\"${285750 + 457200 * l.level}\" indent=\"-285750\"" else if (l.level > 0) " marL=\"${457200 * l.level}\" indent=\"0\"" else ""
            sb.append("<a:p><a:pPr$marL$lvl$algn>")
            if (l.spacing != 1f) sb.append("<a:lnSpc><a:spcPct val=\"${(l.spacing * 100000).toInt()}\"/></a:lnSpc>")
            sb.append(when { l.numbered -> "<a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\"/>"; l.bullet -> "<a:buChar char=\"${esc(l.bulletChar)}\"/>"; else -> "<a:buNone/>" })
            sb.append("</a:pPr>")
            if (l.words.isEmpty()) { sb.append("<a:endParaRPr lang=\"en-US\" sz=\"${(l.sizePt * 100).toInt()}\"/></a:p>"); continue }
            sb.append("<a:r><a:rPr lang=\"en-US\" sz=\"${(l.sizePt * 100).toInt()}\"${if (l.bold) " b=\"1\"" else ""}${if (l.italic) " i=\"1\"" else ""}${if (l.underline) " u=\"sng\"" else ""} dirty=\"0\">")
            l.color?.let { sb.append("<a:solidFill><a:srgbClr val=\"${hex(it)}\"/></a:solidFill>") }
            l.font?.let { sb.append("<a:latin typeface=\"${esc(it)}\"/><a:cs typeface=\"${esc(it)}\"/>") }
            sb.append("</a:rPr><a:t>${esc(l.words)}</a:t></a:r></a:p>")
        }
        sb.append("</p:txBody></p:sp>")
        return sb.toString()
    }

    fun write(deck: Deck, out: OutputStream) {
        val cx = (deck.wPt * EMU).toLong(); val cy = (deck.hPt * EMU).toLong()
        ZipOutputStream(out).use { z ->
            fun put(n: String, s: String) { z.putNextEntry(ZipEntry(n)); z.write(s.toByteArray()); z.closeEntry() }
            val n = deck.slides.size
            val noted = deck.slides.indices.filter { deck.slides[it].notes.isNotBlank() }
            val mediaDefaults = deck.slides.flatMap { it.shapes }.mapNotNull { it.media }
                .associate { SlideMedia.extOf(it.mime, it.name) to it.mime }
                .entries.joinToString("") { "<Default Extension=\"${it.key}\" ContentType=\"${esc(it.value)}\"/>" }
            put("[Content_Types].xml", HDR + "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Default Extension=\"webp\" ContentType=\"image/webp\"/>$mediaDefaults<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>" +
                (1..n).joinToString("") { "<Override PartName=\"/ppt/slides/slide$it.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>" } +
                (if (noted.isEmpty()) "" else "<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/><Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>" +
                    noted.joinToString("") { "<Override PartName=\"/ppt/notesSlides/notesSlide${it + 1}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>" }) + "</Types>")
            put("_rels/.rels", rels(Triple("rId1", "officeDocument", "ppt/presentation.xml")))
            put("ppt/presentation.xml", HDR + "<p:presentation $NS><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>" +
                (if (noted.isEmpty()) "" else "<p:notesMasterIdLst><p:notesMasterId r:id=\"rId${n + 2}\"/></p:notesMasterIdLst>") + "<p:sldIdLst>" +
                (1..n).joinToString("") { "<p:sldId id=\"${255 + it}\" r:id=\"rId${it + 1}\"/>" } + "</p:sldIdLst><p:sldSz cx=\"$cx\" cy=\"$cy\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>")
            put("ppt/_rels/presentation.xml.rels", rels(Triple("rId1", "slideMaster", "slideMasters/slideMaster1.xml"), *(1..n).map { Triple("rId${it + 1}", "slide", "slides/slide$it.xml") }.toTypedArray(),
                *(if (noted.isEmpty()) emptyArray() else arrayOf(Triple("rId${n + 2}", "notesMaster", "notesMasters/notesMaster1.xml")))))
            val empty = "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>"
            put("ppt/slideMasters/slideMaster1.xml", HDR + "<p:sldMaster $NS>$empty<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>")
            put("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(Triple("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), Triple("rId2", "theme", "../theme/theme1.xml")))
            put("ppt/slideLayouts/slideLayout1.xml", HDR + "<p:sldLayout $NS type=\"blank\" preserve=\"1\">${empty.replace("<p:cSld>", "<p:cSld name=\"Blank\">")}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>")
            put("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(Triple("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")))
            val fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>"
            val ln = "<a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>"
            put("ppt/theme/theme1.xml", HDR + "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Voffice\"><a:themeElements><a:clrScheme name=\"Voffice\"><a:dk1><a:srgbClr val=\"181816\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"3A372F\"/></a:dk2><a:lt2><a:srgbClr val=\"FFF3E7\"/></a:lt2><a:accent1><a:srgbClr val=\"FDE99B\"/></a:accent1><a:accent2><a:srgbClr val=\"9BD8A9\"/></a:accent2><a:accent3><a:srgbClr val=\"B8CAF5\"/></a:accent3><a:accent4><a:srgbClr val=\"EDFE5E\"/></a:accent4><a:accent5><a:srgbClr val=\"3D5FA8\"/></a:accent5><a:accent6><a:srgbClr val=\"2F5D3D\"/></a:accent6><a:hlink><a:srgbClr val=\"3D5FA8\"/></a:hlink><a:folHlink><a:srgbClr val=\"666666\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Voffice\"><a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Voffice\"><a:fillStyleLst>$fill$fill$fill</a:fillStyleLst><a:lnStyleLst>$ln$ln$ln</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst>$fill$fill$fill</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>")
            if (noted.isNotEmpty()) {
                // Notes pages need a notes master (with a theme of its own, as PowerPoint writes it).
                put("ppt/theme/theme2.xml", HDR + "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Voffice\"><a:themeElements><a:clrScheme name=\"Voffice\"><a:dk1><a:srgbClr val=\"181816\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"3A372F\"/></a:dk2><a:lt2><a:srgbClr val=\"FFF3E7\"/></a:lt2><a:accent1><a:srgbClr val=\"FDE99B\"/></a:accent1><a:accent2><a:srgbClr val=\"9BD8A9\"/></a:accent2><a:accent3><a:srgbClr val=\"B8CAF5\"/></a:accent3><a:accent4><a:srgbClr val=\"EDFE5E\"/></a:accent4><a:accent5><a:srgbClr val=\"3D5FA8\"/></a:accent5><a:accent6><a:srgbClr val=\"2F5D3D\"/></a:accent6><a:hlink><a:srgbClr val=\"3D5FA8\"/></a:hlink><a:folHlink><a:srgbClr val=\"666666\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Voffice\"><a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Voffice\"><a:fillStyleLst>$fill$fill$fill</a:fillStyleLst><a:lnStyleLst>$ln$ln$ln</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst>$fill$fill$fill</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>")
                put("ppt/notesMasters/notesMaster1.xml", HDR + "<p:notesMaster $NS>$empty<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>")
                put("ppt/notesMasters/_rels/notesMaster1.xml.rels", rels(Triple("rId1", "theme", "../theme/theme2.xml")))
            }
            deck.slides.forEachIndexed { si, s ->
                val sb = StringBuilder(HDR + "<p:sld $NS${if (s.hidden) " show=\"0\"" else ""}><p:cSld>")
                s.bg?.let { sb.append("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"${hex(it)}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>") }
                sb.append("<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>")
                val pics = ArrayList<Triple<String, String, String>>()   // rel id, relationship type, media path
                val keyToId = HashMap<Int, Int>()
                s.shapes.forEachIndexed { i, sh -> sh.key?.let { keyToId[it] = i + 2 } }
                s.shapes.forEachIndexed { i, sh -> sb.append(shapeXml(sh, i + 2, cx, cy, { key -> key?.let { keyToId[it] } },
                    { pic ->
                        val ext = when (Picture.typeOf(pic.bytes)) { "jpeg" -> "jpeg"; "gif" -> "gif"; "bmp" -> "bmp"; "webp" -> "webp"; else -> "png" }
                        val path = "ppt/media/s${si + 1}i${pics.size + 1}.$ext"
                        z.putNextEntry(ZipEntry(path)); z.write(pic.bytes); z.closeEntry()
                        "rIdP${pics.size + 1}".also { pics += Triple(it, "image", path) }
                    },
                    { m ->
                        val ext = SlideMedia.extOf(m.mime, m.name)
                        val path = "ppt/media/s${si + 1}m${pics.size + 1}.$ext"
                        z.putNextEntry(ZipEntry(path)); z.write(m.bytes); z.closeEntry()
                        "rIdM${pics.size + 1}".also { pics += Triple(it, if (m.kind == MediaKinds.AUDIO) "audio" else "video", path) }
                    })) }
                sb.append("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>")
                // Click-to-play timing for the slide's media shapes.
                val mediaShapes = s.shapes.withIndex().filter { it.value.media != null }
                if (mediaShapes.isNotEmpty()) {
                    var tn = 3
                    sb.append("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>")
                    sb.append("<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>")
                    sb.append("<p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>")
                    sb.append("<p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>")
                    for ((i, sh) in mediaShapes) {
                        val spid = i + 2; val tag = if (sh.media!!.kind == MediaKinds.AUDIO) "p:audio" else "p:video"
                        sb.append("<p:par><p:cTn id=\"${tn++}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\"><p:tgtEl><p:spTgt spid=\"$spid\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>")
                        sb.append("<p:par><p:cTn id=\"${tn++}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>")
                        sb.append("<p:par><p:cTn id=\"${tn++}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>")
                        sb.append("<p:cTn id=\"${tn++}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>")
                        sb.append("<$tag><p:cMediaNode vol=\"80000\"><p:cTn id=\"${tn++}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn><p:tgtEl><p:spTgt spid=\"$spid\"/></p:tgtEl></p:cMediaNode></$tag>")
                        sb.append("</p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>")
                    }
                    sb.append("</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>")
                }
                sb.append("</p:sld>")
                put("ppt/slides/slide${si + 1}.xml", sb.toString())
                if (s.notes.isNotBlank()) {
                    val paras = s.notes.lines().joinToString("") { l -> if (l.isEmpty()) "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>" else "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>${esc(l)}</a:t></a:r></a:p>" }
                    put("ppt/notesSlides/notesSlide${si + 1}.xml", HDR + "<p:notes $NS><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>" +
                        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>" +
                        "<p:txBody><a:bodyPr/><a:lstStyle/>$paras</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>")
                    put("ppt/notesSlides/_rels/notesSlide${si + 1}.xml.rels", rels(Triple("rId1", "notesMaster", "../notesMasters/notesMaster1.xml"), Triple("rId2", "slide", "../slides/slide${si + 1}.xml")))
                }
                val picRels = pics.map { Triple(it.first, it.second, "../media/" + it.third.substringAfterLast('/')) }.toTypedArray()
                put("ppt/slides/_rels/slide${si + 1}.xml.rels", rels(Triple("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), *picRels,
                    *(if (s.notes.isNotBlank()) arrayOf(Triple("rId2", "notesSlide", "../notesSlides/notesSlide${si + 1}.xml")) else emptyArray())))
            }
        }
    }
}

/** XML serialiser for the tiny DOM (attributes incl. xmlns are preserved, so round-trips are faithful). */
fun Node.toXml(sb: StringBuilder = StringBuilder()): StringBuilder {
    sb.append('<').append(name)
    for ((k, v) in attrs) sb.append(' ').append(k).append("=\"").append(esc(v)).append('"')
    if (children.isEmpty() && text.isEmpty()) sb.append("/>")
    else {
        sb.append('>')
        if (children.isEmpty() || text.isNotBlank()) sb.append(esc(text).replace("&quot;", "\""))
        for (c in children) c.toXml(sb)
        sb.append("</").append(name).append('>')
    }
    return sb
}

/**
 * An opened .pptx package that is edited **in place**: text, slide order, duplicate and delete are applied to the
 * original XML parts, so images, layouts, masters, notes and themes of the source file are kept untouched.
 */
/** An opened slide package that is edited in place (.pptx or .odp). */
interface DeckDoc {
    val version: Int
    val changed: Boolean
    fun deck(): Deck
    fun setText(line: SLine, text: String)
    fun move(i: Int, to: Int)
    fun delete(i: Int)
    fun duplicate(i: Int)
    fun write(out: OutputStream)

    // Pictures and shapes (only formats that can be edited in place support these)
    val supportsObjects: Boolean get() = false
    fun objects(slide: Int): List<SObject> = emptyList()
    fun addPicture(slide: Int, img: ImageBlock): Boolean = false
    fun addShape(slide: Int, kind: String, color: Int): Boolean = false
    fun updateObject(slide: Int, id: Int, x: Float, y: Float, w: Float, h: Float, color: Int?) {}
    fun removeObject(slide: Int, id: Int) {}

    // Slide editing (formats edited in place)
    /** Adds a slide after [after] with the text boxes of [layout] ([SlideLayouts]) holding [texts] (title, subtitle, body). */
    fun addSlide(after: Int, layout: Int, texts: List<String>): Boolean = false
    /** Adds a text box holding [text] in the middle of the slide. */
    fun addTextBox(slide: Int, text: String): Boolean = false
    /** Formats a whole line (paragraph) of slide text. */
    fun formatLine(line: SLine, f: LineFmt) {}
    /** Sets the slide's own background colour (null: the master's). */
    fun setBackground(slide: Int, color: Int?) {}
    /** Replaces the slide's speaker notes. */
    fun setNotes(slide: Int, text: String) {}
    /** Moves an added object one step up (in front) or down (behind) in the drawing order. */
    fun reorderObject(slide: Int, id: Int, forward: Boolean) {}
    /** Every shape of the slide can be selected and changed, not only those added here. */
    val editsAllObjects: Boolean get() = false
    /** A copy of the object, a little lower and to the right; returns its id. */
    fun duplicateObject(slide: Int, id: Int): Int? = null
    /** Fill of a shape: a colour, or none (null). */
    fun setFill(slide: Int, id: Int, color: Int?) {}
    /** Outline of a shape: a colour and width in points, or none (null). */
    fun setOutline(slide: Int, id: Int, color: Int?, widthPt: Float = 1.5f) {}
    val supportsRotation: Boolean get() = false
    /** Rotation in degrees, clockwise. */
    fun setRotation(slide: Int, id: Int, degrees: Float) {}
    /** Sets the transition into the slide ([Transitions]). */
    fun setTransition(slide: Int, kind: Int) {}
    /** Formats whose shapes can be set to appear on click. */
    val supportsBuilds: Boolean get() = false
    /** Makes the shapes with these [SShape.key]s appear one per click, in this order, each with its entry of [effects] ([Effects];
     *  fade when missing); every other shape is shown from the start. An empty list removes the slide's animations. */
    fun setBuilds(slide: Int, keys: List<Int>, effects: List<Int> = emptyList()) {}
    /** Sets the whole transition into the slide (kind, duration, direction, auto advance); formats without it keep the kind only. */
    fun setTransitionFx(slide: Int, t: documents.core.SlideTransition) = setTransition(slide, t.kind.toInt().takeIf { it in Transitions.ALL } ?: Transitions.FADE)
    /** Replaces the slide's animations ([SlideM.anims]: entrance, emphasis and exit effects in order); formats without them keep the
     *  on-click entrances only. An empty list removes them. */
    fun setAnims(slide: Int, anims: List<documents.core.SlideAnim>) = anims.filter { it.`class`.toInt() == SlideFx.ENTRANCE }.let { e -> setBuilds(slide, e.map { it.key.toInt() }, e.map { it.effect.toInt() }) }
    /** Hides the slide from the slide show, or shows it again. */
    fun setHidden(slide: Int, hidden: Boolean) {}
    /** Whether the slides carry the number boxes [setSlideNumbers] adds. */
    val hasSlideNumbers: Boolean get() = false
    /** Puts a slide number in the bottom right corner of every slide (a field, so office suites keep it right), or takes them off. */
    fun setSlideNumbers(on: Boolean) {}
    /** Formats where tables can be added and their cells edited. */
    val supportsTables: Boolean get() = false
    /** A new [rows] x [cols] table with a header row; returns its object id. */
    fun addTable(slide: Int, rows: Int, cols: Int): Int? = null
    /** The cell texts of table [id] (lines inside a cell joined by "\n"), or null when it is no table. */
    fun tableCells(slide: Int, id: Int): List<List<String>>? = null
    /** Makes table [id] exactly [cells]: texts change in place, keeping each cell's look; added rows and columns copy the last
     *  ones. Tables with merged cells keep their size (only texts change). Returns false when nothing could be done. */
    fun setTable(slide: Int, id: Int, cells: List<List<String>>): Boolean = false
    /** True when table [id] has merged cells: [setTable] then changes only texts, so the editor offers no size buttons. */
    fun tableHasMergedCells(slide: Int, id: Int): Boolean = false

    // Hyperlinks and charts
    /** Formats where a click on an object can open a hyperlink ([setLink]). */
    val supportsLinks: Boolean get() = false
    /** The hyperlink a click on object [id] opens, or null when it has none (internal slide jumps are not reported). */
    fun linkOf(slide: Int, id: Int): String? = null
    /** Makes a click on object [id] open [url] (a web address, mailto:, ...); null or blank removes the link. */
    fun setLink(slide: Int, id: Int, url: String?) {}
    /** Formats where charts can be inserted ([addChart]); charts already in a file are drawn either way. */
    val supportsCharts: Boolean get() = false
    /**
     * Inserts a chart of [kind] ([SChart.kind]: 0 column, 1 bar, 2 line, 3 pie) over [categories], one entry of [series]
     * (name to values, one value per category; short series are padded with 0) per data series, titled [title] when given.
     * Returns its object id, or null when the format cannot take charts or there is nothing to plot.
     */
    fun addChart(slide: Int, kind: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String = ""): Int? = null

    // Lines, flips, drawing order and groups
    /** Adds a line or connector (a preset of the "lines" menu group, for example "straightConnector1") in [color], with line
     *  ends [head] / [tail] ([SShape.head]); returns its object id. */
    fun addLine(slide: Int, kind: String, color: Int, head: Int = 0, tail: Int = 0): Int? = null
    /** The line ends of a line or connector ([SShape.head]). */
    fun setLineEnds(slide: Int, id: Int, head: Int, tail: Int) {}
    /** Formats whose shapes can be mirrored with [flipObject]. */
    val supportsFlip: Boolean get() = false
    /** Mirrors a shape left to right ([horizontal]) or top to bottom. */
    fun flipObject(slide: Int, id: Int, horizontal: Boolean) {}
    /** Moves objects in the drawing order: [how] 0 one step forward, 1 one step backward, 2 to the front, 3 to the back. */
    fun orderObjects(slide: Int, ids: List<Int>, how: Int) {}
    /** Formats where objects can be grouped. */
    val supportsGroups: Boolean get() = false
    /** Puts the objects [ids] in one group; returns the group's id (null: they cannot be grouped). */
    fun groupObjects(slide: Int, ids: List<Int>): Int? = null
    /** Takes group [id] apart; returns the ids of its objects. */
    fun ungroupObject(slide: Int, id: Int): List<Int> = emptyList()
    // Shape look, backgrounds, themes and slide size (the XML is built and read in Rust: see [SlideLook])
    /** Formats whose shapes take a full look ([setShapeStyle]), gradient and picture backgrounds, themes and other slide sizes. */
    val supportsStyles: Boolean get() = false
    /** The look of shape [id] as the file gives it (null fields: not set on the shape itself). */
    fun shapeStyle(slide: Int, id: Int): documents.core.SlideShapeStyle? = null
    /** Sets the look of shape [id]: fill and outline when not null, the shadow (null removes it) and the flips. */
    fun setShapeStyle(slide: Int, id: Int, style: documents.core.SlideShapeStyle) {}
    /** The slide's own background: a colour or a gradient (null: the master's). */
    fun setBackgroundFill(slide: Int, fill: documents.core.SlideFill?) { setBackground(slide, SlideLook.colorOf(fill)) }
    /** A picture as the slide's own background, stretched over the slide. */
    fun setBackgroundPicture(slide: Int, img: ImageBlock): Boolean = false
    /** Gives every slide the background of slide [from] (colour, gradient or picture). */
    fun applyBackgroundToAll(from: Int) { val bg = deck().slides.getOrNull(from)?.bg; deck().slides.indices.forEach { setBackground(it, bg) } }
    /** The deck's theme (colours and fonts); null when the file names none. */
    fun theme(): documents.core.SlideTheme? = null
    /** Applies a theme: its colours and fonts change everywhere the slides use theme colours and fonts. */
    fun applyTheme(theme: documents.core.SlideTheme) {}
    /** Changes the slide size (points); every object moves and scales by [fit] (0 stretch, 1 ensure fit, 2 maximize). */
    fun setSlideSize(wPt: Float, hPt: Float, fit: Int) {}

    // Embedded media, connectors, picture details, chart data, layout changes and table merges/styles
    /** Formats where audio/video can be embedded ([addMedia]); media already in a file is reported either way. */
    val supportsMedia: Boolean get() = false
    /**
     * Embeds audio/video ([kind] is [MediaKinds.AUDIO] or [MediaKinds.VIDEO]; [mime] like "video/mp4" or "audio/mpeg")
     * in the middle of the slide, drawn with [poster] as its still picture (a plain placeholder when null). Returns its
     * object id, or null when the format cannot take media or [bytes] is empty.
     */
    fun addMedia(slide: Int, bytes: ByteArray, mime: String, kind: Int, poster: ImageBlock? = null, name: String = ""): Int? = null
    /** The embedded audio/video of object [id] (bytes, mime type, poster), or null when it is not a media object. */
    fun mediaOf(slide: Int, id: Int): SMedia? = null
    /** Formats where a connector can be attached between two shapes ([connectShapes]). */
    val supportsConnectors: Boolean get() = false
    /**
     * Adds an elbow connector (preset [kind], for example "bentConnector3" or "straightConnector1") in [color] from the
     * [startSide] side ([Sides]) of object [startId] to the [endSide] side of object [endId]. The ends stay attached:
     * moving either shape re-routes the connector. Returns the connector's object id, or null when it cannot be made.
     */
    fun connectShapes(slide: Int, startId: Int, endId: Int, startSide: Int = Sides.RIGHT, endSide: Int = Sides.LEFT,
                      color: Int = 0xFF404040.toInt(), kind: String = "bentConnector3"): Int? = null
    /** What connector [id] is attached to, or null when it is not a connector. */
    fun connectorOf(slide: Int, id: Int): SConnector? = null
    /** Re-attaches connector [id]'s ends (a null id frees that end) and re-routes it. */
    fun setConnectorEnds(slide: Int, id: Int, startId: Int?, startSide: Int, endId: Int?, endSide: Int): Boolean = false
    /** The alternative text of object [id] (for screen readers), or null when it has none. */
    fun altTextOf(slide: Int, id: Int): String? = null
    /** Sets the alternative text of object [id]; null or blank removes it. */
    fun setAltText(slide: Int, id: Int, text: String?) {}
    /** How picture [id] is cropped, or null when it is shown whole (or is no picture). */
    fun cropOf(slide: Int, id: Int): SCrop? = null
    /** Crops picture [id] by the fractions in [crop] (null or empty shows it whole); false when it is no picture. */
    fun setCrop(slide: Int, id: Int, crop: SCrop?): Boolean = false
    /** Replaces the picture of object [id] with [img], keeping its place, size, crop and alternative text. */
    fun replacePicture(slide: Int, id: Int, img: ImageBlock): Boolean = false
    /** The chart data of object [id], or null when it is no chart. */
    fun chartOf(slide: Int, id: Int): SChart? = null
    /** Formats where a chart's data can be edited ([updateChart]). */
    val supportsChartEdit: Boolean get() = false
    /**
     * Replaces the data of chart [id]: [categories], one entry of [series] (name to values, padded with 0) per data
     * series and the [title] (blank removes it). The chart keeps its kind and look; its embedded data sheet, when the
     * format has one, is rewritten with the same table.
     */
    fun updateChart(slide: Int, id: Int, categories: List<String>, series: List<Pair<String, List<Double>>>, title: String = ""): Boolean = false
    /** Formats where a slide's layout can be changed after it was made ([changeLayout]). */
    val supportsLayoutChange: Boolean get() = false
    /**
     * Moves the slide's title, subtitle and body text boxes into the boxes of [layout] ([SlideLayouts]), keeping every
     * word; boxes the layout needs and the slide lacks are added empty, and other objects stay where they are.
     */
    fun changeLayout(slide: Int, layout: Int): Boolean = false
    /** Merges the table cells in rows [r1]..[r2] and columns [c1]..[c2] of table [id] into one cell. */
    fun mergeTableCells(slide: Int, id: Int, r1: Int, c1: Int, r2: Int, c2: Int): Boolean = false
    /** Splits the merged cell covering row [row], column [col] of table [id] back into single cells. */
    fun splitTableCell(slide: Int, id: Int, row: Int, col: Int): Boolean = false
    /** The style of table [id] ([SlideTableStyles], or the file's own style id), or null when it has none. */
    fun tableStyleOf(slide: Int, id: Int): String? = null
    /** Gives table [id] a style ([SlideTableStyles]; "none" removes it): header row and banded rows in that colour. */
    fun setTableStyle(slide: Int, id: Int, style: String): Boolean = false

    /** How often [find] appears in the slides' editable text (case ignored). */
    fun countMatches(find: String): Int = if (find.isEmpty()) 0 else Regex(Regex.escape(find), RegexOption.IGNORE_CASE).let { r ->
        deck().slides.sumOf { s -> s.shapes.sumOf { sh -> sh.lines.filter { it.ref != null }.sumOf { r.findAll(it.words).count() } } } }
    /** Replaces every [find] (case ignored) in the slides' editable text; returns how many were replaced. */
    fun replaceAll(find: String, replacement: String): Int {
        if (find.isEmpty()) return 0
        val r = Regex(Regex.escape(find), RegexOption.IGNORE_CASE); var n = 0
        deck().slides.forEach { s -> s.shapes.forEach { sh -> sh.lines.filter { it.ref != null }.forEach { l ->
            val c = r.findAll(l.words).count()
            if (c > 0) { n += c; setText(l, r.replace(l.words, Regex.escapeReplacement(replacement))) }
        } } }
        return n
    }
}

