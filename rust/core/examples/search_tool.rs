//! Developer tool: prints the search hits of a PDF so they can be compared with PyMuPDF (testdata/pdf_text_parity.py).
//! Usage: search_tool <file.pdf> <queries.txt> [text]   (one query per line; with a third argument also prints each page's text)
use documents_core::pdf_text::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let queries: Vec<String> = std::fs::read_to_string(&a[2]).unwrap().lines().map(String::from).collect();
    let pages = pages_text(&bytes).unwrap();
    if a.len() > 3 {
        for (i, p) in pages.iter().enumerate() {
            println!("TEXT\t{i}\t{}", p.text().replace('\n', "⏎"));
        }
    }
    for q in &queries {
        for (i, p) in pages.iter().enumerate() {
            for r in p.find(q) {
                println!("{q}\t{i}\t{}\t{}\t{}\t{}", r.l, r.t, r.r, r.b);
            }
        }
    }
}
