package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.OcrScript
import org.junit.Assert.assertEquals
import org.junit.Test

class OcrScriptTest {
    @Test fun deviceLanguagePicksTheScript() {
        assertEquals(OcrScript.DEVANAGARI, OcrScript.forLanguage("hi"))
        assertEquals(OcrScript.DEVANAGARI, OcrScript.forLanguage("mr-IN"))
        assertEquals(OcrScript.CHINESE, OcrScript.forLanguage("zh_TW"))
        assertEquals(OcrScript.JAPANESE, OcrScript.forLanguage("ja"))
        assertEquals(OcrScript.KOREAN, OcrScript.forLanguage("KO"))
        assertEquals(OcrScript.LATIN, OcrScript.forLanguage("en"))
        assertEquals(OcrScript.LATIN, OcrScript.forLanguage("ta"))   // no Tamil model: Latin covers the English in mixed documents
    }
}
