//! Text edits on slides, for both package kinds: words that stay keep their look, and paragraphs can be split, joined,
//! emptied and filled.

use documents_core::file::deck::DeckFile;
use documents_core::slides::model::{Deck, DeckEditor, LineFmt, ParaEdit, SLine, SShape, SlideM};

fn deck() -> Deck {
    let line = |t: &str, bullet| SLine { text: t.into(), size_pt: 20.0, bullet, ..Default::default() };
    let sh = SShape { x: 0.1, y: 0.1, w: 0.8, h: 0.6, lines: vec![line("Hello big world", false), line("Second", true)], ..Default::default() };
    Deck { slides: vec![SlideM { shapes: vec![sh], ..Default::default() }, SlideM::default()], ..Default::default() }
}

fn both() -> Vec<(DeckFile, &'static str)> {
    let mut f = DeckFile::read(&documents_core::slides::pptx::write_deck(&deck()), "pptx").unwrap();
    let odp = f.write("a.odp").unwrap();
    vec![(f, "pptx"), (DeckFile::read(&odp, "odp").unwrap(), "odp")]
}

fn lines(e: &mut dyn DeckEditor) -> Vec<SLine> {
    e.slide(0).unwrap().shapes.into_iter().find(|s| !s.lines.is_empty()).unwrap().lines
}

fn words(e: &mut dyn DeckEditor) -> Vec<String> {
    lines(e).iter().map(|l| l.words().to_string()).collect()
}

fn set(e: &mut dyn DeckEditor, l: &[(usize, &str)]) {
    let r = lines(e)[0].ref_id.unwrap();
    let l: Vec<ParaEdit> = l.iter().map(|(from, t)| ParaEdit { from: *from, text: (*t).into() }).collect();
    assert!(e.set_paras(r, &l));
}

#[test]
fn a_part_gets_a_look_and_keeps_it_through_edits() {
    for (mut f, kind) in both() {
        let e = f.editor();
        e.set_exact(true);
        assert_eq!(words(e), ["Hello big world", "Second"], "{kind}");
        let r = lines(e)[0].ref_id.unwrap();
        e.format_text(r, 6, 9, &LineFmt { bold: Some(true), color: Some(0xFFFF_0000u32 as i32), ..Default::default() });
        let runs = |e: &mut dyn DeckEditor| lines(e)[0].runs.iter().map(|r| (r.end, r.bold, r.color == Some(0xFFFF_0000u32 as i32))).collect::<Vec<_>>();
        assert_eq!(runs(e), [(6, false, false), (9, true, true), (15, false, false)], "{kind}");
        set(e, &[(0, "Hello bigger  world"), (1, "Second")]);
        assert_eq!(runs(e), [(6, false, false), (13, true, true), (19, false, false)], "{kind}");
        // Split in the bold part, with an empty paragraph between.
        set(e, &[(0, "Hello big"), (0, ""), (0, "ger world"), (1, "Second")]);
        assert_eq!(words(e), ["Hello big", "", "ger world", "Second"], "{kind}");
        assert_eq!((lines(e)[3].bullet, lines(e)[2].bullet, lines(e)[1].runs.len()), (true, false, 0), "{kind}");
        // Saved and opened again: the same.
        let b = f.snapshot();
        f.restore(&b).unwrap();
        let e = f.editor();
        e.set_exact(true);
        assert_eq!(words(e), ["Hello big", "", "ger world", "Second"], "{kind}");
        assert_eq!(runs(e), [(6, false, false), (9, true, true)], "{kind}");
        // Without exact lines, empty paragraphs are left out, as before.
        e.set_exact(false);
        assert_eq!(words(e), ["Hello big", "ger world", "Second"], "{kind}");
    }
}

#[test]
fn an_emptied_paragraph_remembers_its_look() {
    for (mut f, kind) in both() {
        let e = f.editor();
        e.set_exact(true);
        let r = lines(e)[1].ref_id.unwrap();
        e.format_text(r, 0, 6, &LineFmt { italic: Some(true), size_pt: Some(33.0), ..Default::default() });
        set(e, &[(0, "x"), (1, "")]);
        assert!(!lines(e)[1].bullet);
        set(e, &[(0, "x"), (1, "back\nagain")]);
        let l = &lines(e)[1];
        assert_eq!((l.words(), l.italic, l.size_pt, l.bullet), ("back\nagain", true, 33.0, true), "{kind}");
        set(e, &[]);
        assert_eq!(words(e), [""], "{kind}");
    }
}

#[test]
fn a_shape_without_text_takes_text() {
    for (mut f, kind) in both() {
        let e = f.editor();
        e.set_exact(true);
        assert!(e.add_shape(1, "ellipse", 0xFF33_6699u32 as i32));
        let id = e.objects(1).last().unwrap().id;
        assert!(e.ensure_text(1, id), "{kind}");
        let key = e.key_of(1, id);
        let find = |e: &mut dyn DeckEditor| e.slide(1).unwrap().shapes.into_iter().find(|s| s.key == key).unwrap();
        let sh = find(e);
        assert_eq!(sh.lines.len(), 1, "{kind}");
        assert!(e.set_paras(sh.lines[0].ref_id.unwrap(), &[ParaEdit { from: 0, text: "In  the middle".into() }]));
        assert_eq!(find(e).lines[0].words(), "In  the middle", "{kind}");
    }
}

#[test]
fn a_copy_is_independent_and_one_slide_reads_like_the_deck() {
    for (mut f, kind) in both() {
        let e = f.editor();
        let mut c = e.copy();
        set(e, &[(0, "changed"), (1, "Second")]);
        assert_eq!(words(c.as_mut())[0], "Hello big world", "{kind}");
        let whole = e.deck();
        let one = e.slide(0).unwrap();
        assert_eq!(whole.slides[0].shapes.len(), one.shapes.len());
        assert_eq!(whole.slides[0].shapes[0].lines[0].text, one.shapes[0].lines[0].text);
        assert!(e.slide(9).is_none());
    }
}

#[test]
fn a_deck_written_as_the_other_kind_keeps_lists_levels_and_looks() {
    let l = |t: &str, level, bullet, prefix: &str| SLine { text: format!("{prefix}{t}"), size_pt: 20.0, level, bullet, prefix: prefix.into(), ..Default::default() };
    let mut d = deck();
    d.slides[0].shapes[0].lines = vec![l("One\nmore", 0, true, ""), l("Two", 1, true, ""), l("Three", 0, false, "1. "), l("Four", 0, false, "2. ")];
    d.slides[0].shapes[0].lines[1].runs = vec![
        documents_core::slides::model::SRun { end: 1, size_pt: 20.0, ..Default::default() },
        documents_core::slides::model::SRun { end: 3, size_pt: 20.0, bold: true, ..Default::default() },
    ];
    for (b, kind) in [(documents_core::slides::pptx::write_deck(&d), "pptx"), (documents_core::slides::odp::write_deck(&d), "odp")] {
        let mut f = DeckFile::read(&b, kind).unwrap();
        f.editor().set_exact(true);
        let got: Vec<_> = lines(f.editor()).into_iter().map(|l| (l.words().to_string(), l.level, l.bullet, l.prefix.clone(), l.runs.len())).collect();
        let w = |t: &str, lv, b, p: &str, n| (t.to_string(), lv, b, p.to_string(), n);
        assert_eq!(got, [w("One\nmore", 0, true, "", 0), w("Two", 1, true, "", 2), w("Three", 0, false, "1. ", 0), w("Four", 0, false, "2. ", 0)], "{kind}");
    }
}
