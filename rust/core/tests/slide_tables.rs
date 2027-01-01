//! Tables and text boxes on a slide: a cell opens, takes text and a look like any other text of the slide, the rows are as high
//! as their text needs, and a text box grows with its text.

use documents_core::edit::deck::{DeckEdit, TYPING};
use documents_core::file::deck::DeckFile;
use documents_core::slides::model::{read_entries, LineFmt, SCell, SShape, STable};
use documents_core::slides::textbox;

fn blank(kind: &str) -> DeckEdit {
    let f = DeckFile::template("blank").unwrap();
    let mut e = DeckEdit::new(f);
    if kind == "odp" {
        e = DeckEdit::new(DeckFile::read(&e.file().write("a.odp").unwrap(), "odp").unwrap());
    }
    e
}

fn saved(e: &mut DeckEdit, kind: &str) -> DeckEdit {
    DeckEdit::new(DeckFile::read(&e.file().write(&format!("a.{kind}")).unwrap(), kind).unwrap())
}

fn table(e: &DeckEdit) -> (usize, &SShape) {
    e.this().shapes.iter().enumerate().find(|(_, s)| s.grid.is_some()).expect("a table")
}
fn words(e: &DeckEdit) -> Vec<Vec<String>> {
    table(e).1.table.clone().unwrap()
}
fn cell(e: &DeckEdit, r: usize, c: usize) -> SCell {
    table(e).1.grid.as_ref().unwrap().cells[r][c].clone()
}

#[test]
fn a_cell_takes_text_and_a_look() {
    for kind in ["pptx", "odp"] {
        let mut e = blank(kind);
        let id = e.add_table(3, 2).unwrap();
        assert!(e.start_cell(id, 1, 1), "{kind}");
        e.insert("Rows", TYPING);
        e.enter();
        e.insert("and more", TYPING);
        assert_eq!(words(&e)[1][1], "Rows\nand more", "{kind}");
        assert_eq!(e.lines().len(), 2, "{kind}: each paragraph is a line");
        // A look for one word only, and the other cells stay.
        e.set_caret((1, 0), (1, 3));
        e.format(0, &LineFmt { bold: Some(true), ..Default::default() });
        let l = &cell(&e, 1, 1).lines;
        assert!(!l[0].bold && l[1].runs[0].bold && !l[1].runs[1].bold, "{kind}: {l:?}");
        assert!(words(&e).iter().flatten().filter(|w| !w.is_empty()).count() == 1, "{kind}");
        // The next cell, over the end of the row, and not past the last one.
        assert!(e.next_cell(true), "{kind}");
        assert_eq!(e.text.unwrap().cell, Some((2, 0)));
        e.insert("Last", TYPING);
        assert!(e.next_cell(true) && !e.next_cell(true));
        assert!(e.next_cell(false));
        assert_eq!(e.text.unwrap().cell, Some((2, 0)));
        // In the saved file too.
        let b = saved(&mut e, kind);
        assert_eq!(words(&b), [["", ""], ["", "Rows\nand more"], ["Last", ""]], "{kind}");
        assert!(cell(&b, 1, 1).lines[1].runs[0].bold, "{kind}");
        // Undo brings back the empty cell.
        while !words(&e).iter().flatten().all(String::is_empty) {
            assert!(e.undo(), "{kind}");
        }
    }
}

#[test]
fn cells_that_the_file_writes_once_for_many_open_one_by_one() {
    // LibreOffice can write equal cells and rows once with a count, and an empty cell without a paragraph.
    let mut e = blank("odp");
    e.add_table(3, 3).unwrap();
    let mut parts = read_entries(&e.file().write("a.odp").unwrap()).unwrap();
    let xml = String::from_utf8(parts.iter().find(|p| p.0 == "content.xml").unwrap().1.clone()).unwrap();
    let (a, b) = (xml.find("<table:table-row").unwrap(), xml.rfind("</table:table-row>").unwrap());
    let xml = format!("{}<table:table-row table:number-rows-repeated=\"3\"><table:table-cell table:number-columns-repeated=\"3\"/>{}", &xml[..a], &xml[b..]);
    documents_core::slides::model::set_entry(&mut parts, "content.xml", xml.into_bytes());
    let mut e = DeckEdit::new(DeckFile::read(&documents_core::slides::model::write_entries(&parts, true), "odp").unwrap());
    let id = e.objects().iter().find(|o| o.kind == "table").unwrap().id;
    assert!(e.start_cell(id, 1, 2));
    e.insert("here", TYPING);
    assert_eq!(words(&e), [["", "", ""], ["", "", "here"], ["", "", ""]]);
    assert_eq!(words(&saved(&mut e, "odp")), [["", "", ""], ["", "", "here"], ["", "", ""]]);
}

#[test]
fn a_merged_cell_opens_and_a_covered_one_does_not() {
    for kind in ["pptx", "odp"] {
        let mut e = blank(kind);
        let id = e.add_table(3, 3).unwrap();
        e.step(0, documents_core::edit::deck::Touch::Slide, |d, i| assert!(d.merge_table_cells(i as i32, id, 0, 0, 1, 1)));
        assert!(!e.start_cell(id, 1, 1), "{kind}");
        assert!(!e.start_cell(id, 9, 0), "{kind}");
        assert!(e.start_cell(id, 0, 0), "{kind}");
        e.insert("big", TYPING);
        assert_eq!(words(&e)[0][0], "big");
        // The next one is the first cell beside the merged one.
        assert!(e.next_cell(true));
        assert_eq!(e.text.unwrap().cell, Some((0, 2)), "{kind}");
        assert!(e.next_cell(true));
        assert_eq!(e.text.unwrap().cell, Some((1, 2)), "{kind}");
    }
}

fn grid(rows: &[f32], cols: &[f32], rtl: bool, spans: &[(usize, usize, (usize, usize))]) -> STable {
    let mut cells = vec![vec![SCell { span: (1, 1), ..Default::default() }; cols.len()]; rows.len()];
    for &(r, c, (w, h)) in spans {
        for row in cells.iter_mut().skip(r).take(h) {
            for x in row.iter_mut().skip(c).take(w) {
                x.span = (0, 0);
            }
        }
        cells[r][c].span = (w, h);
    }
    STable { cols: cols.to_vec(), rows: rows.to_vec(), cells, rtl, back: None }
}

#[test]
fn rows_are_as_high_as_their_text_needs() {
    let t = grid(&[20.0, 20.0, 20.0], &[50.0, 100.0], false, &[(0, 0, (1, 2))]);
    assert_eq!(t.heights(|_, _| 10.0), [20.0, 20.0, 20.0]);
    assert_eq!(t.heights(|r, c| if (r, c) == (2, 1) { 55.0 } else { 0.0 }), [20.0, 20.0, 55.0]);
    // A cell over two rows needs more than both have: the last one of them grows.
    assert_eq!(t.heights(|r, c| if (r, c) == (0, 0) { 70.0 } else { 0.0 }), [20.0, 50.0, 20.0]);
    assert_eq!(t.heights(|r, c| [[70.0, 30.0], [999.0, 45.0], [0.0, f32::NAN]][r][c]), [30.0, 45.0, 20.0]);
}

#[test]
fn a_point_finds_its_cell() {
    let t = grid(&[20.0, 20.0], &[50.0, 100.0, 30.0], false, &[(0, 1, (2, 1))]);
    let h = [20.0, 40.0];
    assert_eq!(t.cell_at(&h, 10.0, 5.0), Some((0, 0)));
    assert_eq!(t.cell_at(&h, 170.0, 5.0), Some((0, 1)), "the merged cell");
    assert_eq!(t.cell_at(&h, 170.0, 59.0), Some((1, 2)));
    assert_eq!(t.cell_at(&h, 181.0, 5.0), None);
    assert_eq!(t.cell_at(&h, -1.0, 5.0), None);
    assert_eq!(t.cell_box(&h, 0, 1), [50.0, 0.0, 130.0, 20.0]);
    assert_eq!(t.cell_box(&h, 1, 2), [150.0, 20.0, 30.0, 40.0]);
    // From right to left the first column is at the right.
    let t = grid(&[20.0, 20.0], &[50.0, 100.0, 30.0], true, &[(0, 1, (2, 1))]);
    assert_eq!(t.cell_box(&h, 0, 0), [130.0, 0.0, 50.0, 20.0]);
    assert_eq!(t.cell_box(&h, 0, 1), [0.0, 0.0, 130.0, 20.0]);
    assert_eq!(t.cell_at(&h, 10.0, 5.0), Some((0, 1)));
    assert_eq!(t.cell_at(&h, 10.0, 25.0), Some((1, 2)));
}

/// The box of the object, in points.
fn box_of(e: &mut DeckEdit, id: i32) -> [f32; 4] {
    let (w, h) = (e.deck().w_pt, e.deck().h_pt);
    let o = e.object(id).unwrap();
    [o.x * w, o.y * h, o.w * w, o.h * h]
}
fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.2)
}

#[test]
fn a_text_box_grows_with_its_text() {
    for kind in ["pptx", "odp"] {
        let mut e = blank(kind);
        let id = e.add_text_box(None).unwrap();
        let shape = e.text.unwrap().shape;
        assert_eq!(e.this().shapes[shape].text_fit, 2, "{kind}: a new text box is one that grows");
        let [x, y, w, h] = box_of(&mut e, id);
        // The text was 40 high and is 40 + h now: the box holds it, and its top stays.
        let full = h + 40.0;
        assert!(e.fit_text((w, 40.0), (w, full)), "{kind}");
        assert!(near(box_of(&mut e, id), [x, y, w, h + h]) || near(box_of(&mut e, id), [x, y, w, full]), "{kind}: {:?}", box_of(&mut e, id));
        let grown = box_of(&mut e, id)[3];
        // One line less: the box is smaller again. The same height changes nothing.
        assert!(e.fit_text((w, full), (w, full - 30.0)));
        assert!((box_of(&mut e, id)[3] - (grown - 30.0)).abs() < 0.2, "{kind}");
        assert!(!e.fit_text((w, 20.0), (w, 20.0)));
        let b = saved(&mut e, kind);
        assert_eq!(b.this().shapes.iter().filter(|s| s.text_fit == 2).count(), 1, "{kind}");
    }
}

#[test]
fn a_box_with_a_fixed_size_stays() {
    let mut e = blank("pptx");
    let id = e.add_shape("rect", 0xFF11_2233, None).unwrap();
    assert!(e.start_text(id));
    let b = box_of(&mut e, id);
    assert!(!e.fit_text((100.0, 20.0), (100.0, 900.0)));
    assert!(near(b, box_of(&mut e, id)));
}

#[test]
fn a_box_grows_to_the_side_that_its_text_starts_from() {
    // (the place of the text, the turn of the box, the box after 20 points more): the box was 100, 100, 200, 40.
    let grow = |anchor: i32, turn: f32| textbox::grown([100.0, 100.0, 200.0, 40.0], anchor, 0, true, turn, (200.0, 40.0), (200.0, 60.0));
    assert!(near(grow(0, 0.0), [100.0, 100.0, 200.0, 60.0]));
    assert!(near(grow(1, 0.0), [100.0, 90.0, 200.0, 60.0]));
    assert!(near(grow(2, 0.0), [100.0, 80.0, 200.0, 60.0]));
    // A box on its head: its top is below on the slide, and stays there.
    assert!(near(grow(0, 180.0), [100.0, 80.0, 200.0, 60.0]));
    // On its side: the middle goes 10 points to the left, where the bottom of the box is.
    assert!(near(grow(0, 90.0), [90.0, 90.0, 200.0, 60.0]));
    // A box whose text does not wrap has the width of its text too, to the side that the lines do not start at.
    let wide = |align: i32| textbox::grown([100.0, 100.0, 50.0, 40.0], 0, align, false, 0.0, (50.0, 40.0), (80.0, 40.0));
    assert!(near(wide(0), [100.0, 100.0, 80.0, 40.0]));
    assert!(near(wide(1), [85.0, 100.0, 80.0, 40.0]));
    assert!(near(wide(2), [70.0, 100.0, 80.0, 40.0]));
    // A box that was larger than its text keeps the room, and one that was too small holds all of it now.
    assert!(near(textbox::grown([0.0, 0.0, 200.0, 100.0], 0, 0, true, 0.0, (200.0, 40.0), (200.0, 60.0)), [0.0, 0.0, 200.0, 120.0]));
    assert!(near(textbox::grown([0.0, 0.0, 200.0, 30.0], 0, 0, true, 0.0, (200.0, 60.0), (200.0, 80.0)), [0.0, 0.0, 200.0, 80.0]));
}

#[test]
fn the_frame_of_a_table_holds_its_rows() {
    for kind in ["pptx", "odp"] {
        let mut e = blank(kind);
        let id = e.add_table(2, 2).unwrap();
        let [x, y, w, h] = box_of(&mut e, id);
        let rows = table(&e).1.grid.as_ref().unwrap().rows.clone();
        assert!(e.start_cell(id, 1, 0));
        assert!(e.fit_rows(&[rows[0], rows[1] + 30.0]), "{kind}");
        assert!(near(box_of(&mut e, id), [x, y, w, h + 30.0]), "{kind}: {:?}", box_of(&mut e, id));
        assert!(!e.fit_rows(&[rows[0], rows[1] + 30.0]), "{kind}: nothing more to do");
        assert_eq!(table(&e).1.grid.as_ref().unwrap().rows.len(), 2);
        assert!((table(&e).1.grid.as_ref().unwrap().rows[0] - rows[0]).abs() < 0.1, "{kind}: the other row stays");
    }
}
