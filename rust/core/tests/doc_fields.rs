//! The fields and bookmarks of Word files: contents, references, dates, form fields. They show their result, and a save puts
//! them back, also after an edit near them.

use documents_core::doc::{docx, odt, Doc, Para};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::edit::{Addr, Pos};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(body: &str, header: &str) -> Vec<u8> {
    let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>".to_string();
    let rels = format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL}/header\" Target=\"header1.xml\"/></Relationships>");
    let sect = if header.is_empty() { "" } else { "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId1\"/></w:sectPr>" };
    let parts = [
        ("[Content_Types].xml", types),
        ("word/document.xml", format!("<w:document {NS}><w:body>{body}{sect}</w:body></w:document>")),
        ("word/_rels/document.xml.rels", rels),
        ("word/header1.xml", format!("<w:hdr {NS}>{header}</w:hdr>")),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(body: &str) -> Doc {
    docx::read(&package(body, ""), false, true).unwrap()
}

fn part(d: &Doc, name: &str) -> String {
    let b = docx::write(d);
    let mut out = String::new();
    zip::ZipArchive::new(Cursor::new(b)).unwrap().by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn body(d: &Doc) -> String {
    part(d, "word/document.xml")
}

fn t(s: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{s}</w:t></w:r>")
}

fn ch(kind: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>")
}

fn code(s: &str) -> String {
    format!("<w:r><w:instrText xml:space=\"preserve\">{s}</w:instrText></w:r>")
}

fn field(instr: &str, result: &str) -> String {
    format!("{}{}{}{result}{}", ch("begin"), code(instr), ch("separate"), ch("end"))
}

fn p(s: &str) -> String {
    format!("<w:p>{s}</w:p>")
}

fn texts(l: &[Para]) -> Vec<String> {
    l.iter().map(Para::text).collect()
}

/// The words, the kinds of marks and the instructions of a saved document, in order.
fn story(x: &str) -> String {
    let mut out = String::new();
    let mut rest = x;
    while let Some(a) = rest.find('<') {
        let b = a + rest[a..].find('>').unwrap() + 1;
        let tag = &rest[a..b];
        let name = tag[1..].split([' ', '/', '>']).next().unwrap();
        let attr = |k: &str| tag.split_once(&format!("{k}=\"")).map(|r| r.1.split('"').next().unwrap().to_string()).unwrap_or_default();
        rest = &rest[b..];
        match name {
            "w:fldChar" => out.push_str(match attr("w:fldCharType").as_str() { "begin" => "{", "separate" => "|", _ => "}" }),
            "w:t" | "w:instrText" => out.push_str(&rest[..rest.find('<').unwrap()]),
            "w:bookmarkStart" => out.push_str(&format!("[{} ", attr("w:name"))),
            "w:bookmarkEnd" => out.push(']'),
            _ => {}
        }
    }
    out
}

fn put(e: &mut WordEdit, para: usize, from: usize, to: usize, text: &str) {
    e.select(Pos::new(Addr::body(para), from), Pos::new(Addr::body(para), to));
    e.insert(text, Kind::Typing);
}

#[test]
fn a_table_of_contents_with_its_links_and_hidden_bookmarks_goes_back() {
    let link = |to: &str, text: &str, n: &str| format!("<w:hyperlink w:anchor=\"{to}\">{}{}</w:hyperlink>", t(text), field(&format!(" PAGEREF {to} \\h "), &t(n)));
    let b = [
        p(&format!("{}{}{}{}", ch("begin"), code(" TOC \\o \"1-3\" \\h "), ch("separate"), link("_Toc1", "One", "1"))),
        p(&link("_Toc2", "Two", "2")),
        p(&ch("end")),
        p(&format!("<w:bookmarkStart w:id=\"1\" w:name=\"_Toc1\"/>{}<w:bookmarkEnd w:id=\"1\"/>", t("One"))),
        p(&format!("<w:bookmarkStart w:id=\"2\" w:name=\"_Toc2\"/><w:bookmarkEnd w:id=\"2\"/><w:bookmarkStart w:id=\"3\" w:name=\"_GoBack\"/><w:bookmarkEnd w:id=\"3\"/>{}", t("Two"))),
    ]
    .concat();
    let d = read(&b);
    assert_eq!(texts(&d.paras), ["One1", "Two2", "", "One", "Two"]);
    let one = "{ TOC \\o \"1-3\" \\h |One{ PAGEREF _Toc1 \\h |1}Two{ PAGEREF _Toc2 \\h |2}}[_Toc1 One][_Toc2 ]Two";
    let x = body(&d);
    assert_eq!(story(&x), one);
    assert_eq!(x.matches("<w:hyperlink").count(), x.matches("</w:hyperlink>").count());
    let again = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(story(&body(&again)), one);
}

#[test]
fn letters_typed_in_a_field_belong_to_it_and_letters_beside_it_do_not() {
    let d = read(&p(&format!("{}<w:bookmarkStart w:id=\"1\" w:name=\"Place\"/>{}<w:bookmarkEnd w:id=\"1\"/>{}", t("See "), field(" REF x ", &t("chapter")), t("."))));
    let mut e = WordEdit::new(d);
    put(&mut e, 0, 6, 6, "XX");
    put(&mut e, 0, 13, 13, "after");
    put(&mut e, 0, 4, 4, "before");
    assert_eq!(story(&body(&e.doc)), "See before[Place { REF x |chXXapter}]after.");
    e.undo();
    e.undo();
    e.undo();
    assert_eq!(story(&body(&e.doc)), "See [Place { REF x |chapter}].");
}

#[test]
fn form_fields_show_and_keep_their_state() {
    let form = |data: &str, name: &str, rest: &str| format!("<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"F\"/>{data}</w:ffData></w:fldChar></w:r>{}{rest}{}", code(name), ch("end"));
    let b = [
        p(&form("<w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/></w:checkBox>", " FORMCHECKBOX ", "")),
        p(&form("<w:checkBox><w:checked/></w:checkBox>", " FORMCHECKBOX ", &ch("separate"))),
        p(&form("<w:ddList><w:result w:val=\"1\"/><w:listEntry w:val=\"red\"/><w:listEntry w:val=\"blue\"/></w:ddList>", " FORMDROPDOWN ", "")),
        p(&form("<w:textInput/>", " FORMTEXT ", &format!("{}{}", ch("separate"), t("name here")))),
    ]
    .concat();
    let d = read(&b);
    assert_eq!(texts(&d.paras), ["☐", "☒", "blue", "name here"]);
    assert_eq!(story(&body(&d)), "{ FORMCHECKBOX }{ FORMCHECKBOX |}{ FORMDROPDOWN }{ FORMTEXT |name here}".replace(" |}", " }"));
    let mut e = WordEdit::new(d);
    put(&mut e, 0, 0, "☐".len(), "☒");
    put(&mut e, 3, 0, 9, "Ann");
    let x = body(&e.doc);
    assert_eq!(story(&x), "☒{ FORMCHECKBOX }{ FORMDROPDOWN }{ FORMTEXT |Ann}");
}

#[test]
fn fields_that_show_nothing_stay_and_their_instruction_is_no_text() {
    let nested = format!("{}{}{}{}{}{}", ch("begin"), code(" IF "), field(" DOCPROPERTY a ", &t("1")), code(" = 1 \"yes\" \"no\" "), ch("separate"), t("yes") + &ch("end"));
    let b = p(&format!("{}{}{}{}{}", t("a"), ch("begin"), code(" XE \"word\" "), ch("end"), nested)) + &p(&field(" MACROBUTTON None Click here ", "")) + &p(&format!("{}{}{}", ch("begin"), code(" MACROBUTTON None Click here "), ch("end")));
    let d = read(&b);
    assert_eq!(texts(&d.paras), ["ayes", "", "Click here"]);
    let s = story(&body(&d));
    assert!(s.contains("{ XE \"word\" }") && s.contains("{ IF { DOCPROPERTY a |1} = 1 \"yes\" \"no\" |yes}") && s.contains("{ MACROBUTTON None Click here }"), "{s}");
    // A field that never ends is no field, and its text shows.
    let d = read(&p(&format!("{}{}{}{}", ch("begin"), code(" X "), ch("separate"), t("text"))));
    assert_eq!(texts(&d.paras), ["text"]);
}

#[test]
fn a_link_field_is_a_link() {
    let d = read(&p(&field(" HYPERLINK \"http://a.b/c\" \\l \"d\" ", &t("go"))));
    assert_eq!(d.paras[0].runs[0].link.as_deref(), Some("http://a.b/c#d"));
    assert!(body(&d).contains("<w:hyperlink "));
}

#[test]
fn a_header_keeps_its_fields_and_its_page_number() {
    let h = p(&format!("{}{}{}", t("Page "), field(" PAGE ", &t("7")), field(" STYLEREF \"Heading 1\" ", &t("Start"))));
    let d = docx::read(&package(&p(&t("x")), &h), false, true).unwrap();
    assert_eq!(d.hf_bodies[0].text, "Page {PAGE}Start");
    let x = part(&d, "word/header1.xml");
    assert!(x.contains(" PAGE ") && story(&x).ends_with("{ STYLEREF \"Heading 1\" |Start}"), "{x}");
}

#[test]
fn half_a_field_that_was_copied_is_plain_text() {
    let d = read(&(p(&field(" REF x ", &t("chapter one"))) + &p(&t("-"))));
    let mut e = WordEdit::new(d);
    e.select(Pos::new(Addr::body(0), 0), Pos::new(Addr::body(0), 7));
    let some = e.copy();
    e.select(Pos::new(Addr::body(1), 1), Pos::new(Addr::body(1), 1));
    e.insert_paras(some, Kind::Other);
    assert_eq!(story(&body(&e.doc)), "{ REF x |chapter one}-chapter");
}

#[test]
fn small_letters_over_asian_text_stay_with_their_text() {
    let ruby = format!("<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"12\"/></w:rubyPr><w:rt>{}</w:rt><w:rubyBase>{}{}</w:rubyBase></w:ruby></w:r>", t("にほん"), t("日"), t("本"));
    let d = read(&p(&format!("{}{ruby}{}", t("a"), t("b"))));
    assert_eq!(texts(&d.paras), ["a日本b"]);
    assert_eq!(d.paras[0].runs[1].code.as_ref().and_then(|c| c.ruby_text()), Some("にほん"));
    let x = body(&d);
    assert!(x.contains("<w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"12\"/></w:rubyPr><w:rt>") && x.contains("日本</w:t></w:r></w:rubyBase></w:ruby></w:r>"), "{x}");
    // Through an OpenDocument file and back.
    let o = odt::read(&odt::write(&d), false).unwrap();
    assert_eq!(texts(&o.paras), ["a日本b"]);
    let again = docx::read(&docx::write(&o), false, true).unwrap();
    assert_eq!(texts(&again.paras), ["a日本b"]);
    assert_eq!(again.paras[0].runs[1].code.as_ref().and_then(|c| c.ruby_text()), Some("にほん"));
}
