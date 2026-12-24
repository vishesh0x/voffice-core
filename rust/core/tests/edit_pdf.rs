//! Editing steps of PDF files.

use documents_core::edit::pdf::{Hit, PdfEdit};
use documents_core::pdf_annot::{AnnotKind, NewAnnot};
use documents_core::pdf_forms::FieldKind;
use std::path::Path;

fn open(name: &str) -> PdfEdit {
    PdfEdit::new(std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()).unwrap()
}

#[test]
fn text_is_selected_marked_and_found() {
    let mut e = open("outline.pdf");
    let t = e.text(0);
    let words = t.text();
    let k = words.char_indices().filter(|c| c.1.is_alphanumeric()).nth(1).unwrap().0;
    let i = words[..k].chars().count();
    let b = t.chars[i].1.unwrap();
    let at = e.place_at(0, (b.l + b.r) / 2.0 - 0.0001, (b.t + b.b) / 2.0).unwrap();
    assert_eq!(at, (0, i));
    let (a, z) = e.word_at(at);
    (e.anchor, e.head) = (z, a);
    let w = e.selected_text();
    assert!(!w.is_empty() && w.chars().all(char::is_alphanumeric) && words.contains(&w), "{w}");
    assert_eq!(e.selected_boxes(0).len(), 1);
    let before = e.marks().len();
    e.mark("Highlight", 0xFFD54A, "Tester").unwrap();
    assert_eq!(e.marks().len(), before + 1);
    let Hit::Mark(m) = e.hit(0, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0) else { panic!("no mark") };
    assert_eq!((m.kind.as_str(), m.author.as_str()), ("Highlight", "Tester"));
    assert_eq!(e.selected_text(), w);
    e.delete_mark(&m).unwrap();
    assert_eq!(e.marks().len(), before);
    assert!(e.undo() && e.undo() && !e.undo());
    assert_eq!((e.revision(), e.marks().len()), (0, before));
    e.select_all();
    assert!(e.selected_text().contains(&w));
    let (start, _) = e.line_at(at);
    assert!(e.vertical(start, true) > start);
    let hits = e.find(&w.to_uppercase(), false, true);
    assert!(hits.contains(&(a, z)));
    assert_eq!(e.boxes(a, z).len(), 1);
    assert!(e.find(&w.to_uppercase(), true, true).is_empty() || w == w.to_uppercase());
}

#[test]
fn pages_move_turn_and_go() {
    let mut e = open("outline.pdf");
    let n = e.pages();
    assert!(n > 2);
    let first = e.text(0).text();
    e.move_pages(&[0], n).unwrap();
    assert_eq!((e.text(n - 1).text(), e.page), (first.clone(), n - 1));
    e.undo();
    assert_eq!(e.text(0).text(), first);
    e.duplicate_pages(&[0]).unwrap();
    assert_eq!((e.pages(), e.text(1).text()), (n + 1, first.clone()));
    e.rotate(&[0], 90).unwrap();
    assert_eq!(e.text(0).text(), first);
    e.delete_pages(&[0, 1]).unwrap();
    assert_eq!(e.pages(), n - 1);
    assert!(e.delete_pages(&(0..n).collect::<Vec<_>>()).is_err());
    while e.undo() {}
    assert_eq!(e.pages(), n);
}

#[test]
fn fields_are_found_and_filled() {
    let mut e = open("form.pdf");
    let form = e.form();
    assert!(!form.1.is_empty());
    for (k, w) in form.1.iter().enumerate() {
        assert!(w.rect.0 < w.rect.2 && w.rect.1 < w.rect.3 && w.rect.2 <= 1.001, "{w:?}");
        let Hit::Field(f, i) = e.hit(w.page, (w.rect.0 + w.rect.2) / 2.0, (w.rect.1 + w.rect.3) / 2.0) else { panic!("{w:?}") };
        assert_eq!((form.0[f].name.as_str(), i), (w.field.as_str(), k));
    }
    let value = |e: &mut PdfEdit, n: &str| e.form().0.iter().find(|f| f.name == n).unwrap().value.clone();
    for (i, f) in form.0.iter().enumerate().filter(|x| !x.1.read_only) {
        let w = form.1.iter().position(|w| w.field == f.name).unwrap();
        match f.kind {
            FieldKind::Text => {
                e.fill(&f.name, "Asha").unwrap();
                assert_eq!(value(&mut e, &f.name), "Asha");
            }
            FieldKind::Check => {
                let was = f.value == "true";
                e.press(i, w).unwrap();
                assert_eq!(value(&mut e, &f.name), (!was).to_string());
            }
            FieldKind::Radio => {
                e.press(i, w).unwrap();
                assert_eq!(value(&mut e, &f.name), form.1[w].on);
            }
            FieldKind::Choice => {}
        }
    }
    while e.undo() {}
    assert_eq!(e.form().0, form.0);
}

#[test]
fn a_drawing_is_added_and_a_fault_changes_nothing() {
    let mut e = open("outline.pdf");
    let n = NewAnnot { kind: AnnotKind::Square, rect: (0.1, 0.1, 0.4, 0.3), width: 2.0, rgb: 0xC4421A, ..Default::default() };
    e.add(1, &n, "Tester").unwrap();
    assert!(matches!(e.hit(1, 0.1, 0.2), Hit::Mark(m) if m.kind == "Square"));
    let rev = e.revision();
    assert!(e.apply(|_| Err("no".into())).is_err() && e.apply(|_| Ok(Vec::new())).is_err());
    assert_eq!(e.revision(), rev);
}
