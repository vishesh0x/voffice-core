package `in`.visheshraghuvanshi.voffice

import `in`.visheshraghuvanshi.voffice.core.Reflow
import org.junit.Assert.assertEquals
import org.junit.Test

class ReflowTest {
    @Test fun joinsLinesAndHyphenatedWords() {
        val page = "The quick brown fox jumps over the lazy dog and runs\naway into the forest where an exam-\nple of reflow is found.\nSecond paragraph starts here and goes on for a while\nuntil it ends.\n\nThird after a blank line."
        assertEquals(listOf(
            "The quick brown fox jumps over the lazy dog and runs away into the forest where an example of reflow is found.",
            "Second paragraph starts here and goes on for a while until it ends.",
            "Third after a blank line."), Reflow.paragraphs(page))
    }

    @Test fun keepsListItemsApart() {
        val page = "Bring these items to the office on the first day:\n• Photo ID\n• Bank details\n1. Sign the form\n2. Return it"
        assertEquals(listOf("Bring these items to the office on the first day:", "• Photo ID", "• Bank details", "1. Sign the form", "2. Return it"), Reflow.paragraphs(page))
    }

    @Test fun emptyPage() { assertEquals(emptyList<String>(), Reflow.paragraphs("  \n ")) }
}
