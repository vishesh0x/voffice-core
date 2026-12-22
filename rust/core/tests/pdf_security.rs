//! Open and owner passwords, permissions and AES-256.
use documents_core::pdf::{page_count, protect_with, security, unlock, Allowed};
use lopdf::{dictionary, Document, Object, Stream};

fn sample() -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let content = doc.add_object(Stream::new(dictionary! {}, b"BT /F1 24 Tf 72 700 Td (Secret words) Tj ET".to_vec()));
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Contents" => content, "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn aes256_with_open_and_owner_passwords() {
    let limits = Allowed { print: true, print_high: false, copy: false, edit: false, annotate: false, fill_forms: true, assemble: false };
    let out = protect_with(&sample(), "open", "owner", limits, true).unwrap();
    assert!(!out.windows(12).any(|w| w == b"Secret words"));
    let (enc, method, allowed) = security(&out).unwrap();
    assert!(enc);
    assert_eq!(method, "AES-256");
    assert!(allowed.print && !allowed.copy && !allowed.edit && allowed.fill_forms);
    if let Ok(dir) = std::env::var("VO_SEC_OUT") {
        std::fs::write(format!("{dir}/aes256.pdf"), &out).unwrap();
        std::fs::write(format!("{dir}/aes128.pdf"), protect_with(&sample(), "open", "owner", limits, false).unwrap()).unwrap();
    }
    assert!(unlock(&out, "").is_err());
    assert!(unlock(&out, "wrong").is_err());
    for pw in ["open", "owner"] {
        let plain = unlock(&out, pw).unwrap();
        assert_eq!(page_count(&plain).unwrap(), 1);
        assert!(!security(&plain).unwrap().0);
    }
}

#[test]
fn aes128_and_limits_without_an_open_password() {
    let limits = Allowed { copy: false, ..Allowed::ALL };
    let out = protect_with(&sample(), "", "", limits, false).unwrap();
    let (enc, method, allowed) = security(&out).unwrap();
    assert!(enc && method == "AES-128" && !allowed.copy && allowed.print);
    // Opens without a password (the limits stay with the file).
    assert_eq!(page_count(&out).unwrap(), 1);
    assert!(!security(&sample()).unwrap().0);
    assert!(protect_with(b"not a pdf", "a", "b", Allowed::ALL, true).is_err());
}

/// The /O string of this AES-256 file happens to hold the bytes "/P": the limits must still come from the real /P key.
#[test]
fn a_slash_p_inside_a_string_is_not_the_p_key() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pdf-security/slash-p-in-o-string.pdf")).unwrap();
    let (enc, method, allowed) = security(&bytes).unwrap();
    assert!(enc);
    assert_eq!(method, "AES-256");
    assert!(allowed.print && allowed.annotate && !allowed.copy && !allowed.edit && !allowed.assemble);
}

/// Many files in a row: the limits read back the same every time (random strings never fake or hide a key).
#[test]
fn limits_read_back_for_many_random_keys() {
    let limits = Allowed { print: true, print_high: true, copy: false, edit: false, annotate: true, fill_forms: true, assemble: false };
    let src = sample();
    for _ in 0..60 {
        let out = protect_with(&src, "open", "owner", limits, true).unwrap();
        assert_eq!(security(&out).unwrap().2, limits);
    }
}
