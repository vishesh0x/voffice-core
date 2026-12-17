package `in`.visheshraghuvanshi.voffice.core

import documents.core.OcrLineRec
import documents.core.businessCardParse

/** Contact details read from a scanned business card, to fill the system's "new contact" screen (the user checks and saves there). */
data class CardContact(
    val name: String? = null,
    val company: String? = null,
    val title: String? = null,
    val phones: List<String> = emptyList(),
    val emails: List<String> = emptyList(),
    val website: String? = null,
) {
    val isEmpty: Boolean get() = name == null && company == null && phones.isEmpty() && emails.isEmpty() && website == null
}

/** Implemented in the Rust core (`rust/core/src/logic.rs`). */
object BusinessCard {
    /** Reads the lines of a card; the name is the line in the largest type that looks like a person's name (2 to 4 words, letters only). */
    fun parse(lines: List<OcrLine>): CardContact {
        val c = businessCardParse(lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) })
        return CardContact(c.name, c.company, c.title, c.phones, c.emails, c.website)
    }
}
