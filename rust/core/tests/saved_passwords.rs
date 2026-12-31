//! Files that an earlier version of Voffice protected with a password open in this one, and a save keeps the password.

use documents_core::file::protect::Protection;
use documents_core::file::{open_bytes, prepare, Content, Problem};
use documents_core::pdf;

const PASSWORD: &str = "Voffice-pässword 1";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// What a person reads in the file.
fn words(c: &mut Content) -> String {
    match c {
        Content::Word(d) => d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n"),
        Content::Sheet(b) => (0..9).flat_map(|r| (0..5).map(move |c| (r, c))).map(|(r, c)| b.sheet().raw(r, c).to_string()).collect::<Vec<_>>().join("|"),
        Content::Slides(d) => d.deck().slides.iter().flat_map(|s| &s.shapes).flat_map(|s| &s.lines).map(|l| l.text.clone()).collect::<Vec<_>>().join("\n"),
        _ => unreachable!(),
    }
}

/// Opens the three files that 2.5.2 protected in this way (`prefix` with report, sales and launch), saves them and opens them again.
fn open_and_save(prefix: &str, plain: [&str; 3], kind: Protection) {
    for plain in plain {
        let name = &format!("{prefix}{plain}");
        let locked = fixture(&format!("encrypted/{name}"));
        assert_eq!(Protection::of(&locked), Some(kind), "{name}");
        assert_eq!(open_bytes(name, locked.clone(), None).err(), Some(Problem::PasswordNeeded), "{name}");
        assert_eq!(open_bytes(name, locked.clone(), Some("other")).err(), Some(Problem::WrongPassword), "{name}");
        let expected = words(&mut open_bytes(plain, fixture(&format!("corpus/{plain}")), None).unwrap().0);
        assert!(expected.len() > 60, "{plain}: {expected}");
        let (mut content, origin) = open_bytes(name, locked, Some(PASSWORD)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(words(&mut content), expected, "{name}");
        // A save has the same kind of protection, and opens with the same password only.
        let saved = prepare(&mut content, &origin, name).unwrap().bytes;
        assert_eq!(Protection::of(&saved), Some(kind), "{name} after a save");
        assert_eq!(open_bytes(name, saved.clone(), Some("other")).err(), Some(Problem::WrongPassword), "{name} after a save");
        assert_eq!(words(&mut open_bytes(name, saved, Some(PASSWORD)).unwrap().0), expected, "{name} after a save");
    }
}

#[test]
fn office_files_that_2_5_2_protected_keep_their_password() {
    open_and_save("v252-", ["report.docx", "sales.xlsx", "launch.pptx"], Protection::Office);
}

#[test]
fn opendocument_files_that_2_5_2_protected_keep_their_password() {
    open_and_save("v252-", ["report.odt", "sales.ods", "launch.odp"], Protection::OpenDocument);
}

#[test]
fn whole_opendocument_files_that_2_5_2_protected_keep_their_password() {
    open_and_save("v252-whole-", ["report.odt", "sales.ods", "launch.odp"], Protection::OpenDocumentWhole);
}

#[test]
fn a_pdf_that_2_5_2_protected_opens() {
    let locked = fixture("encrypted/v252-letter.pdf");
    assert!(pdf::unlock(&locked, "other").is_err());
    let plain = pdf::unlock(&locked, PASSWORD).unwrap();
    assert_eq!(pdf::page_count(&plain).unwrap(), pdf::page_count(&fixture("corpus/letter.pdf")).unwrap());
}
