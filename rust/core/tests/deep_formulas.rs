//! Deep formulas must give a value or an error, never abort the app. The engine runs on the caller's thread, which on Android or
//! the JVM often has only about 1 MB of stack, so these tests run on such a thread.

use documents_core::{Book, Value};

fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(1 << 20).spawn(f).unwrap().join().expect("the evaluation crashed")
}

fn first_value(cells: Vec<(u32, u32, String)>) -> Value {
    on_small_stack(move || {
        let mut b = Book::new(false);
        b.reset(&["S".to_string()]);
        b.set_cells(0, cells);
        b.deep(|b| b.formula_values(0)).first().map(|v| v.2.clone()).expect("no formula")
    })
}

fn chain(n: u32, brackets: usize) -> Vec<(u32, u32, String)> {
    (0..n)
        .map(|i| (i, 0, if i + 1 == n { "1".to_string() } else { format!("={}A{}+1{}", "(".repeat(brackets), i + 2, ")".repeat(brackets)) }))
        .collect()
}

#[test]
fn hostile_formulas_give_errors() {
    for f in [format!("={}1{}", "(".repeat(5000), ")".repeat(5000)), format!("=CONCAT({}\"y\")", "\"x\",".repeat(3000)), "=SUM(A1:XFD1048576)".into()] {
        let v = first_value(vec![(0, 0, f.clone())]);
        let _ = v; // any value or error is fine; reaching here means no crash
    }
    assert!(matches!(first_value(vec![(0, 0, format!("={}1{}", "(".repeat(5000), ")".repeat(5000)))]), Value::Error(_)));
}

#[test]
fn long_chains_still_get_values() {
    // Too deep for the caller's stack budget, so the engine runs it again with a big stack.
    assert_eq!(first_value(chain(250, 0)), Value::Number(250.0));
    // Deeper than the chain limit (same as the old Kotlin engine): an error, no crash.
    assert!(matches!(first_value(chain(300, 0)), Value::Error(_)));
    // Long chains of deeply bracketed formulas: an error, no crash.
    assert!(matches!(first_value(chain(5000, 150)), Value::Error(_)));
}
