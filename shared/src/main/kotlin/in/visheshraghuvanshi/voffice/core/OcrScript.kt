package `in`.visheshraghuvanshi.voffice.core

import documents.core.ocrScriptForLanguage

/**
 * Writing system used for text recognition: one bundled ML Kit model each (Latin, Devanagari, Chinese, Japanese, Korean).
 * Stored by [name] in preferences and shown in Settings in this order, so do not reorder or rename entries.
 */
enum class OcrScript { LATIN, DEVANAGARI, CHINESE, JAPANESE, KOREAN;
    companion object {
        /** The script a device language is written in, used until the user picks one (Hindi, Marathi, Nepali… read Devanagari). */
        fun forLanguage(lang: String): OcrScript = valueOf(ocrScriptForLanguage(lang))
    }
}
