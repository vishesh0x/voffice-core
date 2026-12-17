package `in`.visheshraghuvanshi.voffice.core

import documents.core.OcrLineRec
import documents.core.PageEditRec
import documents.core.PdfImageEditor
import documents.core.PageMarksRec
import documents.core.RedactPageRec
import documents.core.ScanPdfBuilder
import documents.core.StampRec
import documents.core.StrokeRec
import documents.core.pdfAnnotate
import documents.core.pdfPageTexts
import documents.core.FieldPictureRec
import documents.core.pdfFillForm
import documents.core.pdfFormFields
import documents.core.pdfMerge
import documents.core.pdfOutline
import documents.core.pdfOrganize
import documents.core.pdfPageNumbers
import documents.core.pdfProtect
import documents.core.pdfRedact
import documents.core.pdfRotateAll
import documents.core.pdfSearch
import documents.core.pdfText
import documents.core.pdfUnlock
import documents.core.pdfWatermark
import documents.core.OutlineRec
import documents.core.pdfAddNote
import documents.core.pdfComments
import documents.core.pdfCrop
import documents.core.pdfEditComment
import documents.core.pdfMetadata
import documents.core.pdfSetMetadata
import documents.core.pdfSetOutline
import documents.core.pdfPageRows
import documents.core.pdfPageChars
import documents.core.pdfTextMarkup
import documents.core.pdfMarkups
import documents.core.HeaderFooterRec
import documents.core.PdfPermissions as FfiPermissions
import documents.core.pdfBatesNumbering
import documents.core.pdfHeaderFooter
import documents.core.pdfInsertBlankPages
import documents.core.pdfInsertPages
import documents.core.pdfOptimize
import documents.core.pdfProtectWith
import documents.core.pdfSecurity
import documents.core.pdfSplitEvery
import documents.core.pdfToEpub
import documents.core.pdfVerifySignatures
import documents.core.SignIdentity as FfiIdentity
import documents.core.SignRec
import documents.core.pdfConvertPdfa
import documents.core.pdfExportXfdf
import documents.core.pdfIdentityInfo
import documents.core.pdfImportXfdf
import documents.core.pdfNewIdentity
import documents.core.pdfPdfaReport
import documents.core.pdfSign

/** PDF operations in the Rust core. Found by [PdfOps] through its class name, so keep the name and package. */
object RustPdf : PdfBackend {
    override fun merge(inputs: List<String>, output: String) = pdfMerge(inputs, output)

    override fun organize(input: String, edits: List<PageEdit>, output: String) =
        pdfOrganize(input, edits.map { PageEditRec(it.src, it.rotation) }, output)

    override fun rotateAll(input: String, degrees: Int, output: String) = pdfRotateAll(input, degrees, output)

    override fun watermark(input: String, text: String, output: String) = pdfWatermark(input, text, output)

    override fun crop(input: String, pages: List<Int>, l: Float, t: Float, r: Float, b: Float, output: String) =
        pdfCrop(input, pages.map { it.toUInt() }, l, t, r, b, output)
    override fun metadata(input: String) = pdfMetadata(input).map { it.key to it.value }
    override fun setMetadata(input: String, title: String, author: String, subject: String, keywords: String, output: String) =
        pdfSetMetadata(input, title, author, subject, keywords, output)
    override fun setOutline(input: String, marks: List<OutlineItem>, output: String) =
        pdfSetOutline(input, marks.map { OutlineRec(it.title, it.page, it.level.toUInt()) }, output)
    override fun comments(input: String) = pdfComments(input).map { PdfComment(it.page.toInt(), it.index.toInt(), it.kind, it.author, it.text, it.x, it.y) }
    override fun addNote(input: String, page: Int, x: Float, y: Float, text: String, author: String, output: String) =
        pdfAddNote(input, page.toUInt(), x, y, text, author, output)
    override fun editComment(input: String, page: Int, index: Int, text: String?, output: String) =
        pdfEditComment(input, page.toUInt(), index.toUInt(), text, output)
    override fun pageChars(input: String, page: Int): PageChars = pdfPageChars(input, page.toUInt()).let { PageChars.of(it.text, it.boxes) }
    override fun textMarkup(input: String, page: Int, kind: String, boxes: List<NRect>, rgb: Int, text: String, author: String, output: String) =
        pdfTextMarkup(input, page.toUInt(), kind, boxes.flatMap { listOf(it.l, it.t, it.r, it.b) }, (rgb and 0xFFFFFF).toUInt(), text, author, output)
    override fun markups(input: String): List<PdfMarkup> = pdfMarkups(input).map { m ->
        PdfMarkup(m.page.toInt(), m.index.toInt(), m.kind, m.rgb.toInt(), m.boxes.chunked(4).filter { it.size == 4 }.map { NRect(it[0], it[1], it[2], it[3]) })
    }

    override fun pageNumbers(input: String, output: String) = pdfPageNumbers(input, output)

    override fun annotate(input: String, strokes: Map<Int, List<Stroke>>, stamps: Map<Int, List<RawStamp>>, output: String) {
        val marks = (strokes.keys + stamps.keys).sorted().map { page ->
            PageMarksRec(
                page.toUInt(),
                strokes[page].orEmpty().map { s -> StrokeRec(s.pts.flatMap { listOf(it.x, it.y) }, s.argb.toUInt(), s.widthPt, s.alpha) },
                stamps[page].orEmpty().map { s -> StampRec(s.rgba, s.width.toUInt(), s.height.toUInt(), s.cx, s.cy, s.w) },
            )
        }
        pdfAnnotate(input, marks, output)
    }

    override fun redact(input: String, pages: Map<Int, ByteArray>, output: String) =
        pdfRedact(input, pages.toSortedMap().map { (page, jpeg) -> RedactPageRec(page.toUInt(), jpeg) }, output)

    override fun protect(input: String, password: String, output: String) = pdfProtect(input, password, output)

    override fun unlock(input: String, password: String, output: String) = pdfUnlock(input, password, output)

    override fun outline(input: String): List<OutlineItem> = pdfOutline(input).map { OutlineItem(it.title, it.page.coerceAtLeast(0), it.level.toInt()) }

    override fun search(input: String, query: String): Map<Int, List<NRect>> {
        val out = linkedMapOf<Int, List<NRect>>()
        for (hit in pdfSearch(input, query)) out[hit.page.toInt()] = hit.rects.chunked(4).map { NRect(it[0], it[1], it[2], it[3]) }
        return out
    }

    override fun formFields(input: String): List<FormField> = pdfFormFields(input).map {
        val type = when (it.kind) { "check" -> FType.CHECK; "radio" -> FType.RADIO; "choice" -> FType.CHOICE; else -> FType.TEXT }
        FormField(it.name, type, it.value, it.options, it.multiline, it.readOnly, it.page, it.width, it.height, it.dateFormat)
    }

    override fun fillForm(input: String, values: Map<String, String>, flatten: Boolean, output: String, pictures: Map<String, FieldPicture>): List<String> =
        pdfFillForm(input, values.keys.toList(), values.values.toList(), flatten, output,
            pictures.map { (name, p) -> FieldPictureRec(name, p.rgba, p.width.toUInt(), p.height.toUInt()) })

    override fun openImages(input: String): ImageEditor {
        val ed = PdfImageEditor.open(input)
        return object : ImageEditor {
            override fun images() = ed.images().map { PdfImage(it.id.toInt(), it.width.toInt(), it.height.toInt(), it.jpeg, it.comps.toInt(), it.recompressible) }

            override fun pixels(id: Int): PdfImagePixels = ed.pixels(id.toUInt()).let { PdfImagePixels(it.width.toInt(), it.height.toInt(), it.comps.toInt(), it.jpeg, it.data) }

            override fun replace(id: Int, jpeg: ByteArray) = ed.replace(id.toUInt(), jpeg)

            override fun save(output: String) = ed.save(output)
        }
    }

    override fun text(input: String, password: String): String = pdfText(input, password)
    override fun pageTexts(input: String, password: String): List<String> = pdfPageTexts(input, password)
    override fun pageRows(input: String, password: String) = pdfPageRows(input, password)

    override fun scanSink(): ScanSink {
        val builder = ScanPdfBuilder()
        return object : ScanSink {
            override fun addJpegPage(jpeg: ByteArray, a4: Boolean, lines: List<OcrLine>) =
                builder.addJpegPage(jpeg, a4, lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) })

            override fun addJpegPage(jpeg: ByteArray, sheet: ScanSheet, dpi: Int, lines: List<OcrLine>) =
                builder.addJpegPageSized(jpeg, sheet.native, dpi.coerceAtLeast(0).toUInt(), lines.map { OcrLineRec(it.text, it.l, it.t, it.r, it.b) })

            override fun finish(output: String) = builder.finish(output)
        }
    }

    override fun protectWith(input: String, openPassword: String, ownerPassword: String, allowed: PdfPermissions, aes256: Boolean, output: String) =
        pdfProtectWith(input, openPassword, ownerPassword,
            FfiPermissions(allowed.print, allowed.printHigh, allowed.copy, allowed.edit, allowed.annotate, allowed.fillForms, allowed.assemble),
            aes256, output)

    override fun security(input: String): PdfSecurityInfo = pdfSecurity(input).let { s ->
        PdfSecurityInfo(s.encrypted, s.method,
            PdfPermissions(s.allowed.print, s.allowed.printHigh, s.allowed.copy, s.allowed.edit, s.allowed.annotate, s.allowed.fillForms, s.allowed.assemble))
    }

    override fun headerFooter(input: String, spec: HeaderFooterSpec, output: String) =
        pdfHeaderFooter(input, HeaderFooterRec(
            places = (spec.places + List(6) { "" }).take(6), size = spec.size, margin = spec.margin,
            rgb = (spec.rgb and 0xFFFFFF).toUInt(), pages = spec.pages.map { it.toUInt() },
            firstNumber = spec.firstNumber, batesPrefix = spec.batesPrefix, batesSuffix = spec.batesSuffix,
            batesStart = spec.batesStart, batesDigits = spec.batesDigits.toUInt(), date = spec.date), output)

    override fun batesNumbering(input: String, prefix: String, start: Long, digits: Int, suffix: String, output: String) =
        pdfBatesNumbering(input, prefix, start, digits.toUInt(), suffix, output)

    override fun insertPages(input: String, other: String, at: Int, pages: List<Int>, output: String) =
        pdfInsertPages(input, other, at.toUInt(), pages.map { it.toUInt() }, output)

    override fun insertBlankPages(input: String, at: Int, count: Int, output: String) =
        pdfInsertBlankPages(input, at.toUInt(), count.toUInt(), output)

    override fun splitEvery(input: String, every: Int, outDir: String, base: String): List<String> =
        pdfSplitEvery(input, every.toUInt(), outDir, base)

    override fun optimize(input: String, output: String) = pdfOptimize(input, output)

    override fun toEpub(input: String, title: String, author: String, lang: String, output: String) =
        pdfToEpub(input, title, author, lang, output)

    override fun verifySignatures(input: String): List<SignatureReport> = pdfVerifySignatures(input).map { r ->
        SignatureReport(r.fieldName, r.signerCn, r.signerEmail, r.signingTime, r.reason, r.location,
            r.coversWholeFile, r.laterChanges, r.digestOk, r.signatureOk, r.selfSigned, r.page, r.problem,
            r.subFilter, r.digestAlgorithm, r.signatureAlgorithm,
            CertInfo(r.cert.subjectCn, r.cert.email, r.cert.org, r.cert.issuerCn, r.cert.notBefore, r.cert.notAfter,
                r.cert.serialHex, r.cert.sha256FingerprintHex))
    }

    override fun newIdentity(name: String, email: String, org: String, years: Int): SignIdentity =
        pdfNewIdentity(name, email, org, years.coerceAtLeast(1).toUInt()).let { SignIdentity(it.keyDer, it.certDer) }

    override fun identityInfo(certDer: ByteArray): CertInfo = pdfIdentityInfo(certDer).let {
        CertInfo(it.subjectCn, it.email, it.org, it.issuerCn, it.notBefore, it.notAfter, it.serialHex, it.sha256FingerprintHex)
    }

    override fun sign(input: String, identity: SignIdentity, options: SignOptions, output: String) =
        pdfSign(input, FfiIdentity(identity.keyDer, identity.certDer), SignRec(
            page = options.page.coerceAtLeast(0).toUInt(),
            rect = options.rect?.let { listOf(it.l, it.t, it.r, it.b) } ?: emptyList(),
            reason = options.reason, location = options.location, contact = options.contact,
            pictureRgba = options.picture?.rgba ?: ByteArray(0),
            pictureWidth = (options.picture?.width ?: 0).toUInt(),
            pictureHeight = (options.picture?.height ?: 0).toUInt(),
            fieldName = options.fieldName), output)

    override fun exportXfdf(input: String): String = pdfExportXfdf(input)

    override fun importXfdf(input: String, xfdf: String, output: String) = pdfImportXfdf(input, xfdf, output)

    override fun pdfaReport(input: String): PdfAReport = pdfPdfaReport(input).let {
        PdfAReport(it.compliant, it.part, it.issues, it.fontsTotal.toInt(), it.fontsEmbedded.toInt(),
            it.unembeddedFonts, it.encrypted, it.hasXmp, it.hasOutputIntent)
    }

    override fun convertPdfa(input: String, title: String, author: String, output: String): PdfAReport =
        pdfConvertPdfa(input, title, author, output).let {
            PdfAReport(it.compliant, it.part, it.issues, it.fontsTotal.toInt(), it.fontsEmbedded.toInt(),
                it.unembeddedFonts, it.encrypted, it.hasXmp, it.hasOutputIntent)
        }
}
