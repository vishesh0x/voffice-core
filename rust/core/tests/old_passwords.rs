//! Files of Office 97 to 2003 with a password.

use documents_core::file::protect::Protection;
use documents_core::file::{open_bytes, Problem};
use documents_core::{legacy, old_crypto};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/encrypted/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn each_kind_opens_with_its_password_only() {
    for (name, password) in [("rc4-tika.doc", "tika"), ("rc4-hello.ppt", "hello"), ("xor-abc.xls", "abc")] {
        let locked = file(name);
        assert_eq!(Protection::of(&locked), Some(Protection::OldOffice), "{name}");
        assert!(matches!(open_bytes(name, locked.clone(), None), Err(Problem::PasswordNeeded)), "{name}");
        assert!(matches!(open_bytes(name, locked.clone(), Some("other")), Err(Problem::WrongPassword)), "{name}");
        let plain = old_crypto::decrypt(&locked, password).unwrap();
        assert!(plain.len() == locked.len() && !old_crypto::is_encrypted(&plain), "{name}");
        let (_, origin) = open_bytes(name, locked, Some(password)).unwrap();
        assert_eq!((origin.password.as_deref(), origin.as_copy), (Some(password), true), "{name}");
    }
}

#[test]
fn the_text_is_that_of_the_file() {
    let plain = |name: &str, p: &str| old_crypto::decrypt(&file(name), p).unwrap();
    let doc = legacy::read_doc(&plain("rc4-tika.doc", "tika")).unwrap();
    let text: Vec<String> = doc.paras.iter().map(|p| p.text()).collect();
    assert_eq!(text.join("|"), "This is an encrypted Word 2007 File.");
    let slides = legacy::read_ppt_outline(&plain("rc4-hello.ppt", "hello")).unwrap();
    assert_eq!((slides[0].title.as_str(), slides[0].body.as_str()), ("This is a protected document", "It only has the one slide\nIt does have notes\nThe password is “hello”"));
    let book = legacy::read_xls(&plain("xor-abc.xls", "abc")).unwrap();
    assert_eq!([0, 1, 2].map(|r| book[0].raw(r, 0).to_string()), ["1", "2", "3"]);
}

#[test]
fn a_password_that_is_the_same_for_all_files_needs_no_question() {
    let plain = std::fs::read(format!("{}/tests/fixtures/corpus/sales.xlsx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let locked = documents_core::office_crypto::encrypt(&plain, "VelvetSweatshop").unwrap();
    let (_, origin) = open_bytes("sales.xlsx", locked, None).unwrap();
    assert_eq!((origin.format.as_str(), origin.password), ("xlsx", None));
}

#[test]
fn a_damaged_protected_file_does_no_harm() {
    for (name, password) in [("rc4-tika.doc", "tika"), ("rc4-hello.ppt", "hello"), ("xor-abc.xls", "abc")] {
        let whole = file(name);
        for cut in (512..whole.len()).step_by(whole.len() / 40) {
            let _ = old_crypto::decrypt(&whole[..cut], password);
        }
        for at in (0..whole.len()).step_by(97) {
            let mut b = whole.clone();
            b[at] ^= 0xFF;
            let _ = old_crypto::decrypt(&b, password).map(|p| open_bytes(name, p, None).is_ok());
        }
    }
}
