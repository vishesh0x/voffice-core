//! How much memory and time the words take. Linux only.
//!
//!     cargo run --release --example words_memory
use documents_core::docs::{grammar, thesaurus};
use std::time::Instant;

fn kb() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix("RssAnon:")).and_then(|l| l.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}

fn main() {
    let start = kb();
    let t = Instant::now();
    let n = grammar::check("He go home.", "en").len();
    println!("grammar, first check: {:?}, {} KB more ({n} problem)", t.elapsed(), kb() - start);
    let p = "The manager want to see the report before the meeting, and everyone have a copy of it. We discussed about the budget last week.";
    let texts = vec![p; 5_000];
    let t = Instant::now();
    let v = grammar::check_document(&texts, "en");
    println!("grammar, {} words: {:?}, {} problems", p.split(' ').count() * texts.len(), t.elapsed(), v.len());
    drop(v);
    println!("after it: {} KB more", kb().saturating_sub(start));
    let before = kb();
    let t = Instant::now();
    let n = thesaurus::lookup("happy").len();
    println!("thesaurus, first word: {:?}, {} KB more ({n} groups)", t.elapsed(), kb().saturating_sub(before));
    let t = Instant::now();
    for w in ["set", "running", "companies", "light", "xqzt"] {
        thesaurus::lookup(w);
    }
    println!("thesaurus, five more words: {:?}, {} KB more", t.elapsed(), kb().saturating_sub(before));
}
