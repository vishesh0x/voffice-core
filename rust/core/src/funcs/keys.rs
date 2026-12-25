//! Finds a value in a list of keys that many formulas look in, as a table with thousands of lookups has: after some looks at the
//! same list, a map of its keys gives the place at once.

use super::base::lower;
use crate::parser::Val;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

type Cells = Arc<[Option<Val>]>;

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Num(u64),
    Text(String),
    Bool(bool),
}

impl Key {
    fn of(v: &Val) -> Option<Key> {
        match v {
            // 0 and -0 are one key.
            Val::Num(n) if !n.is_nan() => Some(Key::Num((n + 0.0).to_bits())),
            Val::Text(t) => Some(Key::Text(lower(t))),
            Val::Bool(b) => Some(Key::Bool(*b)),
            _ => None,
        }
    }
}

struct Known {
    cells: Weak<[Option<Val>]>,
    /// The first key and the way to the next one.
    from: (usize, usize),
    looks: u32,
    map: HashMap<Key, u32>,
}

/// Lists shorter than this are looked through each time.
const LEAST: usize = 64;
/// A map is made at this look.
const LOOKS: u32 = 3;
const MOST: usize = 24;

thread_local! {
    static KNOWN: RefCell<Vec<Known>> = const { RefCell::new(Vec::new()) };
}

/// The first of the `n` keys at `start`, `start + step`... that is equal to `v` (text without case). None: there is no map, so look
/// through them. A text with wildcards has no key.
pub(super) fn first(cells: &Cells, start: usize, step: usize, n: usize, v: &Val) -> Option<Option<usize>> {
    if n < LEAST || matches!(v, Val::Text(t) if t.contains(['*', '?', '~'])) {
        return None;
    }
    let key = Key::of(v)?;
    KNOWN.with(|k| {
        let mut all = k.try_borrow_mut().ok()?;
        let at = match all.iter().position(|e| e.from == (start, step) && std::ptr::addr_eq(e.cells.as_ptr(), Arc::as_ptr(cells))) {
            Some(i) => i,
            None => {
                all.retain(|e| e.cells.strong_count() > 0);
                if all.len() >= MOST {
                    all.remove(0);
                }
                all.push(Known { cells: Arc::downgrade(cells), from: (start, step), looks: 0, map: HashMap::new() });
                all.len() - 1
            }
        };
        let e = &mut all[at];
        e.looks += 1;
        if e.looks < LOOKS {
            return None;
        }
        if e.looks == LOOKS {
            for i in 0..n {
                if let Some(k) = cells.get(start + i * step).and_then(Option::as_ref).and_then(Key::of) {
                    e.map.entry(k).or_insert(i as u32);
                }
            }
        }
        // A number that is no number is equal to each number.
        Some(e.map.get(&key).map(|i| *i as usize))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_finds_what_a_look_through_finds() {
        let cells: Cells = (0..200).map(|i| match i % 4 { 0 => Some(Val::Num(f64::from(i / 8))), 1 => Some(Val::Text(format!("Item{}", i / 8))), 2 => None, _ => Some(Val::Bool(i > 100)) }).collect::<Vec<_>>().into();
        for v in [Val::Num(3.0), Val::Num(-0.0), Val::Num(3.5), Val::Text("iTEM7".into()), Val::Text("no".into()), Val::Bool(true)] {
            let slow = cells.iter().position(|c| super::super::search::order(c, &v) == Some(std::cmp::Ordering::Equal));
            (0..5).filter_map(|_| first(&cells, 0, 1, 200, &v)).for_each(|f| assert_eq!(f, slow));
            assert_eq!(first(&cells, 0, 1, 200, &v), Some(slow));
        }
        assert_eq!(first(&cells, 0, 1, 200, &Val::Text("Item*".into())), None);
        assert_eq!(first(&cells, 0, 1, 200, &Val::Blank), None);
    }
}
