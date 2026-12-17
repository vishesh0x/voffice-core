//! Writes a sheet with date cells as .xlsx and .ods, to check the files in LibreOffice: cargo run --example date_files -- <dir>
use documents_core::xlsx::Workbook;
use documents_core::{CellFmt, Sheet};
fn main() {
    let out = std::env::args().nth(1).expect("output dir");
    let mut wb = Workbook { sheets: vec![Sheet::named("D")] };
    let s = &mut wb.sheets[0];
    s.set(0, 0, "=DATE(2024,2,29)");
    s.set_fmt(0, 0, CellFmt { num: 5, ..Default::default() });
    s.set(0, 1, "=A1+1");
    s.set_fmt(0, 1, CellFmt { num: 5, ..Default::default() });
    std::fs::write(format!("{out}/dates.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
    std::fs::write(format!("{out}/dates.ods"), documents_core::ods::write(&wb).unwrap()).unwrap();
}
