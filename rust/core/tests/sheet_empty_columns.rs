//! Formulas over whole columns with nothing in them (=N:INO&9 covers a million empty cells): their values, and that a file with
//! many of them opens soon. The fuzz test found such .csv files.
use documents_core::sheet::Sheet;
use documents_core::{csv, Value};
use std::time::Instant;

fn sheet(cells: &[(u32, u32, &str)]) -> Sheet {
    let mut s = Sheet::default();
    cells.iter().for_each(|(r, c, t)| s.set(*r, *c, t));
    s
}

fn number(s: &Sheet, r: u32, c: u32) -> f64 {
    match s.value(r, c) {
        Value::Number(n) => n,
        v => panic!("{v:?} in {}", s.raw(r, c)),
    }
}

#[test]
fn empty_cells_count_as_in_a_small_area() {
    // Three cells in a wide area, one of them from an array that another formula fills.
    let s = sheet(&[
        (4, 20, "7"),
        (9, 300, "x"),
        (2, 400, "=SEQUENCE(2)"),
        (0, 0, "=SUM(N1:INO12)"),
        (0, 1, "=COUNTA(N1:INO12)"),
        (0, 2, "=SUMPRODUCT(--(N1:INO12=\"\"))"),
        (0, 3, "=SUMPRODUCT(--(N1:INO12=0))"),
        (0, 4, "=SUMPRODUCT(LEN(N1:INO12&9))"),
        (0, 5, "=SUMPRODUCT(--(N1:INO12=N1:INO12))"),
        (0, 6, "=SUMPRODUCT(-N1:INO6)"),
    ]);
    let cells = f64::from(12 * (documents_core::refs::parse_ref("INO1").unwrap().1 - 13 + 1));
    assert_eq!(number(&s, 0, 0), 10.0);
    assert_eq!(number(&s, 0, 1), 4.0);
    assert_eq!(number(&s, 0, 2), cells - 4.0);
    assert_eq!(number(&s, 0, 3), cells - 4.0);
    assert_eq!(number(&s, 0, 4), cells + 4.0);
    assert_eq!(number(&s, 0, 5), cells);
    assert_eq!(number(&s, 0, 6), -10.0);
}

#[test]
fn a_big_array_fills_its_cells() {
    let mut s = sheet(&[(0, 0, "=SEQUENCE(300,300)"), (400, 800, "=SUM(A1:KN300)"), (401, 800, "=COUNT(A1:ZZ350)"), (402, 800, "=KN300")]);
    let n = 300.0 * 300.0;
    assert_eq!(number(&s, 299, 299), n);
    assert_eq!(number(&s, 400, 800), n * (n + 1.0) / 2.0);
    assert_eq!(number(&s, 401, 800), n);
    assert_eq!(number(&s, 402, 800), n);
    assert!(matches!(s.value(300, 0), Value::Text(t) if t.is_empty()), "under the array");
    // A cell in the way, and away again.
    s.set(150, 150, "stop");
    assert!(matches!(s.value(0, 0), Value::Error(e) if e == "#SPILL!"));
    s.set(150, 150, "");
    assert_eq!(number(&s, 299, 299), n);
    // Two arrays that meet: the second one has no room.
    s.set(0, 310, "=SEQUENCE(300,300)");
    s.set(0, 200, "");
    s.set(310, 0, "=SEQUENCE(300,300)");
    assert_eq!(number(&s, 609, 299), n);
    s.set(290, 320, "=SEQUENCE(5,5)");
    assert!(matches!(s.value(0, 310), Value::Error(e) if e == "#SPILL!"));
}

#[test]
fn a_file_with_many_formulas_over_empty_columns_opens_soon() {
    let mut text = String::new();
    for r in 0..250 {
        text += match r % 12 {
            1 => "=N:INO\n",
            3 => "=N:INO&9\n",
            5 => "=N:INL=\"white\"\n",
            7 => "=N:INO+1\n",
            _ => "word\n",
        };
    }
    let t = Instant::now();
    let s = csv::read(&text);
    let out = csv::write(&s);
    assert!(out.lines().count() >= 250);
    println!("{} ms", t.elapsed().as_millis());
    assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
}
