//! Editing steps of presentations, in both package kinds.

use documents_core::edit::deck::{DeckEdit, TYPING};
use documents_core::file::deck::DeckFile;
use documents_core::slides::arrange::{Align, Rect};
use documents_core::slides::model::{Deck, LineFmt, SLine, SShape, SlideM};

fn both() -> Vec<(DeckEdit, &'static str)> {
    let line = |t: &str, bullet| SLine { text: t.into(), size_pt: 20.0, bullet, ..Default::default() };
    let sh = |x: f32, l| SShape { x, y: 0.1, w: 0.3, h: 0.3, lines: l, ..Default::default() };
    let s = SlideM { shapes: vec![sh(0.1, vec![line("Title here", false)]), sh(0.5, vec![line("One", true), line("Two", true)])], ..Default::default() };
    let d = Deck { slides: vec![s, SlideM::default()], ..Default::default() };
    vec![
        (DeckEdit::new(DeckFile::read(&documents_core::slides::pptx::write_deck(&d), "pptx").unwrap()), "pptx"),
        (DeckEdit::new(DeckFile::read(&documents_core::slides::odp::write_deck(&d), "odp").unwrap()), "odp"),
    ]
}

/// What the deck shows, without the numbers that every reading makes new.
fn seen(e: &DeckEdit) -> String {
    let mut d = e.deck().clone();
    d.slides.iter_mut().flat_map(|s| &mut s.shapes).flat_map(|s| &mut s.lines).for_each(|l| l.ref_id = None);
    format!("{d:?}")
}

fn words(e: &DeckEdit) -> Vec<String> {
    e.lines().iter().map(|l| l.words().to_string()).collect()
}

#[test]
fn typing_enter_and_backspace_in_a_list() {
    for (mut e, kind) in both() {
        let start = seen(&e);
        let id = e.objects()[1].id;
        assert!(e.start_text(id), "{kind}");
        e.set_caret((0, 1), (0, 1));
        for c in ["x", "y", "z"] {
            e.insert(c, TYPING);
        }
        assert_eq!(words(&e), ["Oxyzne", "Two"], "{kind}");
        e.erase(false, false);
        e.enter();
        assert_eq!((words(&e), e.text.unwrap().head), (vec!["Oxy".to_string(), "ne".into(), "Two".into()], (1, 0)), "{kind}");
        assert!(e.lines()[1].bullet, "{kind}");
        // Enter twice at the end leaves the list.
        e.set_caret((2, 3), (2, 3));
        e.enter();
        assert_eq!((e.lines()[3].list, e.lines()[3].bullet), (1, false), "{kind}");
        e.enter();
        assert_eq!((e.lines().len(), e.lines()[3].list), (4, 0), "{kind}");
        // Backspace joins with the paragraph before.
        e.erase(false, false);
        assert_eq!((e.lines().len(), e.text.unwrap().head), (3, (2, 3)), "{kind}");
        // Typing was one step, and all steps go back to the start.
        let mut n = 0;
        while e.undo() {
            n += 1;
        }
        assert_eq!((seen(&e), e.revision(), n), (start, 0, 6), "{kind}");
        while e.redo() {}
        assert_eq!(e.deck().slides[0].shapes[1].lines.len(), 3, "{kind}");
    }
}

#[test]
fn select_format_paste_and_find() {
    for (mut e, kind) in both() {
        let id = e.objects()[0].id;
        e.start_text(id);
        e.set_caret((0, 6), (0, 10));
        assert_eq!(e.selected_text(), "here", "{kind}");
        e.format(0, &LineFmt { bold: Some(true), ..Default::default() });
        assert!(e.sample().unwrap().bold && !e.lines()[0].bold, "{kind}");
        e.insert("one\r\ntwo\nthree", 0);
        assert_eq!((words(&e), e.text.unwrap().head), (vec!["Title one".to_string(), "two".into(), "three".into()], (2, 5)), "{kind}");
        e.set_caret((0, 6), (2, 2));
        assert_eq!(e.selected_text(), "one\ntwo\nth", "{kind}");
        e.erase(true, false);
        assert_eq!(words(&e), ["Title ree"], "{kind}");
        assert_eq!(e.find("t", false, false).len(), 3, "{kind}");
        assert_eq!(e.replace_all("T", "Dd", true, false), 2, "{kind}");
        assert_eq!(e.slide_words(0), ["Dditle ree", "One\nDdwo"], "{kind}");
        let hit = e.find("wo", false, false)[0];
        e.show(hit);
        assert_eq!(e.selected_text(), "wo", "{kind}");
        assert_eq!((e.beside((0, 3), true, false), e.beside((1, 0), false, false)), ((1, 0), (0, 3)), "{kind}");
    }
}

#[test]
fn objects_move_group_copy_and_go() {
    for (mut e, kind) in both() {
        let start = seen(&e);
        assert_eq!(e.hit(0.2, 0.2, 0.0), Some(e.objects()[0].id), "{kind}");
        assert_eq!(e.hit(0.95, 0.95, 0.0), None, "{kind}");
        let s = e.add_shape("ellipse", 0xFF33_6699, Some(Rect::new(0.2, 0.6, 0.2, 0.2))).unwrap();
        assert_eq!((e.selected.clone(), e.hit(0.3, 0.7, 0.0)), (vec![s], Some(s)), "{kind}");
        let o = e.object(s).unwrap();
        assert!((o.x - 0.2).abs() < 0.002 && (o.h - 0.2).abs() < 0.002, "{kind}");
        for _ in 0..4 {
            e.nudge(1, 0, false);
        }
        assert!((e.object(s).unwrap().x - 0.21).abs() < 0.002, "{kind}");
        e.undo();
        assert!((e.object(s).unwrap().x - 0.2).abs() < 0.002, "{kind}");
        e.align(Align::Left);
        assert!(e.object(s).unwrap().x.abs() < 0.002, "{kind}");
        assert!(e.start_text(s), "{kind}");
        e.insert("In a shape", TYPING);
        assert_eq!(words(&e), ["In a shape"], "{kind}");
        e.select_all();
        e.group();
        assert_eq!(e.objects().len(), 1, "{kind}");
        e.ungroup();
        assert_eq!((e.objects().len(), e.selected.len()), (3, 3), "{kind}");
        let (clip, text) = e.copy().unwrap();
        assert!(text.contains("In a shape") && text.contains("One"), "{kind}: {text}");
        e.go(1);
        assert!(e.paste(&clip), "{kind}");
        assert_eq!((e.objects().len(), e.selected.len()), (3, 3), "{kind}");
        e.delete_objects();
        assert_eq!(e.objects().len(), 0, "{kind}");
        while e.undo() {}
        assert_eq!(seen(&e), start, "{kind}");
    }
}

#[test]
fn slides_come_go_and_move() {
    for (mut e, kind) in both() {
        e.add_slide(1);
        assert_eq!((e.deck().slides.len(), e.slide()), (3, 1), "{kind}");
        assert!(!e.objects().is_empty(), "{kind}");
        e.move_slide(1, 0);
        assert_eq!((e.slide(), e.slide_words(1).first().map(String::as_str)), (0, Some("Title here")), "{kind}");
        e.go(1);
        e.duplicate_slide();
        assert_eq!((e.slide(), e.slide_words(2)[0].as_str()), (2, "Title here"), "{kind}");
        e.set_notes("Say hello");
        assert_eq!((e.this().notes.as_str(), e.deck().slides[1].notes.as_str()), ("Say hello", ""), "{kind}");
        while e.delete_slide() {}
        assert_eq!((e.deck().slides.len(), e.slide()), (1, 0), "{kind}");
        while e.undo() {}
        assert_eq!((e.deck().slides.len(), e.slide()), (2, 0), "{kind}");
    }
}

#[test]
fn text_in_a_dark_shape_is_white() {
    for (mut e, kind) in both() {
        for (fill, white) in [(0xFF44_72C4, true), (0xFFFF_F2CC, false)] {
            let id = e.add_shape("rect", fill, None).unwrap();
            e.start_text(id);
            e.insert("Sun", TYPING);
            let c = e.this().shapes.iter().rev().flat_map(|s| &s.lines).find(|l| l.words() == "Sun").map(|l| l.runs.first().map_or(l.color, |r| r.color)).unwrap();
            assert_eq!(c == Some(-1), white, "{kind} {fill:08X}: {c:?}");
        }
    }
}

/// Replace all: a word that has its own look gives it to the new word, and the words around keep theirs.
#[test]
fn replace_all_keeps_the_looks() {
    for (mut e, kind) in both() {
        let red = 0xFFFF_0000u32 as i32;
        e.replace_all("Title", "one Title two Title three", true, false);
        let hits = e.find("Title", true, false);
        assert_eq!(hits.len(), 2, "{kind}");
        e.show(hits[0]);
        e.format(0, &LineFmt { color: Some(red), ..Default::default() });
        assert_eq!(e.replace_all("Title", "Word", true, false), 2, "{kind}");
        let l = e.this().shapes.iter().flat_map(|s| &s.lines).find(|l| l.words() == "one Word two Word three here").unwrap().clone();
        assert_eq!(l.runs.iter().map(|r| (r.end, r.color == Some(red))).collect::<Vec<_>>(), [(4, false), (8, true), (28, false)], "{kind}");
    }
}
