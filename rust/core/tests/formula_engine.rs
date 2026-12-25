//! The formula engine's grammar: array math, array constants, percent, spilled arrays, whole columns, LET and LAMBDA.
use documents_core::{parse_ref, Book, Sheet};

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (a, v) in cells {
        let (r, c) = parse_ref(a).unwrap();
        s.set(r, c, v);
    }
    s
}

fn shown(s: &Sheet, a: &str) -> String {
    let (r, c) = parse_ref(a).unwrap();
    s.display(r, c)
}

fn one(f: &str) -> String {
    shown(&sheet(&[("Z1", f)]), "Z1")
}

#[test]
fn array_math() {
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "10"), ("B2", "20"), ("B3", "30"),
        ("C1", "=SUMPRODUCT((A1:A3>1)*B1:B3)"), ("C2", "=SUM(A1:A3*B1:B3)"), ("C3", "=SUM((A1:A3=2)+0)"), ("C4", "=SUM(-A1:A3)"),
        ("C5", "=SUM(A1:A3^2)"), ("C6", "=SUM(ABS(-A1:A3))")]);
    assert_eq!(shown(&s, "C1"), "50");
    assert_eq!(shown(&s, "C2"), "140");
    assert_eq!(shown(&s, "C3"), "1");
    assert_eq!(shown(&s, "C4"), "-6");
    assert_eq!(shown(&s, "C5"), "14");
    assert_eq!(shown(&s, "C6"), "6");
}

#[test]
fn array_constants_percent_and_quotes() {
    assert_eq!(one("=SUM({1,2,3})"), "6");
    assert_eq!(one("=SUM({1,2;3,4})"), "10");
    assert_eq!(one("=ROWS({1,2;3,4})"), "2");
    assert_eq!(one("=SUM({-1,2.5})"), "1.5");
    assert_eq!(one("=50%"), "0.5");
    assert_eq!(one("=200*10%"), "20");
    assert_eq!(one("=\"say \"\"hi\"\"\""), "say \"hi\"");
    assert_eq!(one("=IF(TRUE,,2)"), "0");
    assert_eq!(one("=SUM({1,2}*{3;4})"), "21");
}

#[test]
fn spilled_arrays() {
    let s = sheet(&[("A1", "={1,2,3}"), ("A3", "=B1+C1"), ("E1", "={1;2}*10"), ("F5", "=SUM(E1#)"), ("G1", "=E1:E2")]);
    assert_eq!(shown(&s, "A1"), "1");
    assert_eq!(shown(&s, "B1"), "2");
    assert_eq!(shown(&s, "C1"), "3");
    assert_eq!(shown(&s, "A3"), "5");
    assert_eq!(shown(&s, "E2"), "20");
    assert_eq!(shown(&s, "F5"), "30");
    assert_eq!(shown(&s, "G2"), "20");
    // A cell in the way.
    let s = sheet(&[("A1", "={1,2,3}"), ("C1", "x")]);
    assert_eq!(shown(&s, "A1"), "#SPILL!");
    assert_eq!(shown(&s, "B1"), "");
    // A formula above the array reads it (a second round of evaluation).
    let s = sheet(&[("A1", "=B5+1"), ("B4", "={7;8}")]);
    assert_eq!(shown(&s, "A1"), "9");
}

#[test]
fn spilled_cells_come_back_with_formula_values() {
    let mut b = Book::new(false);
    b.reset(&["S".to_string()]);
    b.set_cells(0, [(0, 0, "={1,2}".to_string())]);
    let v = b.formula_values(0);
    assert_eq!(v.len(), 2);
    assert_eq!((v[1].0, v[1].1), (0, 1));
}

#[test]
fn whole_columns_and_rows() {
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A5", "3"), ("B1", "4"), ("D1", "=SUM(A:A)"), ("D2", "=SUM($A:$B)"), ("D3", "=SUM(1:1)")]);
    assert_eq!(shown(&s, "D1"), "6");
    assert_eq!(shown(&s, "D2"), "10");
    // Row 1 holds A1, B1 and D1 itself: D3 reads D1.
    assert_eq!(shown(&s, "D3"), "11");
}

#[test]
fn let_and_lambda() {
    assert_eq!(one("=LET(x, 2, y, x*3, x+y)"), "8");
    assert_eq!(one("=LET(x,2,LET(x,5,x)+x)"), "7");
    assert_eq!(one("=LAMBDA(a, b, a*b)(6, 7)"), "42");
    assert_eq!(one("=LET(sq, LAMBDA(n, n*n), sq(9))"), "81");
    assert_eq!(one("=LET(x, 1/0, IFERROR(x, \"bad\"))"), "bad");
    assert_eq!(one("=LAMBDA(a, a)"), "#CALC!");
}

#[test]
fn workbook_names() {
    let mut b = Book::new(false);
    b.reset(&["Data".to_string(), "Calc".to_string()]);
    b.set_cells(0, [(0, 0, "5".to_string()), (1, 0, "6".to_string())]);
    b.set_cells(1, [(0, 0, "=SUM(Sales)*Rate".to_string()), (1, 0, "=Twice(4)".to_string())]);
    b.set_names(vec![("Sales".into(), "Data!$A$1:$A$2".into()), ("Rate".into(), "=2".into()), ("Twice".into(), "=LAMBDA(x, x*2)".into())]);
    assert_eq!(b.value(1, 0, 0).display(), "22");
    assert_eq!(b.value(1, 1, 0).display(), "8");
}

#[test]
fn text_numbers_near_equal_numbers_and_week_days() {
    let v = one;
    for (f, want) in [
        ("=\"50%\"*4", "2"),
        ("=\"$1,200\"+1", "1201"),
        ("=\"2024-03-15\"+1", "45367"),
        ("=\"abc\"+1", "#VALUE!"),
        ("=\"\"+1", "#VALUE!"),
        ("=0.1+0.2=0.3", "TRUE"),
        ("=1.1-1-0.1", "0"),
        ("=4503599627370497=4503599627370496", "FALSE"),
        ("=1.0000001=1", "FALSE"),
        // 15 March 2024 is a Friday.
        ("=WEEKDAY(45366)", "6"),
        ("=WEEKDAY(45366,2)", "5"),
        ("=WEEKDAY(45366,3)", "4"),
        ("=WEEKDAY(45366,13)", "3"),
        ("=WEEKDAY(45366,16)", "7"),
        ("=WEEKDAY(45366,4)", "#NUM!"),
        ("=ROUNDSIG(12345.678,3)", "12300"),
        ("=ROUNDSIG(-0.0012345,2)", "-0.0012"),
        ("=ASC(\"ＡＢ　ガパヴ”\")", "AB ｶﾞﾊﾟｳﾞ\""),
        ("=DBCS(\"AB ｶﾞﾊﾟｳﾞ\")", "ＡＢ　ガパヴ"),
    ] {
        assert_eq!(v(f), want, "{f}");
    }
}

/// A workbook with the table Sales in A1:C4: a header, two rows and a row of totals.
fn sales(formula: &str) -> documents_core::xlsx::Workbook {
    use documents_core::platform_logic::{zip_read, zip_write};
    let mut s = sheet(&[("A1", "Item"), ("B1", "Unit price"), ("C1", "Count"), ("A2", "Pen"), ("B2", "2"), ("C2", "10"), ("A3", "Ink"), ("B3", "5"), ("C3", "4"), ("A4", "Total"), ("C4", "14")]);
    s.name = "Data".into();
    let mut t = sheet(&[("A1", formula), ("A2", "x")]);
    t.name = "Out".into();
    let mut z = zip_read(&documents_core::xlsx::write(&documents_core::xlsx::Workbook { sheets: vec![s, t] }).unwrap()).unwrap();
    let table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Sales" displayName="Sales" ref="A1:C4" totalsRowCount="1"><autoFilter ref="A1:C3"/><tableColumns count="3"><tableColumn id="1" name="Item"/><tableColumn id="2" name="Unit price"/><tableColumn id="3" name="Count"/></tableColumns></table>"#;
    for (n, b) in &mut z {
        let mut x = String::from_utf8_lossy(b).into_owned();
        if n == "xl/worksheets/sheet1.xml" {
            x = x.replace("</worksheet>", r#"<tableParts count="1"><tablePart xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rT"/></tableParts></worksheet>"#);
        } else if n == "[Content_Types].xml" {
            x = x.replace("</Types>", r#"<Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/></Types>"#);
        } else {
            continue;
        }
        *b = x.into_bytes();
    }
    z.push(("xl/tables/table1.xml".into(), table.as_bytes().to_vec()));
    z.push(("xl/worksheets/_rels/sheet1.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rT" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#.to_vec()));
    let (names, parts): (Vec<_>, Vec<_>) = z.into_iter().unzip();
    documents_core::xlsx::read(&zip_write(&names, &parts).unwrap().0).unwrap()
}

#[test]
fn excel_tables_in_formulas() {
    for (f, want) in [
        ("=SUM(Sales[Count])", "14"),
        ("=SUM(sales[count])", "14"),
        ("=SUM(Sales[[Unit price]:[Count]])", "21"),
        ("=Sales[[#Totals],[Count]]", "14"),
        ("=Sales[[#Headers],[Unit price]]", "Unit price"),
        ("=ROWS(Sales[#All])", "4"),
        ("=ROWS(Sales)", "2"),
        ("=ROW(Sales[[#Totals],[Count]])", "4"),
        ("=SUMIF(Sales[Item],\"Ink\",Sales[Count])", "4"),
        ("=SUMPRODUCT(Sales[Unit price]*Sales[Count])", "40"),
        ("=INDEX(Sales[Item],MATCH(5,Sales[Unit price],0))", "Ink"),
        ("=SUM(Sales[Gone])", "#REF!"),
        ("=Sales[@Count]", "#VALUE!"),
    ] {
        let mut wb = sales("=1");
        wb.sheets[1].set(0, 0, f);
        assert_eq!(wb.sheets[1].shown_in(0, 0, &wb.sheets), want, "{f}");
    }
    // In the table itself, with the names as a person types them and as a file has them.
    for f in ["=[@[Unit price]]*[@Count]", "=Sales[[#This Row],[Unit price]]*Sales[@Count]", "=PRODUCT(Sales[@[Unit price]:[Count]])"] {
        let mut wb = sales("=1");
        wb.sheets[0].set(2, 0, f);
        assert_eq!(wb.sheets[0].shown_in(2, 0, &wb.sheets), "20", "{f}");
        let z = documents_core::platform_logic::zip_read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
        let x = String::from_utf8(z.into_iter().find(|p| p.0 == "xl/worksheets/sheet1.xml").unwrap().1).unwrap();
        assert!(!x.contains("[@"), "{x}");
    }
}

fn three_sheets() -> Vec<Sheet> {
    let mut l: Vec<Sheet> = [("Jan", "1"), ("Feb", "2"), ("Mar 24", "4")]
        .iter()
        .map(|(n, v)| {
            let mut s = sheet(&[("A1", v), ("B1", "10")]);
            s.name = n.to_string();
            s.own_names = vec![("Rate".into(), format!("'{n}'!$A$1"))];
            s
        })
        .collect();
    for (r, f) in ["=SUM(Jan:Feb!A1)", "=SUM('Jan:Mar 24'!A1:B1)", "=AVERAGE(Jan:Feb!A1)", "=Rate*3", "=Feb!Rate", "='Mar 24'!Rate+1", "=SUM(Jan:Gone!A1)", "=COUNT(Jan:Feb!A:A)"].iter().enumerate() {
        l[2].set(r as u32 + 4, 0, f);
    }
    l
}

#[test]
fn ranges_over_sheets_and_names_of_one_sheet() {
    let want = ["3", "37", "1.5", "12", "2", "5", "#REF!", "2"];
    let check = |l: &[Sheet]| {
        let got: Vec<String> = (0..want.len()).map(|r| l[2].shown_in(r as u32 + 4, 0, l)).collect();
        assert_eq!(got, want);
    };
    let l = three_sheets();
    check(&l);
    let wb = documents_core::xlsx::Workbook { sheets: l };
    let mut x = documents_core::xlsx::read(&documents_core::xlsx::write(&wb).unwrap()).unwrap();
    let mut o = documents_core::ods::read(&documents_core::ods::write(&wb).unwrap()).unwrap();
    for wb in [&mut x, &mut o] {
        assert_eq!(wb.sheets[1].own_names.len(), 1);
        assert!(wb.sheets[1].names.is_empty());
        // Values that the file has are not enough: the formulas are calculated here.
        for r in 0..want.len() as u32 {
            let f = wb.sheets[2].raw(r + 4, 0).to_string();
            wb.sheets[2].set(r + 4, 0, &f);
        }
        check(&wb.sheets);
    }
    // A row that comes in moves the names too.
    let mut b = Book::new(false);
    b.sheets = three_sheets();
    b.insert_row(1, 0);
    assert_eq!(b.sheets[1].own_names[0].1, "'Feb'!$A$2");
}

/// Writes the sample for a look in another office suite: `VOFFICE_OUT=dir cargo test -- --ignored`.
#[test]
#[ignore = "writes files"]
fn write_the_samples() {
    let Ok(dir) = std::env::var("VOFFICE_OUT") else { return };
    let wb = documents_core::xlsx::Workbook { sheets: three_sheets() };
    std::fs::write(format!("{dir}/three.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
    std::fs::write(format!("{dir}/three.ods"), documents_core::ods::write(&wb).unwrap()).unwrap();
    let mut wb = sales("=SUM(Sales[Count])");
    wb.sheets[0].set(2, 0, "=[@[Unit price]]*[@Count]");
    std::fs::write(format!("{dir}/sales.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
}
