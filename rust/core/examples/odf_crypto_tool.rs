//! Lock or unlock an OpenDocument file from the command line, for checking against LibreOffice:
//! `cargo run -p documents-core --example odf_crypto_tool -- lock in.odt out.odt PASSWORD`
use std::process::exit;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 5 {
        eprintln!("usage: odf_crypto_tool lock|unlock in out password");
        exit(2);
    }
    let bytes = std::fs::read(&a[2]).expect("read input");
    let out = match a[1].as_str() {
        "lock" => documents_core::odf_crypto::encrypt(&bytes, &a[4]),
        "unlock" => documents_core::odf_crypto::decrypt(&bytes, &a[4]),
        _ => exit(2),
    }
    .expect("crypto");
    std::fs::write(&a[3], out).expect("write output");
}
