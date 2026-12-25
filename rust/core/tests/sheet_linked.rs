//! Formulas that read other workbooks calculate with the values that the file has of them, and these stay in a saved file.
use documents_core::{ods, parse_ref, xlsx};
use std::io::{Read, Write};

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(file: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn see(wb: &xlsx::Workbook, cells: &str) -> Vec<String> {
    let s = &wb.sheets[0];
    cells.split(' ').map(|a| { let (r, c) = parse_ref(a).unwrap(); s.shown_in(r, c, &wb.sheets) }).collect()
}

fn file() -> Vec<u8> {
    package(&[
        ("[Content_Types].xml", "<Types/>"),
        ("xl/workbook.xml", r#"<workbook xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rId7"/><externalReference r:id="rId8"/></externalReferences></workbook>"#),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId7" Type="t/externalLink" Target="externalLinks/externalLink1.xml"/><Relationship Id="rId8" Type="t/externalLink" Target="externalLinks/externalLink2.xml"/></Relationships>"#),
        ("xl/externalLinks/externalLink1.xml", "<externalLink><ddeLink ddeService=\"a\" ddeTopic=\"b\"/></externalLink>"),
        ("xl/externalLinks/externalLink2.xml", r#"<externalLink xmlns:r="r"><externalBook r:id="rId1"><sheetNames><sheetName val="Prices"/><sheetName val="My data"/></sheetNames><definedNames><definedName name="Rate" refersTo="=Prices!$B$2"/><definedName name="All" refersTo="='My data'!$A$1:$A$3"/></definedNames>
<sheetDataSet><sheetData sheetId="0"><row r="1"><cell r="A1" t="str"><v>Tea</v></cell><cell r="B1"><v>3</v></cell></row><row r="2"><cell r="A2" t="str"><v>Milk</v></cell><cell r="B2"><v>2</v></cell></row></sheetData><sheetData sheetId="1"><row r="1"><cell r="A1"><v>10</v></cell></row><row r="3"><cell r="A3"><v>5</v></cell></row></sheetData></sheetDataSet></externalBook></externalLink>"#),
        ("xl/externalLinks/_rels/externalLink2.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/externalLinkPath" Target="file:///C:/lists/shop%20list.xlsx" TargetMode="External"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1"><f>[2]Prices!B1*2</f></c><c r="B1"><f>VLOOKUP("Milk",[2]Prices!$A:$B,2,FALSE)</f></c><c r="C1"><f>SUM('[2]My data'!A1:A3)</f></c><c r="D1"><f>[2]!Rate+1</f></c><c r="E1"><f>SUM([2]!All)</f></c><c r="F1"><f>[2]Gone!A1</f><v>9</v></c><c r="G1"><f>[2]Prices!A:A</f></c></row></sheetData></worksheet>"#),
    ])
}

#[test]
fn values_of_other_workbooks_are_used_and_stay() {
    let wb = xlsx::read(&file()).unwrap();
    let want = ["6", "2", "15", "3", "15", "9", "Tea"].map(String::from).to_vec();
    assert_eq!(see(&wb, "A1 B1 C1 D1 E1 F1 G1"), want);
    let out = xlsx::write(&wb).unwrap();
    assert!(part(&out, "xl/externalLinks/externalLink1.xml").contains("ddeLink"));
    assert!(part(&out, "xl/externalLinks/_rels/externalLink2.xml.rels").contains("shop%20list.xlsx"));
    assert!(part(&out, "xl/worksheets/sheet1.xml").contains("<f>SUM('[2]My data'!A1:A3)</f>"));
    assert_eq!(see(&xlsx::read(&out).unwrap(), "A1 B1 C1 D1 E1 F1 G1"), want);
}

#[test]
fn the_values_go_to_an_opendocument_file_and_back() {
    let wb = xlsx::read(&file()).unwrap();
    let out = ods::write(&wb).unwrap();
    let content = part(&out, "content.xml");
    assert!(content.contains("table:name=\"'file:///C:/lists/shop%20list.xlsx'#Prices\""), "{content}");
    assert!(content.contains("['file:///C:/lists/shop%20list.xlsx'#$Prices.B1]"), "{content}");
    let back = ods::read(&out).unwrap();
    assert_eq!(back.sheets.len(), 1, "the cells of the other file are no sheet");
    assert_eq!(see(&back, "A1 B1 C1"), ["6", "2", "15"]);
    // An Excel file made from it has the other workbook as a part of its own.
    let again = xlsx::write(&back).unwrap();
    assert!(part(&again, "xl/worksheets/sheet1.xml").contains("<f>[1]Prices!B1*2</f>"), "{}", part(&again, "xl/worksheets/sheet1.xml"));
    assert_eq!(see(&xlsx::read(&again).unwrap(), "A1 B1 C1"), ["6", "2", "15"]);
}

#[test]
fn a_person_can_type_the_name_of_the_file() {
    let mut wb = xlsx::read(&file()).unwrap();
    wb.sheets[0].set(4, 0, "='[shop list.xlsx]Prices'!B2*10");
    wb.sheets[0].set(4, 1, "='C:/lists/[shop list.xlsx]My data'!A3");
    wb.sheets[0].set(4, 2, "=[other.xlsx]Prices!B2");
    assert_eq!(see(&wb, "A5 B5 C5"), ["20", "5", "#REF!"]);
    let out = xlsx::write(&wb).unwrap();
    assert!(part(&out, "xl/worksheets/sheet1.xml").contains("<f>[2]Prices!B2*10</f>"));
}
