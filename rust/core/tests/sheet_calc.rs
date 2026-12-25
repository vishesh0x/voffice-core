//! Formulas that go round in a circle calculate when the workbook says so.
use documents_core::{ods, xlsx};
use std::io::Write;

fn book(calc: &str, cells: &str) -> xlsx::Workbook {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in [
        ("[Content_Types].xml", "<Types/>".to_string()),
        ("xl/workbook.xml", format!("<workbook xmlns:r=\"r\"><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets>{calc}</workbook>")),
        ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Type=\"t/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".into()),
        ("xl/worksheets/sheet1.xml", format!("<worksheet><sheetData><row r=\"1\">{cells}</row></sheetData></worksheet>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    xlsx::read(&z.finish().unwrap().into_inner()).unwrap()
}

const FEE: &str = "<c r=\"A1\"><v>1000</v></c><c r=\"B1\"><f>C1*0.1</f></c><c r=\"C1\"><f>A1+B1</f></c>";

#[test]
fn a_fee_on_the_total_with_the_fee_settles() {
    let see = |wb: &xlsx::Workbook| -> Vec<f64> { (1..3).map(|c| wb.sheets[0].shown_in(0, c, &wb.sheets).parse().unwrap_or(f64::NAN)).collect() };
    let off = book("", FEE);
    assert_eq!(off.sheets[0].shown_in(0, 1, &off.sheets), "#CIRC!");
    let on = book("<calcPr iterate=\"1\" iterateCount=\"50\" iterateDelta=\"1E-6\"/>", FEE);
    let near = |v: Vec<f64>| assert!((v[0] - 1000.0 / 9.0).abs() < 1e-4 && (v[1] - 10_000.0 / 9.0).abs() < 1e-4, "{v:?}");
    near(see(&on));
    near(see(&xlsx::read(&xlsx::write(&on).unwrap()).unwrap()));
    // An OpenDocument file has the rule too, and gives it to an Excel file.
    let o = ods::read(&ods::write(&on).unwrap()).unwrap();
    assert_eq!(o.sheets[0].rules.rounds, Some((50, 1e-6)));
    near(see(&xlsx::read(&xlsx::write(&o).unwrap()).unwrap()));
}

#[test]
fn a_cell_that_reads_itself_keeps_its_last_value() {
    // The usual way to keep the time of an entry: B1 keeps what it has.
    let mut wb = book("<calcPr iterate=\"1\"/>", "<c r=\"B1\" t=\"str\"><f>IF(A1&lt;&gt;\"\",IF(B1=\"\",C1,B1),\"\")</f><v></v></c><c r=\"C1\"><v>5</v></c>");
    let s = &mut wb.sheets[0];
    assert_eq!(s.shown(0, 1), "");
    s.set(0, 0, "x");
    assert_eq!(s.shown(0, 1), "5");
    s.set(0, 2, "6");
    assert_eq!(s.shown(0, 1), "5", "the first value stays");
}
