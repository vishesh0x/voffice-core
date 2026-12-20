//! Password-protected Office files (.docx, .xlsx, .pptx and their templates).

use crate::CoreError;
use documents_core::office_crypto as oc;

/// True when `data` is an Office file protected with a password (an OLE container with an encrypted package).
/// The app asks for the password and calls [office_decrypt] before it opens the file.
#[uniffi::export]
pub fn office_is_encrypted(data: Vec<u8>) -> bool {
    oc::is_encrypted_package(&data)
}

/// The plain package (a zip that the readers open) of a password-protected Office file.
/// Errors: `PasswordRequired` for an empty password, `WrongPassword`, `Unsupported` for a kind of protection that
/// Voffice cannot open, or `Corrupt`.
#[uniffi::export]
pub fn office_decrypt(data: Vec<u8>, password: String) -> Result<Vec<u8>, CoreError> {
    oc::decrypt(&data, &password).map_err(CoreError::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "Voffice-pässword 1";

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../core/tests/fixtures/encrypted/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn a_protected_file_opens_with_its_password_and_says_why_it_does_not() {
        let file = fixture("agile-report.docx");
        assert!(office_is_encrypted(file.clone()));
        let plain = office_decrypt(file.clone(), PASSWORD.into()).unwrap();
        assert!(plain.starts_with(b"PK"));
        assert!(!office_is_encrypted(plain));
        assert!(matches!(office_decrypt(file.clone(), "wrong".into()), Err(CoreError::WrongPassword { .. })));
        assert!(matches!(office_decrypt(file, String::new()), Err(CoreError::PasswordRequired { .. })));
    }
}
