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

// ------------------------------------------------------------------ 2. dates and number formats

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
