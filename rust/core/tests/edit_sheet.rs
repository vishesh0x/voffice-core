//! Editing steps of workbooks: what a user does, and that Undo brings everything back.

use documents_core::edit::sheet::{typed, Paste, Range, SheetEdit};
use documents_core::file::workbook::Workbook;
use documents_core::sheet_analysis::Agg;
use documents_core::{Sheet, Validation};

fn edit(rows: &[&[&str]]) -> SheetEdit {
    let mut s = Sheet::named("Sheet1");
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            s.set(r as u32, c as u32, v);
        }
    }
    SheetEdit::new(Workbook::from_sheets(vec![s]))
}

fn raw(e: &SheetEdit, a: &str) -> String {
    let (r, c) = documents_core::parse_ref(a).unwrap();
    e.sheet().raw(r, c)
}

fn shown(e: &SheetEdit, a: &str) -> String {
    let (r, c) = documents_core::parse_ref(a).unwrap();
    e.wb.shown(e.wb.current, r, c)
}

fn sel(e: &mut SheetEdit, a: &str, b: &str) {
    e.select(documents_core::parse_ref(a).unwrap(), documents_core::parse_ref(b).unwrap());
}

/// Every cell with its text and format, of all sheets.
fn all(e: &SheetEdit) -> String {
    e.wb.book.sheets.iter().map(|s| format!("{} {:?} {:?} {:?} {:?} {:?}\n", s.name, s.entries(), s.fmt_entries(), s.merges, s.comments, s.filter)).collect()
}

#[test]
fn typed_text_becomes_numbers_dates_and_money() {
    for (t, raw, num) in [
        ("5%", "0.05", Some(2)),
        ("7.5 %", "0.075", Some(13)),
        ("₹1,20,000.50", "120000.5", Some(6)),
        ("-$12", "-12", Some(7)),
        ("1,234", "1234", Some(3)),
        ("1,234.50", "1234.5", Some(4)),
        ("24/12/2026", "46380", Some(5)),
        ("2026-12-24", "46380", Some(5)),
        ("24 Dec 2026", "46380", Some(5)),
        ("December 24, 2026", "46380", Some(5)),
        ("12/24/2026", "46380", Some(5)),
        ("6:00 pm", "0.75", Some(8)),
        ("18:00", "0.75", Some(8)),
        ("42", "42", None),
        ("hello", "hello", None),
        ("1,2", "1,2", None),
        ("31/02/2026", "31/02/2026", None),
        ("25:00", "1.0416666666666667", Some(16)),
        ("25:00:75", "25:00:75", None),
        ("5 pm", "0.7083333333333334", Some(8)),
        ("(5)", "-5", None),
        ("5-", "-5", None),
        ("-5", "-5", None),
        ("+5", "+5", None),
        ("($1,200)", "-1200", Some(7)),
        ("€12.50", "12.5", Some(16)),
        ("12.50 €", "12.5", Some(16)),
        ("1 1/2", "1.5", Some(16)),
        ("0 3/16", "0.1875", Some(10)),
        ("24/12/2026 18:00", "46380.75", Some(9)),
        ("2026-12-24T06:00", "46380.25", Some(9)),
        ("May 2026", "46143", Some(16)),
        ("12345-67890", "12345-67890", None),
        ("007", "007", None),
        ("=A1+1", "=A1+1", None),
        ("'5%", "'5%", None),
        ("may be 2026", "may be 2026", None),
        ("Room 5", "Room 5", None),
        ("5 A", "5 A", None),
    ] {
        assert_eq!(typed(t), (raw.to_string(), num), "{t}");
    }
}

#[test]
fn the_text_to_edit_makes_the_same_number_again() {
    let mut e = edit(&[&[""]]);
    for (t, shown_as, again) in [
        ("5.5%", "5.50%", "5.5%"),
        ("24/12/2026", "2026-12-24", "2026-12-24"),
        ("24/12/2026 18:30", "2026-12-24 18:30", "2026-12-24 18:30:00"),
        ("7:05 am", "07:05:00", "07:05:00"),
        ("26:30", "26:30:00", "26:30:00"),
        ("1 1/2", "1 1/2", "1.5"),
        ("€5", "€5.00", "5"),
    ] {
        e.clear();
        e.clear_formats();
        e.enter(t, Range::cell(0, 0));
        assert_eq!((shown(&e, "A1").as_str(), e.editable(0, 0).as_str()), (shown_as, again), "{t}");
        let was = raw(&e, "A1");
        e.enter(again, Range::cell(0, 0));
        assert_eq!((raw(&e, "A1"), shown(&e, "A1").as_str()), (was, shown_as));
    }
}

#[test]
fn entries_undo_and_redo() {
    let mut e = edit(&[&["1", "2"], &["3", "4"]]);
    let start = all(&e);
    e.enter("50%", Range::cell(0, 0));
    assert_eq!((shown(&e, "A1").as_str(), e.editable(0, 0).as_str()), ("50%", "50%"));
    sel(&mut e, "A3", "B3");
    e.enter("=A1+A2", e.range());
    assert_eq!((raw(&e, "A3").as_str(), raw(&e, "B3").as_str()), ("=A1+A2", "=B1+B2"));
    assert_eq!(shown(&e, "B3"), "6");
    let end = all(&e);
    let rev = e.revision();
    assert!(e.undo() && e.undo() && !e.undo());
    assert_eq!((all(&e), e.revision()), (start, 0));
    assert!(e.redo() && e.redo() && !e.redo());
    assert_eq!((all(&e), e.revision()), (end, rev));
}

#[test]
fn filling_makes_series_and_moves_formulas() {
    let mut e = edit(&[&["1", "Mon", "7", "=A1*2"], &["3", "", "", ""]]);
    sel(&mut e, "A1", "A2");
    e.fill_to((4, 0));
    assert_eq!((raw(&e, "A3"), raw(&e, "A5")), ("5".into(), "9".into()));
    assert_eq!(e.range(), Range { r1: 0, c1: 0, r2: 4, c2: 0 });
    sel(&mut e, "B1", "D1");
    e.fill_to((2, 3));
    assert_eq!((raw(&e, "B3").as_str(), raw(&e, "C3").as_str(), raw(&e, "D3").as_str()), ("Wed", "7", "=A3*2"));
    sel(&mut e, "F5", "F5");
    e.enter("24/12/2026", e.range());
    e.fill_to((2, 5));
    assert_eq!((shown(&e, "F4"), shown(&e, "F3")), (documents_core::numfmt::fmt_num(46379.0, 5), documents_core::numfmt::fmt_num(46378.0, 5)));
    assert_eq!(e.range(), Range { r1: 2, c1: 5, r2: 4, c2: 5 });
    sel(&mut e, "D1", "D3");
    e.fill(true);
    assert_eq!(raw(&e, "D2"), "=A2*2");
}

#[test]
fn the_corner_fills_down_and_to_the_side_in_one_step() {
    let mut e = edit(&[&["1", "2"], &["2", "4"]]);
    let start = all(&e);
    sel(&mut e, "A1", "B2");
    e.format(0, |f| f.bold = true);
    e.fill_to((3, 3));
    assert_eq!((raw(&e, "A4"), raw(&e, "B4"), raw(&e, "D1"), raw(&e, "D4")), ("4".into(), "8".into(), "4".into(), "16".into()));
    assert_eq!(e.range(), Range { r1: 0, c1: 0, r2: 3, c2: 3 });
    assert!(e.sheet().fmt_of(3, 3).bold);
    assert!(e.undo());
    assert_eq!(e.range(), Range { r1: 0, c1: 0, r2: 1, c2: 1 });
    assert!(e.undo());
    assert_eq!(all(&e), start);
    // A formula moves by both, and one word goes everywhere.
    let mut e = edit(&[&["1", ""], &["", "=A1+$A1"]]);
    sel(&mut e, "B2", "B2");
    e.fill_to((3, 3));
    assert_eq!((raw(&e, "D4").as_str(), raw(&e, "B4").as_str(), raw(&e, "D2").as_str()), ("=C3+$A3", "=A3+$A3", "=C1+$A1"));
    // Up and to the left.
    let mut e = edit(&[&["", "", ""], &["", "", ""], &["", "", "x"]]);
    sel(&mut e, "C3", "C3");
    e.fill_to((0, 0));
    assert_eq!((raw(&e, "A1").as_str(), raw(&e, "C1").as_str(), raw(&e, "A3").as_str()), ("x", "x", "x"));
    assert_eq!(e.range(), Range { r1: 0, c1: 0, r2: 2, c2: 2 });
    // Down and to the left.
    e.undo();
    e.fill_to((3, 1));
    assert_eq!((raw(&e, "B4").as_str(), raw(&e, "B2").as_str()), ("x", ""));
}

#[test]
fn copy_and_paste_keep_formulas_values_and_formats() {
    let mut e = edit(&[&["10", "=A1/4"], &["20", "=A2/4"]]);
    sel(&mut e, "B1", "B2");
    e.format(0, |f| f.bold = true);
    let c = e.copy(false);
    assert_eq!(c.text, "2.5\n5");
    sel(&mut e, "D4", "D4");
    let before = all(&e);
    e.paste(&c.text, Some(&c), Paste::Values);
    assert_eq!((raw(&e, "D4").as_str(), e.sheet().fmt_of(3, 3).bold), ("2.5", false));
    e.undo();
    assert_eq!(all(&e), before);
    e.paste(&c.text, Some(&c), Paste::All);
    assert_eq!((raw(&e, "D5").as_str(), e.sheet().fmt_of(4, 3).bold), ("=C5/4", true));
    sel(&mut e, "F1", "F1");
    e.paste(&c.text, Some(&c), Paste::Transposed);
    assert_eq!((e.range().name().as_str(), raw(&e, "G1").is_empty()), ("F1:G1", false));
    // One copied cell fills a whole selection.
    sel(&mut e, "A1", "A1");
    let c = e.copy(false);
    sel(&mut e, "H1", "I3");
    e.paste(&c.text, Some(&c), Paste::All);
    assert_eq!(raw(&e, "I3"), "10");
    // Text from another program never becomes a formula.
    sel(&mut e, "K1", "K1");
    e.paste("a\tb\r\n=1+1\t5%\r\n", Some(&c), Paste::All);
    assert_eq!((shown(&e, "L1").as_str(), shown(&e, "K2").as_str(), shown(&e, "L2").as_str()), ("b", "=1+1", "5%"));
}

#[test]
fn a_cut_moves_cells_and_the_formulas_that_read_them() {
    let mut e = edit(&[&["10", "=A1*2"], &["", "=SUM(A1:A2)"]]);
    sel(&mut e, "A1", "A1");
    let c = e.copy(true);
    sel(&mut e, "D5", "D5");
    e.paste(&c.text, Some(&c), Paste::All);
    assert_eq!((raw(&e, "A1").as_str(), raw(&e, "D5").as_str(), raw(&e, "B1").as_str(), raw(&e, "B2").as_str()), ("", "10", "=D5*2", "=SUM(A1:A2)"));
    assert!(e.undo());
    assert_eq!((raw(&e, "A1").as_str(), raw(&e, "B1").as_str()), ("10", "=A1*2"));
}

#[test]
fn structure_steps_undo() {
    let mut e = edit(&[&["Name", "Pay"], &["b", "2"], &["a", "3"], &["b", "2"], &["", "=SUM(B2:B4)"]]);
    let start = all(&e);
    sel(&mut e, "A2", "A3");
    e.insert_rows();
    assert_eq!((raw(&e, "B7").as_str(), shown(&e, "B7").as_str()), ("=SUM(B4:B6)", "7"));
    e.undo();
    assert_eq!(all(&e), start);
    sel(&mut e, "B1", "B1");
    e.delete_cols();
    assert_eq!(raw(&e, "B1"), "");
    e.undo();
    sel(&mut e, "A1", "B1");
    assert_eq!(e.merge_loses(), 1);
    e.merge();
    assert_eq!((raw(&e, "A1").as_str(), raw(&e, "B1").as_str(), e.sheet().merges.len()), ("Name", "", 1));
    assert_eq!(e.step((0, 0), 0, 1, false), (0, 2));
    e.undo();
    assert_eq!(all(&e), start);
}

#[test]
fn sort_filter_and_duplicates() {
    let mut e = edit(&[&["Name", "Pay", "Twice"], &["b", "2", "=B2*2"], &["a", "30", "=B3*2"], &["B", "2", "=B4*2"], &["", "", ""]]);
    sel(&mut e, "B3", "B3");
    let (g, head) = e.table();
    assert_eq!((g.name().as_str(), head), ("A1:C4", true));
    assert!(e.sort(g, head, 1, false));
    assert_eq!((raw(&e, "A2").as_str(), raw(&e, "C2").as_str(), shown(&e, "C2").as_str(), raw(&e, "A3").as_str()), ("a", "=B2*2", "60", "b"));
    assert_eq!(e.remove_duplicates(), 1);
    assert_eq!((raw(&e, "A4").as_str(), raw(&e, "A3").as_str()), ("", "b"));
    e.toggle_filter();
    assert_eq!(e.filter_values(0).iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    e.set_filter(0, Some(vec!["a".into()]));
    assert!(e.sheet().row_visible(1) && !e.sheet().row_visible(2));
    // A copy takes only the rows that show.
    sel(&mut e, "A1", "A3");
    assert_eq!(e.copy(false).text, "Name\na");
    e.set_filter(0, None);
    sel(&mut e, "A2", "A3");
    e.merge();
    assert!(!e.sort(Range { r1: 0, c1: 0, r2: 3, c2: 2 }, true, 0, true));
}

#[test]
fn entry_rules_refuse_and_list_choices() {
    let mut e = edit(&[&["x", "Yes"], &["", "No"]]);
    sel(&mut e, "A1", "A2");
    e.set_validation(Some(Validation { kind: 0, v1: "=$B$1:$B$2".into(), allow_blank: true, ..Default::default() }));
    let v = e.rule_at(1, 0).unwrap().clone();
    assert_eq!(e.choices(&v), ["Yes", "No"]);
    assert!(e.refused(1, 0, "Maybe").is_some() && e.refused(1, 0, "No").is_none() && e.refused(1, 1, "Maybe").is_none());
    e.set_validation(Some(Validation { kind: 1, op: 6, v1: "1".into(), v2: "10".into(), error: "1 to 10".into(), ..Default::default() }));
    assert_eq!((e.refused(0, 0, "11").as_deref(), e.refused(0, 0, "10")), (Some("1 to 10"), None));
}

#[test]
fn formats_borders_notes_and_decimals() {
    let mut e = edit(&[&["1234.5", "2"], &["3", "4"]]);
    let start = all(&e);
    e.number_format(4, None);
    e.decimals(true);
    assert_eq!(shown(&e, "A1"), "1,234.500");
    e.decimals(false);
    e.decimals(false);
    e.decimals(false);
    assert_eq!((shown(&e, "A1").as_str(), e.sheet().fmt_of(0, 0).num), ("1,235", 3));
    sel(&mut e, "A1", "B2");
    e.borders(2, 0);
    let b = |r, c| e.sheet().fmt_of(r, c).border.map(|b| b.style);
    assert_eq!((b(0, 0), b(1, 1)), ([1, 0, 1, 0], [0, 1, 0, 1]));
    e.set_note("Check this");
    assert_eq!(e.sheet().comments.len(), 1);
    // Changes of one control in a row are one step.
    let n = e.revision();
    e.format(9, |f| f.size = 30);
    e.format(9, |f| f.size = 40);
    e.undo();
    assert_eq!(e.revision(), n);
    while e.undo() {}
    assert_eq!(all(&e), start);
}

#[test]
fn moving_totals_find_and_pivot() {
    let mut e = edit(&[&["City", "Sum"], &["Indore", "5"], &["Pune", "7"], &["Indore", "1"]]);
    assert_eq!((e.step((0, 0), 1, 0, true), e.step((3, 0), 1, 0, true)), ((3, 0), (1_048_575, 0)));
    sel(&mut e, "B2", "B4");
    let t = e.totals();
    assert_eq!((t.0, t.1, t.2, t.3, t.4), (3, 3, 13.0, 1.0, 7.0));
    assert_eq!(e.auto_sum("SUM"), Some(((4, 1), "=SUM(B2:B4)".into())));
    sel(&mut e, "B5", "B5");
    assert_eq!(e.auto_sum("SUM"), Some(((4, 1), "=SUM(B2:B4)".into())));
    let hits = e.find("indore", false, true);
    assert_eq!(hits, [(0, 1, 0), (0, 3, 0)]);
    assert_eq!(e.replace(&[(1, 0), (3, 0)], "Indore", "Bhopal", true, true), 2);
    sel(&mut e, "A1", "A1");
    assert!(e.pivot(0, None, 1, Agg::Sum));
    assert_eq!((e.wb.book.sheets.len(), e.wb.current), (2, 1));
    assert_eq!((raw(&e, "A2").as_str(), raw(&e, "B2").as_str()), ("Bhopal", "6"));
    e.undo();
    assert_eq!((e.wb.book.sheets.len(), e.wb.current), (1, 0));
}

#[test]
fn a_summary_starts_with_a_column_of_numbers() {
    let mut e = edit(&[&["City", "Sum", "Day", "Note"], &["Indore", "5", "46000", "a"], &["Pune", "7", "46001", ""]]);
    e.select((1, 2), (2, 2));
    e.format(0, |f| f.num = 5);
    e.select((0, 0), (0, 0));
    assert_eq!(e.numbers_column(), 1);
    assert_eq!(edit(&[&["A", "B"], &["x", "y"]]).numbers_column(), 1);
}

#[test]
fn whole_columns_stay_quick_and_bounded() {
    let mut e = edit(&[&["1"], &["2"]]);
    e.select((0, 0), (1_048_575, 0));
    assert_eq!(e.range().name(), "A:A");
    e.format(0, |f| f.italic = true);
    e.clear();
    assert_eq!(raw(&e, "A2"), "");
    e.delete_rows();
    e.select((5, 5), (5, 16_383));
    e.enter("x", Range::cell(1_048_575, 16_383));
    assert_eq!(e.sheet().raw(1_048_575, 16_383), "x");
}

#[test]
fn a_printed_sheet_covers_every_cell_once() {
    use documents_core::sheet_grid::{Grid, View};
    use documents_core::sheet_print::paper;
    let mut e = edit(&[&["a"]]);
    (0..=120).for_each(|r| (0..=14).for_each(|c| _ = e.enter("z", Range::cell(r, c))));
    let p = paper(&e.wb.book, &[0], &mut |_, _, _| (0.0, 0.0));
    assert!(p.sheets[0].setup.landscape());
    let mut seen = std::collections::HashSet::new();
    for q in &p.parts {
        for r in q.r1..=q.r2 {
            for c in q.c1..=q.c2 {
                assert!(seen.insert((r, c)));
            }
        }
    }
    assert_eq!(seen.len(), 121 * 15);
    // The cell at the middle of a cell's box is that cell, also behind frozen parts and at a zoom.
    e.freeze(2, 1);
    let s = e.sheet();
    let g = Grid::plain(s);
    let v = View { x: 200.0, y: 900.0, w: 800.0, h: 600.0, zoom: 1.5, headers: true };
    for (r, c) in [(0, 0), (1, 5), (60, 0), (60, 9)] {
        let b = v.rect(&g, s, r, c, r, c);
        assert_eq!(v.cell_at(&g, s, b.0 + b.2 / 2.0, b.1 + b.3 / 2.0), (r, c));
    }
}

#[test]
fn a_cut_takes_the_hidden_rows_and_values_keep_their_digits() {
    let mut e = edit(&[&["1", "=1/3"], &["2", "5"], &["3", "6"]]);
    sel(&mut e, "A2", "A2");
    e.hide(true, true);
    sel(&mut e, "A1", "A3");
    let c = e.copy(true);
    sel(&mut e, "D1", "D1");
    e.paste(&c.text, Some(&c), Paste::All);
    assert_eq!(["D1", "D2", "D3"].map(|a| raw(&e, a)), ["1", "2", "3"]);
    // The digits that the cell does not show stay.
    sel(&mut e, "B1", "B1");
    e.number_format(1, None);
    let c = e.copy(false);
    sel(&mut e, "F1", "F1");
    e.paste(&c.text, Some(&c), Paste::Values);
    assert_eq!(raw(&e, "F1"), "0.3333333333333333");
    // A copied column is pasted once, also when its length goes into the sheet a whole number of times.
    sel(&mut e, "B3", "B3");
    e.enter("7", Range::cell(3, 1));
    sel(&mut e, "B1", "B1048576");
    let c = e.copy(false);
    sel(&mut e, "H1", "H1048576");
    e.paste(&c.text, Some(&c), Paste::All);
    assert_eq!((raw(&e, "H3").as_str(), raw(&e, "H4").as_str()), ("7", ""));
}

/// Another program gets the copied cells as a table with their looks, not only as text with tabs.
#[test]
fn copied_cells_are_a_table_for_other_programs() {
    let mut e = edit(&[&["Name", "Price"], &["Tea & milk", "12"]]);
    sel(&mut e, "A1", "B1");
    e.format(0, |f| (f.bold, f.fill) = (true, 0xFF20_7245));
    sel(&mut e, "A1", "B2");
    let html = e.copy(false).html().unwrap();
    let d = documents_core::docs::bridge::to_doc(&documents_core::docs::html::from_html(&html), None);
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(documents_core::core_more::table_plain(&t.rows), "Name\tPrice\nTea & milk\t12");
    assert!(html.contains("<b>Name</b>") && html.contains("text-align:right\">12"), "{html}");
    assert_eq!(t.shading, [((0, 0), 0xFF20_7245u32 as i32), ((0, 1), 0xFF20_7245u32 as i32)]);
    sel(&mut e, "A1", "A1");
    assert!(e.copy(false).html().is_none());
}

#[test]
fn a_filter_by_colour_and_columns_of_fixed_width() {
    let mut e = edit(&[&["Name", "Code"], &["a", "INX042abc"], &["b", "DE1"], &["c", "=1+1"]]);
    sel(&mut e, "A3", "A3");
    e.format(0, |f| f.fill = 0xFFFF_FF00);
    sel(&mut e, "A1", "A1");
    e.toggle_filter();
    assert_eq!(e.filter_colours(0), [(0, false, 2, false), (0xFFFF_FF00, false, 1, false)]);
    assert!(e.filter_colours(1).is_empty());
    e.set_filter_colour(0, 0xFFFF_FF00, false);
    assert!(!e.sheet().row_visible(1) && e.sheet().row_visible(2) && !e.sheet().row_visible(3));
    assert!(e.filter_colours(0)[1].3);
    e.undo();
    assert!(e.sheet().row_visible(1));
    sel(&mut e, "B2", "B4");
    e.split_column_widths(&[2, 4]);
    assert_eq!([raw(&e, "B2"), raw(&e, "C2"), raw(&e, "D2"), raw(&e, "B3"), raw(&e, "C3"), raw(&e, "B4")], ["IN", "X042", "abc", "DE", "1", "=1+1"]);
}
