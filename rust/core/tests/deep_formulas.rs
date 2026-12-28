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
    // Too long to follow at once: it goes on from a new start.
    assert_eq!(first_value(chain(300, 0)), Value::Number(300.0));
    assert_eq!(first_value(chain(5000, 0)), Value::Number(5000.0));
    // Long chains of deeply bracketed formulas.
    assert_eq!(first_value(chain(3000, 40)), Value::Number(3000.0));
}

#[test]
fn long_chains_with_two_ways_and_long_circles_end() {
    // Each cell reads the next two: without the kept values this would never end.
    let two = |n: u32, last: &str| -> Vec<(u32, u32, String)> {
        (0..n).map(|i| (i, 0, if i + 2 >= n { last.to_string() } else { format!("=MAX(A{},IFERROR(A{},-1))+1", i + 2, i + 3) })).collect()
    };
    assert_eq!(first_value(two(2000, "1")), Value::Number(1999.0));
    // A circle that is longer than one stretch.
    let mut l = chain(1500, 0);
    l[1499].2 = "=A1+1".into();
    assert_eq!(first_value(l), Value::Error("#CIRC!".into()));
    let mut l = chain(700, 0);
    l[699].2 = "=A500+1".into();
    assert_eq!(first_value(l), Value::Error("#CIRC!".into()));
    // Backwards sums, the usual reason for such a chain.
    let mut l: Vec<(u32, u32, String)> = (0..1000).map(|i| (i, 0, format!("=SUM(B{},A{})", i + 1, i + 2))).collect();
    l.extend((0..1000).map(|i| (i, 1, "2".to_string())));
    assert_eq!(first_value(l), Value::Number(2000.0));
}
