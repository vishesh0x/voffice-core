package `in`.visheshraghuvanshi.voffice.core

// Plain data passed between the PDF screens and the Rust core.

/** One page of an edited document: source page index (-1 = blank) + extra rotation. */
data class PageEdit(val src: Int, val rotation: Int = 0)

enum class FType { TEXT, CHECK, CHOICE, RADIO }

/** One fillable AcroForm field. [value] is the text, "true"/"false" for check boxes, or the selected option. */
data class FormField(val name: String, val type: FType, val value: String, val options: List<String> = emptyList(),
                     val multiline: Boolean = false, val readOnly: Boolean = false, val page: Int = -1,
                     /** Size of the field on the page, in points (0 when unknown). */
                     val width: Float = 0f, val height: Float = 0f,
                     /** Acrobat date/time format (e.g. "dd/mm/yyyy") when this is a date field; empty otherwise. */
                     val dateFormat: String = "") {
    val isDate: Boolean get() = dateFormat.isNotEmpty()
}

/** A picture of a field's value (straight RGBA, `width * height * 4` bytes), for text the standard PDF font cannot draw. */
class FieldPicture(val rgba: ByteArray, val width: Int, val height: Int)

/** A recognised line of text with its box in bitmap pixels. */
data class OcrLine(val text: String, val l: Int, val t: Int, val r: Int, val b: Int)

/** A freehand stroke in page space (0..1, origin top-left). */
data class Stroke(val pts: List<Pt>, val argb: Int, val widthPt: Float, val alpha: Float = 1f)

data class OutlineItem(val title: String, val page: Int, val level: Int)

/** A match rectangle in page space, 0..1, origin top-left. */
data class NRect(val l: Float, val t: Float, val r: Float, val b: Float)


/** Normalised corner points (0..1) in TL, TR, BR, BL order. */
data class Pt(val x: Float, val y: Float)

/** What a reader may do with a protected PDF when it opens with the open password (the owner password allows everything). */
data class PdfPermissions(val print: Boolean = true, val printHigh: Boolean = true, val copy: Boolean = true,
                          val edit: Boolean = true, val annotate: Boolean = true, val fillForms: Boolean = true,
                          val assemble: Boolean = true) {
    companion object { val ALL = PdfPermissions() }
}

/** How a PDF is protected: [method] is "AES-256", "AES-128", "RC4" or empty when not encrypted. */
data class PdfSecurityInfo(val encrypted: Boolean, val method: String, val allowed: PdfPermissions)

/**
 * Headers and footers: [places] are top left, top centre, top right, bottom left, bottom centre, bottom right.
 * Templates may use {page}, {pages}, {date} and {bates}; [pages] empty = every page.
 */
data class HeaderFooterSpec(val places: List<String> = List(6) { "" }, val size: Float = 0f, val margin: Float = 0f,
                            val rgb: Int = 0x333333, val pages: List<Int> = emptyList(), val firstNumber: Long = 1,
                            val batesPrefix: String = "", val batesSuffix: String = "", val batesStart: Long = 1,
                            val batesDigits: Int = 6, val date: String = "")

/** What a signing certificate says about its holder. Times are "YYYY-MM-DD HH:MM:SS UTC". */
data class CertInfo(val subjectCn: String, val email: String, val org: String, val issuerCn: String,
                    val notBefore: String, val notAfter: String, val serialHex: String, val fingerprintHex: String)

/**
 * A signing identity: RSA private key (PKCS#8 DER) + self-signed certificate (DER). The key is secret: the app keeps it
 * encrypted in its private storage (see SignIdentityStore) and only decrypts it in memory to sign.
 */
class SignIdentity(val keyDer: ByteArray, val certDer: ByteArray)

/** Where and how to sign. [rect] is the visible box on [page] as shown (0..1, top-left origin); null = invisible. */
data class SignOptions(val page: Int = 0, val rect: NRect? = null, val reason: String = "", val location: String = "",
                       val contact: String = "", val picture: FieldPicture? = null, val fieldName: String = "")

/** The check of one digital signature. No trust chain is verified: [selfSigned] and the certificate show who signed. */
data class SignatureReport(val fieldName: String, val signer: String, val email: String, val signingTime: String,
                           val reason: String, val location: String, val coversWholeFile: Boolean,
                           val laterChanges: Boolean, val digestOk: Boolean, val signatureOk: Boolean,
                           val selfSigned: Boolean, val page: Int, val problem: String,
                           val subFilter: String = "", val digestAlgorithm: String = "",
                           val signatureAlgorithm: String = "", val cert: CertInfo? = null) {
    /** True when the signature is intact and covers the whole file with no later changes. */
    val valid: Boolean get() = digestOk && signatureOk && coversWholeFile && !laterChanges && problem.isEmpty()
}

/** PDF/A check of a file: [compliant] only when a pdfaid claim is present and nothing blocks it. */
data class PdfAReport(val compliant: Boolean, val part: String, val issues: List<String>,
                      val fontsTotal: Int, val fontsEmbedded: Int, val unembeddedFonts: List<String>,
                      val encrypted: Boolean, val hasXmp: Boolean, val hasOutputIntent: Boolean)
