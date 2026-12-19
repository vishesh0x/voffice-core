//! PDF security, links, headers and footers, annotations, signatures and EPUB: thin wrappers over `documents_core` for Kotlin and Swift.
//! Paths in, paths out, like the other PDF calls; colours are 0xRRGGBB; boxes are on the page as shown (0..1, origin top left).

use crate::{check_rgba, invalid, CoreError};
use documents_core as core;
use core::pdf_annot::{AnnotKind, NewAnnot};

fn io(e: std::io::Error) -> CoreError {
    CoreError::Invalid { message: e.to_string() }
}

fn read(path: &str) -> Result<Vec<u8>, CoreError> {
    std::fs::read(path).map_err(io)
}

fn rect(v: &[f32]) -> Result<(f32, f32, f32, f32), CoreError> {
    match v {
        [l, t, r, b] => Ok((*l, *t, *r, *b)),
        _ => Err(invalid("a box needs four numbers".into())),
    }
}

fn picture(rgba: Vec<u8>, width: u32, height: u32) -> Result<Option<(Vec<u8>, u32, u32)>, CoreError> {
    if rgba.is_empty() {
        return Ok(None);
    }
    check_rgba(&rgba, width, height)?;
    Ok(Some((rgba, width, height)))
}

/// What a reader may do with a protected file when it opens with the open password.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PdfPermissions {
    pub print: bool,
    pub print_high: bool,
    pub copy: bool,
    pub edit: bool,
    pub annotate: bool,
    pub fill_forms: bool,
    pub assemble: bool,
}

impl From<PdfPermissions> for core::pdf::Allowed {
    fn from(p: PdfPermissions) -> Self {
        Self { print: p.print, print_high: p.print_high, copy: p.copy, edit: p.edit, annotate: p.annotate, fill_forms: p.fill_forms, assemble: p.assemble }
    }
}

/// How a file is protected: `method` is "AES-256", "AES-128", "RC4" or empty.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PdfSecurity {
    pub encrypted: bool,
    pub method: String,
    pub allowed: PdfPermissions,
}

/// Encrypts with an open password (may be empty) and an owner password (empty = random, so the limits can't be lifted).
#[uniffi::export]
pub fn pdf_protect_with(input: String, open_password: String, owner_password: String, allowed: PdfPermissions, aes256: bool, output: String) -> Result<(), CoreError> {
    let out = core::pdf::protect_with(&read(&input)?, &open_password, &owner_password, allowed.into(), aes256).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

#[uniffi::export]
pub fn pdf_security(input: String) -> Result<PdfSecurity, CoreError> {
    let (encrypted, method, a) = core::pdf::security(&read(&input)?).map_err(invalid)?;
    let allowed = PdfPermissions { print: a.print, print_high: a.print_high, copy: a.copy, edit: a.edit, annotate: a.annotate, fill_forms: a.fill_forms, assemble: a.assemble };
    Ok(PdfSecurity { encrypted, method, allowed })
}

/// Writes a clean copy of a damaged file: the page tree made again from the real pages, every page with a usable size.
/// The app shows this copy when Android's renderer refuses the file or its first page.
#[uniffi::export]
pub fn pdf_repair(input: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf_repair::repair(&read(&input)?).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// True when the file is protected in a way that no password can open here (certificate encryption, another program's
/// security handler, an unknown revision): the app then says so instead of asking for a password.
#[uniffi::export]
pub fn pdf_protection_unsupported(input: String) -> Result<bool, CoreError> {
    Ok(core::pdf::unlock(&read(&input)?, "").err().as_deref() == Some(core::pdf::UNSUPPORTED_PROTECTION))
}

/// True when the file's form has an XFA part (Adobe LiveCycle). With no normal fields, the app says that Voffice
/// cannot fill it, instead of "no form fields".
#[uniffi::export]
pub fn pdf_has_xfa(input: String) -> Result<bool, CoreError> {
    core::pdf_forms::has_xfa(&read(&input)?).map_err(invalid)
}

/// A link: `uri` (http, https or mailto only) or `target` page (zero-based, -1 for none).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PdfLinkRec {
    pub page: u32,
    pub rect: Vec<f32>,
    pub uri: String,
    pub target: i32,
}

#[uniffi::export]
pub fn pdf_links(input: String) -> Result<Vec<PdfLinkRec>, CoreError> {
    let links = core::pdf::page_links(&read(&input)?).map_err(invalid)?;
    Ok(links.into_iter().map(|l| PdfLinkRec { page: l.page as u32, rect: vec![l.rect.0, l.rect.1, l.rect.2, l.rect.3], uri: l.uri, target: l.target }).collect())
}

/// Headers and footers: `places` are top left, top centre, top right, bottom left, bottom centre, bottom right, with {page},
/// {pages}, {date} and {bates}; `pages` empty = every page.
#[derive(uniffi::Record, Debug, Clone)]
pub struct HeaderFooterRec {
    pub places: Vec<String>,
    pub size: f32,
    pub margin: f32,
    pub rgb: u32,
    pub pages: Vec<u32>,
    pub first_number: i64,
    pub bates_prefix: String,
    pub bates_suffix: String,
    pub bates_start: i64,
    pub bates_digits: u32,
    pub date: String,
}

#[uniffi::export]
pub fn pdf_header_footer(input: String, spec: HeaderFooterRec, output: String) -> Result<(), CoreError> {
    let mut places: [String; 6] = Default::default();
    for (i, p) in spec.places.into_iter().take(6).enumerate() {
        places[i] = p;
    }
    let hf = core::pdf::HeaderFooter {
        places,
        size: spec.size,
        margin: spec.margin,
        rgb: spec.rgb,
        pages: spec.pages.into_iter().map(|p| p as usize).collect(),
        first_number: spec.first_number,
        bates_prefix: spec.bates_prefix,
        bates_suffix: spec.bates_suffix,
        bates_start: spec.bates_start,
        bates_digits: spec.bates_digits,
        date: spec.date,
    };
    let out = core::pdf::header_footer(&read(&input)?, &hf).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Kinds of annotation that [`pdf_add_annots`] makes.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotType {
    Ink,
    Line,
    Square,
    Circle,
    FreeText,
    Callout,
    Stamp,
}

/// One new annotation. `points` are flat x, y pairs (ink: every stroke one after the other, `stroke_lens` points each; line:
/// from, to; callout: the point the arrow shows); `widths` one per point for pen pressure (empty = `width`); `fill` -1 = none.
#[derive(uniffi::Record, Debug, Clone)]
pub struct AnnotRec {
    pub kind: AnnotType,
    pub points: Vec<f32>,
    pub stroke_lens: Vec<u32>,
    pub widths: Vec<f32>,
    pub rect: Vec<f32>,
    pub width: f32,
    pub rgb: u32,
    pub fill: i64,
    pub opacity: f32,
    pub text: String,
    pub font_size: f32,
    pub align: u8,
    pub arrow_start: bool,
    pub arrow_end: bool,
    pub label: String,
    pub picture_rgba: Vec<u8>,
    pub picture_width: u32,
    pub picture_height: u32,
    pub multiply: bool,
}

#[uniffi::export]
pub fn pdf_add_annots(input: String, page: u32, items: Vec<AnnotRec>, author: String, output: String) -> Result<(), CoreError> {
    let mut list = Vec::with_capacity(items.len());
    for a in items {
        let kind = match a.kind {
            AnnotType::Ink => AnnotKind::Ink,
            AnnotType::Line => AnnotKind::Line,
            AnnotType::Square => AnnotKind::Square,
            AnnotType::Circle => AnnotKind::Circle,
            AnnotType::FreeText => AnnotKind::FreeText,
            AnnotType::Callout => AnnotKind::Callout,
            AnnotType::Stamp => AnnotKind::Stamp,
        };
        list.push(NewAnnot {
            kind,
            points: a.points,
            stroke_lens: a.stroke_lens,
            widths: a.widths,
            rect: if a.rect.is_empty() { (0.0, 0.0, 0.0, 0.0) } else { rect(&a.rect)? },
            width: a.width,
            rgb: a.rgb,
            fill: (a.fill >= 0).then_some(a.fill as u32),
            opacity: a.opacity,
            text: a.text,
            font_size: a.font_size,
            align: a.align,
            arrow_start: a.arrow_start,
            arrow_end: a.arrow_end,
            label: a.label,
            picture: picture(a.picture_rgba, a.picture_width, a.picture_height)?,
            multiply: a.multiply,
        });
    }
    let out = core::pdf_annot::add_annots(&read(&input)?, page as usize, &list, &author).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// An annotation listed in the comments panel; `index` is its place in the page's annotation list.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct AnnotInfoRec {
    pub page: u32,
    pub index: u32,
    pub id: String,
    pub kind: String,
    pub rect: Vec<f32>,
    pub rgb: u32,
    pub opacity: f32,
    pub contents: String,
    pub author: String,
    pub modified: String,
    pub label: String,
}

#[uniffi::export]
pub fn pdf_list_annots(input: String) -> Result<Vec<AnnotInfoRec>, CoreError> {
    let list = core::pdf_annot::list_annots(&read(&input)?).map_err(invalid)?;
    Ok(list
        .into_iter()
        .map(|a| AnnotInfoRec { page: a.page as u32, index: a.index as u32, id: a.id, kind: a.kind, rect: vec![a.rect.0, a.rect.1, a.rect.2, a.rect.3], rgb: a.rgb, opacity: a.opacity, contents: a.contents, author: a.author, modified: a.modified, label: a.label })
        .collect())
}

/// Removes annotations given as flat page, index pairs.
#[uniffi::export]
pub fn pdf_delete_annots(input: String, pairs: Vec<u32>, output: String) -> Result<(), CoreError> {
    let which: Vec<(usize, usize)> = pairs.chunks_exact(2).map(|p| (p[0] as usize, p[1] as usize)).collect();
    let out = core::pdf_annot::delete_annots(&read(&input)?, &which).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

#[uniffi::export]
pub fn pdf_flatten_annots(input: String, pages: Vec<u32>, include_forms: bool, output: String) -> Result<(), CoreError> {
    let pages: Vec<usize> = pages.into_iter().map(|p| p as usize).collect();
    let out = core::pdf_annot::flatten_annots(&read(&input)?, &pages, include_forms).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Removes saved ink and shapes near a point; returns how many went.
#[uniffi::export]
pub fn pdf_erase_at(input: String, page: u32, x: f32, y: f32, radius: f32, output: String) -> Result<u32, CoreError> {
    let (out, n) = core::pdf_annot::erase_at(&read(&input)?, page as usize, x, y, radius).map_err(invalid)?;
    if n > 0 {
        std::fs::write(output, out).map_err(io)?;
    }
    Ok(n as u32)
}

/// What the viewer draws for an annotation (Android's page renderer leaves annotations out). `fill` -1 = none.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct DrawItemRec {
    pub index: u32,
    pub kind: String,
    pub points: Vec<f32>,
    pub stroke_lens: Vec<u32>,
    pub widths: Vec<f32>,
    pub stroke_width: f32,
    pub rgb: u32,
    pub fill: i64,
    pub opacity: f32,
    pub text: String,
    pub font_size: f32,
    pub arrow_start: bool,
    pub arrow_end: bool,
    pub has_picture: bool,
    pub rect: Vec<f32>,
}

#[uniffi::export]
pub fn pdf_page_display(input: String, page: u32) -> Result<Vec<DrawItemRec>, CoreError> {
    let items = core::pdf_annot::page_display(&read(&input)?, page as usize).map_err(invalid)?;
    Ok(items
        .into_iter()
        .map(|d| DrawItemRec {
            index: d.index as u32,
            kind: d.kind,
            points: d.points,
            stroke_lens: d.stroke_lens,
            widths: d.widths,
            stroke_width: d.stroke_width,
            rgb: d.rgb,
            fill: d.fill,
            opacity: d.opacity,
            text: d.text,
            font_size: d.font_size,
            arrow_start: d.arrow_start,
            arrow_end: d.arrow_end,
            has_picture: d.has_picture,
            rect: vec![d.rect.0, d.rect.1, d.rect.2, d.rect.3],
        })
        .collect())
}

/// Pixels of a picture stamp (empty when the picture can't be read here).
#[derive(uniffi::Record, Debug, Clone)]
pub struct AnnotPictureRec {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[uniffi::export]
pub fn pdf_annot_picture(input: String, page: u32, index: u32) -> Result<AnnotPictureRec, CoreError> {
    let p = core::pdf_annot::annot_picture(&read(&input)?, page as usize, index as usize).map_err(invalid)?;
    Ok(p.map_or(AnnotPictureRec { rgba: vec![], width: 0, height: 0 }, |(rgba, width, height)| AnnotPictureRec { rgba, width, height }))
}

/// A signing identity: a PKCS#8 private key and its self-signed certificate (the app keeps both in its private storage).
#[derive(uniffi::Record, Debug, Clone)]
pub struct SignIdentity {
    pub key_der: Vec<u8>,
    pub cert_der: Vec<u8>,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct CertInfoRec {
    pub subject_cn: String,
    pub email: String,
    pub org: String,
    pub issuer_cn: String,
    pub not_before: String,
    pub not_after: String,
    pub serial_hex: String,
    pub sha256_fingerprint_hex: String,
}

impl From<core::pdf_sign::CertInfo> for CertInfoRec {
    fn from(c: core::pdf_sign::CertInfo) -> Self {
        Self { subject_cn: c.subject_cn, email: c.email, org: c.org, issuer_cn: c.issuer_cn, not_before: c.not_before, not_after: c.not_after, serial_hex: c.serial_hex, sha256_fingerprint_hex: c.sha256_fingerprint_hex }
    }
}

#[uniffi::export]
pub fn pdf_new_identity(name: String, email: String, org: String, years: u32) -> Result<SignIdentity, CoreError> {
    let id = core::pdf_sign::new_identity(&name, &email, &org, years).map_err(invalid)?;
    Ok(SignIdentity { key_der: id.key_der, cert_der: id.cert_der })
}

#[uniffi::export]
pub fn pdf_identity_info(cert_der: Vec<u8>) -> Result<CertInfoRec, CoreError> {
    core::pdf_sign::identity_info(&cert_der).map(Into::into).map_err(invalid)
}

/// Signs `input`. `rect` empty = an invisible signature; `picture_rgba` empty = text only.
#[derive(uniffi::Record, Debug, Clone)]
pub struct SignRec {
    pub page: u32,
    pub rect: Vec<f32>,
    pub reason: String,
    pub location: String,
    pub contact: String,
    pub picture_rgba: Vec<u8>,
    pub picture_width: u32,
    pub picture_height: u32,
    pub field_name: String,
}

#[uniffi::export]
pub fn pdf_sign(input: String, identity: SignIdentity, options: SignRec, output: String) -> Result<(), CoreError> {
    let id = core::pdf_sign::Identity { key_der: identity.key_der, cert_der: identity.cert_der };
    let opts = core::pdf_sign::SignOptions {
        page: options.page as usize,
        rect: if options.rect.is_empty() { None } else { Some(rect(&options.rect)?) },
        reason: options.reason,
        location: options.location,
        contact: options.contact,
        picture: picture(options.picture_rgba, options.picture_width, options.picture_height)?,
        field_name: options.field_name,
    };
    let out = core::pdf_sign::sign(&read(&input)?, &id, &opts).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// The check of one signature. No trust chain is checked: `self_signed` and the certificate show who signed.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SigReportRec {
    pub field_name: String,
    pub signer_cn: String,
    pub signer_email: String,
    pub signing_time: String,
    pub reason: String,
    pub location: String,
    pub sub_filter: String,
    pub digest_algorithm: String,
    pub signature_algorithm: String,
    pub covers_whole_file: bool,
    pub later_changes: bool,
    pub digest_ok: bool,
    pub signature_ok: bool,
    pub self_signed: bool,
    pub cert: CertInfoRec,
    pub page: i32,
    pub problem: String,
}

#[uniffi::export]
pub fn pdf_verify_signatures(input: String) -> Result<Vec<SigReportRec>, CoreError> {
    let reports = core::pdf_sign::verify(&read(&input)?).map_err(invalid)?;
    Ok(reports
        .into_iter()
        .map(|r| SigReportRec {
            field_name: r.field_name,
            signer_cn: r.signer_cn,
            signer_email: r.signer_email,
            signing_time: r.signing_time,
            reason: r.reason,
            location: r.location,
            sub_filter: r.sub_filter,
            digest_algorithm: r.digest_algorithm,
            signature_algorithm: r.signature_algorithm,
            covers_whole_file: r.covers_whole_file,
            later_changes: r.later_changes,
            digest_ok: r.digest_ok,
            signature_ok: r.signature_ok,
            self_signed: r.self_signed,
            cert: r.cert.into(),
            page: r.page.map_or(-1, |p| p as i32),
            problem: r.problem,
        })
        .collect())
}

/// The PDF's text as an EPUB book (chapters from the outline, or every 10 pages).
#[uniffi::export]
pub fn pdf_to_epub(input: String, title: String, author: String, lang: String, output: String) -> Result<(), CoreError> {
    let out = core::epub::from_pdf(&read(&input)?, &title, &author, &lang).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Text of a PDF page as reflowing paragraphs (for the reading view).
#[uniffi::export]
pub fn pdf_reflow_paragraphs(page_text: String) -> Vec<String> {
    core::epub::paragraphs(&page_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with a text line and a web link, built by hand with a correct cross-reference table.
    fn sample() -> Vec<u8> {
        let text = b"BT /F1 24 Tf 72 700 Td (Hello words) Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>".to_string(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", text.len(), String::from_utf8_lossy(text)),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            "<< /Type /Annot /Subtype /Link /Rect [72 690 250 730] /A << /S /URI /URI (https://example.com/) >> >>".to_string(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    fn tmp(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("vo-ffi-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn security_links_and_header_footer() {
        let src = tmp("a.pdf");
        std::fs::write(&src, sample()).unwrap();
        let links = pdf_links(src.clone()).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].uri, "https://example.com/");

        let limits = PdfPermissions { print: true, print_high: true, copy: false, edit: false, annotate: true, fill_forms: true, assemble: false };
        let locked = tmp("locked.pdf");
        pdf_protect_with(src.clone(), "open".into(), "owner".into(), limits.clone(), true, locked.clone()).unwrap();
        let s = pdf_security(locked).unwrap();
        assert!(s.encrypted);
        assert_eq!(s.method, "AES-256");
        assert_eq!(s.allowed, limits);

        let hf = tmp("hf.pdf");
        let spec = HeaderFooterRec {
            places: vec!["".into(), "Title".into(), "".into(), "".into(), "Page {page} of {pages}".into(), "{bates}".into()],
            size: 10.0, margin: 24.0, rgb: 0, pages: vec![], first_number: 1,
            bates_prefix: "AB".into(), bates_suffix: "".into(), bates_start: 5, bates_digits: 4, date: "".into(),
        };
        pdf_header_footer(src, spec, hf.clone()).unwrap();
        assert_eq!(crate::pdf_page_count(hf).unwrap(), 1);
    }

    #[test]
    fn repair_and_unsupported_protection() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/pdf/files");
        let out = tmp("repaired.pdf");
        pdf_repair(dir.join("pages_kids_cycle.pdf").to_string_lossy().into(), out.clone()).unwrap();
        assert_eq!(crate::pdf_page_count(out).unwrap(), 1);
        assert!(pdf_repair(dir.join("header_only.pdf").to_string_lossy().into(), tmp("none.pdf")).is_err());
        assert!(pdf_protection_unsupported(dir.join("encrypt_pubsec.pdf").to_string_lossy().into()).unwrap());
        assert!(!pdf_protection_unsupported(dir.join("encrypt_aes_256_userpw.pdf").to_string_lossy().into()).unwrap());
        assert!(!pdf_protection_unsupported(dir.join("good_minimal.pdf").to_string_lossy().into()).unwrap());
        assert!(pdf_has_xfa(dir.join("form_xfa_only.pdf").to_string_lossy().into()).unwrap());
        assert!(!pdf_has_xfa(dir.join("form_mixed.pdf").to_string_lossy().into()).unwrap());
    }

    #[test]
    fn annotations_round_trip() {
        let src = tmp("b.pdf");
        std::fs::write(&src, sample()).unwrap();
        let box_ = AnnotRec {
            kind: AnnotType::Square, points: vec![], stroke_lens: vec![], widths: vec![], rect: vec![0.1, 0.1, 0.4, 0.3],
            width: 2.0, rgb: 0xFF0000, fill: -1, opacity: 1.0, text: String::new(), font_size: 12.0, align: 0,
            arrow_start: false, arrow_end: false, label: String::new(), picture_rgba: vec![], picture_width: 0, picture_height: 0, multiply: false,
        };
        let ink = AnnotRec { kind: AnnotType::Ink, points: vec![0.5, 0.5, 0.6, 0.6, 0.7, 0.5], stroke_lens: vec![3], widths: vec![1.0, 3.0, 2.0], rect: vec![], ..box_.clone() };
        let out = tmp("b2.pdf");
        pdf_add_annots(src, 0, vec![box_, ink], "Me".into(), out.clone()).unwrap();
        let list = pdf_list_annots(out.clone()).unwrap();
        assert_eq!(list.iter().filter(|a| a.kind == "Square" || a.kind == "Ink").count(), 2);
        let shown = pdf_page_display(out.clone(), 0).unwrap();
        assert_eq!(shown.len(), 2);
        let sq = list.iter().find(|a| a.kind == "Square").unwrap();
        let gone = tmp("b3.pdf");
        pdf_delete_annots(out.clone(), vec![sq.page, sq.index], gone.clone()).unwrap();
        assert_eq!(pdf_list_annots(gone).unwrap().iter().filter(|a| a.kind == "Square").count(), 0);
        let flat = tmp("b4.pdf");
        pdf_flatten_annots(out, vec![], false, flat.clone()).unwrap();
        assert!(pdf_list_annots(flat).unwrap().iter().all(|a| a.kind != "Square" && a.kind != "Ink"));
    }

    #[test]
    fn sign_and_verify() {
        let src = tmp("c.pdf");
        std::fs::write(&src, sample()).unwrap();
        let id = pdf_new_identity("Test Signer".into(), "t@example.com".into(), "".into(), 1).unwrap();
        assert_eq!(pdf_identity_info(id.cert_der.clone()).unwrap().subject_cn, "Test Signer");
        let opts = SignRec { page: 0, rect: vec![0.5, 0.8, 0.9, 0.9], reason: "OK".into(), location: String::new(), contact: String::new(), picture_rgba: vec![], picture_width: 0, picture_height: 0, field_name: String::new() };
        let signed = tmp("c2.pdf");
        pdf_sign(src, id, opts, signed.clone()).unwrap();
        let r = pdf_verify_signatures(signed).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].digest_ok && r[0].signature_ok && r[0].covers_whole_file && r[0].self_signed);
    }
}

/// Inserts pages of `other` (zero-based `pages`, empty = all) before page `at` of `input` (page count = append).
#[uniffi::export]
pub fn pdf_insert_pages(input: String, other: String, at: u32, pages: Vec<u32>, output: String) -> Result<(), CoreError> {
    let take: Vec<usize> = pages.into_iter().map(|p| p as usize).collect();
    let out = core::pdf::insert_pages(&read(&input)?, &read(&other)?, at as usize, &take).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Inserts `count` blank pages before page `at` (page count = append).
#[uniffi::export]
pub fn pdf_insert_blank_pages(input: String, at: u32, count: u32, output: String) -> Result<(), CoreError> {
    let out = core::pdf::insert_blank_pages(&read(&input)?, at as usize, count as usize).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Splits into parts of at most `every` pages, written as `<base> (part 1).pdf` … in `out_dir`; returns the file paths.
#[uniffi::export]
pub fn pdf_split_every(input: String, every: u32, out_dir: String, base: String) -> Result<Vec<String>, CoreError> {
    let parts = core::pdf::split_every(&read(&input)?, every as usize).map_err(invalid)?;
    let dir = std::path::Path::new(&out_dir);
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut paths = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let path = dir.join(format!("{base} (part {}).pdf", i + 1));
        std::fs::write(&path, part).map_err(io)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    Ok(paths)
}

/// Bates numbering at the bottom right of every page: prefix + zero-padded number + suffix, counting from `start`.
#[uniffi::export]
pub fn pdf_bates_numbering(input: String, prefix: String, start: i64, digits: u32, suffix: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::bates_numbering(&read(&input)?, &prefix, start, digits, &suffix).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// Structural optimisation: compresses streams, drops unreferenced objects. Content is untouched.
#[uniffi::export]
pub fn pdf_optimize(input: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf::optimize(&read(&input)?).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// The document's annotations as XFDF text.
#[uniffi::export]
pub fn pdf_export_xfdf(input: String) -> Result<String, CoreError> {
    core::pdf_annot::export_xfdf(&read(&input)?).map_err(invalid)
}

/// Merges XFDF annotations into the document (same-name annotations are replaced).
#[uniffi::export]
pub fn pdf_import_xfdf(input: String, xfdf: String, output: String) -> Result<(), CoreError> {
    let out = core::pdf_annot::import_xfdf(&read(&input)?, &xfdf).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)
}

/// PDF/A check of a file.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct PdfAReportRec {
    pub compliant: bool,
    pub part: String,
    pub issues: Vec<String>,
    pub fonts_total: u32,
    pub fonts_embedded: u32,
    pub unembedded_fonts: Vec<String>,
    pub encrypted: bool,
    pub has_xmp: bool,
    pub has_output_intent: bool,
}

impl From<core::pdf_a::PdfAReport> for PdfAReportRec {
    fn from(r: core::pdf_a::PdfAReport) -> Self {
        Self {
            compliant: r.compliant,
            part: r.part,
            issues: r.issues,
            fonts_total: r.fonts_total as u32,
            fonts_embedded: r.fonts_embedded as u32,
            unembedded_fonts: r.unembedded_fonts,
            encrypted: r.encrypted,
            has_xmp: r.has_xmp,
            has_output_intent: r.has_output_intent,
        }
    }
}

#[uniffi::export]
pub fn pdf_pdfa_report(input: String) -> Result<PdfAReportRec, CoreError> {
    core::pdf_a::pdfa_report(&read(&input)?).map(Into::into).map_err(invalid)
}

/// Converts towards PDF/A-2b; the returned report describes the output and what still blocks compliance.
#[uniffi::export]
pub fn pdf_convert_pdfa(input: String, title: String, author: String, output: String) -> Result<PdfAReportRec, CoreError> {
    let (out, report) = core::pdf_a::convert_pdfa(&read(&input)?, &title, &author).map_err(invalid)?;
    std::fs::write(output, out).map_err(io)?;
    Ok(report.into())
}
