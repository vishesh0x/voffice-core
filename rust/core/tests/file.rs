//! Opens every fixture of the core, saves it, and opens the result.

use documents_core::doc::Doc;
use std::path::{Path, PathBuf};
use documents_core::file::{open_bytes, prepare, Content, Family, Origin, Problem};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn all(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { all(&p, out) } else { out.push(p) }
    }
}

fn open(p: &Path, password: Option<&str>) -> Result<(Content, Origin), Problem> {
    open_bytes(&p.file_name().unwrap().to_string_lossy(), std::fs::read(p).unwrap(), password)
}

fn text(d: &Doc) -> String {
    d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_fixture_opens_or_gives_a_sentence_and_saves_again() {
    let mut files = Vec::new();
    all(&fixtures(), &mut files);
    let mut opened = 0;
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        match open(&p, None) {
            Ok((mut c, o)) => {
                opened += 1;
                let family = c.family();
                if family == Family::Picture {
                    continue;
                }
                for (ext, _) in documents_core::file::writable(family) {
                    let out = prepare(&mut c, &o, &format!("x.{ext}")).unwrap_or_else(|e| panic!("{name} to {ext}: {e}"));
                    let (again, _) = open_bytes(&format!("x.{ext}"), out.bytes, None).unwrap_or_else(|e| panic!("{name} as {ext} does not open: {e}"));
                    assert_eq!(again.family(), family, "{name} as {ext}");
                    if let (Content::Word(a), Content::Word(b), "docx" | "odt") = (&c, &again, *ext) {
                        // Both keep the marks of tracked changes.
                        let a = text(a);
                        let count = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
                        assert_eq!(count(&a), count(&text(b)), "{name} as {ext} lost text");
                    }
                }
            }
            Err(Problem::Message(m)) => assert!(!m.is_empty(), "{name}"),
            Err(_) => {}
        }
    }
    assert!(opened > 20, "only {opened} fixtures opened");
}

#[test]
fn a_password_opens_the_file_and_stays_on_it() {
    let p = fixtures().join("encrypted/agile-report.docx");
    let pw = "Voffice-pässword 1";
    assert_eq!(open(&p, None).err(), Some(Problem::PasswordNeeded));
    assert_eq!(open(&p, Some("no")).err(), Some(Problem::WrongPassword));
    let (mut c, o) = open(&p, Some(pw)).unwrap();
    let out = prepare(&mut c, &o, "agile-report.docx").unwrap();
    assert_eq!(open_bytes("a.docx", out.bytes.clone(), None).err(), Some(Problem::PasswordNeeded));
    assert!(open_bytes("a.docx", out.bytes, Some(pw)).is_ok());
    assert!(!documents_core::file::drops_password(&o, "a.odt") && !documents_core::file::drops_password(&o, "a.docx"));
    assert!(documents_core::file::drops_password(&o, "a.rtf"));
}

#[test]
fn templates_save_and_open() {
    use documents_core::office_more as t;
    for id in t::template_doc_ids() {
        let mut c = Content::Word(Box::new(documents_core::file::word::template(&id)));
        let b = prepare(&mut c, &Origin::new_file("docx"), "a.docx").unwrap().bytes;
        assert!(open_bytes("a.docx", b, None).is_ok(), "{id}");
    }
    for id in t::template_sheet_ids() {
        let mut c = Content::Sheet(documents_core::file::workbook::Workbook::template(&id));
        let b = prepare(&mut c, &Origin::new_file("xlsx"), "a.xlsx").unwrap().bytes;
        assert!(open_bytes("a.xlsx", b, None).is_ok(), "{id}");
    }
    for id in t::template_deck_ids() {
        let mut d = documents_core::file::deck::DeckFile::template(&id).unwrap();
        assert_eq!(d.deck().slides.len(), t::template_deck(&id).0.len(), "{id}");
        let first = &d.deck().slides[0];
        let words = first.shapes.iter().any(|s| s.lines.iter().any(|l| !l.text.is_empty()));
        assert_eq!(words, id != "blank", "{id}: only a blank presentation starts with no text");
        assert!(first.shapes.iter().filter(|s| s.key.is_some()).count() >= 2, "{id}: the title and the subtitle have a box");
        let b = prepare(&mut Content::Slides(d), &Origin::new_file("pptx"), "a.pptx").unwrap().bytes;
        assert!(open_bytes("a.pptx", b, None).is_ok(), "{id}");
    }
}

#[test]
fn a_sheet_rename_moves_the_formulas() {
    use documents_core::file::workbook::Workbook;
    let mut w = Workbook::template("blank");
    w.add_sheet();
    assert_eq!(w.current, 1);
    w.book.set_cells(0, [(0, 0, "5".to_string())]);
    w.book.set_cells(1, [(0, 0, "=Sheet1!A1*2".to_string())]);
    assert_eq!(w.shown(1, 0, 0), "10");
    assert!(w.rename_sheet(0, "My data"));
    assert_eq!(w.shown(1, 0, 0), "10");
    assert!(!w.rename_sheet(1, "my data"));
    // The CSV of the second sheet holds the value that comes from the first one.
    assert_eq!(String::from_utf8(w.write("a.csv").unwrap()).unwrap().trim(), "10");
    assert!(w.delete_sheet(1) && !w.delete_sheet(0));
}


/// Each reader says that a protected OpenDocument file needs a password, so that every app can ask for it.
#[test]
fn a_protected_open_document_file_says_that_it_needs_a_password() {
    use documents_core::error::{kind_of, ErrorKind};
    use documents_core::file::protect::Protection;
    for name in ["report.odt", "sales.ods", "launch.odp"] {
        let plain = std::fs::read(fixtures().join("corpus").join(name)).unwrap();
        assert_eq!(Protection::of(&plain), None, "{name}");
        for kind in [Protection::OpenDocument, Protection::OpenDocumentWhole] {
            let locked = kind.close(&plain, "secret").unwrap();
            assert_eq!(Protection::of(&locked), Some(kind), "{name}");
            let said = match &name[name.len() - 3..] {
                "odt" => documents_core::doc::odt::read(&locked, false).unwrap_err().0,
                "ods" => documents_core::ods::read(&locked).err().unwrap(),
                _ => {
                    let entries = documents_core::slides::model::package_entries(&locked).unwrap();
                    let e = documents_core::slides::odp::OdpDoc::try_new(entries).err().unwrap();
                    assert_eq!(e, documents_core::slides::odp::read(&locked).unwrap_err(), "{name}");
                    e
                }
            };
            assert_eq!(kind_of(&said), ErrorKind::PasswordRequired, "{name}: {said}");
            assert!(kind.open(&locked, "secret").unwrap().starts_with(b"PK"), "{name}");
        }
    }
}

/// A cut download opens as far as it goes. It must say so and ask for a new name, or a save would throw the rest away.
#[test]
fn a_cut_package_says_that_it_is_damaged() {
    let mut files = Vec::new();
    all(&fixtures(), &mut files);
    let mut cut_ones = 0;
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&p).unwrap();
        if !bytes.starts_with(b"PK\x03\x04") || bytes.len() > 400_000 {
            continue;
        }
        if let Ok((_, o)) = open_bytes(&name, bytes.clone(), None) {
            assert_eq!(o.damaged, name.starts_with("cut"), "{name}");
        }
        for part in [9, 7] {
            if let Ok((_, o)) = open_bytes(&name, bytes[..bytes.len() * part / 10].to_vec(), None) {
                assert!(o.damaged && o.as_copy, "{name}, {part} parts of 10");
                cut_ones += 1;
            }
        }
    }
    assert!(cut_ones > 10, "{cut_ones}");
}

/// A new letter of the desktop apps said 2 December 2026 on every day.
#[test]
fn a_new_file_has_the_date_of_today() {
    use documents_core::office_more::Day;
    let before = Day::today();
    let texts = |id: &str| documents_core::file::word::template(id).paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
    let (letter, tasks) = (texts("letter"), documents_core::file::workbook::Workbook::template("tasks"));
    // At midnight the day can change between the two.
    let years = [before.year, Day::today().year];
    assert!(years.iter().any(|y| letter.contains(&y.to_string())), "{letter}");
    if before == Day::today() && (before.year, before.month, before.day) != (2026, 12, 2) {
        assert!(!letter.contains("2 December 2026") || before.day == 12 || before.day == 22, "{letter}");
        assert!(letter.lines().any(|l| l.starts_with(&format!("{} ", before.day)) && l.ends_with(&before.year.to_string())), "{letter}");
    }
    assert!(!tasks.book.sheets.is_empty());
}
