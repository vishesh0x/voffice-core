//! Kinds of failure, so that the app can show a message in the user's language for each kind instead of the English
//! text of the error.
//!
//! The readers and tools return their errors as English sentences. [`kind_of`] sorts such a sentence into a kind. The
//! FFI turns the kind into its own `CoreError` variant, and the sentence stays as the detail.

/// What went wrong, as the app tells the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file is encrypted and no password was given (or Voffice cannot open this kind of protected file yet).
    PasswordRequired,
    /// The password that was given does not open the file.
    WrongPassword,
    /// The file is damaged, cut short or not well formed.
    Corrupt,
    /// The file uses a feature or version that Voffice does not support.
    Unsupported,
    /// The file, or a part inside it, is above a size limit.
    TooLarge,
    /// The file is not of the type that was asked for (a .docx reader got something else).
    WrongFormat,
    /// Anything else: a bad argument, a page number out of range, a value the user typed.
    Other,
}

/// The kind of an error message from the core (and from the zip, XML and PDF libraries it uses).
pub fn kind_of(message: &str) -> ErrorKind {
    let m = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&["incorrect password", "wrong password", "password is incorrect", "invalid password"]) {
        ErrorKind::WrongPassword
    } else if has(&["password", "encrypted", "drm"]) {
        ErrorKind::PasswordRequired
    } else if has(&["too large", "too many files", "too big", "zip bomb"]) {
        ErrorKind::TooLarge
    } else if m.starts_with("unsupported") || has(&["not supported", "cannot open", "can’t open", "can't open", "only gray and rgb"]) {
        ErrorKind::Unsupported
    } else if m.starts_with("not a readable") {
        // A PDF the parser cannot read: most often a damaged file, rarely another type with a .pdf name.
        ErrorKind::Corrupt
    } else if m.starts_with("not a ") || m.starts_with("not an ") || has(&["header not found", "is not a pdf", "unknown markup", "invalid zip archive", "could not find eocd", "could not find central directory"]) {
        ErrorKind::WrongFormat
    } else if has(&[
        "broken", "damaged", "truncated", "corrupt", "xml error", "unbalanced xml", "invalid", "unexpected end", "eof",
        "no pages", "no slides", "shorter than", "malformed", "cross-reference", "xref", "parse",
    ]) {
        ErrorKind::Corrupt
    } else {
        ErrorKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_messages_get_their_kind() {
        assert_eq!(kind_of(crate::legacy::PASSWORD), ErrorKind::PasswordRequired);
        assert_eq!(kind_of(crate::slides::model::PASSWORD_MESSAGE), ErrorKind::PasswordRequired);
        assert_eq!(kind_of("This PDF is password protected"), ErrorKind::PasswordRequired);
        assert_eq!(kind_of("Incorrect password"), ErrorKind::WrongPassword);
        assert_eq!(kind_of("This book is protected with DRM, so Voffice can’t open it"), ErrorKind::PasswordRequired);
        assert_eq!(kind_of("The package is too large to open"), ErrorKind::TooLarge);
        assert_eq!(kind_of("Too many files inside the package"), ErrorKind::TooLarge);
        assert_eq!(kind_of("Unsupported Word version"), ErrorKind::Unsupported);
        assert_eq!(kind_of("Not a .pptx file"), ErrorKind::WrongFormat);
        assert_eq!(kind_of("Not an OpenDocument file"), ErrorKind::WrongFormat);
        assert_eq!(kind_of("Broken Word document"), ErrorKind::Corrupt);
        assert_eq!(kind_of("This book is damaged"), ErrorKind::Corrupt);
        assert_eq!(kind_of("XML error: ill-formed document"), ErrorKind::Corrupt);
        assert_eq!(kind_of("Page 9 is not in this document"), ErrorKind::Other);
        assert_eq!(kind_of("A name is needed"), ErrorKind::Other);
    }

    #[test]
    fn real_reader_errors_get_their_kind() {
        let e = crate::xlsx::read(b"hello").err().unwrap_or_default();
        assert_eq!(kind_of(&e), ErrorKind::WrongFormat, "{e}");
        let e = crate::doc::docx::read(b"hello", false, false).err().map(|e| e.0).unwrap_or_default();
        assert!(matches!(kind_of(&e), ErrorKind::WrongFormat | ErrorKind::Corrupt), "{e}");
        let e = crate::pdf::page_count(b"%PDF-1.7\n1 0 obj").err().unwrap_or_default();
        assert_eq!(kind_of(&e), ErrorKind::Corrupt, "{e}");
    }
}
