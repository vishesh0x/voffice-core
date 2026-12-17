use documents_core::xlsx::Workbook;
use documents_core::{CondRule, Sheet};

/// One rule of every kind, on column A of "Rules" (rows 1..=11), each a different look.
pub fn sample() -> Workbook {
    let mut wb = Workbook { sheets: vec![Sheet::named("Rules")] };
    let s = &mut wb.sheets[0];
    let ops: [(u8, &str, &str); 11] = [(0, "100", ""), (1, "5", ""), (2, "10", ""), (3, "2.5", ""), (4, "Yes", ""), (5, "No \"way\"", ""), (6, "1", "9"), (7, "1", "9"), (8, "late", ""), (9, "", ""), (10, "", "")];
    for (i, (op, a, b)) in ops.iter().enumerate() {
        let r = i as u32;
        s.set(r, 0, &format!("{}", (i + 1) * 7));
        s.cond.push(CondRule { r1: r, c1: 0, r2: r, c2: 1, op: *op, v1: a.to_string(), v2: b.to_string(), fill: 0xFFFFC7CE + i as u32, color: if i % 2 == 0 { 0xFF9C0006 } else { 0 }, bold: i % 3 == 0, ..Default::default() });
    }
    wb
}

#[test]
fn conditional_formats_round_trip_in_xlsx() {
    let wb = sample();
    let bytes = documents_core::xlsx::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-cond.xlsx"), &bytes).unwrap();
    let back = documents_core::xlsx::read(&bytes).unwrap();
    assert_eq!(back.sheets[0].cond, wb.sheets[0].cond);
}

#[test]
fn conditional_formats_move_with_rows_and_columns() {
    let mut s = sample().sheets.remove(0);
    s.insert_row(0);
    assert_eq!((s.cond[0].r1, s.cond[0].r2), (1, 1));
    s.delete_row(1); // the first rule's only row
    assert_eq!(s.cond.len(), 10);
    s.delete_col(1);
    assert!(s.cond.iter().all(|c| c.c1 == 0 && c.c2 == 0));
}

#[test]
fn conditional_formats_round_trip_in_ods() {
    let wb = sample();
    let bytes = documents_core::ods::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-cond.ods"), &bytes).unwrap();
    let back = documents_core::ods::read(&bytes).unwrap();
    assert_eq!(back.sheets[0].cond, wb.sheets[0].cond);
}

/// Files LibreOffice wrote after opening `sample()` as .xlsx: its .ods and its .xlsx carry the same rules and looks.
#[test]
fn reads_libreoffice_conditional_formats() {
    let want = sample().sheets.remove(0).cond;
    for (name, wb) in [
        ("ods", documents_core::ods::read(include_bytes!("fixtures/lo-cond.ods")).unwrap()),
        ("xlsx", documents_core::xlsx::read(include_bytes!("fixtures/lo-cond.xlsx")).unwrap()),
        // LibreOffice opening our .ods and saving it as .xlsx
        ("ods -> xlsx", documents_core::xlsx::read(include_bytes!("fixtures/lo-cond-from-ods.xlsx")).unwrap()),
    ] {
        assert_eq!(wb.sheets[0].cond, want, "{name}");
    }
}
