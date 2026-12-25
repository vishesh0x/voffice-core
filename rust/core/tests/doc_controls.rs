//! Content controls of Word files: their text shows, bound values are fresh, and a save keeps the controls.

use documents_core::doc::{docx, Doc, Para};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::platform_logic::zip_read;
use std::io::Write;

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:q="urn:other""#;

fn file(body: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let pr = "http://schemas.openxmlformats.org/package/2006/relationships";
    for (n, t) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{pr}"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("docProps/core.xml", r#"<cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:title>The new title</dc:title></cp:coreProperties>"#.into()),
        ("customXml/item1.xml", r#"<form xmlns="urn:f"><season>2</season><due>2024-03-15T00:00:00</due><empty/></form>"#.into()),
        ("customXml/itemProps1.xml", r#"<ds:datastoreItem ds:itemID="{AAAA0000-0000-0000-0000-000000000001}" xmlns:ds="x"/>"#.into()),
        ("word/document.xml", format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn open(body: &str) -> Doc {
    docx::read(&file(body), false, true).unwrap()
}

fn main_part(d: &Doc) -> String {
    zip_read(&docx::write(d)).unwrap().into_iter().find(|(n, _)| n == "word/document.xml").map(|(_, b)| String::from_utf8(b).unwrap()).unwrap()
}

fn texts(d: &Doc) -> Vec<String> {
    d.paras.iter().map(Para::text).collect()
}

fn sdt(pr: &str, content: &str) -> String {
    format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
}

fn run(t: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{t}</w:t></w:r>"#)
}

#[test]
fn cells_and_rows_in_controls_are_in_the_table() {
    let cell = |t: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="100"/></w:tcPr><w:p>{}</w:p></w:tc>"#, run(t));
    let d = open(&format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"100\"/><w:gridCol w:w=\"100\"/></w:tblGrid><w:tr>{}{}</w:tr>{}</w:tbl><w:p/>",
        sdt("<w:alias w:val=\"Name\"/><w:text/>", &cell("A1")),
        cell("B1"),
        sdt("<w15:repeatingSection/>", &format!("<w:tr>{}<w:customXml w:element=\"x\">{}</w:customXml></w:tr>", cell("A2"), sdt("<w:text/>", &sdt("<w:id w:val=\"7\"/>", &cell("B2")))))
    ));
    let t = d.paras[0].table.as_ref().unwrap();
    assert_eq!(t.rows, [["A1", "B1"], ["A2", "B2"]]);
    let x = main_part(&d);
    assert!(x.contains(r#"</w:tcPr><w:sdt><w:sdtPr><w:alias w:val="Name"/><w:text/></w:sdtPr><w:sdtContent><w:p>"#), "{x}");
    assert_eq!((x.matches("<w:sdt>").count(), x.matches("</w:sdt>").count()), (3, 3));
    assert_eq!(docx::read(&docx::write(&d), false, true).unwrap().paras[0].table.as_ref().unwrap().rows, t.rows);
}

#[test]
fn bound_controls_show_the_value_of_the_data() {
    let bind = |id: &str, path: &str| format!(r#"<w:dataBinding w:xpath="{path}" w:storeItemID="{id}"/>"#);
    let store = "{aaaa0000-0000-0000-0000-000000000001}";
    let d = open(&format!(
        "<w:p>{}{}</w:p><w:p>{}</w:p><w:p>{}</w:p><w:p>{}</w:p>",
        run("Title: "),
        sdt(&format!("{}<w:text/>", bind("{6C3C8BC8-F283-45AE-878A-BAB7291924A1}", "/ns1:coreProperties[1]/ns0:title[1]")), &(run("The old ") + &run("title"))),
        sdt(&format!(r#"<w:showingPlcHdr/>{}<w:dropDownList><w:listItem w:displayText="Spring" w:value="1"/><w:listItem w:displayText="Summer" w:value="2"/></w:dropDownList>"#, bind(store, "/ns0:form[1]/ns0:season[1]")), r#"<w:r><w:rPr><w:rStyle w:val="PlaceholderText"/></w:rPr><w:t>Choose an item.</w:t></w:r>"#),
        sdt(&format!(r#"{}<w:date w:fullDate="2020-01-01T00:00:00Z"><w:dateFormat w:val="d MMMM yyyy"/><w:lid w:val="fr-FR"/></w:date>"#, bind(store, "/ns0:form[1]/ns0:due[1]")), ""),
        sdt(&format!("<w:showingPlcHdr/>{}<w:text/>", bind(store, "/ns0:form[1]/ns0:empty[1]")), &run("Click here")),
    ));
    assert_eq!(texts(&d), ["Title: The new title", "Summer", "15 mars 2024", "Click here"]);
}

#[test]
fn a_save_keeps_the_controls() {
    let body = format!(
        "{}<w:p>{}{}{}</w:p><w:p>{}</w:p>",
        sdt("<w:docPartObj><w:docPartGallery w:val=\"Cover Pages\"/></w:docPartObj><q:own q:a=\"1\"/>", &format!("<w:p>{}</w:p><w:p>{}</w:p>", run("Cover"), sdt("<w:id w:val=\"5\"/>", &(run("a") + &sdt("<w15:color w:val=\"FF0000\"/><w:text/>", &run("b")))))),
        run("Name: "),
        sdt("<w:showingPlcHdr/><w:dataBinding w:xpath=\"/x\"/><w:text/>", &run("Click")),
        run(" end"),
        sdt("<w14:checkbox><w14:checked w14:val=\"0\"/></w14:checkbox>", &run("☐")),
    );
    let d = open(&body);
    let x = main_part(&d);
    assert!(x.contains(r#"<w:body><w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Cover Pages"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p>"#), "{x}");
    assert!(x.contains("mc:Ignorable=\"w14 w15\"") && !x.contains("q:own"), "{x}");
    assert_eq!((x.matches("<w:sdt>").count(), x.matches("</w:sdtContent></w:sdt>").count()), (5, 5));
    assert!(x.contains("<w:showingPlcHdr/><w:dataBinding w:xpath=\"/x\"/><w:text/>"));
    let again = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!((texts(&again), main_part(&again)), (texts(&d), x));

    // Text that the user types in a control is no hint, and has no link to old data. Text after the control is not in it.
    let mut e = WordEdit::new(d);
    let at = e.start_of(2);
    e.head.at = at.at;
    e.head.off = "Name: Click".len();
    e.anchor = e.head;
    e.insert("!", Kind::Typing);
    assert!(e.doc.paras[2].runs.iter().any(|r| r.control.is_none() && r.text.starts_with("! end")));
    e.head.off = "Name: Cl".len();
    e.anchor = e.head;
    e.insert("XX", Kind::Typing);
    e.head.at = e.start_of(3).at;
    e.head.off = 0;
    e.anchor = e.head;
    e.head.off = "☐".len();
    let c = e.doc.paras[3].runs[0].control.clone();
    assert!(c.is_some());
    e.doc.paras[3].runs[0].text = "☑".into();
    let x = main_part(&e.doc);
    assert!(x.contains("<w:sdt><w:sdtPr><w:text/></w:sdtPr><w:sdtContent>") && !x.contains("dataBinding") && !x.contains("showingPlcHdr"), "{x}");
    assert!(x.contains(r#"<w14:checked w14:val="1"/>"#));
}

#[test]
fn a_control_at_the_end_of_the_text_of_a_cell_is_closed() {
    let d = open(&format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="100"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="100"/></w:tcPr><w:p>{}{}</w:p></w:tc></w:tr></w:tbl><w:p>{}</w:p>"#,
        run("Name: "),
        sdt(r#"<w:alias w:val="Name"/><w:text/>"#, &run("Asha")),
        run("After")
    ));
    let x = main_part(&d);
    assert_eq!((x.matches("<w:sdt>").count(), x.matches("</w:sdt>").count()), (1, 1), "{x}");
    assert!(x.contains("</w:sdtContent></w:sdt></w:p></w:tc>"), "{x}");
}
