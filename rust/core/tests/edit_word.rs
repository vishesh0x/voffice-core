use documents_core::doc::{Doc, Looks, PStyle, Para, Run};
use std::path::Path;
use documents_core::edit::{Addr, Pos};
use documents_core::edit::word::{Kind, WordEdit};

fn doc(lines: &[&str]) -> WordEdit {
    WordEdit::new(Doc::new(lines.iter().map(|l| Para::text_para(PStyle::Body, l)).collect(), Looks::default_looks()))
}

fn at(p: usize, o: usize) -> Pos {
    Pos::new(Addr::body(p), o)
}

fn lines(e: &WordEdit) -> Vec<String> {
    e.doc.paras.iter().map(|p| if p.is_block() { "#".into() } else { p.text() }).collect()
}

#[test]
fn typing_is_one_undo_step() {
    let mut e = doc(&["ab"]);
    e.select(at(0, 1), at(0, 1));
    for c in ["x", "y", "z"] {
        e.insert(c, Kind::Typing);
    }
    assert_eq!(lines(&e), ["axyzb"]);
    e.erase(false, false);
    e.erase(false, false);
    assert_eq!(lines(&e), ["axb"]);
    let rev = e.revision();
    assert!(e.undo());
    assert_eq!(lines(&e), ["axyzb"]);
    assert!(e.undo());
    assert_eq!((lines(&e), e.head, e.revision()), (vec!["ab".to_string()], at(0, 1), 0));
    assert!(!e.undo());
    e.redo();
    e.redo();
    assert_eq!((lines(&e), e.revision()), (vec!["axb".to_string()], rev));
}

#[test]
fn enter_and_backspace_make_and_join_paragraphs() {
    let mut e = doc(&["Title here", "next"]);
    e.set_style(PStyle::H1, None);
    e.select(at(0, 10), at(0, 10));
    e.enter();
    assert_eq!((e.doc.paras[0].style, e.doc.paras[1].style), (PStyle::H1, PStyle::Body));
    e.insert("- item", Kind::Typing);
    e.select(at(1, 2), at(1, 2));
    assert!(e.auto_list());
    assert_eq!((e.doc.paras[1].style, e.doc.paras[1].text()), (PStyle::Bullet, "item".to_string()));
    e.select(at(1, 4), at(1, 4));
    e.enter();
    assert_eq!(e.doc.paras[2].style, PStyle::Bullet);
    e.enter();
    assert_eq!(e.doc.paras[2].style, PStyle::Body, "an empty item ends the list");
    e.erase(false, false);
    assert_eq!((lines(&e), e.head), (vec!["Title here".to_string(), "item".into(), "next".into()], at(1, 4)));
    e.erase(true, false);
    assert_eq!(lines(&e), ["Title here", "itemnext"]);
    // Backspace at the start of an item takes the mark away and leaves the text.
    e.select(at(1, 0), at(1, 0));
    e.erase(false, false);
    assert_eq!((e.doc.paras[1].style, lines(&e).len()), (PStyle::Body, 2));
}

#[test]
fn formats_go_to_the_selected_letters_only() {
    let mut e = doc(&["one two", "three"]);
    e.select(at(0, 4), at(1, 2));
    e.toggle(|r| r.b, |r, on| r.b = on);
    assert!(e.all(|r| r.b));
    let bold = |e: &WordEdit, i: usize| e.doc.paras[i].runs.iter().filter(|r| r.b).map(|r| r.text.clone()).collect::<String>();
    assert_eq!((bold(&e, 0), bold(&e, 1)), ("two".to_string(), "th".to_string()));
    e.toggle(|r| r.b, |r, on| r.b = on);
    assert_eq!((bold(&e, 0), bold(&e, 1)), (String::new(), String::new()));
    // With no selection the format waits for the next letters.
    e.select(at(1, 5), at(1, 5));
    e.toggle(|r| r.i, |r, on| r.i = on);
    e.insert("!", Kind::Typing);
    e.insert("?", Kind::Typing);
    assert_eq!(e.doc.paras[1].runs.last().map(|r| (r.i, r.text.as_str())), Some((true, "!?")));
}

#[test]
fn tracked_changes_keep_the_old_text_until_accepted() {
    let mut e = doc(&["keep old text"]);
    e.track = true;
    e.select(at(0, 5), at(0, 8));
    e.insert("new", Kind::Typing);
    let p = &e.doc.paras[0];
    assert_eq!(p.runs.iter().map(|r| (r.rev, r.text.as_str())).collect::<Vec<_>>(), [(0, "keep "), (2, "old"), (1, "new"), (0, " text")]);
    assert!(e.next_change(true));
    e.resolve(true, true);
    assert_eq!(lines(&e), ["keep new text"]);
    e.undo();
    e.resolve(false, true);
    assert_eq!(lines(&e), ["keep old text"]);
}

#[test]
fn tables_grow_shrink_merge_and_take_text() {
    let mut e = doc(&["before", "after"]);
    e.select(at(0, 6), at(0, 6));
    e.insert_table(2, 2);
    let p = e.cell().unwrap().0;
    for s in ["a", "b", "c", "d"] {
        e.insert(s, Kind::Typing);
        e.tab(true);
    }
    let grid = |e: &WordEdit| e.doc.paras[p].table.as_ref().unwrap().rows.clone();
    assert_eq!(grid(&e), [["a", "b"], ["c", "d"], ["", ""]]);
    e.delete_rows();
    e.go_cell(p, 0, 1);
    e.insert_col(true);
    assert_eq!(grid(&e), [["a", "b", ""], ["c", "d", ""]]);
    e.select(Pos::new(Addr::cell(p, 0, 0, 0), 0), Pos::new(Addr::cell(p, 1, 1, 0), 1));
    e.merge_cells();
    let t = e.doc.paras[p].table.clone().unwrap();
    assert_eq!((t.spans.clone(), t.rows[0][0].as_str()), (vec![((0, 0), (2, 2))], "a\nb\nc\nd"));
    e.go_cell(p, 1, 2);
    e.insert_row(false);
    assert_eq!(e.doc.paras[p].table.as_ref().unwrap().spans, vec![((0, 0), (3, 2))]);
    let n = lines(&e);
    e.delete_table();
    assert_eq!(e.doc.paras.len(), n.len());
    while e.undo() {}
    assert_eq!(lines(&e), ["before", "after"]);
}

#[test]
fn notes_keep_their_numbers_right() {
    let mut e = doc(&["one two", "three"]);
    e.select(at(1, 5), at(1, 5));
    e.add_note(false, "third");
    e.select(at(0, 3), at(0, 3));
    e.add_note(false, "first");
    assert_eq!((lines(&e), e.doc.footnotes.clone()), (vec!["one¹ two".to_string(), "three²".into()], vec!["first".to_string(), "third".into()]));
    // Deleting the mark takes the note with it.
    e.select(at(0, 0), at(0, 7));
    e.delete_selection();
    assert_eq!((lines(&e), e.doc.footnotes.clone()), (vec!["wo".to_string(), "three¹".into()], vec!["third".to_string()]));
    e.undo();
    assert_eq!((lines(&e), e.doc.footnotes.len()), (vec!["one¹ two".to_string(), "three²".into()], 2));
}

#[test]
fn comments_stay_with_their_paragraph() {
    let mut e = doc(&["a", "b", "c"]);
    e.select(at(2, 0), at(2, 1));
    e.add_comment("look", "V", "", None);
    e.add_comment("yes", "V", "", Some(0));
    e.select(at(0, 1), at(0, 1));
    e.enter();
    assert_eq!(e.doc.comments[0].para, Some(3));
    e.select(at(0, 0), at(2, 1));
    e.delete_selection();
    assert_eq!((e.doc.comments[0].para, lines(&e)[1].as_str()), (Some(1), "c"));
    e.undo();
    assert_eq!(e.doc.comments[0].para, Some(3));
    e.delete_comment(0);
    assert!(e.doc.comments.is_empty());
    e.undo();
    assert_eq!(e.doc.comments.len(), 2);
}

#[test]
fn replace_all_is_one_step() {
    let mut e = doc(&["cat Cat", "concat"]);
    assert_eq!(e.replace_all("cat", "dog", false, true), 2);
    assert_eq!(lines(&e), ["dog dog", "concat"]);
    e.undo();
    assert_eq!(lines(&e), ["cat Cat", "concat"]);
    assert!(!e.can_undo());
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Random steps on real files: no step fails, the selection is always a real place, and undo and redo give back
/// exactly the same document.
#[test]
fn any_steps_can_be_undone_and_redone() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (n, name) in ["complex/complex.docx", "corpus/report.docx", "corpus/comments.docx", "corpus/hf-notes.docx", "corpus/report.odt"].iter().enumerate() {
        let (documents_core::file::Content::Word(d), _) = documents_core::file::open_bytes(name, std::fs::read(dir.join(name)).unwrap(), None).unwrap() else { panic!() };
        for seed in 1..=6u64 {
            let first = (*d).clone();
            let mut e = WordEdit::new(first.clone());
            let mut dice = Dice(seed * 7919 + n as u64 + 1);
            let place = |e: &WordEdit, dice: &mut Dice| {
                let p = dice.roll(e.doc.paras.len());
                let a = match &e.doc.paras[p].table {
                    Some(t) if dice.roll(4) > 0 => Addr::cell(p, dice.roll(t.rows.len()), dice.roll(t.col_count()), dice.roll(2)),
                    _ => Addr::body(p),
                };
                e.fit(Pos::new(a, dice.roll(60)))
            };
            for k in 0..120 {
                if dice.roll(3) == 0 {
                    let a = place(&e, &mut dice);
                    let b = if dice.roll(2) == 0 { a } else { place(&e, &mut dice) };
                    e.select(a, b);
                }
                e.track = dice.roll(8) == 0;
                match dice.roll(26) {
                    0..=4 => e.insert(["a", "é ", "word ", "नमस्ते", "¹"][dice.roll(5)], Kind::Typing),
                    5 => e.insert("two\nlines", Kind::Other),
                    6 | 7 => e.erase(false, dice.roll(2) == 0),
                    8 => e.erase(true, dice.roll(2) == 0),
                    9 => e.enter(),
                    10 => e.toggle(|r| r.b, |r, on| r.b = on),
                    11 => e.format(Kind::Other, |r| r.size = 14.0),
                    12 => e.toggle_list(PStyle::Number),
                    13 => e.indent(dice.roll(2) == 0),
                    14 => e.insert_table(2, 3),
                    15 => e.insert_row(dice.roll(2) == 0),
                    16 => e.insert_col(dice.roll(2) == 0),
                    17 => e.delete_rows(),
                    18 => e.delete_cols(),
                    19 => e.merge_cells(),
                    20 => e.add_note(dice.roll(2) == 0, "note"),
                    21 => e.add_comment("c", "V", "", None),
                    22 => {
                        let c = e.copy();
                        let p = place(&e, &mut dice);
                        e.select(p, p);
                        if c.len() < 20 {
                            e.insert_paras(c, Kind::Other);
                        }
                    }
                    23 => e.page_break(),
                    24 => e.resolve(dice.roll(2) == 0, false),
                    _ => e.change_case(dice.roll(5) as i32),
                }
                for p in [e.anchor, e.head] {
                    assert_eq!(e.fit(p), p, "{name} {seed} step {k}");
                }
                assert!(e.doc.comments.iter().all(|c| c.para.is_none_or(|p| p < e.doc.paras.len())));
                for t in e.doc.paras.iter().filter_map(|p| p.table.as_ref()) {
                    assert!(t.spans.iter().all(|((r, c), (rs, cs))| (r + rs) as usize <= t.rows.len() && (c + cs) as usize <= t.col_count()), "{name} {seed} step {k}");
                }
            }
            let last = e.doc.clone();
            let rev = e.revision();
            while e.undo() {}
            assert!(e.doc == first, "{name} {seed}: undo gives another document");
            assert_eq!(e.revision(), 0);
            while e.redo() {}
            assert!(e.doc == last, "{name} {seed}: redo gives another document");
            assert_eq!(e.revision(), rev);
        }
    }
}

/// Typing at random places gives the same text as the same changes to a plain string.
#[test]
fn text_steps_agree_with_a_plain_string() {
    for seed in 1..200u64 {
        let mut dice = Dice(seed * 104_729);
        let mut e = doc(&["The quick brown fox", "jumps over", "", "the lazy dog"]);
        let mut s = lines(&e).join("\n");
        for _ in 0..40 {
            // A place in the string is a paragraph and an offset.
            let find = |s: &str, k: usize| {
                let head = &s[..k];
                at(head.matches('\n').count(), k - head.rfind('\n').map_or(0, |i| i + 1))
            };
            let (a, b) = (dice.roll(s.len() + 1), dice.roll(s.len() + 1));
            let (a, b) = (a.min(b), a.max(b));
            match dice.roll(4) {
                0 => {
                    e.select(find(&s, a), find(&s, b));
                    e.insert("xy", Kind::Typing);
                    s.replace_range(a..b, "xy");
                }
                1 => {
                    e.select(find(&s, a), find(&s, a));
                    e.enter();
                    s.insert(a, '\n');
                }
                2 => {
                    e.select(find(&s, a), find(&s, a));
                    e.erase(false, false);
                    if a > 0 {
                        s.remove(a - 1);
                    }
                }
                _ => {
                    e.select(find(&s, b), find(&s, a));
                    e.delete_selection();
                    s.replace_range(a..b, "");
                }
            }
            assert_eq!(lines(&e).join("\n"), s, "seed {seed}");
        }
        assert!(e.doc.paras.iter().flat_map(|p| &p.runs).all(|r: &Run| !r.text.is_empty()));
    }
}

#[test]
fn sections_have_their_own_page() {
    let mut e = doc(&["one", "two", "three"]);
    let old = e.doc.looks.page.clone();
    let wide = documents_core::doc::PageSetup { w: old.h, h: old.w, ..old.clone() };
    e.select(at(0, 1), at(0, 1));
    e.end_section();
    e.select(at(1, 1), at(1, 1));
    e.end_section();
    assert_eq!(e.section_of(2), 2);
    // Only the section in the middle turns.
    e.select(at(1, 0), at(1, 0));
    e.set_page(wide.clone(), false);
    assert_eq!(e.doc.section_pages(), [old.clone(), wide.clone(), old.clone()]);
    assert_eq!(e.page_here(), wide);
    // The last section turns, and the others keep their page.
    e.select(at(2, 0), at(2, 0));
    e.set_page(wide.clone(), false);
    assert_eq!(e.doc.section_pages(), [old.clone(), wide.clone(), wide.clone()]);
    e.set_page(old.clone(), true);
    assert_eq!(e.doc.section_pages(), [old.clone(), old.clone(), old.clone()]);
    e.undo();
    assert_eq!(e.doc.section_pages(), [old.clone(), wide.clone(), wide]);
    while e.undo() {}
    assert_eq!(e.doc.section_pages(), [old]);
    assert!(e.doc.sections.is_empty());
    // At the end of the document the new section gets an empty paragraph.
    e.select(at(2, 5), at(2, 5));
    e.end_section();
    assert_eq!((e.doc.paras.len(), e.doc.section_pages().len(), e.head.at.para), (4, 2, 3));
}

#[test]
fn a_paragraph_stands_on_the_side_that_was_asked_for() {
    let mut e = doc(&["One", "Two"]);
    e.select(at(0, 0), at(1, 1));
    e.set_side(2);
    assert_eq!((e.side(), e.doc.paras[0].align), (2, 2));
    // From the right, text at the right side is at the start of its lines.
    e.set_right_to_left(true);
    assert_eq!((e.is_right_to_left(), e.side()), (true, 0));
    e.set_side(2);
    assert_eq!((e.side(), e.doc.paras[0].align, e.doc.paras[1].align), (2, 0, 0));
    e.set_side(1);
    assert_eq!((e.side(), e.doc.paras[1].align), (1, 1));
    e.set_right_to_left(false);
    assert_eq!((e.is_right_to_left(), e.side()), (false, 1));
    while e.undo() {}
    assert_eq!((e.is_right_to_left(), e.side()), (false, 0));
}

#[test]
fn an_equation_is_one_thing_for_the_caret() {
    let mut e = doc(&["Area  here", ""]);
    e.select(at(0, 5), at(0, 5));
    e.insert_equation("\\frac{a}{b}+x^2");
    let text = e.doc.paras[0].text();
    let end = text.len() - " here".len();
    assert_eq!(e.head, at(0, end));
    // A spell check sees no words in it.
    assert_eq!(e.words_at(&at(0, 0).at).split_whitespace().collect::<Vec<_>>(), ["Area", "here"]);
    assert_eq!(e.words_at(&at(0, 0).at).len(), text.len());
    // Left and Right go over it, a click inside goes to an edge, and Backspace takes all of it.
    assert_eq!(e.step(at(0, end), false, false), at(0, 5));
    assert_eq!(e.step(at(0, 5), true, true), at(0, end));
    e.select(at(0, 6), at(0, 6));
    assert_eq!(e.head, at(0, 5));
    let (a, b, src) = e.equation().unwrap();
    assert_eq!((a, b), (at(0, 5), at(0, end)));
    // The same equation after a change by its source, and after a save.
    e.select(a, b);
    e.insert_equation(&src);
    assert_eq!(e.doc.paras[0].text(), text);
    let back = documents_core::doc::docx::read(&documents_core::doc::docx::write(&e.doc), false, true).unwrap();
    assert_eq!(back.paras[0].runs.iter().filter_map(|r| r.math.clone()).collect::<Vec<_>>(), e.doc.paras[0].runs.iter().filter_map(|r| r.math.clone()).collect::<Vec<_>>());
    e.select(at(0, end), at(0, end));
    e.erase(false, false);
    assert_eq!(e.doc.paras[0].text(), "Area  here");
    // Alone in a paragraph it is an equation of its own.
    e.select(at(1, 0), at(1, 0));
    e.insert_equation("x=1");
    assert!(e.doc.paras[1].runs[0].math.as_ref().unwrap().xml.starts_with("<m:oMathPara"));
}

/// A bulleted list and a numbered one of two styles keep the space between them in a saved .odt file, and the lines of one
/// list stay together also when one of them has a look of its own.
#[test]
fn the_space_between_two_lists_stays_in_an_odt_save() {
    use documents_core::edit::place::spaces;
    let read = |b: &[u8]| documents_core::doc::odt::read(b, false).unwrap();
    let gaps = |d: &documents_core::doc::Doc| -> Vec<(i32, i32)> {
        let from = d.paras.iter().position(|p| p.text() == "First bullet").unwrap();
        (from..from + 4)
            .map(|i| {
                let (a, b) = spaces(&d.paras, i, &d.looks.of(&d.paras[i]), &d.looks);
                (a.round() as i32, b.round() as i32)
            })
            .collect()
    };
    let d = read(include_bytes!("fixtures/corpus/report.odt"));
    let want = vec![(0, 0), (0, 10), (0, 0), (0, 10)];
    assert_eq!(gaps(&d), want);
    let mut once = read(&documents_core::doc::odt::write(&d));
    assert_eq!(gaps(&once), want);
    let i = once.paras.iter().position(|p| p.text() == "Second bullet").unwrap();
    once.paras[i].align = 1;
    assert_eq!(gaps(&read(&documents_core::doc::odt::write(&once))), want);
}
