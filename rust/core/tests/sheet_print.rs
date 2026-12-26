//! The page setup of sheets, and the pages that it makes.

use documents_core::sheet_print::{banner, paper, BannerFacts, PageSetup};
use documents_core::{Book, Sheet};

fn sheet(cells: &[(u32, u32, &str)], xml: &str, names: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::named("My sheet");
    cells.iter().for_each(|c| s.set(c.0, c.1, c.2));
    s.print.xml = xml.into();
    s.print.names = names.iter().map(|n| (n.0.to_string(), n.1.to_string())).collect();
    s
}

fn book(sheets: Vec<Sheet>) -> Book {
    let mut b = Book::new(false);
    b.sheets = sheets;
    b
}

fn cut(s: Sheet) -> (documents_core::sheet_print::Paper, Vec<[u32; 4]>) {
    let p = paper(&book(vec![s]), &[0], &mut |t, _, _| (t.len() as f64 * 7.0, 15.0));
    let l = p.parts.iter().map(|p| [p.r1, p.c1, p.r2, p.c2]).collect();
    (p, l)
}

const MARGINS: &str = r#"<pageMargins left="1" right="1" top="1" bottom="1" header="0.5" footer="0.5"/>"#;

#[test]
fn the_setup_of_a_file_is_read_and_goes_back_the_same() {
    let xml = format!(
        r#"<printOptions horizontalCentered="1" gridLines="1"/>{MARGINS}<pageSetup paperSize="9" scale="85" orientation="landscape" pageOrder="overThenDown" useFirstPageNumber="1" firstPageNumber="4"/><headerFooter differentFirst="1"><oddHeader>&amp;CReport &amp;&amp; more</oddHeader><firstFooter>&amp;P</firstFooter></headerFooter><rowBreaks count="1" manualBreakCount="1"><brk id="10" max="16383" man="1"/></rowBreaks>"#
    );
    let mut s = sheet(&[(0, 0, "a")], &xml, &[("_xlnm.Print_Area", "'My sheet'!$A$1:$C$20,'My sheet'!$E$1:$E$3"), ("_xlnm.Print_Titles", "'My sheet'!$A:$B,'My sheet'!$1:$2")]);
    let p = PageSetup::of(&s);
    assert!(p.landscape() && p.center == (true, false) && p.lines && !p.heads && p.across_first && p.first_differs);
    assert_eq!((p.margins, p.edges, p.scale, p.first, p.paper()), ([72.0; 4], (36.0, 36.0), 0.85, Some(4), Some(9)));
    assert_eq!((p.row_breaks.clone(), p.areas.clone(), p.rows, p.cols), (vec![10], vec![[0, 0, 19, 2], [0, 4, 2, 4]], Some((0, 1)), Some((0, 1))));
    assert_eq!(p.banners(4, true), ("", "&P"));
    assert_eq!(p.banners(5, false), ("&CReport && more", ""));
    p.put(&mut s);
    assert_eq!(PageSetup::of(&s), p);
    // A paper that has no number keeps its size.
    let odd = PageSetup { size: (300.0, 500.0), fit: Some((1, 0)), ..Default::default() };
    odd.put(&mut s);
    let back = PageSetup::of(&s);
    assert!((back.size.0 - 300.0).abs() < 0.1 && (back.size.1 - 500.0).abs() < 0.1 && back.fit == Some((1, 0)) && back.areas.is_empty());
}

#[test]
fn a_saved_workbook_keeps_its_page_setup() {
    let mut s = sheet(&[(0, 0, "a")], "", &[]);
    let p = PageSetup { edges: (36.0, 18.0), scale: 0.5, lines: true, rows: Some((0, 0)), areas: vec![[0, 0, 4, 4]], foot: documents_core::sheet_print::Banner { odd: "&LÄ & Ö".replace("& ", "&& "), ..Default::default() }, said: true, ..Default::default() };
    p.put(&mut s);
    let w = documents_core::xlsx::Workbook { sheets: vec![s] };
    let bytes = documents_core::xlsx::write(&w).unwrap();
    let q = PageSetup::of(&documents_core::xlsx::read(&bytes).unwrap().sheets[0]);
    assert!((q.size.0 - p.size.0).abs() < 0.01);
    assert_eq!(PageSetup { size: p.size, ..q }, p);
}

#[test]
fn pages_follow_the_paper_the_breaks_and_the_repeated_rows() {
    // Letter paper with margins of one inch: 6.5 in x 9 in, so 624 x 864 pixels: 9 columns of 64 and 43 rows of 20.
    let xml = format!(r#"{MARGINS}<pageSetup/>"#);
    let (_, l) = cut(sheet(&[(99, 9, "end"), (0, 0, "x"), (50, 0, "y"), (50, 9, "z"), (0, 9, "z"), (99, 0, "e")], &xml, &[]));
    assert_eq!(l, [[0, 0, 42, 8], [43, 0, 85, 8], [86, 0, 99, 8], [0, 9, 42, 9], [43, 9, 85, 9], [86, 9, 99, 9]]);
    // Pages with nothing on them do not print.
    let (_, l) = cut(sheet(&[(99, 0, "end"), (0, 0, "x")], &xml, &[]));
    assert_eq!(l, [[0, 0, 42, 0], [86, 0, 99, 0]]);
    // Two repeated rows take the room of two rows on each later page.
    let (p, l) = cut(sheet(&(0..100).map(|r| (r, 0, "x")).collect::<Vec<_>>(), &xml, &[("_xlnm.Print_Titles", "Sheet!$1:$2")]));
    assert_eq!(l, [[0, 0, 42, 0], [43, 0, 83, 0], [84, 0, 99, 0]]);
    assert_eq!(p.parts[0].rows, None);
    let q = p.pieces(1);
    assert_eq!((q.len(), q[0].r1, q[0].r2, q[1].r1), (2, 0, 1, 43));
    assert!((q[0].y - 72.0).abs() < 0.01 && (q[1].y - 102.0).abs() < 0.01);
    let (_, l) = cut(sheet(&(0..20).map(|r| (r, 0, "x")).collect::<Vec<_>>(), &format!(r#"{xml}<rowBreaks><brk id="5"/></rowBreaks>"#), &[]));
    assert_eq!(l, [[0, 0, 4, 0], [5, 0, 19, 0]]);
}

#[test]
fn a_fitted_sheet_has_the_largest_scale_that_fits() {
    let mut s = sheet(&(0..100).map(|r| (r, 0, "x")).chain([(0, 12, "end")]).collect::<Vec<_>>(), &format!(r#"{MARGINS}<pageSetup fitToHeight="0"/>"#), &[]);
    s.print.fit = true;
    let (p, l) = cut(s.clone());
    // 13 columns of 9.14 digits of 7.43 pixels are 883 pixels; 624 / 883 is 0.706.
    assert!((p.sheets[0].scale - 0.70).abs() < 1e-9, "{}", p.sheets[0].scale);
    assert_eq!(l.len(), 2);
    s.print.xml = format!("{MARGINS}<pageSetup/>");
    assert_eq!(cut(s).1.len(), 1);
}

#[test]
fn hidden_sheets_and_bad_setups_do_no_harm() {
    let mut hidden = sheet(&[(0, 0, "a")], "", &[]);
    hidden.hidden = true;
    let book = book(vec![hidden, sheet(&[(0, 0, "b")], "", &[])]);
    let p = paper(&book, &[0, 1], &mut |_, _, _| (0.0, 0.0));
    assert_eq!((p.parts.len(), p.sheets[0].sheet), (1, 1));
    assert_eq!(paper(&book, &[0], &mut |_, _, _| (0.0, 0.0)).sheets[0].sheet, 0);
    for (xml, names) in [
        ("<pageMargins left='-5' top='1e300'/><pageSetup scale='0' paperSize='9999999' paperWidth='xmm'/>", "#REF!"),
        ("<pageMargins left='40' right='40' top='40' bottom='40'/><pageSetup fitToWidth='99999999999'/>", "S!$ZZZZ$1:$A$0"),
        ("<rowBreaks><brk id='-1'/><brk id='nan'/><brk id='99999999999'/></rowBreaks><headerFooter><oddHeader>&amp;</oddHeader></headerFooter>", "OFFSET(A1,1,1),,'"),
        ("<not closed", "S!$A:$A"),
    ] {
        let mut s = sheet(&[(0, 0, "a"), (1_048_575, 16_383, "end")], xml, &[("_xlnm.Print_Area", names), ("_xlnm.Print_Titles", "S!$1:$1048576")]);
        s.print.fit = xml.contains("fit");
        let (p, _) = cut(s);
        assert!(!p.parts.is_empty());
        (0..p.parts.len()).for_each(|i| assert!(p.pieces(i).iter().all(|q| q.x.is_finite() && q.w >= 0.0)));
    }
}

#[test]
fn a_print_area_prints_also_when_it_is_empty() {
    let area = &[("_xlnm.Print_Area", "'My sheet'!$A$1:$C$5")];
    let (p, l) = cut(sheet(&[], "", area));
    assert_eq!((l, p.sheets[0].setup.areas.len()), (vec![[0, 0, 4, 2]], 1));
    // The same when the values are not in the area.
    assert_eq!(cut(sheet(&[(20, 9, "far")], "", area)).1, [[0, 0, 4, 2]]);
}

#[test]
fn header_codes_become_text() {
    let f = BannerFacts { page: 3, pages: 9, file: "a.xlsx".into(), sheet: "One".into(), ..Default::default() };
    let [l, c, r] = banner(r#"&L&"Arial,Bold"&14Big&"-,Regular" small&C&A && &F&R&P of &N, &P+2 &KFF0000red"#, &f);
    assert_eq!(l.iter().map(|t| (t.text.as_str(), t.font.as_deref(), t.size, t.bold)).collect::<Vec<_>>(), [("Big", Some("Arial"), 14.0, true), (" small", Some("Arial"), 14.0, false)]);
    assert_eq!(c[0].text, "One & a.xlsx");
    assert_eq!(r.iter().map(|t| t.text.as_str()).collect::<String>(), "3 of 9, 5 red");
    assert_eq!(r[1].color, 0xFFFF_0000);
    for t in ["&", "&K", "&\"", "&P+", "&P-99999999", "&999", "&Kä", "&ä", "no code"] {
        banner(t, &f);
    }
    assert_eq!(banner("plain", &f)[1][0].text, "plain");
}

#[test]
fn an_open_document_sheet_keeps_its_page_setup() {
    let mut s = sheet(&(0..30).flat_map(|r| [(r, 0, "x"), (r, 4, "y")]).collect::<Vec<_>>(), "", &[]);
    let p = PageSetup {
        size: (841.89, 595.28),
        margins: [30.0, 40.0, 90.0, 60.0],
        edges: (36.0, 60.0),
        fit: Some((1, 0)),
        across_first: true,
        center: (true, false),
        lines: true,
        heads: true,
        first: Some(3),
        row_breaks: vec![12],
        col_breaks: vec![3],
        areas: vec![[0, 0, 20, 4]],
        rows: Some((0, 1)),
        cols: Some((0, 0)),
        head: documents_core::sheet_print::Banner { odd: "&LOne && two&C&A&RPage &P of &N".into(), ..Default::default() },
        banner_scales: false,
        said: true,
        ..Default::default()
    };
    p.put(&mut s);
    let bytes = documents_core::ods::write(&documents_core::xlsx::Workbook { sheets: vec![s.clone()] }).unwrap();
    let back = documents_core::ods::read(&bytes).unwrap();
    let q = PageSetup::of(&back.sheets[0]);
    assert!((q.size.0 - p.size.0).abs() < 0.1 && (q.size.1 - p.size.1).abs() < 0.1 && (q.edges.1 - 60.0).abs() < 0.1);
    assert!(q.margins.iter().zip(p.margins).all(|(a, b)| (a - b).abs() < 0.1), "{:?}", q.margins);
    assert_eq!(PageSetup { size: p.size, edges: p.edges, margins: p.margins, ..q }, p);
    assert_eq!((back.sheets[0].raw(29, 4), back.sheets[0].rows()), ("y".to_string(), 30));
}
