//! Files with a password: the Office kind (.docx, .xlsx, .pptx) and the OpenDocument kind (.odt, .ods, .odp), behind
//! one set of functions. An app asks for the password, opens the plain package, and protects each save in the same way.

use crate::{odf_crypto, office_crypto};

/// How a file is protected. A save keeps the kind that the file had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// An Office package inside an OLE file.
    Office,
    /// An OpenDocument package with each file in it encrypted.
    OpenDocument,
    /// The form of LibreOffice 24.8 and later: one encrypted file that holds the full package.
    OpenDocumentWhole,
}

impl Protection {
    /// The protection of the file in `bytes`; none for a plain file. (A PDF has its own functions.)
    pub fn of(bytes: &[u8]) -> Option<Protection> {
        if office_crypto::is_encrypted_package(bytes) {
            Some(Protection::Office)
        } else if odf_crypto::is_encrypted(bytes) {
            Some(if odf_crypto::is_wholesome(bytes) { Protection::OpenDocumentWhole } else { Protection::OpenDocument })
        } else {
            None
        }
    }

    /// The plain package (a zip) of a file with this protection.
    pub fn open(self, bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
        match self {
            Protection::Office => office_crypto::decrypt(bytes, password),
            Protection::OpenDocument | Protection::OpenDocumentWhole => odf_crypto::decrypt(bytes, password),
        }
    }

    /// `package` (a plain package) with this protection and `password`.
    pub fn close(self, package: &[u8], password: &str) -> Result<Vec<u8>, String> {
        match self {
            Protection::Office => office_crypto::encrypt(package, password),
            Protection::OpenDocument => odf_crypto::encrypt(package, password),
            Protection::OpenDocumentWhole => odf_crypto::encrypt_wholesome(package, password),
        }
    }
}
