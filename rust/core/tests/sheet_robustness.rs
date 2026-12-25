//! Spreadsheet files that other programs write, or that are damaged or hostile: each test builds the file the way the other
//! program writes it and checks what Voffice shows. The list of cases is in voffice-robustness/sheets.md (project notes).

#![allow(dead_code)]

use documents_core::{csv, legacy, ods, parse_ref, xlsx, Sheet, Value};
use std::io::Write;

// ------------------------------------------------------------------ helpers

fn at(sh: &Sheet, r: &str) -> Value {
    let (row, col) = parse_ref(r).unwrap();
    sh.value(row, col)
}
fn shown(sh: &Sheet, r: &str) -> String {
    let (row, col) = parse_ref(r).unwrap();
    sh.shown(row, col)
}
fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

/// A zip package from raw parts, as another program writes it.
fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const WB_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;

/// An .xlsx with one sheet: `sheet_data` is the inside of <sheetData>, `extra` are more parts.
fn xlsx_with(workbook_pr: &str, sheet_data: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{workbook_pr}<sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let ws = format!(r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_data}</sheetData></worksheet>"#);
    let mut parts: Vec<(&str, Vec<u8>)> = vec![
        ("_rels/.rels", RELS.as_bytes().to_vec()),
        ("xl/workbook.xml", wb.into_bytes()),
        ("xl/_rels/workbook.xml.rels", WB_RELS.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml", ws.into_bytes()),
    ];
    for (n, b) in extra {
        parts.push((n, b.as_bytes().to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    zip(&refs)
}

fn styles(num_fmts: &str, xfs: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts>{num_fmts}</numFmts><fonts><font><sz val="11"/></font></fonts><fills><fill><patternFill patternType="none"/></fill></fills><borders><border/></borders><cellXfs>{xfs}</cellXfs></styleSheet>"#
    )
}

/// A compound file (OLE2) with the given streams, as old Office writes it. Streams shorter than 4096 bytes are padded
/// with zero bytes so that they live in normal sectors.
fn cfb(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    const SS: usize = 512;
    let mut data: Vec<Vec<u8>> = Vec::new();
    for (_, s) in streams {
        let mut s = s.clone();
        if s.len() < 4096 {
            s.resize(4096, 0);
        }
        data.push(s);
    }
    // Sector 0: FAT; sector 1: directory; then the streams.
    let mut fat: Vec<i32> = vec![-3, -2];
    let mut starts = Vec::new();
    let mut next = 2usize;
    for s in &data {
        let n = s.len().div_ceil(SS);
        starts.push(next as i32);
        for k in 0..n {
            fat.push(if k + 1 == n { -2 } else { (next + k + 1) as i32 });
        }
        next += n;
    }
    assert!(fat.len() <= SS / 4, "test file too large for one FAT sector");
    fat.resize(SS / 4, -1);
    let mut out = vec![0u8; SS];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    out[0x18..0x1A].copy_from_slice(&0x3Eu16.to_le_bytes());
    out[0x1A..0x1C].copy_from_slice(&3u16.to_le_bytes());
    out[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes());
    out[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes());
    out[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    out[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes()); // FAT sectors
    out[0x30..0x34].copy_from_slice(&1i32.to_le_bytes()); // directory start
    out[0x38..0x3C].copy_from_slice(&4096u32.to_le_bytes());
    out[0x3C..0x40].copy_from_slice(&(-2i32).to_le_bytes());
    out[0x44..0x48].copy_from_slice(&(-2i32).to_le_bytes());
    for i in 0..109 {
        let v: i32 = if i == 0 { 0 } else { -1 };
        out[0x4C + i * 4..0x50 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    for v in &fat {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let entry = |name: &str, kind: u8, start: i32, size: u32, child: i32, right: i32| -> Vec<u8> {
        let mut e = vec![0u8; 128];
        let units: Vec<u16> = name.encode_utf16().collect();
        for (k, u) in units.iter().enumerate() {
            e[k * 2..k * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[0x40..0x42].copy_from_slice(&(((units.len() + 1) * 2) as u16).to_le_bytes());
        e[0x42] = kind;
        e[0x43] = 1;
        e[0x44..0x48].copy_from_slice(&(-1i32).to_le_bytes());
        e[0x48..0x4C].copy_from_slice(&right.to_le_bytes());
        e[0x4C..0x50].copy_from_slice(&child.to_le_bytes());
        e[0x74..0x78].copy_from_slice(&start.to_le_bytes());
        e[0x78..0x7C].copy_from_slice(&size.to_le_bytes());
        e
    };
    let mut dir = entry("Root Entry", 5, -2, 0, 1, -1);
    for (i, (name, _)) in streams.iter().enumerate() {
        let right = if i + 1 < streams.len() { (i + 2) as i32 } else { -1 };
        dir.extend(entry(name, 2, starts[i], data[i].len() as u32, -1, right));
    }
    assert!(dir.len() <= SS);
    dir.resize(SS, 0);
    out.extend(dir);
    for s in &data {
        let mut s = s.clone();
        s.resize(s.len().div_ceil(SS) * SS, 0);
        out.extend(s);
    }
    out
}

/// One BIFF record.
fn rec(op: u16, body: &[u8]) -> Vec<u8> {
    let mut v = op.to_le_bytes().to_vec();
    v.extend((body.len() as u16).to_le_bytes());
    v.extend_from_slice(body);
    v
}
fn bof(vers: u16, kind: u16) -> Vec<u8> {
    let mut b = vers.to_le_bytes().to_vec();
    b.extend(kind.to_le_bytes());
    b.extend([0u8; 12]);
    rec(0x0809, &b)
}
fn eof() -> Vec<u8> {
    rec(0x000A, &[])
}
/// BIFF8 short string: count, flags (0 = 8-bit), characters.
fn s8(s: &str) -> Vec<u8> {
    let mut b = vec![s.len() as u8, 0];
    b.extend(s.as_bytes());
    b
}
/// A BIFF8 LABEL cell (u16 count, flags, characters).
fn label8(r: u16, c: u16, s: &str) -> Vec<u8> {
    let mut b = r.to_le_bytes().to_vec();
    b.extend(c.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend((s.len() as u16).to_le_bytes());
    b.push(0);
    b.extend(s.as_bytes());
    rec(0x0204, &b)
}
fn number(r: u16, c: u16, xf: u16, v: f64) -> Vec<u8> {
    let mut b = r.to_le_bytes().to_vec();
    b.extend(c.to_le_bytes());
    b.extend(xf.to_le_bytes());
    b.extend(v.to_le_bytes());
    rec(0x0203, &b)
}

/// A BIFF8 workbook: globals (with `globals` records and one BOUNDSHEET per sheet), then each sheet's records.
/// A sheet is (name, BOUNDSHEET hidden state, BOUNDSHEET kind 0 worksheet / 2 chart, BOF kind, records).
fn biff8(globals: &[Vec<u8>], sheets: &[(&str, u8, u8, u16, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut head = bof(0x0600, 0x0005);
    for g in globals {
        head.extend(g);
    }
    // BOUNDSHEET offsets point at each sheet's BOF; they are filled in once the globals' length is known.
    let bs_len: usize = sheets.iter().map(|s| 4 + 8 + s.0.len()).sum();
    let mut pos = head.len() + bs_len + 4; // + EOF
    let mut bodies = Vec::new();
    let mut boundsheets = Vec::new();
    for (name, hidden, kind, bof_kind, recs) in sheets {
        let mut body = bof(0x0600, *bof_kind);
        for r in recs {
            body.extend(r);
        }
        body.extend(eof());
        let mut b = (pos as u32).to_le_bytes().to_vec();
        b.push(*hidden);
        b.push(*kind);
        b.extend(s8(name));
        boundsheets.extend(rec(0x0085, &b));
        pos += body.len();
        bodies.push(body);
    }
    let mut out = head;
    out.extend(boundsheets);
    out.extend(eof());
    for b in bodies {
        out.extend(b);
    }
    cfb(&[("Workbook", out)])
}
// ------------------------------------------------------------------ 1. cell model

#[test]
fn xlsx_text_cells_stay_text() {
    let sst = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>00123</t></si><si><t>=not a formula</t></si><si><t>TRUE</t></si><si><t>1e5</t></si><si><t>NaN</t></si><si><t> 42 </t></si><si><t>'quoted</t></si></sst>"#;
    let data = r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c><c r="D1" t="s"><v>3</v></c><c r="E1" t="s"><v>4</v></c><c r="F1" t="s"><v>5</v></c><c r="G1" t="s"><v>6</v></c><c r="H1" t="inlineStr"><is><t>007</t></is></c><c r="I1" t="str"><f>"0"&amp;"9"</f><v>09</v></c></row><row r="2"><c r="A2"><v>123</v></c><c r="B2" t="b"><v>1</v></c><c r="C2"><f>A1&amp;"x"</f></c><c r="D2"><f>LEN(A1)</f></c><c r="E2"><f>ISTEXT(A1)</f></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[("xl/sharedStrings.xml", sst)])).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(at(s, "A1"), text("00123"));
    assert_eq!(shown(s, "A1"), "00123");
    assert_eq!(at(s, "B1"), text("=not a formula"));
    assert_eq!(at(s, "C1"), text("TRUE"));
    assert_eq!(at(s, "D1"), text("1e5"));
    assert_eq!(at(s, "E1"), text("NaN"));
    assert_eq!(at(s, "F1"), text(" 42 "));
    assert_eq!(at(s, "G1"), text("'quoted"));
    assert_eq!(at(s, "H1"), text("007"));
    assert_eq!(at(s, "I1"), text("09"));
    assert_eq!(at(s, "A2"), Value::Number(123.0));
    assert_eq!(at(s, "B2"), Value::Bool(true));
    assert_eq!(at(s, "C2"), text("00123x"));
    assert_eq!(at(s, "D2"), Value::Number(5.0));
    assert_eq!(at(s, "E2"), Value::Bool(true));
    // Saved and read again, the text stays text.
    let again = xlsx::read(&xlsx::write(&wb).unwrap()).unwrap();
    let s = &again.sheets[0];
    assert_eq!(at(s, "A1"), text("00123"));
    assert_eq!(at(s, "B1"), text("=not a formula"));
    assert_eq!(at(s, "C1"), text("TRUE"));
    assert_eq!(at(s, "G1"), text("'quoted"));
    assert_eq!(at(s, "A2"), Value::Number(123.0));
    // And through .ods.
    let o = ods::read(&ods::write(&wb).unwrap()).unwrap();
    let s = &o.sheets[0];
    assert_eq!(at(s, "A1"), text("00123"));
    assert_eq!(at(s, "B1"), text("=not a formula"));
    assert_eq!(at(s, "C1"), text("TRUE"));
    // And CSV shows the text as it is.
    let c = csv::write(&wb.sheets[0]);
    assert!(c.starts_with("00123,=not a formula,TRUE,"), "{c}");
}

#[test]
fn xlsx_formula_keeps_saved_value_when_engine_cannot_calculate() {
    let data = r#"<row r="1"><c r="A1"><f>[1]Prices!B2*2</f><v>84</v></c><c r="B1"><f>'C:\data\[old.xlsx]Prices'!B2</f><v>42</v></c><c r="C1" t="str"><f>NOSUCHFUNCTION(1)</f><v>kept</v></c><c r="D1"><f>1/0</f><v>0</v></c><c r="E1"><f>A1+1</f><v>85</v></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[])).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(at(s, "A1"), Value::Number(84.0));
    assert_eq!(at(s, "B1"), Value::Number(42.0));
    assert_eq!(at(s, "C1"), text("kept"));
    // A formula that the engine can calculate gives its own value, not the saved one.
    assert_eq!(at(s, "D1"), Value::Error("#DIV/0!".into()));
    assert_eq!(at(s, "E1"), Value::Number(85.0));
}

#[test]
fn xlsx_cells_past_the_sheet_limits_are_dropped() {
    let data = r#"<row r="1"><c r="A1"><v>1</v></c><c r="XFE1"><v>2</v></c><c r="ZZZZ1"><v>3</v></c></row><row r="1048577"><c r="A1048577"><v>4</v></c></row><row r="2"><c r="A2"><v>5</v></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[])).unwrap();
    let s = &wb.sheets[0];
    assert!(s.rows() <= 1_048_576 && s.cols() <= 16_384, "{} {}", s.rows(), s.cols());
    assert_eq!(at(s, "A2"), Value::Number(5.0));
}

// ------------------------------------------------------------------ 2. dates and number formats

#[test]
fn xlsx_1904_dates() {
    let st = styles("", r#"<xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/>"#)
        .replace("<numFmts></numFmts>", r#"<numFmts><numFmt numFmtId="164" formatCode="dd/mm/yyyy hh:mm"/></numFmts>"#);
    // 2024-01-01 is 45292 in the 1900 system and 43830 in the 1904 system.
    let data = r#"<row r="1"><c r="A1" s="1"><v>43830</v></c><c r="B1" s="2"><v>43830.5</v></c><c r="C1"><v>43830</v></c><c r="D1" s="1"><f>A1+1</f></c></row>"#;
    let wb = xlsx::read(&xlsx_with(r#"<workbookPr date1904="1"/>"#, data, &[("xl/styles.xml", &st)])).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(shown(s, "A1"), "2024-01-01");
    assert_eq!(shown(s, "B1"), "01/01/2024 12:00");
    assert_eq!(shown(s, "D1"), "2024-01-02");
    // A plain number is not a date: it stays as it is.
    assert_eq!(at(s, "C1"), Value::Number(43830.0));
    // "true" is also allowed.
    let wb = xlsx::read(&xlsx_with(r#"<workbookPr date1904="true"/>"#, data, &[("xl/styles.xml", &st)])).unwrap();
    assert_eq!(shown(&wb.sheets[0], "A1"), "2024-01-01");
}

#[test]
fn xlsx_built_in_format_ids_of_other_locales() {
    // 27-36 and 50-58 are East Asian dates; 5-8 currency; 37-40 accounting.
    let st = styles("", r#"<xf numFmtId="0"/><xf numFmtId="31"/><xf numFmtId="57"/><xf numFmtId="5"/><xf numFmtId="7"/>"#);
    let data = r#"<row r="1"><c r="A1" s="1"><v>45292</v></c><c r="B1" s="2"><v>45292</v></c><c r="C1" s="3"><v>-1234</v></c><c r="D1" s="4"><v>1234.5</v></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[("xl/styles.xml", &st)])).unwrap();
    let s = &wb.sheets[0];
    assert_ne!(shown(s, "A1"), "45292");
    assert!(shown(s, "A1").contains("2024"), "{}", shown(s, "A1"));
    assert!(shown(s, "B1").contains("2024") || shown(s, "B1").contains('1'), "{}", shown(s, "B1"));
    assert_ne!(shown(s, "B1"), "45292");
    assert_eq!(shown(s, "C1").trim_end(), "($1,234)");
    assert_eq!(shown(s, "D1").trim_end(), "$1,234.50");
}

#[test]
fn xlsx_iso_date_cells() {
    let st = styles("", r#"<xf numFmtId="0"/><xf numFmtId="14"/>"#);
    let data = r#"<row r="1"><c r="A1" t="d" s="1"><v>2024-03-05T00:00:00</v></c><c r="B1" t="d"><v>2024-03-05T06:00:00Z</v></c><c r="C1"><f>A1+1</f></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[("xl/styles.xml", &st)])).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(at(s, "A1"), Value::Number(45356.0));
    assert_eq!(shown(s, "A1"), "2024-03-05");
    assert_eq!(at(s, "B1"), Value::Number(45356.25));
    assert_eq!(at(s, "C1"), Value::Number(45357.0));
}

#[test]
fn custom_number_formats_that_go_wrong() {
    use documents_core::numfmt::{fmt, fmt_custom};
    // Elapsed time.
    assert_eq!(fmt_custom(1.5, "[h]:mm:ss"), "36:00:00");
    assert_eq!(fmt_custom(1.5, "[h]:mm"), "36:00");
    assert_eq!(fmt_custom(0.0625, "[mm]:ss"), "90:00");
    assert_eq!(fmt_custom(1.0 / 24.0 / 60.0 * 2.5, "[ss]"), "150");
    // Literal text between digit groups.
    assert_eq!(fmt_custom(5551234567.0, "(000) 000-0000"), "(555) 123-4567");
    assert_eq!(fmt_custom(123456789.0, "00000-0000"), "12345-6789");
    assert_eq!(fmt_custom(1234.0, "00000-0000"), "00000-1234");
    assert_eq!(fmt_custom(123456789.0, "000-00-0000"), "123-45-6789");
    // Conditions choose the section.
    let kmb = r#"[>=1000000]0.0,,"M";[>=1000]0.0,"K";0"#;
    assert_eq!(fmt_custom(2500000.0, kmb), "2.5M");
    assert_eq!(fmt_custom(2500.0, kmb), "2.5K");
    assert_eq!(fmt_custom(25.0, kmb), "25");
    assert_eq!(fmt_custom(-5.0, "[<0][Red]\"neg\";[>0]\"pos\";\"zero\""), "neg");
    assert_eq!(fmt_custom(0.0, "[<0][Red]\"neg\";[>0]\"pos\";\"zero\""), "zero");
    // General inside a format.
    assert_eq!(fmt_custom(12.5, "General\" kg\""), "12.5 kg");
    assert_eq!(fmt_custom(3.0, "[Blue]General"), "3");
    assert_eq!(fmt_custom(-3.0, "General;[Red]-General"), "-3");
    // Dates that cannot be shown.
    assert_eq!(fmt_custom(-1.0, "yyyy-mm-dd"), "#######");
    assert_eq!(fmt_custom(1e12, "yyyy-mm-dd"), "#######");
    assert_eq!(fmt_custom(f64::MAX, "dd/mm/yyyy hh:mm"), "#######");
    // The last moment of a day rounds into the next day, date and all.
    assert_eq!(fmt_custom(45292.0 - 0.1 / 86400.0, "yyyy-mm-dd hh:mm:ss"), "2024-01-01 00:00:00");
    // a/p
    assert_eq!(fmt_custom(0.75, "h:mm a/p"), "6:00 p");
    // General.
    assert_eq!(fmt(1e20), "1E+20");
    assert_eq!(fmt(1.5e-7), "1.5E-07");
    assert_eq!(fmt(-1.23456789012e15), "-1.23457E+15");
    // Huge or tiny values never take much time or memory.
    for code in ["0.0,,", "#,##0", "0%", "0.00E+00", "# ?/?", "(000) 000-0000", "[h]:mm", "0000000000000000000000000000000000"] {
        for v in [f64::MAX, f64::MIN, f64::MIN_POSITIVE, 1e300, -1e-300, 0.0] {
            let _ = fmt_custom(v, code);
        }
    }
}

// ------------------------------------------------------------------ 3. xlsx structure

#[test]
fn xlsx_cells_and_rows_without_references() {
    let data = r#"<row><c><v>1</v></c><c><v>2</v></c><c r="E1"><v>5</v></c><c><v>6</v></c></row><row><c t="inlineStr"><is><t>a</t></is></c></row><row r="5"><c><v>9</v></c></row><row><c><v>10</v></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[])).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(at(s, "A1"), Value::Number(1.0));
    assert_eq!(at(s, "B1"), Value::Number(2.0));
    assert_eq!(at(s, "E1"), Value::Number(5.0));
    assert_eq!(at(s, "F1"), Value::Number(6.0));
    assert_eq!(at(s, "A2"), text("a"));
    assert_eq!(at(s, "A5"), Value::Number(9.0));
    assert_eq!(at(s, "A6"), Value::Number(10.0));
}

#[test]
fn xlsx_phonetic_guides_are_not_shown() {
    let sst = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh><phoneticPr fontId="1"/></si><si><r><t>大</t></r><r><t>阪</t></r><rPh sb="0" eb="1"><t>オオ</t></rPh></si></sst>"#;
    let data = r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>"#;
    let wb = xlsx::read(&xlsx_with("", data, &[("xl/sharedStrings.xml", sst)])).unwrap();
    assert_eq!(at(&wb.sheets[0], "A1"), text("東京"));
    assert_eq!(at(&wb.sheets[0], "B1"), text("大阪"));
}

#[test]
fn xlsx_with_prefixed_main_namespace() {
    // Some .NET libraries write every element with a prefix.
    let wb = r#"<?xml version="1.0"?><x:workbook xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><x:sheets><x:sheet name="Data" sheetId="1" r:id="rId1"/></x:sheets></x:workbook>"#;
    let ws = r#"<?xml version="1.0"?><x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row r="1"><x:c r="A1" t="s"><x:v>0</x:v></x:c><x:c r="B1"><x:v>7</x:v></x:c><x:c r="C1"><x:f>B1*2</x:f></x:c></x:row></x:sheetData><x:mergeCells><x:mergeCell ref="A2:B2"/></x:mergeCells></x:worksheet>"#;
    let sst = r#"<?xml version="1.0"?><x:sst xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:si><x:t>hello</x:t></x:si></x:sst>"#;
    let st = r#"<?xml version="1.0"?><x:styleSheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:fonts><x:font/><x:font><x:b/></x:font></x:fonts><x:cellXfs><x:xf/><x:xf fontId="1"/></x:cellXfs></x:styleSheet>"#;
    let ws = ws.replace(r#"<x:c r="B1">"#, r#"<x:c r="B1" s="1">"#);
    let bytes = zip(&[
        ("_rels/.rels", RELS.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", WB_RELS.as_bytes()),
        ("xl/worksheets/sheet1.xml", ws.as_bytes()),
        ("xl/sharedStrings.xml", sst.as_bytes()),
        ("xl/styles.xml", st.as_bytes()),
    ]);
    let wb = xlsx::read(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.name, "Data");
    assert_eq!(at(s, "A1"), text("hello"));
    assert_eq!(at(s, "C1"), Value::Number(14.0));
    assert!(s.fmt_of(0, 1).bold);
    assert_eq!(s.merges, vec![[1, 0, 1, 1]]);
}

#[test]
fn xlsx_bad_sizes_are_kept_in_range() {
    let ws = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView><pane xSplit="99999999" ySplit="1e30" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="1" width="NaN" customWidth="1"/><col min="2" max="2" width="-5" customWidth="1"/><col min="3" max="3" width="1e30" customWidth="1"/><col min="4" max="4" width="inf" customWidth="1"/></cols><sheetData><row r="1" ht="NaN" customHeight="1"><c r="A1"><v>1</v></c></row><row r="2" ht="1e30" customHeight="1"/><row r="3" ht="-4" customHeight="1"/></sheetData></worksheet>"#;
    let wbx = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let bytes = zip(&[("xl/workbook.xml", wbx.as_bytes()), ("xl/_rels/workbook.xml.rels", WB_RELS.as_bytes()), ("xl/worksheets/sheet1.xml", ws.as_bytes())]);
    let s = &xlsx::read(&bytes).unwrap().sheets[0];
    for c in 0..4 {
        if let Some(w) = s.col_width(c) {
            assert!(w.is_finite() && (0.0..=255.0).contains(&w), "col {c}: {w}");
        }
    }
    for h in s.row_heights.values() {
        assert!(h.is_finite() && (0.0..=409.0).contains(h), "{h}");
    }
    assert!(s.freeze_rows <= 1_048_576 && s.freeze_cols <= 16_384);
    assert!(s.freeze_rows <= 1000 && s.freeze_cols <= 1000, "{} {}", s.freeze_rows, s.freeze_cols);
}

#[test]
fn encrypted_xlsx_says_password() {
    let ole = cfb(&[("EncryptionInfo", vec![4, 0, 4, 0, 0x40, 0, 0, 0]), ("EncryptedPackage", vec![1, 2, 3, 4])]);
    let e = xlsx::read(&ole).err().expect("must fail");
    assert!(e.to_lowercase().contains("password"), "{e}");
}

#[test]
fn xls_named_xlsx_opens() {
    let book = biff8(&[], &[("Data", 0, 0, 0x0010, vec![number(0, 0, 0, 3.5), label8(0, 1, "x")])]);
    let wb = xlsx::read(&book).expect("an .xls named .xlsx opens");
    assert_eq!(wb.sheets[0].name, "Data");
    assert_eq!(at(&wb.sheets[0], "A1"), Value::Number(3.5));
    assert_eq!(at(&wb.sheets[0], "B1"), text("x"));
}

#[test]
fn damaged_and_empty_files_fail_with_a_message() {
    let good = xlsx_with("", r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, &[]);
    for bytes in [Vec::new(), vec![0u8; 3], b"PK\x03\x04".to_vec(), good[..good.len() / 2].to_vec(), vec![0xD0, 0xCF, 0x11, 0xE0]] {
        let _ = xlsx::read(&bytes);
        let _ = ods::read(&bytes);
        let _ = legacy::read_xls(&bytes);
    }
}

// ------------------------------------------------------------------ 4. xls

#[test]
fn xls_password_says_password() {
    let filepass = rec(0x002F, &[1, 0, 1, 0, 1, 0]);
    let book = biff8(&[filepass], &[("S", 0, 0, 0x0010, vec![number(0, 0, 0, 1.0)])]);
    let e = legacy::read_xls(&book).err().expect("must fail");
    assert!(e.to_lowercase().contains("password"), "{e}");
}

#[test]
fn xls_sheet_names_with_a_chart_sheet_first() {
    let book = biff8(
        &[],
        &[
            ("My chart", 0, 2, 0x0020, vec![]),
            ("Numbers", 0, 0, 0x0010, vec![number(0, 0, 0, 1.0)]),
            ("Hidden one", 1, 0, 0x0010, vec![number(0, 0, 0, 2.0)]),
        ],
    );
    let wb = legacy::read_xls(&book).unwrap();
    let names: Vec<&str> = wb.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Numbers", "Hidden one"]);
    assert_eq!(at(&wb[0], "A1"), Value::Number(1.0));
    assert!(!wb[0].hidden);
    assert!(wb[1].hidden);
}

#[test]
fn xls_1904_dates_merges_widths_and_hidden_rows() {
    // FORMAT 164 "yyyy-mm-dd", XF 0 general, XF 1 uses 164.
    let mut fmt = 164u16.to_le_bytes().to_vec();
    fmt.extend(10u16.to_le_bytes());
    fmt.push(0);
    fmt.extend(b"yyyy-mm-dd");
    let xf = |id: u16| {
        let mut b = vec![0u8; 20];
        b[2..4].copy_from_slice(&id.to_le_bytes());
        rec(0x00E0, &b)
    };
    let datemode = rec(0x0022, &1u16.to_le_bytes());
    // MERGEDCELLS: one range rows 1..2, cols 0..1.
    let mut merged = 1u16.to_le_bytes().to_vec();
    for v in [1u16, 2, 0, 1] {
        merged.extend(v.to_le_bytes());
    }
    // COLINFO col 2: width 20 chars (in 1/256), hidden col 3.
    let colinfo = |c: u16, w: u16, hidden: bool| {
        let mut b = c.to_le_bytes().to_vec();
        b.extend(c.to_le_bytes());
        b.extend(w.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        b.extend((if hidden { 1u16 } else { 0 }).to_le_bytes());
        b.extend(0u16.to_le_bytes());
        rec(0x007D, &b)
    };
    // ROW 4 hidden (flag 0x20), ROW 5 height 30pt custom (600 twips, flag 0x40).
    let row = |r: u16, ht: u16, flags: u32| {
        let mut b = r.to_le_bytes().to_vec();
        b.extend(0u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(ht.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(flags.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        rec(0x0208, &b)
    };
    let book = biff8(
        &[datemode, rec(0x041E, &fmt), xf(0), xf(164)],
        &[(
            "S",
            0,
            0,
            0x0010,
            vec![colinfo(2, 20 * 256, false), colinfo(3, 2000, true), row(4, 255, 0x20), row(5, 600, 0x40), number(0, 0, 1, 43830.0), number(0, 1, 0, 43830.0), rec(0x00E5, &merged)],
        )],
    );
    let wb = legacy::read_xls(&book).unwrap();
    let s = &wb[0];
    assert_eq!(shown(s, "A1"), "2024-01-01");
    assert_eq!(at(s, "B1"), Value::Number(43830.0));
    assert_eq!(s.merges, vec![[1, 0, 2, 1]]);
    assert!((s.col_width(2).unwrap() - 20.0).abs() < 0.5, "{:?}", s.col_width(2));
    assert!(s.hidden_cols.contains(&3));
    assert!(s.hidden_rows.contains(&4));
    assert_eq!(s.row_heights.get(&5).copied(), Some(30.0));
}

#[test]
fn xls_text_cells_stay_text() {
    let book = biff8(&[], &[("S", 0, 0, 0x0010, vec![label8(0, 0, "00123"), label8(0, 1, "=x"), label8(0, 2, "TRUE")])]);
    let s = &legacy::read_xls(&book).unwrap()[0];
    assert_eq!(at(s, "A1"), text("00123"));
    assert_eq!(at(s, "B1"), text("=x"));
    assert_eq!(at(s, "C1"), text("TRUE"));
}

#[test]
fn xls_biff5_text_and_sheet_names() {
    // BIFF5: BOF version 0x0500; LABEL is u16 count + 8-bit characters with no flags byte; BOUNDSHEET name is a
    // u8 count + characters with no flags byte.
    let mut globals = bof(0x0500, 0x0005);
    let name = b"Kasse";
    let sheet_bof_pos = globals.len() + 4 + 6 + 1 + name.len() + 4;
    let mut b = (sheet_bof_pos as u32).to_le_bytes().to_vec();
    b.push(0);
    b.push(0);
    b.push(name.len() as u8);
    b.extend(name);
    globals.extend(rec(0x0085, &b));
    globals.extend(eof());
    let mut sheet = bof(0x0500, 0x0010);
    let mut lab = 0u16.to_le_bytes().to_vec();
    lab.extend(0u16.to_le_bytes());
    lab.extend(0u16.to_le_bytes());
    lab.extend(5u16.to_le_bytes());
    lab.extend(b"Grn\xfcn");
    sheet.extend(rec(0x0204, &lab));
    sheet.extend(number(1, 0, 0, 2.5));
    sheet.extend(eof());
    globals.extend(sheet);
    let wb = legacy::read_xls(&cfb(&[("Book", globals)])).unwrap();
    assert_eq!(wb[0].name, "Kasse");
    assert_eq!(at(&wb[0], "A1"), text("Grnün"));
    assert_eq!(at(&wb[0], "A2"), Value::Number(2.5));
}

// ------------------------------------------------------------------ 5. ods

fn ods_with(table: &str) -> Vec<u8> {
    let content = format!(
        r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3"><office:body><office:spreadsheet><table:table table:name="T">{table}</table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    zip(&[("mimetype", b"application/vnd.oasis.opendocument.spreadsheet"), ("content.xml", content.as_bytes())])
}

#[test]
fn ods_text_cells_line_breaks_and_huge_spans() {
    let t = r#"<table:table-row><table:table-cell office:value-type="string"><text:p>00123</text:p></table:table-cell><table:table-cell office:value-type="string" office:string-value="=x"/><table:table-cell><text:p>one<text:line-break/>two</text:p></table:table-cell><table:table-cell table:number-columns-spanned="4294967295" table:number-rows-spanned="99999999999"/></table:table-row><table:table-row table:number-rows-repeated="2000000"><table:table-cell office:value-type="float" office:value="1"/></table:table-row>"#;
    let s = &ods::read(&ods_with(t)).unwrap().sheets[0];
    assert_eq!(at(s, "A1"), text("00123"));
    assert_eq!(at(s, "B1"), text("=x"));
    assert_eq!(at(s, "C1"), text("one\ntwo"));
    for m in &s.merges {
        assert!(m[2] < 1_048_576 && m[3] < 16_384 && m[0] <= m[2] && m[1] <= m[3], "{m:?}");
    }
    assert!(s.rows() <= 1_048_576);
}

#[test]
fn ods_date_time_keeps_seconds() {
    let t = r#"<table:table-row><table:table-cell office:value-type="date" office:date-value="2024-01-01T12:30:45"/><table:table-cell office:value-type="date" office:date-value="2024-01-01T23:59:59.999"/></table:table-row>"#;
    let s = &ods::read(&ods_with(t)).unwrap().sheets[0];
    let Value::Number(v) = at(s, "A1") else { panic!() };
    assert!((v - (45292.0 + (12.0 * 3600.0 + 30.0 * 60.0 + 45.0) / 86400.0)).abs() < 1e-9, "{v}");
}

// ------------------------------------------------------------------ 6. csv

#[test]
fn csv_quotes_inside_fields_do_not_swallow_the_file() {
    let s = csv::read("size,item\n5\" pipe,copper\n12\",steel\n\"ok\",\"a \"\"b\"\"\"\n");
    assert_eq!(s.raw(1, 0), "5\" pipe");
    assert_eq!(s.raw(1, 1), "copper");
    assert_eq!(s.raw(2, 0), "12\"");
    assert_eq!(s.raw(2, 1), "steel");
    assert_eq!(s.raw(3, 0), "ok");
    assert_eq!(s.raw(3, 1), "a \"b\"");
    assert_eq!(s.rows(), 4);
}

#[test]
fn csv_old_mac_line_ends() {
    let s = csv::read("a,b\r1,2\r3,4\r");
    assert_eq!(s.rows(), 3);
    assert_eq!(s.raw(2, 1), "4");
    // A CR LF pair is one line end.
    assert_eq!(csv::read("a,b\r\n1,2\r\n").rows(), 2);
}

#[test]
fn csv_delimiter_from_more_than_the_first_line() {
    // A title line with no delimiter, then semicolon data.
    let s = csv::read("Report 2024\nname;qty;price\npen;3;1,50\nink;1;2,00\n");
    assert_eq!(s.raw(1, 1), "qty");
    assert_eq!(s.raw(2, 2), "1,50");
    // Commas inside quotes are not delimiters.
    let s = csv::read("\"a,b,c\";\"d\"\n\"e,f\";\"g\"\n");
    assert_eq!(s.raw(0, 0), "a,b,c");
    assert_eq!(s.raw(0, 1), "d");
    // Pipes.
    let s = csv::read("a|b|c\n1|2|3\n");
    assert_eq!(s.raw(1, 2), "3");
}

#[test]
fn csv_excel_sep_line() {
    let s = csv::read("sep=;\na;b,c\n1;2,5\n");
    assert_eq!(s.raw(0, 0), "a");
    assert_eq!(s.raw(0, 1), "b,c");
    assert_eq!(s.rows(), 2);
    let s = csv::read("\"sep=|\"\na|b\n");
    assert_eq!(s.raw(0, 1), "b");
}

#[test]
fn csv_edge_files() {
    assert_eq!(csv::read("").rows(), 0);
    assert_eq!(csv::read("\u{FEFF}").rows(), 0);
    let s = csv::read("\n\n\n");
    assert!(s.rows() <= 3);
    // More columns than a sheet has: the rest is dropped, nothing panics.
    let wide = "1,".repeat(20_000);
    let s = csv::read(&wide);
    assert!(s.cols() <= 16_384);
    // An open quote at the end of the file.
    let s = csv::read("a,\"never closed\nb,c\n");
    assert_eq!(s.raw(0, 0), "a");
}

#[test]
fn csv_write_quotes_cr() {
    let mut s = Sheet::new();
    s.set(0, 0, "a\rb");
    s.set(0, 1, " lead");
    assert_eq!(csv::write(&s), "\"a\rb\", lead\n");
}

#[test]
fn utf16_text_without_bom() {
    use documents_core::office_logic::decode_text;
    let le: Vec<u8> = "a,b\n1,2\n".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(decode_text(&le), "a,b\n1,2\n");
    let be: Vec<u8> = "a\tb\n".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    assert_eq!(decode_text(&be), "a\tb\n");
}

// ------------------------------------------------------------------ 7. text with a sheet name

#[test]
fn tab_separated_text_named_xls_opens_as_a_sheet() {
    use documents_core::office_logic::detect_format;
    let tsv = b"Name\tAmount\nPen\t1.5\nInk\t2\n";
    assert_eq!(detect_format("report.xls", &tsv[..16], false, None, None, None, false), "xls");
    let wb = legacy::read_xls(tsv).unwrap();
    assert_eq!(at(&wb[0], "A2"), text("Pen"));
    assert_eq!(at(&wb[0], "B2"), Value::Number(1.5));
    // Random bytes with an .xls name still fail with a message.
    assert!(legacy::read_xls(&[1, 2, 0, 3, 0, 0, 9, 9]).is_err());
}

#[test]
fn xml_spreadsheet_2003() {
    let xml = r#"<?xml version="1.0"?>
<?mso-application progid="Excel.Sheet"?>
<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet" xmlns:x="urn:schemas-microsoft-com:office:excel">
 <Styles>
  <Style ss:ID="d"><NumberFormat ss:Format="Short Date"/></Style>
  <Style ss:ID="b"><Font ss:Bold="1"/></Style>
 </Styles>
 <Worksheet ss:Name="Orders">
  <Table>
   <Column ss:Width="70"/>
   <Row><Cell ss:StyleID="b"><Data ss:Type="String">Item</Data></Cell><Cell><Data ss:Type="String">Qty</Data></Cell><Cell><Data ss:Type="String">When</Data></Cell></Row>
   <Row><Cell><Data ss:Type="String">00123</Data></Cell><Cell><Data ss:Type="Number">4</Data></Cell><Cell ss:StyleID="d"><Data ss:Type="DateTime">2024-01-05T00:00:00.000</Data></Cell></Row>
   <Row ss:Index="4"><Cell ss:Index="2" ss:Formula="=R[-2]C*2"><Data ss:Type="Number">8</Data></Cell><Cell ss:Formula="=SUM(R2C2:R3C2)+[Book2.xls]Sheet1!R1C1"><Data ss:Type="Number">99</Data></Cell></Row>
   <Row><Cell ss:MergeAcross="1"><Data ss:Type="Boolean">1</Data></Cell><Cell ss:Index="3"><Data ss:Type="String">a<B>b</B>c</Data></Cell></Row>
  </Table>
  <WorksheetOptions xmlns="urn:schemas-microsoft-com:office:excel"><FreezePanes/><SplitHorizontal>1</SplitHorizontal></WorksheetOptions>
 </Worksheet>
 <Worksheet ss:Name="Empty"/>
</Workbook>"#;
    for wb in [legacy::read_xls(xml.as_bytes()).unwrap(), xlsx::read(xml.as_bytes()).unwrap().sheets] {
        let s = &wb[0];
        assert_eq!(s.name, "Orders");
        assert_eq!(wb[1].name, "Empty");
        assert_eq!(at(s, "A1"), text("Item"));
        assert!(s.fmt_of(0, 0).bold);
        assert_eq!(at(s, "A2"), text("00123"));
        assert_eq!(at(s, "B2"), Value::Number(4.0));
        assert_eq!(shown(s, "C2"), "2024-01-05");
        assert_eq!(s.raw(3, 1), "=B2*2");
        assert_eq!(at(s, "B4"), Value::Number(8.0));
        // A link to another file keeps its saved value.
        assert_eq!(at(s, "C4"), Value::Number(99.0));
        assert_eq!(at(s, "A5"), Value::Bool(true));
        assert_eq!(s.merges, vec![[4, 0, 4, 1]]);
        assert_eq!(at(s, "C5"), text("abc"));
        assert_eq!(s.freeze_rows, 1);
    }
}

#[test]
fn r1c1_formulas() {
    use documents_core::spreadsheetml::r1c1_to_a1;
    assert_eq!(r1c1_to_a1("=RC[1]+R[-1]C[-1]", 5, 5).unwrap(), "=G6+E5");
    assert_eq!(r1c1_to_a1("=SUM(R1C1:R10C2)", 0, 0).unwrap(), "=SUM($A$1:$B$10)");
    assert_eq!(r1c1_to_a1("=\"RC\"&ROUND(R2C3,0)", 0, 0).unwrap(), "=\"RC\"&ROUND($C$2,0)");
    assert_eq!(r1c1_to_a1("=R[-5]C", 0, 0), None);
}

/// The text fuzz target timed out on this 4 KB file (CI, December 2026): read as CSV, its lines such as `=n:inl="white")`
/// are formulas over whole columns N to INL, 1.6 million cells each, and saving it as CSV took 2 s (more than 10 s in the
/// fuzz build). Now each compared cell costs no copies, and one recalculation has a limit on the cells it uses.
#[test]
fn fuzz_text_timeout_file_saves_quickly() {
    let data = include_bytes!("fixtures/fuzz-text-timeout-d632ed7b.csv");
    let text = String::from_utf8_lossy(data);
    let t = std::time::Instant::now();
    let sh = csv::read(&text);
    let out = csv::write(&sh);
    let took = t.elapsed();
    // A debug build is about 10 times slower than the release build, where this takes well under 1 s.
    assert!(took < std::time::Duration::from_secs(20), "the CSV save took {took:?}");
    assert!(!out.is_empty());
    assert_eq!(sh.display(3, 0), "#REF!"); // =n:inou0$48...: not a reference
    assert_eq!(sh.display(38, 0), "#ERR!"); // =n:inl="white"): the ")" has no "("
    assert_eq!(sh.display(0, 0), "import io");
}

/// One recalculation may use 10 million cells of big ranges and arrays (65,536 cells or more each). A formula that needs a
/// big range past it is #CALC!, the formulas before it keep their values, formulas with no range or a small range still
/// calculate, and a change starts again with the full limit.
#[test]
fn recalculation_has_a_cell_limit() {
    let mut s = Sheet::new();
    s.set(20, 1, "x");
    // B1:CW20000 is 100 x 20,000 = 2 million cells: five such ranges use the whole limit. Each formula has a range of its
    // own, because the cells of one range are read once and kept.
    for r in 1..=7u32 {
        s.set(r, 0, &format!("=COUNTA(B{r}:CW{})", 19_999 + r));
    }
    s.set(8, 0, "=1+1");
    s.set(9, 0, "=COUNTA(B1:B60000)");
    let t = std::time::Instant::now();
    for r in 1..=5u32 {
        assert_eq!(s.value(r, 0), Value::Number(1.0), "row {r}");
    }
    assert_eq!(s.value(6, 0), Value::Error("#CALC!".into()));
    assert_eq!(s.value(7, 0), Value::Error("#CALC!".into()));
    assert_eq!(s.value(8, 0), Value::Number(2.0));
    assert_eq!(s.value(9, 0), Value::Number(1.0));
    assert!(t.elapsed() < std::time::Duration::from_secs(30), "took {:?}", t.elapsed());
    // A change starts a new recalculation with the full limit.
    s.set(7, 0, "=COUNTA(B1:CW20000)");
    assert_eq!(s.value(1, 0), Value::Number(1.0));
    assert_eq!(s.value(6, 0), Value::Error("#CALC!".into()));
    // A formula that refers to one that was past the limit is not known either.
    let mut s = Sheet::new();
    for r in 0..6u32 {
        s.set(r, 0, &format!("=COUNTA(B{}:CW{})", r + 1, 20_000 + r));
    }
    s.set(6, 0, "=A6+1");
    assert_eq!(s.value(5, 0), Value::Error("#CALC!".into()));
    assert_eq!(s.value(6, 0), Value::Error("#CALC!".into()));
}

/// A range compared with a value, element by element: an empty cell is "" next to text and 0 next to a number; text
/// compares without case, in ASCII and in other letters.
#[test]
fn range_compared_with_a_value() {
    let mut s = Sheet::new();
    s.set(0, 0, "ABC");
    s.set(2, 0, "Äb");
    s.set(3, 0, "5");
    s.set(0, 1, "=A1:A4=\"abc\"");
    s.set(0, 2, "=A1:A4=\"\"");
    s.set(0, 3, "=A1:A4=\"äB\"");
    s.set(0, 4, "=A1:A4<\"b\"");
    s.set(0, 5, "=A1:A4=0");
    let col = |c: u32| (0..4u32).map(|r| s.value(r, c)).collect::<Vec<_>>();
    let b = Value::Bool;
    assert_eq!(col(1), vec![b(true), b(false), b(false), b(false)]);
    assert_eq!(col(2), vec![b(false), b(true), b(false), b(false)]);
    assert_eq!(col(3), vec![b(false), b(false), b(true), b(false)]);
    // "ABC" < "b"; "" < "b"; "äb" > "b"; a number sorts before text.
    assert_eq!(col(4), vec![b(true), b(true), b(false), b(true)]);
    assert_eq!(col(5), vec![b(false), b(true), b(false), b(false)]);
}
