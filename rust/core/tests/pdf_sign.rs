use documents_core::pdf::protect;
use documents_core::pdf_sign::*;
use lopdf::{dictionary, Document, Object, Stream};
use std::sync::OnceLock;

/// One identity for the whole file: RSA key generation is slow in debug builds.
fn id() -> &'static Identity {
    static ID: OnceLock<Identity> = OnceLock::new();
    ID.get_or_init(|| new_identity("Asha Verma", "asha@example.com", "Example Ltd", 3).unwrap())
}

/// A PDF of `rotations.len()` pages with some text, each with the given /Rotate; xref streams when `modern`.
fn pdf(rotations: &[i64], modern: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let mut kids = Vec::new();
    for (i, &rot) in rotations.iter().enumerate() {
        let content = doc.add_object(Stream::new(dictionary! {}, format!("BT /F1 24 Tf 72 720 Td (Hello page {}) Tj ET", i + 1).into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Rotate" => rot,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    if modern {
        let opts = lopdf::SaveOptions::builder().use_xref_streams(true).use_object_streams(true).build();
        doc.save_with_options(&mut out, opts).unwrap();
    } else {
        doc.save_to(&mut out).unwrap();
    }
    out
}

fn opts() -> SignOptions {
    SignOptions { reason: "I approve".into(), location: "Indore".into(), contact: "asha@example.com".into(), ..Default::default() }
}

fn assert_valid(r: &SigReport) {
    assert!(r.digest_ok && r.signature_ok && r.covers_whole_file, "{r:#?}");
    assert!(r.problem.is_empty(), "{r:#?}");
}

fn page_count(b: &[u8]) -> usize {
    Document::load_mem(b).unwrap().get_pages().len()
}

#[test]
fn identity_has_the_names_and_dates_asked_for() {
    let info = identity_info(&id().cert_der).unwrap();
    assert_eq!((info.subject_cn.as_str(), info.email.as_str(), info.org.as_str(), info.issuer_cn.as_str()), ("Asha Verma", "asha@example.com", "Example Ltd", "Asha Verma"));
    let year = |s: &str| s[..4].parse::<i32>().unwrap();
    assert_eq!(year(&info.not_after) - year(&info.not_before), 3);
    assert!(info.not_before.ends_with(" UTC") && info.not_before.len() == 23);
    assert_eq!(info.sha256_fingerprint_hex.len(), 64);
    assert_eq!(info.serial_hex.len(), 32);
    assert!(new_identity(" ", "", "", 1).is_err());
}

#[test]
fn validity_past_2049_is_written_as_generalized_time() {
    let long = new_identity("Long", "", "", 40).unwrap();
    let info = identity_info(&long.cert_der).unwrap();
    assert_eq!(info.not_after[..4].parse::<i32>().unwrap() - info.not_before[..4].parse::<i32>().unwrap(), 40);
    assert!(info.email.is_empty() && info.org.is_empty());
    assert!(long.cert_der.windows(2).any(|w| w == [0x18, 15])); // GeneralizedTime, YYYYMMDDHHMMSSZ
    if let Ok(dir) = std::env::var("VOFFICE_SIGN_SAMPLES") {
        std::fs::write(format!("{dir}/long.der"), &long.cert_der).unwrap();
    }
}

#[test]
fn invisible_signature_verifies_and_keeps_the_original_bytes() {
    let src = pdf(&[0, 0], false);
    let out = sign(&src, id(), &opts()).unwrap();
    assert!(out.starts_with(&src));
    assert_eq!(page_count(&out), 2);
    let reports = verify(&out).unwrap();
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert_valid(r);
    assert!(!r.later_changes && r.self_signed);
    assert_eq!((r.field_name.as_str(), r.signer_cn.as_str(), r.signer_email.as_str()), ("Signature1", "Asha Verma", "asha@example.com"));
    assert_eq!((r.reason.as_str(), r.location.as_str()), ("I approve", "Indore"));
    assert_eq!((r.sub_filter.as_str(), r.digest_algorithm.as_str(), r.signature_algorithm.as_str()), ("adbe.pkcs7.detached", "SHA-256", "RSA"));
    assert_eq!(r.page, Some(0));
    assert_eq!(r.cert, identity_info(&id().cert_der).unwrap());
    assert!(r.signing_time.ends_with(" UTC"));
    assert!(verify(&src).unwrap().is_empty());
}

#[test]
fn visible_signature_on_a_turned_page_reads_upright() {
    let src = pdf(&[0, 90], false);
    let rgba: Vec<u8> = (0..20 * 10).flat_map(|i| [0, 0, 200, if i % 3 == 0 { 0 } else { 255 }]).collect();
    let o = SignOptions { page: 1, rect: Some((0.1, 0.7, 0.6, 0.85)), picture: Some((rgba, 20, 10)), field_name: "Approval".into(), ..opts() };
    let out = sign(&src, id(), &o).unwrap();
    assert!(out.starts_with(&src));
    let r = &verify(&out).unwrap()[0];
    assert_valid(r);
    assert_eq!((r.field_name.as_str(), r.page), ("Approval", Some(1)));

    let doc = Document::load_mem(&out).unwrap();
    let page = doc.get_dictionary(doc.get_pages()[&2]).unwrap();
    let annots = page.get(b"Annots").unwrap().as_array().unwrap();
    let w = doc.get_dictionary(annots[0].as_reference().unwrap()).unwrap();
    let rect: Vec<f32> = w.get(b"Rect").unwrap().as_array().unwrap().iter().map(|o| o.as_float().unwrap()).collect();
    // Shown 792 wide and 612 tall: left 10..60 % across is y 79.2..475.2, top 70..85 % down is x 428.4..520.2.
    let want = [428.4, 79.2, 520.2, 475.2];
    assert!(rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.1), "{rect:?}");
    let ap = w.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap().as_reference().unwrap();
    let s = doc.get_object(ap).unwrap().as_stream().unwrap();
    let m: Vec<i64> = s.dict.get(b"Matrix").unwrap().as_array().unwrap().iter().map(|o| o.as_i64().unwrap()).collect();
    assert_eq!(m, [0, 1, -1, 0, 0, 0]);
    let text = String::from_utf8_lossy(&s.decompressed_content().unwrap()).into_owned();
    assert!(text.contains("(Digitally signed by Asha Verma) Tj") && text.contains("(Reason: I approve) Tj") && text.contains("/Img Do"), "{text}");
    let form = doc.catalog().unwrap().get(b"AcroForm").unwrap();
    let form = doc.get_dictionary(form.as_reference().unwrap()).unwrap();
    assert_eq!(form.get(b"SigFlags").unwrap().as_i64().unwrap(), 3);
}

#[test]
fn a_second_signature_keeps_the_first_valid() {
    let src = pdf(&[0], false);
    let once = sign(&src, id(), &opts()).unwrap();
    let twice = sign(&once, id(), &SignOptions { rect: Some((0.5, 0.8, 0.95, 0.95)), ..opts() }).unwrap();
    assert!(twice.starts_with(&once));
    let r = verify(&twice).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!((r[0].field_name.as_str(), r[1].field_name.as_str()), ("Signature1", "Signature2"));
    r.iter().for_each(assert_valid);
    assert!(r[0].later_changes && !r[1].later_changes);
    assert_eq!(page_count(&twice), 1);
}

#[test]
fn files_with_cross_reference_streams_are_signed_too() {
    let src = pdf(&[0, 180, 270], true);
    let out = sign(&src, id(), &SignOptions { page: 2, rect: Some((0.6, 0.05, 0.95, 0.15)), ..opts() }).unwrap();
    assert!(out.starts_with(&src));
    assert_eq!(page_count(&out), 3);
    let r = verify(&out).unwrap();
    assert_valid(&r[0]);
    assert_eq!(r[0].page, Some(2));
    let again = sign(&out, id(), &opts()).unwrap();
    verify(&again).unwrap().iter().for_each(assert_valid);
}

#[test]
fn a_changed_byte_is_caught() {
    let src = pdf(&[0], false);
    let out = sign(&src, id(), &opts()).unwrap();
    let mut bad = out.clone();
    let at = bad.windows(5).position(|w| w == b"Hello").unwrap();
    bad[at] = b'J';
    let r = &verify(&bad).unwrap()[0];
    assert!(!r.digest_ok && r.signature_ok, "{r:#?}");
    // A changed signature byte (near the end of the CMS, inside the RSA signature).
    let mut bad = out.clone();
    // The CMS is followed by zero padding up to the closing '>'; random signature bytes can hold "0000" too, so
    // walk back from the end of the placeholder rather than search forward.
    let open = bad.windows(10).position(|w| w == b"/Contents<").map(|p| p + 10)
        .or_else(|| bad.windows(11).position(|w| w == b"/Contents <").map(|p| p + 11)).unwrap();
    let close = open + bad[open..].iter().position(|&c| c == b'>').unwrap();
    let last = open + bad[open..close].iter().rposition(|&c| c != b'0').unwrap();
    let end = last - 4;
    bad[end] = if bad[end] == b'A' { b'B' } else { b'A' };
    let r = &verify(&bad).unwrap()[0];
    assert!(r.digest_ok && !r.signature_ok, "{r:#?}");
    // Damage anywhere gives a report or an error, never a crash.
    for at in (0..out.len()).step_by(61) {
        let mut bad = out.clone();
        bad[at] ^= 0x5A;
        let _ = verify(&bad);
    }
    // Any change in the embedded certificate (from DER offset 54) or in the signer info from its signer id on is caught; the
    // headers and version number between them are not checked by anyone.
    let hex_at = out.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
    let cert_end = 54 + 4 + id().cert_der.len();
    for at in (hex_at + 108..end + 4).step_by(7).filter(|at| !(cert_end..cert_end + 11).contains(&((at - hex_at) / 2))) {
        let mut bad = out.clone();
        bad[at] = if bad[at] == b'F' { b'0' } else { b'F' };
        let r = &verify(&bad).unwrap()[0];
        assert!(!(r.digest_ok && r.signature_ok), "DER offset {}", (at - hex_at) / 2);
    }
    // Bytes appended after signing.
    let mut more = out;
    more.extend(b"% appended\n");
    let r = &verify(&more).unwrap()[0];
    assert!(r.digest_ok && r.signature_ok && r.later_changes);
}

#[test]
fn an_empty_signature_field_is_signed_in_place() {
    let src = pdf(&[0], false);
    let mut doc = Document::load_mem(&src).unwrap();
    let page = doc.get_pages()[&1];
    let field = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig", "T" => Object::string_literal("Buyer"), "P" => page,
        "Rect" => vec![100.into(), 100.into(), 300.into(), 160.into()],
    });
    doc.get_dictionary_mut(page).unwrap().set("Annots", vec![Object::Reference(field)]);
    let form = doc.add_object(dictionary! { "Fields" => vec![Object::Reference(field)] });
    doc.catalog_mut().unwrap().set("AcroForm", form);
    let mut src = Vec::new();
    doc.save_to(&mut src).unwrap();
    assert!(verify(&src).unwrap().is_empty());
    let out = sign(&src, id(), &SignOptions { field_name: "Buyer".into(), ..opts() }).unwrap();
    let r = verify(&out).unwrap();
    assert_eq!((r.len(), r[0].field_name.as_str(), r[0].page), (1, "Buyer", Some(0)));
    assert_valid(&r[0]);
    assert!(sign(&out, id(), &SignOptions { field_name: "Buyer".into(), ..opts() }).is_err());
}

#[test]
fn encrypted_files_and_bad_pages_are_refused() {
    let src = pdf(&[0], false);
    assert_eq!(sign(&protect(&src, "pw").unwrap(), id(), &opts()).unwrap_err(), "Remove the password first");
    assert!(sign(&src, id(), &SignOptions { page: 3, ..opts() }).is_err());
}

/// Writes signed samples for checking with other tools when VOFFICE_SIGN_SAMPLES names a folder.
#[test]
fn write_samples() {
    let Ok(dir) = std::env::var("VOFFICE_SIGN_SAMPLES") else { return };
    let classic = pdf(&[0, 90], false);
    let one = sign(&classic, id(), &SignOptions { rect: Some((0.1, 0.1, 0.5, 0.2)), ..opts() }).unwrap();
    let pic: Vec<u8> = (0..40 * 20).flat_map(|i| if (i % 40 + i / 40) % 7 < 3 { [20, 40, 160, 255] } else { [0, 0, 0, 0] }).collect();
    let two = sign(&one, id(), &SignOptions { page: 1, rect: Some((0.1, 0.7, 0.6, 0.85)), picture: Some((pic, 40, 20)), ..opts() }).unwrap();
    let modern = sign(&pdf(&[0], true), id(), &opts()).unwrap();
    for (name, b) in [("classic.pdf", &classic), ("one.pdf", &one), ("two.pdf", &two), ("modern.pdf", &modern)] {
        std::fs::write(format!("{dir}/{name}"), b).unwrap();
    }
    std::fs::write(format!("{dir}/cert.der"), &id().cert_der).unwrap();
}

/// Prints what `verify` finds in every PDF of the VOFFICE_SIGN_SAMPLES folder (signatures made by other tools) and countersigns
/// each into `<name>.plus.pdf`.
#[test]
fn check_samples() {
    let Ok(dir) = std::env::var("VOFFICE_SIGN_SAMPLES") else { return };
    let mut paths: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "pdf") && !p.to_string_lossy().ends_with(".plus.pdf")) {
        let b = std::fs::read(p).unwrap();
        for r in verify(&b).unwrap() {
            println!("{} {} {} {} {} {} digest_ok={} signature_ok={} whole={} later={} self_signed={} time={} problem={:?}", p.display(), r.field_name, r.signer_cn, r.sub_filter, r.digest_algorithm, r.signature_algorithm, r.digest_ok, r.signature_ok, r.covers_whole_file, r.later_changes, r.self_signed, r.signing_time, r.problem);
        }
        let plus = sign(&b, id(), &SignOptions { rect: Some((0.6, 0.85, 0.95, 0.95)), ..opts() }).unwrap();
        std::fs::write(p.with_extension("plus.pdf"), plus).unwrap();
    }
    std::fs::write(format!("{dir}/plus-cert.der"), &id().cert_der).unwrap();
}

/// Walks every TLV with the `der` crate, which accepts only strict DER (minimal lengths, definite lengths, minimal
/// integers): an independent check of the hand-written writer in pdf_sign.rs. Returns the number of TLVs.
fn strict_der_walk(bytes: &[u8]) -> usize {
    use der::asn1::{AnyRef, IntRef};
    use der::{Decode, Reader, SliceReader, Tag, Tagged};
    let mut r = SliceReader::new(bytes).expect("reader");
    let mut n = 0;
    while !r.is_finished() {
        let any = AnyRef::decode(&mut r).expect("strict DER");
        n += 1;
        if any.tag() == Tag::Integer {
            IntRef::try_from(any).expect("minimal INTEGER");
        }
        if any.tag().is_constructed() {
            n += strict_der_walk(any.value());
        }
    }
    n
}

#[test]
fn the_hand_written_der_is_strict_der() {
    // The certificate of a new identity.
    let id = new_identity("Strict Der", "der@example.com", "Org", 2).unwrap();
    assert!(strict_der_walk(&id.cert_der) > 20);
    // The CMS SignedData of a signature: the first TLV of /Contents (the rest is zero padding).
    let out = sign(&pdf(&[0], true), &id, &opts()).unwrap();
    let d = Document::load_mem(&out).unwrap();
    let cms = d
        .objects
        .values()
        .find_map(|o| {
            let dict = o.as_dict().ok()?;
            (dict.get(b"Type").ok()?.as_name().ok()? == b"Sig").then(|| dict.get(b"Contents").ok()?.as_str().ok().map(|s| s.to_vec()))?
        })
        .expect("a signature dictionary");
    let mut r = der::SliceReader::new(&cms).unwrap();
    let first = <der::asn1::AnyRef as der::Decode>::decode(&mut r).expect("strict DER CMS");
    let len = der::Encode::encoded_len(&first).map(|l| u32::from(l) as usize).unwrap();
    assert!(strict_der_walk(&cms[..len]) > 40);
}
