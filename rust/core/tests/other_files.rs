//! Bad and unusual text, Markdown, HTML and picture files: everything that can go wrong in the "other" file
//! family (not Word, Sheets, Slides or PDF). Each test names the case from voffice-robustness/other.md.
//! The text files are in fixtures/text (made by fixtures/text/make.py).

use documents_core::office_logic::{decode_text, looks_binary};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/text/", $name)).as_slice()
    };
}

const LATIN: &str = "Hello, café naïve résumé\r\nSecond line\r\n";

// T1, T2, T5: the encodings that already worked keep working.
#[test]
fn known_encodings_decode() {
    assert_eq!(decode_text(fixture!("utf8-bom.txt")), LATIN);
    assert_eq!(decode_text(fixture!("utf16le-bom.txt")), LATIN);
    assert!(decode_text(fixture!("cp1252.txt")).starts_with(LATIN));
    assert!(decode_text(fixture!("cp1252.txt")).contains("\u{201C}quoted\u{201D} \u{20AC}5"));
}

// T3: UTF-16 without a byte-order mark showed a NUL between all letters.
#[test]
fn utf16_without_bom_decodes() {
    assert_eq!(decode_text(fixture!("utf16le-nobom.txt")), LATIN);
    assert_eq!(decode_text(fixture!("utf16be-nobom.txt")), LATIN);
    assert!(!looks_binary(fixture!("utf16le-nobom.txt")), "BOM-less UTF-16 text is text");
    assert!(!looks_binary(fixture!("utf16be-nobom.txt")));
    // Short or mixed data is not guessed as UTF-16.
    assert_eq!(decode_text(b"a\0b\0"), "a\0b\0");
    assert!(looks_binary(&[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0]), "control characters in UTF-16 are still binary");
}

// T4: one bad byte made the whole file Windows-1252, so every accented letter became two wrong letters.
#[test]
fn mostly_utf8_keeps_its_letters() {
    assert_eq!(decode_text(fixture!("utf8-one-bad-byte.txt")), "café naïve résumé \u{FFFD} end\n");
    assert_eq!(decode_text(fixture!("utf8-cut-at-end.txt")), "café \u{FFFD}");
    // Text with no valid UTF-8 sequence at all is still Windows-1252.
    assert_eq!(decode_text(&[b'c', b'a', b'f', 0xE9, b' ', 0xE8]), "café è");
}
