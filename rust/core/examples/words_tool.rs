//! Shows what the thesaurus and the grammar check say, for a look by a person.
//!
//!     cargo run --example words_tool -- word happy jobs bought
//!     cargo run --example words_tool -- text "He go home."
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
