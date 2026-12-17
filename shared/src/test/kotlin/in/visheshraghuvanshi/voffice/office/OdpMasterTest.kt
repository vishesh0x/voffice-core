package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** Master-page artwork under the slides, and paragraphs whose line breaks change the style (seen in a Google Slides export). */
class OdpMasterTest {
    private val ns = """xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0""""
    private val styles = """<office:document-styles $ns><office:styles><style:style style:name="band" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#e91e63"/></style:style></office:styles>
        <office:automatic-styles><style:page-layout style:name="PM1"><style:page-layout-properties fo:page-width="25.4cm" fo:page-height="14.29cm" style:print-orientation="landscape"/></style:page-layout></office:automatic-styles>
        <office:master-styles><style:master-page style:name="HEADER" style:page-layout-name="PM1">
          <draw:custom-shape draw:style-name="band" svg:width="25.4cm" svg:height="5cm" svg:x="0cm" svg:y="4cm"><text:p/><draw:enhanced-geometry draw:type="ooxml-rect"/></draw:custom-shape>
          <draw:frame presentation:class="title" presentation:placeholder="true" svg:width="20cm" svg:height="4cm" svg:x="1cm" svg:y="5cm"><draw:text-box><text:p>Click to add title</text:p></draw:text-box></draw:frame>
        </style:master-page></office:master-styles></office:document-styles>"""
    private val content = """<office:document-content $ns><office:automatic-styles>
          <style:style style:name="big" style:family="text"><style:text-properties fo:font-size="40pt" fo:color="#ffffff"/></style:style>
          <style:style style:name="small" style:family="text"><style:text-properties fo:font-size="14pt" fo:font-style="italic"/></style:style>
        </office:automatic-styles><office:body><office:presentation>
          <draw:page draw:name="One" draw:master-page-name="HEADER"><draw:frame presentation:class="title" svg:width="20cm" svg:height="4cm" svg:x="1cm" svg:y="5cm"><draw:text-box>
            <text:p><text:span text:style-name="big">Award recipient</text:span><text:span text:style-name="big"><text:line-break/></text:span><text:span text:style-name="small">Parker campaign</text:span></text:p>
          </draw:text-box></draw:frame></draw:page>
        </office:presentation></office:body></office:document-content>"""

    private fun odp(): Map<String, ByteArray> {
        val bo = ByteArrayOutputStream()
        ZipOutputStream(bo).use { z ->
            for ((n, s) in listOf("mimetype" to "application/vnd.oasis.opendocument.presentation", "styles.xml" to styles, "content.xml" to content)) { z.putNextEntry(ZipEntry(n)); z.write(s.toByteArray()); z.closeEntry() }
        }
        return readZip(bo.toByteArray().inputStream())
    }

    @Test fun masterArtworkIsDrawnButNotItsPlaceholders() {
        val s = OdpDoc(odp()).deck().slides.single()
        val band = s.shapes.first()
        assertEquals(0xFFE91E63.toInt(), band.fill)
        assertTrue("band spans the slide: ${band.w}", band.w > 0.99f)
        assertTrue("master placeholder text is not drawn", s.shapes.none { sh -> sh.lines.any { it.text.contains("Click to add") } })
    }

    @Test fun lineBreaksSplitStylesAndEditKeepsTheOtherLine() {
        val doc = OdpDoc(odp())
        val lines = doc.deck().slides.single().shapes.last().lines
        assertEquals(listOf("Award recipient", "Parker campaign"), lines.map { it.text })
        assertEquals(listOf(40f, 14f), lines.map { it.sizePt })
        assertEquals(listOf(false, true), lines.map { it.italic })
        doc.setText(lines[1], "Acme campaign")
        val bo = ByteArrayOutputStream(); doc.write(bo)
        val again = OdpDoc(readZip(bo.toByteArray().inputStream())).deck().slides.single().shapes.last().lines
        assertEquals(listOf("Award recipient", "Acme campaign"), again.map { it.text })
        assertEquals(14f, again[1].sizePt)
        assertNull("master shapes are not editable", OdpDoc(odp()).deck().slides.single().shapes.first().lines.firstOrNull()?.ref)
    }
}
