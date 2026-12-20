//! Speed gate: each case runs at a size n and at 4n, and the time must grow about linearly. A quadratic step (which has
//! shipped twice: long lines in find, and large ODT tables) makes the time grow 16 times, and the gate fails.
//!
//! The ratio does not depend on how fast the machine is, so the gate is stable in CI. The cases are #[ignore] in a debug
//! run; CI runs them in release mode:
//!   cargo test --release -p documents-core --test perf_gate -- --ignored
//! A case whose larger run takes less than FLOOR passes at once: there is nothing to measure.

use documents_core::doc::{docx, odt, rtf};
use documents_core::slides::{model, odp, pptx};
use documents_core::{csv, ods, xlsx, Sheet};
use std::time::{Duration, Instant};

/// How much more time 4 times the input may take. Linear work gives about 4, n log n about 5, quadratic work 16.
const MAX_RATIO: f64 = 9.0;
const FLOOR: Duration = Duration::from_millis(60);

fn best_of_3(f: &dyn Fn()) -> Duration {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn gate(name: &str, n: usize, make: impl Fn(usize) -> Box<dyn Fn()>) {
    let small = make(n);
    let large = make(4 * n);
    small(); // warm up
    let (a, b) = (best_of_3(&*small), best_of_3(&*large));
    let ratio = b.as_secs_f64() / a.as_secs_f64().max(1e-6);
    eprintln!("{name}: n={n} {a:?}, 4n {b:?}, ratio {ratio:.1}");
    assert!(b < FLOOR || ratio < MAX_RATIO, "{name}: 4x the input took {ratio:.1}x the time ({a:?} -> {b:?}); something grows quadratically");
}

fn rtf_paras(n: usize) -> String {
    let mut s = String::from("{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}");
    for i in 0..n {
        s.push_str(&format!("{{\\b Heading {i}}} some \\i text\\i0  in paragraph {i} with words to wrap and find.\\par\n"));
    }
    s.push('}');
    s
}

fn doc_of(n: usize) -> documents_core::doc::Doc {
    rtf::read(rtf_paras(n).as_bytes()).expect("the generated RTF reads")
}

fn sheet_of(n: usize) -> Sheet {
    let mut s = Sheet::named("Data");
    for r in 0..n as u32 {
        s.set(r, 0, &format!("Item {r}"));
        s.set(r, 1, &(r * 3).to_string());
        s.set(r, 2, &format!("=B{}*2", r + 1));
    }
    s
}

#[test]
#[ignore]
fn rtf_read_and_write() {
    gate("rtf", 2_000, |n| {
        let src = rtf_paras(n);
        Box::new(move || {
            if let Ok(d) = rtf::read(src.as_bytes()) {
                let _ = rtf::write(&d);
            }
        })
    });
}

#[test]
#[ignore]
fn docx_read_and_write() {
    gate("docx", 2_000, |n| {
        let bytes = docx::write(&doc_of(n));
        Box::new(move || {
            if let Ok(d) = docx::read(&bytes, false, true) {
                let _ = docx::write(&d);
            }
        })
    });
}

#[test]
#[ignore]
fn odt_read_and_write() {
    gate("odt", 2_000, |n| {
        let bytes = odt::write(&doc_of(n));
        Box::new(move || {
            if let Ok(d) = odt::read(&bytes, false) {
                let _ = odt::write(&d);
            }
        })
    });
}

#[test]
#[ignore]
fn xlsx_read_and_write() {
    gate("xlsx", 3_000, |n| {
        let wb = xlsx::Workbook { sheets: vec![sheet_of(n)] };
        let bytes = xlsx::write(&wb).unwrap_or_default();
        Box::new(move || {
            if let Ok(w) = xlsx::read(&bytes) {
                let _ = xlsx::write(&w);
            }
        })
    });
}

#[test]
#[ignore]
fn ods_read_and_write() {
    gate("ods", 3_000, |n| {
        let wb = xlsx::Workbook { sheets: vec![sheet_of(n)] };
        let bytes = ods::write(&wb).unwrap_or_default();
        Box::new(move || {
            if let Ok(w) = ods::read(&bytes) {
                let _ = ods::write(&w);
            }
        })
    });
}

#[test]
#[ignore]
fn csv_read_and_write() {
    gate("csv", 10_000, |n| {
        let text = csv::write(&sheet_of(n));
        Box::new(move || {
            let s = csv::read(&text);
            let _ = csv::write(&s);
        })
    });
}

#[test]
#[ignore]
fn find_in_one_long_line() {
    gate("find", 50_000, |n| {
        let line = "abc def ".repeat(n);
        Box::new(move || {
            let _ = documents_core::core_more::find_in_text(&line, "def", false, true);
        })
    });
}

#[test]
#[ignore]
fn slides_write_and_read() {
    gate("pptx", 150, |n| {
        let deck = model::Deck { slides: vec![model::SlideM::default(); n], ..Default::default() };
        let bytes = pptx::write_deck(&deck);
        Box::new(move || {
            if let Ok(d) = pptx::read(&bytes) {
                let _ = pptx::write_deck(&d);
            }
        })
    });
    gate("odp", 150, |n| {
        let deck = model::Deck { slides: vec![model::SlideM::default(); n], ..Default::default() };
        let bytes = odp::write_deck(&deck);
        Box::new(move || {
            if let Ok(d) = odp::read(&bytes) {
                let _ = odp::write_deck(&d);
            }
        })
    });
}
