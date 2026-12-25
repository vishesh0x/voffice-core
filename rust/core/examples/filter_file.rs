//! Writes a filtered sheet as .xlsx and .ods and reads back any files given after the directory, to check filters in other
//! software: cargo run --example filter_file -- <dir> [file.ods|file.xlsx ...]
use documents_core::xlsx::Workbook;
use documents_core::{AutoFilter, Sheet};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().expect("output dir");
    let mut wb = Workbook { sheets: vec![Sheet::named("My data")] };
    let s = &mut wb.sheets[0];
    for (r, (a, b)) in [("Region", "Units"), ("North", "3"), ("South", "5"), ("West", "7"), ("East", "2")].iter().enumerate() {
        s.set(r as u32, 0, a);
        s.set(r as u32, 1, b);
    }
    s.filter = Some(AutoFilter { row: 0, c1: 0, c2: 1, cols: vec![(0, vec!["North".into(), "East".into(), "West".into()]), (1, vec!["3".into(), "2".into()])], color_cols: vec![], ..Default::default() });
    std::fs::write(format!("{out}/filter.xlsx"), documents_core::xlsx::write(&wb).unwrap()).unwrap();
    std::fs::write(format!("{out}/filter.ods"), documents_core::ods::write(&wb).unwrap()).unwrap();
    for f in &args[1..] {
        let bytes = std::fs::read(f).unwrap();
        let wb = if f.ends_with(".ods") { documents_core::ods::read(&bytes) } else { documents_core::xlsx::read(&bytes) }.unwrap();
        for s in &wb.sheets {
            let hidden: Vec<u32> = (0..s.rows()).filter(|&r| !s.row_visible(r)).collect();
            println!("{f}: {} filter={:?} hidden rows={hidden:?}", s.name, s.filter);
        }
    }
}
