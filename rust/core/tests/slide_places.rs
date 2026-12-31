//! The empty places of a layout, as a template file has them: nothing but a p:ph on the slide, all the rest in the layout.
//! They are found, show the words of the layout, take text, pictures and tables, and keep their role in the saved file.

use documents_core::edit::deck::{DeckEdit, TYPING};
use documents_core::file::deck::DeckFile;
use documents_core::slides::arrange::Rect;
use documents_core::slides::model::{read_entries, set_entry, write_entries, Deck, Entries, ImageInput, LineFmt, SlideM};

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

/// The start of a .png file, which has its size.
fn png(w: u32, h: u32) -> ImageInput {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(w.to_be_bytes().iter().chain(&h.to_be_bytes()).chain(&[8, 2, 0, 0, 0, 0, 0, 0, 0]));
    ImageInput { bytes: b, ext: "png".into(), w_px: w as i32, h_px: h as i32 }
}

/// A place of the layout: its p:ph, its box in EMU, its shape, the look of its text and its words.
fn place(id: u32, ph: &str, at: [i64; 4], shape: &str, look: &str, words: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Place {id}\"/><p:cNvSpPr/><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
         <a:prstGeom prst=\"{shape}\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr anchor=\"ctr\"/><a:lstStyle><a:lvl1pPr marL=\"0\" indent=\"0\" algn=\"ctr\"><a:buNone/>{look}</a:lvl1pPr></a:lstStyle>\
         <a:p><a:r><a:rPr/><a:t>{words}</a:t></a:r></a:p></p:txBody></p:sp>",
        at[0], at[1], at[2], at[3]
    )
}

fn tree(shapes: &str) -> String {
    format!("<p:cSld name=\"Lesson\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>")
}

fn empty(id: u32, ph: &str, body: bool) -> String {
    let body = if body { "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>" } else { "" };
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"P{id}\"/><p:cNvSpPr/><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr/>{body}</p:sp>")
}

/// A file with one slide that has only empty places, and one with a footer.
fn template() -> Entries {
    let deck = Deck { slides: vec![SlideM::default(), SlideM::default()], ..Default::default() };
    let mut e = read_entries(&documents_core::slides::pptx::write_deck(&deck)).unwrap();
    let look = |sz: u32, c: &str| format!("<a:defRPr sz=\"{sz}\" b=\"1\"><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></a:defRPr>");
    let layout = place(2, "type=\"title\" hasCustomPrompt=\"1\"", [1_000_000, 500_000, 6_000_000, 900_000], "rect", &look(4000, "112233"), "Topic of the lesson")
        + &place(3, "type=\"body\" idx=\"10\" sz=\"quarter\" hasCustomPrompt=\"1\"", [1_000_000, 2_000_000, 5_000_000, 3_000_000], "rect", &look(2400, "445566"), "Your name")
        + &place(4, "type=\"body\" idx=\"11\"", [7_000_000, 5_500_000, 4_000_000, 700_000], "rect", &look(1800, "445566"), "Click to edit")
        + &place(5, "type=\"pic\" idx=\"41\" hasCustomPrompt=\"1\"", [7_000_000, 500_000, 4_000_000, 2_000_000], "roundRect", "", "Face camera")
        + &place(6, "type=\"tbl\" idx=\"20\"", [7_000_000, 3_000_000, 4_000_000, 2_000_000], "rect", "", "Table")
        + &place(7, "type=\"ftr\" idx=\"50\"", [100_000, 6_400_000, 2_000_000, 300_000], "rect", &look(1200, "777777"), "DSA 3.2");
    let part = e.iter().map(|p| p.0.clone()).find(|n| n.starts_with("ppt/slideLayouts/slideLayout")).unwrap();
    set_entry(&mut e, &part, format!("<p:sldLayout {NS}>{}</p:sldLayout>", tree(&layout)).into_bytes());
    let slide = empty(2, "type=\"title\"", true)
        + &empty(3, "type=\"body\" idx=\"10\" sz=\"quarter\"", true)
        + &empty(4, "type=\"body\" idx=\"11\"", true)
        + &empty(5, "type=\"pic\" idx=\"41\"", false)
        + &empty(6, "type=\"tbl\" idx=\"20\"", false);
    set_entry(&mut e, "ppt/slides/slide1.xml", format!("<p:sld {NS}>{}</p:sld>", tree(&slide)).into_bytes());
    let foot = empty(2, "type=\"title\"", true) + &empty(3, "type=\"ftr\" idx=\"50\"", true).replace("<a:p/>", "<a:p><a:r><a:rPr/><a:t>DBMS 1.1</a:t></a:r></a:p>");
    set_entry(&mut e, "ppt/slides/slide2.xml", format!("<p:sld {NS}>{}</p:sld>", tree(&foot)).into_bytes());
    e
}

fn open() -> DeckEdit {
    DeckEdit::new(DeckFile::read(&write_entries(&template(), false), "pptx").unwrap())
}

fn saved(e: &mut DeckEdit) -> DeckEdit {
    DeckEdit::new(DeckFile::read(&e.file().write("a.pptx").unwrap(), "pptx").unwrap())
}

fn part(e: &mut DeckEdit, name: &str) -> String {
    let b = e.file().write("a.pptx").unwrap();
    String::from_utf8(read_entries(&b).unwrap().into_iter().find(|p| p.0 == name).unwrap().1).unwrap()
}

#[test]
fn empty_places_are_objects_with_the_words_of_the_layout() {
    let mut e = open();
    let ids: Vec<i32> = e.objects().iter().map(|o| o.id).collect();
    assert_eq!(ids, [2, 3, 4, 5, 6]);
    let seen: Vec<(Option<&str>, Option<&str>)> = e.this().shapes.iter().filter(|s| s.key.is_some()).map(|s| (s.place.as_deref(), s.prompt.as_deref())).collect();
    assert_eq!(seen, [(Some("title"), Some("Topic of the lesson")), (Some("body"), Some("Your name")), (Some("body"), None), (Some("pic"), Some("Face camera")), (Some("tbl"), None)]);
    // A click in the middle of each one finds it.
    assert_eq!([(0.3, 0.13), (0.3, 0.5), (0.7, 0.85), (0.7, 0.2), (0.7, 0.55)].map(|(x, y)| e.hit(x, y, 0.0)), [2, 3, 4, 5, 6].map(Some));
    // A picture of the slide, a show and a print have nothing of them.
    let mut f = DeckFile::read(&write_entries(&template(), false), "pptx").unwrap();
    f.editor().set_exact(false);
    assert!(f.deck().slides[0].shapes.iter().all(|s| s.key.is_none()));
}

#[test]
fn typed_text_looks_as_the_layout_says_and_stays_in_the_place() {
    let mut e = open();
    let layouts: Vec<_> = read_entries(&e.file().write("a.pptx").unwrap()).unwrap().into_iter().filter(|p| p.0.contains("slideLayout") || p.0.contains("slideMaster")).collect();
    assert!(e.start_text(3));
    for c in ["O", "n", "e"] {
        e.insert(c, TYPING);
    }
    e.enter();
    e.insert("Two", TYPING);
    let check = |e: &DeckEdit| {
        let s = e.this().shapes.iter().find(|s| s.key == Some(3)).unwrap();
        assert_eq!(s.lines.iter().map(|l| (l.words(), l.size_pt, l.bold, l.color, l.align)).collect::<Vec<_>>(), ["One", "Two"].map(|t| (t, 24.0, true, Some(0xFF44_5566u32 as i32), 1)));
        assert_eq!((s.place.as_deref(), s.prompt.as_deref(), s.anchor), (None, None, 1));
        assert!((s.x - 1_000_000.0 / 12_192_000.0).abs() < 1e-4);
    };
    check(&e);
    // The file has the words and nothing that the layout says already.
    let xml = part(&mut e, "ppt/slides/slide1.xml");
    assert!(xml.contains("<p:ph type=\"body\" idx=\"10\" sz=\"quarter\"/>") && xml.contains("One") && !xml.contains("sz=\"2400\"") && !xml.contains("Your name"), "{xml}");
    let mut s = saved(&mut e);
    check(&s);
    // Emptied again, it waits again.
    s.start_text(3);
    s.select_all_text();
    s.erase(false, false);
    assert_eq!(s.this().shapes.iter().find(|s| s.key == Some(3)).unwrap().prompt.as_deref(), Some("Your name"));
    let after: Vec<_> = read_entries(&s.file().write("a.pptx").unwrap()).unwrap().into_iter().filter(|p| p.0.contains("slideLayout") || p.0.contains("slideMaster")).collect();
    assert_eq!(layouts, after);
    while e.undo() {}
    assert_eq!(e.this().shapes.iter().filter(|s| s.place.is_some()).count(), 5);
}

#[test]
fn an_empty_place_moves_and_goes_away() {
    let mut e = open();
    e.select(Some(2), false);
    e.put(0, &[(2, Rect::new(0.1, 0.2, 0.3, 0.1))]);
    let o = e.object(2).unwrap();
    assert!((o.x - 0.1).abs() < 1e-3 && (o.w - 0.3).abs() < 1e-3);
    e.format(0, &LineFmt { size_pt: Some(12.0), ..Default::default() });
    e.start_text(2);
    e.insert("Small", TYPING);
    assert_eq!(e.lines()[0].size_pt, 12.0);
    e.select(Some(4), false);
    e.delete_objects();
    assert_eq!(e.objects().len(), 4);
}

#[test]
fn pictures_and_tables_go_into_their_places() {
    let mut e = open();
    // Nothing is selected: the first place for a picture takes it. The box is 2 to 1, the picture 1 to 1.
    let id = e.add_picture(&png(200, 200));
    assert_eq!((id, e.selected.clone()), (Some(5), vec![5]));
    let check = |e: &mut DeckEdit| {
        let s = e.this().shapes.iter().find(|s| s.key == Some(5)).unwrap().clone();
        assert!(s.image.is_some() && s.place.is_none());
        assert_eq!(s.geom, "roundRect", "the outline of the layout");
        let c = s.crop.unwrap();
        assert!((c.top - 0.25).abs() < 0.01 && (c.bottom - 0.25).abs() < 0.01 && c.left < 0.01, "{c:?}");
        let o = e.object(5).unwrap();
        assert!((o.x - 7_000_000.0 / 12_192_000.0).abs() < 1e-3 && (o.h - 2_000_000.0 / 6_858_000.0).abs() < 1e-3, "{o:?}");
    };
    check(&mut e);
    e.select(Some(6), false);
    let t = e.add_table(3, 2).unwrap();
    assert_eq!(t, 6);
    let o = e.object(6).unwrap();
    assert!((o.x - 7_000_000.0 / 12_192_000.0).abs() < 1e-3 && (o.w - 4_000_000.0 / 12_192_000.0).abs() < 1e-3, "{o:?}");
    let g = e.this().shapes.iter().find(|s| s.key == Some(6)).unwrap().grid.clone().unwrap();
    assert!((g.cols.iter().sum::<f32>() - 4_000_000.0 / 12_700.0).abs() < 1.0, "the columns fill the place: {:?}", g.cols);
    let xml = part(&mut e, "ppt/slides/slide1.xml");
    assert!(xml.contains("type=\"pic\"") && xml.contains("type=\"tbl\"") && xml.matches("<p:sp>").count() == 3, "{xml}");
    let mut s = saved(&mut e);
    check(&mut s);
    // With a text box selected, a picture is a new object.
    s.select(Some(2), false);
    assert!(s.add_picture(&png(20, 20)).unwrap() > 6);
    e.undo();
    e.undo();
    assert_eq!(e.this().shapes.iter().filter(|s| s.place.is_some()).count(), 5);
}

#[test]
fn a_table_changes_its_columns_with_its_frame() {
    let mut e = open();
    e.go(1);
    let id = e.add_table(2, 2).unwrap();
    let o = e.object(id).unwrap();
    e.put(0, &[(id, Rect::new(o.x, o.y, o.w / 2.0, o.h * 2.0))]);
    let size = |e: &DeckEdit| {
        let g = e.this().shapes.iter().find(|s| s.key == Some(id)).unwrap().grid.clone().unwrap();
        (g.cols.iter().sum::<f32>() / 960.0, g.rows.iter().sum::<f32>() / 540.0)
    };
    assert!((size(&e).0 - o.w / 2.0).abs() < 1e-3 && (size(&e).1 - o.h * 2.0).abs() < 1e-3, "{:?} {o:?}", size(&e));
}

#[test]
fn the_plain_button_takes_the_layout_of_the_slide_before() {
    let mut e = open();
    let own = e.own_layouts();
    let at = |e: &mut DeckEdit| {
        let i = e.slide() as i32;
        e.file().editor().layout_for_next(i).and_then(|p| own.iter().position(|l| l.part == p))
    };
    // The first slide has the first layout: it is the cover, so the next slide is one for a title and a text.
    let next = at(&mut e).unwrap();
    let kinds: Vec<&str> = own[next].boxes.iter().map(|b| b.0.as_str()).collect();
    assert!(kinds.contains(&"title") && kinds.contains(&"body"), "{own:?}");
    e.go(1);
    e.add_next_slide();
    assert_eq!((e.deck().slides.len(), e.slide()), (3, 2));
    let places: Vec<String> = e.this().shapes.iter().filter_map(|s| s.place.clone()).collect();
    assert_eq!(places, ["title", "body", "body", "pic", "tbl"]);
    assert!(e.undo());
    assert_eq!(e.deck().slides.len(), 2);
}

#[test]
fn slides_come_from_the_layouts_of_the_file() {
    let mut e = open();
    let own = e.own_layouts();
    let l = own.iter().find(|l| l.name == "Lesson").unwrap().clone();
    assert_eq!(l.boxes.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["title", "body", "body", "pic", "tbl"]);
    e.go(1);
    e.add_slide_of(&l.part);
    assert_eq!((e.deck().slides.len(), e.slide()), (3, 2));
    let seen = |e: &DeckEdit| e.this().shapes.iter().filter(|s| s.key.is_some()).map(|s| (s.place.clone().unwrap_or_default(), s.lines.first().map_or(String::new(), |l| l.text.clone()))).collect::<Vec<_>>();
    let new = seen(&e);
    assert_eq!(new.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["title", "body", "body", "pic", "tbl", ""]);
    assert_eq!(new[5].1, "DBMS 1.1", "the footer goes on");
    let mut s = saved(&mut e);
    s.go(2);
    assert_eq!(seen(&s), new);
    // Another layout: words stay, empty places that it does not have go.
    let blank = own.iter().find(|l| l.name != "Lesson").cloned();
    s.go(0);
    s.start_text(3);
    s.insert("Kept", TYPING);
    if let Some(b) = blank {
        s.set_layout_of(&b.part);
        assert!(s.slide_words(0).contains(&"Kept".to_string()));
    }
    s.set_layout_of(&l.part);
    assert!(s.slide_words(0).contains(&"Kept".to_string()));
    let at = |s: &DeckEdit| s.this().shapes.iter().filter(|s| s.key.is_some()).filter_map(|s| s.place.clone()).collect::<Vec<_>>();
    let mut p = at(&s);
    p.sort();
    assert_eq!(p, ["body", "pic", "tbl", "title"]);
}

/// Files from Google Slides have shapes whose only text is an empty run. The end of the paragraph says how it looks, as in
/// PowerPoint, and only without that the run does. The first letter takes that look, and it stays when the letter goes away.
#[test]
fn the_first_letter_takes_the_look_of_the_empty_paragraph() {
    let look = |tag: &str, sz: u32, font: &str| format!("<a:{tag} sz=\"{sz}\"><a:latin typeface=\"{font}\"/></a:{tag}>");
    let run = |look: &str| format!("<a:r>{look}<a:t></a:t></a:r>");
    for (words, want) in [
        (run("") + &look("endParaRPr", 2000, "Georgia"), (20.0, "Georgia")),
        (run(&look("rPr", 1400, "Arial")) + &look("endParaRPr", 2000, "Georgia"), (20.0, "Georgia")),
        (run(&look("rPr", 1400, "Arial")), (14.0, "Arial")),
        (look("endParaRPr", 2000, "Georgia"), (20.0, "Georgia")),
    ] {
        let mut p = template();
        let shape = place(2, "", [1_000_000, 1_000_000, 2_000_000, 900_000], "ellipse", "", "").replace("<p:ph />", "").replace("<a:r><a:rPr/><a:t></a:t></a:r>", &words);
        assert!(shape.contains(&words) && !shape.contains("p:ph"));
        set_entry(&mut p, "ppt/slides/slide1.xml", format!("<p:sld {NS}>{}</p:sld>", tree(&shape)).into_bytes());
        let mut e = DeckEdit::new(DeckFile::read(&write_entries(&p, false), "pptx").unwrap());
        assert!(e.start_text(2));
        let look = |e: &DeckEdit| (e.this().shapes[0].lines[0].size_pt, e.this().shapes[0].lines[0].font.clone().unwrap_or_default());
        assert_eq!(look(&e), (want.0, want.1.to_string()), "{words}");
        e.insert("x", TYPING);
        assert_eq!(look(&e), (want.0, want.1.to_string()), "typed in {words}");
        e.select_all_text();
        e.erase(false, false);
        assert_eq!(look(&e), (want.0, want.1.to_string()), "emptied {words}");
    }
}
