//! Files with a password: Office (.docx, .xlsx, .pptx) and OpenDocument (.odt, .ods, .odp). A PDF has its own functions.

use crate::CoreError;
use documents_core::file::protect::Protection;
use documents_core::office_crypto as oc;

/// How a file is protected with a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileProtection {
    /// A Word, Excel or PowerPoint file.
    Office,
    /// An OpenDocument file with each file in it encrypted.
    OpenDocument,
    /// An OpenDocument file as LibreOffice 24.8 and later save it.
    OpenDocumentWhole,
}

impl From<Protection> for FileProtection {
    fn from(p: Protection) -> Self {
        match p {
            Protection::Office | Protection::OldOffice => FileProtection::Office,
            Protection::OpenDocument => FileProtection::OpenDocument,
            Protection::OpenDocumentWhole => FileProtection::OpenDocumentWhole,
        }
    }
}

impl From<FileProtection> for Protection {
    fn from(p: FileProtection) -> Self {
        match p {
            FileProtection::Office => Protection::Office,
            FileProtection::OpenDocument => Protection::OpenDocument,
            FileProtection::OpenDocumentWhole => Protection::OpenDocumentWhole,
        }
    }
}

/// How the Office or OpenDocument file in `data` is protected with a password, or none. An app asks for the password,
/// opens the file from [file_unprotect], and gives this value to [file_protect] for each save over the file.
#[uniffi::export]
pub fn file_protection(data: Vec<u8>) -> Option<FileProtection> {
    Protection::of(&data).map(Into::into)
}

/// The plain package (a zip that the readers open) of a protected Office or OpenDocument file; a file with no
/// protection comes back as it is. Errors: `PasswordRequired` for an empty password, `WrongPassword`, `Unsupported`
/// for a kind of protection that Voffice cannot open, or `Corrupt`.
#[uniffi::export]
pub fn file_unprotect(data: Vec<u8>, password: String) -> Result<Vec<u8>, CoreError> {
    match Protection::of(&data) {
        Some(kind) if password.is_empty() => kind.open_free(&data).ok_or(()).or_else(|()| kind.open(&data, "")).map_err(CoreError::new),
        Some(kind) => kind.open(&data, &password).map_err(CoreError::new),
        None => Ok(data),
    }
}

/// `package` (a plain package) protected with `password`, in the kind that the file had when it opened.
/// Error: `PasswordRequired` for an empty password.
#[uniffi::export]
pub fn file_protect(package: Vec<u8>, password: String, protection: FileProtection) -> Result<Vec<u8>, CoreError> {
    Protection::from(protection).close(&package, &password).map_err(CoreError::new)
}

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

/// `package` (a .docx, .xlsx or .pptx zip) protected with `password`, as Office 2010 and later save it (AES-256,
/// SHA-512). Word, Excel, PowerPoint and LibreOffice open it with the password. Error: `PasswordRequired` for an
/// empty password.
#[uniffi::export]
pub fn office_encrypt(package: Vec<u8>, password: String) -> Result<Vec<u8>, CoreError> {
    oc::encrypt(&package, &password).map_err(CoreError::new)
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
        assert!(!office_is_encrypted(plain.clone()));
        assert!(matches!(office_decrypt(file.clone(), "wrong".into()), Err(CoreError::WrongPassword { .. })));
        assert!(matches!(office_decrypt(file, String::new()), Err(CoreError::PasswordRequired { .. })));
        let again = office_encrypt(plain.clone(), "new one".into()).unwrap();
        assert_eq!(office_decrypt(again, "new one".into()).unwrap(), plain);
        assert!(matches!(office_encrypt(plain, String::new()), Err(CoreError::PasswordRequired { .. })));
    }

    #[test]
    fn office_and_open_document_files_keep_the_kind_of_their_protection() {
        for (name, pass, kinds) in [
            ("agile-report.docx", PASSWORD, vec![FileProtection::Office]),
            ("lo-report.odt", "test1234", vec![FileProtection::OpenDocument, FileProtection::OpenDocumentWhole]),
        ] {
            let file = fixture(name);
            assert_eq!(file_protection(file.clone()), Some(kinds[0]), "{name}");
            assert!(matches!(file_unprotect(file.clone(), "wrong".into()), Err(CoreError::WrongPassword { .. })), "{name}");
            assert!(matches!(file_unprotect(file.clone(), String::new()), Err(CoreError::PasswordRequired { .. })), "{name}");
            let plain = file_unprotect(file, pass.into()).unwrap();
            assert_eq!(file_protection(plain.clone()), None, "{name}");
            assert_eq!(file_unprotect(plain.clone(), String::new()).unwrap(), plain, "a plain file comes back as it is");
            for kind in kinds {
                let again = file_protect(plain.clone(), "new one".into(), kind).unwrap();
                assert_eq!(file_protection(again.clone()), Some(kind), "{name}");
                assert!(file_unprotect(again, "new one".into()).unwrap().starts_with(b"PK"), "{name}");
            }
        }
    }
}
