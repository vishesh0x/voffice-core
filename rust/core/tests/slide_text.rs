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

#[test]
fn objects_go_to_another_slide_and_another_deck() {
    use documents_core::slides::model::ImageInput;
    let png = documents_core::slides::model::media::placeholder_poster();
    for (mut f, kind) in both() {
        let e = f.editor();
        assert!(e.add_picture(0, &ImageInput { bytes: png.clone(), ext: "png".into(), w_px: 1, h_px: 1 }));
        let chart = e.add_chart(0, 0, &["a".into(), "b".into()], &[("s".into(), vec![1.0, 2.0])], "Sales").unwrap();
        let ids: Vec<i32> = e.objects(0).iter().map(|o| o.id).collect();
        assert_eq!(ids.len(), 3, "{kind}");
        let clips: Vec<_> = ids.iter().map(|i| e.copy_object(0, *i).unwrap()).collect();
        // Cut: gone from the slide, still on the clipboard.
        ids.iter().for_each(|i| e.remove_object(0, *i));
        assert!(e.objects(0).is_empty(), "{kind}");
        let new: Vec<i32> = clips.iter().map(|c| e.paste_object(1, c).unwrap()).collect();
        let _ = chart;
        let check = |e: &mut dyn DeckEditor, at: i32| {
            let s = e.slide(at).unwrap();
            assert_eq!(s.shapes.iter().filter(|s| s.lines.iter().any(|l| l.words() == "Second" && l.bullet)).count(), 1, "{kind}");
            assert_eq!(s.shapes.iter().filter(|s| s.image.as_ref().is_some_and(|i| i.bytes == png)).count(), 1, "{kind}");
            assert_eq!(s.shapes.iter().filter_map(|s| s.chart.as_ref()).map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Sales"], "{kind}");
        };
        check(e, 1);
        // Twice, and each chart is its own.
        let c = e.paste_object(0, &clips[2]).unwrap();
        assert!(e.update_chart(0, c, &["a".into()], &[("s".into(), vec![9.0])], "Other"));
        check(e, 1);
        assert!(new.iter().all(|i| e.objects(1).iter().any(|o| o.id == *i)), "{kind}");
        // Another deck of the same kind, saved and opened again.
        let mut other = DeckFile::read(&if kind == "pptx" { documents_core::slides::pptx::write_deck(&Deck { slides: vec![SlideM::default()], ..Default::default() }) } else { documents_core::slides::odp::write_deck(&Deck { slides: vec![SlideM::default()], ..Default::default() }) }, kind).unwrap();
        clips.iter().for_each(|c| assert!(other.editor().paste_object(0, c).is_some()));
        let b = other.snapshot();
        other.restore(&b).unwrap();
        check(other.editor(), 0);
    }
}

/// Find and replace: the new words look as the words that they take the place of, and all other words keep their look.
#[test]
fn a_replaced_word_keeps_its_look() {
    use documents_core::slides::textbox;
    let red = 0xFFFF_0000u32 as i32;
    for (mut f, kind) in both() {
        let e = f.editor();
        e.set_exact(true);
        let shape = e.slide(0).unwrap().shapes.iter().position(|s| !s.lines.is_empty()).unwrap();
        set(e, &[(0, "one big, two big, three"), (1, "big end")]);
        let r = lines(e)[0].ref_id.unwrap();
        // The first "big" is red, the comma after it is bold, the second "big" is as the rest.
        e.format_text(r, 4, 7, &LineFmt { color: Some(red), ..Default::default() });
        e.format_text(r, 7, 8, &LineFmt { bold: Some(true), ..Default::default() });
        // Places in the text of the whole shape: 24 letters and a line end come before the last one.
        assert_eq!(textbox::replace(e, 0, shape, &[(4, 7), (13, 16), (24, 27)], "large"), 3, "{kind}");
        assert_eq!(words(e), ["one large, two large, three", "large end"], "{kind}");
        let runs: Vec<_> = lines(e)[0].runs.iter().map(|r| (r.end, r.color == Some(red), r.bold)).collect();
        assert_eq!(runs, [(4, false, false), (9, true, false), (10, false, true), (27, false, false)], "{kind}");
        assert!(lines(e)[1].bullet, "{kind}");
        // Nothing in place of a word, letters of more than one byte, and places that are not there.
        assert_eq!(textbox::replace(e, 0, shape, &[(4, 9)], ""), 1);
        assert_eq!(textbox::replace(e, 0, shape, &[(0, 3)], "é😀"), 1);
        assert_eq!(textbox::replace(e, 0, shape, &[(1, 2), (500, 503), (9, 4)], "x"), 0, "{kind}");
        assert_eq!(words(e)[0], "é😀 , two large, three", "{kind}");
        assert_eq!(textbox::replace(e, 7, 0, &[(0, 1)], "x") + textbox::replace(e, 0, 99, &[(0, 1)], "x"), 0);
    }
}

/// The arrows of the Find bar: from the last match, or from the start of the slide that is open, and round at the ends.
#[test]
fn the_arrows_go_over_the_slides() {
    use documents_core::slides::textbox::next_hit;
    let hits = [(0, 1, 4), (0, 1, 13), (2, 0, 0), (2, 3, 1)];
    assert_eq!(next_hit(&hits, (0, 1, 4), 1), Some(1));
    assert_eq!(next_hit(&hits, (2, 3, 1), 1), Some(0));
    assert_eq!(next_hit(&hits, (0, 1, 4), -1), Some(3));
    // The user went to another slide.
    assert_eq!((next_hit(&hits, (1, -1, -1), 1), next_hit(&hits, (1, -1, -1), -1), next_hit(&hits, (2, -1, -1), 0)), (Some(2), Some(1), Some(2)));
    assert_eq!(next_hit(&[], (0, 0, 0), 1), None);
}
