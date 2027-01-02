//! What an app that has no objects in its text (Android) draws for the charts, shapes and groups of a document.
use documents_core::doc::show::{scenes, whole, Scene};
use documents_core::doc::{docx, Doc};
use std::io::{Cursor, Write};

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

/// A diagram (SmartArt) with two texts, and the drawing that Word saved of it: a shape of half its width and a picture.
const DIAGRAM: &str = "<dgm:dataModel xmlns:dgm=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:dsp=\"http://schemas.microsoft.com/office/drawing/2008/diagram\"><dgm:ptLst>\
    <dgm:pt modelId=\"1\"><dgm:t><a:bodyPr/><a:p><a:r><a:t>One</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId=\"2\"><dgm:t><a:bodyPr/><a:p><a:r><a:t>Two</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst>EXT</dgm:dataModel>";
const DIAGRAM_ART: &str = "<dsp:drawing xmlns:dsp=\"http://schemas.microsoft.com/office/drawing/2008/diagram\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id=\"0\" name=\"\"/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>\
    <dsp:sp modelId=\"1\"><dsp:nvSpPr><dsp:cNvPr id=\"0\" name=\"\"/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"635000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"chevron\"/><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/><a:p><a:r><a:rPr sz=\"900\"/><a:t>One</a:t></a:r></a:p></dsp:txBody></dsp:sp>\
    <dsp:sp modelId=\"2\"><dsp:nvSpPr><dsp:cNvPr id=\"0\" name=\"\"/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x=\"635000\" y=\"0\"/><a:ext cx=\"635000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:blipFill><a:blip r:embed=\"rId1\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill></dsp:spPr></dsp:sp></dsp:spTree></dsp:drawing>";

fn file(body: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"/>");
    let rels = |s: String| format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{s}</Relationships>");
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/></Types>").into()),
        ("_rels/.rels", rels(rel("a", "officeDocument", "word/document.xml")).into()),
        ("word/_rels/document.xml.rels", rels([rel("s", "styles", "styles.xml"), rel("rIdP", "image", "media/p.png"), rel("rIdC", "chart", "charts/chart1.xml"), rel("rIdD", "diagramData", "diagrams/data1.xml"), rel("rIdE", "diagramData", "diagrams/data2.xml"), rel("rIdF", "diagramDrawing", "diagrams/drawing1.xml")].concat()).into()),
        ("word/media/p.png", PNG.to_vec()),
        ("word/charts/chart1.xml", CHART.into()),
        ("word/diagrams/data1.xml", DIAGRAM.replace("EXT", "<dgm:extLst><a:ext uri=\"x\"><dsp:dataModelExt xmlns:dsp=\"http://schemas.microsoft.com/office/drawing/2008/diagram\" minVer=\"x\" relId=\"rIdF\"/></a:ext></dgm:extLst>").into()),
        ("word/diagrams/data2.xml", DIAGRAM.replace("EXT", "").into()),
        ("word/diagrams/drawing1.xml", DIAGRAM_ART.into()),
        ("word/diagrams/_rels/drawing1.xml.rels", rels(rel("rId1", "image", "../media/p.png")).into()),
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

const CHART_DATA: &str = "<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart r:id=\"rIdC\"/></a:graphicData>";

/// A shape of 100 x 50 points filled with red, with this text.
fn shape(text: &str) -> String {
    let words = if text.is_empty() { String::new() } else { format!("<wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx>") };
    format!(
        "<a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm>\
         <a:prstGeom prst=\"rightArrow\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></wps:spPr>{words}<wps:bodyPr lIns=\"0\" anchor=\"ctr\"/></wps:wsp></a:graphicData>"
    )
}

fn read(body: &str) -> Doc {
    docx::read(&file(body), false, false).unwrap()
}

fn of(d: &Doc, k: usize) -> Vec<Scene> {
    scenes(&d.paras[k], &d.looks)
}

#[test]
fn a_chart_in_a_line_and_one_on_the_page_show() {
    for line in [true, false] {
        let d = read(&p(&(t("Before") + &drawing(line, CHART_DATA) + &t("after"))));
        let s = of(&d, 0);
        assert_eq!((s.len(), s[0].w, s[0].h, s[0].alt.as_str()), (1, 100.0, 50.0, "A thing"));
        assert_eq!(s[0].shapes[0].chart.as_ref().unwrap().categories, ["A", "B"]);
        assert_eq!(s[0].at, line.then_some(6), "after the word before it");
        // The text stays as it was, and a save has the chart.
        assert_eq!(d.paras[0].runs.iter().filter(|r| !r.is_object()).map(|r| r.text.as_str()).collect::<String>(), "Beforeafter");
        let again = docx::read(&docx::write(&d), false, false).unwrap();
        assert_eq!(of(&again, 0), s);
    }
}

#[test]
fn a_diagram_shows() {
    let data = |id: &str| format!("<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\"><dgm:relIds xmlns:dgm=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\" r:dm=\"{id}\"/></a:graphicData>");
    for line in [true, false] {
        let s = of(&read(&p(&(t("Before") + &drawing(line, &data("rIdD"))))), 0);
        assert_eq!((s.len(), s[0].w, s[0].h), (1, 100.0, 50.0));
        let [a, b] = &s[0].shapes[..] else { panic!("{:?}", s[0].shapes.len()) };
        assert_eq!((a.geom.as_str(), a.fill, a.x, a.w, a.lines[0].text.as_str(), a.lines[0].size_pt), ("chevron", Some(0xFF00_FF00_u32 as i32), 0.0, 0.5, "One", 9.0));
        assert!(b.x == 0.5 && b.image.is_some(), "the picture of the drawing");
    }
    // Without a saved drawing each text has a box.
    let s = of(&read(&p(&drawing(true, &data("rIdE")))), 0);
    assert_eq!(s[0].shapes.iter().map(|s| s.lines[0].text.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
}

#[test]
fn a_shape_without_words_shows_and_one_with_words_stays_a_text_box() {
    let d = read(&p(&(drawing(false, &shape("")) + &t("Text"))));
    let s = of(&d, 0);
    assert_eq!((s.len(), s[0].shapes[0].geom.as_str(), s[0].shapes[0].fill), (1, "rightArrow", Some(0xFFFF_0000_u32 as i32)));
    let d = read(&p(&(drawing(false, &shape(&p(&t("Words")))) + &t("Text"))));
    assert!(d.paras.iter().any(|q| q.text_box.as_ref().is_some_and(|b| b.text == "Words")));
    assert!((0..d.paras.len()).all(|k| of(&d, k).is_empty()));
    // A paragraph with text alone has nothing to draw.
    assert!(of(&read(&p(&t("Text"))), 0).is_empty());
}

#[test]
fn the_side_of_an_object_is_that_of_its_place() {
    let at = |h: &str| drawing(false, &shape("")).replace("<wp:positionH relativeFrom=\"page\"><wp:posOffset>381000</wp:posOffset></wp:positionH>", h);
    let align = |to: &str| format!("<wp:positionH relativeFrom=\"margin\"><wp:align>{to}</wp:align></wp:positionH>");
    let by = |pt: i32| format!("<wp:positionH relativeFrom=\"page\"><wp:posOffset>{}</wp:posOffset></wp:positionH>", pt * 12700);
    // The page is 595.3 points wide, the object 100.
    for (h, want) in [(align("left"), 0), (align("center"), 1), (align("right"), 2), (by(30), 0), (by(250), 1), (by(470), 2)] {
        assert_eq!(of(&read(&p(&(at(&h) + &t("Text")))), 0)[0].align, want, "{h}");
    }
    let mid = format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{}</w:p>", drawing(true, CHART_DATA));
    assert_eq!(of(&read(&mid), 0)[0].align, 1);
}

#[test]
fn an_object_that_the_text_does_not_see_has_a_place_on_the_sheet() {
    let at = |v: &str, wrap: &str| {
        let d = drawing(false, &shape("")).replace("<wp:wrapSquare wrapText=\"bothSides\"/>", wrap);
        let (a, b) = (d.find("<wp:positionV").unwrap(), d.find("</wp:positionV>").unwrap());
        of(&read(&p(&(format!("{}{v}{}", &d[..a], &d[b + "</wp:positionV>".len()..]) + &t("Text")))), 0)[0].clone()
    };
    let v = |from: &str, pt: i32| format!("<wp:positionV relativeFrom=\"{from}\"><wp:posOffset>{}</wp:posOffset></wp:positionV>", pt * 12700);
    let got = |s: Scene| s.place.map(|p| (p.x, p.y.round(), p.of_sheet, p.behind));
    assert_eq!(got(at(&v("paragraph", 20), "<wp:wrapNone/>")), Some((30.0, 20.0, false, true)));
    assert_eq!(got(at(&v("page", 20), "<wp:wrapNone/>")), Some((30.0, 20.0, true, true)));
    assert_eq!(got(at(&v("margin", 20), "<wp:wrapNone/>")), Some((30.0, 92.0, true, true)));
    // The page is 841.9 points high, and the object 50.
    assert_eq!(got(at("<wp:positionV relativeFrom=\"page\"><wp:align>bottom</wp:align></wp:positionV>", "<wp:wrapNone/>")), Some((30.0, 792.0, true, true)));
    // The text goes around it: it takes room, and its left edge is where the file has it.
    let round = at(&v("page", 20), "<wp:wrapSquare wrapText=\"bothSides\"/>");
    assert_eq!((round.place, round.in_text, round.x), (None, false, Some(30.0)));
    let line = of(&read(&p(&drawing(true, CHART_DATA))), 0)[0].clone();
    assert_eq!((line.place, line.in_text, line.x), (None, true, None));
}

#[test]
fn the_words_of_a_shape_are_lines_with_their_looks() {
    let words = "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val=\"40\"/><w:color w:val=\"00FF00\"/></w:rPr><w:t>Big</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\"> é small</w:t></w:r></w:p><w:p/>";
    // All objects of a document that is read whole show as they are there.
    let d = docx::read_whole(&file(&p(&(drawing(false, &shape(words)) + &t("Text")))), false, false).unwrap();
    let s = of(&d, 0);
    let b = &s[0].shapes[0];
    assert_eq!((b.lines.len(), b.anchor, b.insets.as_slice(), b.text_fit), (2, 1, [0.0, 3.6, 7.2, 3.6].as_slice(), 0));
    let l = &b.lines[0];
    assert_eq!((l.text.as_str(), l.align, l.size_pt, l.bold), ("Big é small", 1, 20.0, true));
    let ends: Vec<(usize, bool, bool, Option<i32>)> = l.runs.iter().map(|r| (r.end, r.bold, r.italic, r.color)).collect();
    assert_eq!(ends, [(3, true, false, Some(0xFF00_FF00_u32 as i32)), ("Big é small".len(), false, true, None)]);
}

const PICTURE: &str = "<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:blipFill><a:blip r:embed=\"rIdP\"/></pic:blipFill>\
    <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></pic:spPr></pic:pic></a:graphicData>";

#[test]
fn a_text_box_and_a_picture_on_the_page_have_their_look_and_their_place() {
    let words = p("<w:r><w:rPr><w:sz w:val=\"40\"/></w:rPr><w:t>Words</w:t></w:r>");
    let free = |s: String| s.replace("<wp:wrapSquare wrapText=\"bothSides\"/>", "<wp:wrapNone/>");
    let d = read(&p(&(free(drawing(false, &shape(&words))) + &free(drawing(false, PICTURE)) + &t("Text"))));
    let boxes: Vec<_> = d.paras.iter().filter_map(|q| whole(q, &d.looks)).collect();
    assert_eq!(boxes.iter().map(|w| w.pieces).collect::<Vec<_>>(), [1, 1]);
    assert_ne!(boxes[0].key, boxes[1].key);
    for w in &boxes {
        assert_eq!((w.scene.w, w.scene.h, w.scene.place.map(|q| (q.x, q.behind))), (100.0, 50.0, Some((30.0, true))));
    }
    let find = |f: &dyn Fn(&&documents_core::doc::Para) -> bool| d.paras.iter().find(f).cloned().unwrap();
    let text = find(&|q| q.text_box.is_some());
    let s = whole(&text, &d.looks).unwrap().scene;
    assert_eq!((s.shapes[0].geom.as_str(), s.shapes[0].lines[0].text.as_str(), s.shapes[0].lines[0].size_pt), ("rightArrow", "Words", 20.0));
    assert!(whole(&find(&|q| q.image.is_some()), &d.looks).unwrap().scene.shapes[0].image.is_some());
    // Words that the app changed have no look of the file.
    let mut other = text.clone();
    other.text_box.as_mut().unwrap().text = "New".into();
    assert!(whole(&other, &d.looks).is_none());
    // Nothing of this shows two times, and a save has all.
    assert!((0..d.paras.len()).all(|k| of(&d, k).is_empty()));
    let again = docx::read(&docx::write(&d), false, false).unwrap();
    assert_eq!(again.paras.iter().filter_map(|q| whole(q, &again.looks)).map(|w| w.scene).collect::<Vec<_>>(), boxes.into_iter().map(|w| w.scene).collect::<Vec<_>>());
}

#[test]
fn the_pieces_of_a_group_have_one_look() {
    let part = |x: i32, text: &str| {
        let s = shape(text);
        let s = &s[s.find("<wps:wsp>").unwrap()..s.find("</a:graphicData>").unwrap()];
        s.replace("<a:off x=\"0\" y=\"0\"/>", &format!("<a:off x=\"{x}\" y=\"0\"/>"))
    };
    let pic = PICTURE[PICTURE.find("<pic:pic>").unwrap()..PICTURE.find("</a:graphicData>").unwrap()].replace("<a:off x=\"0\"", "<a:off x=\"2540000\"");
    let group = format!(
        "<a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"><wpg:wgp xmlns:wpg=\"http://schemas.microsoft.com/office/word/2010/wordprocessingGroup\"><wpg:cNvGrpSpPr/><wpg:grpSpPr>\
         <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"3810000\" cy=\"635000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"3810000\" cy=\"635000\"/></a:xfrm></wpg:grpSpPr>{}{}{pic}</wpg:wgp></a:graphicData>",
        part(0, &p(&t("One"))),
        part(1_270_000, &p(&t("Two")))
    );
    let d = read(&p(&(drawing(false, &group) + &t("Text"))));
    let got: Vec<_> = d.paras.iter().filter_map(|q| whole(q, &d.looks)).collect();
    assert_eq!(got.iter().map(|w| (w.pieces, w.key == got[0].key, w.scene.shapes.len())).collect::<Vec<_>>(), [(2, true, 3), (2, true, 3)]);
}

#[test]
fn a_picture_in_the_text_stays_a_picture() {
    let d = read(&p(&(drawing(true, PICTURE) + &t("Text"))));
    assert!(d.paras.iter().any(|q| q.image.is_some()) && d.paras.iter().all(|q| whole(q, &d.looks).is_none()));
}

#[test]
fn a_hidden_object_does_not_show_and_a_save_has_it() {
    for art in [PICTURE.to_string(), shape(&p(&t("Words"))), shape("")] {
        let body = p(&(drawing(false, &art).replace("<wp:docPr ", "<wp:docPr hidden=\"1\" ") + &t("Text")));
        let mut d = read(&body);
        for _ in 0..2 {
            assert_eq!(d.paras.iter().map(|q| (q.text(), q.image.is_some(), q.text_box.is_some())).collect::<Vec<_>>(), [("Text".to_string(), false, false)]);
            assert!(of(&d, 0).is_empty() && whole(&d.paras[0], &d.looks).is_none());
            assert!(d.paras[0].objects[0].object.xml.contains("hidden=\"1\""));
            d = docx::read(&docx::write(&d), false, false).unwrap();
        }
    }
}

#[test]
fn boxes_say_where_their_text_goes_on() {
    let first = shape(&p(&t("x"))).replace("<wps:txbx>", "<wps:txbx id=\"3\">");
    let whole_box = shape(&p(&t("x")));
    let (a, b) = (whole_box.find("<wps:txbx>").unwrap(), whole_box.find("</wps:txbx>").unwrap() + "</wps:txbx>".len());
    let next = format!("{}<wps:linkedTxbx id=\"3\" seq=\"1\"/>{}", &whole_box[..a], &whole_box[b..]);
    let d = read(&(p(&drawing(false, &first)) + &p(&drawing(false, &next))));
    let boxes: Vec<_> = d.paras.iter().flat_map(|q| scenes(q, &d.looks).into_iter().chain(whole(q, &d.looks).map(|w| w.scene))).flat_map(|s| s.links.iter().map(|l| (l.0, l.1.name.clone(), l.1.next.clone(), s.words.iter().any(|w| w.0 == l.0))).collect::<Vec<_>>()).collect();
    // The room at the sides of the text is that of each box.
    assert!(d.paras.iter().flat_map(|q| scenes(q, &d.looks).into_iter().chain(whole(q, &d.looks).map(|w| w.scene))).all(|s| s.shapes[0].insets[0] == 0.0));
    let next = |n: &str| Some(n.to_string());
    assert_eq!(boxes, [(0, "3.0".to_string(), next("3.1"), true), (0, "3.1".to_string(), next("3.2"), false)]);
}

#[test]
fn an_object_of_the_page_says_whether_it_belongs_to_the_paragraph_before() {
    let pic = PICTURE;
    let words = &p(&t("In"));
    let of_last = |body: &str| read(body).paras.iter().map(|q| (if q.text_box.is_some() { 'b' } else if q.image.is_some() { 'i' } else { 't' }, q.of_last)).collect::<Vec<_>>();
    // With text in its paragraph it comes after that; alone it stands for its paragraph, after another one.
    assert_eq!(of_last(&p(&(drawing(false, &shape(words)) + &t("Text")))), [('t', false), ('b', true)]);
    assert_eq!(of_last(&(p(&t("One")) + &p(&drawing(false, &shape(words))) + &p(&t("Two")))), [('t', false), ('b', false), ('t', false)]);
    assert_eq!(of_last(&(p(&t("One")) + &p(&drawing(false, pic)))), [('t', false), ('i', false)]);
    assert_eq!(of_last(&p(&(t("Text") + &drawing(false, pic) + &drawing(false, &shape(words))))).iter().filter(|q| q.1).count(), 2);
    // Two in one paragraph without text: the first one stands for it.
    assert_eq!(of_last(&(p(&t("One")) + &p(&(drawing(false, pic) + &drawing(false, pic))))), [('t', false), ('i', false), ('i', true)]);
}
