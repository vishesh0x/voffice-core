//! Shows what the thesaurus and the grammar check say, for a look by a person.
//!
//!     cargo run --example words_tool -- word happy jobs bought
//!     cargo run --example words_tool -- text "He go home."
//!     cargo run --release --example words_tool -- file sentences.txt      each line is a text; shows the lines with a problem
//!     cargo run --release --example words_tool -- pairs faults.txt        "fault => right" in each line; shows what is repaired
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "file") {
        let text = args.get(1).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        for l in text.lines() {
            for i in documents_core::docs::grammar::check(l, "en") {
                let u: Vec<u16> = l.encode_utf16().collect();
                let at = String::from_utf16_lossy(&u[i.start as usize..i.end as usize]);
                println!("{} [{at}] -> {:?} | {l}", i.rule, i.suggestions);
            }
        }
        return;
    }
    if args.first().is_some_and(|a| a == "pairs") {
        let text = args.get(1).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        for (l, right) in text.lines().filter_map(|l| l.split_once(" => ")) {
            let mut u: Vec<u16> = l.encode_utf16().collect();
            let mut last = u32::MAX;
            for i in documents_core::docs::grammar::check(l, "en").into_iter().rev().filter(|i| !i.suggestions.is_empty()) {
                if i.end <= last {
                    last = i.start;
                    u.splice(i.start as usize..i.end as usize, i.suggestions[0].encode_utf16());
                }
            }
            let got = String::from_utf16_lossy(&u);
            println!("{} {got}{}", if got == right { "ok " } else { "NO " }, if got == right { String::new() } else { format!("   (wanted: {right})") });
        }
        return;
    }
    for a in args.iter().skip(1) {
        println!("== {a}");
        if args[0] == "word" {
            for s in documents_core::docs::thesaurus::lookup(a) {
                println!("  {:?} | {} | {}", s.kind, s.words.join(", "), s.meaning);
            }
        } else {
            for i in documents_core::docs::grammar::check(a, "en") {
                println!("  {}..{} {} | {} | {:?}", i.start, i.end, i.rule, i.message, i.suggestions);
            }
        }
    }
}
