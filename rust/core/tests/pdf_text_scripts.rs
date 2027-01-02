//! The text of PDF files in scripts that go from right to left, in Indic scripts, and in Chinese, Japanese and Korean with the code
//! maps of old files.

use documents_core::pdf_text::*;
use lopdf::{dictionary, Dictionary, Document, Object, Stream};

/// One page of 1000 by 1000 points with these fonts and this content. `more`: other resources.
fn pdf(fonts: impl FnOnce(&mut Document) -> Dictionary, content: Vec<u8>, more: Dictionary) -> Vec<u8> {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let fonts = fonts(&mut d);
    let contents = d.add_object(Stream::new(dictionary! {}, content));
    let mut res = more;
    res.set("Font", fonts);
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()], "Contents" => contents, "Resources" => res,
    });
    d.objects.insert(pages, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let root = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    d.trailer.set("Root", root);
    let mut out = Vec::new();
    d.save_to(&mut out).unwrap();
    out
}

/// A font F1 whose codes are the letters themselves. Each letter is 0.5 em wide, a mark over a letter has no width.
fn letters(d: &mut Document) -> Dictionary {
    let map = d.add_object(Stream::new(dictionary! {}, b"1 beginbfrange <0000> <FFFF> <0000> endbfrange".to_vec()));
    let none: Vec<Object> = vec![0x591.into(), 0x5C7.into(), 0.into(), 0x64B.into(), 0x652.into(), 0.into()];
    let kid = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "X", "DW" => 500, "W" => none });
    let f = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "X", "Encoding" => "Identity-H", "DescendantFonts" => vec![kid.into()], "ToUnicode" => map });
    dictionary! { "F1" => f }
}

fn hex(t: &str) -> String {
    t.encode_utf16().map(|u| format!("{u:04X}")).collect()
}

/// Text at a place, in 10 pt.
fn at(x: f32, y: f32, t: &str) -> String {
    format!("BT /F1 10 Tf {x} {y} Td <{}> Tj ET\n", hex(t))
}

fn read(content: String) -> PageText {
    let b = pdf(letters, content.into_bytes(), dictionary! {});
    pages_text(&b).unwrap().remove(0)
}

/// The letters of a line from left to right, as a program draws them.
fn drawn(line: &str, rtl: bool) -> String {
    let level = if rtl { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
    let info = unicode_bidi::BidiInfo::new(line, Some(level));
    info.reorder_line(&info.paragraphs[0], 0..line.len()).chars().collect()
}

#[test]
fn lines_from_right_to_left_read_in_their_order() {
    for (line, rtl) in [
        ("שלום עולם", true),
        ("המחיר הוא 123.50 שקל", true),
        ("מרחבا 2026", true),
        ("السعر 1,250 دينار", true),
        ("هذه لغة HTML5 page في الملف", true),
        ("ביום 12/05/2026 נפגשנו", true),
        ("The word שלום means peace", false),
        ("Call 555 or שלום עולם now", false),
        ("קנינו iPhone 15 Pro בחנות", true),
        ("الكتاب الأول", true),
        // The stop at the end says the way, and not the letters at both ends.
        ("داستان SVG 1.1 SE است.", false),
        ("Text אני יכול לאכול זכוכית is in Hebrew", false),
    ] {
        // Two other lines say which way the page goes.
        let more = if rtl { "עוד שורה אחת" } else { "One more line" };
        let t = read(at(100.0, 720.0, &drawn(more, rtl)) + &at(100.0, 700.0, &drawn(line, rtl)) + &at(100.0, 680.0, &drawn(more, rtl))).text();
        assert_eq!(t, format!("{more}\n{line}\n{more}"));
    }
}

#[test]
fn brackets_in_a_line_from_right_to_left_open_before_they_close() {
    // Drawn from left to right: the shape "(" is where the reader ends. Some files name the shape, some the sign of the text.
    for shapes in ["(םלוע) םולש", ")םלוע( םולש"] {
        assert_eq!(read(at(100.0, 700.0, shapes)).text(), "שלום (עולם)", "{shapes}");
    }
    // One bracket alone goes as the others of the page.
    assert_eq!(read(at(100.0, 700.0, ")םלוע( םולש") + &at(100.0, 680.0, "ףיעס )א")).text(), "שלום (עולם)\nא) סעיף");
    assert_eq!(read(at(100.0, 700.0, "(םלוע) םולש") + &at(100.0, 680.0, "ףיעס (א")).text(), "שלום (עולם)\nא) סעיף");
}

#[test]
fn words_that_are_drawn_from_right_to_left_make_one_line() {
    // Each word is drawn from its left side, the first word at the right.
    let t = read(at(200.0, 700.0, "םולש") + &at(160.0, 700.0, "םלוע") + &at(140.0, 700.0, "42") + &at(200.0, 680.0, "תירחא"));
    assert_eq!(t.text(), "שלום עולם 42\nאחרית");
    let hit = t.find("שלום עולם");
    assert_eq!(hit.len(), 1);
    assert!((hit[0].l - 0.16).abs() < 0.001 && (hit[0].r - 0.22).abs() < 0.001, "{hit:?}");
}

#[test]
fn letters_that_are_drawn_from_right_to_left_read_in_their_order() {
    let mut c = String::new();
    for (k, l) in "سلام عليكم".chars().enumerate().filter(|l| l.1 != ' ') {
        c += &at(300.0 - k as f32 * 5.0, 700.0, &l.to_string());
    }
    assert_eq!(read(c).text(), "سلام عليكم");
}

#[test]
fn marks_stay_with_their_letter() {
    // Drawn with the mark before its letter, and with the mark after it, over it.
    let text = "שָׁלוֹם";
    let back: String = text.chars().rev().collect();
    assert_eq!(read(at(100.0, 700.0, &back)).text(), text);
    // Arabic with a vowel sign that is drawn behind the letter, a step back.
    let c = "BT /F1 10 Tf 100 700 Td [<0628> 250 <064E> -250 <0643>] TJ ET".to_string();
    assert_eq!(read(c).text(), "كبَ");
}

#[test]
fn joined_shapes_are_read_as_letters() {
    // The shapes of Arabic letters, a joined lam and alef, and Latin and Hebrew shapes.
    assert_eq!(read(at(100.0, 700.0, "\u{FEE1}\u{FEFC}\u{FEB3}")).text(), "سلام");
    assert_eq!(read(at(100.0, 700.0, "o\u{FB03}ce \u{FB01}le")).text(), "office file");
    assert_eq!(read(at(100.0, 700.0, "\u{FB2A}")).text(), "ש\u{5C1}");
}

#[test]
fn cells_of_a_table_from_right_to_left_keep_their_order() {
    let t = read(at(500.0, 700.0, "םש") + &at(300.0, 700.0, "ריחמ") + &at(500.0, 680.0, "חופת") + &at(300.0, 680.0, "12.5 usd"));
    assert_eq!(t.rows(), [["שם", "מחיר"], ["תפוח", "12.5 usd"]]);
}

#[test]
fn the_text_that_a_scan_hides_keeps_its_order() {
    // A program that reads scans writes the letters in the order of the text.
    let c = format!("BT 3 Tr /F1 10 Tf 100 700 Td <{}> Tj ET", hex("שלום עולם"));
    assert_eq!(read(c).text(), "שלום עולם");
}

#[test]
fn the_text_that_the_file_says_wins_over_the_shapes() {
    let span = |actual: &str, shown: &str| format!("BT /F1 10 Tf 100 700 Td /Span <</ActualText {actual}>> BDC <{}> Tj EMC <{}> Tj ET", hex(shown), hex(" end"));
    // Hindi: the shapes stand in another order than the letters, and have codes of their own.
    let t = read(span(&format!("<FEFF{}>", hex("हिन्दी")), "\u{E001}\u{E002}\u{E003}\u{E004}"));
    assert_eq!(t.text(), "हिन्दी end");
    let b = t.find("हिन्दी");
    assert!(b.len() == 1 && (b[0].l - 0.1).abs() < 0.001 && (b[0].r - 0.12).abs() < 0.001, "{b:?}");
    assert_eq!(read(span("(x)", "abc")).text(), "x end");
    // Nothing to read: a line that only looks like text.
    assert_eq!(read(span("()", "___")).text().trim(), "end");
    // The same word, right to left.
    assert_eq!(read(span(&format!("<FEFF{}>", hex("שלום")), "\u{E001}\u{E002}\u{E003}")).text(), "end שלום");
    // The outer one counts, and a name in the resources.
    let c = format!("BT /F1 10 Tf 100 700 Td /Span /P1 BDC <{}> Tj /Span <</ActualText (inner)>> BDC <{}> Tj EMC EMC ET", hex("ab"), hex("cd"));
    let b = pdf(letters, c.into_bytes(), dictionary! { "Properties" => dictionary! { "P1" => dictionary! { "ActualText" => Object::string_literal("outer") } } });
    assert_eq!(pages_text(&b).unwrap()[0].text(), "outer");
}

/// A page with one line in a font without a map to letters: only the name of its code map, and the set of its signs.
fn asian(encoding: &str, set: &str, widths: Vec<Object>, line: &[u8]) -> PageText {
    let mut c = b"BT /F1 10 Tf 100 700 Td <".to_vec();
    c.extend(line.iter().flat_map(|b| format!("{b:02X}").into_bytes()));
    c.extend(b"> Tj ET");
    let b = pdf(
        |d| {
            let info = dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal(set), "Supplement" => 2 };
            let kid = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "CIDFontType0", "BaseFont" => "X", "CIDSystemInfo" => info, "W" => widths });
            let f = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "X", "Encoding" => encoding, "DescendantFonts" => vec![kid.into()] });
            dictionary! { "F1" => f }
        },
        c,
        dictionary! {},
    );
    pages_text(&b).unwrap().remove(0)
}

fn utf16(t: &str) -> Vec<u8> {
    t.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

#[test]
fn old_code_maps_of_asian_files_are_known() {
    let of = |e: &'static encoding_rs::Encoding, t: &str| e.encode(t).0.into_owned();
    use encoding_rs::*;
    let jis = |t: &str| of(EUC_JP, t).iter().map(|b| b & 0x7F).collect::<Vec<u8>>();
    for (encoding, set, bytes, want) in [
        ("90ms-RKSJ-H", "Japan1", of(SHIFT_JIS, "日本語 ABC ｶﾅ"), "日本語 ABC ｶﾅ"),
        ("90msp-RKSJ-H", "Japan1", of(SHIFT_JIS, "東京 2026"), "東京 2026"),
        ("EUC-H", "Japan1", of(EUC_JP, "漢字とかな"), "漢字とかな"),
        ("H", "Japan1", jis("漢字とかな"), "漢字とかな"),
        ("UniJIS-UCS2-H", "Japan1", utf16("日本"), "日本"),
        ("UniJIS-UTF16-H", "Japan1", utf16("日𠮷"), "日𠮷"),
        ("GBK-EUC-H", "GB1", of(GBK, "中文 text"), "中文 text"),
        ("GB-EUC-H", "GB1", of(GBK, "简体"), "简体"),
        ("GBKp-EUC-H", "GB1", of(GBK, "發票 12"), "發票 12"),
        ("GBK2K-H", "GB1", of(GB18030, "中㐀文"), "中㐀文"),
        ("UniGB-UCS2-H", "GB1", utf16("中文"), "中文"),
        ("UniGB-UTF16-H", "GB1", utf16("中文"), "中文"),
        ("ETen-B5-H", "CNS1", of(BIG5, "繁體 A"), "繁體 A"),
        ("ETenms-B5-H", "CNS1", of(BIG5, "繁體"), "繁體"),
        ("B5pc-H", "CNS1", of(BIG5, "發票"), "發票"),
        ("HKscs-B5-H", "CNS1", of(BIG5, "香港"), "香港"),
        ("UniCNS-UTF16-H", "CNS1", utf16("繁體"), "繁體"),
        ("KSC-EUC-H", "Korea1", of(EUC_KR, "한국어 1"), "한국어 1"),
        ("KSCms-UHC-H", "Korea1", of(EUC_KR, "한국어 뷁"), "한국어 뷁"),
        ("UniKS-UCS2-H", "Korea1", utf16("한국"), "한국"),
    ] {
        let t = asian(encoding, set, vec![], &bytes);
        assert_eq!(t.text(), want, "{encoding}");
    }
}

#[test]
fn letters_of_old_code_maps_have_their_widths() {
    // Two signs of a full em; then small letters, whose widths stand under the numbers that the set has for them.
    let half: Vec<Object> = vec![231.into(), 389.into(), 500.into()];
    let t = asian("90ms-RKSJ-H", "Japan1", half, &encoding_rs::SHIFT_JIS.encode("日本ab").0);
    let b = t.find("ab")[0];
    assert!((b.l - 0.12).abs() < 1e-3 && (b.r - 0.13).abs() < 1e-3, "{b:?}");
    let own: Vec<Object> = vec![34.into(), Object::Array(vec![700.into(), 600.into()])];
    let t = asian("UniKS-UCS2-H", "Korea1", own.clone(), &utf16("AB한"));
    let b = t.find("한")[0];
    assert!((b.l - 0.113).abs() < 1e-3 && (b.r - 0.123).abs() < 1e-3, "{b:?}");
    let t = asian("GBKp-EUC-H", "GB1", own, b"AB");
    assert!((t.find("B")[0].l - 0.107).abs() < 1e-3);
}

#[test]
fn signs_by_their_number_in_the_set_are_known() {
    // Identity-H: the codes are the numbers that Adobe's sets have for the signs.
    for (set, codes, want) in [
        ("Japan1", vec![34, 633, 634, 1125, 4089, 4090, 7477, 842, 327], "A\u{3000}、亜腕弌瑤ぁ｡"),
        ("GB1", vec![34, 96, 940, 4694, 4695, 7702, 846], "A\u{3000}啊座亍齄A"),
        ("CNS1", vec![34, 99, 595, 596, 5995, 5996, 2431, 13681], "A\u{3000}一乙籲乂耄A"),
        ("Korea1", vec![34, 101, 1086, 3435, 3436, 8127], "A\u{3000}가힝伽A"),
    ] {
        let line: Vec<u8> = codes.iter().flat_map(|c: &u16| c.to_be_bytes()).collect();
        assert_eq!(asian("Identity-H", set, vec![], &line).text(), want, "{set}");
    }
}

#[test]
fn text_from_top_to_bottom_keeps_its_lines() {
    let t = asian("UniJIS-UCS2-V", "Japan1", vec![], &utf16("縦書き"));
    assert_eq!(t.text(), "縦書き");
    let b = t.find("縦書き");
    assert_eq!(b.len(), 1);
    // In the middle of its place, 10 points wide and 30 high, down from it.
    assert!((b[0].l - 0.095).abs() < 1e-3 && (b[0].r - 0.105).abs() < 1e-3 && (b[0].t - 0.3).abs() < 1e-3 && (b[0].b - 0.33).abs() < 1e-3, "{b:?}");
}

#[test]
fn a_code_map_inside_the_file_is_used() {
    let map = b"/WMode 0 def 2 begincodespacerange <00> <80> <8140> <FEFE> endcodespacerange 1 begincidrange <20> <7E> 1 endcidrange 2 begincidchar <8140> 1125 <8141> 1126 endcidchar";
    let c = b"BT /F1 10 Tf 100 700 Td <4181408141> Tj ET".to_vec();
    let b = pdf(
        |d| {
            let map = d.add_object(Stream::new(dictionary! {}, map.to_vec()));
            let info = dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Japan1"), "Supplement" => 2 };
            let kid = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "CIDFontType0", "BaseFont" => "X", "CIDSystemInfo" => info, "W" => vec![34.into(), Object::Array(vec![600.into()])] });
            let f = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "X", "Encoding" => map, "DescendantFonts" => vec![kid.into()] });
            dictionary! { "F1" => f }
        },
        c,
        dictionary! {},
    );
    let t = pages_text(&b).unwrap().remove(0);
    assert_eq!(t.text(), "A亜唖");
    assert!((t.find("亜")[0].l - 0.106).abs() < 1e-3);
}

#[test]
fn damaged_strings_and_marks_never_stop_the_reader() {
    for e in ["90ms-RKSJ-H", "GBK2K-H", "UniJIS-UTF16-V", "CNS-EUC-H", "Identity-V", "NoSuchMap-H"] {
        for line in [&b"\x81"[..], b"\xFF\xFF\xFF", b"\x8E", b"\xD8\x00", b"\x81\x30\x81", b"", b"\x8E\xA2\xA1"] {
            let _ = asian(e, "Japan1", vec![], line).text();
        }
    }
    assert_eq!(read("EMC EMC BT /F1 10 Tf /Span <</ActualText 5>> BDC <0041> Tj ET /Span <</ActualText (x)>> BDC".into()).text(), "A");
}

/// The page after a box went over a part of it. The picture of it shows all letters that no box covers.
fn after_a_box(b: &[u8], boxes: Vec<Rect>) -> String {
    use documents_core::pdf::*;
    let (w, h) = (500usize, 500usize);
    let px = (0..w * h).map(|k| if (k / w + k % w) % 2 == 0 { 0 } else { 255 }).collect();
    let picture = Gray { px, w, h };
    let out = redact_pages(b, &[RedactedPage { index: 0, jpeg: include_bytes!("fixtures/tiny_gray.jpg").to_vec(), boxes, picture }]).unwrap();
    pages_text(&out).unwrap()[0].text()
}

#[test]
fn a_box_over_a_part_of_told_text_takes_all_of_it_away() {
    // The shapes do not say which letters they are, so a part that is left could hold covered letters.
    let c = format!("BT /F1 10 Tf 100 700 Td /Span <</ActualText (secret words)>> BDC <{}> Tj EMC ET\n{}", hex("\u{E001}\u{E002}\u{E003}"), at(100.0, 650.0, "Other line"));
    let b = pdf(letters, c.into_bytes(), dictionary! {});
    assert_eq!(pages_text(&b).unwrap()[0].text(), "secret words\nOther line");
    assert_eq!(after_a_box(&b, vec![Rect { l: 0.1, t: 0.29, r: 0.104, b: 0.31 }]), "Other line");
}

#[test]
fn words_from_right_to_left_that_stay_keep_their_order() {
    let b = pdf(letters, at(100.0, 700.0, &drawn("שלום לכל העולם הגדול 42", true)).into_bytes(), dictionary! {});
    let hit = pages_text(&b).unwrap()[0].find("העולם");
    assert_eq!(after_a_box(&b, hit), "שלום לכל הגדול 42");
}
