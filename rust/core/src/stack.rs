//! Stack guard for formula evaluation.
//!
//! Evaluation is recursive: a formula that refers to a formula goes one level deeper, and so does every pair of brackets. The
//! engine runs on the caller's thread, and on Android or the JVM that is often a thread with only about 1 MB of stack, part of it
//! already in use. Running out of stack aborts the whole app, so each evaluation has a budget in bytes (the same for debug builds,
//! with big frames, and release builds). A formula that goes past it gets an error. `deep_run` then sees that the budget ran out,
//! forgets the values worked out so far and runs the work again on a helper thread with a big stack, so normal deep chains still
//! get their values and only absurd ones stay errors.

use std::cell::Cell;

/// Stack one evaluation may use on the caller's thread.
const CALLER_BUDGET: usize = 448 * 1024;
/// Stack of the helper thread for deep formulas, and the part of it one evaluation may use.
const HELPER_STACK: usize = 128 * 1024 * 1024;
const HELPER_BUDGET: usize = HELPER_STACK - 2 * 1024 * 1024;

thread_local! {
    /// Stack address where the outermost evaluation on this thread started (0 when none runs).
    static TOP: Cell<usize> = const { Cell::new(0) };
    static BUDGET: Cell<usize> = const { Cell::new(CALLER_BUDGET) };
    /// Set when an evaluation on this thread ran out of its budget.
    static HIT: Cell<bool> = const { Cell::new(false) };
}

/// Address of a local, which is close to the current top of the stack.
#[inline(never)]
fn here() -> usize {
    let x = 0u8;
    std::hint::black_box(&x) as *const u8 as usize
}

/// Runs one evaluation; the outermost one on the thread marks where its stack use starts.
pub(crate) fn guarded<T>(f: impl FnOnce() -> T) -> T {
    let outer = TOP.with(Cell::get) == 0;
    if outer {
        TOP.with(|t| t.set(here()));
    }
    let out = f();
    if outer {
        TOP.with(|t| t.set(0));
    }
    out
}

/// Whether this evaluation has used up its stack budget (and notes that it did).
pub(crate) fn deep() -> bool {
    let top = TOP.with(Cell::get);
    let hit = top != 0 && top.saturating_sub(here()) > BUDGET.with(Cell::get);
    if hit {
        HIT.with(|h| h.set(true));
    }
    hit
}

/// Whether most of the stack budget of this evaluation is used up. A chain of cells then goes on from a new start
/// (see `Sheet::eval_in`), which needs no bigger stack.
pub(crate) fn tight() -> bool {
    let top = TOP.with(Cell::get);
    top != 0 && top.saturating_sub(here()) > BUDGET.with(Cell::get) / 4 * 3
}

/// Runs `f` on `target`. When an evaluation inside it ran out of the caller's budget, calls `forget` (the memoised errors are not
/// the real values) and runs `f` again on a helper thread with a big stack. If the helper cannot start, the first result stays.
pub(crate) fn deep_run<S: Send, T: Send>(target: &mut S, forget: impl Fn(&S), f: impl Fn(&mut S) -> T + Sync) -> T {
    let before = HIT.with(|h| h.replace(false));
    let first = f(target);
    let hit = HIT.with(|h| h.replace(before));
    if !hit {
        return first;
    }
    forget(target);
    let again = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("formula-deep".into())
            .stack_size(HELPER_STACK)
            .spawn_scoped(scope, || {
                BUDGET.with(|b| b.set(HELPER_BUDGET));
                f(target)
            })
            .ok()
            .and_then(|h| h.join().ok())
    });
    match again {
        Some(v) => v,
        None => first,
    }
}
