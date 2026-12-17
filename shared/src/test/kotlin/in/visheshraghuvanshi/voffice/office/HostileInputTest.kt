package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** Corrupt or hostile files must fail quickly with an IOException, never hang or exhaust memory. */
class HostileInputTest {

    private fun zip(vararg entries: Pair<String, ByteArray>): ByteArray {
        val bos = ByteArrayOutputStream()
        ZipOutputStream(bos).use { z -> for ((n, b) in entries) { z.putNextEntry(ZipEntry(n)); z.write(b); z.closeEntry() } }
        return bos.toByteArray()
    }

    @Test fun zipBombEntryIsRefused() {
        // 200 MB of zeros compresses to about 200 KB; the reader must stop at its per-entry limit instead of inflating it all.
        val bos = ByteArrayOutputStream()
        ZipOutputStream(bos).use { z ->
            z.putNextEntry(ZipEntry("word/document.xml"))
            val chunk = ByteArray(1 shl 20)
            repeat(200) { z.write(chunk) }
            z.closeEntry()
        }
        try { readZip(ByteArrayInputStream(bos.toByteArray())); fail("expected IOException") }
        catch (e: IOException) { assertTrue(e.message!!.contains("too large")) }
    }

    @Test fun normalPackageReadsEveryEntry() {
        val m = readZip(ByteArrayInputStream(zip("a.xml" to "<a/>".toByteArray(), "media/x.bin" to ByteArray(10_000) { it.toByte() })))
        assertEquals(setOf("a.xml", "media/x.bin"), m.keys)
        assertEquals(10_000, m["media/x.bin"]!!.size)
    }

    /** A 512-byte-sector compound file whose directory chain points at itself forever. */
    private fun cyclicCfb(sectorShift: Int = 9): ByteArray {
        val ssz = 512
        val b = ByteArray(ssz * 3)
        fun put32(o: Int, v: Int) { b[o] = v.toByte(); b[o + 1] = (v shr 8).toByte(); b[o + 2] = (v shr 16).toByte(); b[o + 3] = (v shr 24).toByte() }
        fun put16(o: Int, v: Int) { b[o] = v.toByte(); b[o + 1] = (v shr 8).toByte() }
        byteArrayOf(0xD0.toByte(), 0xCF.toByte(), 0x11, 0xE0.toByte(), 0xA1.toByte(), 0xB1.toByte(), 0x1A, 0xE1.toByte()).copyInto(b)
        put16(0x1E, sectorShift); put16(0x20, 6)
        put32(0x30, 1)            // directory starts at sector 1
        put32(0x38, 4096)
        put32(0x3C, -2); put32(0x44, -2); put32(0x48, 0)
        for (i in 0 until 109) put32(0x4C + i * 4, -1)
        put32(0x4C, 0)            // FAT lives in sector 0 (file offset 512)
        val fatOff = ssz          // sector 0
        for (i in 0 until ssz / 4) put32(fatOff + i * 4, -1)
        put32(fatOff + 4, 1)      // FAT[1] = 1  -> the directory chain loops on itself
        return b
    }

    @Test(timeout = 5_000) fun cyclicSectorChainTerminates() {
        // Before the fix this looped a million times, writing ~512 MB. Now each sector is read once and the file simply has no stream.
        val cfb = Cfb(cyclicCfb())
        assertEquals(null, cfb.open("WordDocument"))
    }

    @Test fun invalidSectorSizeIsRefused() {
        try { Cfb(cyclicCfb(sectorShift = 31)); fail("expected IOException") } catch (_: IOException) {}
    }

    @Test(timeout = 5_000) fun truncatedLegacyDocGivesIOException() {
        try { Legacy.readDoc(cyclicCfb()); fail("expected IOException") } catch (_: IOException) {}
    }
}
