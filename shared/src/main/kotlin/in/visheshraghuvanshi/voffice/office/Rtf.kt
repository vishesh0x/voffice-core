package `in`.visheshraghuvanshi.voffice.office

/**
 * Rich Text Format reader / writer. The codec is in Rust (rust/core/src/doc/rtf.rs); this keeps the string API. An RTF file is
 * ASCII / Latin-1 text: characters beyond that are written as \uN escapes.
 */
object Rtf {
    fun read(src: String): DocModel = RustDoc.readRtf(src.toByteArray(Charsets.ISO_8859_1))
    fun write(m: DocModel): String = String(RustDoc.writeRtf(m), Charsets.ISO_8859_1)
}
