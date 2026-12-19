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
    // In Markdown, lines with no blank line between them are one paragraph, with a line break between them.
    assert_eq!(texts(&read_text_doc(&cr, true).0), ["first\nsecond\nthird"]);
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
    assert_eq!(texts(&paras).concat().matches(": big").count(), 2, "the big definitions stay visible as text: {:?}", texts(&paras));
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

use documents_core::office_logic::detect_format;

fn detect(name: &str, head: &[u8]) -> String {
    detect_format(name, &head[..head.len().min(16)], false, None, None, None, looks_binary(head))
}

// P8, P10: pictures are found by their content; audio and video in the same containers are not pictures.
#[test]
fn pictures_and_media_are_told_apart() {
    assert_eq!(detect("a", b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00"), "image");
    assert_eq!(detect("a", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"), "image");
    assert_eq!(detect("a", b"GIF89a\x01\x00\x01\x00\x80\x00\x00"), "image");
    assert_eq!(detect("a", b"RIFF\x24\x00\x00\x00WEBPVP8 "), "image");
    assert_eq!(detect("a", b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00"), "image");
    assert_eq!(detect("a", b"\x00\x00\x00\x1cftypavif\x00\x00\x00\x00"), "image");
    assert_eq!(detect("a.bmp", b"BM\x36\x00\x0c\x00\x00\x00\x00\x00\x36\x00\x00\x00"), "image");
    // Audio and video.
    assert_eq!(detect("song.wav", b"RIFF\x24\x00\x00\x00WAVEfmt "), "unsupported");
    assert_eq!(detect("clip.avi", b"RIFF\x24\x00\x00\x00AVI LIST"), "unsupported");
    assert_eq!(detect("clip.mp4", b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00"), "unsupported");
    assert_eq!(detect("clip.mov", b"\x00\x00\x00\x14ftypqt  \x00\x00\x00\x00"), "unsupported");
    assert_eq!(detect("a.mp3", b"ID3\x03\x00\x00\x00\x00\x0f\x76"), "unsupported");
    // A text file that starts with "BM" is still text.
    assert_eq!(detect("notes.txt", b"BMW service notes for May"), "txt");
    assert_eq!(detect("notes", b"BMW service notes for May"), "txt");
}

// C1, C2: archives, programs and binary data with no known name get a clear "can't open" in place of garbage
// letters in the document editor or a PDF error.
#[test]
fn files_voffice_cannot_open_are_named_so() {
    assert_eq!(detect("data", b"\x01\x02\x00\x00\x05\x06\x07\x08\x09"), "unsupported");
    assert_eq!(detect("data.bin", b"\x01\x02\x00\x00\x05\x06\x07\x08\x09"), "unsupported");
    assert_eq!(detect("log.txt.gz", b"\x1f\x8b\x08\x00\x00\x00\x00\x00"), "unsupported");
    assert_eq!(detect("notes.txt", b"\x1f\x8b\x08\x00\x00\x00\x00\x00"), "unsupported");
    assert_eq!(detect("a.7z", b"7z\xBC\xAF\x27\x1C\x00\x04"), "unsupported");
    assert_eq!(detect("app", b"\x7fELF\x02\x01\x01\x00"), "unsupported");
    // An EPUB is a book now (epub_books_open_in_reading_order); a plain zip still cannot be opened.
    assert_eq!(detect_format("book.epub", b"PK\x03\x04", false, None, None, None, true), "epub");
    assert_eq!(detect_format("files.zip", b"PK\x03\x04", false, None, None, None, true), "unsupported");
    assert_eq!(detect_format("mail.msg", &[0xD0, 0xCF, 0x11, 0xE0], false, None, None, None, true), "unsupported");
    // A damaged Office file keeps its own reader, which explains what is wrong.
    assert_eq!(detect_format("report.docx", b"PK\x03\x04", false, None, None, None, true), "docx");
    assert_eq!(detect_format("old.xls", &[0xD0, 0xCF, 0x11, 0xE0], false, None, None, None, true), "xls");
    // Text with no name, and text with a stray NUL under a text name, still open as text.
    assert_eq!(detect("readme", b"Hello there, this is text"), "txt");
    assert_eq!(detect("crash.log.txt", b"line one\n\x00\x00\x00"), "txt");
    // BOM-less UTF-16 with no name is text.
    let u16: Vec<u8> = "Hello, world".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(detect("export", &u16), "txt");
}

// C3: an empty spreadsheet, presentation or PDF opens in its own viewer, not in the document editor.
#[test]
fn empty_files_keep_their_family() {
    for (name, want) in [("a.xlsx", "xlsx"), ("a.ods", "ods"), ("a.pptx", "pptx"), ("a.pdf", "pdf"), ("a.docx", "txt"), ("a.txt", "txt"), ("a", "txt")] {
        assert_eq!(detect(name, b""), want, "{name}");
    }
}

use documents_core::core_more::doc_to_plain;
use documents_core::office_logic::{encode_text, text_form};

/// Opens [bytes] as plain text and saves it again without a change, as the app does.
fn open_and_save(bytes: &[u8]) -> Vec<u8> {
    let (paras, notes) = read_text_doc(&decode_text(bytes), false);
    encode_text(&doc_to_plain(&paras, &notes), text_form(bytes))
}

// T16, T17: a text file saved with no change is the same file: its encoding, byte-order mark, line ends,
// tabs, spaces and last line stay as they were.
#[test]
fn unchanged_text_saves_byte_for_byte() {
    for f in [
        fixture!("utf8-bom.txt"), fixture!("utf16le-bom.txt"),
        fixture!("cp1252.txt"), fixture!("cr-only.txt"), fixture!("no-final-newline.txt"), fixture!("rtl-emoji.txt"),
        fixture!("controls.txt"), fixture!("empty.txt"), fixture!("bom-only.txt"),
    ] {
        assert_eq!(open_and_save(f), f, "{:?}", decode_text(f));
    }
    // UTF-16 without a mark is saved with one, so it is never taken for binary data when it is opened again.
    assert_eq!(open_and_save(fixture!("utf16le-nobom.txt")), [&[0xFF, 0xFE][..], fixture!("utf16le-nobom.txt")].concat());
    assert_eq!(open_and_save(fixture!("utf16be-nobom.txt")), [&[0xFE, 0xFF][..], fixture!("utf16be-nobom.txt")].concat());
    // A file with mixed line ends gets the first one everywhere.
    assert_eq!(open_and_save(fixture!("only-line-ends.txt")), b"\r\n\r\n\r\n\r\n");
    // A letter that Windows-1252 cannot hold is written as UTF-8, not lost.
    let form = text_form(fixture!("cp1252.txt"));
    assert_eq!(decode_text(&encode_text("café Ж\n", form)), "café Ж\r\n");
}

// ---------------------------------------------------------------------------------------------------------------
// Fuzzing: random and mutated text, Markdown and HTML through every reader of this family. No input may panic,
// take long, or break the rules the editor depends on. The seed is fixed, so a failure can be repeated.

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Pieces that the readers treat in a special way, glued at random.
const TOKENS: &[&str] = &[
    "*", "**", "_", "__", "~~", "`", "```", "~~~", "[", "]", "(", ")", "](", "![", "[^1]", "[^9999]: n", "[^0]", "#", "## ",
    "###### ", "- ", "* ", "+ ", "1. ", "2) ", "> ", "| a | b |", "|---|---|", "\\", "\n", "\r", "\r\n", "\t", "    ",
    "\u{2028}", "\u{FEFF}", "<b>", "</b>", "<p>", "<div>", "</div>", "<table><tr><td>", "<!--", "-->", "<![CDATA[", "<script>",
    "&amp;", "&#x1F600;", "&#99999999;", "<a href=\"", "\"", "é", "Ж", "😀", "\u{0301}", "مرحبا", "a", "word ", " ",
];

fn random_text(r: &mut Rng, len: usize) -> String {
    (0..len).map(|_| TOKENS[r.below(TOKENS.len())]).collect()
}

#[test]
fn fuzz_text_markdown_and_html_readers() {
    let mut r = Rng(0x5EED_CAFE_F00D);
    for round in 0..3000 {
        let n = 1 + r.below(200);
        let text = random_text(&mut r, n);
        let start = Instant::now();
        for markdown in [false, true] {
            let (paras, notes) = read_text_doc(&text, markdown);
            assert!(notes.len() <= 9_999, "round {round}");
            for p in &paras {
                assert!(p.runs.iter().map(|x| utf16(&x.text)).sum::<usize>() <= TEXT_LINE_CUT as usize || !p.table.is_empty(), "round {round}");
            }
            let _ = if markdown { doc_to_markdown(&paras, &notes) } else { doc_to_plain(&paras, &notes) };
        }
        let _ = md_inline(&text);
        let _ = documents_core::docs::html::from_html(&text);
        assert!(start.elapsed() < Duration::from_secs(2), "round {round} took {:?}: {text:?}", start.elapsed());
    }
}

#[test]
fn fuzz_bytes_through_decode_and_detect() {
    let mut r = Rng(0xD1CE_0BAD_5EED);
    let seeds: Vec<&[u8]> = vec![
        fixture!("utf8-bom.txt"), fixture!("utf16le-nobom.txt"), fixture!("cp1252.txt"), fixture!("rtl-emoji.txt"), fixture!("controls.txt"),
        b"\x89PNG\r\n\x1a\n", b"RIFF\x00\x00\x00\x00WEBP", b"PK\x03\x04", b"%PDF-1.7", b"{\\rtf1",
    ];
    for round in 0..5000 {
        let mut b = seeds[r.below(seeds.len())].to_vec();
        for _ in 0..1 + r.below(8) {
            match r.below(4) {
                0 if !b.is_empty() => { let i = r.below(b.len()); b[i] = r.next() as u8; }
                1 => { let i = r.below(b.len() + 1); b.insert(i, r.next() as u8); }
                2 if !b.is_empty() => { let i = r.below(b.len()); b.truncate(i); }
                _ => b.extend((0..r.below(16)).map(|_| r.next() as u8)),
            }
        }
        let text = decode_text(&b);
        let form = text_form(&b);
        let _ = detect("x", &b);
        let _ = detect("x.txt", &b);
        // Text that the editor writes back (LF line ends) always reads back as the same text in its own form.
        let clean: String = text.replace(['\r', '\u{2028}', '\u{2029}'], "\n");
        let back = decode_text(&encode_text(&clean, form));
        let back = back.strip_prefix('\u{FEFF}').unwrap_or(&back).replace("\r\n", "\n").replace('\r', "\n");
        let clean = clean.strip_prefix('\u{FEFF}').unwrap_or(&clean).to_string();
        if !clean.contains('\0') && !clean.is_empty() {
            assert_eq!(back, clean, "round {round}: {b:?}");
        }
    }
}

// The plain text editor model gives back the exact text for any text without CR or Unicode separators.
#[test]
fn fuzz_plain_text_round_trip() {
    let mut r = Rng(0xABCD_1234_EF01);
    for round in 0..2000 {
        let n = 1 + r.below(300);
        let text: String = random_text(&mut r, n).replace(['\r', '\u{2028}', '\u{2029}'], "").trim_start_matches('\u{FEFF}').to_string();
        let (paras, notes) = read_text_doc(&text, false);
        assert_eq!(doc_to_plain(&paras, &notes), text, "round {round}");
    }
    // Also with lines far past the cut.
    let long = format!("{}\n{}", "abc ".repeat(5000), "x".repeat(9001));
    let (paras, notes) = read_text_doc(&long, false);
    assert_eq!(doc_to_plain(&paras, &notes), long);
}

// M3 to M9: a Markdown file opened and saved with no change keeps what it says. Before, a save took the marks
// off inline code, dropped task boxes, made each wrapped line its own paragraph, and put a backslash before
// rules, setext underlines, front matter and reference links.
#[test]
fn markdown_open_and_save_keeps_its_meaning() {
    let src = String::from_utf8(fixture!("readme.md").to_vec()).unwrap();
    let (paras, notes) = read_text_doc(&src, true);
    let out = doc_to_markdown(&paras, &notes);
    for kept in [
        "---\ntitle: Front matter\n---\n",                       // front matter, word for word, at the top
        "Intro with **bold**, *italic*, `code`, and a [link](https://example.com).", // inline code keeps its marks
        "# Project Title", "## Sub heading",                     // setext headings stay headings
        "![Logo](images/logo.png)",                              // a picture link
        "- [ ] task open\n- [x] task done",                      // task boxes
        "> quote line\n> second quote line",                    // one quote
        "\n***\n",                                               // a rule
        "Line with trailing two spaces  \nnext line.",           // a wrapped paragraph with a hard break
        "[ref link][1]", "[1]: https://example.com/ref",          // a reference link and its definition
        "```\nindented code\n```",                               // indented code stays code
        "[^1]: The note.",
    ] {
        assert!(out.contains(kept), "{kept:?} is not in:\n{out}");
    }
    assert!(out.starts_with("---\n"), "front matter stays first");
    assert!(!out.contains('\\'), "nothing in this file needs a backslash:\n{out}");
    // A second open and save changes nothing more.
    let (p2, n2) = read_text_doc(&out, true);
    assert_eq!(doc_to_markdown(&p2, &n2), out);
    // In the editor model the wrapped lines are one paragraph and the code is a monospace run.
    assert!(texts(&paras).contains(&"Line with trailing two spaces  \nnext line.".to_string()));
    assert!(paras.iter().flat_map(|p| &p.runs).any(|r| r.text == "code" && r.font.as_deref() == Some("monospace")));
}

// A list item that runs on to a second line keeps that line in the item.
#[test]
fn markdown_list_items_keep_their_second_line() {
    let src = "- first item\n  goes on here\n- second\n\n1. one\n   more of one\n2. two\n";
    let (paras, notes) = read_text_doc(src, true);
    assert_eq!(texts(&paras), ["first item\ngoes on here", "second", "one\nmore of one", "two"]);
    let out = doc_to_markdown(&paras, &notes);
    assert!(out.contains("- first item\n  goes on here\n- second"), "{out}");
    assert!(out.contains("1. one\n   more of one\n2. two"), "{out}");
}

/// Real-looking Markdown built from random parts: wrapped paragraphs with balanced emphasis, code, links and
/// line breaks, headings, lists with task boxes and second lines, quotes, rules, fences and tables.
fn random_markdown(r: &mut Rng) -> String {
    const WORDS: &[&str] = &["alpha", "beta", "Ж", "café", "😀", "مرحبا", "x_y", "a*b", "1.5", "[note]", "#tag", "50%", "~ok"];
    let mut words = |r: &mut Rng, n: usize| -> String {
        let mut out = String::new();
        for i in 0..n {
            if i > 0 {
                out.push_str(if r.below(6) == 0 { "\n" } else { " " });
            }
            let raw = WORDS[r.below(WORDS.len())];
            let clean = raw.replace(['*', '_', '[', ']', '~'], "");
            let w = clean.as_str();
            out.push_str(&match r.below(9) {
                0 => format!("**{w}**"),
                1 => format!("*{w}*"),
                2 => format!("`{w}`"),
                3 => format!("[{w}](https://example.com/{i})"),
                4 => format!("~~{w}~~"),
                // Typed text with special characters, escaped as Markdown writers do (a lone "*" is ambiguous).
                _ => raw.replace('*', "\\*").replace('~', "\\~").replace('[', "\\["),
            });
        }
        out
    };
    let mut doc = Vec::new();
    for _ in 0..1 + r.below(12) {
        let n = 1 + r.below(12);
        doc.push(match r.below(10) {
            0 => format!("{} {}", "#".repeat(1 + r.below(6)), words(r, n).replace('\n', " ")),
            1 => (0..1 + r.below(4)).map(|_| format!("- {}{}", ["", "[ ] ", "[x] "][r.below(3)], words(r, n).replace('\n', "\n  "))).collect::<Vec<_>>().join("\n"),
            2 => (1..2 + r.below(4)).map(|i| format!("{i}. {}", words(r, n).replace('\n', "\n   "))).collect::<Vec<_>>().join("\n"),
            3 => format!("> {}", words(r, n).replace('\n', "\n> ")),
            4 => ["***", "---", "___"][r.below(3)].to_string(),
            5 => format!("```\n{}\n```", words(r, n).replace(['*', '`', '[', ']', '(', ')', '~'], "")),
            6 => "| a | b |\n| --- | --- |\n| 1 | 2 |".to_string(),
            _ => words(r, n),
        });
    }
    doc.join("\n\n") + "\n"
}

// Markdown that Voffice wrote reads back to the same Markdown: a second open and save changes nothing.
#[test]
fn fuzz_markdown_save_is_stable() {
    let mut r = Rng(0x0D0C_5AFE_1234);
    for round in 0..2000 {
        let src = random_markdown(&mut r);
        let (p1, n1) = read_text_doc(&src, true);
        let once = doc_to_markdown(&p1, &n1);
        let (p2, n2) = read_text_doc(&once, true);
        assert_eq!(doc_to_markdown(&p2, &n2), once, "round {round}: {src:?}");
        assert_eq!(texts(&p2), texts(&p1), "round {round}: the text changed on save: {src:?}");
    }
}

// Inline marks: a lone "*" or "_" is a letter, link text ends at the first "]", and inline code is a monospace run.
#[test]
fn markdown_inline_marks() {
    let r = md_inline("a*b and c");
    assert!(r.iter().all(|x| !x.i), "{r:?}");
    assert_eq!(r.iter().map(|x| x.text.as_str()).collect::<String>(), "a*b and c");
    let r = md_inline("[a] text [b](https://e.x)");
    assert_eq!(r.iter().filter(|x| x.link.is_some()).map(|x| x.text.as_str()).collect::<String>(), "b");
    let r = md_inline("run `cargo test` now");
    assert!(r.iter().any(|x| x.text == "cargo test" && x.font.as_deref() == Some("monospace")));
    let r = md_inline("*one* and **two**");
    assert!(r.iter().any(|x| x.text == "one" && x.i) && r.iter().any(|x| x.text == "two" && x.b));
}

// M9: a numbered list keeps the number it starts at, and a table keeps its column alignment, on save.
#[test]
fn markdown_keeps_list_start_and_table_alignment() {
    let src = "Steps:\n\n3. three\n4. four\n   1. sub one\n   2. sub two\n5. five\n\n| Name | Mid | Age |\n|:-----|:---:|----:|\n| Asha | x | 31 |\n";
    let (paras, notes) = read_text_doc(src, true);
    assert_eq!(paras.iter().map(|p| p.start).collect::<Vec<_>>(), [0, 3, 0, 0, 0, 0, 0]);
    let out = doc_to_markdown(&paras, &notes);
    assert!(out.contains("3. three\n4. four\n    1. sub one\n    2. sub two\n5. five"), "{out}");
    assert!(out.contains("| :--- | :---: | ---: |"), "{out}");
    let (p2, n2) = read_text_doc(&out, true);
    assert_eq!(doc_to_markdown(&p2, &n2), out);
    // A list that starts at 1, and a table with no alignment, are written as before.
    let plain = doc_to_markdown(&read_text_doc("1. a\n2. b\n\n| a | b |\n|---|---|\n| 1 | 2 |\n", true).0, &[]);
    assert!(plain.contains("1. a\n2. b") && plain.contains("| --- | --- |"), "{plain}");
}

use documents_core::office_logic::decode_html;

// T6, H6: text in old code pages (Cyrillic, Japanese, Chinese, Korean, Central European, Greek) is read in
// its own code page, and saved back in it.
#[test]
fn legacy_code_pages_decode_and_save() {
    let cases: [(&[u8], &str); 9] = [
        (fixture!("cp1251-russian.txt"), "Привет, мир! Это проверка русского текста в старой кодировке Windows.\r\nВторая строка.\r\n"),
        (fixture!("koi8r-russian.txt"), "Привет, мир! Это проверка русского текста в кодировке КОИ-8.\nВторая строка.\n"),
        (fixture!("shiftjis-japanese.txt"), "こんにちは、世界。これは日本語のテキストのテストです。\r\n二行目です。\r\n"),
        (fixture!("eucjp-japanese.txt"), "こんにちは、世界。これは日本語のテキストのテストです。\n二行目です。\n"),
        (fixture!("gbk-chinese.txt"), "你好，世界。这是一个简体中文文本的测试。\r\n第二行。\r\n"),
        (fixture!("big5-chinese.txt"), "你好，世界。這是一個繁體中文文本的測試。\r\n第二行。\r\n"),
        (fixture!("euckr-korean.txt"), "안녕하세요, 세계. 이것은 한국어 텍스트 테스트입니다.\r\n두 번째 줄.\r\n"),
        (fixture!("cp1250-czech.txt"), "Příliš žluťoučký kůň úpěl ďábelské ódy. Zażółć gęślą jaźń.\r\n"),
        (fixture!("cp1253-greek.txt"), "Καλημέρα κόσμε. Αυτό είναι ένα ελληνικό κείμενο.\r\n"),
    ];
    for (bytes, want) in cases {
        assert_eq!(decode_text(bytes), want);
        assert!(!looks_binary(bytes));
        assert_eq!(open_and_save(bytes), bytes, "{want}");
    }
    // A letter the code page cannot hold makes the file UTF-8, so no letter is lost.
    let form = text_form(fixture!("cp1251-russian.txt"));
    assert_eq!(decode_text(&encode_text("Привет 😀\n", form)), "Привет 😀\r\n");
    // Windows-1252 text is still Windows-1252.
    assert!(decode_text(fixture!("cp1252.txt")).contains("café naïve"));
}

// H6: HTML in the charset its <meta> names.
#[test]
fn html_uses_its_meta_charset() {
    assert!(decode_html(fixture!("html-cp1251.html")).contains("Привет, мир"));
    assert!(decode_html(fixture!("html-sjis-content.html")).contains("こんにちは"));
    assert!(decode_html("<meta charset=\"utf-8\"><p>café</p>".as_bytes()).contains("café"));
}

// ---------------------------------------------------------------------------------------------------------------
// EPUB books (C2: an .epub had no reader). Books in fixtures/epub (made by fixtures/epub/make.py).

use documents_core::docs::epub_read::read_epub;
use documents_core::docs::model::{Block, Document};

macro_rules! book {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/epub/", $name)).as_slice()
    };
}

fn book_text(d: &Document) -> Vec<String> {
    d.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p.text()) } else { None }).filter(|t| !t.is_empty()).collect()
}

#[test]
fn epub_books_open_in_reading_order() {
    for b in [book!("book3.epub"), book!("book2-mimetype-late.epub"), book!("font-obfuscation.epub")] {
        let d = read_epub(b).unwrap();
        let t = book_text(&d);
        let one = t.iter().position(|x| x == "Chapter One").expect("chapter one");
        let two = t.iter().position(|x| x == "Chapter Two").expect("chapter two");
        assert!(one < two, "spine order: {t:?}");
        assert!(t.contains(&"It was a bright morning.".to_string()) && t.contains(&"The end of the story.".to_string()));
        assert!(!t.iter().any(|x| x.contains("alert")), "scripts are not text");
        assert!(d.blocks.iter().any(|b| matches!(b, Block::Image(im) if !im.bytes.is_empty())), "the picture is in the book");
        assert!(d.blocks.iter().any(|b| matches!(b, Block::Table(_))));
        assert_eq!(d.title, "The Test Book");
        assert_eq!(d.author, "Asha Rao");
    }
}

#[test]
fn damaged_and_odd_books_open_or_say_why() {
    // DRM: a clear sentence, not garbage.
    let e = read_epub(book!("drm.epub")).unwrap_err();
    assert!(e.contains("DRM"), "{e}");
    // No package file: the HTML parts in name order.
    let t = book_text(&read_epub(book!("no-package.epub")).unwrap());
    assert!(t.iter().position(|x| x == "Chapter One") < t.iter().position(|x| x == "Chapter Two"));
    // A cut download is salvaged as far as it goes, or says it is damaged; it never panics.
    match read_epub(book!("cut.epub")) {
        Ok(d) => assert!(book_text(&d).iter().any(|x| x.contains("Chapter"))),
        Err(e) => assert!(e.contains("damaged") || e.contains("no"), "{e}"),
    }
    // Not a book at all.
    assert!(read_epub(b"not a zip").is_err());
    assert!(read_epub(&[]).is_err());
    // Detection: an EPUB is now "epub", also when its mimetype entry comes late.
    assert_eq!(detect_format("b.epub", b"PK\x03\x04", false, Some("epub"), None, None, true), "epub");
    assert_eq!(detect_format("b.epub", b"PK\x03\x04", false, None, None, None, true), "epub");
    assert_eq!(detect_format("b.zip", b"PK\x03\x04", false, None, None, None, true), "unsupported");
}

// A book that Voffice wrote reads back with the same text.
#[test]
fn voffice_epub_reads_back() {
    let src = "<h1>Title</h1><p>One <b>two</b></p><h1>Next</h1><p>Three</p><ul><li>four</li></ul>";
    let doc = documents_core::docs::html::from_html(src);
    let bytes = documents_core::docs::epub::write_epub(&doc, "T", "en", "urn:x", "2026-12-19T00:00:00Z").unwrap();
    let back = read_epub(&bytes).unwrap();
    let t = book_text(&back);
    for want in ["Title", "One two", "Next", "Three", "four"] {
        assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
    }
}

// Random damage to a real book never panics and never takes long.
#[test]
fn fuzz_epub_reader() {
    let mut r = Rng(0xE9B0_0C55_7777);
    let seed = book!("book3.epub");
    for round in 0..400 {
        let mut b = seed.to_vec();
        for _ in 0..1 + r.below(20) {
            let i = r.below(b.len());
            b[i] = r.next() as u8;
        }
        if r.below(3) == 0 {
            let n = r.below(b.len());
            b.truncate(n);
        }
        let start = Instant::now();
        let _ = read_epub(&b);
        assert!(start.elapsed() < Duration::from_secs(2), "round {round}");
    }
}
