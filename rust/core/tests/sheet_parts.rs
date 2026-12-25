//! Excel Tables, pivot tables, comment threads and links to other files through a change and a save.

use documents_core::doc::Doc;
use documents_core::file::workbook::Workbook;
use documents_core::file::{open_bytes, prepare, Content, Origin};
use std::io::{Cursor, Read, Write};

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(list: &[(&str, &str, &str)]) -> String {
    let l: String = list
        .iter()
        .map(|(id, kind, target)| {
            let kind = if kind.starts_with("http") { kind.to_string() } else { format!("{R}/{kind}") };
            format!("<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{target}\"{}/>", if target.starts_with("file:") { " TargetMode=\"External\"" } else { "" })
        })
        .collect();
    format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>")
}

/// A sales sheet with an Excel Table (header, two rows, totals), a thread at C2, a pivot table on its own sheet that is made
/// from the sales, and two linked files whose parts are not in the order of the list.
fn file() -> Vec<u8> {
    let ns = format!("xmlns=\"{NS}\" xmlns:r=\"{R}\"");
    let cell = |r: &str, t: &str| format!("<c r=\"{r}\" t=\"inlineStr\"><is><t>{t}</t></is></c>");
    let sales = format!(
        "<worksheet {ns}><sheetData><row r=\"1\">{}{}{}</row><row r=\"2\">{}<c r=\"B2\"><v>2</v></c><c r=\"C2\"><v>10</v></c></row><row r=\"3\">{}<c r=\"B3\"><v>3</v></c><c r=\"C3\"><f>[2]Prices!A1</f><v>7</v></c></row><row r=\"4\">{}<c r=\"C4\"><f>SUM(Sales[Price])</f><v>17</v></c></row></sheetData><legacyDrawing r:id=\"rId3\"/><tableParts count=\"1\"><tablePart r:id=\"rId1\"/></tableParts></worksheet>",
        cell("A1", "Item"), cell("B1", "Count"), cell("C1", "Price"), cell("A2", "Pen"), cell("A3", "Ink"), cell("A4", "Total")
    );
    let table = format!("<table xmlns=\"{NS}\" id=\"7\" name=\"Sales\" displayName=\"Sales\" ref=\"A1:C4\" totalsRowCount=\"1\" headerRowDxfId=\"1\"><autoFilter ref=\"A1:C3\"><filterColumn colId=\"2\"><filters><filter val=\"10\"/></filters></filterColumn></autoFilter><tableColumns count=\"3\"><tableColumn id=\"1\" name=\"Item\" totalsRowLabel=\"Total\"/><tableColumn id=\"2\" name=\"Count\" dataDxfId=\"0\"/><tableColumn id=\"3\" name=\"Price\" totalsRowFunction=\"custom\"><calculatedColumnFormula>B2*2</calculatedColumnFormula><totalsRowFormula>SUM(Sales[Price])</totalsRowFormula></tableColumn></tableColumns><tableStyleInfo name=\"Ours\" showRowStripes=\"1\"/></table>");
    let threads = "<ThreadedComments xmlns=\"http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments\"><threadedComment ref=\"C2\" dT=\"2026-01-02T10:00:00.00\" personId=\"{P1}\" id=\"{T1}\"><text>Is this right?</text></threadedComment><threadedComment ref=\"C2\" dT=\"2026-01-02T11:00:00.00\" personId=\"{P2}\" id=\"{T2}\" parentId=\"{T1}\"><text>Yes.</text></threadedComment></ThreadedComments>";
    let persons = "<personList xmlns=\"http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments\"><person displayName=\"Asha\" id=\"{P1}\" userId=\"a\" providerId=\"None\"/><person displayName=\"Ben\" id=\"{P2}\" userId=\"b\" providerId=\"None\"/><person displayName=\"Nobody\" id=\"{P3}\" userId=\"c\" providerId=\"None\"/></personList>";
    let person = "http://schemas.microsoft.com/office/2017/10/relationships/person";
    let thread = "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
    let link = |t: &str| format!("<externalLink {ns}><externalBook r:id=\"rId1\"><sheetNames><sheetName val=\"{t}\"/></sheetNames></externalBook></externalLink>");
    let over: String = [
        ("xl/workbook.xml", "sheet.main"), ("xl/worksheets/sheet1.xml", "worksheet"), ("xl/worksheets/sheet2.xml", "worksheet"), ("xl/styles.xml", "styles"), ("xl/tables/table1.xml", "table"),
        ("xl/pivotTables/pivotTable1.xml", "pivotTable"), ("xl/pivotCache/pivotCacheDefinition1.xml", "pivotCacheDefinition"), ("xl/pivotCache/pivotCacheRecords1.xml", "pivotCacheRecords"),
        ("xl/externalLinks/externalLink1.xml", "externalLink"), ("xl/externalLinks/externalLink2.xml", "externalLink"), ("xl/comments1.xml", "comments"),
    ]
    .iter()
    .map(|(p, t)| format!("<Override PartName=\"/{p}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.{t}+xml\"/>"))
    .collect();
    let parts: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{over}</Types>")),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!("<workbook {ns}><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Pivot\" sheetId=\"2\" r:id=\"rId2\"/></sheets><externalReferences><externalReference r:id=\"rId9\"/><externalReference r:id=\"rId8\"/></externalReferences><pivotCaches><pivotCache cacheId=\"5\" r:id=\"rId5\"/></pivotCaches></workbook>")),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"), ("rId4", "styles", "styles.xml"), ("rId5", "pivotCacheDefinition", "pivotCache/pivotCacheDefinition1.xml"), ("rId6", person, "persons/person.xml"), ("rId8", "externalLink", "externalLinks/externalLink1.xml"), ("rId9", "externalLink", "externalLinks/externalLink2.xml")])),
        ("xl/styles.xml", format!("<styleSheet xmlns=\"{NS}\"><dxfs count=\"3\"><dxf><font><i/></font></dxf><dxf><font><b/></font></dxf><dxf><fill><patternFill><bgColor rgb=\"FF00FF00\"/></patternFill></fill></dxf></dxfs><tableStyles count=\"1\"><tableStyle name=\"Ours\" pivot=\"0\" count=\"1\"><tableStyleElement type=\"wholeTable\" dxfId=\"2\"/></tableStyle></tableStyles></styleSheet>")),
        ("xl/worksheets/sheet1.xml", sales),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(&[("rId1", "table", "../tables/table1.xml"), ("rId2", "comments", "../comments1.xml"), ("rId4", thread, "../threadedComments/threadedComment1.xml")])),
        ("xl/worksheets/sheet2.xml", format!("<worksheet {ns}><sheetData><row r=\"3\">{}</row></sheetData></worksheet>", cell("A3", "Row Labels"))),
        ("xl/worksheets/_rels/sheet2.xml.rels", rels(&[("rId1", "pivotTable", "../pivotTables/pivotTable1.xml")])),
        ("xl/tables/table1.xml", table),
        ("xl/comments1.xml", format!("<comments xmlns=\"{NS}\"><authors><author>tc={{T1}}</author></authors><commentList><comment ref=\"C2\" authorId=\"0\"><text><t>[Threaded comment] old programs</t></text></comment></commentList></comments>")),
        ("xl/threadedComments/threadedComment1.xml", threads.into()),
        ("xl/persons/person.xml", persons.into()),
        ("xl/pivotTables/pivotTable1.xml", format!("<pivotTableDefinition xmlns=\"{NS}\" name=\"PivotTable1\" cacheId=\"5\" dataCaption=\"Values\"><location ref=\"A3:B6\" firstHeaderRow=\"1\" firstDataRow=\"1\" firstDataCol=\"1\"/><formats count=\"1\"><format dxfId=\"2\"><pivotArea type=\"all\"/></format></formats></pivotTableDefinition>")),
        ("xl/pivotTables/_rels/pivotTable1.xml.rels", rels(&[("rId1", "pivotCacheDefinition", "../pivotCache/pivotCacheDefinition1.xml")])),
        ("xl/pivotCache/pivotCacheDefinition1.xml", format!("<pivotCacheDefinition {ns} r:id=\"rId1\" recordCount=\"2\"><cacheSource type=\"worksheet\"><worksheetSource ref=\"A1:C3\" sheet=\"Data\"/></cacheSource><cacheFields count=\"1\"><cacheField name=\"Item\"><sharedItems><s v=\"Pen\"/></sharedItems></cacheField></cacheFields></pivotCacheDefinition>")),
        ("xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels", rels(&[("rId1", "pivotCacheRecords", "pivotCacheRecords1.xml")])),
        ("xl/pivotCache/pivotCacheRecords1.xml", format!("<pivotCacheRecords xmlns=\"{NS}\" count=\"1\"><r><s v=\"Pen\"/></r></pivotCacheRecords>")),
        ("xl/externalLinks/externalLink1.xml", link("Prices")),
        ("xl/externalLinks/_rels/externalLink1.xml.rels", rels(&[("rId1", "externalLinkPath", "file:///prices.xlsx")])),
        ("xl/externalLinks/externalLink2.xml", link("Other")),
        ("xl/externalLinks/_rels/externalLink2.xml.rels", rels(&[("rId1", "externalLinkPath", "file:///other.xlsx")])),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

struct Saved {
    bytes: Vec<u8>,
    losses: Vec<String>,
}

impl Saved {
    fn part(&self, name: &str) -> String {
        self.try_part(name).unwrap_or_else(|| panic!("{name} is not in the file"))
    }
    fn try_part(&self, name: &str) -> Option<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(&self.bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).ok()?.read_to_string(&mut s).unwrap();
        Some(s)
    }
    fn names(&self) -> Vec<String> {
        zip::ZipArchive::new(Cursor::new(&self.bytes)).unwrap().file_names().map(|n| n.unwrap().to_string()).collect()
    }
}

fn save(change: impl FnOnce(&mut Workbook)) -> Saved {
    let (mut c, o): (Content, Origin) = open_bytes("a.xlsx", file(), None).unwrap();
    if let Content::Sheet(w) = &mut c {
        change(w);
    }
    let p = prepare(&mut c, &o, "a.xlsx").unwrap();
    if let Ok(dir) = std::env::var("KEEP") {
        std::fs::write(format!("{dir}/{}.xlsx", std::thread::current().name().unwrap()), &p.bytes).unwrap();
    }
    Saved { losses: p.losses.iter().map(|l| format!("{l:?}")).collect(), bytes: p.bytes }
}

fn has(text: &str, what: &str) {
    assert!(text.contains(what), "no {what} in {text}");
}

#[test]
fn nothing_is_lost_in_a_plain_save() {
    let s = save(|w| w.book.set_cells(0, [(1, 1, "4".to_string())]));
    assert!(s.losses.is_empty(), "{:?}", s.losses);
    let t = s.part("xl/tables/table1.xml");
    has(&t, "ref=\"A1:C4\"");
    has(&t, "<autoFilter ref=\"A1:C3\"><filterColumn colId=\"2\">");
    has(&t, "<calculatedColumnFormula>B2*2</calculatedColumnFormula>");
    has(&s.part("xl/worksheets/sheet1.xml"), "<tableParts count=\"1\"><tablePart r:id=\"");
    let d = s.part("xl/pivotCache/pivotCacheDefinition1.xml");
    has(&d, "refreshOnLoad=\"1\"");
    has(&d, "ref=\"A1:C3\" sheet=\"Data\"");
    has(&s.part("xl/workbook.xml"), "<pivotCaches><pivotCache cacheId=\"5\" r:id=\"");
    has(&s.part("xl/pivotCache/pivotCacheRecords1.xml"), "Pen");
}

#[test]
fn linked_files_keep_their_order() {
    let s = save(|_| {});
    let (book, rels) = (s.part("xl/workbook.xml"), s.part("xl/_rels/workbook.xml.rels"));
    let target = |k: usize| {
        let id = book.split("<externalReference r:id=\"").nth(k).unwrap().split('"').next().unwrap().to_string();
        let r = rels.split("<Relationship ").find(|r| r.contains(&format!("Id=\"{id}\""))).unwrap().to_string();
        r.split("Target=\"").nth(1).unwrap().split('"').next().unwrap().to_string()
    };
    // [1] is the second part of the file that was read, [2] the first one.
    has(&s.part(&format!("xl/{}", target(1))), "\"Other\"");
    has(&s.part(&format!("xl/{}", target(2))), "\"Prices\"");
}

#[test]
fn a_table_moves_and_grows_with_its_cells() {
    let s = save(|w| {
        w.book.insert_row(0, 0);
        w.book.insert_row(0, 3);
        w.book.insert_col(0, 1);
    });
    let t = s.part("xl/tables/table1.xml");
    has(&t, "ref=\"A2:D6\"");
    has(&t, "<autoFilter ref=\"A2:D5\"><filterColumn colId=\"3\">");
    has(&t, "<tableColumns count=\"4\"><tableColumn id=\"1\" name=\"Item\"");
    has(&t, "<tableColumn id=\"4\" name=\"Column2\"/>");
    has(&t, "C3*2");
    // The header cell of the new column has the name that the table gives it.
    has(&s.part("xl/worksheets/sheet1.xml"), "Column2");
    has(&s.part("xl/pivotCache/pivotCacheDefinition1.xml"), "ref=\"A2:D5\" sheet=\"Data\"");
}

#[test]
fn a_new_header_text_is_the_new_name_of_the_column() {
    let s = save(|w| w.book.set_cells(0, [(0, 2, "Cost".to_string()), (0, 1, "2026".to_string())]));
    let t = s.part("xl/tables/table1.xml");
    has(&t, "name=\"Cost\"");
    has(&t, "name=\"2026\"");
    has(&t, "<totalsRowFormula>SUM(Sales[Cost])</totalsRowFormula>");
    let sheet = s.part("xl/worksheets/sheet1.xml");
    has(&sheet, "SUM(Sales[Cost])");
    // Excel accepts only text in a header cell.
    has(&sheet, "<t xml:space=\"preserve\">2026</t>");
}

#[test]
fn a_deleted_column_goes_out_of_the_table_and_of_formulas() {
    let s = save(|w| w.book.delete_col(0, 2));
    let t = s.part("xl/tables/table1.xml");
    has(&t, "ref=\"A1:B4\"");
    has(&t, "<tableColumns count=\"2\">");
    assert!(!t.contains("Price") && !t.contains("filterColumn"), "{t}");
}

#[test]
fn a_table_without_its_header_row_is_plain_cells() {
    let s = save(|w| w.book.delete_row(0, 0));
    assert!(s.try_part("xl/tables/table1.xml").is_none());
    assert!(!s.part("xl/worksheets/sheet1.xml").contains("Sales["), "no name of a table that is gone");
    assert_eq!(s.losses.len(), 1, "{:?}", s.losses);
}

#[test]
fn a_deleted_thread_is_not_in_the_file() {
    let s = save(|w| {
        w.book.sheets[0].comments.remove(&(1, 2));
    });
    for n in s.names() {
        assert!(!n.contains("threadedComment") && !n.contains("person"), "{n}");
    }
}

#[test]
fn a_thread_moves_with_its_cell() {
    let s = save(|w| {
        assert_eq!(w.book.sheets[0].comments[&(1, 2)], "Asha: Is this right?\nBen: Yes.");
        w.book.insert_row(0, 1);
    });
    let t = s.part("xl/threadedComments/threadedComment1.xml");
    has(&t, "ref=\"C3\"");
    has(&t, "parentId=\"{T1}\"");
    assert!(!t.contains("C2"), "{t}");
    let c = s.part("xl/comments1.xml");
    has(&c, "<author>tc={T1}</author>");
    has(&c, "[Threaded comment] old programs");
    let p = s.part("xl/persons/person.xml");
    assert!(p.contains("Asha") && p.contains("Ben") && !p.contains("Nobody"), "{p}");
}

#[test]
fn the_data_of_a_deleted_pivot_sheet_is_not_in_the_file() {
    let s = save(|w| {
        assert!(w.delete_sheet(1));
    });
    for n in s.names() {
        assert!(!n.contains("pivot"), "{n}");
    }
}

#[test]
fn sheets_that_move_or_get_a_new_name_keep_their_parts() {
    let s = save(|w| {
        w.move_sheet(1, 0);
        assert!(w.rename_sheet(1, "Year"));
        w.add_sheet();
    });
    assert!(s.losses.is_empty(), "{:?}", s.losses);
    // The order is now Pivot, a new one, Year.
    has(&s.part("xl/worksheets/_rels/sheet1.xml.rels"), "pivotTable");
    has(&s.part("xl/worksheets/_rels/sheet3.xml.rels"), "/table\"");
    has(&s.part("xl/pivotCache/pivotCacheDefinition1.xml"), "sheet=\"Year\"");
}

#[test]
fn a_copied_sheet_has_a_table_and_a_thread_of_its_own() {
    let s = save(|w| w.duplicate_sheet(0));
    has(&s.part("xl/tables/table2.xml"), "displayName=\"Sales_2\"");
    let t = s.part("xl/threadedComments/threadedComment2.xml");
    assert!(!t.contains("{T1}") && t.contains("Is this right?"), "{t}");
}

#[test]
fn formats_of_tables_have_their_place_in_the_new_list() {
    let s = save(|w| {
        // A rule of the app comes first in the list of formats.
        w.book.sheets[0].cond.push(documents_core::sheet::CondRule { r1: 0, c1: 0, r2: 3, c2: 0, fill: 0xFFFF_0000, v1: "1".into(), ..Default::default() });
    });
    let st = s.part("xl/styles.xml");
    has(&st, "<dxfs count=\"4\">");
    has(&st, "<tableStyleElement type=\"wholeTable\" dxfId=\"3\"/>");
    let t = s.part("xl/tables/table1.xml");
    has(&t, "headerRowDxfId=\"2\"");
    has(&t, "dataDxfId=\"1\"");
    has(&s.part("xl/pivotTables/pivotTable1.xml"), "<format dxfId=\"3\">");
}

#[test]
fn a_picture_of_the_word_glossary_is_a_picture() {
    let doc = Doc::new(vec![Default::default()], Default::default());
    let mut c = Content::Word(Box::new(doc));
    let plain = prepare(&mut c, &Origin::new_file("docx"), "a.docx").unwrap().bytes;
    let mut from = zip::ZipArchive::new(Cursor::new(plain)).unwrap();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for i in 0..from.len() {
        let mut f = from.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut s = Vec::new();
        f.read_to_end(&mut s).unwrap();
        if name == "[Content_Types].xml" {
            s = String::from_utf8(s).unwrap().replace("</Types>", "<Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/word/glossary/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml\"/></Types>").into_bytes();
        }
        to.start_file(&*name, o).unwrap();
        to.write_all(&s).unwrap();
    }
    for (n, b) in [("word/glossary/document.xml", "<w:glossaryDocument xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"/>"), ("word/glossary/media/image1.png", "PNG")] {
        to.start_file(n, o).unwrap();
        to.write_all(b.as_bytes()).unwrap();
    }
    let (mut c, o) = open_bytes("a.docx", to.finish().unwrap().into_inner(), None).unwrap();
    let s = Saved { bytes: prepare(&mut c, &o, "a.docx").unwrap().bytes, losses: vec![] };
    let types = s.part("[Content_Types].xml");
    has(&types, "<Default Extension=\"png\" ContentType=\"image/png\"/>");
    assert!(!types.contains("image1.png"), "{types}");
}
