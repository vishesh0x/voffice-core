//! Pictures, shapes, charts, frames and tables in tables of a .docx: they show where Word has them, and a save keeps them.
use documents_core::doc::geo::{Art, Float, Wrap, PIC};
use documents_core::doc::{docx, Doc, Para};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
    xmlns:wp14=\"http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing\" \
    xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
    xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\nIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82";
const CHART: &str = "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:chart><c:plotArea>\
    <c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:cat><c:strLit><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>A</c:v></c:pt><c:pt idx=\"1\"><c:v>B</c:v></c:pt></c:strLit></c:cat>\
    <c:val><c:numLit><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>3</c:v></c:pt><c:pt idx=\"1\"><c:v>4</c:v></c:pt></c:numLit></c:val></c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart></c:plotArea></c:chart></c:chartSpace>";

fn file(body: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"/>");
    let rels = |s: String| format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{s}</Relationships>");
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/></Types>").into()),
        ("_rels/.rels", rels(rel("a", "officeDocument", "word/document.xml")).into()),
        ("word/_rels/document.xml.rels", rels([rel("s", "styles", "styles.xml"), rel("rIdP", "image", "media/p.png"), rel("rIdC", "chart", "charts/chart1.xml")].concat()).into()),
        ("word/media/p.png", PNG.to_vec()),
        ("word/charts/chart1.xml", CHART.into()),
        (
            "word/styles.xml",
            format!(
                "{head}<w:styles {NS}><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
                 <w:style w:type=\"paragraph\" w:styleId=\"Mid\"><w:name w:val=\"Mid\"/><w:pPr><w:jc w:val=\"center\"/></w:pPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Loud\"><w:name w:val=\"Loud\"/><w:pPr><w:framePr w:w=\"2000\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"margin\" w:y=\"100\"/></w:pPr>\
                 <w:rPr><w:caps/><w:spacing w:val=\"40\"/><w:u w:val=\"double\"/></w:rPr></w:style></w:styles>"
            )
            .into(),
        ),
        ("word/document.xml", format!("{head}<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>").into()),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn all(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().to_string(), b)
        })
        .collect()
}

/// The document as it is read, and as it is read after a save, and after a second save.
fn thrice(body: &str) -> [Doc; 3] {
    let read = |b: &[u8]| docx::read_whole(b, false, false).unwrap();
    let a = read(&file(body));
    let b = read(&docx::write(&a));
    let c = read(&docx::write(&b));
    [a, b, c]
}

fn p(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn t(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// A drawing of 100 x 50 points in a line, or on the page 30 points to the right.
fn drawing(line: bool, graphic: &str) -> String {
    let (open, close) = if line {
        ("<wp:inline>".to_string(), "</wp:inline>")
    } else {
        (
            "<wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" behindDoc=\"1\"><wp:positionH relativeFrom=\"page\"><wp:posOffset>381000</wp:posOffset></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:align>top</wp:align></wp:positionV>"
                .to_string(),
            "</wp:anchor>",
        )
    };
    let wrap = if line { "" } else { "<wp:wrapSquare wrapText=\"bothSides\"/>" };
    format!("<w:r><w:drawing>{open}<wp:extent cx=\"1270000\" cy=\"635000\"/>{wrap}<wp:docPr id=\"1\" name=\"x\" descr=\"A thing\"/><a:graphic>{graphic}</a:graphic>{close}</w:drawing></w:r>")
}

const PICTURE: &str = "<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:blipFill><a:blip r:embed=\"rIdP\"/></pic:blipFill>\
    <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></pic:spPr></pic:pic></a:graphicData>";

fn shape(text: &str) -> String {
    format!(
        "<a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"/><a:noFill/></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr lIns=\"0\" anchor=\"ctr\"/></wps:wsp></a:graphicData>",
        p(&t(text))
    )
}

fn object(p: &Para, k: usize) -> &Art {
    &p.runs[k].art.as_ref().unwrap().art
}

#[test]
fn a_picture_in_a_line_stays_between_its_words() {
    for d in thrice(&p(&(t("Before") + &drawing(true, PICTURE) + &t("after")))) {
        assert_eq!(d.paras[0].text(), format!("Before{PIC}after"));
        let o = d.paras[0].runs[1].art.as_ref().unwrap();
        assert_eq!((o.w, o.h, o.art.picture().unwrap().bytes.as_slice()), (100.0, 50.0, PNG));
    }
}

#[test]
fn a_picture_on_the_page_keeps_its_place_and_wrap() {
    for d in thrice(&p(&(drawing(false, PICTURE) + &t("Text")))) {
        assert_eq!(d.paras[0].text(), "Text");
        let [f] = d.paras[0].floats() else { panic!("one object") };
        let Float { x, y, behind, wrap, room, w, .. } = f;
        assert_eq!((x.from, x.by, y.from, y.align, *behind, *wrap, *w), (0, 30.0, 2, 1, false, Wrap::Square, 100.0));
        assert_eq!(*room, [9.0, 0.0, 9.0, 0.0]);
    }
}

#[test]
fn a_text_box_without_lines_and_fill_shows_its_text() {
    for d in thrice(&p(&(drawing(false, &shape("In the box")) + &t("Text")))) {
        let Art::Shapes(s) = &d.paras[0].floats()[0].art else { panic!("a shape") };
        assert_eq!(s.parts[0].text[0].text(), "In the box");
        assert_eq!((s.parts[0].insets[0], s.parts[0].anchor), (0.0, 1));
    }
}

#[test]
fn a_chart_keeps_its_part_through_two_saves() {
    let g = "<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart r:id=\"rIdC\"/></a:graphicData>";
    for d in thrice(&p(&drawing(true, g))) {
        let Art::Shapes(s) = object(&d.paras[0], 0) else { panic!("a chart") };
        let c = s.parts[0].shape.chart.as_ref().unwrap();
        assert_eq!((c.kind, c.categories.as_slice()), (1, ["A".to_string(), "B".to_string()].as_slice()));
        assert!(c.look.is_some());
        let out = all(&docx::write(&d));
        assert!(out.iter().any(|e| e.1 == CHART.as_bytes()), "{:?}", out.iter().map(|e| &e.0).collect::<Vec<_>>());
    }
}

#[test]
fn a_newer_chart_shows_its_picture_and_a_save_keeps_both() {
    let newer = "<a:graphicData uri=\"http://schemas.microsoft.com/office/drawing/2014/chartex\"><c:chart r:id=\"rIdC\"/></a:graphicData>";
    let one = |g: &str| drawing(true, g).replace("<w:r>", "").replace("</w:r>", "");
    let body = format!("<w:r><mc:AlternateContent><mc:Choice Requires=\"cx1\">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent></w:r>", one(newer), one(PICTURE));
    for d in thrice(&p(&body)) {
        assert!(object(&d.paras[0], 0).picture().is_some());
        let out = all(&docx::write(&d));
        let x = String::from_utf8(out.iter().find(|e| e.0 == "word/document.xml").unwrap().1.clone()).unwrap();
        assert!(x.contains("Requires=\"cx1\"") && x.contains("xmlns:cx1=") && x.contains("mc:Fallback"), "{x}");
        assert!(out.iter().any(|e| e.1 == CHART.as_bytes()) && out.iter().any(|e| e.1 == PNG));
    }
}

#[test]
fn old_shapes_and_word_art_show() {
    let v = |inner: &str| format!("<w:r><w:pict>{inner}</w:pict></w:r>");
    let frame = "<v:shapetype id=\"_x0000_t75\" o:spt=\"75\"/>";
    let art = "<v:shapetype id=\"_x0000_t136\" o:spt=\"136\"/><v:shape type=\"#_x0000_t136\" style=\"width:120pt;height:30pt\" fillcolor=\"#0000ff\"><v:textpath string=\"Hello\"/></v:shape>";
    let canvas = format!(
        "<v:group style=\"width:100pt;height:50pt\" coordsize=\"1000,500\">{frame}<v:shape type=\"#_x0000_t75\" style=\"position:absolute;width:1000;height:500\"/>\
         <v:rect style=\"position:absolute;left:100;top:100;width:500;height:300\"><v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox></v:rect></v:group>",
        p(&t("Inside"))
    );
    for d in thrice(&(p(&v(art)) + &p(&v(&canvas)))) {
        assert_eq!(object(&d.paras[0], 0).text(), "Hello");
        let Art::Shapes(s) = object(&d.paras[1], 0) else { panic!("shapes") };
        assert_eq!((s.parts.len(), s.parts[0].text[0].text().as_str()), (1, "Inside"));
    }
}

#[test]
fn a_table_in_a_cell_and_a_table_on_the_page() {
    let cell = |inner: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{inner}</w:tc>");
    let table = |pr: &str, inner: &str| format!("<w:tbl><w:tblPr>{pr}<w:tblW w:w=\"3000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{}</w:tr></w:tbl>", cell(inner));
    let inner = p(&t("Over")) + &table("", &p(&t("Deep"))) + &p(&t("Under"));
    let place = "<w:tblpPr w:leftFromText=\"180\" w:rightFromText=\"180\" w:vertAnchor=\"text\" w:horzAnchor=\"margin\" w:tblpXSpec=\"right\" w:tblpY=\"200\"/><w:bidiVisual/>";
    for d in thrice(&(table(place, &inner) + &p(&t("Text")))) {
        let t = d.paras[0].table.as_ref().unwrap();
        let ps = &t.rich.iter().find(|r| r.0 == (0, 0)).unwrap().1;
        assert_eq!(ps.iter().map(|p| p.table.as_ref().map_or(p.text(), |t| format!("[{}]", t.rows[0][0]))).collect::<Vec<_>>(), ["Over", "[Deep]", "Under"]);
        let at = t.place.as_deref().unwrap();
        let f = at.float.unwrap();
        assert_eq!((f.x.from, f.x.align, f.y.from, f.y.by, f.room[0], at.rtl), (1, 3, 2, 10.0, 9.0, true));
    }
}

#[test]
fn a_paragraph_keeps_its_frame_and_a_style_its_capitals() {
    let frame = |a: &str, text: &str| format!("<w:p><w:pPr><w:pStyle w:val=\"Loud\"/><w:framePr {a}/></w:pPr>{}</w:p>", t(text));
    for d in thrice(&(frame("w:w=\"4000\" w:hAnchor=\"page\" w:x=\"400\"", "One") + &p(&t("Two")))) {
        let f = documents_core::doc::geo::frame_of(&d.paras[0], &d.looks.of(&d.paras[0])).unwrap();
        // The paragraph says the width and the horizontal place, the style the vertical one.
        assert_eq!((f.w, f.x.from, f.x.by, f.y.from, f.y.by), (200.0, 0, 20.0, 2, 5.0));
        let r = &d.paras[0].runs[0];
        assert_eq!((r.caps, r.spacing, r.u, r.u_style), (true, 2.0, true, 1));
        assert!(documents_core::doc::geo::frame_of(&d.paras[1], &d.looks.of(&d.paras[1])).is_none());
    }
}

#[test]
fn check_boxes_and_readings_stay_fields() {
    let check = |on: &str| format!("<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"C\"/><w:checkBox><w:default w:val=\"{on}\"/></w:checkBox></w:ffData></w:fldChar></w:r><w:r><w:instrText> FORMCHECKBOX </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
    let ruby = "<w:r><w:ruby><w:rubyPr/><w:rt><w:r><w:t>over</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>base</w:t></w:r></w:rubyBase></w:ruby></w:r>";
    for d in thrice(&p(&(check("0") + &t(" no ") + &check("1") + ruby))) {
        assert_eq!(d.paras[0].text(), "☐ no ☒base");
        assert_eq!(d.paras[0].runs.last().unwrap().code.as_ref().unwrap().ruby_text(), Some("over"));
        let x = String::from_utf8(all(&docx::write(&d)).into_iter().find(|e| e.0 == "word/document.xml").unwrap().1).unwrap();
        assert!(x.matches("w:checkBox>").count() == 4 && x.contains("w:rubyBase"), "{x}");
    }
}

#[test]
fn a_format_without_objects_gets_their_text_and_pictures() {
    let d = docx::read_whole(&file(&(p(&(drawing(false, &shape("Box")) + &t("Text"))) + &p(&(t("A") + &drawing(true, PICTURE) + &t("B"))))), false, false).unwrap();
    let plain = d.without_objects(false);
    let show: Vec<String> = plain.paras.iter().map(|p| if p.image.is_some() { "#".into() } else { p.text() }).collect();
    assert_eq!(show, ["Text", "Box", "AB", "#"]);
    assert!(plain.paras.iter().all(|p| p.floats().is_empty() && p.runs.iter().all(|r| !r.is_object())));
}

#[test]
fn an_object_goes_back_with_all_that_the_file_says_about_it() {
    let gray = PICTURE.replace("<a:blip r:embed=\"rIdP\"/>", "<a:blip r:embed=\"rIdP\"><a:grayscl/></a:blip>");
    for d in thrice(&(p(&(t("Before") + &drawing(true, &gray) + &t("after"))) + &p(&(drawing(false, &gray) + &t("Text"))))) {
        let out = all(&docx::write(&d));
        let x = String::from_utf8(out.iter().find(|e| e.0 == "word/document.xml").unwrap().1.clone()).unwrap();
        assert_eq!(x.matches("<a:grayscl/>").count(), 2, "{x}");
        assert!(d.paras[1].floats()[0].kept.is_some());
    }
}

#[test]
fn text_at_the_left_in_a_style_with_text_in_the_middle_stays_at_the_left() {
    use documents_core::edit::word::WordEdit;
    let para = |jc: &str, text: &str| format!("<w:p><w:pPr><w:pStyle w:val=\"Mid\"/>{jc}</w:pPr>{}</w:p>", t(text));
    let sides = |d: &Doc| d.paras.iter().map(|p| p.align).collect::<Vec<_>>();
    let [a, b, c] = thrice(&(para("", "One") + &para("<w:jc w:val=\"left\"/>", "Two") + &p(&t("Three"))));
    for d in [&a, &b, &c] {
        assert_eq!(sides(d), [1, 0, 0]);
    }
    // A new style brings its side, and a side that a person picked stays.
    let mid = a.paras[0].clone();
    let mut e = WordEdit::new(a);
    e.select_all();
    e.set_style(mid.style, mid.style_id.as_deref());
    assert_eq!(sides(&e.doc)[2], 1);
}

// ------------------------------------------------------------------ boxes, sizes and places

/// A drawing on the page with this anchor start, place, size and the parts after the picture.
fn placed(attrs: &str, spots: &str, after: &str, graphic: &str) -> String {
    format!(
        "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" {attrs}>{spots}<wp:extent cx=\"1270000\" cy=\"635000\"/><wp:wrapNone/><wp:docPr id=\"1\" name=\"x\"/>\
         <a:graphic>{graphic}</a:graphic>{after}</wp:anchor></w:drawing></w:r>"
    )
}

fn by(h: &str, v: &str) -> String {
    format!("<wp:positionH relativeFrom=\"{h}\"><wp:posOffset>127000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"{v}\"><wp:posOffset>254000</wp:posOffset></wp:positionV>")
}

fn one_float(d: &Doc) -> &Float {
    let [f] = d.paras[0].floats() else { panic!("one object, not {}", d.paras[0].floats().len()) };
    f
}

#[test]
fn a_box_with_a_picture_in_its_text_is_still_a_box() {
    let inner = p(&(drawing(true, PICTURE) + &t("Under the picture")));
    let new = shape("x").replace(&p(&t("x")), &inner);
    let old = format!("<w:r><w:pict><v:rect style=\"position:absolute;width:200pt;height:100pt\"><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:rect></w:pict></w:r>");
    for body in [drawing(false, &new), old] {
        for d in thrice(&p(&(body.clone() + &t("Text")))) {
            assert_eq!(d.paras[0].text(), "Text");
            let Art::Shapes(s) = &one_float(&d).art else { panic!("a shape") };
            assert_eq!(s.parts[0].text[0].text(), format!("{PIC}Under the picture"));
            assert!(object(&s.parts[0].text[0], 0).picture().is_some());
        }
    }
}

#[test]
fn a_simple_place_counts_from_the_page() {
    let spots = "<wp:simplePos x=\"2540000\" y=\"1270000\"/>".to_string() + &by("margin", "margin");
    for (on, want) in [("1", (0, 200.0, 0, 100.0)), ("0", (1, 10.0, 1, 20.0))] {
        for d in thrice(&p(&(placed(&format!("simplePos=\"{on}\""), &spots, "", PICTURE) + &t("Text")))) {
            let f = one_float(&d);
            assert_eq!((f.x.from, f.x.by, f.y.from, f.y.by), want, "{on}");
        }
    }
}

#[test]
fn the_near_margin_starts_at_the_edge_of_the_page() {
    // The page of these files has margins of 72 points.
    for d in thrice(&p(&(placed("", &by("leftMargin", "topMargin"), "", PICTURE) + &t("Text")))) {
        let f = one_float(&d);
        assert_eq!((f.x.from, f.x.by, f.y.from, f.y.by), (0, 10.0, 0, 20.0));
    }
    let to = |a: &str, b: &str| format!("<wp:positionH relativeFrom=\"insideMargin\"><wp:align>{a}</wp:align></wp:positionH><wp:positionV relativeFrom=\"topMargin\"><wp:align>{b}</wp:align></wp:positionV>");
    let d = &thrice(&p(&(placed("", &to("center", "bottom"), "", PICTURE) + &t("Text"))))[0];
    let f = one_float(d);
    assert_eq!((f.x.from, f.x.align, f.x.by, f.y.from, f.y.align, f.y.by), (0, 0, (72.0 - 100.0) / 2.0, 0, 0, 72.0 - 50.0));
}

#[test]
fn a_size_can_be_a_share_of_the_page_or_its_margins() {
    let size = |h: &str, w: u32, v: &str, t: u32| format!("<wp14:sizeRelH relativeFrom=\"{h}\"><wp14:pctWidth>{w}</wp14:pctWidth></wp14:sizeRelH><wp14:sizeRelV relativeFrom=\"{v}\"><wp14:pctHeight>{t}</wp14:pctHeight></wp14:sizeRelV>");
    let page = (11906.0 / 20.0, 16838.0 / 20.0);
    for (after, want) in [
        (size("page", 50_000, "page", 0), (page.0 / 2.0, 50.0)),
        (size("margin", 100_000, "margin", 25_000), (page.0 - 144.0, (page.1 - 144.0) / 4.0)),
        (size("leftMargin", 80_000, "bottomMargin", 50_000), (72.0 * 0.8, 36.0)),
    ] {
        let d = &thrice(&p(&(placed("", &by("page", "page"), &after, PICTURE) + &t("Text"))))[0];
        let f = one_float(d);
        assert!((f.w - want.0).abs() < 0.1 && (f.h - want.1).abs() < 0.1, "{} {} {want:?}", f.w, f.h);
    }
    let old = "<w:r><w:pict><v:rect style=\"position:absolute;width:200pt;height:100pt;mso-width-percent:500;mso-height-percent:0;mso-width-relative:page\" fillcolor=\"red\"/></w:pict></w:r>";
    let f = &thrice(&p(&(old.to_string() + &t("Text"))))[0];
    let f = one_float(f);
    assert!((f.w - page.0 / 2.0).abs() < 0.1 && f.h == 100.0, "{} {}", f.w, f.h);
}

#[test]
fn an_object_that_text_goes_around_is_not_behind_the_text() {
    let body = |wrap: &str| placed("behindDoc=\"1\"", &by("page", "page"), "", PICTURE).replace("<wp:wrapNone/>", wrap);
    for (wrap, want) in [("<wp:wrapNone/>", true), ("<wp:wrapSquare wrapText=\"bothSides\"/>", false), ("<wp:wrapTopAndBottom/>", false), ("<wp:wrapThrough wrapText=\"bothSides\"/>", true)] {
        for d in thrice(&p(&(body(wrap) + &t("Text")))) {
            assert_eq!(one_float(&d).behind, want, "{wrap}");
        }
    }
}

#[test]
fn objects_know_how_high_they_lie() {
    let one = |h: &str| placed(&format!("relativeHeight=\"{h}\""), &by("page", "page"), "", PICTURE);
    let old = "<w:r><w:pict><v:rect style=\"position:absolute;width:200pt;height:100pt;z-index:251658752\" fillcolor=\"red\"/></w:pict></w:r>";
    for d in thrice(&p(&(one("30") + &one("7") + old + &t("Text")))) {
        let levels: Vec<Option<i64>> = d.paras[0].floats().iter().map(Float::level).collect();
        assert_eq!(levels, [Some(30), Some(7), Some(251_658_752)]);
    }
}

#[test]
fn a_canvas_has_a_background_and_a_line() {
    let wps = "<wps:wsp><wps:spPr><a:xfrm><a:off x=\"127000\" y=\"127000\"/><a:ext cx=\"254000\" cy=\"254000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>";
    let canvas = |bg: &str| {
        format!(
            "<a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas\"><wpc:wpc xmlns:wpc=\"http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas\">{bg}{wps}</wpc:wpc></a:graphicData>"
        )
    };
    let full = "<wpc:bg><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></wpc:bg><wpc:whole><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill></a:ln></wpc:whole>";
    for (bg, parts) in [(full, 2), ("<wpc:bg/><wpc:whole/>", 1), ("<wpc:bg><a:noFill/></wpc:bg><wpc:whole><a:ln><a:noFill/></a:ln></wpc:whole>", 1)] {
        for d in thrice(&p(&(drawing(false, &canvas(bg)) + &t("Text")))) {
            let Art::Shapes(s) = &one_float(&d).art else { panic!("shapes") };
            assert_eq!(s.parts.len(), parts, "{bg}");
            let back = &s.parts[0].shape;
            if parts == 2 {
                assert_eq!((back.x, back.y, back.w, back.h), (0.0, 0.0, 1.0, 1.0));
                assert_eq!((back.fill.map(|c| c as u32), back.line.map(|c| c as u32)), (Some(0xFF00_FF00), Some(0xFF00_00FF)));
            }
            let red = &s.parts[parts - 1].shape;
            assert!((red.x - 0.1).abs() < 0.001 && (red.w - 0.2).abs() < 0.001, "{} {}", red.x, red.w);
        }
    }
}

#[test]
fn a_picture_with_other_colours_keeps_them() {
    let gray = PICTURE.replace("<a:blip r:embed=\"rIdP\"/>", "<a:blip r:embed=\"rIdP\"><a:lum bright=\"70000\" contrast=\"-70000\"/></a:blip>");
    let old = "<w:r><w:pict><v:shape style=\"position:absolute;width:200pt;height:100pt\"><v:imagedata r:id=\"rIdP\" gain=\"19661f\" blacklevel=\"22938f\"/></v:shape></w:pict></w:r>";
    for (body, want) in [(drawing(false, &gray), 1), (old.to_string(), 1), (drawing(false, PICTURE), 0)] {
        for d in thrice(&p(&(body + &t("Text")))) {
            let changes = match &one_float(&d).art {
                Art::Shapes(s) => s.parts[0].shape.recolor.clone(),
                Art::Picture(_) => Vec::new(),
            };
            assert_eq!(changes.len(), want);
            if let Some(c) = changes.first() {
                let documents_core::slides::model::Recolor::Light(bright, contrast) = c else { panic!("{c:?}") };
                assert!((bright - 0.7).abs() < 0.01 && (contrast + 0.7).abs() < 0.01, "{c:?}");
            }
        }
    }
}

// ------------------------------------------------------------------ page breaks in a paragraph

const BREAK: &str = "<w:r><w:br w:type=\"page\"/></w:r>";

#[test]
fn text_after_a_page_break_goes_to_the_next_page() {
    let body = p(&(t("One") + BREAK + &drawing(false, PICTURE) + &t("Two"))) + &p(&t("Three"));
    for d in thrice(&body) {
        let seen: Vec<(String, bool, usize)> = d.paras.iter().map(|q| (q.text(), q.page_break, q.floats().len())).collect();
        assert_eq!(seen, [("One".into(), false, 0), ("Two".into(), true, 1), ("Three".into(), false, 0)]);
    }
    // A program that shows no objects on the page has the same text on the same pages.
    let d = docx::read(&file(&body), false, false).unwrap();
    let seen: Vec<(String, bool)> = d.paras.iter().filter(|q| q.image.is_none()).map(|q| (q.text(), q.page_break)).collect();
    assert_eq!(seen, [("One".into(), false), ("Two".into(), true), ("Three".into(), false)]);
    // In one run, and more than one break.
    let run = "<w:r><w:t>One</w:t><w:br w:type=\"page\"/><w:t>Two</w:t><w:br w:type=\"page\"/><w:t>Three</w:t></w:r>";
    for d in thrice(&p(run)) {
        let seen: Vec<(String, bool)> = d.paras.iter().map(|q| (q.text(), q.page_break)).collect();
        assert_eq!(seen, [("One".into(), false), ("Two".into(), true), ("Three".into(), true)]);
    }
}

#[test]
fn a_page_break_at_an_end_of_a_paragraph_makes_no_new_paragraph() {
    for (body, want) in [
        (p(&(t("One") + BREAK)) + &p(&t("Two")), vec![("One", false), ("Two", true)]),
        (p(&(BREAK.to_string() + &t("One"))) + &p(&t("Two")), vec![("One", true), ("Two", false)]),
        (p(&t("One")) + &p(BREAK) + &p(&t("Two")), vec![("One", false), ("Two", true)]),
    ] {
        for d in thrice(&body) {
            let seen: Vec<(String, bool)> = d.paras.iter().map(|q| (q.text(), q.page_break)).collect();
            assert_eq!(seen.iter().map(|s| (s.0.as_str(), s.1)).collect::<Vec<_>>(), want);
        }
    }
}

#[test]
fn a_shape_alone_after_a_page_break_goes_to_the_next_page() {
    for start in ["", "One"] {
        let text = if start.is_empty() { String::new() } else { t(start) };
        for d in thrice(&(p(&t("Zero")) + &p(&(text + BREAK + &drawing(false, &shape("In the box")))) + &p(&t("Two")))) {
            let seen: Vec<(String, bool, usize)> = d.paras.iter().map(|q| (q.text(), q.page_break, q.floats().len())).collect();
            let mut want = vec![("Zero".into(), false, 0), ("One".into(), false, 0), (String::new(), true, 1), ("Two".into(), false, 0)];
            if start.is_empty() {
                want.remove(1);
            }
            assert_eq!(seen, want);
        }
    }
}

#[test]
fn a_picture_alone_after_a_page_break_stays_before_it() {
    for d in thrice(&(p(&t("One")) + &p(&(BREAK.to_string() + &drawing(false, PICTURE))) + &p(&t("Two")))) {
        let seen: Vec<(String, bool, usize)> = d.paras.iter().map(|q| (q.text(), q.page_break, q.floats().len())).collect();
        assert_eq!(seen, [("One".into(), false, 0), (String::new(), false, 1), ("Two".into(), true, 0)]);
    }
    // The same in an app that has the picture as a paragraph.
    let d = docx::read(&file(&(p(&t("One")) + &p(&(BREAK.to_string() + &drawing(false, PICTURE))) + &p(&t("Two")))), false, false).unwrap();
    let seen: Vec<(String, bool, bool)> = d.paras.iter().map(|q| (q.text(), q.page_break, q.image.is_some())).collect();
    assert_eq!(seen, [("One".into(), false, false), (String::new(), false, true), ("Two".into(), true, false)]);
}

// ------------------------------------------------------------------ boxes whose text goes on in another box

#[test]
fn linked_boxes_know_the_box_that_their_text_goes_on_in() {
    use documents_core::doc::geo::text_flow;
    let head = shape("Long text").replace("<wps:txbx>", "<wps:txbx id=\"3\">");
    let next = |seq: u32| shape("x").replace(&format!("<wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx>", p(&t("x"))), &format!("<wps:linkedTxbx id=\"3\" seq=\"{seq}\"/>"));
    let new = p(&(drawing(false, &head) + &t("A"))) + &p(&(drawing(false, &next(2)) + &drawing(false, &next(1)) + &t("B")));
    let old = |id: &str, to: &str, text: &str| {
        format!("<w:r><w:pict><v:shape id=\"{id}\" style=\"position:absolute;width:100pt;height:50pt\"><v:textbox style=\"mso-next-textbox:#{to}\"><w:txbxContent>{text}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>")
    };
    // The last box names itself.
    let vml = p(&(old("a", "b", &p(&t("Long text"))) + &t("A"))) + &p(&(old("c", "c", "") + &old("b", "c", "") + &t("B")));
    for body in [new, vml] {
        for d in thrice(&body) {
            let part = |para: usize, k: usize| {
                let Art::Shapes(s) = &d.paras[para].floats()[k].art else { panic!("a shape") };
                s.parts[0].clone()
            };
            for (place, para, k) in [(0, 0, 0), (1, 1, 1), (2, 1, 0)] {
                let flow = text_flow(&d, &part(para, k)).unwrap();
                assert_eq!((flow.boxes.len(), flow.at), (3, place));
                assert_eq!((flow.boxes[0].text[0].text().as_str(), flow.sizes[2]), ("Long text", (100.0, 50.0)));
            }
        }
    }
    // A box that is linked to nothing has no flow, also when it names itself.
    let d = &thrice(&p(&(old("a", "a", &p(&t("Alone"))) + &drawing(false, &shape("Alone")) + &t("A"))))[0];
    for f in d.paras[0].floats() {
        let Art::Shapes(s) = &f.art else { panic!("a shape") };
        assert!(text_flow(d, &s.parts[0]).is_none());
    }
}

#[test]
fn a_box_can_grow_with_its_text() {
    let new = shape("Text").replace("<wps:bodyPr lIns=\"0\" anchor=\"ctr\"/>", "<wps:bodyPr><a:spAutoFit/></wps:bodyPr>");
    let old = "<w:r><w:pict><v:shape style=\"position:absolute;width:100pt;height:50pt\"><v:textbox style=\"mso-fit-shape-to-text:t\"><w:txbxContent><w:p/></w:txbxContent></v:textbox></v:shape></w:pict></w:r>";
    for (body, want) in [(drawing(false, &new), true), (old.to_string(), true), (drawing(false, &shape("Text")), false)] {
        let d = &thrice(&p(&(body + &t("A"))))[0];
        let Art::Shapes(s) = &one_float(d).art else { panic!("a shape") };
        assert_eq!(s.parts[0].grow, want);
    }
}

#[test]
fn objects_before_a_page_break_stay_on_their_page() {
    for art in [drawing(false, &shape("In the box")), drawing(false, PICTURE)] {
        let body = p(&t("Zero")) + &p(&(art + BREAK)) + &p(&t("Two"));
        for d in thrice(&body) {
            let seen: Vec<(String, bool, usize)> = d.paras.iter().map(|q| (q.text(), q.page_break, q.floats().len())).collect();
            assert_eq!(seen, [("Zero".into(), false, 0), (String::new(), false, 1), ("Two".into(), true, 0)]);
        }
        let d = docx::read(&file(&body), false, false).unwrap();
        assert_eq!(d.paras.iter().filter(|q| q.page_break).map(|q| q.text()).collect::<Vec<_>>(), ["Two"]);
    }
}

// ------------------------------------------------------------------ a page break in a paragraph, and a save

/// The text of word/document.xml.
fn body_of(docx: &[u8]) -> String {
    use std::io::Read;
    let mut s = String::new();
    zip::ZipArchive::new(Cursor::new(docx)).unwrap().by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    s[s.find("<w:body>").unwrap()..].to_string()
}

#[test]
fn a_save_keeps_one_paragraph_where_a_page_break_stands_in_it() {
    let ppr = "<w:pPr><w:spacing w:before=\"200\" w:after=\"300\"/><w:ind w:firstLine=\"720\"/><w:jc w:val=\"center\"/></w:pPr>";
    let body = format!("<w:p>{ppr}{}{BREAK}{}{BREAK}{}</w:p>{}", t("One"), t("Two"), t("Three"), p(&t("End")));
    let look = |d: &Doc| d.paras.iter().map(|q| (q.text(), q.page_break, q.joined, q.first_line, q.align)).collect::<Vec<_>>();
    // The first line of the paragraph alone is indented.
    let want = [("One".to_string(), false, false, 36.0, 1), ("Two".into(), true, true, 0.0, 1), ("Three".into(), true, true, 0.0, 1), ("End".into(), false, false, 0.0, 0)];
    for whole in [true, false] {
        let read = |b: &[u8]| if whole { docx::read_whole(b, false, false) } else { docx::read(b, false, false) }.unwrap();
        let mut d = read(&file(&body));
        for _ in 0..3 {
            assert_eq!(look(&d), want, "whole {whole}");
            let out = docx::write(&d);
            let xml = body_of(&out);
            assert_eq!((xml.matches("<w:p>").count(), xml.matches("<w:br w:type=\"page\"/>").count(), xml.contains("pageBreakBefore")), (2, 2, false), "{xml}");
            d = read(&out);
        }
        // New words in a part keep it one paragraph. A part with another look is a paragraph of its own, on the same page as before.
        d.paras[1].runs[0].text = "New".into();
        d.paras[2].align = 2;
        let xml = body_of(&docx::write(&d));
        assert_eq!((xml.matches("<w:p>").count(), xml.matches("<w:br w:type=\"page\"/>").count(), xml.matches("pageBreakBefore").count()), (3, 1, 1), "{xml}");
        let again = read(&docx::write(&d));
        assert_eq!(again.paras.iter().map(|q| (q.text(), q.page_break)).collect::<Vec<_>>(), [("One".into(), false), ("New".into(), true), ("Three".into(), true), ("End".into(), false)]);
        // Each part has its own line in a text file.
        let text = documents_core::text_doc::doc_to_text_file(&d, false, 0);
        assert!(String::from_utf8(text).unwrap().starts_with("One\nNew\nThree\nEnd"));
    }
}
