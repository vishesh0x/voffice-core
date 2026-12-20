#![no_main]
//! The hand-written DER reader of pdf_sign.rs: CMS SignedData (signatures and time stamps) and X.509 certificates.
use documents_core::pdf_sign;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    pdf_sign::fuzz_der(data);
});
