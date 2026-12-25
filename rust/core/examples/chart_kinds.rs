//! Writes one sheet with every chart kind as .xlsx, to check them in other software: cargo run --example chart_kinds -- <dir>
use documents_core::xlsx::Workbook;
use documents_core::{ChartSpec, Sheet};
fn main() {
    let out = std::env::args().nth(1).expect("output dir");
    let mut wb = Workbook { sheets: vec![Sheet::named("C")] };
    let s = &mut wb.sheets[0];
    for (r, (a, b)) in [("Item", "Units"), ("A", "3"), ("B", "5"), ("C", "2")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    for kind in 0..=5u8 {
        s.charts.push(ChartSpec { kind, r1: 0, c1: 0, r2: 3, c2: 1, header: true, title: format!("K{kind}"), ..Default::default() });
    }
    std::fs::write(format!("{out}/charts.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
}
