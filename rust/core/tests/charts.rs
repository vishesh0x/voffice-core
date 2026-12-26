//! Charts of a workbook: what the file says about them stays after a save.

use documents_core::charts::KeptChart;
use documents_core::edit::sheet::SheetEdit;
use documents_core::file::workbook::Workbook;
use documents_core::platform_logic::{zip_read, zip_write};
use documents_core::{Book, ChartSpec, Place, Sheet};

const NS: &str = "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";

fn sheet(name: &str, rows: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::named(name);
    for (r, (a, b)) in rows.iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    s
}

fn at(row: u32, col: u32) -> Place {
    Place { row, col, dx: 9525, dy: 19050, cx: 3_000_000, cy: 2_000_000 }
}

fn parts(b: &Book) -> documents_core::xlsx::Workbook {
    documents_core::xlsx::Workbook { sheets: b.sheets.clone() }
}

fn open(file: &[u8]) -> Book {
    Workbook::from_sheets(documents_core::xlsx::read(file).unwrap().sheets).book
}

fn save(b: &Book) -> Vec<u8> {
    documents_core::xlsx::write(&parts(b)).unwrap()
}

/// The workbook with another text for one of its charts.
fn with_chart(file: &[u8], n: usize, xml: &str) -> Book {
    let name = format!("xl/charts/chart{n}.xml");
    let (names, datas): (Vec<String>, Vec<Vec<u8>>) = zip_read(file).unwrap().into_iter().map(|(k, v)| if k == name { (k, xml.as_bytes().to_vec()) } else { (k, v) }).unzip();
    open(&zip_write(&names, &datas).unwrap().0)
}

fn chart_text(file: &[u8], n: usize) -> String {
    let name = format!("xl/charts/chart{n}.xml");
    String::from_utf8(zip_read(file).unwrap().into_iter().find(|e| e.0 == name).unwrap().1).unwrap()
}

fn stacked(cells: &str, names: &str) -> String {
    format!(
        "<c:chartSpace {NS}><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:rPr b=\"1\"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:autoTitleDeleted val=\"0\"/><c:plotArea><c:barChart><c:barDir val=\"col\"/><c:grouping val=\"percentStacked\"/>\
<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:strRef><c:f>{names}!$B$1</c:f></c:strRef></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill></c:spPr>\
<c:cat><c:strRef><c:f>{names}!$A$2:$A$4</c:f><c:strCache><c:ptCount val=\"1\"/></c:strCache></c:strRef></c:cat>\
<c:val><c:numRef><c:f>{cells}</c:f><c:numCache><c:formatCode>0.00</c:formatCode><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>77</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>\
<c:overlap val=\"100\"/></c:barChart></c:plotArea></c:chart></c:chartSpace>"
    )
}

/// A book with a table on "My data" and one chart: with cells of its own sheet, or of the other one.
fn book(own: bool) -> Book {
    let mut b = Book::new(false);
    b.put(0, sheet("My data", &[("Item", "Qty"), ("Pear", "5"), ("Fig", "7"), ("Kiwi", "=B2+B3")]));
    b.put(1, sheet("Charts", &[("x", "y")]));
    let k = if own { 0 } else { 1 };
    b.sheets[k].charts.push(ChartSpec { r2: 3, c2: 1, header: true, place: Some(at(6, 3)), ..Default::default() });
    with_chart(&save(&b), 1, &stacked("'My data'!$B$2:$B$4", "'My data'"))
}

#[test]
fn a_new_chart_has_a_place_colours_and_values() {
    for kind in 0..=5 {
        let mut b = Book::new(false);
        b.put(0, sheet("My data", &[("Item", "Qty"), ("Pear", "5"), ("Fig", "7"), ("Kiwi", "=B2+B3")]));
        let c = ChartSpec { kind, r2: 3, c2: 1, header: true, title: "A & B".into(), place: Some(at(6, 3)), colors: vec![0xFF00_1122], ..Default::default() };
        b.sheets[0].charts.push(c.clone());
        let file = save(&b);
        let t = chart_text(&file, 1);
        assert!(t.contains("<c:v>12</c:v>") && t.contains("<c:v>Kiwi</c:v>") && t.contains("001122"), "{kind}: {t}");
        let back = open(&file);
        let got = &back.sheets[0].charts[0];
        assert_eq!((got.kind, got.r1, got.c1, got.r2, got.c2, got.header, got.title.as_str()), (kind, 0, 0, 3, 1, true, "A & B"));
        assert_eq!(got.place, c.place);
        assert_eq!(got.colors[0], 0xFF00_1122, "{kind}");
    }
}

#[test]
fn a_chart_of_the_file_keeps_its_look() {
    let b = book(true);
    let c = &b.sheets[0].charts[0];
    assert_eq!((c.place, c.colors.clone(), c.title.as_str(), c.stack), (Some(at(6, 3)), vec![0xFF12_3456], "Sales", 2));
    let t = chart_text(&save(&b), 1);
    assert!(t.contains("percentStacked") && t.contains("overlap") && t.contains("<c:formatCode>0.00</c:formatCode><c:ptCount val=\"3\"/>"), "{t}");
    // The stored values are those of the cells now, not the old ones.
    assert!(t.contains("<c:v>12</c:v>") && !t.contains("<c:v>77</c:v>"), "{t}");
}

#[test]
fn a_chart_follows_its_cells() {
    for own in [true, false] {
        let mut e = SheetEdit::new(Workbook { book: book(own), current: 0, fonts: Default::default(), form: None });
        let k = usize::from(!own);
        // Another name for the sheet, and a row above and inside the table.
        assert!(e.wb.rename_sheet(0, "Fruit"));
        e.wb.book.insert_row(0, 0);
        e.wb.book.insert_row(0, 3);
        e.wb.book.set_cells(0, [(3, 0, "Lime".into()), (3, 1, "40".into())]);
        let file = save(&e.wb.book);
        let t = chart_text(&file, 1);
        assert!(t.contains("Fruit!$B$3:$B$6") && t.contains("Fruit!$B$2") && t.contains("<c:v>40</c:v>") && t.contains("percentStacked"), "{own}: {t}");
        let back = open(&file);
        assert_eq!(back.sheets[k].chart_count(), 1);
        // The place moves with the rows of its own sheet only.
        let place = if own { back.sheets[0].charts[0].place.unwrap() } else { back.sheets[1].kept_charts[0].place };
        assert_eq!(place, at(if own { 8 } else { 6 }, 3));
    }
}

#[test]
fn a_chart_with_cells_of_another_sheet_shows_them() {
    let b = book(false);
    assert!(b.sheets[1].charts.is_empty());
    let k: &KeptChart = &b.sheets[1].kept_charts[0];
    let d = k.data(&b.sheets, 1);
    assert_eq!((k.kind, k.title.as_str()), (Some(0), "Sales"));
    assert_eq!(d.categories, ["Pear", "Fig", "Kiwi"]);
    assert_eq!(d.series, [("Qty".to_string(), vec![5.0, 7.0, 12.0])]);
}

#[test]
fn a_chart_that_is_not_drawn_stays() {
    let t = stacked("'My data'!$B$2:$B$4", "'My data'").replace("barChart", "scatterChart").replace("c:cat>", "c:xVal>").replace("c:val>", "c:yVal>");
    let b = with_chart(&save(&book(true)), 1, &t);
    assert_eq!((b.sheets[0].charts.len(), b.sheets[0].kept_charts[0].kind), (0, None));
    let out = chart_text(&save(&b), 1);
    assert!(out.contains("scatterChart") && out.contains("<c:v>12</c:v>"), "{out}");
}

#[test]
fn title_place_and_delete_are_steps() {
    let mut e = SheetEdit::new(Workbook { book: book(true), current: 0, fonts: Default::default(), form: None });
    let first = e.sheet().charts.clone();
    e.title_chart(0, "Fruit & co");
    let t = chart_text(&save(&e.wb.book), 1);
    assert!(t.contains("<a:t>Fruit &amp; co</a:t>") && t.contains("<a:rPr b=\"1\"/>") && t.contains("percentStacked"), "{t}");
    e.title_chart(0, "");
    let t = chart_text(&save(&e.wb.book), 1);
    assert!(!t.contains("<c:title>") && t.contains("autoTitleDeleted val=\"1\"") && t.contains("percentStacked"), "{t}");
    e.title_chart(0, "New");
    let back = open(&save(&e.wb.book));
    assert_eq!(back.sheets[0].charts[0].title, "New");
    e.place_chart(0, 0, at(0, 0), |p| p.col = 9);
    assert_eq!(e.sheet().charts[0].place.unwrap().col, 9);
    // Other cells: a new part, in the same place.
    e.change_chart(0, |c| c.r2 = 2);
    let t = chart_text(&save(&e.wb.book), 1);
    assert!(t.contains("$B$2:$B$3") && !t.contains("77") && t.contains("<c:gapWidth val=\"60\"/><c:overlap"), "{t}");
    e.delete_chart(0);
    assert_eq!(e.sheet().chart_count(), 0);
    while e.undo() {}
    assert_eq!(e.sheet().charts, first);
}

#[test]
fn an_ods_file_keeps_the_place() {
    let mut b = book(true);
    b.sheets[0].charts[0].part = None;
    for _ in 0..2 {
        b = Workbook::from_sheets(documents_core::ods::read(&documents_core::ods::write(&parts(&b)).unwrap()).unwrap().sheets).book;
        let p = b.sheets[0].charts[0].place.unwrap();
        assert_eq!((p.row, p.col), (6, 3));
        assert!((p.cx - 3_000_000).abs() < 20_000 && (p.dx - 9525).abs() < 20_000, "{p:?}");
    }
}

#[test]
fn the_print_setup_stays_with_its_sheet() {
    let mut b = Book::new(false);
    b.put(0, sheet("One", &[("a", "1")]));
    b.put(1, sheet("Two", &[("b", "2"), ("c", "3")]));
    b.sheets[1].print = documents_core::sheet::PrintSetup {
        xml: "<pageMargins left=\"0.2\" right=\"0.2\" top=\"1\" bottom=\"1\" header=\"0.5\" footer=\"0.5\"/><pageSetup orientation=\"landscape\" fitToHeight=\"0\"/>".into(),
        fit: true,
        names: vec![("_xlnm.Print_Area".into(), "Two!$A$1:$B$2".into()), ("_xlnm.Print_Titles".into(), "Two!$1:$1".into())],
    };
    let first = open(&save(&b));
    assert_eq!(first.sheets[1].print, b.sheets[1].print);
    let mut e = SheetEdit::new(Workbook { book: first, current: 0, fonts: Default::default(), form: None });
    e.wb.book.sheets.swap(0, 1);
    assert!(e.wb.rename_sheet(0, "My two"));
    e.wb.book.insert_row(0, 1);
    let p = &open(&save(&e.wb.book)).sheets[0].print;
    assert!(p.fit && p.xml.contains("landscape"));
    assert_eq!(p.names, [("_xlnm.Print_Area".to_string(), "'My two'!$A$1:$B$3".to_string()), ("_xlnm.Print_Titles".to_string(), "'My two'!$1:$1".to_string())]);
    assert!(open(&save(&e.wb.book)).sheets[1].print.xml.is_empty());
}
