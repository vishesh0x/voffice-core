//! Charts, SmartArt, embedded objects, shapes, and pictures with their settings: a save of a .docx file puts them back as they
//! were, with the parts of the package that they need, and an edit keeps them at their place.

use documents_core::doc::object::{ObjectKind, Shown, MARK};
use documents_core::doc::{docx, odt, rtf, Doc};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::edit::{Addr, Pos};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
    xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A PNG file of the given size, with only its header.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn package(body: &str, more: &[(&str, &[u8])]) -> Vec<u8> {
    let rels = |l: &[(&str, &str, &str)]| {
        let l: String = l.iter().map(|(id, kind, to)| format!("<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{to}\"/>")).collect();
        format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>")
    };
    let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"xlsx\" ContentType=\"application/sheet\"/>\
        <Override PartName=\"/word/charts/chart1.xml\" ContentType=\"application/chart+xml\"/></Types>";
    let mut parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", types.into()),
        ("word/document.xml", format!("<w:document {NS}><w:body>{body}</w:body></w:document>").into()),
        ("word/_rels/document.xml.rels", rels(&[("rId5", "chart", "charts/chart1.xml"), ("rId6", "image", "media/image1.png"), ("rId7", "oleObject", "embeddings/old.bin"), ("rId8", "theme", "theme/theme1.xml"), ("rId9", "header", "header1.xml"), ("rId10", "image", "/word/media/image1.png")]).into()),
        ("word/charts/chart1.xml", b"<c:chartSpace xmlns:c=\"urn:c\"><c:plotArea><c:pieChart><c:ser><c:val><c:pt idx=\"0\"><c:v>4</c:v></c:pt></c:val></c:ser></c:pieChart></c:plotArea></c:chartSpace>".to_vec()),
        ("word/charts/_rels/chart1.xml.rels", rels(&[("rId1", "package", "../embeddings/numbers.xlsx")]).into()),
        ("word/embeddings/numbers.xlsx", b"PK numbers".to_vec()),
        ("word/embeddings/old.bin", b"OLE".to_vec()),
        ("word/theme/theme1.xml", b"<a:theme xmlns:a=\"urn:a\" name=\"T\"/>".to_vec()),
        ("word/media/image1.png", png(200, 100)),
    ];
    parts.extend(more.iter().map(|(n, b)| (*n, b.to_vec())));
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(b: &[u8]) -> Doc {
    docx::read(b, false, true).unwrap()
}

fn unpack(b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), v)
        })
        .collect()
}

fn text(p: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(p.get(name).unwrap_or_else(|| panic!("no part {name}")).clone()).unwrap()
}

/// Every relationship that the document names is there, and its target too.
fn whole(b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let p = unpack(b);
    let (doc, rels, types) = (text(&p, "word/document.xml"), text(&p, "word/_rels/document.xml.rels"), text(&p, "[Content_Types].xml"));
    assert!(types.ends_with("</Types>"), "{types}");
    for id in doc.split("=\"rId").skip(1).map(|t| format!("rId{}", t.split('"').next().unwrap())) {
        let rel = rels.split("<Relationship ").find(|r| r.contains(&format!("Id=\"{id}\""))).unwrap_or_else(|| panic!("no {id} in {rels}"));
        let to = rel.split("Target=\"").nth(1).unwrap().split('"').next().unwrap();
        let path = to.strip_prefix('/').map_or(format!("word/{to}"), str::to_string);
        assert!(p.contains_key(&path), "no part {path}");
    }
    p
}

fn chart(place: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:{place}><wp:extent cx=\"1270000\" cy=\"635000\"/><wp:docPr id=\"4\" name=\"Chart 1\" descr=\"Sales &lt;2026&gt;\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId5\"/></a:graphicData></a:graphic></wp:{place}></w:drawing></w:r>"
    )
}

fn shape(text: &str) -> String {
    let words = if text.is_empty() { String::new() } else { format!("<wps:txbx><w:txbxContent><w:p><w:pPr><w:numPr><w:numId w:val=\"9\"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent></wps:txbx>") };
    format!(
        "<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wp:anchor behindDoc=\"0\"><wp:extent cx=\"127000\" cy=\"127000\"/><wp:docPr id=\"1\" name=\"S\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:spPr><a:prstGeom prst=\"star5\"/></wps:spPr>{words}</wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice>\
         <mc:Fallback><w:pict><v:rect/></w:pict></mc:Fallback></mc:AlternateContent></w:r>"
    )
}

fn picture(place: &str, effect: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:{place}><wp:extent cx=\"1270000\" cy=\"635000\"/><wp:docPr id=\"1\" name=\"P\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:blipFill><a:blip r:embed=\"rId6\">{effect}</a:blip></pic:blipFill></pic:pic>\
         </a:graphicData></a:graphic></wp:{place}></w:drawing></w:r>"
    )
}

fn run(t: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>")
}

#[test]
fn a_chart_in_the_text_goes_back_with_its_parts() {
    let d = read(&package(&format!("<w:p>{}{}{}</w:p>", run("Look: "), chart("inline"), run(" here")), &[]));
    assert_eq!(d.paras[0].text(), format!("Look: {MARK} here"));
    let o = d.paras[0].runs[1].object.as_ref().unwrap();
    assert_eq!((o.kind, o.floating, o.w, o.h, o.name.as_str()), (ObjectKind::Chart, false, 100.0, 50.0, "Sales <2026>"));
    assert_eq!(o.chart().map(|c| (c.kind, c.series)), Some((3, vec![(String::new(), vec![4.0])])));
    let p = whole(&docx::write(&d));
    let doc = text(&p, "word/document.xml");
    assert!(doc.find("Look: ").unwrap() < doc.find("c:chart ").unwrap() && doc.find("c:chart ").unwrap() < doc.find(" here").unwrap());
    assert!(!doc.contains(MARK), "the mark is not text of the file");
    assert_eq!(p["word/embeddings/numbers.xlsx"], b"PK numbers");
    assert!(text(&p, "word/charts/_rels/chart1.xml.rels").contains("Target=\"/word/embeddings/numbers.xlsx\""));
    let types = text(&p, "[Content_Types].xml");
    assert!(types.contains("PartName=\"/word/charts/chart1.xml\" ContentType=\"application/chart+xml\"") && types.contains("PartName=\"/word/embeddings/numbers.xlsx\" ContentType=\"application/sheet\""));
    assert!(text(&p, "word/theme/theme1.xml").contains("name=\"T\""));
    // And once more.
    assert_eq!(read(&docx::write(&d)).paras[0].text(), d.paras[0].text());
    // The other formats have only the text.
    assert!(!odt::read(&odt::write(&d), false).unwrap().paras[0].text().contains(MARK));
    assert_eq!(rtf::read(&rtf::write(&d)).unwrap().paras[0].text(), "Look:  here");
}

#[test]
fn an_embedded_object_shows_the_picture_that_the_file_has_of_it() {
    let ole = "<w:r><w:object w:dxaOrig=\"400\" w:dyaOrig=\"200\"><v:shape id=\"x\" style=\"width:20pt;height:10pt\"><v:imagedata r:id=\"rId6\" o:title=\"\"/></v:shape><o:OLEObject Type=\"Embed\" ProgID=\"Equation.3\" ShapeID=\"x\" r:id=\"rId7\"/></w:object></w:r>";
    let d = read(&package(&format!("<w:p>{}{ole}</w:p>", run("x = ")), &[]));
    let o = d.paras[0].runs[1].object.as_ref().unwrap();
    assert_eq!((o.kind, o.w, o.h, o.picture.as_ref().map(|i| (i.w, i.h))), (ObjectKind::Embedded, 20.0, 10.0, Some((200, 100))));
    let p = whole(&docx::write(&d));
    assert_eq!(p["word/embeddings/old.bin"], b"OLE");
    assert!(text(&p, "word/document.xml").contains("ProgID=\"Equation.3\""));
}

#[test]
fn a_picture_keeps_its_settings_until_it_changes() {
    let d = read(&package(&format!("<w:p>{}</w:p>", picture("anchor behindDoc=\"0\"", "<a:grayscl/>").replace("</wp:anchor behindDoc=\"0\">", "</wp:anchor>")), &[]));
    assert!(matches!(d.paras[0].objects[0].shown, Shown::Picture(_)));
    let p = whole(&docx::write(&d));
    assert!(text(&p, "word/document.xml").contains("<a:grayscl/>"));
    assert_eq!(p.keys().filter(|k| k.starts_with("word/media/")).count(), 1, "one copy of the picture");
    let mut e = d.clone();
    e.paras[0].image.as_mut().unwrap().frac = 0.5;
    let p = whole(&docx::write(&e));
    let doc = text(&p, "word/document.xml");
    assert!(!doc.contains("<a:grayscl/>") && doc.contains("rIdImg1"));
}

#[test]
fn a_shape_without_text_stays_with_its_paragraph() {
    let body = format!("<w:p>{}{}</w:p><w:p>{}</w:p>", run("first line"), shape(""), run("second"));
    let d = read(&package(&body, &[]));
    assert_eq!((d.paras.len(), d.paras[0].text().as_str(), d.paras[0].objects.len()), (2, "first line", 1));
    let stars = |d: &Doc| text(&whole(&docx::write(d)), "word/document.xml").matches("star5").count();
    assert_eq!(stars(&d), 1);
    // Enter in the middle does not make two of it, and joining the paragraphs does not lose it.
    let at = |p: usize, o: usize| Pos::new(Addr::body(p), o);
    for o in [0, 5, 10] {
        let mut e = WordEdit::new(d.clone());
        e.select(at(0, o), at(0, o));
        e.enter();
        assert_eq!((e.doc.paras.len(), stars(&e.doc)), (3, 1), "enter at {o}");
        e.erase(false, false);
        assert_eq!((e.doc.paras.len(), stars(&e.doc)), (2, 1));
    }
    let mut e = WordEdit::new(read(&package(&format!("<w:p>{}</w:p><w:p>{}{}</w:p>", run("a"), run("b"), shape("")), &[])));
    e.select(at(1, 0), at(1, 0));
    e.erase(false, false);
    assert_eq!((e.doc.paras[0].text().as_str(), stars(&e.doc)), ("ab", 1));
}

#[test]
fn letters_next_to_an_object_are_not_part_of_it() {
    let mut e = WordEdit::new(read(&package(&format!("<w:p>{}</w:p>", chart("inline")), &[])));
    let end = Pos::new(Addr::body(0), MARK.len_utf8());
    e.select(end, end);
    e.insert("new", Kind::Typing);
    assert_eq!(e.doc.paras[0].runs.len(), 2);
    assert!(e.doc.paras[0].runs[1].object.is_none());
    e.select(end, end);
    e.erase(false, false);
    assert_eq!(e.doc.paras[0].text(), "new");
    assert!(!text(&whole(&docx::write(&e.doc)), "word/document.xml").contains("c:chart "));
}

#[test]
fn a_text_box_keeps_its_shape_and_its_list_until_its_text_changes() {
    let numbering = format!("<w:numbering {NS}><w:abstractNum w:abstractNumId=\"3\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/><w:lvlText w:val=\"%1.\"/></w:lvl></w:abstractNum><w:num w:numId=\"9\"><w:abstractNumId w:val=\"3\"/></w:num></w:numbering>");
    for cell in [false, true] {
        let mut body = format!("<w:p>{}</w:p>", shape("in the star"));
        if cell {
            body = format!("<w:tbl><w:tr><w:tc>{body}<w:p/></w:tc></w:tr></w:tbl>");
        }
        let d = read(&package(&body, &[("word/numbering.xml", numbering.as_bytes())]));
        let p = whole(&docx::write(&d));
        let (doc, lists) = (text(&p, "word/document.xml"), text(&p, "word/numbering.xml"));
        assert!(doc.contains("star5"), "{doc}");
        let id = doc.split("<w:numId w:val=\"").nth(1).unwrap().split('"').next().unwrap();
        let of = lists.split(&format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"")).nth(1).unwrap().split('"').next().unwrap();
        assert!(lists.split(&format!("<w:abstractNum w:abstractNumId=\"{of}\">")).nth(1).unwrap().split("</w:lvl>").next().unwrap().contains("upperRoman"));
        let mut e = d.clone();
        let story = if cell { &mut e.paras[0].table.as_mut().unwrap().rich[0].1 } else { &mut e.paras };
        story[0].text_box.as_mut().unwrap().text = "other".into();
        let doc = text(&whole(&docx::write(&e)), "word/document.xml");
        assert!(!doc.contains("star5") && doc.contains("other"));
    }
}

#[test]
fn a_group_with_two_pictures_goes_back_as_one() {
    let blip = |id: &str| format!("<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:blipFill><a:blip r:embed=\"{id}\"/></pic:blipFill></pic:pic>");
    let group = format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"1270000\" cy=\"635000\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\">\
         <wpg:wgp xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\">{}{}</wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
        blip("rId6"),
        blip("rId10")
    );
    let d = read(&package(&group, &[]));
    assert_eq!(d.paras.iter().filter(|p| p.image.is_some()).count(), 2);
    let count = |d: &Doc| {
        let doc = text(&whole(&docx::write(d)), "word/document.xml");
        (doc.matches("wpg:wgp>").count() / 2, doc.matches("<w:drawing").count())
    };
    assert_eq!(count(&d), (1, 1));
    // Without one of its pictures it is no longer the group, and the other picture stays.
    let mut e = d.clone();
    e.paras.pop();
    assert_eq!(count(&e), (0, 1));
}

#[test]
fn a_shape_in_a_header_goes_back_too() {
    let head = format!("<w:hdr {NS}><w:p>{}{}</w:p></w:hdr>", run("Head"), shape(""));
    let body = format!("<w:p>{}</w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId9\"/></w:sectPr>", run("x"));
    let d = read(&package(&body, &[("word/header1.xml", head.as_bytes())]));
    let p = whole(&docx::write(&d));
    let head = text(&p, "word/header1.xml");
    assert!(head.contains("star5") && head.contains("Head"), "{head}");
}

#[test]
fn a_damaged_link_drops_only_the_object() {
    let d = read(&package(&format!("<w:p>{}{}</w:p>", run("text"), chart("inline").replace("rId5", "rId77")), &[]));
    assert_eq!(d.paras[0].text(), "text");
    whole(&docx::write(&d));
}
