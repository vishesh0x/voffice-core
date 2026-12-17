use documents_core::xlsx::Workbook;
use documents_core::{Sheet, Validation};

fn v(r1: u32, c1: u32, r2: u32, c2: u32) -> Validation {
    Validation { r1, c1, r2, c2, ..Default::default() }
}

/// One validation of every kind, each on its own column of rows 2..=10.
pub fn sample() -> Workbook {
    let mut wb = Workbook { sheets: vec![Sheet::named("V")] };
    let s = &mut wb.sheets[0];
    s.set(0, 0, "Answer");
    for (r, x) in ["Red", "Green", "Blue"].iter().enumerate() {
        s.set(r as u32, 5, x);
    }
    s.validations = vec![
        Validation { kind: 0, items: vec!["Yes".into(), "No".into(), "Maybe".into()], allow_blank: true, ..v(1, 0, 9, 0) },
        Validation { kind: 1, op: 6, v1: "1".into(), v2: "10".into(), error_title: "Bad".into(), error: "1 to 10 only".into(), ..v(1, 1, 9, 1) },
        Validation { kind: 2, op: 2, v1: "0.5".into(), ..v(1, 2, 1, 2) },
        Validation { kind: 0, v1: "=$F$1:$F$3".into(), ..v(1, 3, 4, 3) },
        Validation { kind: 3, op: 3, v1: "5".into(), ..v(1, 4, 1, 4) },
        Validation { kind: 1, op: 7, v1: "3".into(), v2: "4".into(), ..v(1, 6, 2, 7) },
    ];
    wb
}

#[test]
fn validations_round_trip_in_xlsx_and_ods() {
    let wb = sample();
    let x = documents_core::xlsx::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-valid.xlsx"), &x).unwrap();
    assert_eq!(documents_core::xlsx::read(&x).unwrap().sheets[0].validations, wb.sheets[0].validations);
    let o = documents_core::ods::write(&wb).unwrap();
    std::fs::write(std::env::temp_dir().join("voffice-valid.ods"), &o).unwrap();
    assert_eq!(documents_core::ods::read(&o).unwrap().sheets[0].validations, wb.sheets[0].validations);
}

#[test]
fn validations_move_with_rows_and_columns() {
    let mut s = sample().sheets.remove(0);
    s.insert_row(0);
    assert_eq!((s.validations[0].r1, s.validations[0].r2), (2, 10));
    s.delete_col(0);
    assert_eq!(s.validations.len(), 5, "the list on column A goes with it");
    assert_eq!(s.validations[0].c1, 0);
}

/// A whole-column validation does not make the .ods write a million rows.
#[test]
fn whole_column_validation_stays_small_in_ods() {
    let mut wb = Workbook { sheets: vec![Sheet::named("W")] };
    wb.sheets[0].set(0, 0, "x");
    wb.sheets[0].validations.push(Validation { kind: 0, items: vec!["a".into()], ..v(1, 0, 1_048_575, 0) });
    let o = documents_core::ods::write(&wb).unwrap();
    assert!(o.len() < 20_000, "{} bytes", o.len());
    let back = documents_core::ods::read(&o).unwrap();
    assert_eq!((back.sheets[0].validations[0].r1, back.sheets[0].validations[0].r2), (1, 201));
}

/// Files LibreOffice wrote: its .ods from an Excel file, and our two files opened and saved in the other format.
#[test]
fn reads_libreoffice_validations() {
    let lo = documents_core::ods::read(include_bytes!("fixtures/lo-valid.ods")).unwrap();
    let got = &lo.sheets[0].validations;
    assert_eq!(got.len(), 5, "{got:?}");
    assert_eq!(got[0].items, vec!["Yes", "No", "Maybe"]);
    assert_eq!((got[0].r1, got[0].r2, got[0].c1), (1, 9, 0));
    assert_eq!((got[1].kind, got[1].op, got[1].v1.as_str(), got[1].v2.as_str(), got[1].error.as_str()), (1, 6, "1", "10", "1 to 10 only"));
    assert_eq!((got[2].kind, got[2].op, got[2].v1.as_str()), (2, 2, "0.5"));
    assert_eq!(got[3].v1, "=$F$1:$F$3");
    assert_eq!((got[4].kind, got[4].op, got[4].v1.as_str()), (3, 3, "5"));
    let want = sample().sheets.remove(0).validations;
    let a = documents_core::xlsx::read(include_bytes!("fixtures/lo-valid-from-ods.xlsx")).unwrap();
    assert_eq!(a.sheets[0].validations, want, "our .ods, saved as .xlsx by LibreOffice");
    let b = documents_core::ods::read(include_bytes!("fixtures/lo-valid-from-xlsx.ods")).unwrap();
    assert_eq!(b.sheets[0].validations, want, "our .xlsx, saved as .ods by LibreOffice");
}
