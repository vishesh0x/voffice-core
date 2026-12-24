//! PDF files as bytes. The tools are in the core; here is only what opening and combining them needs.

use super::Problem;
use crate::{pdf, pdf_repair};

/// The PDF without its encryption, and the password that opened it. A file with only an owner password opens without one.
pub fn unlock(bytes: &[u8], password: Option<&str>) -> Result<(Vec<u8>, Option<String>), Problem> {
    let (encrypted, _, _) = pdf::security(bytes).unwrap_or((false, String::new(), pdf::Allowed::ALL));
    if !encrypted {
        return match pdf::page_count(bytes) {
            Ok(_) => Ok((bytes.to_vec(), None)),
            // A damaged file: the core rebuilds what it can.
            Err(e) => match pdf_repair::repair(bytes) {
                Ok(b) if pdf::page_count(&b).is_ok() => Ok((b, None)),
                _ => Err(Problem::core(e)),
            },
        };
    }
    match password.filter(|p| !p.is_empty()) {
        Some(p) => pdf::unlock(bytes, p).map(|b| (b, Some(p.to_string()))).map_err(Problem::core),
        // Only the owner's limits: it reads with an empty password.
        None => match pdf::unlock(bytes, "") {
            Ok(b) => Ok((b, None)),
            Err(_) => Err(Problem::PasswordNeeded),
        },
    }
}
