//! Developer tool: lists or fills the form fields of a PDF so the result can be inspected with PyMuPDF.
//! Usage: form_tool read <in.pdf>  |  form_tool fill <in.pdf> <out.pdf> <flatten 0|1> name=value ...
use documents_core::pdf_forms::*;
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[2]).unwrap();
    match a[1].as_str() {
        "read" => {
            for f in read_fields(&bytes).unwrap() {
                println!("{:?}", f);
            }
        }
        _ => {
            let values: BTreeMap<String, String> = a[5..].iter().filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.replace("\\n", "\n"))).collect();
            let r = fill(&bytes, &values, a[4] == "1").unwrap();
            std::fs::write(&a[3], r.bytes).unwrap();
            println!("skipped: {:?}", r.skipped);
        }
    }
}
