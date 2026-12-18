package `in`.visheshraghuvanshi.voffice.office

/**
 * A document as one self-contained web page: styles as h1–h6 / p / blockquote / pre, nested ul / ol lists, tables, pictures
 * embedded as data URIs, character formatting as inline CSS, links, footnotes at the end, and the page's look (fonts, sizes,
 * colours) from the document's styles.
 *
 * Written by the Rust core (`office_more::html_write`, a byte-identical port of the old Kotlin writer, so saved .html
 * files do not change). The richer `docs::html` writer behind [RustDoc.toHtml] is a different page (semantic markup,
 * its own stylesheet, title taken from the document) and is not used for saving.
 */
object Html {
    fun write(m: DocModel, title: String = "Document"): String = documents.core.htmlWrite(RustDoc.data(m), title)
}
