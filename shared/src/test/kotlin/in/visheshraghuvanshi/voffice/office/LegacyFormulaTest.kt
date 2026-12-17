package `in`.visheshraghuvanshi.voffice.office

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LegacyFormulaTest {
    private fun dec(vararg v: Int): String? { val b = ByteArray(v.size) { v[it].toByte() }; return Legacy.decodeXlsFormula(b, 0, b.size) }
    private val a1 = intArrayOf(0x24, 0, 0, 0x00, 0xC0)

    @Test fun referenceAndNumber() = assertEquals("A1+2", dec(*a1, 0x1E, 2, 0, 0x03))
    @Test fun absoluteReference() = assertEquals("\$A\$1", dec(0x24, 0, 0, 0, 0))
    @Test fun rangeInSum() = assertEquals("SUM(A1:B2)", dec(0x25, 0, 0, 1, 0, 0x00, 0xC0, 0x01, 0xC0, 0x22, 1, 4, 0))
    @Test fun attrSum() = assertEquals("SUM(A1)", dec(*a1, 0x19, 0x10, 0, 0))
    @Test fun parenthesesFromParenToken() = assertEquals("(A1+2)*3", dec(*a1, 0x1E, 2, 0, 0x03, 0x15, 0x1E, 3, 0, 0x05))
    @Test fun precedenceWithoutParens() = assertEquals("2*3+1", dec(0x1E, 2, 0, 0x1E, 3, 0, 0x05, 0x1E, 1, 0, 0x03))
    @Test fun rightOperandKeepsGrouping() = assertEquals("1-(2+3)", dec(0x1E, 1, 0, 0x1E, 2, 0, 0x1E, 3, 0, 0x03, 0x04))
    @Test fun comparisonAndString() = assertEquals("A1>=\"hi\"", dec(*a1, 0x17, 2, 0, 'h'.code, 'i'.code, 0x0C))
    @Test fun fixedArgFunction() = assertEquals("ROUND(A1,2)", dec(*a1, 0x1E, 2, 0, 0x21, 27, 0))
    @Test fun unsupportedTokenFallsBackToCachedValue() { assertNull(dec(0x01, 0, 0, 0, 0)); assertNull(dec(0x39, 0, 0, 0, 0)) }
    @Test fun truncatedInputDoesNotThrow() = assertNull(dec(0x24, 0))
}
