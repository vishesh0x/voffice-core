//! Writes a sheet with frozen panes as .xlsx and .ods, to check them in other software: cargo run --example freeze_file -- <dir>
use documents_core::xlsx::Workbook;
use documents_core::Sheet;
fn main() {
    let out = std::env::args().nth(1).expect("output dir");
    let mut wb = Workbook { sheets: vec![Sheet::named("Data"), Sheet::named("Other")] };
    let s = &mut wb.sheets[0];
    s.set(0, 0, "Name");
    s.set(1, 0, "x");
    s.freeze_rows = 2;
    s.freeze_cols = 1;
    std::fs::write(format!("{out}/freeze.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
    std::fs::write(format!("{out}/freeze.ods"), documents_core::ods::write(&wb).unwrap()).unwrap();
}
