package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.OcrLine
import `in`.visheshraghuvanshi.voffice.core.ScanExport
import `in`.visheshraghuvanshi.voffice.core.ScanSheet
import `in`.visheshraghuvanshi.voffice.core.ScanSpec
import `in`.visheshraghuvanshi.voffice.core.ScanTone
import `in`.visheshraghuvanshi.voffice.core.ScanTools
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.zip.ZipInputStream

class ScanToolsTest {
    private fun page(w: Int, h: Int, px: (Int, Int) -> Int): ByteArray {
        val out = ByteArray(w * h * 4)
        for (y in 0 until h) for (x in 0 until w) {
            val v = px(x, y); val i = (y * w + x) * 4
            out[i] = v.toByte(); out[i + 1] = v.toByte(); out[i + 2] = v.toByte(); out[i + 3] = 255.toByte()
        }
        return out
    }

    @Test fun defaultSpecKeepsThePicture() {
        val src = page(40, 30) { x, y -> (x * 5 + y * 3) % 256 }
        val r = ScanTools.edit(src, 40, 30, ScanSpec())
        assertEquals(40, r.width); assertEquals(30, r.height)
        assertArrayEquals(src, r.rgba)
    }

    @Test fun rotationTurnsThePage() {
        val r = ScanTools.edit(page(40, 30) { _, _ -> 200 }, 40, 30, ScanSpec(rotation = 90))
        assertEquals(30, r.width); assertEquals(40, r.height)
    }

    @Test fun cornersCropAndCapLimitsTheSize() {
        val src = page(200, 100) { _, _ -> 128 }
        val half = ScanTools.edit(src, 200, 100, ScanSpec(corners = floatArrayOf(0f, 0f, 0.5f, 0f, 0.5f, 1f, 0f, 1f)))
        assertTrue("width ${half.width}", half.width in 95..105)
        val capped = ScanTools.edit(src, 200, 100, ScanSpec(maxSide = 50))
        assertEquals(50, maxOf(capped.width, capped.height))
    }

    @Test fun blackWhiteAndBrightnessChangePixels() {
        val src = page(64, 64) { x, _ -> if (x % 8 < 2) 40 else 190 }
        val bw = ScanTools.edit(src, 64, 64, ScanSpec(tone = ScanTone.BLACK_WHITE))
        assertTrue(bw.rgba.indices.step(4).all { val v = bw.rgba[it].toInt() and 255; v == 0 || v == 255 })
        val light = ScanTools.edit(src, 64, 64, ScanSpec(brightness = 0.5f))
        val mean = { a: ByteArray -> a.indices.step(4).sumOf { a[it].toInt() and 255 } }
        assertTrue(mean(light.rgba) > mean(src))
    }

    @Test fun glareShadowsDeskewAndSlidersRunTogether() {
        // A page with a bright glare spot and a shadowed half: the full Rust pipeline must keep the size,
        // keep dark text dark, and not blow the glare spot past white.
        val src = page(120, 90) { x, y -> when {
            x in 50..70 && y in 30..50 -> 255
            x % 10 < 2 -> 30
            x < 60 -> 150
            else -> 210
        } }
        val r = ScanTools.edit(src, 120, 90, ScanSpec(removeGlare = true, removeShadows = true, deskew = true,
            tone = ScanTone.AUTO_ENHANCE, brightness = 0.1f, contrast = 0.2f, sharpness = 0.5f))
        assertEquals(120, r.width); assertEquals(90, r.height)
        val vals = r.rgba.indices.step(4).map { r.rgba[it].toInt() and 255 }
        assertTrue("text stays dark", vals.min() < 80)
        assertTrue("page stays bright", vals.average() > 120.0)
    }

    @Test fun badCornersAreRefused() {
        val err = runCatching { ScanTools.edit(page(10, 10) { _, _ -> 0 }, 10, 10, ScanSpec(corners = floatArrayOf(0f, 0f))) }
        assertTrue(err.isFailure)
    }

    @Test fun targetPixelsFollowSheetAndDpi() {
        val (w, h) = ScanTools.targetPixels(ScanSheet.A4, 300, 0.7f)
        assertTrue("$w x $h", w <= 2481 && h <= 3509 && maxOf(w, h) >= 2400)
        val (w2, _) = ScanTools.targetPixels(ScanSheet.A4, 150, 0.7f)
        assertTrue(w2 < w)
    }

    private val lines = listOf(
        OcrLine("Item", 10, 10, 60, 30), OcrLine("Price", 200, 10, 260, 30),
        OcrLine("Tea", 10, 40, 50, 60), OcrLine("2.50", 200, 40, 250, 60),
        OcrLine("Cake", 10, 70, 60, 90), OcrLine("4.00", 200, 70, 250, 90),
    )

    @Test fun plainTextKeepsReadingOrder() {
        val t = ScanTools.plainText(listOf(lines))
        assertTrue(t, t.indexOf("Tea") < t.indexOf("Cake"))
        assertEquals(t, String(ScanTools.export(ScanExport.TEXT, listOf(lines))))
    }

    private fun entries(bytes: ByteArray): Set<String> = buildSet {
        ZipInputStream(bytes.inputStream()).use { z -> while (true) add((z.nextEntry ?: break).name) }
    }

    @Test fun officeExportsAreZips() {
        assertTrue(entries(ScanTools.export(ScanExport.WORD, listOf(lines))).contains("word/document.xml"))
        assertTrue(entries(ScanTools.export(ScanExport.TABLE, listOf(lines))).contains("xl/workbook.xml"))
        assertTrue(entries(ScanTools.export(ScanExport.RECEIPT, listOf(lines))).contains("xl/workbook.xml"))
        assertTrue(runCatching { ScanTools.export(ScanExport.PDF, listOf(lines)) }.isFailure)
    }
}
