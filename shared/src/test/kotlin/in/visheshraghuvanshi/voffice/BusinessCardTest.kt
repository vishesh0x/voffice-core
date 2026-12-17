package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.BusinessCard
import `in`.visheshraghuvanshi.voffice.core.OcrLine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BusinessCardTest {
    private var y = 0
    private fun l(text: String, h: Int = 20) = OcrLine(text, 0, y, 300, y + h).also { y += h + 10 }

    @Test fun readsATypicalCard() {
        val c = BusinessCard.parse(listOf(l("Northwind Technologies Pvt Ltd", 24), l("Asha Verma", 40), l("Senior Product Manager"),
            l("Mob: +91 98765 43210"), l("Fax: +91 11 2345 6789"), l("asha.verma@northwind.example"), l("www.northwind.example")))
        assertEquals("Asha Verma", c.name)
        assertEquals("Northwind Technologies Pvt Ltd", c.company)
        assertEquals("Senior Product Manager", c.title)
        assertEquals(listOf("+91 98765 43210"), c.phones)
        assertEquals(listOf("asha.verma@northwind.example"), c.emails)
        assertEquals("www.northwind.example", c.website)
    }

    @Test fun emptyWhenNothingFits() {
        assertTrue(BusinessCard.parse(listOf(l("1234"), l("~~"))).isEmpty)
    }

    @Test fun twoPhonesAndNoCompany() {
        val c = BusinessCard.parse(listOf(l("JOHN O'NEILL", 36), l("(555) 123-4567  |  555.987.6543"), l("john@example.com")))
        assertEquals("JOHN O'NEILL", c.name)
        assertEquals(null, c.company)
        assertEquals(2, c.phones.size)
    }
}
