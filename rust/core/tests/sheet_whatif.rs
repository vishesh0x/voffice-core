//! What-if tables calculate, and stay data tables in an Excel file.
use documents_core::{ods, parse_ref, xlsx, Sheet};
use std::io::{Read, Write};

fn part(file: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn see(s: &Sheet, cells: &str) -> String {
    cells.split(' ').map(|a| { let (r, c) = parse_ref(a).unwrap(); s.shown_in(r, c, std::slice::from_ref(s)) }).collect::<Vec<_>>().join(" ")
}

#[test]
fn data_tables_of_excel_calculate_and_go_back() {
    // C2 = A2*B2 through D2. B5:B6 put the values of A5:A6 in A2; E5:F5 those of E4:F4 in B2; B9:C10 do both.
    let cell = |at: &str, x: &str| format!("<c r=\"{at}\">{x}</c>");
    let rows: Vec<(u32, String)> = vec![
        (2, cell("A2", "<v>2</v>") + &cell("B2", "<v>10</v>") + &cell("C2", "<f>D2+0</f>") + &cell("D2", "<f>A2*B2</f>")),
        (4, cell("B4", "<f>C2</f>") + &cell("E4", "<v>7</v>") + &cell("F4", "<v>8</v>")),
        (5, cell("A5", "<v>3</v>") + &cell("B5", "<f t=\"dataTable\" ref=\"B5:B6\" dt2D=\"0\" dtr=\"0\" r1=\"A2\"/><v>1</v>") + &cell("D5", "<f>C2</f>") + &cell("E5", "<f t=\"dataTable\" ref=\"E5:F5\" dt2D=\"0\" dtr=\"1\" r1=\"B2\"/><v>1</v>") + &cell("F5", "<v>1</v>")),
        (6, cell("A6", "<v>4</v>") + &cell("B6", "<v>1</v>")),
        (8, cell("A8", "<f>C2</f>") + &cell("B8", "<v>5</v>") + &cell("C8", "<v>6</v>")),
        (9, cell("A9", "<v>1</v>") + &cell("B9", "<f t=\"dataTable\" ref=\"B9:C10\" dt2D=\"1\" dtr=\"1\" r1=\"B2\" r2=\"A2\"/><v>1</v>") + &cell("C9", "<v>1</v>")),
        (10, cell("A10", "<v>100</v>") + &cell("B10", "<v>1</v>") + &cell("C10", "<v>1</v>")),
    ];
    let sheet: String = rows.iter().map(|(r, x)| format!("<row r=\"{r}\">{x}</row>")).collect();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in [
        ("[Content_Types].xml", "<Types/>".to_string()),
        ("xl/workbook.xml", "<workbook xmlns:r=\"r\"><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>".into()),
        ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Type=\"t/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".into()),
        ("xl/worksheets/sheet1.xml", format!("<worksheet><sheetData>{sheet}</sheetData></worksheet>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    let mut wb = xlsx::read(&z.finish().unwrap().into_inner()).unwrap();
    let all = "C2 B5 B6 E5 F5 B9 C9 B10 C10 C2";
    assert_eq!(see(&wb.sheets[0], all), "20 30 40 14 16 5 6 500 600 20");
    let x = part(&xlsx::write(&wb).unwrap(), "xl/worksheets/sheet1.xml");
    for t in ["<c r=\"B5\"><f t=\"dataTable\" ref=\"B5:B6\" dt2D=\"0\" dtr=\"0\" r1=\"A2\"/><v>30</v></c>", "<c r=\"B6\"><v>40</v></c>", "ref=\"E5:F5\" dt2D=\"0\" dtr=\"1\" r1=\"B2\"", "ref=\"B9:C10\" dt2D=\"1\" dtr=\"1\" r1=\"B2\" r2=\"A2\"", "<c r=\"C10\"><v>600</v></c>"] {
        assert!(x.contains(t), "{t} in {x}");
    }
    assert!(!x.contains("MULTIPLE"), "{x}");
    let o = ods::write(&wb).unwrap();
    assert!(part(&o, "content.xml").contains("of:=MULTIPLE.OPERATIONS([.B$4];[.$A$2];[.$A5])"), "{}", part(&o, "content.xml"));
    assert_eq!(see(&ods::read(&o).unwrap().sheets[0], all), "20 30 40 14 16 5 6 500 600 20");
    // A new row and a new value: the tables follow.
    wb.sheets[0].insert_row(0);
    wb.sheets[0].set(2, 1, "20");
    assert_eq!(see(&wb.sheets[0], "B6 B7 B10 C11"), "60 80 5 600");
    // An empty cell of the input is a cell too.
    wb.sheets[0].set(2, 0, "");
    assert_eq!(see(&wb.sheets[0], "C3 B6"), "0 60");
}
