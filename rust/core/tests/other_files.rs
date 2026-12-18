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

use documents_core::core_more::{read_text_doc, TextPara};

fn texts(paras: &[TextPara]) -> Vec<String> {
    paras.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect()
}

// T8, T9, T10: CRLF, LF, a lone CR and U+2028 / U+2029 all end a line, in text and in Markdown.
#[test]
fn every_line_end_starts_a_line() {
    let cr = decode_text(fixture!("cr-only.txt"));
    assert_eq!(texts(&read_text_doc(&cr, false).0), ["first", "second", "third", ""]);
    assert_eq!(texts(&read_text_doc(&cr, true).0), ["first", "second", "third"]);
    let mixed = decode_text(fixture!("mixed-ends.txt"));
    assert_eq!(texts(&read_text_doc(&mixed, false).0), ["one", "two", "three", "four", "five", "six", ""]);
    // A CRLF pair is one line end, not two.
    assert_eq!(texts(&read_text_doc("a\r\n\r\nb", false).0), ["a", "", "b"]);
}

// T11: empty files, a BOM alone and line ends alone open as empty paragraphs and never fail.
#[test]
fn empty_text_files_open() {
    for f in [fixture!("empty.txt"), fixture!("bom-only.txt"), fixture!("only-line-ends.txt")] {
        let s = decode_text(f);
        let (plain, _) = read_text_doc(&s, false);
        assert!(texts(&plain).iter().all(|t| t.is_empty()), "{s:?}");
        let (md, notes) = read_text_doc(&s, true);
        assert!(md.is_empty() && notes.is_empty());
    }
}

use documents_core::core_more::{doc_to_markdown, md_inline, TEXT_LINE_CUT};
use std::time::{Duration, Instant};

fn within<R>(limit: Duration, what: &str, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let r = f();
    // Debug builds are slow; the limits are far above the time a linear pass takes and far below the old times.
    assert!(start.elapsed() < limit, "{what} took {:?}", start.elapsed());
    r
}

fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

// M1: many "[" on one line took time in the square of the line length.
#[test]
fn many_brackets_are_fast() {
    for line in ["[".repeat(200_000), "[a](".repeat(50_000), "[x] ](".repeat(30_000), "![".repeat(100_000)] {
        let runs = within(Duration::from_secs(3), "md_inline", || md_inline(&line));
        assert!(!runs.is_empty());
    }
    // Links still work.
    let r = md_inline("see [the site](https://example.com) and [b](c)");
    assert_eq!(r.iter().filter(|r| r.link.is_some()).count(), 2);
}

// M2: a huge footnote number made one empty note for each number up to it.
#[test]
fn huge_footnote_numbers_are_text() {
    let (paras, notes) = within(Duration::from_secs(2), "read", || read_text_doc("x[^1]\n[^1]: one\n[^2000000000]: big\n[^99999999]: big", true));
    assert_eq!(notes, ["one"]);
    assert_eq!(texts(&paras).iter().filter(|t| t.ends_with(": big")).count(), 2, "the big definitions stay visible as text: {:?}", texts(&paras));
}

// T13: a very long Markdown line is cut into joined pieces, as plain text is, and saved as one line again.
#[test]
fn long_markdown_lines_are_cut_and_saved_whole() {
    let line = format!("start **bold {} end** tail", "word ".repeat(200_000));
    let src = format!("# Title\n\n{line}\n\n```\n{}\n```\n", "x".repeat(50_000));
    let (paras, notes) = within(Duration::from_secs(5), "read", || read_text_doc(&src, true));
    assert!(paras.iter().all(|p| p.runs.iter().map(|r| utf16(&r.text)).sum::<usize>() <= TEXT_LINE_CUT as usize));
    assert!(paras.iter().filter(|p| p.joined).count() > 200);
    let out = doc_to_markdown(&paras, &notes);
    assert!(out.contains(&line), "the long line is written back as one line with its bold");
    assert!(out.contains(&"x".repeat(50_000)), "the long code line is written back whole");
    assert_eq!(out.lines().filter(|l| l.len() > 10_000).count(), 2);
}
