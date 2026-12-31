//! Workbooks of Excel 2 to 5 and 95, made here record by record.
use documents_core::file::workbook::Workbook;
use documents_core::{Sheet, Value};

struct Out(Vec<u8>);

impl Out {
    fn rec(&mut self, op: u16, parts: &[&[u8]]) -> &mut Out {
        let b = parts.concat();
        self.0.extend(op.to_le_bytes());
        self.0.extend((b.len() as u16).to_le_bytes());
        self.0.extend(b);
        self
    }
}

fn w(n: u16) -> [u8; 2] {
    n.to_le_bytes()
}

fn at(r: u16, c: u16) -> Vec<u8> {
    [w(r), w(c)].concat()
}

fn read(b: &[u8]) -> Vec<Sheet> {
    Workbook::read(b, "xls").unwrap().book.sheets.clone()
}

fn value(all: &[Sheet], s: usize, r: u32, c: u32) -> Value {
    all[s].value_in(r, c, all)
}

const PLAIN: [u8; 3] = [0x40, 0, 0];

#[test]
fn excel_2() {
    let mut o = Out(Vec::new());
    // A1: a text in Greek letters (code page 1253), bold and with a line at the bottom; A2, A3: numbers; A4: =SUM(A1:A3)*2+$A2; B4: =IF(A2>5,"yes","no").
    o.rec(0x09, &[&w(2), &w(0x10)]).rec(0x42, &[&w(1253)]);
    o.rec(0x31, &[&w(200), &w(0), &[4], b"Helv"]).rec(0x31, &[&w(280), &w(1), &[4], b"Helv"]).rec(0x45, &[&w(2)]);
    o.rec(0x1E, &[&[7], b"General"]).rec(0x1E, &[&[4], b"0.00"]);
    o.rec(0x24, &[&[1, 1], &w(20 * 256)]);
    o.rec(0x04, &[&at(0, 0), &[0x40, 0x40, 0x40], &[3, 0xC1, 0xE2, 0xE3]]);
    o.rec(0x02, &[&at(1, 0), &[0x40, 1, 3], &w(7)]).rec(0x03, &[&at(2, 0), &PLAIN, &1.5f64.to_le_bytes()]);
    let sum = [&[0x25][..], &w(0xC000), &w(0xC002), &[0, 0], &[0x22, 1, 4], &[0x1E, 2, 0, 0x05], &[0x44], &w(0x8001), &[0], &[0x03]].concat();
    o.rec(0x06, &[&at(3, 0), &PLAIN, &24f64.to_le_bytes(), &[0, sum.len() as u8], &sum]);
    let test = [&[0x44][..], &w(0xC001), &[0], &[0x1E, 5, 0, 0x0D, 0x19, 2, 7, 0x17, 3], b"yes", &[0x19, 8, 12, 0x17, 2], b"no", &[0x19, 8, 3, 0x22, 3, 1]].concat();
    o.rec(0x06, &[&at(3, 1), &PLAIN, &[0, 0, 0, 0, 0, 0, 0xFF, 0xFF], &[0, test.len() as u8], &test]).rec(0x07, &[&[3], b"yes"]);
    o.rec(0x05, &[&at(4, 0), &PLAIN, &[1, 0]]).rec(0x1C, &[&at(1, 0), &w(11), b"Look\rhere x"]).rec(0x0A, &[]);
    let all = read(&o.0);
    let s = &all[0];
    assert_eq!((all.len(), s.raw(0, 0).as_str(), s.raw(4, 0).as_str()), (1, "Αβγ", "TRUE"));
    let f = s.fmt_of(0, 0);
    assert_eq!((f.bold, f.size, f.color, f.border[3].style), (true, 28, 0xFFFF0000, 1));
    assert_eq!((s.fmt_of(1, 0).align, all[0].col_width(1)), (3, Some(20.0)));
    assert_eq!((s.raw(3, 0).as_str(), value(&all, 0, 3, 0)), ("=SUM(A1:A3)*2+$A2", Value::Number(24.0)));
    assert_eq!((s.raw(3, 1).as_str(), value(&all, 0, 3, 1)), ("=IF(A2>5,\"yes\",\"no\")", Value::Text("yes".into())));
    assert_eq!(s.comments[&(1, 0)], "Look\nhere x");
}

/// The records of a sheet of Excel 3 or 4 with a yellow cell "Tea" and a formula.
fn sheet_of_4(o: &mut Out, v4: bool) {
    let (bof, xf, formula) = if v4 { (0x409, 0x443, 0x406) } else { (0x209, 0x243, 0x206) };
    o.rec(bof, &[&w(if v4 { 4 } else { 3 }), &w(0x10), &w(0)]);
    o.rec(0x231, &[&w(200), &w(0), &w(0x7FFF), &[5], b"Arial"]).rec(0x231, &[&w(200), &w(2), &w(12), &[5], b"Arial"]);
    let plain = [&[0, 0, 1, 0][..], &if v4 { [0x20, 0] } else { [0x20, 0] }, &w(0), &[0; 4]].concat();
    // Italic, centred, solid yellow (13), a thick line at the left.
    let look = [&[1, 0, 1, 0][..], &if v4 { [0x12, 0] } else { [0x02, 0] }, &w(1 | 13 << 6 | 25 << 11), &(5u32 << 8 | 24 << 11).to_le_bytes()].concat();
    o.rec(xf, &[&plain]).rec(xf, &[&look]);
    o.rec(0x204, &[&at(0, 0), &w(1), &w(3), b"Tea"]).rec(0x27E, &[&at(1, 0), &w(0), &(250u32 << 2 | 3).to_le_bytes()]);
    // =A2*{1,2} with ABS: ABS(A2)-1.
    let id = if v4 { vec![0x21, 24, 0] } else { vec![0x21, 24] };
    let t = [&[0x44][..], &w(0xC001), &[0], &id, &[0x1E, 1, 0, 0x04]].concat();
    o.rec(formula, &[&at(2, 0), &w(0), &1.5f64.to_le_bytes(), &w(0), &w(t.len() as u16), &t]);
    o.rec(0x23E, &[&w(0x08 | 0x04 | 0x10), &w(0), &w(0), &[0; 4]]).rec(0x41, &[&w(0), &w(1), &w(1), &w(0), &w(2)]).rec(0x0A, &[]);
}

#[test]
fn excel_3_and_4() {
    for v4 in [false, true] {
        let mut o = Out(Vec::new());
        sheet_of_4(&mut o, v4);
        let all = read(&o.0);
        let (s, f) = (&all[0], all[0].fmt_of(0, 0));
        assert_eq!((s.raw(0, 0).as_str(), f.italic, f.align, f.fill, f.border[0].style, f.color), ("Tea", true, 2, 0xFFFFFF00, 3, 0xFF0000FF));
        assert_eq!((s.raw(2, 0).as_str(), value(&all, 0, 2, 0)), ("=ABS(A2)-1", Value::Number(1.5)));
        assert_eq!((f.valign, s.freeze_rows, s.hide_gridlines), (if v4 { 2 } else { 0 }, 1, true));
    }
    // A set of sheets.
    let mut o = Out(Vec::new());
    o.rec(0x409, &[&w(4), &w(0x100), &w(0)]);
    for name in ["Jan", "Feb"] {
        o.rec(0x8F, &[&[0; 4], &[3], name.as_bytes()]);
        sheet_of_4(&mut o, true);
    }
    o.rec(0x0A, &[]);
    let all = read(&o.0);
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Jan", "Feb"]);
    assert_eq!((all[1].raw(0, 0).as_str(), all[1].fmt_of(0, 0).fill), ("Tea", 0xFFFFFF00));
}

#[test]
fn excel_95() {
    let mut o = Out(Vec::new());
    o.rec(0x809, &[&w(0x500), &w(5), &w(0), &w(0)]).rec(0x42, &[&w(1251)]);
    o.rec(0x31, &[&w(200), &w(0), &w(0x7FFF), &w(400), &[0; 6], &[5], b"Arial"]);
    o.rec(0xE0, &[&w(0), &w(0), &w(1), &[0x20, 0], &[0; 8]]);
    // The sheets "Лист" and "Two".
    let place = o.0.len() + 4;
    o.rec(0x85, &[&[0; 4], &[0, 0, 4, 0xCB, 0xE8, 0xF1, 0xF2]]);
    let second = o.0.len() + 4;
    o.rec(0x85, &[&[0; 4], &[0, 0, 3], b"Two"]);
    // Rate: Two!$A$1; the reference has a negative number for "this workbook" and the numbers of the sheets.
    let far = |t: u8| [&[t][..], &w(0xFFFF), &[0; 8], &w(1), &w(1), &w(0), &[0]].concat();
    o.rec(0x18, &[&w(0), &[0, 4], &w(18), &w(0), &w(0), &[0; 4], b"Rate", &far(0x3A)]).rec(0x0A, &[]);
    let start = o.0.len() as u32;
    o.0[place..place + 4].copy_from_slice(&start.to_le_bytes());
    o.rec(0x809, &[&w(0x500), &w(0x10), &w(0), &w(0)]);
    let head = |r, c| [at(r, c), w(0).to_vec(), 9f64.to_le_bytes().to_vec(), vec![0; 6]].concat();
    // =Rate*2, =Two!A1+1 (no $), and a shared formula =A1+1 in A3:A4.
    let name = [&[0x43][..], &w(1), &[0; 12], &[0x1E, 2, 0, 0x05]].concat();
    o.rec(0x06, &[&head(0, 0), &w(name.len() as u16), &name]);
    let mut free = far(0x5A);
    let n = free.len();
    free[n - 3..n - 1].copy_from_slice(&w(0xC000));
    let free = [&free[..], &[0x1E, 1, 0, 0x03]].concat();
    o.rec(0x06, &[&head(1, 0), &w(free.len() as u16), &free]);
    let cell = [&[0x01][..], &w(2), &w(0)].concat();
    o.rec(0x06, &[&head(2, 0), &w(5), &cell]);
    // Two rows up: -2 in 14 bits.
    let up = [&[0x4C][..], &w(0xC000 | 0x3FFE), &[0], &[0x1E, 1, 0, 0x03]].concat();
    o.rec(0x4BC, &[&w(2), &w(3), &[0, 0, 0, 2], &w(up.len() as u16), &up]);
    o.rec(0x06, &[&head(3, 0), &w(5), &cell]);
    o.rec(0xD6, &[&at(4, 0), &w(0), &w(2), &[0xC4, 0xE0], &[0]]).rec(0x0A, &[]);
    let start = o.0.len() as u32;
    o.0[second..second + 4].copy_from_slice(&start.to_le_bytes());
    o.rec(0x809, &[&w(0x500), &w(0x10), &w(0), &w(0)]).rec(0x203, &[&at(0, 0), &w(0), &4f64.to_le_bytes()]).rec(0x0A, &[]);
    let all = read(&o.0);
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Лист", "Two"]);
    assert_eq!(all[0].names.as_slice(), [("Rate".to_string(), "Two!$A$1".to_string())]);
    let raw: Vec<String> = (0..5).map(|r| all[0].raw(r, 0)).collect();
    assert_eq!(raw, ["=Rate*2", "=Two!A1+1", "=A1+1", "=A2+1", "Да"]);
    assert_eq!([0, 1, 2, 3].map(|r| value(&all, 0, r, 0)), [8.0, 5.0, 9.0, 6.0].map(Value::Number));
}

#[test]
fn damaged_old_files_do_not_panic() {
    let mut o = Out(Vec::new());
    sheet_of_4(&mut o, true);
    for cut in 0..o.0.len() {
        let _ = Workbook::read(&o.0[..cut], "xls");
        let mut b = o.0.clone();
        b[cut] ^= 0xFF;
        let _ = Workbook::read(&b, "xls");
    }
}
