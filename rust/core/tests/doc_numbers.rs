//! The numbers and marks of lists as they show, in .docx, .odt and .rtf: where a level starts, levels that only a style names,
//! levels without a number, and the formats that Word and OpenDocument name by an example.

use documents_core::doc::{docx, geo, odt, rtf, Doc, Para};
use std::io::Write;

fn read_docx(b: &[u8]) -> Result<Doc, documents_core::doc::DocError> {
    docx::read(b, false, false)
}

fn read_odt(b: &[u8]) -> Result<Doc, documents_core::doc::DocError> {
    odt::read(b, false)
}

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in parts {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";

fn word(numbering: &str, styles: &str, body: &str) -> Doc {
    read_docx(&zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"),
        ("word/_rels/document.xml.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>"),
        ("word/numbering.xml", &format!("<w:numbering {W}>{numbering}</w:numbering>")),
        ("word/styles.xml", &format!("<w:styles {W}>{styles}</w:styles>")),
        ("word/document.xml", &format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ]))
    .unwrap()
}

fn show(ps: &[Para]) -> Vec<String> {
    let labels = geo::labels(ps, &|_| "*".into());
    ps.iter().zip(labels).filter(|(p, l)| !(p.text().is_empty() && l.is_empty())).map(|(p, l)| format!("{l} {}", p.text()).trim().to_string()).collect()
}

fn item(num: &str, level: i32, text: &str) -> String {
    format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num}\"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn styled(style: &str, text: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn level(l: i32, start: &str, format: &str, text: &str) -> String {
    format!("<w:lvl w:ilvl=\"{l}\">{start}{format}<w:lvlText w:val=\"{text}\"/></w:lvl>")
}

const ONE: &str = "<w:start w:val=\"1\"/>";
const DECIMAL: &str = "<w:numFmt w:val=\"decimal\"/>";

#[test]
fn a_level_without_a_start_begins_with_zero_and_a_skipped_level_counts() {
    let n = format!(
        "<w:abstractNum w:abstractNumId=\"0\">{}{}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"10\"/></w:lvlOverride></w:num>",
        level(0, "<w:start w:val=\"10\"/>", DECIMAL, "%1."),
        level(1, "", DECIMAL, "%1.%2")
    );
    let d = word(&n, "", &[item("1", 1, "a"), item("1", 1, "b"), item("1", 0, "c"), item("1", 1, "d")].concat());
    assert_eq!(show(&d.paras), ["10.0 a", "10.1 b", "11. c", "11.0 d"]);
}

#[test]
fn a_style_can_name_only_the_level() {
    let n = format!(
        "<w:abstractNum w:abstractNumId=\"0\">{}{}</w:abstractNum><w:num w:numId=\"4\"><w:abstractNumId w:val=\"0\"/></w:num>",
        level(0, ONE, DECIMAL, "%1."),
        level(1, ONE, "<w:numFmt w:val=\"lowerLetter\"/>", "%2)")
    );
    let s = "<w:style w:type=\"paragraph\" w:styleId=\"Two\"><w:basedOn w:val=\"One\"/><w:pPr><w:numPr><w:ilvl w:val=\"1\"/></w:numPr></w:pPr></w:style>\
             <w:style w:type=\"paragraph\" w:styleId=\"One\"><w:pPr><w:numPr><w:numId w:val=\"4\"/></w:numPr></w:pPr></w:style>";
    let d = word(&n, s, &[styled("One", "x"), styled("Two", "y"), styled("Two", "z"), styled("One", "w")].concat());
    assert_eq!(show(&d.paras), ["1. x", "a) y", "b) z", "2. w"]);
}

#[test]
fn the_default_style_can_have_a_number_and_a_paragraph_that_ends_a_section_has_none() {
    let n = format!("<w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>", level(0, ONE, DECIMAL, "%1."));
    let s = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:style>";
    let body = "<w:p><w:r><w:t>first</w:t></w:r></w:p><w:p><w:pPr><w:sectPr/></w:pPr></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>";
    assert_eq!(show(&word(&n, s, body).paras), ["1. first", "2. second"]);
}

#[test]
fn a_level_that_the_list_does_not_define_has_a_plain_number() {
    let d = word("<w:abstractNum w:abstractNumId=\"0\"/><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>", "", &[item("1", 0, "a"), item("1", 0, "b")].concat());
    assert_eq!(show(&d.paras), ["1. a", "2. b"]);
}

#[test]
fn a_format_by_example_stays_in_each_kind_of_file() {
    let own = "<mc:AlternateContent><mc:Choice Requires=\"w14\"><w:numFmt w:val=\"custom\" w:format=\"001, 002, 003, ...\"/></mc:Choice><mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback></mc:AlternateContent>";
    let n = format!("<w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>", level(0, ONE, own, "%1."));
    let d = word(&n, "", &[item("1", 0, "a"), item("1", 0, "b")].concat());
    let want = ["001. a", "002. b"];
    assert_eq!(show(&d.paras), want);
    assert_eq!(show(&read_docx(&docx::write(&d)).unwrap().paras), want);
    assert_eq!(show(&read_odt(&odt::write(&d)).unwrap().paras), want);
    assert_eq!(show(&rtf::read(&rtf::write(&d)).unwrap().paras), want);
}

const ODF: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\"";

fn writer(levels: &[(&str, &str)], body: &str) -> Doc {
    let levels: String = (1..).zip(levels).map(|(k, (f, more))| format!("<text:list-level-style-number text:level=\"{k}\" style:num-format=\"{f}\" {more}/>")).collect();
    read_odt(
        format!(
            "<?xml version=\"1.0\"?><office:document {ODF} office:version=\"1.3\" office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles><text:list-style style:name=\"L\">{levels}</text:list-style></office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document>"
        )
        .as_bytes(),
    )
    .unwrap()
}

#[test]
fn a_level_without_a_number_leaves_out_its_point() {
    let li = |t: &str, inner: &str| format!("<text:list-item><text:p>{t}</text:p>{inner}</text:list-item>");
    let list = |x: &str| format!("<text:list text:style-name=\"L\">{x}</text:list>");
    let d = writer(
        &[("1", "style:num-suffix=\".\""), ("", ""), ("1", "text:display-levels=\"3\" style:num-suffix=\")\"")],
        &list(&li("a", &list(&li("b", &list(&li("c", "")))))),
    );
    assert_eq!(show(&d.paras), ["1. a", "b", "1.1) c"]);
}

#[test]
fn letters_of_greek_and_cyrillic_languages() {
    let one = |f: &str, at: &str| {
        let d = writer(&[(f, "")], &format!("<text:list text:style-name=\"L\"><text:list-item text:start-value=\"{at}\"><text:p>x</text:p></text:list-item></text:list>"));
        assert_eq!(show(&read_odt(&odt::write(&d)).unwrap().paras), show(&d.paras));
        show(&d.paras).join("").trim_end_matches(" x").to_string()
    };
    assert_eq!(one("α, β, ... (gr)", "16"), "ιστ");
    assert_eq!(one("Α, Β, ... (gr)", "21"), "ΚΑ");
    assert_eq!(one("а, б, .., аа, бб, ... (bg)", "30"), "бб");
    assert_eq!(one("А, Б, .., Аа, Аб, ... (sr)", "32"), "Аб");
    assert_eq!(one("А, Б, .., Аа, Аб, ... (uk)", "5"), "Ґ");
    assert_eq!(one("00001, 00002, 00003, ...", "42"), "00042");
}

#[test]
fn white_space_in_opendocument_text_is_one_space() {
    let d = writer(&[], "<text:p>\n   a  b\n\t<text:span> c</text:span>d <text:s/> e\n</text:p><text:p><text:s text:c=\"3\"/>f</text:p>");
    assert_eq!(d.paras.iter().map(|p| p.text()).collect::<Vec<_>>(), ["a b cd   e ", "   f"]);
}

#[test]
fn rtf_lists_without_a_mark_or_with_the_number_zero() {
    let d = rtf::read(
        br"{\rtf1{\*\listtable{\list{\listlevel\levelnfc23}\listid4}{\list{\listlevel\levelnfc0{\leveltext\'02\'00.;}}\listid5}}{\*\listoverridetable{\listoverride\listid4\ls4}{\listoverride\listid5\ls0}}\pard plain\par\pard\ls4 a\par\pard\ls0 b\par\pard\ls0 c}",
    )
    .unwrap();
    assert_eq!(show(&d.paras), ["plain", "\u{2022} a", "1. b", "2. c"]);
    // The numbers of old programs begin with 0 where the file does not say another start.
    let d = rtf::read(br"{\rtf1\pard{\*\pn\pnlvlbody\pndec{\pntxta .}}a\par{\*\pn\pnlvlbody\pndec{\pntxta .}}b\par}").unwrap();
    assert_eq!(show(&d.paras), ["0. a", "1. b"]);
}
