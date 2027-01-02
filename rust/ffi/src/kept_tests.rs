//! What a save of an app with models of its own keeps: the records and the engines go out and come back, as in the Android app.

use crate::doc::*;
use crate::save::*;
use crate::*;

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(pkg: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(pkg)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

/// The way of the Android app: the values of the engine go into its own model, and a save makes a new engine from them.
fn through_the_app(e: &Arc<SheetEngine>) -> Arc<SheetEngine> {
    let n = SheetEngine::new();
    n.load(e.entries());
    n.set_name(e.name());
    n.start_from(e.base());
    for f in e.formats() {
        n.set_format(f.row, f.col, f.format);
    }
    n.set_charts(e.charts());
    n.set_cond(e.cond());
    n.set_validations(e.validations());
    n.set_merges(e.merges());
    n.set_filter(e.filter());
    n.set_comments(e.comments());
    n.set_pictures(e.pictures());
    n.set_names(e.names());
    n
}

fn book() -> Vec<u8> {
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let pkg = "http://schemas.openxmlformats.org/package/2006/relationships";
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    zip(&[
        ("[Content_Types].xml", &format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"{ct}.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{ct}.worksheet+xml\"/><Override PartName=\"/xl/tables/table1.xml\" ContentType=\"{ct}.table+xml\"/></Types>")),
        ("_rels/.rels", &format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" Type=\"{rel}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")),
        ("xl/workbook.xml", &format!("<workbook xmlns=\"{main}\" xmlns:r=\"{rel}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")),
        ("xl/_rels/workbook.xml.rels", &format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>")),
        ("xl/worksheets/sheet1.xml", &format!("<worksheet xmlns=\"{main}\" xmlns:r=\"{rel}\"><sheetViews><sheetView workbookViewId=\"0\" zoomScale=\"130\"/></sheetViews><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>Item</t></is></c><c r=\"B1\" t=\"inlineStr\"><is><t>Amount</t></is></c></row><row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>Pens</t></is></c><c r=\"B2\"><v>40</v></c></row><row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t>Ink</t></is></c><c r=\"B3\"><v>60</v></c></row><row r=\"5\"><c r=\"B5\"><f>SUM(Sales[Amount])</f><v>100</v></c></row></sheetData><hyperlinks><hyperlink ref=\"A2\" r:id=\"rId2\" tooltip=\"The shop\"/></hyperlinks><pageMargins left=\"0.5\" right=\"0.5\" top=\"1\" bottom=\"1\" header=\"0.3\" footer=\"0.3\"/><pageSetup paperSize=\"9\" orientation=\"landscape\"/><headerFooter><oddHeader>&amp;CConfidential</oddHeader></headerFooter><tableParts count=\"1\"><tablePart r:id=\"rId1\"/></tableParts></worksheet>")),
        ("xl/worksheets/_rels/sheet1.xml.rels", &format!("<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" Type=\"{rel}/table\" Target=\"../tables/table1.xml\"/><Relationship Id=\"rId2\" Type=\"{rel}/hyperlink\" Target=\"https://example.org/pens\" TargetMode=\"External\"/></Relationships>")),
        ("xl/tables/table1.xml", &format!("<table xmlns=\"{main}\" id=\"1\" name=\"Sales\" displayName=\"Sales\" ref=\"A1:B3\" totalsRowShown=\"0\"><autoFilter ref=\"A1:B3\"/><tableColumns count=\"2\"><tableColumn id=\"1\" name=\"Item\"/><tableColumn id=\"2\" name=\"Amount\"/></tableColumns><tableStyleInfo name=\"TableStyleMedium2\" showRowStripes=\"1\"/></table>")),
    ])
}

#[test]
fn a_workbook_keeps_what_the_app_cannot_say() {
    let file = book();
    let sheets = read_xlsx(file.clone()).unwrap();
    let saved = write_xlsx(vec![through_the_app(&sheets[0])]).unwrap();
    let check = save_check("a.xlsx".into(), file, saved);
    assert!(check.losses.is_empty(), "{:?}", check.losses);
    let sheet = part(&check.bytes, "xl/worksheets/sheet1.xml");
    for t in ["orientation=\"landscape\"", "Confidential", "zoomScale=\"130\"", "hyperlink", "tablePart"] {
        assert!(sheet.contains(t), "{t} in {sheet}");
    }
    assert!(part(&check.bytes, "xl/tables/table1.xml").contains("Sales"));
}

#[test]
fn a_table_counts_and_moves_in_the_app() {
    let sheets = read_xlsx(book()).unwrap();
    let e = through_the_app(&sheets[0]);
    let b = BookEngine::new(false);
    b.reset(vec!["Data".into()]);
    b.put_sheet(0, e);
    assert_eq!(b.shown(0, 4, 1), "100");
    b.insert_row(0, 0);
    // The app takes the sheet with the new row, and makes an engine from it again.
    let after = through_the_app(&b.sheet(0));
    assert_eq!(after.raw(1, 0), "Item");
    let out = write_xlsx(vec![after]).unwrap();
    assert!(part(&out, "xl/tables/table1.xml").contains("ref=\"A2:B4\""));
    assert!(part(&out, "xl/worksheets/sheet1.xml").contains("A3"));
}

#[test]
fn a_base_follows_a_name_a_copy_and_sorted_rows() {
    let sheets = read_xlsx(book()).unwrap();
    let base = sheets[0].base();
    let copy = base.base_of_copy("Data (2)".into());
    assert_eq!(copy.name(), "Data (2)");
    assert_eq!(base.base_after_rename("Data".into(), "Shop".into()).name(), "Shop");
    // Rows 2 and 3 change places: the link of A2 is at A3 now.
    let sorted = base.base_after_rows(vec![2, 1], vec![1, 2], 0, 1);
    let e = SheetEngine::new();
    e.load(sheets[0].entries());
    e.set_name("Data".into());
    e.start_from(sorted);
    let xml = part(&write_xlsx(vec![e]).unwrap(), "xl/worksheets/sheet1.xml");
    let link = &xml[xml.find("<hyperlink ").unwrap()..];
    assert!(link.contains("ref=\"A3\""), "{link}");
}

#[test]
fn a_chart_keeps_its_place_when_its_cells_change() {
    let e = SheetEngine::new();
    let c = |r2: u32| ChartInfo { kind: 0, r1: 0, c1: 0, r2, c2: 1, header: true, title: "T".into() };
    e.set_charts(vec![c(3)]);
    e.with(|s| {
        s.charts[0].place = Some(core::Place { row: 7, col: 2, dx: 0, dy: 0, cx: 100, cy: 100 });
        s.charts[0].colors = vec![0xFF112233];
    });
    e.set_charts(vec![c(9), c(4)]);
    // Two charts are not the one of before: they are new.
    assert!(e.with(|s| s.charts.iter().all(|c| c.place.is_none())));
    e.set_charts(vec![c(3)]);
    e.with(|s| s.charts[0].place = Some(core::Place { row: 7, col: 2, dx: 0, dy: 0, cx: 100, cy: 100 }));
    e.set_charts(vec![c(9)]);
    assert_eq!(e.with(|s| s.charts[0].place.map(|p| p.row)), Some(7));
}

#[test]
fn csv_goes_back_in_its_form() {
    let text = "sep=;\r\nName;Amount;Code\r\n\"Pens; blue\";1.234,50;00123\r\nInk;2;7";
    let f = read_csv_file(text.as_bytes().to_vec()).unwrap();
    assert_eq!(f.sheet.raw(1, 2), "'00123");
    let out = write_csv_file(vec![through_the_app(&f.sheet)], 0, Some(f.form), "a.csv".into()).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), text);
}

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn word(body: &str) -> Vec<u8> {
    zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"),
        ("word/document.xml", &format!("<w:document xmlns:w=\"{W}\"><w:body>{body}</w:body></w:document>")),
    ])
}

const FIELD: &str = "<w:p><w:pPr><w:tabs><w:tab w:val=\"right\" w:pos=\"8000\"/></w:tabs></w:pPr><w:r><w:t xml:space=\"preserve\">See page </w:t></w:r><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> PAGEREF _Toc1 \\h </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>12</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:t xml:space=\"preserve\"> for more.</w:t></w:r></w:p>";
const NESTED: &str = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>outer</w:t></w:r></w:p><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>";

#[test]
fn a_document_keeps_its_fields_and_tab_stops() {
    let d = read_docx(word(&format!("{FIELD}{NESTED}<w:p><w:r><w:t>End</w:t></w:r></w:p>")), false, true).unwrap();
    let same = part(&write_docx(d.clone()), "word/document.xml");
    assert!(same.contains("PAGEREF _Toc1") && same.contains("w:pos=\"8000\""), "{same}");
    assert_eq!(same.matches("<w:tbl>").count(), 2, "{same}");

    // Somebody types in the paragraph, before the field and after it.
    let mut m = d.clone();
    m.paras[0].runs = vec![DocRun { text: "Look at page 12 for much more.".into(), ..m.paras[0].runs[0].clone() }];
    let typed = part(&write_docx(m), "word/document.xml");
    assert!(typed.contains("w:pos=\"8000\""), "{typed}");
    assert!(typed.contains("Look at page ") && typed.contains("much"), "{typed}");

    // Somebody types only after it: the field stays a field.
    let mut m = d.clone();
    m.paras[0].runs = vec![DocRun { text: "See page 12 for more words.".into(), ..m.paras[0].runs[0].clone() }];
    let typed = part(&write_docx(m), "word/document.xml");
    assert!(typed.contains("PAGEREF _Toc1") && typed.contains("words"), "{typed}");

    // The text of a cell that the app changed is the one that is saved.
    let mut m = d.clone();
    let t = m.paras[1].table.as_mut().unwrap();
    t.rows[0][0] = "changed".into();
    let cell = part(&write_docx(m), "word/document.xml");
    assert!(cell.contains("changed") && !cell.contains("outer"), "{cell}");

    // A deleted paragraph is gone, and so is its field.
    let mut m = d;
    m.paras.remove(0);
    let less = part(&write_docx(m), "word/document.xml");
    assert!(!less.contains("PAGEREF") && less.contains("End"), "{less}");
}

#[test]
fn a_picture_that_the_app_cannot_show_stays() {
    let d = read_docx(word("<w:p><w:r><w:t>One</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p><w:p><w:r><w:t>Three</w:t></w:r></w:p>"), false, true).unwrap();
    let mut m = d.clone();
    // As when the platform cannot read what paragraph 2 holds.
    m.paras.remove(1);
    m.left_out = vec![1];
    let t = part(&write_docx(m.clone()), "word/document.xml");
    let at = |w: &str| t.find(w).unwrap_or(usize::MAX);
    assert!(at("One") < at("Two") && at("Two") < at("Three"), "{t}");
    // With the paragraph before it deleted too it goes before the next one.
    m.paras.remove(0);
    let t = part(&write_docx(m), "word/document.xml");
    assert!(t.find("Two") < t.find("Three") && t.contains("Two"));
}

#[test]
fn a_smaller_picture_is_saved_as_the_file_has_it() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([0, 0, 0x10, 0, 0, 0, 0x08, 0, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let image = |bytes: &[u8], w: i32, h: i32| DocImage { bytes: bytes.to_vec(), ext: "png".into(), w, h, frac: 0.5, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0, smaller: false };
    let mut plain = read_docx(word("<w:p><w:r><w:t>x</w:t></w:r></w:p>"), false, true).unwrap();
    plain.paras[0].image = Some(image(&png, 4096, 2048));
    plain.paras[0].runs.clear();
    plain.paras[0].kept = 0;
    let file = write_docx(plain);
    let mut m = read_docx(file, false, true).unwrap();
    let k = m.paras.iter().position(|p| p.image.is_some()).unwrap();
    let mut small = image(b"small", 1600, 800);
    (small.smaller, small.crop_l) = (true, 0.25);
    m.paras[k].image = Some(small);
    let whole = crate::doc::doc_whole(m);
    let im = whole.paras[k].image.as_ref().unwrap();
    assert_eq!((im.w, im.h, im.crop_l), (4096, 2048, 0.25));
    assert_eq!(im.bytes, png);
}

/// A shape without words: the app gets it to draw, and a save has it, also when the app sends no drawings back.
#[test]
fn the_app_draws_the_shapes_of_a_document_and_a_save_keeps_them() {
    let (w, wps) = ("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "http://schemas.microsoft.com/office/word/2010/wordprocessingShape");
    let shape = format!(
        "<w:r><w:drawing><wp:anchor behindDoc=\"0\"><wp:positionH relativeFrom=\"margin\"><wp:align>center</wp:align></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"1270000\" cy=\"635000\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"x\" descr=\"An arrow\"/><a:graphic><a:graphicData uri=\"{wps}\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"rightArrow\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"
    );
    let file = zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"),
        ("word/document.xml", &format!("<w:document xmlns:w=\"{w}\" xmlns:wps=\"{wps}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><w:body><w:p>{shape}<w:r><w:t>Text</w:t></w:r></w:p></w:body></w:document>")),
    ]);
    let mut d = read_docx(file, false, false).unwrap();
    let [one] = &d.paras[0].drawings[..] else { panic!("one drawing") };
    assert_eq!((one.w, one.h, one.align, one.alt.as_str(), one.shapes[0].geom.as_str()), (100.0, 50.0, 1, "An arrow", "rightArrow"));
    assert!(d.paras[0].piece.is_none());
    let before = d.paras[0].drawings.clone();
    d.paras[0].runs[0].text = "Other text".into();
    d.paras[0].drawings.clear();
    let again = read_docx(write_docx(d), false, false).unwrap();
    assert_eq!((again.paras[0].runs[0].text.as_str(), &again.paras[0].drawings), ("Other text", &before));
}

/// A text box: the app has its words, and the look of the whole box to draw in their place.
#[test]
fn the_app_draws_a_text_box_as_the_file_has_it() {
    let (w, wps) = ("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "http://schemas.microsoft.com/office/word/2010/wordprocessingShape");
    let shape = format!(
        "<w:r><w:drawing><wp:anchor behindDoc=\"0\"><wp:positionH relativeFrom=\"margin\"><wp:align>center</wp:align></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>\
         <wp:extent cx=\"1270000\" cy=\"635000\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"x\" descr=\"An arrow\"/><a:graphic><a:graphicData uri=\"{wps}\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"rightArrow\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>In the box</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"
    );
    let file = zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
        ("_rels/.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"),
        ("word/document.xml", &format!("<w:document xmlns:w=\"{w}\" xmlns:wps=\"{wps}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><w:body><w:p>{shape}<w:r><w:t>Text</w:t></w:r></w:p></w:body></w:document>")),
    ]);
    let d = read_docx(file, false, false).unwrap();
    let k = d.paras.iter().position(|p| p.text_box.is_some()).unwrap();
    let Some(DocPiece { object: 0, pieces: 1, look: Some(look), .. }) = d.paras[k].piece.clone() else { panic!("the look of the box") };
    assert_eq!((look.shapes[0].geom.as_str(), look.shapes[0].lines[0].text.as_str(), look.align), ("rightArrow", "In the box", 1));
    // The app sends no look back: a save has the box as it was.
    let mut back = d.clone();
    back.paras[k].piece = None;
    let again = read_docx(write_docx(back), false, false).unwrap();
    // The box belonged to the paragraph with the text; a save gives it a paragraph of its own.
    let own = |p: &Option<DocPiece>| p.as_ref().map(|p| p.of_last);
    assert_eq!((own(&d.paras[k].piece), own(&again.paras[k].piece)), (Some(true), Some(false)));
    // The text of each has a place of its own in memory.
    let bare = |p: &Option<DocPiece>| p.clone().map(|p| DocPiece { look: p.look.map(|l| DocDrawing { words: None, ..l }), of_last: false, ..p });
    assert_eq!(bare(&again.paras[k].piece), bare(&d.paras[k].piece));
}

/// An .odt file with a text box and a shape on the page, and a shape in the line.
fn open_text(body: &str) -> Vec<u8> {
    format!("<office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\" office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:styles><style:default-style style:family=\"graphic\"><style:graphic-properties draw:fill-color=\"#729fcf\" svg:stroke-color=\"#3465a4\"/></style:default-style></office:styles><office:body><office:text>{body}</office:text></office:body></office:document>").into_bytes()
}

#[test]
fn an_open_text_shows_its_shapes_and_boxes_and_a_save_keeps_them() {
    let file = open_text(
        "<text:p>Be<draw:rect text:anchor-type=\"as-char\" svg:width=\"30pt\" svg:height=\"20pt\"/>fore<draw:ellipse text:anchor-type=\"paragraph\" svg:x=\"9pt\" svg:y=\"5pt\" svg:width=\"40pt\" svg:height=\"20pt\"/>\
         <draw:frame text:anchor-type=\"paragraph\" svg:x=\"20pt\" svg:y=\"12pt\" svg:width=\"150pt\"><draw:text-box fo:min-height=\"40pt\"><text:p>In the box</text:p></draw:text-box></draw:frame></text:p><text:p>After</text:p>",
    );
    let whole = documents_core::doc::odt::read_whole(&file).unwrap();
    for d in [read_odt(file.clone(), false).unwrap(), read_odt_changes(file).unwrap()] {
        assert_eq!(d.paras.len(), 3);
        assert_eq!(d.paras[0].runs.iter().map(|r| r.text.as_str()).collect::<String>(), "Before");
        let on_it: Vec<(bool, String)> = d.paras[0].drawings.iter().map(|d| (d.in_text, d.shapes[0].geom.clone())).collect();
        assert_eq!(on_it, [(false, "ellipse".to_string()), (true, "rect".to_string())]);
        assert!(d.paras[1].piece.as_ref().is_some_and(|p| p.look.is_some()));
        let read = |d: DocData| documents_core::doc::odt::read_whole(&write_odt(d)).unwrap();
        assert_eq!(read(d.clone()).paras, documents_core::doc::odt::read_whole(&documents_core::doc::odt::write(&whole)).unwrap().paras);
        // Another text in the box and in the paragraph.
        let mut new = d;
        new.paras[1].text_box.as_mut().unwrap().text = "Other words".into();
        new.paras[0].runs[0].text.insert_str(0, "Long ");
        let back = read(new.clone());
        assert_eq!((back.paras.len(), back.paras[0].text().as_str(), back.paras[0].floats().len()), (2, "Long Be\u{FFFC}fore", 2));
        assert_eq!(back.paras[0].floats()[1].art.text(), "Other words");
        assert!(back.paras[0].runs.iter().any(|r| r.art.is_some()));
        // They go into a Word file too.
        let word = documents_core::doc::docx::read_whole(&write_docx(new), false, false).unwrap();
        assert_eq!((word.paras.len(), word.paras[0].floats().len()), (2, 2));
    }
}

#[test]
fn a_button_of_an_open_text_has_its_macro() {
    let form = "<office:forms><form:form form:name=\"F\"><form:button form:name=\"Go\" form:label=\"Go on\" xml:id=\"c1\" form:id=\"c1\"><office:event-listeners><script:event-listener script:language=\"ooo:script\" script:event-name=\"form:performaction\" xlink:href=\"vnd.sun.star.script:Standard.Module1.Main?language=Basic&amp;location=document\"/></office:event-listeners></form:button></form:form></office:forms>";
    let d = read_odt(open_text(&format!("{form}<text:p>A<draw:control text:anchor-type=\"as-char\" svg:width=\"80pt\" svg:height=\"20pt\" draw:control=\"c1\"/></text:p>")), false).unwrap();
    let press = d.paras[0].drawings[0].press.as_ref().unwrap();
    assert!(press.text.contains("Standard.Module1.Main"), "{press:?}");
}

#[test]
fn large_first_letters_in_a_cell_stay_when_the_cell_changes() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let cell = "<w:p><w:pPr><w:framePr w:dropCap=\"drop\" w:lines=\"2\" w:wrap=\"around\"/></w:pPr><w:r><w:t>O</w:t></w:r></w:p><w:p><w:r><w:t>nce</w:t></w:r></w:p>";
    let body = format!("<w:document xmlns:w=\"{w}\"><w:body><w:tbl><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr><w:tc>{cell}</w:tc></w:tr></w:tbl><w:p/></w:body></w:document>");
    let mut d = read_docx(zip(&[("word/document.xml", &body)]), false, true).unwrap();
    let t = d.paras[0].table.as_mut().unwrap();
    t.rows[0][0] = "Once more".into();
    let p = &mut t.rich[0].paras[0];
    assert!(p.drop_cap && p.runs.iter().map(|r| r.text.as_str()).collect::<String>() == "Once");
    p.runs.last_mut().unwrap().text.push_str(" more");
    let out = part(&write_docx(d), "word/document.xml");
    assert!(out.contains("w:dropCap=\"drop\"") && out.contains("w:lines=\"2\"") && out.contains("nce more"), "{out}");
}

#[test]
fn comments_stay_on_their_words_when_the_app_changes_the_text() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let t = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
    let (from, to) = ("<w:commentRangeStart w:id=\"4\"/>", "<w:commentRangeEnd w:id=\"4\"/><w:r><w:commentReference w:id=\"4\"/></w:r>");
    let body = format!("<w:document xmlns:w=\"{w}\"><w:body><w:p>{}{from}{}{to}{}</w:p></w:body></w:document>", t("The "), t("quick brown"), t(" fox and the quick brown dog"));
    let notes = format!("<w:comments xmlns:w=\"{w}\"><w:comment w:id=\"4\" w:author=\"Ann\" w:initials=\"Q\"><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Why</w:t></w:r></w:p></w:comment></w:comments>");
    let rels = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"c\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/></Relationships>";
    let file = zip(&[("word/document.xml", &body), ("word/comments.xml", &notes), ("word/_rels/document.xml.rels", rels)]);
    let d = read_docx(file, false, true).unwrap();
    for (now, about) in [("The quick and brown fox and the quick brown dog", "quick and brown"), ("So, the quick brown fox and the quick brown dog", "quick brown"), ("The quick brown fox and the quick brown dog runs", "quick brown")] {
        let mut m = d.clone();
        m.paras[0].runs = vec![DocRun { text: now.into(), ..m.paras[0].runs[0].clone() }];
        let out = write_docx(m);
        let x = part(&out, "word/document.xml");
        let (a, b) = (x.find("commentRangeStart").unwrap(), x.find("commentRangeEnd").unwrap());
        assert!(part(&out, "word/comments.xml").contains("<w:b/>"));
        assert_eq!(read_docx(out, false, true).unwrap().comments[0].quote, about, "{now}: {}", &x[a..b]);
    }
}
